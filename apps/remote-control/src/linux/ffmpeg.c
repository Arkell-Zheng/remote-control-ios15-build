/* Keep FFmpeg's versioned structs on the C side of the Rust boundary. */
#include <libavcodec/avcodec.h>
#include <libavutil/imgutils.h>
#include <libavutil/opt.h>
#include <libswscale/swscale.h>

#include <dlfcn.h>
#include <string.h>

#define JOIN_(a,b) a##b
#define JOIN(a,b) JOIN_(a,b)
#define FF(name) JOIN(RC_FF_PREFIX, name)

/* Obtain every function type from the headers of this specific ABI. */
#define SYMBOLS(X) \
    X(codec, avcodec_version) \
    X(codec, avcodec_find_encoder_by_name) \
    X(codec, avcodec_find_decoder_by_name) \
    X(codec, avcodec_alloc_context3) \
    X(codec, avcodec_free_context) \
    X(codec, avcodec_open2) \
    X(codec, avcodec_send_frame) \
    X(codec, avcodec_receive_packet) \
    X(codec, avcodec_send_packet) \
    X(codec, avcodec_receive_frame) \
    X(codec, av_packet_alloc) \
    X(codec, av_packet_free) \
    X(codec, av_new_packet) \
    X(codec, av_packet_unref) \
    X(util, avutil_version) \
    X(util, av_strerror) \
    X(util, av_free) \
    X(util, av_mallocz) \
    X(util, av_opt_set) \
    X(util, av_frame_alloc) \
    X(util, av_frame_free) \
    X(util, av_frame_get_buffer) \
    X(util, av_frame_make_writable) \
    X(util, av_image_copy_plane) \
    X(scale, swscale_version) \
    X(scale, sws_getCachedContext) \
    X(scale, sws_getCoefficients) \
    X(scale, sws_setColorspaceDetails) \
    X(scale, sws_scale) \
    X(scale, sws_freeContext)

typedef struct {
#define DECLARE(lib, name) __typeof__(&name) name;
    SYMBOLS(DECLARE)
#undef DECLARE
} RcFfSyms;

static RcFfSyms resolved;
static const RcFfSyms *const ff = &resolved;

/* Only called by the dispatcher's pthread_once. Publish nothing on failure. */
int FF(load)(void *codec, void *util, void *scale) {
    RcFfSyms s;
#define LOOKUP(lib, name) if (!(s.name = (__typeof__(&name))dlsym(lib, #name))) return 0;
    SYMBOLS(LOOKUP)
#undef LOOKUP
    if ((s.avcodec_version() >> 16) != LIBAVCODEC_VERSION_MAJOR ||
        (s.avutil_version() >> 16) != LIBAVUTIL_VERSION_MAJOR ||
        (s.swscale_version() >> 16) != LIBSWSCALE_VERSION_MAJOR)
        return 0;
    /* The two dependent libraries must use this same libavutil. */
    if (dlsym(codec, "avutil_version") != (void *)s.avutil_version ||
        dlsym(scale, "avutil_version") != (void *)s.avutil_version)
        return 0;
    resolved = s;
    return 1;
}

int FF(strerror)(int err, char *buf, size_t len) {
    return ff->av_strerror(err, buf, len);
}

int FF(has_x264)(void) {
    return ff->avcodec_find_encoder_by_name("libx264") != NULL;
}

typedef struct RcCodec {
    AVCodecContext *ctx;
    AVFrame *frame;
    AVPacket *packet;
    struct SwsContext *sws;
    int64_t pts;
} RcCodec;

void FF(free)(RcCodec *c) {
    if (!c) return;
    ff->sws_freeContext(c->sws);
    ff->av_packet_free(&c->packet);
    ff->av_frame_free(&c->frame);
    ff->avcodec_free_context(&c->ctx);
    ff->av_free(c);
}

/* FFmpeg 6.1's libx264 reconfig_encoder reads these ABR/VBV targets on
 * the next submitted frame. They are not a guarantee of bytes delivered. */
void FF(bitrate)(RcCodec *c, int bps) {
    AVCodecContext *ctx = c->ctx;
    ctx->bit_rate = ctx->rc_max_rate = bps;
    ctx->rc_buffer_size = FFMAX(bps / 4, bps / ctx->framerate.num);
}

static int open_encoder(RcCodec *c, int w, int h, int fps, int bps) {
    AVCodecContext *ctx = c->ctx;
    ctx->width = w;
    ctx->height = h;
    ctx->time_base = (AVRational){1, fps};
    ctx->framerate = (AVRational){fps, 1};
    ctx->pix_fmt = AV_PIX_FMT_YUV420P;
    ctx->colorspace = AVCOL_SPC_BT709;
    ctx->color_primaries = AVCOL_PRI_BT709;
    ctx->color_trc = AVCOL_TRC_BT709;
    ctx->color_range = AVCOL_RANGE_MPEG;
    ctx->gop_size = 2 * fps;
    ctx->max_b_frames = 0;
    FF(bitrate)(c, bps);

    int r;
    if ((r = ff->av_opt_set(ctx->priv_data, "preset", "ultrafast", 0)) < 0 ||
        (r = ff->av_opt_set(ctx->priv_data, "tune", "zerolatency", 0)) < 0 ||
        (r = ff->av_opt_set(ctx->priv_data, "forced-idr", "1", 0)) < 0 ||
        (r = ff->av_opt_set(ctx->priv_data, "x264-params",
                        "annexb=1:repeat-headers=1:open-gop=0:scenecut=0", 0)) < 0)
        return r;
    c->frame->format = ctx->pix_fmt;
    c->frame->width = w;
    c->frame->height = h;
    return ff->av_frame_get_buffer(c->frame, 0);
}

