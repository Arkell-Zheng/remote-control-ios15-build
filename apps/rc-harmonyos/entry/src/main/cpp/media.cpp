#include "media.h"
#include "rc_ohos.h"
#include <multimedia/player_framework/native_avcodec_videodecoder.h>
#include <multimedia/player_framework/native_avcapability.h>
#include <multimedia/player_framework/native_avbuffer.h>
#include <native_window/external_window.h>
#include <ohaudio/native_audiostreambuilder.h>
#include <ohaudio/native_audiorenderer.h>
#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstring>
#include <deque>
#include <functional>
#include <memory>
#include <mutex>
#include <thread>
#include <vector>

namespace media {
namespace {
using Bytes = std::vector<uint8_t>;
using Window = std::shared_ptr<OHNativeWindow>;
using Clock = std::chrono::steady_clock;
struct Counters {
    std::atomic<uint64_t> decoded{}, dropped{}, errors{}, underruns{};
    std::atomic<int> codec{-1};
    std::atomic<bool> hardware{};
};
struct Frame {
    int codec, w, h;
    bool key;
    int64_t pts;
    Bytes bytes;
};
std::atomic<uint64_t> videoEpoch{}, audioEpoch{};
struct Decoder {
    std::atomic<uint64_t> epoch;
    std::shared_ptr<Counters> counts;
    int kind, w, h;
    const int maxW, maxH;
    const size_t maxInputSize;
    std::atomic<int32_t> outW{}, outH{};
    Window window; // retained until the codec has stopped using this producer
    OH_AVCodec *codec{};
    bool started{}, hardware{}, needKey{true};
    std::atomic<bool> failed{};
    struct Slot { uint32_t index; OH_AVBuffer *buffer; };
    std::mutex mutex;
    std::condition_variable cv;
    bool stop{}, flushing{}, feeding{};
    std::deque<Slot> slots;
    std::deque<Frame> frames;
    std::thread feeder;

    Decoder(uint64_t e, std::shared_ptr<Counters> c, const Frame &f, Window target)
        : epoch(e), counts(std::move(c)), kind(f.codec), w(f.w), h(f.h),
          maxW(f.w), maxH(f.h),
          maxInputSize(std::max<size_t>(f.bytes.size(), std::clamp<size_t>(size_t(f.w) * f.h, 512 * 1024, 2 * 1024 * 1024))),
          window(std::move(target)) {}
    void fail() {
        if (!failed.exchange(true)) ++counts->errors;
        cv.notify_all();
    }
    bool start(bool hw) {
        auto mime = kind ? OH_AVCODEC_MIMETYPE_VIDEO_HEVC : OH_AVCODEC_MIMETYPE_VIDEO_AVC;
        auto *cap = OH_AVCodec_GetCapabilityByCategory(mime, false, hw ? HARDWARE : SOFTWARE);
        if (cap) {
            codec = OH_VideoDecoder_CreateByName(OH_AVCapability_GetName(cap));
        } else if (!hw) {
            codec = OH_VideoDecoder_CreateByMime(mime);
        } else {
            return false;
        }
        hardware = hw;
        if (!codec) return false;
        OH_AVCodecCallback cb{};
        cb.onError = [](OH_AVCodec*, int32_t, void *p) { static_cast<Decoder*>(p)->fail(); };
        cb.onStreamChanged = [](OH_AVCodec*, OH_AVFormat *format, void *p) {
            if (!format) return;
            auto &d = *static_cast<Decoder*>(p);
            int32_t ow = 0, oh = 0;
            if (!OH_AVFormat_GetIntValue(format, OH_MD_KEY_VIDEO_PIC_WIDTH, &ow) || ow <= 0)
                OH_AVFormat_GetIntValue(format, OH_MD_KEY_WIDTH, &ow);
            if (!OH_AVFormat_GetIntValue(format, OH_MD_KEY_VIDEO_PIC_HEIGHT, &oh) || oh <= 0)
                OH_AVFormat_GetIntValue(format, OH_MD_KEY_HEIGHT, &oh);
            if (ow > 0 && oh > 0) {
                d.outW.store(ow, std::memory_order_relaxed);
                d.outH.store(oh, std::memory_order_relaxed);
            }
        };
        cb.onNeedInputBuffer = [](OH_AVCodec*, uint32_t i, OH_AVBuffer *b, void *p) {
            auto &d = *static_cast<Decoder*>(p);
            std::lock_guard<std::mutex> lock(d.mutex);
            if (d.flushing) return;
            d.slots.push_back({i,b});
            d.cv.notify_one();
        };
        cb.onNewOutputBuffer = [](OH_AVCodec *codec, uint32_t i, OH_AVBuffer*, void *p) {
            auto &d = *static_cast<Decoder*>(p);
            if (d.epoch.load() != videoEpoch.load() || d.failed) OH_VideoDecoder_FreeOutputBuffer(codec, i);
            else if (OH_VideoDecoder_RenderOutputBuffer(codec, i) == AV_ERR_OK) ++d.counts->decoded;
            else d.fail();
        };
        if (OH_VideoDecoder_RegisterCallback(codec, cb, this) != AV_ERR_OK) return false;
        auto *fmt = OH_AVFormat_CreateVideoFormat(mime, w, h);
        if (!fmt) return false;
        if (hardware && cap && OH_AVCapability_IsFeatureSupported(cap, VIDEO_LOW_LATENCY))
            OH_AVFormat_SetIntValue(fmt, OH_MD_KEY_VIDEO_ENABLE_LOW_LATENCY, 1);
        OH_AVFormat_SetIntValue(fmt, OH_MD_KEY_MAX_INPUT_SIZE, static_cast<int32_t>(maxInputSize));
        auto status = OH_VideoDecoder_Configure(codec, fmt);
        OH_AVFormat_Destroy(fmt);
        if (status != AV_ERR_OK || OH_VideoDecoder_SetSurface(codec, window.get()) != AV_ERR_OK ||
            OH_VideoDecoder_Prepare(codec) != AV_ERR_OK || OH_VideoDecoder_Start(codec) != AV_ERR_OK) return false;
        started = true;
        feeder = std::thread([this] { feed(); });
        return true;
    }

