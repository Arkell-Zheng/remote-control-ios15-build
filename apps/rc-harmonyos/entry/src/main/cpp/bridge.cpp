#include "rc_ohos.h"
#include "media.h"
#include <hilog/log.h>
#include <napi/native_api.h>
#include <atomic>
#include <cerrno>
#include <cmath>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <memory>
#include <mutex>
#include <string>
#include <type_traits>
#include <vector>

namespace {
using Str = std::string;
struct BadArg {};
void check(napi_status s) { if (s != napi_ok) throw BadArg{}; }
napi_value str(napi_env e, const Str &s) { napi_value v; check(napi_create_string_utf8(e,s.data(),s.size(),&v)); return v; }
napi_value num(napi_env e, double n) { napi_value v; check(napi_create_double(e,n,&v)); return v; }
napi_value boolean(napi_env e, bool b) { napi_value v; check(napi_get_boolean(e,b,&v)); return v; }
napi_value none(napi_env e) { napi_value v; check(napi_get_undefined(e,&v)); return v; }
Str take(char *p) {
    std::unique_ptr<char,decltype(&rc_ohos_string_free)> owner(p,rc_ohos_string_free);
    if (!p) throw BadArg{};
    return p;
}
struct Args {
    napi_env env;
    napi_value v[11]{};
    size_t n=11;
    Args(napi_env e, napi_callback_info info) : env(e) { check(napi_get_cb_info(e,info,&n,v,nullptr,nullptr)); }
    napi_value at(size_t i) const { if (i>=n) throw BadArg{}; return v[i]; }
    Str s(size_t i) const {
        size_t len; auto a=at(i); check(napi_get_value_string_utf8(env,a,nullptr,0,&len));
        Str value(len+1,0); check(napi_get_value_string_utf8(env,a,value.data(),value.size(),&len));
        value.resize(len);
        if (value.find('\0') != Str::npos) throw BadArg{}; // C ABI takes NUL-terminated text
        return value;
    }
    bool b(size_t i) const { bool x; check(napi_get_value_bool(env,at(i),&x)); return x; }
    double d(size_t i) const {
        double x; check(napi_get_value_double(env,at(i),&x)); if (!std::isfinite(x)) throw BadArg{}; return x;
    }
    static double integral(double x,double lo,double hi) {
        if (std::trunc(x)!=x || x<lo || x>hi) throw BadArg{};
        return x;
    }
    int32_t i32(size_t i) const { return static_cast<int32_t>(integral(d(i),INT32_MIN,INT32_MAX)); }
    uint8_t byte(size_t i) const { return static_cast<uint8_t>(integral(d(i),0,255)); }
    uint64_t token(size_t i) const { return static_cast<uint64_t>(integral(d(i),0,9007199254740991.0)); }
    uint64_t id(size_t i) const {
        auto value=s(i);
        if (value.empty() || value.find_first_not_of("0123456789")!=Str::npos) throw BadArg{};
        errno=0;
        auto n=std::strtoull(value.c_str(),nullptr,10);
        if (errno==ERANGE || n==0) throw BadArg{};
        return n;
    }
};
Str json(const char *text) {
    if (!text) return "\"\"";
    Str out="\"";
    constexpr char hex[]="0123456789abcdef";
    for (const unsigned char *s=reinterpret_cast<const unsigned char*>(text); *s; ++s) {
        if (*s=='"' || *s=='\\') { out+='\\'; out+=char(*s); }
        else if (*s<32) { out+="\\u00"; out+=hex[*s>>4]; out+=hex[*s&15]; }
        else out+=char(*s);
    }
    return out+'"';
}
Str json(bool b) { return b ? "true":"false"; }
template<class T,typename std::enable_if<std::is_integral<T>::value,int>::type=0>
Str json(T n) { return std::to_string(n); }
struct Field { const char *name; Str value; };
Str object(std::initializer_list<Field> fields) {
    Str s="{";
    for (auto &f:fields) { if(s.size()>1) s+=','; s+='"'; s+=f.name; s+="\":"; s+=f.value; }
    return s+"}";
}
struct Message { Str kind, payload; uint64_t token{}; std::vector<uint8_t> bytes; };
struct Channel {
    napi_env env;
    napi_threadsafe_function fn{};
    std::atomic<bool> live{true}, cursorQueued{};
    Str cursor;
};
std::mutex channelLock;
Channel *events{}, *binary{};
void callJs(napi_env e, napi_value cb, void *context, void *data) {
    auto &c=*static_cast<Channel*>(context);
    std::unique_ptr<Message> m(static_cast<Message*>(data)); // null is a coalesced cursor wake
    if (!e || !cb || !c.live) return;
    try {
        napi_value args[4]; size_t argc=1;
        if (!m) {
            Str snapshot;
            { std::lock_guard<std::mutex> g(channelLock); snapshot.swap(c.cursor); c.cursorQueued=false; }
            args[0]=str(e,snapshot);
        } else if (m->kind.empty()) args[0]=str(e,m->payload);
        else {
            argc=4; args[0]=str(e,m->kind); args[1]=num(e,m->token); args[2]=str(e,m->payload);
            void *dst; check(napi_create_arraybuffer(e,m->bytes.size(),&dst,&args[3]));
            if (!m->bytes.empty()) memcpy(dst,m->bytes.data(),m->bytes.size());
        }
        napi_value result; napi_call_function(e,none(e),cb,argc,args,&result);
    } catch (BadArg&) { napi_throw_error(e,nullptr,"Failed to deliver native event"); }
}
void clear(Channel *&slot, napi_env e=nullptr) {
    if (!slot || (e && e!=slot->env)) return;
    auto *old=slot; slot=nullptr; old->live=false;
    napi_release_threadsafe_function(old->fn,napi_tsfn_abort);
}
void clearBoth(napi_env e) { std::lock_guard<std::mutex> g(channelLock); clear(events,e); clear(binary,e); }
void install(napi_env e, napi_value cb, Channel *&slot) {
    napi_valuetype type; check(napi_typeof(e,cb,&type)); if (type!=napi_function) throw BadArg{};
    auto c=std::make_unique<Channel>(); c->env=e;
    auto finish=[](napi_env,void *p,void*) { delete static_cast<Channel*>(p); };
    check(napi_create_threadsafe_function(e,cb,nullptr,str(e,"rc events"),0,1,c.get(),finish,c.get(),callJs,&c->fn));
    napi_unref_threadsafe_function(e,c->fn);
    std::lock_guard<std::mutex> g(channelLock); clear(slot); slot=c.release();
}
void push(Str payload, bool cursor=false) {
    std::lock_guard<std::mutex> g(channelLock);
    if (!events) return;
    if (cursor) {
        events->cursor=std::move(payload);
        if (!events->cursorQueued.exchange(true) &&
            napi_call_threadsafe_function(events->fn,nullptr,napi_tsfn_nonblocking)!=napi_ok) events->cursorQueued=false;
    } else {
        auto m=std::make_unique<Message>(); m->payload=std::move(payload);
        if (napi_call_threadsafe_function(events->fn,m.get(),napi_tsfn_nonblocking)==napi_ok) m.release();
    }
}
void bytes(const char *kind,uint64_t t,Str meta,const uint8_t *p,size_t len) {
    std::lock_guard<std::mutex> g(channelLock);
    if (!binary) return;
    auto m=std::make_unique<Message>(); m->kind=kind; m->token=t; m->payload=std::move(meta);
    if (len) m->bytes.assign(p,p+len);
    if (napi_call_threadsafe_function(binary->fn,m.get(),napi_tsfn_nonblocking)==napi_ok) m.release();
}

// A rejected connect must not mute the existing session. Start media on the
// engine's matching "connecting" callback, which precedes its frame worker.
std::mutex sessionLock;
uint64_t requestedToken{};
uint64_t lastMonitorToken{};
int32_t lastMonitorIndex{-1};
uint64_t expect(uint64_t token) {
    std::lock_guard<std::mutex> lock(sessionLock);
    auto previous=requestedToken; requestedToken=token; return previous;
}
RcOhosCallbacks callbacks() {
    RcOhosCallbacks c{};
    c.on_devices_updated=[](void *, const char *devices_json) {
        push(object({{"type",json("devicesUpdated")}, {"devicesJson",json(devices_json)}}));
    };
    c.on_session_state=[](void *, uint64_t session_token, const char *state, const char *message) {
        {
            std::lock_guard<std::mutex> lock(sessionLock);
            if (state && !strcmp(state,"connecting") && session_token==requestedToken && session_token) {
                lastMonitorToken = session_token;
                lastMonitorIndex = -1;
                media::begin(session_token);
            } else if (state && (!strcmp(state,"error") || !strcmp(state,"disconnected"))) {
                if (requestedToken==session_token) requestedToken=0;
                if (lastMonitorToken==session_token) { lastMonitorToken=0; lastMonitorIndex=-1; }
                media::end(session_token);
            }
        }
        push(object({{"type",json("sessionState")}, {"sessionToken",json(session_token)}, {"state",json(state)}, {"message",json(message)}}));
    };
    c.on_stream_info=[](void *, uint64_t session_token, int32_t width, int32_t height, const char *encoder, int32_t fps, int32_t max_kbps) {
        push(object({{"type",json("streamInfo")}, {"sessionToken",json(session_token)}, {"width",json(width)}, {"height",json(height)}, {"encoder",json(encoder)}, {"fps",json(fps)}, {"maxKbps",json(max_kbps)}}));
    };
    c.on_monitors=[](void *, uint64_t session_token, const char *monitors_json, int32_t current_index) {
        bool switched = false;
        {
            std::lock_guard<std::mutex> lock(sessionLock);
            if (session_token && session_token == requestedToken) {
                if (lastMonitorToken == session_token && lastMonitorIndex >= 0 && lastMonitorIndex != current_index)
                    switched = true;
                lastMonitorToken = session_token;
                lastMonitorIndex = current_index;
            }
        }
        if (switched) media::markStreamSwitch(session_token);
        push(object({{"type",json("monitors")}, {"sessionToken",json(session_token)}, {"monitorsJson",json(monitors_json)}, {"currentIndex",json(current_index)}}));
    };
    c.on_windows=[](void *, uint64_t session_token, const char *windows_json) {
        push(object({{"type",json("windows")}, {"sessionToken",json(session_token)}, {"windowsJson",json(windows_json)}}));
    };
    c.on_app_icon=[](void *, uint64_t session_token, const char *app_key, const uint8_t *png, size_t len) {
        bytes("appIcon",session_token,object({{"appKey",json(app_key)}}),png,len);
    };
    c.on_window_thumb=[](void *, uint64_t session_token, uint64_t hwnd, const uint8_t *png, size_t len) {
        bytes("windowThumb",session_token,object({{"hwnd",json(std::to_string(hwnd).c_str())}}),png,len);
    };
    c.on_stats=[](void *, uint64_t session_token, int32_t fps, int32_t kbps, int32_t rtt_ms, const char *path_kind) {
        push(object({{"type",json("stats")}, {"sessionToken",json(session_token)}, {"fps",json(fps)}, {"kbps",json(kbps)}, {"rttMs",json(rtt_ms)}, {"pathKind",json(path_kind)}}));
    };
    c.on_hint=[](void *, uint64_t session_token, int32_t code, const char *message) {
        push(object({{"type",json("hint")}, {"sessionToken",json(session_token)}, {"code",json(code)}, {"message",json(message)}}));
    };
    c.on_notice=[](void *, uint64_t session_token, const char *message) {
        OH_LOG_Print(LOG_APP, LOG_INFO, 0x00FF, "RcBridge", "notice(%{public}llu): %{public}s",
            static_cast<unsigned long long>(session_token), message ? message : "");
        push(object({{"type",json("notice")}, {"sessionToken",json(session_token)}, {"message",json(message)}}));
    };
    c.on_cursor_shape=[](void *, uint64_t session_token, int32_t id, int32_t width, int32_t height, int32_t disp_w, int32_t disp_h, int32_t hot_x, int32_t hot_y, const uint8_t *rgba, size_t len) {
        bytes("cursorShape",session_token,object({{"id",json(id)}, {"width",json(width)}, {"height",json(height)}, {"dispW",json(disp_w)}, {"dispH",json(disp_h)}, {"hotX",json(hot_x)}, {"hotY",json(hot_y)}}),rgba,len);
    };
    c.on_cursor_use=[](void *, uint64_t session_token, int32_t id) {
        push(object({{"type",json("cursorUse")}, {"sessionToken",json(session_token)}, {"id",json(id)}}));
    };
    c.on_cursor_hidden=[](void *, uint64_t session_token) {
        push(object({{"type",json("cursorHidden")}, {"sessionToken",json(session_token)}}));
    };
    c.on_cursor_meta=[](void *, uint64_t session_token, int32_t kind) {
        push(object({{"type",json("cursorMeta")}, {"sessionToken",json(session_token)}, {"kind",json(kind)}}));
    };
    c.on_cursor_pos=[](void *, uint64_t session_token, bool visible, int32_t x, int32_t y) {
        push(object({{"type",json("cursorPos")}, {"sessionToken",json(session_token)}, {"visible",json(visible)}, {"x",json(x)}, {"y",json(y)}}),true);
    };
    c.on_ime_target=[](void *, uint64_t session_token, uint64_t seq, uint64_t field) {
        const uint64_t safe_field = field == 0 ? 0 : ((field & 0x1fffffffffffffULL) | 1ULL);
        push(object({{"type",json("imeTarget")}, {"sessionToken",json(session_token)}, {"seq",json(seq)}, {"field",json(safe_field)}}));
    };
    c.on_relative_mouse=[](void *, uint64_t session_token, bool active) {
        push(object({{"type",json("relativeMouse")}, {"sessionToken",json(session_token)}, {"active",json(active)}}));
    };
    c.on_touch_capability=[](void *, uint64_t session_token, bool supported) {
        push(object({{"type",json("touchCapability")}, {"sessionToken",json(session_token)}, {"supported",json(supported)}}));
    };
    c.on_host_mac=[](void *, uint64_t session_token, bool mac) {
        push(object({{"type",json("hostMac")}, {"sessionToken",json(session_token)}, {"mac",json(mac)}}));
    };
    c.on_vdriver_status=[](void *, uint64_t session_token, int32_t status, const char *error) {
        push(object({{"type",json("vdriverStatus")}, {"sessionToken",json(session_token)}, {"status",json(status)}, {"error",json(error)}}));
    };
    c.on_vdisplay_error=[](void *, uint64_t session_token, const char *message) {
        push(object({{"type",json("vdisplayError")}, {"sessionToken",json(session_token)}, {"message",json(message)}}));
    };
    c.on_gamepad_rumble=[](void *, uint64_t session_token, int32_t slot, int32_t large_motor, int32_t small_motor) {
        push(object({{"type",json("gamepadRumble")}, {"sessionToken",json(session_token)}, {"slot",json(slot)}, {"largeMotor",json(large_motor)}, {"smallMotor",json(small_motor)}}));
    };
    c.on_gamepad_driver_status=[](void *, uint64_t session_token, int32_t status, const char *error) {
        push(object({{"type",json("gamepadDriverStatus")}, {"sessionToken",json(session_token)}, {"status",json(status)}, {"error",json(error)}}));
    };
    c.on_privacy_screen_state=[](void *, uint64_t session_token, bool on, const char *error, bool allowed, bool physical) {
        push(object({{"type",json("privacyScreenState")}, {"sessionToken",json(session_token)}, {"on",json(on)}, {"error",json(error)}, {"allowed",json(allowed)}, {"physical",json(physical)}}));
    };
    c.on_lock_state=[](void *, uint64_t session_token, bool locked, bool can_unlock) {
        if (locked) media::invalidatePicture(session_token);
        push(object({{"type",json("lockState")}, {"sessionToken",json(session_token)}, {"locked",json(locked)}, {"canUnlock",json(can_unlock)}}));
    };
    c.on_unlock_result=[](void *, uint64_t session_token, bool ok, int32_t reason) {
        push(object({{"type",json("unlockResult")}, {"sessionToken",json(session_token)}, {"ok",json(ok)}, {"reason",json(reason)}}));
    };
    c.on_vdisplay_pref=[](void *, uint64_t session_token, const char *pref_json) {
        push(object({{"type",json("vdisplayPref")}, {"sessionToken",json(session_token)}, {"prefJson",json(pref_json)}}));
    };
    c.on_route_changed=[](void *, uint64_t session_token, bool relay_only) {
        push(object({{"type",json("routeChanged")}, {"sessionToken",json(session_token)}, {"relayOnly",json(relay_only)}}));
    };
    c.on_video_frame=media::video;
    c.on_audio_state=[](void *, uint64_t session_token, const char *audio_json) {
        push(object({{"type",json("audioState")}, {"sessionToken",json(session_token)}, {"audioJson",json(audio_json)}}));
    };
    c.on_audio_pcm=media::pcm;
    c.on_clipboard=[](void *, uint64_t session_token, uint8_t format, const uint8_t *data, size_t len) {
        bytes("clipboard",session_token,object({{"format",json(format)}}),data,len);
    };
    c.on_file_pending=[](void *, const char *payload) {
        push(object({{"type",json("filePending")}, {"json",json(payload)}}));
    };
    c.on_file_transfers_updated=[](void *, const char *payload) {
        push(object({{"type",json("fileTransfersUpdated")}, {"json",json(payload)}}));
    };
    return c;
}

struct Diagnosis { Str info,platform,result; napi_deferred promise{}; napi_async_work work{}; bool failed{}; };
napi_value diagnose(Args &a) {
    auto e=a.env;
    auto job=std::make_unique<Diagnosis>();
    job->info=a.s(0); job->platform=a.s(1);
    napi_value promise; check(napi_create_promise(e,&job->promise,&promise));
    auto run=[](napi_env,void *data) {
        auto &j=*static_cast<Diagnosis*>(data);
        try { j.result=take(rc_ohos_diagnose_network(j.info.c_str(),j.platform.c_str())); }
        catch (...) { j.failed=true; }
    };
    auto done=[](napi_env e,napi_status status,void *data) {
        std::unique_ptr<Diagnosis> j(static_cast<Diagnosis*>(data));
        if (e) {
            napi_value value;
            if (status==napi_ok && !j->failed &&
                napi_create_string_utf8(e,j->result.data(),j->result.size(),&value)==napi_ok)
                napi_resolve_deferred(e,j->promise,value);
            else {
                napi_create_string_utf8(e,"Network diagnosis failed",NAPI_AUTO_LENGTH,&value);
                napi_reject_deferred(e,j->promise,value);
            }
            napi_delete_async_work(e,j->work);
        }
    };
    check(napi_create_async_work(e,nullptr,str(e,"diagnoseNetwork"),run,done,job.get(),&job->work));
    auto status=napi_queue_async_work(e,job->work);
    if (status!=napi_ok) { napi_delete_async_work(e,job->work); check(status); }
    job.release(); return promise;
}
struct PasteCodeJob { Str text,result; napi_deferred promise{}; napi_async_work work{}; bool failed{}; };
napi_value pasteCode(Args &a) {
    auto e=a.env;
    auto job=std::make_unique<PasteCodeJob>();
    job->text=a.s(0);
    napi_value promise; check(napi_create_promise(e,&job->promise,&promise));
    auto run=[](napi_env,void *data) {
        auto &j=*static_cast<PasteCodeJob*>(data);
        try { j.result=take(rc_ohos_paste_code(j.text.c_str())); }
        catch (...) { j.failed=true; }
    };
    auto done=[](napi_env e,napi_status status,void *data) {
        std::unique_ptr<PasteCodeJob> j(static_cast<PasteCodeJob*>(data));
        if (e) {
            napi_value value;
            if (status==napi_ok && !j->failed &&
                napi_create_string_utf8(e,j->result.data(),j->result.size(),&value)==napi_ok)
                napi_resolve_deferred(e,j->promise,value);
            else {
                napi_create_string_utf8(e,"Paste code failed",NAPI_AUTO_LENGTH,&value);
                napi_reject_deferred(e,j->promise,value);
            }
            napi_delete_async_work(e,j->work);
        }
    };
    check(napi_create_async_work(e,nullptr,str(e,"pasteCode"),run,done,job.get(),&job->work));
    auto status=napi_queue_async_work(e,job->work);
    if (status!=napi_ok) { napi_delete_async_work(e,job->work); check(status); }
    job.release(); return promise;
}
napi_value mediaStats(napi_env e) {
    auto s=media::stats(); napi_value obj; check(napi_create_object(e,&obj));
    auto set=[&](const char *key,napi_value v){check(napi_set_named_property(e,obj,key,v));};
    set("decodedFrames",num(e,s.decoded)); set("droppedFrames",num(e,s.dropped));
    set("decodeErrors",num(e,s.errors)); set("audioUnderruns",num(e,s.underruns));
    set("codec",str(e,s.codec<0 ? "" : (s.codec ? "HEVC" : "H.264")));
    set("hardware",boolean(e,s.hardware)); return obj;
}
void touch(Args &a) {
    auto arr=a.at(0); bool isArray; check(napi_is_array(a.env,arr,&isArray)); if (!isArray) throw BadArg{};
    uint32_t n; check(napi_get_array_length(a.env,arr,&n));
    if (n>10*4 || n%4) throw BadArg{}; // MAX_TOUCH_CONTACTS, four words per contact
    std::vector<int32_t> words; words.reserve(n);
    for (uint32_t i=0;i<n;++i) {
        napi_value item; double d;
        check(napi_get_element(a.env,arr,i,&item)); check(napi_get_value_double(a.env,item,&d));
        words.push_back(static_cast<int32_t>(Args::integral(d,INT32_MIN,INT32_MAX)));
    }
    rc_ohos_send_touch_frame(words.data(),words.size());
}
void pasteText(Args &a) {
    auto s=a.s(0); rc_ohos_send_clipboard(1,reinterpret_cast<const uint8_t*>(s.data()),s.size());
}
void pasteImage(Args &a) {
    void *p; size_t len; check(napi_get_arraybuffer_info(a.env,a.at(0),&p,&len));
    rc_ohos_send_clipboard(2,static_cast<const uint8_t*>(p),len);
}

napi_value connect(Args &a) {
    auto peer=a.s(0), display=a.s(10);
    auto w=a.i32(1), h=a.i32(2), fps=a.i32(3);
    auto relay=a.b(4); auto sw=a.i32(5), sh=a.i32(6), hz=a.i32(7);
    auto watch=a.byte(8); auto token=a.token(9); if (!token) throw BadArg{};
    auto previous=expect(token);
    auto result=take(rc_ohos_connect(peer.c_str(),w,h,fps,relay,sw,sh,hz,watch,token,display.empty()?nullptr:display.c_str()));
    if (!result.empty()) {
        std::lock_guard<std::mutex> lock(sessionLock);
        if (requestedToken==token) requestedToken=previous;
    }
    return str(a.env,result);
}
#define METHOD(name, expr) {#name,nullptr,[](napi_env e,napi_callback_info info)->napi_value { \
    try { Args a(e,info); return expr; } \
    catch (BadArg&) { napi_throw_type_error(e,nullptr,"Invalid argument or N-API failure: " #name); } \
    catch (const std::exception &ex) { napi_throw_error(e,nullptr,ex.what()); } return nullptr; \
},nullptr,nullptr,nullptr,napi_default,nullptr}

napi_value moduleInit(napi_env e,napi_value exports) {
    static const napi_property_descriptor entries[] = {
        METHOD(init, str(e,take(rc_ohos_init(a.s(0).c_str(),a.s(1).c_str(),callbacks())))),
        METHOD(setEventHandler, (install(e,a.at(0),events),none(e))),
        METHOD(setBinaryHandler, (install(e,a.at(0),binary),none(e))),
        METHOD(clearEventHandlers, (clearBoth(e),none(e))),
        METHOD(attachSurface, boolean(e,media::attach(a.id(0)))),
        METHOD(detachSurface, (media::detach(a.id(0)),none(e))),
        METHOD(setSurfaceSize, (media::size(a.id(0),a.i32(1),a.i32(2)),none(e))),
        METHOD(getMediaStats, mediaStats(e)),
        METHOD(setDnsServers, (rc_ohos_set_dns_servers(a.s(0).c_str()),none(e))),
        METHOD(setBroadcasts, (rc_ohos_set_broadcasts(a.s(0).c_str()),none(e))),
        METHOD(setLocalSubnets, (rc_ohos_set_local_subnets(a.s(0).c_str()),none(e))),
        METHOD(networkChanged, (rc_ohos_network_changed(),none(e))),
        METHOD(onForeground, (rc_ohos_on_foreground(),media::pause(false),none(e))),
        METHOD(onBackground, (media::pause(true),rc_ohos_on_background(),none(e))),
        METHOD(diagnoseNetwork, diagnose(a)),
        METHOD(setDeviceName, (rc_ohos_set_device_name(a.s(0).c_str()),none(e))),
        METHOD(setLanguage, (rc_ohos_set_language(a.s(0).c_str()),none(e))),
        METHOD(setSelfForm, (rc_ohos_set_self_form(a.i32(0)),none(e))),
        METHOD(renameDevice, (rc_ohos_rename_device(a.s(0).c_str(),a.s(1).c_str()),none(e))),
        METHOD(triggerScan, (rc_ohos_trigger_scan(),none(e))),
        METHOD(pasteCode, pasteCode(a)),
        METHOD(decodeRoom, str(e,take(rc_ohos_decode_room(a.s(0).c_str())))),
        METHOD(setEasyTier, boolean(e,rc_ohos_set_easytier(a.s(0).c_str()))),
        METHOD(setPrimaryRelay, (rc_ohos_set_primary_relay(a.s(0).c_str()),none(e))),
        METHOD(removeOwnRelay, (rc_ohos_remove_own_relay(a.s(0).c_str()),none(e))),
        METHOD(rememberDevice, (rc_ohos_remember_device(a.s(0).c_str()),none(e))),
        METHOD(forgetDevice, (rc_ohos_forget_device(a.s(0).c_str()),none(e))),
        METHOD(agreeRemember, (rc_ohos_agree_remember(a.s(0).c_str()),none(e))),
        METHOD(refuseRemember, (rc_ohos_refuse_remember(a.s(0).c_str()),none(e))),
        METHOD(cancelRemember, (rc_ohos_cancel_remember(a.s(0).c_str()),none(e))),
        METHOD(retryDevice, (rc_ohos_retry_device(a.s(0).c_str()),none(e))),
        METHOD(hasHevcHwDecoder, boolean(e,media::hasHevcHwDecoder())),
        METHOD(setHevcSupported, (rc_ohos_set_hevc_supported(a.b(0)),none(e))),
        METHOD(fallbackToH264, boolean(e,rc_ohos_fallback_to_h264(a.token(0)))),
        METHOD(connect, connect(a)),
        METHOD(confirmInitialDisplay, boolean(e,rc_ohos_confirm_initial_display(a.token(0)))),
        METHOD(setRelayOnly, (rc_ohos_set_relay_only(a.b(0)),none(e))),
        METHOD(disconnect, (expect(0),media::end(0),rc_ohos_disconnect(),none(e))),
        METHOD(selectMonitor, ([&]{ auto idx=a.i32(0); media::markStreamSwitch(); rc_ohos_select_monitor(idx); return none(e); }())),
        METHOD(setMonitorDpi, (rc_ohos_set_monitor_dpi(a.s(0).c_str(),a.i32(1)),none(e))),
        METHOD(setRememberMonitorDpi, (rc_ohos_set_remember_monitor_dpi(a.s(0).c_str(),a.token(1),a.b(2)),none(e))),
        METHOD(setWatchWindows, (rc_ohos_set_watch_windows(a.byte(0)),none(e))),
        METHOD(focusWindow, (rc_ohos_focus_window(a.id(0)),none(e))),
        METHOD(focusWindowForPreview, (rc_ohos_focus_window_for_preview(a.token(0),a.id(1)),none(e))),
        METHOD(finishLivePreviewFocus, (rc_ohos_finish_live_preview_focus(a.token(0)),none(e))),
        METHOD(moveWindowToMonitor, (rc_ohos_move_window_to_monitor(a.id(0),a.i32(1)),none(e))),
        METHOD(createVirtualDisplay, (rc_ohos_create_virtual_display(a.s(0).c_str(),a.b(1),a.i32(2),a.i32(3),a.i32(4),a.b(5),a.b(6)),none(e))),
        METHOD(closeVirtualDisplay, (rc_ohos_close_virtual_display(a.s(0).c_str()),none(e))),
        METHOD(installVirtualDisplayDriver, (rc_ohos_install_virtual_display_driver(),none(e))),
        METHOD(installGamepadDriver, (rc_ohos_install_gamepad_driver(),none(e))),
        METHOD(setPrivacyScreen, (rc_ohos_set_privacy_screen(a.b(0)),none(e))),
        METHOD(setAutoPrivacy, (rc_ohos_set_auto_privacy(a.s(0).c_str(),a.token(1),a.b(2)),none(e))),
        METHOD(setPrivacyOverlay, (rc_ohos_set_privacy_overlay(a.s(0).c_str(),a.token(1),a.b(2)),none(e))),
        METHOD(setLockOnDisconnect, (rc_ohos_set_lock_on_disconnect(a.s(0).c_str(),a.token(1),a.b(2)),none(e))),
        METHOD(sendLockOnDisconnect, (rc_ohos_send_lock_on_disconnect(a.s(0).c_str(),a.token(1),a.b(2)),none(e))),
        METHOD(requestKeyframe, (rc_ohos_request_keyframe(),none(e))),
        METHOD(setQuality, (rc_ohos_set_quality(a.i32(0),a.i32(1),a.i32(2),a.i32(3),a.i32(4),a.b(5),a.b(6)),none(e))),
        METHOD(setAudioEnabled, (rc_ohos_set_audio_enabled(a.b(0)),none(e))),
        METHOD(setAudioDeviceRate, (rc_ohos_set_audio_device_rate(a.i32(0)),none(e))),
        METHOD(toggleAudioEnabled, (rc_ohos_toggle_audio_enabled(),none(e))),
        METHOD(setAudioVolume, (rc_ohos_set_audio_volume(a.i32(0),a.b(1)),none(e))),
        METHOD(setHostAudioVolume, (rc_ohos_set_host_audio_volume(a.i32(0),a.b(1)),none(e))),
        METHOD(toggleHostAudioMute, (rc_ohos_toggle_host_audio_mute(),none(e))),
        METHOD(setAudioOptions, (rc_ohos_set_audio_options(a.b(0),a.i32(1)),none(e))),
        METHOD(sendMouseMove, (rc_ohos_send_mouse_move(a.i32(0),a.i32(1)),none(e))),
        METHOD(sendMouseDelta, (rc_ohos_send_mouse_delta(a.i32(0),a.i32(1)),none(e))),
        METHOD(sendMouseButton, (rc_ohos_send_mouse_button(a.i32(0),a.b(1)),none(e))),
        METHOD(sendTouchFrame, (touch(a),none(e))),
        METHOD(sendPen, (rc_ohos_send_pen(a.i32(0),a.i32(1),a.i32(2),a.i32(3),a.i32(4),a.i32(5),a.i32(6)),none(e))),
        METHOD(sendGamepadState, (rc_ohos_send_gamepad_state(a.i32(0),a.i32(1),a.i32(2),a.i32(3),a.i32(4),a.i32(5),a.i32(6),a.i32(7),a.i32(8)),none(e))),
        METHOD(sendWheel, (rc_ohos_send_wheel(a.i32(0),a.b(1)),none(e))),
        METHOD(sendKey, (rc_ohos_send_key(a.i32(0),a.b(1)),none(e))),
        METHOD(sendText, (rc_ohos_send_text(a.s(0).c_str()),none(e))),
        METHOD(imeTapUp, (rc_ohos_ime_tap_up(a.token(0),a.token(1)),none(e))),
        METHOD(imeProbe, (rc_ohos_ime_probe(a.token(0),a.i32(1),a.d(2),a.d(3)),none(e))),
        METHOD(sendUnlock, (rc_ohos_send_unlock(a.s(0).c_str(),a.b(1),a.b(2)),none(e))),
        METHOD(releaseAll, (rc_ohos_release_all(),none(e))),
        METHOD(sendClipboardText, (pasteText(a),none(e))),
        METHOD(sendClipboardImage, (pasteImage(a),none(e))),
        METHOD(sendFiles, boolean(e,rc_ohos_send_files(a.s(0).c_str()))),
        METHOD(sendFileText, boolean(e,rc_ohos_send_file_text(a.s(0).c_str()))),
        METHOD(pullFiles, boolean(e,rc_ohos_pull_files(a.s(0).c_str()))),
        METHOD(acceptFiles, boolean(e,rc_ohos_accept_files(a.s(0).c_str()))),
        METHOD(declineFiles, boolean(e,rc_ohos_decline_files(a.s(0).c_str()))),
    };
    if (napi_define_properties(e,exports,sizeof(entries)/sizeof(entries[0]),entries)!=napi_ok ||
        napi_add_env_cleanup_hook(e,[](void *p){clearBoth(static_cast<napi_env>(p));},e)!=napi_ok) return nullptr;
    return exports;
}
#undef METHOD
napi_module module={1,0,nullptr,moduleInit,"entry",nullptr,{}};
__attribute__((constructor)) void registerEntry() { napi_module_register(&module); }
} // namespace