/* Width zero selects the software decoder. On failure nothing escapes. */
int FF(open)(RcCodec **out, int w, int h, int fps, int bps) {
    const AVCodec *codec = w ? ff->avcodec_find_encoder_by_name("libx264")
                             : ff->avcodec_find_decoder_by_name("h264");
    if (!codec) return w ? AVERROR_ENCODER_NOT_FOUND : AVERROR_DECODER_NOT_FOUND;
    RcCodec *c = ff->av_mallocz(sizeof(*c));
    if (!c) return AVERROR(ENOMEM);
    c->ctx = ff->avcodec_alloc_context3(codec);
    c->frame = ff->av_frame_alloc();
    c->packet = ff->av_packet_alloc();
    int r = AVERROR(ENOMEM);
    if (!c->ctx || !c->frame || !c->packet) goto fail;
    c->ctx->flags |= AV_CODEC_FLAG_LOW_DELAY;
    c->ctx->thread_type = FF_THREAD_SLICE;
    c->ctx->max_pixels = 8192 * 4320;
    if (w) {
        r = open_encoder(c, w, h, fps, bps);
        if (r < 0) goto fail;
    } else {
        c->ctx->err_recognition = AV_EF_EXPLODE;
    }
    r = ff->avcodec_open2(c->ctx, codec, NULL);
    if (r < 0) goto fail;
    *out = c;
    return 0;
fail:
    FF(free)(c);
    return r;
}

/* One complete, non-reordered x264 access unit per input frame. The returned
 * packet is borrowed until the next encode, never owned by the caller. */
int FF(encode)(RcCodec *c, const uint8_t *pixels, int w, int h, int stride,
                    int force_idr, const uint8_t **bytes, int *key) {
    AVFrame *f = c->frame;
    int r = ff->av_frame_make_writable(f);
    if (r < 0) return r;
    c->sws = ff->sws_getCachedContext(c->sws, w, h, AV_PIX_FMT_BGRA,
                                  f->width, f->height, f->format, SWS_BILINEAR | SWS_ACCURATE_RND, NULL, NULL, NULL);
    if (!c->sws) return AVERROR(ENOMEM);
    const int *bt709 = ff->sws_getCoefficients(SWS_CS_ITU709);
    r = ff->sws_setColorspaceDetails(c->sws, bt709, 1, bt709, 0, 0, 1 << 16, 1 << 16);
    if (r < 0) return r;
    const uint8_t *src[4] = {pixels};
    const int lines[4] = {stride};
    r = ff->sws_scale(c->sws, src, lines, 0, h, f->data, f->linesize);
    if (r != f->height) return r < 0 ? r : AVERROR_INVALIDDATA;
    f->pts = c->pts++;
    f->pict_type = force_idr ? AV_PICTURE_TYPE_I : AV_PICTURE_TYPE_NONE;
    r = ff->avcodec_send_frame(c->ctx, f);
    if (r < 0) return r;
    r = ff->avcodec_receive_packet(c->ctx, c->packet);
    if (r < 0) return r;
    *bytes = c->packet->data;
    *key = !!(c->packet->flags & AV_PKT_FLAG_KEY);
    return c->packet->size;
}

/* Each network packet is one Annex B access unit. av_new_packet provides
 * the input padding required by libavcodec, unlike the caller's slice. */
int FF(decode)(RcCodec *c, const uint8_t *bytes, int len, int *w, int *h, int *full) {
    int r = ff->av_new_packet(c->packet, len);
    if (r < 0) return r;
    memcpy(c->packet->data, bytes, len);
    r = ff->avcodec_send_packet(c->ctx, c->packet);
    ff->av_packet_unref(c->packet);
    if (r < 0) return r;
    AVFrame *f = c->frame;
    r = ff->avcodec_receive_frame(c->ctx, f);
    if (r == AVERROR(EAGAIN)) return 0;
    if (r < 0) return r;
    if (f->decode_error_flags || (f->flags & AV_FRAME_FLAG_CORRUPT)) return AVERROR_INVALIDDATA;
    if (f->format != AV_PIX_FMT_YUV420P && f->format != AV_PIX_FMT_YUVJ420P)
        return AVERROR(ENOSYS);
    *w = f->width;
    *h = f->height;
    *full = f->color_range == AVCOL_RANGE_JPEG || f->format == AV_PIX_FMT_YUVJ420P;
    return 1;
}

void FF(copy)(RcCodec *c, uint8_t *y, uint8_t *u, uint8_t *v) {
    const AVFrame *f = c->frame;
    int cw = (f->width + 1) / 2, ch = (f->height + 1) / 2;
    ff->av_image_copy_plane(y, f->width, f->data[0], f->linesize[0], f->width, f->height);
    ff->av_image_copy_plane(u, cw, f->data[1], f->linesize[1], cw, ch);
    ff->av_image_copy_plane(v, cw, f->data[2], f->linesize[2], cw, ch);
}