    ~Decoder() {
        {
            std::lock_guard<std::mutex> lock(mutex);
            stop = true;
        }
        cv.notify_all();
        if (feeder.joinable()) feeder.join();
        if (started) OH_VideoDecoder_Stop(codec);
        if (codec) OH_VideoDecoder_Destroy(codec);
    }
    bool flush(int newW, int newH) {
        if (!started || failed) return false;
        {
            std::unique_lock<std::mutex> lock(mutex);
            flushing = true;
            cv.wait(lock, [&]{ return !feeding; });
            frames.clear();
            slots.clear();
            needKey = true;
        }
        bool flushed = OH_VideoDecoder_Flush(codec) == AV_ERR_OK;
        {
            std::lock_guard<std::mutex> lock(mutex);
            slots.clear();
            flushing = false;
        }
        bool ok = flushed && !failed && OH_VideoDecoder_Start(codec) == AV_ERR_OK && !failed;
        if (ok) { w = newW; h = newH; }
        cv.notify_all();
        return ok;
    }
    void feed() {
        int64_t lastPts = -1;
        for (;;) {
            std::unique_lock<std::mutex> lock(mutex);
            cv.wait(lock, [&]{return stop || failed || (!flushing && !slots.empty() && !frames.empty());});
            if (stop || failed) return;
            Slot s = slots.front(); slots.pop_front();
            auto f = std::move(frames.front()); frames.pop_front();
            feeding = true;
            lock.unlock();
            struct Guard {
                Decoder &d;
                ~Guard() {
                    std::lock_guard<std::mutex> g(d.mutex);
                    d.feeding = false;
                    d.cv.notify_all();
                }
            } guard{*this};
            auto *dst = OH_AVBuffer_GetAddr(s.buffer);
            auto capacity = OH_AVBuffer_GetCapacity(s.buffer);
            if (!dst || capacity < 0 || f.bytes.size() > static_cast<size_t>(capacity)) { fail(); return; }
            memcpy(dst, f.bytes.data(), f.bytes.size());
            lastPts = std::max(lastPts + 1, f.pts);
            OH_AVCodecBufferAttr attr{lastPts, static_cast<int32_t>(f.bytes.size()), 0,
                f.key ? AVCODEC_BUFFER_FLAGS_SYNC_FRAME : AVCODEC_BUFFER_FLAGS_NONE};
            if (OH_AVBuffer_SetBufferAttr(s.buffer, &attr) != AV_ERR_OK ||
                OH_VideoDecoder_PushInputBuffer(codec, s.index) != AV_ERR_OK) { fail(); return; }
        }
    }
    bool push(Frame f) {
        std::lock_guard<std::mutex> lock(mutex);
        if (frames.size() == 4) {
            counts->dropped += frames.size();
            frames.clear();
            needKey = true;
        }
        if (needKey && !f.key) { ++counts->dropped; return false; }
        needKey = false;
        frames.push_back(std::move(f));
        cv.notify_one();
        return true;
    }
};

// The protocol delivers Annex B access units. Save the parameter sets together with
// the IDR they configure, not parameter sets from a subsequent resolution change.
struct KeyCache {
    int codec{-1}, w{}, h{};
    Bytes sets[3];
    Frame key{};
    bool ready{};
    void observe(const Frame &f) {
        if (codec != f.codec || w != f.w || h != f.h) {
            *this = {};
            codec = f.codec; w = f.w; h = f.h;
        }
        const auto &b = f.bytes;
        auto next = [&](size_t i) {
            while (i + 2 < b.size()) {
                if (!b[i] && !b[i+1] && (b[i+2] == 1 ||
                    (i+3 < b.size() && !b[i+2] && b[i+3] == 1))) return i;
                ++i;
            }
            return b.size();
        };
        bool included[3]{};
        for (size_t i = next(0); i < b.size();) {
            size_t n = i + (b[i+2] == 1 ? 3 : 4);
            size_t end = next(n);
            if (n < end) {
                int type = codec ? (b[n] >> 1) & 63 : b[n] & 31;
                int slot = codec ? type - 32 : type - 7;
                if (slot >= 0 && slot < (codec ? 3 : 2)) {
                    sets[slot].assign(b.begin()+i, b.begin()+end);
                    included[slot] = true;
                }
            }
            i = end;
        }
        if (!f.key) return;
        key = f;
        int count = codec ? 3 : 2;
        if (!std::all_of(included, included+count, [](bool b){return b;})) {
            // Prefix complete sets in decoder order even if the IDR repeats just one.
            Bytes prefix;
            for (int i=0; i<count; ++i) prefix.insert(prefix.end(),sets[i].begin(),sets[i].end());
            key.bytes.insert(key.bytes.begin(),prefix.begin(),prefix.end());
        }
        ready = true;
    }
};

struct Audio {
    uint64_t epoch;
    std::shared_ptr<Counters> counts;
    uint32_t rate;
    uint8_t channels;
    // Single producer, single renderer callback. Positions count interleaved frames.
    const size_t capacity;
    std::vector<int16_t> ring;
    std::atomic<uint64_t> readPos{}, writePos{};
    int16_t last[2]{};
    OH_AudioRenderer *renderer{};
    std::atomic<bool> broken{};
    Audio(uint64_t e, std::shared_ptr<Counters> c, uint32_t r, uint8_t ch)
        : epoch(e), counts(std::move(c)), rate(r), channels(ch), capacity(r/5), ring(capacity*ch) {}
    ~Audio() {
        if (renderer) {
            OH_AudioRenderer_Stop(renderer);
            OH_AudioRenderer_Release(renderer);
        }
    }
    bool start(OH_AudioStream_LatencyMode mode) {
        OH_AudioStreamBuilder *b{};
        if (OH_AudioStreamBuilder_Create(&b, AUDIOSTREAM_TYPE_RENDERER) != AUDIOSTREAM_SUCCESS) return false;
        auto cb = [](OH_AudioRenderer*, void *ctx, void *out, int32_t len) {
            static_cast<Audio*>(ctx)->read(static_cast<int16_t*>(out), len);
            return AUDIO_DATA_CALLBACK_RESULT_VALID;
        };
        OH_AudioRenderer_Callbacks lifecycle{};
        lifecycle.OH_AudioRenderer_OnError = [](OH_AudioRenderer*, void *p, OH_AudioStream_Result) {
            static_cast<Audio*>(p)->broken = true;
            return 0;
        };
        bool ok = OH_AudioStreamBuilder_SetSamplingRate(b, rate) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetChannelCount(b, channels) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetChannelLayout(b, channels == 1 ? CH_LAYOUT_MONO : CH_LAYOUT_STEREO) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetSampleFormat(b, AUDIOSTREAM_SAMPLE_S16LE) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetRendererInfo(b, AUDIOSTREAM_USAGE_GAME) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetLatencyMode(b, mode) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetRendererCallback(b, lifecycle, this) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_SetRendererWriteDataCallback(b, cb, this) == AUDIOSTREAM_SUCCESS &&
            OH_AudioStreamBuilder_GenerateRenderer(b, &renderer) == AUDIOSTREAM_SUCCESS;
        OH_AudioStreamBuilder_Destroy(b);
        if (ok && OH_AudioRenderer_Start(renderer) == AUDIOSTREAM_SUCCESS) return true;
        if (renderer) { OH_AudioRenderer_Release(renderer); renderer = nullptr; }
        return false;
    }
    void put(const int16_t *p, size_t n) {
        uint64_t w = writePos.load(std::memory_order_relaxed);
        uint64_t used = w - readPos.load(std::memory_order_acquire);
        if (n > capacity - used) return; // never overwrite samples owned by the callback
        size_t pos = w % capacity, first = std::min(n, capacity-pos);
        memcpy(&ring[pos*channels], p, first*channels*2);
        memcpy(ring.data(), p+first*channels, (n-first)*channels*2);
        writePos.store(w+n, std::memory_order_release);
    }
    void read(int16_t *out, int32_t len) {
        if (len <= 0) return;
        if (epoch != audioEpoch.load()) { memset(out, 0, len); return; }
        size_t n = len / (2*channels);
        uint64_t r = readPos.load(std::memory_order_relaxed);
        uint64_t w = writePos.load(std::memory_order_acquire);
        if (w-r > rate/10) r = w - rate*60/1000;
        size_t avail = std::min<uint64_t>(n,w-r);
        size_t pos = r % capacity, first = std::min(avail,capacity-pos);
        memcpy(out, &ring[pos*channels], first*channels*2);
        memcpy(out+first*channels, ring.data(), (avail-first)*channels*2);
        readPos.store(r+avail, std::memory_order_release);
        if (avail) std::copy_n(out+(avail-1)*channels, channels, last);
        if (avail<n) {
            ++counts->underruns;
            memset(out+avail*channels, 0, len-avail*channels*2);
            size_t fade = std::min<size_t>(n-avail, rate/200); // at most 5 ms
            for (size_t i=0; i<fade; ++i)
                for (int ch=0; ch<channels; ++ch)
                    out[(avail+i)*channels+ch] = static_cast<int32_t>(last[ch])*static_cast<int>(fade-i-1)/static_cast<int>(fade);
            last[0]=last[1]=0;
        }
    }
};

// Only this FIFO worker owns/modifies native media handles. Surface/lifecycle
// calls publish the epoch immediately and enqueue cleanup, never join or stop a codec.
class CleanupQueue {
public:
    std::mutex lock;
    std::condition_variable wake;
    std::deque<std::function<void()>> jobs;
    uint64_t token{}, surfaceId{};
    bool away{}, quitting{}, brokenChain{};
    Clock::time_point lastOverflowRequest{};
    size_t queuedVideo{}, queuedPcmFrames{};
    std::shared_ptr<Counters> counts = std::make_shared<Counters>();

