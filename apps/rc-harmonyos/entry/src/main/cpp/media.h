#pragma once
#include <cstddef>
#include <cstdint>

namespace media {
struct Stats {
    uint64_t decoded, dropped, errors, underruns;
    int codec; // -1 when no decoder is active; 0 AVC, 1 HEVC
    bool hardware;
};
void begin(uint64_t token);
void end(uint64_t token); // 0 ends the current session unconditionally
void pause(bool away);
void invalidatePicture(uint64_t token);
void markStreamSwitch(uint64_t token = 0);
bool attach(uint64_t surface);
void detach(uint64_t surface);
void size(uint64_t surface, int width, int height);
bool hasHevcHwDecoder();
Stats stats();
void video(void *, uint64_t token, int32_t codec, bool key, int32_t width, int32_t height,
           int64_t pts, const uint8_t *data, size_t len);
void pcm(void *, uint64_t token, uint32_t rate, uint8_t channels, const int16_t *data, size_t frames);
}
