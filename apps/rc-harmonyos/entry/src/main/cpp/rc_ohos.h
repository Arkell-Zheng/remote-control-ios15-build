// C ABI contract between Rust crate `crates/rc-ohos` and HarmonyOS C++ bridge (`bridge.cpp`).
// Keep strictly in sync with `crates/rc-ohos/src/lib.rs`.
//
// Ownership rules:
// - Strings passed in are NUL-terminated UTF-8, borrowed only for the duration of the call.
// - Strings and byte slices passed to callbacks are valid only during the callback; copy what you retain.
// - Strings returned by rc_ohos_* functions must be freed with rc_ohos_string_free.
// - Callbacks run on engine/background threads (never the ArkTS main thread).

#ifndef RC_OHOS_H
#define RC_OHOS_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct RcOhosCallbacks {
    void *ctx;
    void (*on_devices_updated)(void *ctx, const char *devices_json);
    void (*on_session_state)(void *ctx, uint64_t session_token, const char *state, const char *message);
    void (*on_stream_info)(void *ctx, uint64_t session_token, int32_t width, int32_t height,
                           const char *encoder, int32_t fps, int32_t max_kbps);
    void (*on_monitors)(void *ctx, uint64_t session_token, const char *monitors_json, int32_t current_index);
    void (*on_windows)(void *ctx, uint64_t session_token, const char *windows_json);
    void (*on_app_icon)(void *ctx, uint64_t session_token, const char *app_key, const uint8_t *png, size_t len);
    void (*on_window_thumb)(void *ctx, uint64_t session_token, uint64_t hwnd, const uint8_t *png, size_t len);
    void (*on_stats)(void *ctx, uint64_t session_token, int32_t fps, int32_t kbps, int32_t rtt_ms, const char *path_kind);
    void (*on_hint)(void *ctx, uint64_t session_token, int32_t code, const char *message);
    void (*on_notice)(void *ctx, uint64_t session_token, const char *message);
    void (*on_cursor_shape)(void *ctx, uint64_t session_token, int32_t id, int32_t width, int32_t height,
                            int32_t disp_w, int32_t disp_h, int32_t hot_x, int32_t hot_y,
                            const uint8_t *rgba, size_t len);
    void (*on_cursor_use)(void *ctx, uint64_t session_token, int32_t id);
    void (*on_cursor_hidden)(void *ctx, uint64_t session_token);
    void (*on_cursor_meta)(void *ctx, uint64_t session_token, int32_t kind);
    void (*on_cursor_pos)(void *ctx, uint64_t session_token, bool visible, int32_t x, int32_t y);
    void (*on_ime_target)(void *ctx, uint64_t session_token, uint64_t seq, uint64_t field);
    void (*on_relative_mouse)(void *ctx, uint64_t session_token, bool active);
    void (*on_touch_capability)(void *ctx, uint64_t session_token, bool supported);
    void (*on_host_mac)(void *ctx, uint64_t session_token, bool mac);
    void (*on_vdriver_status)(void *ctx, uint64_t session_token, int32_t status, const char *error);
    void (*on_vdisplay_error)(void *ctx, uint64_t session_token, const char *message);
    void (*on_gamepad_rumble)(void *ctx, uint64_t session_token, int32_t slot, int32_t large_motor, int32_t small_motor);
    void (*on_gamepad_driver_status)(void *ctx, uint64_t session_token, int32_t status, const char *error);
    void (*on_privacy_screen_state)(void *ctx, uint64_t session_token, bool on, const char *error, bool allowed, bool physical);
    void (*on_lock_state)(void *ctx, uint64_t session_token, bool locked, bool can_unlock);
    void (*on_unlock_result)(void *ctx, uint64_t session_token, bool ok, int32_t reason);
    void (*on_vdisplay_pref)(void *ctx, uint64_t session_token, const char *pref_json);
    void (*on_route_changed)(void *ctx, uint64_t session_token, bool relay_only);
    void (*on_video_frame)(void *ctx, uint64_t session_token, int32_t codec, bool key,
                           int32_t width, int32_t height, int64_t host_us,
                           const uint8_t *data, size_t len);
    void (*on_audio_state)(void *ctx, uint64_t session_token, const char *audio_json);
    void (*on_audio_pcm)(void *ctx, uint64_t session_token, uint32_t sample_rate, uint8_t channels,
                         const int16_t *pcm, size_t frames);
    void (*on_clipboard)(void *ctx, uint64_t session_token, uint8_t format, const uint8_t *data, size_t len);
    void (*on_file_pending)(void *ctx, const char *json);
    void (*on_file_transfers_updated)(void *ctx, const char *json);
} RcOhosCallbacks;

#ifdef __cplusplus
static_assert(sizeof(RcOhosCallbacks) == 35 * sizeof(void *), "Unexpected RcOhosCallbacks layout");
#else
_Static_assert(sizeof(RcOhosCallbacks) == 35 * sizeof(void *), "Unexpected RcOhosCallbacks layout");
#endif

void rc_ohos_string_free(char *s);

/// Returns "" on success, otherwise error text.
char *rc_ohos_init(const char *files_dir, const char *device_name, RcOhosCallbacks callbacks);

/// Network & environment plumbing (HarmonyOS sandbox has no /etc/resolv.conf or AF_NETLINK).
void rc_ohos_set_dns_servers(const char *csv);
void rc_ohos_set_broadcasts(const char *csv);
void rc_ohos_set_local_subnets(const char *csv);
void rc_ohos_network_changed(void);
void rc_ohos_on_foreground(void);
void rc_ohos_on_background(void);
char *rc_ohos_diagnose_network(const char *net_info_json, const char *platform);