    // Accessed exclusively on worker.
    Window window;
    KeyCache cache;
    bool skipHardware{}; // a running decoder failed for this stream format
    std::unique_ptr<Decoder> decoder;
    std::unique_ptr<Audio> audio;
    Clock::time_point lastRequest{}, retryAudio{};
    std::thread worker;
    CleanupQueue() : worker([this] {
        std::unique_lock<std::mutex> guard(lock);
        for (;;) {
            wake.wait(guard, [&]{return quitting || !jobs.empty();});
            if (jobs.empty()) break;
            auto fn = std::move(jobs.front()); jobs.pop_front();
            guard.unlock(); fn(); guard.lock();
        }
        guard.unlock(); decoder.reset(); audio.reset(); window.reset();
    }) {}
    ~CleanupQueue() {
        { std::lock_guard<std::mutex> g(lock); quitting = true; }
        wake.notify_one(); worker.join();
    }
    void post(std::function<void()> fn) { jobs.push_back(std::move(fn)); wake.notify_one(); }
    void retireVideo() {
        if (decoder) {
            decoder->counts->codec = -1; decoder->counts->hardware = false;
            decoder.reset();
        }
    }
    void reset(bool clearAudio) {
        retireVideo(); cache = {}; skipHardware=false; lastRequest = {};
        if (clearAudio) { audio.reset(); retryAudio = {}; }
    }
    void request(uint64_t epoch) {
        auto now = Clock::now();
        if (epoch == videoEpoch && now-lastRequest >= std::chrono::milliseconds(500)) {
            lastRequest = now;
            rc_ohos_request_keyframe();
        }
    }
    void submit(Frame f, uint64_t e, uint64_t t, const std::shared_ptr<Counters> &c, bool warm = false) {
        if (e != videoEpoch || !window) return;
        if (decoder && (decoder->kind != f.codec || decoder->failed)) {
            skipHardware = decoder->failed && decoder->hardware && decoder->kind == f.codec;
            retireVideo();
        } else if (decoder && (decoder->w != f.w || decoder->h != f.h)) {
            if (!f.key) { ++c->dropped; request(e); return; }
            if (f.w > decoder->maxW || f.h > decoder->maxH || f.bytes.size() > decoder->maxInputSize ||
                !decoder->flush(f.w, f.h)) {
                skipHardware = false;
                retireVideo();
            }
        }
        if (!decoder) {
            if (!f.key) { ++c->dropped; request(e); return; }
            auto open = [&](bool hw) {
                decoder = std::make_unique<Decoder>(e,c,f,window);
                if (decoder->start(hw)) return true;
                retireVideo(); return false;
            };
            if ((skipHardware || !open(true)) && !open(false)) {
                ++c->errors; ++c->dropped;
                if (f.codec && e == videoEpoch && rc_ohos_fallback_to_h264(t)) return;
                request(e); return;
            }
            c->codec = f.codec; c->hardware = decoder->hardware;
        }
        if (!decoder->push(std::move(f))) request(e);
        // A cached IDR draws immediately. Live deltas may refer to frames missed
        // while detached: do not feed them until a fresh IDR restores continuity.
        if (warm) decoder->needKey = true;
    }
};
CleanupQueue &queue() { static CleanupQueue q; return q; }
}
bool hasHevcHwDecoder() {
    static const bool supported =
        OH_AVCodec_GetCapabilityByCategory(OH_AVCODEC_MIMETYPE_VIDEO_HEVC, false, HARDWARE) != nullptr;
    return supported;
}
void begin(uint64_t token) {
    rc_ohos_set_hevc_supported(hasHevcHwDecoder());
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    ++videoEpoch; ++audioEpoch; q.token = token; q.brokenChain = false; q.lastOverflowRequest = {};
    q.counts = std::make_shared<Counters>();
    q.post([&q]{ q.reset(true); });
}
void end(uint64_t token) {
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    if (token && token != q.token) return;
    q.token=0; ++videoEpoch; ++audioEpoch; q.brokenChain = false; q.lastOverflowRequest = {};
    q.post([&q]{ q.reset(true); });
}
void pause(bool away) {
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    if (q.away == away) return;
    q.away=away; q.lastOverflowRequest = {}; auto e=++videoEpoch; ++audioEpoch;
    bool resume = !away && q.token != 0;
    q.post([&q,e,resume]{ q.reset(true); if (resume && q.window) q.request(e); });
}
void invalidatePicture(uint64_t token) {
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    if (q.token != token) return;
    q.lastOverflowRequest = {}; auto e=++videoEpoch;
    q.post([&q,e]{ q.reset(false); if (q.window) q.request(e); });
}
void markStreamSwitch(uint64_t token) {
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    if (!q.token || (token && token != q.token)) return;
    q.lastOverflowRequest = {};
    q.post([&q]{ q.cache = {}; q.lastRequest = {}; });
}
bool attach(uint64_t id) {
    auto &q = queue(); std::lock_guard<std::mutex> g(q.lock);
    if (q.surfaceId == id) return true;
    OHNativeWindow *raw{};
    if (OH_NativeWindow_CreateNativeWindowFromSurfaceId(id,&raw) != 0) return false;
    Window target(raw, OH_NativeWindow_DestroyNativeWindow);
    q.surfaceId=id; q.lastOverflowRequest = {}; auto e=++videoEpoch; auto t=q.token; auto c=q.counts; bool play=t && !q.away;
    q.post([&q,target=std::move(target),e,t,c,play] {
        q.window = target;
        q.lastRequest = {};
        bool reused = false;
        if (play && e == videoEpoch && q.decoder && q.decoder->started && !q.decoder->failed &&
            q.decoder->counts == c && (!q.cache.ready || q.decoder->kind == q.cache.codec)) {
            if (OH_VideoDecoder_SetSurface(q.decoder->codec, target.get()) == AV_ERR_OK) {
                q.decoder->window = target;
                q.decoder->epoch.store(e);
                reused = true;
            }
        }
        if (!reused) q.retireVideo();
        if (play && e == videoEpoch) {
            if (!reused && q.cache.ready) q.submit(q.cache.key, e, t, c, true);
            q.request(e);
        }
    });
    return true;
}
void detach(uint64_t id) {
    auto &q=queue(); std::lock_guard<std::mutex> g(q.lock);
    if (id != q.surfaceId) return;
    q.surfaceId=0; ++videoEpoch;
    q.post([&q]{ q.retireVideo(); q.window.reset(); });
}
void size(uint64_t id, int w, int h) {
    // OH_VideoDecoder owns producer buffer geometry on the attached OHNativeWindow.
    (void)id; (void)w; (void)h;
}
Stats stats() {
    auto &q=queue(); std::lock_guard<std::mutex> g(q.lock); auto &c=*q.counts;
    return {c.decoded,c.dropped,c.errors,c.underruns,c.codec,c.hardware};
}
void video(void*, uint64_t t, int32_t kind, bool key, int32_t w, int32_t h,
           int64_t pts, const uint8_t *p, size_t n) {
    auto &q=queue(); std::lock_guard<std::mutex> g(q.lock);
    if (!t || q.token!=t || q.away || !n || w<=0 || h<=0 || w>16384 || h>16384 || kind<0 || kind>1) return;
    auto c=q.counts; auto e=videoEpoch.load();
    if (q.queuedVideo>=6 || (q.brokenChain && !key)) {
        ++c->dropped;
        auto now=Clock::now();
        if (!q.brokenChain || now-q.lastOverflowRequest>=std::chrono::milliseconds(500)) {
            q.lastOverflowRequest=now;
            q.post([&q,e]{ q.request(e); });
        }
        q.brokenChain=true;
        return;
    }
    if (key) { q.brokenChain=false; q.lastOverflowRequest={}; }
    ++q.queuedVideo;
    q.post([&q,c,e,t,f=Frame{kind,w,h,key,pts,Bytes(p,p+n)}]() mutable {
        { std::lock_guard<std::mutex> g(q.lock); --q.queuedVideo; }
        q.cache.observe(f);
        if (f.key && q.cache.key.bytes.size()!=f.bytes.size()) f.bytes=q.cache.key.bytes;
        q.submit(std::move(f),e,t,c);
    });
}
void pcm(void*, uint64_t t, uint32_t rate, uint8_t ch, const int16_t *p, size_t frames) {
    auto &q=queue(); std::lock_guard<std::mutex> g(q.lock);
    if (!t || q.token!=t || q.away || !frames || rate<8000 || rate>192000 || (ch!=1 && ch!=2) ||
        frames>rate/5 || q.queuedPcmFrames+frames>rate/5) return;
    auto c=q.counts; auto e=audioEpoch.load(); q.queuedPcmFrames+=frames;
    q.post([&q,e,c,rate,ch,frames,s=std::vector<int16_t>(p,p+frames*ch)] {
        { std::lock_guard<std::mutex> g(q.lock); q.queuedPcmFrames-=frames; }
        if (e!=audioEpoch) return;
        if (q.audio && (q.audio->rate!=rate || q.audio->channels!=ch || q.audio->broken)) q.audio.reset();
        if (!q.audio) {
            if (Clock::now()<q.retryAudio) return;
            q.audio=std::make_unique<Audio>(e,c,rate,ch);
            q.audio->put(s.data(),frames);
            if (!q.audio->start(AUDIOSTREAM_LATENCY_MODE_FAST) && !q.audio->start(AUDIOSTREAM_LATENCY_MODE_NORMAL)) {
                q.audio.reset(); q.retryAudio=Clock::now()+std::chrono::seconds(1);
            }
        } else q.audio->put(s.data(),frames);
    });
}
} // namespace media