/// Identity, discovery, relay, EasyTier.
void rc_ohos_set_device_name(const char *name);
void rc_ohos_set_language(const char *lang);
void rc_ohos_set_self_form(int32_t form); // 3 = phone, 4 = tablet, 2 = pc/2in1
void rc_ohos_rename_device(const char *id_hex, const char *alias);
void rc_ohos_trigger_scan(void);
char *rc_ohos_paste_code(const char *text);
char *rc_ohos_decode_room(const char *code);
bool rc_ohos_set_easytier(const char *code);
void rc_ohos_set_primary_relay(const char *url);
void rc_ohos_remove_own_relay(const char *url);

/// Trust / pairing.
void rc_ohos_remember_device(const char *id_hex);
void rc_ohos_forget_device(const char *id_hex);
void rc_ohos_agree_remember(const char *id_hex);
void rc_ohos_refuse_remember(const char *id_hex);
void rc_ohos_cancel_remember(const char *id_hex);
void rc_ohos_retry_device(const char *id_hex);

/// Session lifecycle & display management.
void rc_ohos_set_hevc_supported(bool supported);
bool rc_ohos_fallback_to_h264(uint64_t session_token);
char *rc_ohos_connect(const char *id_hex, int32_t fit_w, int32_t fit_h, int32_t fps, bool relay_only,
                      int32_t screen_w, int32_t screen_h, int32_t screen_hz, uint8_t watch_windows,
                      uint64_t session_token, const char *display_override);
bool rc_ohos_confirm_initial_display(uint64_t session_token);
void rc_ohos_set_relay_only(bool relay_only);
void rc_ohos_disconnect(void);
void rc_ohos_select_monitor(int32_t index);
void rc_ohos_set_monitor_dpi(const char *monitor_id, int32_t dpi_percent);
void rc_ohos_set_remember_monitor_dpi(const char *id_hex, uint64_t session_token, bool enabled);
void rc_ohos_set_watch_windows(uint8_t mode); // 0 off, 1 list+icons, 2 full+thumbs
void rc_ohos_focus_window(uint64_t hwnd);
void rc_ohos_focus_window_for_preview(uint64_t session_token, uint64_t hwnd);
void rc_ohos_finish_live_preview_focus(uint64_t session_token);
void rc_ohos_move_window_to_monitor(uint64_t hwnd, int32_t monitor);
void rc_ohos_create_virtual_display(const char *id_hex, bool follow_controller, int32_t width, int32_t height,
                                    int32_t hz, bool mark_has_auto, bool is_auto_kind);
void rc_ohos_close_virtual_display(const char *id);
void rc_ohos_install_virtual_display_driver(void);
void rc_ohos_install_gamepad_driver(void);
void rc_ohos_set_privacy_screen(bool on);
void rc_ohos_set_auto_privacy(const char *id_hex, uint64_t session_token, bool on);
void rc_ohos_set_privacy_overlay(const char *id_hex, uint64_t session_token, bool overlay);
void rc_ohos_set_lock_on_disconnect(const char *id_hex, uint64_t session_token, bool on);
void rc_ohos_send_lock_on_disconnect(const char *id_hex, uint64_t session_token, bool on);
void rc_ohos_request_keyframe(void);
void rc_ohos_set_quality(int32_t fit_w, int32_t fit_h, int32_t short_side, int32_t fps,
                         int32_t kbps, bool yuv444, bool auto_fps);

/// Audio.
void rc_ohos_set_audio_enabled(bool enabled);
void rc_ohos_set_audio_device_rate(int32_t rate_hz);
void rc_ohos_toggle_audio_enabled(void);
void rc_ohos_set_audio_volume(int32_t volume, bool commit);
void rc_ohos_set_host_audio_volume(int32_t volume, bool commit);
void rc_ohos_toggle_host_audio_mute(void);
void rc_ohos_set_audio_options(bool lossless, int32_t channels);

/// Input, IME, unlock, clipboard, files.
void rc_ohos_send_mouse_move(int32_t x, int32_t y);
void rc_ohos_send_mouse_delta(int32_t dx, int32_t dy);
void rc_ohos_send_mouse_button(int32_t button, bool down);
void rc_ohos_send_touch_frame(const int32_t *words, size_t len);
void rc_ohos_send_pen(int32_t phase, int32_t x, int32_t y, int32_t pressure,
                      int32_t tilt_x, int32_t tilt_y, int32_t flags);
void rc_ohos_send_gamepad_state(int32_t slot, int32_t active_mask, int32_t buttons,
                                int32_t lt, int32_t rt, int32_t lx, int32_t ly, int32_t rx, int32_t ry);
void rc_ohos_send_wheel(int32_t delta, bool horizontal);
void rc_ohos_send_key(int32_t scan, bool down);
void rc_ohos_send_text(const char *text);
void rc_ohos_ime_tap_up(uint64_t token, uint64_t seq);
void rc_ohos_ime_probe(uint64_t session_id, int32_t seq, float x, float y);
void rc_ohos_send_unlock(const char *secret, bool is_pin, bool auto_unlock);
void rc_ohos_release_all(void);
void rc_ohos_send_clipboard(uint8_t format, const uint8_t *data, size_t len);

bool rc_ohos_send_files(const char *json);
bool rc_ohos_send_file_text(const char *json);
bool rc_ohos_pull_files(const char *json);
bool rc_ohos_accept_files(const char *json);
bool rc_ohos_decline_files(const char *json);

#ifdef __cplusplus
}
#endif

#endif // RC_OHOS_H
