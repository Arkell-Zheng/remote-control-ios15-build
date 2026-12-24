//! What the lobby window works with: the node (in this process, or in the
//! service's helper over a pipe), the latest snapshot of it, and the session
//! windows this computer opened. The window only draws `Snap` and calls the
//! methods here.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use iroh::{EndpointId, SecretKey};

#[cfg(not(windows))]
use std::io::BufRead;
#[cfg(any(not(windows), test))]
use std::io::Write;
#[cfg(win_mac_desktop)]
use crate::host::HostArgs;
use crate::{files::api::{FileTransferHandle, FileUiEvent, TransferState}, install, log, net::{self, PathKind}, node};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snap {
    pub easytier: String,
    pub easytier_available: bool,
    pub me: String,
    /// The node runs in the service's helper.
    pub service: bool,
    /// Local hardware form factor (`rc_proto::proto::FORM_*`).
    pub form: u8,
    pub name: String,
    /// The name set in the settings (empty: the computer name).
    pub set_name: String,
    pub public: bool,
    pub lan: bool,
    /// The service's options.
    pub boot: bool,
    pub lock: bool,
    pub awake: bool,
    pub wake_display_on_connect: bool,
    pub language: crate::i18n::LangPref,
    pub theme: crate::theme::ThemePref,
    pub theme_axes: crate::theme::ThemeAxes,
    /// 只被控: no way of controlling other devices in the window.
    pub host_only: bool,
    /// User dismissed the lobby banner suggesting enabling Windows transparency effects.
    pub hide_trans_tip: bool,
    /// Show fleet management & batch deployment UI (enabled via `remote-control set fleet on`).
    pub fleet_mode: bool,
    pub file_save_dir: String,
    pub files_active: bool,
    pub files_supported: bool,
    /// Own relays, tried in turn.
    pub relays: Vec<Relay>,
    /// Configured preference, independent of probe/guest-list status.
    pub relay_primary: bool,
    pub hosting: Option<String>,
    pub asking: Option<String>,
    pub notice: Option<(String, String)>,
    pub suggest: Option<String>,
    pub codes: Vec<Code>,
    pub batch: Option<BatchSnap>,
    pub devs: Vec<Dev>,
    pub group_order: Vec<String>,
    pub vdriver: Option<VDriverSnap>,
    pub vdisplays: Vec<VDispSnap>,
    pub gdriver: Option<GDriverSnap>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GDriverSnap {
    /// "not_installed", "installing", "installed", or "failed".
    pub status: String,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchSnap {
    pub enrolled: usize,
    pub max_devices: usize,
    pub remaining_secs: u64,
    pub usable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VDriverSnap {
    /// Installer state, or the macOS local-only "unsupported"/"unavailable" capability.
    pub status: String,
    pub last_width: u16,
    pub last_height: u16,
    pub last_hz: u16,
    pub error: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VDispSnap {
    pub slot: u8,
    pub id: String,
    pub device_name: String,
    pub width: u16,
    pub height: u16,
    pub hz: u16,
    pub dpi_percent: u16,
    /// "persistent", "temporary", or "auto".
    pub kind: String,
    /// "local" or "remote".
    pub source_kind: String,
    pub source_name: String,
    pub expires_in_secs: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Relay {
    pub url: String,
    /// "home" (the primary, answering), "pdown" (the primary, not answering),
    /// "on" / "down" (another relay answering or not), "fail" (guest list) or "wait".
    pub state: String,
    /// With "pdown": the relay carrying the data meanwhile.
    pub via: String,
    /// The round trip of the node's last probe, if it answered.
    pub rtt_ms: Option<u32>,
}

/// How a message to the user feels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Info,
    Warn,
    Err,
}

#[derive(Clone, Debug)]
pub struct Note {
    pub tone: Tone,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub token: String,
    pub age_s: u64,
    pub text: String,
}

// Ages only drive the visible countdown. All other fields, including code
// replacement/expiry and incoming requests, must still wake the tray.
fn preserve_hidden_code_ages(next: &mut Snap, current: &Snap, visible: bool) {
    if !visible {
        for (new, old) in next.codes.iter_mut().zip(&current.codes) {
            if new.token == old.token { new.age_s = old.age_s; }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    Checking,
    Online { rtt_ms: f64, path: PathKind },
    Offline,
    Unreachable,
    Refused(u8),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dev {
    pub id: EndpointId,
    pub listed: bool,
    pub auto: bool,
    /// Met this run: "lan", "code" or "-".
    pub met: String,
    pub status: Status,
    pub on_lan: bool,
    pub name: String,
    pub ask: Ask,
    pub phone: bool,
    pub platform: u8,
    pub form: u8,
    /// App version reported by the peer in MeetHi/MeetWelcome (empty for older peers).
    pub version: String,
    /// Optional user-defined sidebar group name (empty = ungrouped).
    pub group: String,
}

impl Dev {
    // The controller's local auto-accept flag describes the opposite direction.
    pub fn can_remote_update(&self) -> bool {
        self.listed
            && !self.phone
            && matches!(self.platform, rc_proto::proto::PLATFORM_WINDOWS | rc_proto::proto::PLATFORM_MACOS)
    }

    /// Online sends now, offline queues only for My Devices. None disables submission.
    pub(super) fn send_online(&self) -> Option<bool> {
        let online = matches!(self.status, Status::Online { .. });
        (online || self.listed && self.auto).then_some(online)
    }
}

/// A request to remember each other, while it waits for an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    None,
    /// This computer asked.
    Out,
    /// The other side asked.
    In,
}

/// Built with `--features preview`: see `Cargo.toml`.
pub const PREVIEW: bool = cfg!(feature = "preview");

/// The preview's made-up devices, one of each kind the list draws.
fn preview_snap() -> String {
    let id = |n: u8| SecretKey::from_bytes(&[n; 32]).public();
    let mut t = format!("me\t{}\t0\t{}\n", id(9), crate::discovery::local_device_form());
    t.push_str("settings\t主力机\t主力机\t1\t1\t0\t0\t0\tzh\t0\tauto\t0\t\t0\t\t0\t1\n");
    t.push_str("easytier\t运行中 · 2 个节点，其中 1 个直连\t1\n");
    t.push_str("relay\thttps://relay-a.example.com\thome\t\t23\n");
    t.push_str("relay\thttps://relay-b.example.com\ton\t\t41\n");
    // (n, listed, auto, status, rtt, path, on_lan, name, ask, phone, form, group)
    let no_groups = std::env::var_os("RC_PREVIEW_NO_GROUPS").is_some();
    let devs = [
        (11, "1", "1", "online", "5.0", "1", "1", "主力台式机", "-", "0", "1", ""),
        (12, "1", "1", "online", "8.0", "1", "0", "随身笔记本", "-", "0", "2", ""),
        (2, "1", "1", "online", "12.0", "1", "0", "我的手机", "-", "1", "3", ""),
        (13, "1", "0", "online", "14.0", "1", "0", "朋友的笔记本", "-", "0", "2", ""),
        (14, "1", "0", "online", "28.0", "2", "0", "爸妈的电脑", "-", "0", "1", ""),
        (15, "1", "1", "offline", "0", "0", "0", "备用迷你主机", "-", "0", "1", ""),
        (16, "1", "0", "offline", "0", "0", "0", "同事的电脑", "-", "0", "1", ""),
        (1, "1", "1", "online", "9.0", "1", "0", "笔记本", "-", "0", "2", "公司"),
        (3, "1", "1", "online", "4.0", "1", "0", "无头服务器", "-", "0", "1", "家里"),
        (4, "1", "0", "online", "3.0", "1", "0", "台式机", "-", "0", "1", "公司"),
        (5, "1", "0", "unreachable", "0", "0", "0", "公司电脑", "-", "0", "1", "公司"),
        (6, "0", "0", "online", "1.0", "1", "1", "书房笔记本", "in", "0", "2", ""),
    ];
    // `RC_PREVIEW_EMPTY=1`: no devices (the empty page); `RC_PREVIEW_STATES=1`:
    // more of what a card can show (see `Backend::start`).
    if std::env::var_os("RC_PREVIEW_EMPTY").is_some() {
        return t;
    }
    for (n, listed, auto, st, rtt, path, lan, name, ask, phone, form, grp) in devs {
        let g = if no_groups { "" } else { grp };
        t.push_str(&format!("dev\t{}\t{listed}\t{auto}\tlan\t{st}\t{rtt}\t{path}\t{lan}\t{name}\t{ask}\t{phone}\t{form}\t\t0\t{g}\n", id(n)));
    }
    t.push_str(&format!("dev\t{}\t0\t0\troom\tonline\t18.0\t1\t0\t客厅电脑\t-\t0\t1\t\t0\t\n", id(10)));
    if std::env::var_os("RC_PREVIEW_STATES").is_some() {
        t.push_str(&format!("dev\t{}\t0\t0\tlan\tonline\t2.0\t1\t1\t会议室电脑\t-\t0\t1\t\t0\t\n", id(7)));
        let g = if no_groups { "" } else { "家里" };
        t.push_str(&format!("dev\t{}\t1\t0\tlan\toffline\t0\t0\t0\t旧笔记本\t-\t0\t2\t\t0\t{g}\n", id(8)));
        t.push_str("asking\t台式机\n");
        let (tok_a, txt_a) = preview_make_code([0xA1; 8]);
        let (tok_b, txt_b) = preview_make_code([0xB2; 8]);
        t.push_str(&format!("code\t{tok_a}\t40\t{txt_a}\n"));
        t.push_str(&format!("code\t{tok_b}\t900\t{txt_b}\n"));
    }
    t
}

/// Builds a structurally valid `rc1...` connection code for preview builds.
fn preview_make_code(token: [u8; 8]) -> (String, String) {
    let device = SecretKey::from_bytes(&[9; 32]).public();
    let code = rc_ident::conn_code::ConnCode {
        device,
        token,
        find: rc_ident::conn_code::Find::Public(0),
        addrs: vec!["192.168.1.42:51420".parse().unwrap()],
    };
    let mut tok_hex = String::with_capacity(16);
    for b in token {
        use std::fmt::Write;
        let _ = write!(&mut tok_hex, "{b:02x}");
    }
    (tok_hex, code.encode())
}

fn parse_snap(text: &str) -> Result<(Snap, bool, bool, bool)> {
    let mut s = Snap { wake_display_on_connect: true, ..Snap::default() };
    let mut has_lang = false;
    let mut has_theme = false;
    let mut has_axes = false;
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let width = match f[0] {
            "me" | "code" => 4, "settings" => 17, "dev" => 16, "batch" | "relay" => 5,
            "hosting" | "notice" | "easytier" | "gdriver" => 3, "asking" | "suggest" | "gen" | "group" => 2,
            "files-supported" | "files-active" | "file-text" => 1,
            "vdriver" => 6, "vdisp" => 12,
            tag => anyhow::bail!("unknown snapshot record: {tag}"),
        };
        anyhow::ensure!(f.len() == width && !line.contains('\r'), "invalid {} snapshot row", f[0]);
        let g = |i: usize| f[i].to_owned();
        match f[0] {
            "me" => {
                s.me = g(1);
                s.service = f[2] == "1";
                s.form = f[3].parse().unwrap_or(0);
            }
            "easytier" => {s.easytier = g(1); s.easytier_available = g(2) == "1";}
            "settings" => {
                s.name = g(1);
                s.set_name = g(2);
                let on = |i: usize| f[i] == "1";
                (s.public, s.lan) = (on(3), on(4));
                (s.boot, s.lock, s.awake) = (on(5), on(6), on(7));
                if !f[8].is_empty() {
                    s.language = crate::i18n::LangPref::parse(f[8]);
                    has_lang = true;
                }
                s.host_only = on(9);
                if !f[10].is_empty() {
                    s.theme = crate::theme::ThemePref::parse(f[10]);
                    has_theme = true;
                }
                s.hide_trans_tip = on(11);
                if let Some(a) = crate::theme::ThemeAxes::parse(f[12]) {
                    s.theme_axes = a;
                    has_axes = true;
                }
                s.fleet_mode = on(13);
                s.file_save_dir = g(14);
                s.relay_primary = on(15);
                s.wake_display_on_connect = on(16);
            }
            "relay" => s.relays.push(Relay { url: g(1), state: g(2), via: g(3), rtt_ms: f[4].parse().ok() }),
            "files-active" => s.files_active = true,
            "files-supported" => s.files_supported = true,
            "hosting" => s.hosting = Some(g(2)),
            "asking" => s.asking = Some(g(1)),
            "notice" => s.notice = Some((g(1), g(2))),
            "suggest" => s.suggest = Some(g(1)),
            "group" => s.group_order.push(g(1)),
            "code" => s.codes.push(Code { token: g(1), age_s: f[2].parse().unwrap_or(0), text: g(3) }),
            "batch" => {
                s.batch = Some(BatchSnap {
                    enrolled: f[1].parse().unwrap_or(0),
                    max_devices: f[2].parse().unwrap_or(0),
                    remaining_secs: f[3].parse().unwrap_or(0),
                    usable: f[4] == "1",
                });
            }
            "dev" => {
                let Ok(id) = f[1].parse() else { continue };
                let status = match f[5] {
                    "online" => Status::Online {
                        rtt_ms: f[6].parse().unwrap_or(0.0),
                        path: PathKind::from_code(f[7].parse().unwrap_or(0)),
                    },
                    "offline" => Status::Offline,
                    "unreachable" => Status::Unreachable,
                    s if s.starts_with("refused:") => Status::Refused(s[8..].parse().unwrap_or(1)),
                    _ => Status::Checking,
                };
                s.devs.push(Dev {
                    id,
                    listed: f[2] == "1",
                    auto: f[3] == "1",
                    met: g(4),
                    status,
                    on_lan: f[8] == "1",
                    name: g(9),
                    ask: match f[10] {
                        "out" => Ask::Out,
                        "in" => Ask::In,
                        _ => Ask::None,
                    },
                    phone: f[11] == "1",
                    form: f[12].parse().unwrap_or(0),
                    version: g(13),
                    platform: f[14].parse().unwrap_or(rc_proto::proto::PLATFORM_PC),
                    group: g(15),
                });
            }
            "vdriver" => {
                s.vdriver = Some(VDriverSnap {
                    status: g(1),
                    last_width: f[2].parse().unwrap_or(crate::vdisplay::DEFAULT_WIDTH),
                    last_height: f[3].parse().unwrap_or(crate::vdisplay::DEFAULT_HEIGHT),
                    last_hz: f[4].parse().unwrap_or(crate::vdisplay::DEFAULT_HZ),
                    error: g(5),
                });
            }
            "gdriver" => {
                s.gdriver = Some(GDriverSnap {
                    status: g(1),
                    error: g(2),
                });
            }
            "vdisp" => {
                let Ok(slot) = f[1].parse::<u8>() else { continue };
                s.vdisplays.push(VDispSnap {
                    slot,
                    id: g(2),
                    device_name: g(3),
                    width: f[4].parse().unwrap_or(0),
                    height: f[5].parse().unwrap_or(0),
                    hz: f[6].parse().unwrap_or(60),
                    dpi_percent: f[7].parse().unwrap_or(100),
                    kind: g(8),
                    source_kind: g(9),
                    source_name: g(10),
                    expires_in_secs: f.get(11).and_then(|v| v.parse::<u64>().ok()),
                });
            }
            _ => {}
        }
    }
    Ok((s, has_lang, has_theme, has_axes))
}

#[allow(dead_code)]
fn parse(text: &str) -> Snap {
    parse_snap(text).expect("valid snapshot fixture").0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
    Connecting,
    /// The other side's user is asked.
    Waiting,
    Connected,
    /// Only a public relay left: the picture is paused.
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionRoute {
    pub path: PathKind,
    /// Measured RTT in tenths of a millisecond (None when unmeasured/pending).
    pub rtt_tenths_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionInfo {
    pub state: SessionState,
    pub since: Instant,
    pub route: Option<SessionRoute>,
}

struct SessionEntry {
    name: String,
    state: SessionState,
    since: Instant,
    route: Option<SessionRoute>,
    #[cfg(not(windows))]
    child_pid: Option<u32>,
    #[cfg(windows)]
    viewer: Option<crate::window::ViewerWindowHandle>,
    cancelled: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum ViewerUpdate { Changed, Unchanged, Closed(String) }

impl SessionEntry {
    fn apply(&mut self, event: crate::view::ViewEvent) -> ViewerUpdate {
        use crate::view::ViewEvent::*;
        if self.cancelled { return ViewerUpdate::Unchanged; }
        match event {
            Route(path, rtt_tenths_ms) => {
                let route = Some(SessionRoute { path, rtt_tenths_ms });
                if self.route == route { return ViewerUpdate::Unchanged; }
                self.route = route;
            }
            Closed(why) => return ViewerUpdate::Closed(why),
            state => {
                self.state = match state {
                    Connecting => { self.route = None; SessionState::Connecting }
                    Waiting => SessionState::Waiting, Connected => SessionState::Connected, Paused => SessionState::Paused,
                    Route(..) | Closed(_) => unreachable!(),
                };
                self.since = Instant::now();
            }
        }
        ViewerUpdate::Changed
    }
}

/// A deletion that waits for its toast to go (or for the window/app to close).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undoable {
    Relay(String),
}

#[derive(Clone)]
struct WarmKey {
    device: EndpointId,
    policy: net::Relays,
    primary: Vec<iroh::RelayUrl>,
}

impl WarmKey {
    fn matches(&self, other: &Self) -> bool {
        self.device == other.device && self.policy == other.policy && self.primary == other.primary
    }
}

#[derive(Clone)]
pub(crate) struct OutboundEndpoint {
    pub(crate) endpoint: iroh::Endpoint,
    pub(crate) proof: String,
    pub(crate) borrowed: bool,
    pub(crate) reused: bool,
}

impl OutboundEndpoint {
    pub(crate) async fn close_owned(&self) {
        if !self.borrowed {
            let _ = tokio::time::timeout(Duration::from_secs(2), self.endpoint.close()).await;
        }
    }
}

struct WarmClientEndpoint {
    key: WarmKey,
    endpoint: iroh::Endpoint,
    proof: String,
    renewed: Instant,
    last_lease: Option<Instant>,
}

const WARM_IDLE: Duration = Duration::from_secs(30);

fn warm_idle(now: Instant, hidden_since: Option<Instant>, last_lease: Option<Instant>) -> bool {
    hidden_since.is_some_and(|hidden| now.saturating_duration_since(last_lease.map_or(hidden, |t| t.max(hidden))) >= WARM_IDLE)
}

fn take_idle_outbound(cache: &mut Option<WarmClientEndpoint>, users: &Arc<()>, now: Instant, hidden_since: Option<Instant>) -> Option<WarmClientEndpoint> {
    if Arc::strong_count(users) == 1 && cache.as_ref().is_some_and(|w| warm_idle(now, hidden_since, w.last_lease)) {
        cache.take()
    } else { None }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileRefresh { All, Tasks }

fn file_refresh_due(shown_changed: bool, now: Instant, next_tasks: Instant, next_all: Instant) -> Option<FileRefresh> {
    if shown_changed || now >= next_all { Some(FileRefresh::All) }
    else if now >= next_tasks { Some(FileRefresh::Tasks) }
    else { None }
}

fn prewarm_allowed(visible: bool, host_only: bool, has_consumer: bool) -> bool {
    visible && !host_only && has_consumer
}

const PROOF_RENEW: Duration = Duration::from_secs(10 * 3600);

impl WarmClientEndpoint {
    fn needs_renew_at(&self, now: Instant) -> bool { now.duration_since(self.renewed) >= PROOF_RENEW }

    fn uses_relay_proof(&self) -> bool {
        let mut policy = self.key.policy.clone();
        policy.token = Some(self.proof.clone());
        policy.has_auth_token_relays()
    }

    fn reusable(&self, key: &WarmKey, now: Instant) -> bool {
        self.key.matches(key) && !self.endpoint.is_closed() && !(self.needs_renew_at(now) && self.uses_relay_proof())
    }

    fn renew(&mut self, proof: String) -> Result<()> {
        anyhow::ensure!(!self.uses_relay_proof(), "relay credentials require a fresh endpoint");
        verify_issuer(self.endpoint.id(), &proof, self.key.device)?;
        self.proof = proof;
        self.renewed = Instant::now();
        Ok(())
    }

    fn borrow(&self, reused: bool) -> OutboundEndpoint {
        OutboundEndpoint { endpoint: self.endpoint.clone(), proof: self.proof.clone(), borrowed: true, reused }
    }
}

async fn bind_outbound<S, B>(
    key: &WarmKey,
    sign: impl Fn(EndpointId) -> S,
    bind: impl FnOnce(SecretKey, net::Relays, Vec<iroh::RelayUrl>) -> B,
) -> Result<(iroh::Endpoint, String)>
where
    S: std::future::Future<Output = Result<String>>,
    B: std::future::Future<Output = Result<iroh::Endpoint>>,
{
    let secret = SecretKey::generate();
    let proof = sign(secret.public()).await?;
    verify_issuer(secret.public(), &proof, key.device)?;
    let mut signed = key.policy.clone();
    signed.token = Some(proof.clone());
    let endpoint = bind(secret, signed, key.primary.clone()).await?;
    Ok((endpoint, proof))
}

async fn resolve_outbound<S, B>(
    cache: &mut Option<WarmClientEndpoint>, key: WarmKey, reusable: bool, now: Instant,
    sign: impl Fn(EndpointId) -> S, bind: impl FnOnce(SecretKey, net::Relays, Vec<iroh::RelayUrl>) -> B,
) -> Result<OutboundEndpoint>
where S: std::future::Future<Output = Result<String>>, B: std::future::Future<Output = Result<iroh::Endpoint>> {
    if reusable && let Some(w) = cache.as_mut().filter(|w| w.reusable(&key, now)) {
        if w.needs_renew_at(now) {
            let proof = sign(w.endpoint.id()).await?;
            w.renew(proof)?;
        }
        return Ok(w.borrow(true));
    }

    let (endpoint, proof) = bind_outbound(&key, sign, bind).await?;
    if reusable {
        let w = WarmClientEndpoint { key, endpoint, proof, renewed: Instant::now(), last_lease: None };
        let link = w.borrow(false);
        *cache = Some(w);
        Ok(link)
    } else {
        Ok(OutboundEndpoint { endpoint, proof, borrowed: false, reused: false })
    }
}

fn verify_issuer(session: EndpointId, proof: &str, device: EndpointId) -> Result<()> {
    anyhow::ensure!(!proof.is_empty() && crate::ident::identify(session, proof)? == device, "device identity changed");
    Ok(())
}

fn prewarm_policy(snap: &Snap) -> net::Relays {
    let own = snap_own_relays(snap);
    // Match `DialPlan::policy` / `Link::open`: public relays are omitted from
    // `theirs` (covered by `public: true`), so the pre-warmed `WarmKey` hits on
    // first dial in default public-relay mode.
    let theirs = own.clone();
    net::Relays { own, public: snap.public, theirs, token: None, keep: false }
}

fn snap_own_relays(snap: &Snap) -> Vec<iroh::RelayUrl> {
    let mut out = Vec::new();
    for group in &snap.relays {
        for raw in group.url.split(',') {
            if let Ok(url) = raw.trim().parse::<iroh::RelayUrl>()
                && !out.contains(&url)
            {
                out.push(url);
            }
        }
    }
    out
}

fn snap_primary_relays(snap: &Snap) -> Vec<iroh::RelayUrl> {
    if !snap.relay_primary {
        return Vec::new();
    }
    snap.relays
        .first()
        .map(|g| g.url.split(',').filter_map(|s| s.trim().parse::<iroh::RelayUrl>().ok()).collect())
        .unwrap_or_default()
}

#[cfg(windows)]
#[derive(Clone)]
pub(crate) struct ViewerSource {
    sh: Arc<Sh>,
    _outbound_user: Arc<()>,
    device: EndpointId,
}

#[cfg(windows)]
fn viewer_cacheable(confirmed: bool, relay_only: bool) -> bool {
    confirmed && !relay_only
}

#[cfg(windows)]
impl ViewerSource {
    pub(crate) async fn open(&self, policy: net::Relays, primary: Vec<iroh::RelayUrl>, relay_only: bool, confirmed: bool) -> Result<OutboundEndpoint> {
        let key = WarmKey { device: self.device, policy, primary };
        self.sh.outbound(key, !relay_only, viewer_cacheable(confirmed, relay_only)).await
    }

    pub(crate) async fn plan(&self, peer: EndpointId) -> Result<crate::view::DialPlan> {
        crate::view::DialPlan::from_node(&self.sh.request_async(format!("dial\t{peer}")).await?)
    }

    pub(crate) fn runtime(&self) -> &tokio::runtime::Runtime { &self.sh.rt }
    pub(crate) fn primary_relays(&self) -> Vec<iroh::RelayUrl> {
        snap_primary_relays(&self.sh.snap.lock().unwrap())
    }
    pub(crate) fn device(&self) -> EndpointId { self.device }
    pub(crate) fn local_reply(&self, request: &str) -> Result<String> {
        self.sh.request(request).map(|body| format!("ok\t{body}"))
    }
    pub(crate) fn confirms(&self, plan: &crate::view::DialPlan) -> bool { self.sh.confirms(plan, self.device) }
}

enum Mode {
    Local(node::Node, FileTransferHandle),
    /// The service's helper runs the node.
    Remote(FileTransferHandle),
    /// Neither (between the two, or the local node failed to start).
    Off,
}

fn queue_file_event(events: &mut Vec<FileUiEvent>, mut event: FileUiEvent) {
    if let FileUiEvent::Jobs { peer, jobs } = &mut event
        && let Some(index) = events.iter().position(|e| matches!(e, FileUiEvent::Jobs { peer: p, .. } if p == peer))
        && let FileUiEvent::Jobs { jobs: older, .. } = events.remove(index)
    {
        // A completed job disappears from the next snapshot; keep it until the UI reads it.
        for complete in older.into_iter().filter(|job| matches!(job.state, TransferState::Complete)) {
            if let Some(next) = jobs.iter_mut().find(|job| job.id == complete.id) {
                *next = complete;
            } else {
                jobs.push(complete);
            }
        }
    }
    events.push(event);
}

#[derive(Default)]
struct AutostartStatus {
    applied: Option<(bool, PathBuf)>,
    last_error: Option<(bool, PathBuf, String)>,
}

impl AutostartStatus {
    fn should_attempt(&self, want: bool, exe: &Path, explicit: bool) -> bool {
        if explicit { return true; }
        if self.applied.as_ref().is_some_and(|(w, p)| *w == want && p == exe) { return false; }
        // Windows has no explicit lobby retry: preserve its service reconciliation.
        !(cfg!(target_os = "macos")
            && self.last_error.as_ref().is_some_and(|(w, p, _)| *w == want && p == exe))
    }

    fn failure(&mut self, want: bool, exe: &Path, error: &str) -> bool {
        self.applied = None;
        let key = (want, exe.to_owned(), error.to_owned());
        if self.last_error.as_ref() == Some(&key) { return false; }
        self.last_error = Some(key);
        true
    }

    fn success(&mut self, want: bool, exe: PathBuf) {
        self.applied = Some((want, exe));
        self.last_error = None;
    }
}

/// None means the snapshot hasn't caught up to the local `set boot` mutation yet.
/// Once `applied_gen >= target`, consume the target generation and reconcile
/// with `explicit = true` against the authoritative `snap.boot`.
#[cfg(target_os = "macos")]
fn take_boot_explicit(explicit_gen: &AtomicU64, applied_gen: u64) -> Option<bool> {
    let target = explicit_gen.load(Ordering::SeqCst);
    if target == 0 {
        return Some(false);
    }
    if applied_gen < target {
        return None;
    }
    match explicit_gen.compare_exchange(target, 0, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(_) => Some(true),
        Err(_) => None,
    }
}

/// Only background callers hold this across IPC. The last attempted open may
/// have reached the node even if its reply was lost.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct ReportedWindow(Option<u32>);

#[cfg(target_os = "macos")]
impl ReportedWindow {
    fn query(&mut self, (visible, showing): (bool, u32),
             mut request: impl FnMut(&str) -> Result<String>) -> Result<String> {
        let pid = std::process::id();
        let wanted = visible.then_some(showing);
        if let Some(old) = self.0 && Some(old) != wanted {
            request(&format!("lobby-closed\t{pid}-{old}"))?;
        }
        self.0 = wanted;
        let verb = if visible { "snapshot" } else { "peek" };
        request(&format!("{verb}\t{pid}-{showing}\tfile-text"))
    }

    fn passive_wait(visible: bool, showing: u32, generation: Option<u64>, snapshot: &str) -> Option<String> {
        let n = generation?;
        let actual = snapshot.lines().find_map(|s| s.strip_prefix("gen\t"))?.parse::<u64>().ok()?;
        let mode = if visible { "visible" } else { "tray" };
        (actual == n).then(|| format!("wait-snapshot\t{n}\t{}-{showing}\tfile-text\t{mode}", std::process::id()))
    }
}

struct Sh {
    /// Snapshot generation of the latest local `set boot` mutation (0 = none).
    /// launchctl runs on the poll thread once `applied_snap_gen` catches up.
    #[cfg(target_os = "macos")]
    boot_explicit_gen: AtomicU64,
    /// Latest `snap_gen` whose snapshot has been applied to `snap`.
    #[cfg(target_os = "macos")]
    applied_snap_gen: AtomicU64,
    key: PathBuf,
    lan: bool,
    /// The node always runs here, never the service's (tests).
    own_node: bool,
    view_args: Vec<String>,
    #[cfg(windows)]
    hevc_caps: crate::view::ViewerGpuCache,
    rt: Arc<tokio::runtime::Runtime>,
    mode: Mutex<Mode>,
    warm: tokio::sync::Mutex<Option<WarmClientEndpoint>>,
    // A visible viewer or a service file dial holds a token through disconnect.
    outbound_users: Arc<()>,
    file_events: Mutex<Vec<FileUiEvent>>,
    file_task_peers: Mutex<BTreeSet<EndpointId>>,
    file_jobs_peers: Mutex<BTreeSet<EndpointId>>,
    snap: Mutex<Arc<Snap>>,
    /// Bumped before mutations and explicit refreshes so older in-flight polls
    /// never overwrite fresher snapshots.
    snap_gen: AtomicU64,
    /// Why there is no snapshot now.
    trouble: Mutex<Option<String>>,
    repaint: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    sessions: Mutex<BTreeMap<EndpointId, SessionEntry>>,
    /// Installing or removing the service.
    busy: Mutex<Option<String>>,
    /// Creating, closing or installing virtual display / driver.
    vdisplay_busy: AtomicBool,
    /// Installing or uninstalling the virtual gamepad (ViGEmBus) driver.
    gamepad_busy: AtomicBool,
    /// The lobby's own messages (sessions, install), not yet shown.
    notes: Mutex<Vec<Note>>,
    job: Mutex<Option<Job>>,
    undoables: Mutex<Vec<(u64, Undoable)>>,
    /// Cached SCM status so UI frames never block on SCM RPCs.
    service_installed: AtomicBool,
    service_other: AtomicBool,
    service_missing: AtomicBool,
    retired: AtomicBool,
    /// Only guards the local visibility counters, never IPC or a node lock.
    #[cfg(target_os = "macos")]
    visibility_input: Mutex<()>,
    #[cfg(target_os = "macos")]
    visibility_wake: std::sync::mpsc::SyncSender<()>,
    #[cfg(target_os = "macos")]
    reported_window: Mutex<ReportedWindow>,
    /// Whether the window shows (not only the tray icon).
    visible: AtomicBool,
    /// Counts the window's showings: the node takes a window shown again as
    /// a lobby opened again (`window_id`).
    shown: AtomicU32,
}

/// A request that waits for the network (the own relay), run on a thread.
#[derive(Clone, Debug)]
pub struct Job {
    /// The request's first field.
    pub what: String,
    /// `None` while it runs.
    pub answer: Option<Result<String, String>>,
}

#[derive(Clone)]
pub struct Backend {
    sh: Arc<Sh>,
}

#[cfg(not(windows))]
fn dial_proof_reply(reply: &str, session: EndpointId) -> Result<(&str, &str, EndpointId)> {
    let (proof, plan) = reply.split_once('\t').context("missing dial-proof plan")?;
    anyhow::ensure!(!proof.is_empty(), "missing service device proof");
    Ok((proof, plan, crate::ident::identify(session, proof)?))
}

fn parse_node_reply(answer: &str) -> Result<String> {
    // Admin replies use a newline before the payload, which can contain tabs.
    if let Some(payload) = answer.strip_prefix("ok\n") {
        return Ok(payload.to_string());
    }
    match answer.split_once('\t') {
        Some(("ok", rest)) => Ok(rest.to_string()),
        Some(("err", e)) => Err(anyhow!("{e}")),
        _ if answer == "ok" => Ok(String::new()),
        _ => Err(anyhow!("malformed node reply")),
    }
}

#[cfg(test)]
mod admin_reply_tests {
    use super::*;

    #[tokio::test]
    async fn warm_proof_renewal_keeps_endpoint_and_verifies_issuer() -> Result<()> {
        let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0")?.bind().await?;
        let device = SecretKey::generate();
        let session = endpoint.id();
        let mut warm = WarmClientEndpoint {
            endpoint, key: WarmKey { device: device.public(), policy: Default::default(), primary: Vec::new() },
            proof: String::new(), renewed: Instant::now(), last_lease: None,
        };
        let expiry = warm.renewed + PROOF_RENEW;
        assert!(!warm.needs_renew_at(expiry - Duration::from_millis(1)));
        assert!(warm.needs_renew_at(expiry));
        let valid = crate::ident::issue(&device, session);
        warm.renew(valid.clone())?;
        assert!(warm.renewed.elapsed() < PROOF_RENEW);
        assert!(warm.renew(crate::ident::issue(&SecretKey::generate(), session)).is_err());
        assert_eq!(warm.proof, valid);
        assert_eq!(warm.endpoint.id(), session);
        assert!(!warm.endpoint.is_closed());
        warm.endpoint.close().await;
        Ok(())
    }

    #[test]
    fn typed_viewer_updates_affect_only_the_live_entry() {
        use crate::view::ViewEvent::*;
        let mut e = SessionEntry {
            name: "B".into(), state: SessionState::Connecting, since: Instant::now(), route: None,
            #[cfg(not(windows))] child_pid: None,
            #[cfg(windows)] viewer: None,
            cancelled: false,
        };
        for (event, expected) in [(Waiting, SessionState::Waiting), (Connected, SessionState::Connected), (Paused, SessionState::Paused)] {
            assert_eq!(e.apply(event), ViewerUpdate::Changed);
            assert_eq!(e.state, expected);
        }
        assert_eq!(e.apply(Route(PathKind::Direct, Some(12))), ViewerUpdate::Changed);
        assert_eq!(e.apply(Route(PathKind::Direct, Some(12))), ViewerUpdate::Unchanged);
        assert_eq!(e.apply(Connecting), ViewerUpdate::Changed);
        assert_eq!(e.route, None);
        assert_eq!(e.apply(Closed("bye".into())), ViewerUpdate::Closed("bye".into()));
        e.cancelled = true;
        assert_eq!(e.apply(Connected), ViewerUpdate::Unchanged);
        assert_eq!(e.state, SessionState::Connecting);
    }

    async fn loopback_lease(cache: &mut Option<WarmClientEndpoint>, key: WarmKey, reusable: bool, now: Instant, issuer: &SecretKey) -> Result<OutboundEndpoint> {
        resolve_outbound(cache, key, reusable, now,
            |id| std::future::ready(Ok(crate::ident::issue(issuer, id))),
            |secret, signed, _primary| async move {
                verify_issuer(secret.public(), signed.token.as_deref().unwrap(), issuer.public())?;
                Ok(iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(secret).alpns(Vec::new())
                    .relay_mode(iroh::RelayMode::Disabled).clear_ip_transports().bind_addr("127.0.0.1:0")?.bind().await?)
            }).await
    }

    #[test]
    fn issue111_hidden_age_only_is_quiet_but_changes_and_visible_time_are_not() {
        let old = Snap { codes: vec![Code { token: "id".into(), age_s: 1, text: "sample".into() }], ..Snap::default() };
        let mut next = old.clone();
        next.codes[0].age_s = 4;
        preserve_hidden_code_ages(&mut next, &old, true);
        assert_ne!(next, old);
        preserve_hidden_code_ages(&mut next, &old, false);
        assert_eq!(next, old);
        next.asking = Some("new request".into());
        preserve_hidden_code_ages(&mut next, &old, false);
        assert_ne!(next, old);
        next.asking = None;
        next.codes[0].token = "replacement".into();
        next.codes[0].age_s = 0;
        preserve_hidden_code_ages(&mut next, &old, false);
        assert_eq!(next.codes[0].age_s, 0);
        assert_ne!(next, old);
        next.codes.clear();
        preserve_hidden_code_ages(&mut next, &old, false);
        assert_ne!(next, old);
    }

    #[test]
    fn issue111_file_poll_refreshes_all_on_show_and_tracks_active_jobs_in_between() {
        let t = Instant::now();
        let active = t + Duration::from_secs(5);
        let all = t + Duration::from_secs(30);
        assert_eq!(file_refresh_due(true, t, active, all), Some(FileRefresh::All));
        assert_eq!(file_refresh_due(false, active - Duration::from_millis(1), active, all), None);
        assert_eq!(file_refresh_due(false, active, active, all), Some(FileRefresh::Tasks));
        assert_eq!(file_refresh_due(false, all, active, all), Some(FileRefresh::All));
    }

    #[test]
    fn issue111_prewarm_and_hidden_idle_deadline() {
        for visible in [false, true] {
            for host_only in [false, true] {
                for has_consumer in [false, true] {
                    assert_eq!(prewarm_allowed(visible, host_only, has_consumer), visible && !host_only && has_consumer);
                }
            }
        }
        let t = Instant::now();
        let busy = t + Duration::from_secs(2);
        assert!(!warm_idle(t + WARM_IDLE, None, None));
        assert!(!warm_idle(t + WARM_IDLE - Duration::from_millis(1), Some(t), None));
        assert!(warm_idle(t + WARM_IDLE, Some(t), None));
        assert!(!warm_idle(t + WARM_IDLE, Some(t), Some(busy)));
        assert!(warm_idle(busy + WARM_IDLE, Some(t), Some(busy)));
        assert!(!warm_idle(t + WARM_IDLE, Some(busy), Some(t)));
    }

    #[tokio::test]
    async fn issue111_idle_reaper_waits_for_all_borrowers_and_closes_only_its_generation() -> Result<()> {
        let device = SecretKey::generate();
        let key = WarmKey { device: device.public(), policy: Default::default(), primary: vec![] };
        let users = Arc::new(());
        let start = Instant::now();
        let expired = start + WARM_IDLE;
        let mut cache = None;
        let viewer = (users.clone(), loopback_lease(&mut cache, key.clone(), true, start, &device).await?);
        let file = (users.clone(), loopback_lease(&mut cache, key.clone(), true, start, &device).await?);
        assert_eq!(viewer.1.endpoint.id(), file.1.endpoint.id());
        assert!(take_idle_outbound(&mut cache, &users, expired, Some(start)).is_none());
        drop(viewer);
        assert!(take_idle_outbound(&mut cache, &users, expired, Some(start)).is_none());
        assert!(!file.1.endpoint.is_closed());
        drop(file);
        assert!(take_idle_outbound(&mut cache, &users, expired, None).is_none());
        let retired = take_idle_outbound(&mut cache, &users, expired, Some(start)).unwrap();
        let fresh = loopback_lease(&mut cache, key, true, expired, &device).await?;
        assert_ne!(retired.endpoint.id(), fresh.endpoint.id());
        tokio::time::timeout(Duration::from_secs(2), retired.endpoint.close()).await?;
        assert!(retired.endpoint.is_closed());
        assert!(!fresh.endpoint.is_closed());
        fresh.endpoint.close().await;
        Ok(())
    }

    #[test]
    fn prewarm_policy_matches_public_relay_dial_plan() {
        let snap = Snap { public: true, ..Snap::default() };
        let policy = prewarm_policy(&snap);
        assert!(policy.public);
        assert!(policy.own.is_empty());
        assert!(policy.theirs.is_empty(), "public relays must stay out of `theirs` to match `Link::open`");
    }

    #[tokio::test]
    async fn immutable_generations_keep_borrowers_and_rotate_policy_primary_and_both_private_leases() -> Result<()> {
        let device = SecretKey::generate();
        let url: iroh::RelayUrl = "https://relay.example.invalid/".parse()?;
        let mut key = WarmKey { device: device.public(), policy: Default::default(), primary: vec![] };
        key.policy.public = true;
        let mut cache = None;
        let a = loopback_lease(&mut cache, key.clone(), true, Instant::now(), &device).await?;
        let b = loopback_lease(&mut cache, key.clone(), true, Instant::now(), &device).await?;
        assert!(a.borrowed && !a.reused);
        assert!(b.borrowed && b.reused);
        assert_eq!(a.endpoint.id(), b.endpoint.id());
        b.close_owned().await;
        assert!(!a.endpoint.is_closed());
        let expiry = cache.as_ref().unwrap().renewed + PROOF_RENEW;
        assert!(loopback_lease(&mut cache, key.clone(), true, expiry, &SecretKey::generate()).await.is_err());
        assert_eq!(cache.as_ref().unwrap().proof, a.proof);
        let public = loopback_lease(&mut cache, key.clone(), true, expiry, &device).await?;
        assert!(public.borrowed && public.reused);
        assert_eq!(public.endpoint.id(), a.endpoint.id());
        verify_issuer(public.endpoint.id(), &public.proof, device.public())?;
        let mut previous = public;
        for own in [true, false] {
            key.policy.own = if own { vec![url.clone()] } else { vec![] };
            key.policy.theirs = if own { vec![] } else { vec![url.clone()] };
            let next = loopback_lease(&mut cache, key.clone(), true, Instant::now(), &device).await?;
            assert!(next.borrowed && !next.reused);
            assert_ne!(previous.endpoint.id(), next.endpoint.id());
            assert!(!previous.endpoint.is_closed());
            let expiry = cache.as_ref().unwrap().renewed + PROOF_RENEW;
            let fresh = loopback_lease(&mut cache, key.clone(), true, expiry, &device).await?;
            assert!(fresh.borrowed && !fresh.reused);
            assert_ne!(fresh.endpoint.id(), next.endpoint.id());
            verify_issuer(next.endpoint.id(), &next.proof, device.public())?;
            verify_issuer(fresh.endpoint.id(), &fresh.proof, device.public())?;
            assert!(!next.endpoint.is_closed());
            previous = fresh;
        }
        key.primary.push(url);
        let primary = loopback_lease(&mut cache, key.clone(), true, Instant::now(), &device).await?;
        assert!(primary.borrowed && !primary.reused);
        assert_ne!(primary.endpoint.id(), previous.endpoint.id());
        assert!(!previous.endpoint.is_closed());
        let dedicated = loopback_lease(&mut cache, key, false, Instant::now(), &device).await?;
        assert!(!dedicated.borrowed && !dedicated.reused);
        assert_ne!(dedicated.endpoint.id(), primary.endpoint.id());
        dedicated.close_owned().await;
        assert!(dedicated.endpoint.is_closed());
        assert!(!primary.endpoint.is_closed());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn auto_only_confirmed_full_plans_with_default_pacing_are_shareable() -> Result<()> {
        use crate::view::DialPlan;
        let mut plan = DialPlan::from_node("\t\t\t0")?;
        assert!(plan.cacheable()); // authoritative LAN-only plan
        plan.public = true;
        assert!(!plan.cacheable()); // unspecified/empty or narrowed public candidates
        plan.via = net::public_relays();
        assert!(plan.cacheable());
        plan.via.pop();
        assert!(!plan.cacheable());
        plan.via.push("https://peer.example.invalid/".parse()?);
        assert!(!plan.cacheable());
        plan.via = vec!["https://peer.example.invalid/".parse()?];
        assert!(plan.cacheable()); // peer-only self-hosted relay
        for (confirmed, relay_only) in [(false, false), (true, true)] {
            assert!(!viewer_cacheable(confirmed, relay_only));
        }
        assert!(viewer_cacheable(true, false));
        Ok(())
    }

    #[test]
    fn remote_update_service_reply_preserves_tabbed_and_multiline_payload() {
        for (wire, expected) in [
            ("ok\nupdating\t1.2.9", "updating\t1.2.9"),
            ("ok\nup_to_date\t1.2.9", "up_to_date\t1.2.9"),
            ("ok\nunknown\tstream closed", "unknown\tstream closed"),
            ("ok\nversion=1.2.9\nservice=1\n", "version=1.2.9\nservice=1\n"),
            ("ok\tlegacy", "legacy"),
            ("ok", ""),
        ] {
            assert_eq!(parse_node_reply(wire).unwrap(), expected);
        }
        assert_eq!(parse_node_reply("err\tdenied\n").unwrap_err().to_string(), "denied\n");
        assert!(parse_node_reply("bad\nupdating\t1.2.9").is_err());
        assert_eq!(
            parse_node_reply("bad\nrcet1:synthetic-test-value").unwrap_err().to_string(),
            "malformed node reply",
        );
    }
}

/// Map a confirmed service match and the first real settings snapshot to a Run entry decision.
#[cfg(windows)]
fn windows_autostart_want(installed_here: &Result<Option<bool>>, boot: Option<bool>) -> Option<bool> {
    match installed_here {
        Ok(None) => Some(false),
        Ok(Some(true)) => boot,
        Ok(Some(false)) | Err(_) => None,
    }
}

impl Sh {
    fn changed(&self) {
        if let Some(f) = self.repaint.lock().unwrap().as_ref() {
            f();
        }
    }

    fn note(&self, tone: Tone, text: impl Into<String>) {
        let text = text.into();
        log!("lobby: {text}");
        self.notes.lock().unwrap().push(Note { tone, text });
        self.changed();
    }

    /// One request to the node; the answer's text, or the node's error.
    fn request(&self, line: &str) -> Result<String> {
        // The node may wait for the network (the own relay): not under the lock.
        let local = match &*self.mode.lock().unwrap() {
            Mode::Local(n, _) => Some(n.clone()),
            Mode::Remote(_) => None,
            Mode::Off => return Err(anyhow!("{}", crate::i18n::tr("正在启动", "Starting up"))),
        };
        let answer = match local {
            Some(n) => n.request(line),
            None => {
                let call = |req: &str| crate::pipe::call(node::PIPE, req, node::request_timeout(req, Duration::from_secs(1)));
                if matches!(line, "batch-revoke" | "batch-code-reuse") {
                    node::Node::check_local_ipc_version(call)?;
                }
                call(line)?
            }
        };
        parse_node_reply(&answer)
    }

    fn file_transfer(&self) -> Option<FileTransferHandle> {
        let snap = self.snap.lock().unwrap();
        if snap.host_only { return None; }
        let supported = snap.files_supported;
        drop(snap);
        match &*self.mode.lock().unwrap() {
            Mode::Local(_, handle) => Some(handle.clone()),
            Mode::Remote(handle) if supported => Some(handle.clone()),
            _ => None,
        }
    }

    fn start_local(self: &Arc<Self>) {
        #[cfg(win_mac_desktop)]
        let opts = {
            let host = HostArgs::defaults();
            let mut opts = host.node_options(false);
            opts.key = self.key.clone();
            opts.lan = self.lan;
            opts
        };
        #[cfg(not(win_mac_desktop))]
        let opts = node::Options {
            key: self.key.clone(),
            service: false,
            allow: Vec::new(),
            lan: self.lan,
        };
        match self.rt.block_on(node::Node::start(opts)) {
            Ok(n) => {
                log!("lobby: node running here");
                let lobby = Arc::downgrade(self);
                let files = n.file_worker(move |event| {
                    if let Some(sh) = lobby.upgrade() { sh.file_event(event); }
                });
                let mut mode = self.mode.lock().unwrap();
                // Publish the initial state before the poller or a newly shown
                // window can send its first snapshot to this node.
                let window = self.window_id();
                if !self.visible.load(Ordering::SeqCst) {
                    n.request(&format!("lobby-closed\t{window}"));
                }
                *mode = Mode::Local(n, files);
                drop(mode);
                *self.trouble.lock().unwrap() = None;
            }
            Err(e) => {
                log!("lobby: node: {e:#}");
                *self.trouble.lock().unwrap() = Some(format!("{e:#}"));
            }
        }
    }

    fn file_event(&self, event: FileUiEvent) {
        let mut events = self.file_events.lock().unwrap();
        if let FileUiEvent::Jobs { peer, jobs } = &event {
            let mut peers = self.file_task_peers.lock().unwrap();
            if jobs.iter().any(|job| matches!(job.state, TransferState::Pending | TransferState::Queued | TransferState::Running | TransferState::Interrupted)) {
                peers.insert(*peer);
            } else {
                peers.remove(peer);
            }
            drop(peers);
            let mut jobs_peers = self.file_jobs_peers.lock().unwrap();
            if jobs.is_empty() {
                let had_jobs = jobs_peers.remove(peer);
                let has_queued = events.iter().any(|e| matches!(e, FileUiEvent::Jobs { peer: p, .. } if p == peer));
                if !had_jobs && !has_queued {
                    return;
                }
            } else {
                jobs_peers.insert(*peer);
            }
        }
        let notify = matches!(event, FileUiEvent::Text { .. });
        queue_file_event(&mut events, event);
        drop(events);
        if notify { super::tray::notify_text(); }
        self.changed();
    }

    async fn request_async(self: &Arc<Self>, cmd: String) -> Result<String> {
        let sh = self.clone();
        tokio::task::spawn_blocking(crate::session_log::worker(move || sh.request(&cmd))).await?
    }

    fn confirms(&self, plan: &crate::view::DialPlan, device: EndpointId) -> bool {
        let snap = self.snap.lock().unwrap();
        if !plan.cacheable() || snap.public != plan.public || snap.me.parse::<EndpointId>().ok() != Some(device) { return false; }
        let in_group = |group: &Relay, url: &iroh::RelayUrl| group.url.split(',').any(|s| s.parse::<iroh::RelayUrl>().ok().as_ref() == Some(url));
        snap.relays.iter().all(|group| plan.own.iter().any(|url| in_group(group, url)))
            && plan.own.iter().all(|url| snap.relays.iter().any(|group| in_group(group, url)))
    }

    // The cache owns the bind runtime. A viewer runtime is free to stop at window close.
    async fn resolve_link(self: &Arc<Self>, cache: &mut Option<WarmClientEndpoint>, key: WarmKey, ip: bool, reusable: bool) -> Result<OutboundEndpoint> {
        let sign = |id| self.request_async(format!("proof\t{id}"));
        let bind = |secret, signed, primary| async move {
            self.rt.spawn(crate::session_log::task(async move {
                net::viewer_endpoint(secret, &signed, ip, Some(primary)).await
            })).await?
        };
        resolve_outbound(cache, key, reusable, Instant::now(), sign, bind).await
    }

    async fn outbound(self: &Arc<Self>, key: WarmKey, ip: bool, reusable: bool) -> Result<OutboundEndpoint> {
        if !reusable { return self.resolve_link(&mut None, key, ip, false).await; }
        let mut cache = self.warm.lock().await;
        let link = self.resolve_link(&mut cache, key, ip, true).await?;
        if let Some(warm) = cache.as_mut() { warm.last_lease = Some(Instant::now()); }
        Ok(link)
    }

    fn reap_hidden_outbound(&self, hidden_since: Option<Instant>) {
        let now = Instant::now();
        if !warm_idle(now, hidden_since, None) { return; }
        let Ok(mut cache) = self.warm.try_lock() else { return };
        if self.visible.load(Ordering::SeqCst) { return; }
        let Some(warm) = take_idle_outbound(&mut cache, &self.outbound_users, now, hidden_since) else { return };
        drop(cache);
        // The reaper detaches this generation under the checkout mutex. A
        // new dial gets a fresh generation while the old one closes.
        self.rt.spawn(async move { warm.endpoint.close().await; });
    }

    fn maybe_prewarm_outbound(self: &Arc<Self>, snap: &Snap, shown: u32) {
        let Ok(device) = snap.me.parse::<EndpointId>() else { return };
        let policy = prewarm_policy(snap);
        let key = WarmKey { device, policy, primary: snap_primary_relays(snap) };
        let sh = self.clone();
        self.rt.spawn(async move {
            let mut cache = sh.warm.lock().await;
            // A real first dial may have won the mutex, or the window may
            // already be gone. A speculative bind must not replace its cache.
            if cache.is_some() || !sh.visible.load(Ordering::SeqCst) || shown != sh.shown.load(Ordering::SeqCst)
                || sh.snap.lock().unwrap().host_only { return; }
            if let Err(e) = sh.resolve_link(&mut cache, key, true, true).await {
                log!("lobby: warm outbound pre-warm skipped: {e:#}");
            }
        });
    }

    fn start_remote(self: &Arc<Self>) {
        let (handle, rx) = FileTransferHandle::channel();
        let events = Arc::downgrade(self);
        let dial = events.clone();
        self.rt.spawn(crate::files::client::run(
            rx,
            move |event| {
                if let Some(sh) = events.upgrade() { sh.file_event(event); }
            },
            move |peer| {
                let dial = dial.clone();
                async move { dial.upgrade().context("lobby closed")?.dial_service_files(peer).await }
            },
            crate::files::client::service_policy,
        ));
        *self.mode.lock().unwrap() = Mode::Remote(handle);
    }

    async fn dial_service_files(self: Arc<Self>, peer: EndpointId) -> Result<crate::files::client::FileLink> {
        anyhow::ensure!(self.file_transfer().is_some() && matches!(*self.mode.lock().unwrap(), Mode::Remote(_)),
            "file transfer is not available in this lobby");
        let (device, primary) = {
            let snap = self.snap.lock().unwrap();
            (snap.me.parse().context("missing service identity")?, snap_primary_relays(&snap))
        };
        let plan = self.request_async(format!("dial\t{peer}")).await?;
        let plan = crate::view::DialPlan::from_node(&plan)?;
        let key = WarmKey { device, policy: plan.policy(), primary };
        let user = self.outbound_users.clone();
        let link = self.outbound(key, true, self.confirms(&plan, device)).await?;
        let result = net::connect_with_fallback(
            &link.endpoint, peer, &plan.addrs, &plan.via, &[], rc_proto::files::FILES_ALPN, Duration::from_secs(15), || None,
        ).await;
        let conn = match result.result {
            net::DialResult::Connected(conn) => conn,
            net::DialResult::Failed(e) => {
                link.close_owned().await;
                return Err(e.into());
            }
            _ => {
                link.close_owned().await;
                anyhow::bail!("could not reach the file peer");
            }
        };
        if link.borrowed {
            // The weak waiter never prolongs the connection or the transfer.
            let closed = conn.weak_handle().closed();
            self.rt.spawn(async move { closed.await; drop(user); });
        }
        Ok(crate::files::client::FileLink::delegated(conn, link.endpoint, link.proof))
    }

    fn stop_local(&self) {
        let old = std::mem::replace(&mut *self.mode.lock().unwrap(), Mode::Off);
        if let Mode::Local(n, _) = old {
            self.rt.block_on(n.stop());
        }
    }

    fn stop_local_handoff(&self) {
        let local = {
            let mut mode = self.mode.lock().unwrap();
            if matches!(*mode, Mode::Local(..)) {
                match std::mem::replace(&mut *mode, Mode::Off) {
                    Mode::Local(n, _) => Some(n),
                    _ => None,
                }
            } else {
                None
            }
        };
        if let Some(n) = local {
            self.rt.block_on(n.stop_for_handoff());
        }
    }

    /// What the node knows this window by (`snapshot`, `lobby-closed`): the
    /// process and the showing.
    fn window_id(&self) -> String {
        format!("{}-{}", std::process::id(), self.shown.load(Ordering::SeqCst))
    }

    #[cfg(target_os = "macos")]
    fn visibility_query(&self, generation: Option<u64>) -> Result<String> {
        // Serialize only the immediate heartbeat/close. A passive long poll
        // never announces a showing and must not delay the next close.
        let mut reported = self.reported_window.lock().unwrap();
        let desired = {
            let _input = self.visibility_input.lock().unwrap();
            (self.visible.load(Ordering::SeqCst), self.shown.load(Ordering::SeqCst))
        };
        let snap = reported.query(desired, |line| self.request(line))?;
        drop(reported);
        match ReportedWindow::passive_wait(desired.0, desired.1, generation, &snap) {
            Some(wait) => self.request(&wait),
            None => Ok(snap),
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn snapshot_query(&self) -> String {
        let verb = if self.visible.load(Ordering::SeqCst) { "snapshot" } else { "peek" };
        format!("{verb}\t{}\tfile-text", self.window_id())
    }

    fn refresh_service_cache(&self) -> bool {
        let state = install::service_running();
        let installed = state.is_some();
        let running = state == Some(true);
        let svc_exe = installed.then(install::service_exe).flatten();
        let me = install::live_exe().ok();
        let other = match (&me, &svc_exe) {
            (Some(me), Some(theirs)) => !install::same_file(me, theirs),
            _ => false,
        };
        let missing = svc_exe.as_ref().is_some_and(|p| !p.exists());
        #[cfg(windows)]
        let retired = me.as_deref().is_some_and(install::retired_image);
        #[cfg(not(windows))]
        let retired = false;
        let prev_retired = self.retired.swap(retired, Ordering::SeqCst);
        let prev_installed = self.service_installed.swap(installed, Ordering::SeqCst);
        let prev_other = self.service_other.swap(other, Ordering::SeqCst);
        let prev_missing = self.service_missing.swap(missing, Ordering::SeqCst);
        if prev_installed != installed || prev_other != other || prev_missing != missing || prev_retired != retired {
            self.changed();
        }
        running
    }

    /// While the service runs this exe, the lobby starts hidden at logon if
    /// the service starts with Windows (开机自动在线); otherwise not. On the
    /// Mac the lobby is the host: it starts at login as the setting says
    /// (once the node's settings are known), from where it is now.
    fn sync_autostart(&self, status: &mut AutostartStatus) -> bool {
        if PREVIEW {
            return true;
        }
        let Ok(me) = install::live_exe() else { return true };
        #[cfg(target_os = "macos")]
        let (boot, applied) = {
            let s = self.snap.lock().unwrap();
            ((!s.me.is_empty()).then_some(s.boot), self.applied_snap_gen.load(Ordering::SeqCst))
        };
        #[cfg(not(target_os = "macos"))]
        let boot = {
            let s = self.snap.lock().unwrap();
            (!s.me.is_empty()).then_some(s.boot)
        };
        #[cfg(not(windows))]
        let Some(want) = boot else { return false };
        #[cfg(windows)]
        let want = {
            let installed_here = install::try_service_exe()
                .map(|exe| exe.map(|path| install::same_file(&me, &path)))
                .inspect_err(|e| log!("lobby: query service for start at logon: {e:#}"));
            let Some(want) = windows_autostart_want(&installed_here, boot) else {
                // Only our own service waiting for its first snapshot needs an immediate retry.
                return !matches!(installed_here, Ok(Some(true)));
            };
            want
        };
        #[cfg(target_os = "macos")]
        let Some(explicit) = take_boot_explicit(&self.boot_explicit_gen, applied) else { return false };
        #[cfg(not(target_os = "macos"))]
        let explicit = false;
        if !status.should_attempt(want, &me, explicit) { return true; }
        match install::set_autostart(&me, want) {
            Ok(()) => status.success(want, me),
            Err(e) => {
                let text = format!("{e:#}");
                if status.failure(want, &me, &text) || explicit {
                    self.note(Tone::Err, format!("{}: {text}", crate::i18n::tr("登录自启设置失败", "Start at login failed")));
                }
            }
        }
        true
    }

    /// Keeps the mode in line with the service (also when it is installed or
    /// removed from the command line) and the snapshot fresh.
    fn poll(self: &Arc<Self>) {
        let mut generation = None;
        let mut next_files = Instant::now();
        let mut next_idle_files = next_files;
        let mut prewarmed_showing = None;
        let mut hidden_window: Option<(u32, Instant)> = None;
        let mut files_shown = self.shown.load(Ordering::SeqCst);
        let mut last_mode_check = Instant::now() - Duration::from_secs(10);
        let mut last_scm_check = Instant::now() - Duration::from_secs(60);
        let mut last_visible = self.visible.load(Ordering::SeqCst);
        let mut remote_failing: Option<Instant> = None;
        let (mut last_autostart_check, mut autostart) = (Instant::now() - Duration::from_secs(60), AutostartStatus::default());
        loop {
            #[cfg(target_os = "macos")]
            let requested = self.boot_explicit_gen.load(Ordering::SeqCst) != 0;
            #[cfg(not(target_os = "macos"))]
            let requested = false;
            if (requested || last_autostart_check.elapsed() >= Duration::from_secs(5))
                && self.busy.lock().unwrap().is_none()
                && self.sync_autostart(&mut autostart)
            {
                last_autostart_check = Instant::now();
            }
            if last_mode_check.elapsed() >= Duration::from_secs(1) {
                last_mode_check = Instant::now();
                let mode = match &*self.mode.lock().unwrap() {
                    Mode::Local(..) => 0,
                    Mode::Remote(_) => 1,
                    Mode::Off => 2,
                };
                let cur_visible = self.visible.load(Ordering::SeqCst);
                let visible_changed = cur_visible != last_visible;
                last_visible = cur_visible;
                let remote_healthy = mode == 1 && remote_failing.is_none();
                let need_scm = !remote_healthy
                    || visible_changed
                    || last_scm_check.elapsed() >= Duration::from_secs(20);
                let running = if need_scm {
                    last_scm_check = Instant::now();
                    self.refresh_service_cache() && !self.own_node
                } else {
                    true
                };
                // A renamed lobby must not start a second node while the service restarts.
                let busy = self.busy.lock().unwrap().is_some() || self.retired.load(Ordering::SeqCst);
                match (running, mode) {
                    (true, 0) => {
                        log!("lobby: the service runs now: it takes over");
                        self.stop_local_handoff();
                        self.start_remote();
                    }
                    (true, 2) => self.start_remote(),
                    (false, 1) if !busy => {
                        // Give a restarting service a moment.
                        if remote_failing.is_some_and(|t| t.elapsed() > Duration::from_secs(3)) {
                            log!("lobby: the service is gone: going online here");
                            *self.mode.lock().unwrap() = Mode::Off;
                            self.start_local();
                        }
                    }
                    (false, 2) if !busy => self.start_local(),
                    _ => {}
                }
            }
            let showing = self.shown.load(Ordering::SeqCst);
            if self.visible.load(Ordering::SeqCst) || Arc::strong_count(&self.outbound_users) != 1 {
                hidden_window = None;
            } else if !hidden_window.is_some_and(|(prev, _)| prev == showing) {
                hidden_window = Some((showing, Instant::now()));
            }
            self.reap_hidden_outbound(hidden_window.map(|(_, at)| at));
            // Hidden in the tray, the window does not count as open (`node::lobby_open`).
            let seq = self.snap_gen.load(Ordering::SeqCst);
            #[cfg(not(target_os = "macos"))]
            let ask = match generation {
                Some(n) => {
                    let tray = if self.visible.load(Ordering::SeqCst) { "" } else { "\ttray" };
                    format!("wait-snapshot\t{n}\t{}\tfile-text{tray}", self.window_id())
                }
                None => self.snapshot_query(),
            };
            #[cfg(not(target_os = "macos"))]
            let result = self.request(&ask);
            #[cfg(target_os = "macos")]
            let result = self.visibility_query(generation);
            match result.and_then(|text| {
                let n = text.lines().find_map(|s| s.strip_prefix("gen\t"))
                    .context("snapshot without generation")?.parse::<u64>()?;
                Ok((n, parse_snap(&text)?, text))
            }) {
                Ok((n, (mut s, has_lang, has_theme, has_axes), text)) => {
                    if self.snap_gen.load(Ordering::SeqCst) != seq {
                        generation = None;
                        continue;
                    }
                    generation = Some(n);
                    remote_failing = None;
                    *self.trouble.lock().unwrap() = None;
                    if text.lines().any(|line| line == "file-text")
                        && !self.file_events.lock().unwrap().iter().any(|e| matches!(e, FileUiEvent::Text { .. }))
                    {
                        match self.request("file-text").and_then(|s| Ok(serde_json::from_str::<Option<(String, String)>>(&s)?)) {
                            Ok(Some((from, text))) => self.file_event(FileUiEvent::Text { from, text }),
                            Ok(None) => {}
                            Err(e) => log!("lobby: receive text: {e}"),
                        }
                    }
                    let shown = self.shown.load(Ordering::SeqCst);
                    let visible = self.visible.load(Ordering::SeqCst);
                    let now = Instant::now();
                    if visible && !s.host_only
                        && let Some(scope) = file_refresh_due(shown != files_shown, now, next_files, next_idle_files)
                        && let Some(files) = self.file_transfer()
                    {
                        let full = scope == FileRefresh::All;
                        files_shown = shown;
                        next_files = now + Duration::from_secs(5);
                        if full { next_idle_files = now + Duration::from_secs(30); }
                        let task_peers = self.file_task_peers.lock().unwrap();
                        let refresh: Vec<_> = if full || !task_peers.is_empty() {
                            s.devs.iter().filter(|d| task_peers.contains(&d.id)
                                || full && (matches!(d.status, Status::Online { .. }) || d.listed && d.auto))
                                .map(|d| d.id).collect()
                        } else { Vec::new() };
                        drop(task_peers);
                        for peer in refresh {
                            if let Err(e) = files.request(crate::files::api::FileCommand::Refresh { peer }) {
                                log!("lobby: refresh file transfers: {e}");
                                break;
                            }
                        }
                    }
                    // On Unix the local viewer is a child process and local file
                    // transfers use the node endpoint: neither borrows this cache.
                    let has_consumer = cfg!(windows) || matches!(*self.mode.lock().unwrap(), Mode::Remote(_));
                    let mut cur = self.snap.lock().unwrap();
                    if self.snap_gen.load(Ordering::SeqCst) == seq {
                        if has_lang {
                            crate::i18n::set_pref(s.language);
                        }
                        if has_theme && crate::theme::set_pref(s.theme) {
                            super::host::refresh_frame();
                        }
                        if has_axes {
                            crate::theme::set_axes(s.theme_axes);
                        }
                        preserve_hidden_code_ages(&mut s, &cur, visible);
                        let prewarm = prewarm_allowed(visible, s.host_only, has_consumer) && !s.me.is_empty();
                        if !prewarm { prewarmed_showing = None; }
                        if prewarm && prewarmed_showing != Some(shown) {
                            prewarmed_showing = Some(shown);
                            self.maybe_prewarm_outbound(&s, shown);
                        }
                        if **cur != s {
                            // This edge is a transfer session, not proof that a file was saved.
                            #[cfg(unix)]
                            let transfer_started = !cur.files_active && s.files_active
                                && !text.lines().any(|line| line == "file-text");
                            *cur = Arc::new(s);
                            #[cfg(target_os = "macos")]
                            self.applied_snap_gen.fetch_max(seq, Ordering::SeqCst);
                            drop(cur);
                            #[cfg(unix)]
                            if transfer_started { super::tray::notify_transfer(); }
                            self.changed();
                        } else {
                            #[cfg(target_os = "macos")]
                            self.applied_snap_gen.fetch_max(seq, Ordering::SeqCst);
                        }
                    }
                }
                Err(e) => {
                    generation = None;
                    let first = remote_failing.is_none();
                    remote_failing.get_or_insert_with(Instant::now);
                    if first {
                        log!("lobby: snapshot: {e:#}");
                    }
                    let is_remote = matches!(*self.mode.lock().unwrap(), Mode::Remote(_));
                    if is_remote {
                        *self.trouble.lock().unwrap() = Some(
                            crate::i18n::tr("正在连接后台服务…", "Connecting to background service…").into(),
                        );
                        self.changed();
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if self.boot_explicit_gen.load(Ordering::SeqCst) != 0
                && self.busy.lock().unwrap().is_none()
                && self.sync_autostart(&mut autostart)
            {
                last_autostart_check = Instant::now();
            }
            // The next healthy request waits in the node, not on a polling timer.
            if generation.is_none() { std::thread::sleep(Duration::from_millis(250)); }
        }
    }
}

impl Backend {
    pub fn start(key: PathBuf, view_args: Vec<String>, lan: bool, visible: bool, own_node: bool) -> Result<Backend> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(crate::runtime_worker_threads())
            .enable_all()
            .build()?;
        #[cfg(target_os = "macos")]
        let (visibility_wake, visibility_rx) = std::sync::mpsc::sync_channel(1);
        let sh = Arc::new(Sh {
            #[cfg(target_os = "macos")]
            visibility_wake,
            #[cfg(target_os = "macos")]
            visibility_input: Mutex::default(),
            #[cfg(target_os = "macos")]
            reported_window: Mutex::default(),
            key,
            lan,
            #[cfg(target_os = "macos")]
            boot_explicit_gen: AtomicU64::new(0),
            #[cfg(target_os = "macos")]
            applied_snap_gen: AtomicU64::new(0),
            own_node,
            view_args,
            #[cfg(windows)]
            hevc_caps: Arc::default(),
            rt: Arc::new(rt),
            mode: Mutex::new(Mode::Off),
            warm: Default::default(),
            outbound_users: Arc::new(()),
            file_events: Mutex::default(),
            file_task_peers: Mutex::default(),
            file_jobs_peers: Mutex::default(),
            snap: Mutex::default(),
            snap_gen: AtomicU64::new(0),
            trouble: Mutex::new(Some(crate::i18n::tr("正在启动…", "Starting up…").into())),
            repaint: Mutex::default(),
            sessions: Mutex::default(),
            busy: Mutex::default(),
            vdisplay_busy: AtomicBool::new(false),
            gamepad_busy: AtomicBool::new(false),
            notes: Mutex::default(),
            job: Mutex::default(),
            undoables: Mutex::default(),
            service_installed: AtomicBool::new(false),
            service_other: AtomicBool::new(false),
            service_missing: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            visible: visible.into(),
            shown: Default::default(),
        });
        if PREVIEW {
            *sh.trouble.lock().unwrap() = None;
            let mut snap = parse(&preview_snap());
            snap.theme = crate::theme::pref();
            *sh.snap.lock().unwrap() = Arc::new(snap);
            if std::env::var_os("RC_PREVIEW_STATES").is_some() {
                // 笔记本 controlled, 台式机 waiting for its user; 无头服务器
                // controlled, dropping into a reconnect after 3 s.
                let id = |n: u8| SecretKey::from_bytes(&[n; 32]).public();
                let entry = |name: &str, state| SessionEntry { name: name.into(), state, since: Instant::now(), route: None, #[cfg(not(windows))] child_pid: None, #[cfg(windows)] viewer: None, cancelled: false };
                let mut s = sh.sessions.lock().unwrap();
                s.insert(id(1), entry("笔记本", SessionState::Connected));
                s.insert(id(3), entry("无头服务器", SessionState::Connected));
                s.insert(id(4), entry("台式机", SessionState::Waiting));
                drop(s);
                let s2 = sh.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    if let Some(e) = s2.sessions.lock().unwrap().get_mut(&id(3)) {
                        e.state = SessionState::Connecting;
                    }
                    s2.changed();
                });
            }
            log!("lobby: preview: made-up devices, no node, no service");
            return Ok(Backend { sh });
        }
        #[cfg(target_os = "macos")]
        {
            let weak = Arc::downgrade(&sh);
            std::thread::Builder::new().name("lobby-visible".into()).spawn(move || {
                while visibility_rx.recv().is_ok() {
                    let Some(sh) = weak.upgrade() else { break };
                    let b = Backend { sh };
                    b.refresh_from(|| b.sh.visibility_query(None));
                }
            })?;
        }
        #[cfg(windows)]
        if cached_hevc_hint(Some(&()), &sh.view_args).is_some() {
            start_hevc_probe(sh.hevc_caps.clone());
        }
        if !own_node && service_up() {
            log!("lobby: the service runs: talking to it");
            sh.start_remote();
        } else {
            sh.start_local();
        }
        sh.refresh_service_cache();
        let s2 = sh.clone();
        std::thread::Builder::new().name("lobby-poll".into()).spawn(move || s2.poll())?;
        // `remote-control ctl` reaches the node in this process here.
        if own_node {
            return Ok(Backend { sh });
        }
        let s3 = sh.clone();
        let pipe = node::Node::current_user_pipe();
        std::thread::Builder::new().name("lobby-pipe".into()).spawn(move || {
            let b = Backend { sh: s3 };
            let r = crate::pipe::serve(&pipe, crate::pipe::Access::Owner, move |req| {
                // `control <id>`: what the row's button does (for tests).
                if let Some(id) = req.strip_prefix("control\t").and_then(|i| i.trim().parse::<EndpointId>().ok()) {
                    let name = b.snap().devs.iter().find(|d| d.id == id).map_or(String::new(), |d| d.name.clone());
                    b.control(id, &name);
                    return "ok\t".into();
                }
                b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
                match b.sh.request(req) {
                    Ok(t) => {
                        #[cfg(target_os = "macos")]
                        if matches!(req, "set\tboot\t0" | "set\tboot\t1") {
                            let target = b.sh.snap_gen.fetch_add(1, Ordering::SeqCst) + 1;
                            b.sh.boot_explicit_gen.fetch_max(target, Ordering::SeqCst);
                        }
                        format!("ok\t{t}")
                    }
                    Err(e) => format!("err\t{e:#}"),
                }
            });
            log!("lobby pipe: {r:?}");
        })?;
        Ok(Backend { sh })
    }

    pub fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.sh.repaint.lock().unwrap() = Some(Box::new(f));
    }

    /// The preview's answer to anything that would act on the computer.
    pub fn preview_only(&self) {
        self.sh.note(Tone::Info, crate::i18n::tr("预览版不执行这个操作", "The preview does not do this"));
    }

    /// The preview's stand-in for a device asking to control this computer:
    /// the lobby's banner and the real confirmation popup, its answer only
    /// shown as a note. Again while it is open: the popup pulses.
    #[cfg(all(feature = "preview", win_mac_desktop))]
    pub fn preview_incoming(&self, name: &str) {
        if self.sh.snap.lock().unwrap().asking.is_some() {
            crate::consent::peek();
            return;
        }
        Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).asking = Some(name.to_string());
        self.sh.changed();
        let asking = crate::consent::ask(name, crate::consent::Kind::Trusted, Duration::from_secs(30));
        let sh = self.sh.clone();
        let _ = std::thread::Builder::new().name("preview-ask".into()).spawn(move || {
            let answer = asking.rx.blocking_recv().unwrap_or(crate::consent::Answer::Cancelled);
            Arc::make_mut(&mut *sh.snap.lock().unwrap()).asking = None;
            sh.note(Tone::Info, format!("{}: {answer:?}", crate::i18n::tr("预览：弹窗的回答", "Preview: the popup said")));
        });
    }

    /// Toggles the real host "being controlled" floating dark-glass capsule in preview builds.
    #[cfg(all(feature = "preview", win_mac_desktop))]
    pub fn preview_ctlbar(&self, name: &str) {
        static BAR: Mutex<Option<crate::ctlbar::Bar>> = Mutex::new(None);
        let mut slot = BAR.lock().unwrap();
        if slot.take().is_some() {
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).hosting = None;
            self.sh.changed();
            return;
        }
        Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).hosting = Some(name.to_string());
        self.sh.changed();
        let sh = self.sh.clone();
        *slot = Some(crate::ctlbar::show(name, move || {
            if let Ok(mut g) = BAR.lock() {
                g.take();
            }
            Arc::make_mut(&mut *sh.snap.lock().unwrap()).hosting = None;
            sh.note(Tone::Info, crate::i18n::tr("预览：已断开被控", "Preview: host session ended"));
        }));
    }

    pub fn snap(&self) -> Arc<Snap> {
        Arc::clone(&self.sh.snap.lock().unwrap())
    }

    pub(super) fn text_target_online(&self, id: EndpointId) -> Option<bool> {
        let snap = self.sh.snap.lock().unwrap();
        if snap.host_only || !snap.files_supported { return None; }
        snap.devs.iter().find(|d| d.id == id)?.send_online()
    }

    pub fn trouble(&self) -> Option<String> {
        self.sh.trouble.lock().unwrap().clone()
    }

    pub fn busy(&self) -> Option<String> {
        self.sh.busy.lock().unwrap().clone()
    }

    /// Messages for the user since the last call.
    pub fn take_notices(&self) -> Vec<Note> {
        std::mem::take(&mut *self.sh.notes.lock().unwrap())
    }

    pub fn file_transfer(&self) -> Option<FileTransferHandle> {
        self.sh.file_transfer()
    }

    pub fn take_file_events(&self, has_card: bool) -> Vec<FileUiEvent> {
        let mut events = self.sh.file_events.lock().unwrap();
        if has_card {
            return events.extract_if(.., |e| !matches!(e, FileUiEvent::Text { .. })).collect();
        }
        std::mem::take(&mut *events)
    }

    pub fn sessions(&self) -> BTreeMap<EndpointId, (String, SessionInfo)> {
        self.sh
            .sessions
            .lock()
            .unwrap()
            .iter()
            .map(|(id, e)| (*id, (e.name.clone(), SessionInfo { state: e.state, since: e.since, route: e.route })))
            .collect()
    }

    /// A request whose answer only matters if it failed (shown as a notice).
    pub fn act(&self, line: &str) {
        if PREVIEW {
            let mut snap_guard = self.sh.snap.lock().unwrap();
            let snap = Arc::make_mut(&mut *snap_guard);
            if let Some(tok) = line.strip_prefix("revoke\t") {
                snap.codes.retain(|c| c.token != tok);
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(rest) = line.strip_prefix("set-group\t")
                && let Some((id_s, grp)) = rest.split_once('\t')
                && let Ok(id) = id_s.parse::<EndpointId>()
            {
                if let Some(d) = snap.devs.iter_mut().find(|d| d.id == id && d.listed) {
                    d.group = crate::store::clean_group(grp);
                }
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(rest) = line.strip_prefix("rename-group\t")
                && let Some((old, new)) = rest.split_once('\t')
            {
                let old = crate::store::clean_group(old);
                let next = crate::store::clean_group(new);
                for d in &mut snap.devs {
                    if d.listed && d.group == old {
                        d.group = next.clone();
                    }
                }
                if let Some(pos) = snap.group_order.iter().position(|g| g == &old) {
                    if next.is_empty() || snap.group_order.iter().any(|g| g != &old && g.eq_ignore_ascii_case(&next)) {
                        snap.group_order.remove(pos);
                    } else {
                        snap.group_order[pos] = next;
                    }
                }
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(rest) = line.strip_prefix("reorder-groups\t") {
                let mut order = Vec::new();
                for raw in rest.split('\t') {
                    let g = crate::store::clean_group(raw);
                    if !g.is_empty() && !order.iter().any(|x: &String| x.eq_ignore_ascii_case(&g)) {
                        order.push(g);
                    }
                }
                snap.group_order = order;
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(rest) = line.strip_prefix("rename\t")
                && let Some((id_s, name)) = rest.split_once('\t')
                && let Ok(id) = id_s.parse::<EndpointId>()
            {
                if let Some(d) = snap.devs.iter_mut().find(|d| d.id == id && d.listed) {
                    d.name = crate::store::clean(name);
                }
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(rest) = line.strip_prefix("auto\t")
                && let Some((id_s, on)) = rest.split_once('\t')
                && let Ok(id) = id_s.parse::<EndpointId>()
            {
                if let Some(d) = snap.devs.iter_mut().find(|d| d.id == id && d.listed) {
                    d.auto = on == "1";
                }
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            if let Some(id_s) = line.strip_prefix("remove\t")
                && let Ok(id) = id_s.parse::<EndpointId>()
            {
                snap.devs.retain(|d| d.id != id);
                drop(snap_guard);
                self.sh.changed();
                return;
            }
            drop(snap_guard);
        }
        self.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
        let reply = self.sh.request(line);
        if let Err(e) = &reply {
            self.sh.note(Tone::Err, format!("{e:#}"));
        }
        #[cfg(target_os = "macos")]
        if !PREVIEW && reply.is_ok() && matches!(line, "set\tboot\t0" | "set\tboot\t1") {
            let target = self.sh.snap_gen.fetch_add(1, Ordering::SeqCst) + 1;
            self.sh.boot_explicit_gen.fetch_max(target, Ordering::SeqCst);
        }
        self.refresh();
    }

    pub(super) fn hotkeys(&self) -> Result<crate::hotkeys::Hotkeys> {
        let fields = self.sh.request("hotkeys")?;
        crate::hotkeys::Hotkeys::parse_fields(&fields.split('\t').collect::<Vec<_>>())
            .map_err(|e| anyhow!(e))
    }

    pub(super) fn set_hotkeys(&self, old: crate::hotkeys::Hotkeys, next: crate::hotkeys::Hotkeys) -> Result<()> {
        use crate::hotkeys::Action;
        if let Err(e) = super::tray::set_boss_key(next.get(Action::Boss)) {
            // A startup registration conflict must not block unrelated session settings.
            if cfg!(windows) || old.get(Action::Boss) != next.get(Action::Boss) {
                return Err(e);
            }
            log!("lobby: global shortcut still unavailable: {e:#}");
        }
        if let Err(e) = self.sh.request(&format!("set-hotkeys\t{}", next.ipc_fields())) {
            if let Err(rollback) = super::tray::set_boss_key(old.get(Action::Boss)) {
                return Err(e.context(format!("could not restore previous global shortcut: {rollback}")));
            }
            return Err(e);
        }
        #[cfg(unix)]
        super::tray::reload_hotkeys();
        #[cfg(windows)]
        {
            use crate::hotkeys::win;
            use windows::Win32::{Foundation::{LPARAM, WPARAM}, UI::WindowsAndMessaging::PostMessageW};
            let hash = win::profile_hash(&self.sh.key);
            let msg = win::wm_reload_hotkeys();
            if msg != 0 {
                for hwnd in win::enum_session_windows(hash) {
                    if let Err(e) = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(hash as isize)) } {
                        log!("lobby: shortcut reload notification failed: {e}");
                    }
                }
            }
        }
        Ok(())
    }

    pub fn ensure_controller_current(&self) -> Result<()> {
        self.sh.rt.block_on(crate::update::ensure_controller_current())
    }

    pub fn request(&self, line: &str) -> Result<String> {
        if PREVIEW && line == "code" {
            let mut token = [0u8; 8];
            let _ = getrandom::fill(&mut token);
            let (tok_hex, text) = preview_make_code(token);
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).codes.push(Code { token: tok_hex, age_s: 0, text: text.clone() });
            self.sh.changed();
            return Ok(text);
        }
        self.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
        let r = self.sh.request(line);
        self.refresh();
        r
    }

    /// Runs `line` on a thread; `job` tells how it went.
    pub fn start_job(&self, line: String) {
        let what = line.split('\t').next().unwrap_or("").to_string();
        *self.sh.job.lock().unwrap() = Some(Job { what, answer: None });
        self.sh.changed();
        let b = self.clone();
        let r = std::thread::Builder::new().name("job".into()).spawn(move || {
            b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
            let r = b.sh.request(&line).map_err(|e| format!("{e:#}"));
            if let Some(j) = b.sh.job.lock().unwrap().as_mut() {
                j.answer = Some(r);
            }
            b.refresh();
        });
        if let Err(e) = r {
            *self.sh.job.lock().unwrap() = None;
            self.sh.note(Tone::Err, format!("{e}"));
        }
    }

    pub fn job(&self) -> Option<Job> {
        self.sh.job.lock().unwrap().clone()
    }

    pub fn clear_job(&self) {
        let mut j = self.sh.job.lock().unwrap();
        if j.as_ref().is_some_and(|j| j.answer.is_some()) {
            *j = None;
        }
    }

    pub fn defer_undoable(&self, id: u64, item: Undoable) {
        self.sh.undoables.lock().unwrap().push((id, item));
    }

    pub fn cancel_undoable(&self, id: u64) {
        self.sh.undoables.lock().unwrap().retain(|(p, _)| *p != id);
    }

    pub fn commit_undoable(&self, id: u64) {
        let item = {
            let mut u = self.sh.undoables.lock().unwrap();
            u.iter().position(|(p, _)| *p == id).map(|i| u.remove(i).1)
        };
        if let Some(what) = item {
            self.carry_out_undoable(what);
        }
    }

    pub fn flush_undoables(&self) {
        let items = std::mem::take(&mut *self.sh.undoables.lock().unwrap());
        for (_, what) in items {
            self.carry_out_undoable(what);
        }
    }

    pub fn has_pending_relay(&self, url: &str) -> bool {
        self.sh.undoables.lock().unwrap().iter().any(|(_, w)| matches!(w, Undoable::Relay(u) if u == url))
    }

    fn carry_out_undoable(&self, what: Undoable) {
        match what {
            Undoable::Relay(url) => self.act(&format!("relay-remove\t{url}")),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn set_wake_display_on_connect(&self, on: bool) {
        if PREVIEW {
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).wake_display_on_connect = on;
            self.sh.changed();
            return;
        }
        self.act(&format!("set\twake-display\t{}", on as u8));
    }

    pub fn set_language(&self, lang: crate::i18n::LangPref) {
        crate::i18n::set_pref(lang);
        if PREVIEW {
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).language = lang;
            self.sh.changed();
            return;
        }
        self.act(&format!("set-language\t{}", lang.as_str()));
    }

    pub fn set_theme(&self, pref: crate::theme::ThemePref) {
        if crate::theme::set_pref(pref) {
            super::host::refresh_frame();
        }
        if PREVIEW {
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).theme = pref;
            self.sh.changed();
            return;
        }
        self.act(&format!("set-theme\t{}", pref.as_str()));
    }

    pub fn set_theme_axes(&self, axes: crate::theme::ThemeAxes) {
        crate::theme::set_axes(axes);
        if PREVIEW {
            Arc::make_mut(&mut *self.sh.snap.lock().unwrap()).theme_axes = axes;
            self.sh.changed();
            return;
        }
        self.act(&format!("set-theme-axes\t{}", axes.as_str()));
    }

    /// Takes a new snapshot now rather than at the next poll.
    fn refresh(&self) {
        // The visibility worker and poll own Mac window heartbeats. Ordinary
        // UI actions may read a snapshot but must not re-register an old window.
        #[cfg(target_os = "macos")]
        self.refresh_from(|| self.sh.request("peek"));
        #[cfg(not(target_os = "macos"))]
        self.refresh_from(|| self.sh.request(&self.sh.snapshot_query()));
    }

    fn refresh_from(&self, request: impl FnOnce() -> Result<String>) {
        let seq = self.sh.snap_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok((s, has_lang, has_theme, has_axes)) = request().and_then(|t| parse_snap(&t)) {
            let mut cur = self.sh.snap.lock().unwrap();
            if self.sh.snap_gen.load(Ordering::SeqCst) == seq {
                if has_lang {
                    crate::i18n::set_pref(s.language);
                }
                if has_theme && crate::theme::set_pref(s.theme) {
                    super::host::refresh_frame();
                }
                if has_axes {
                    crate::theme::set_axes(s.theme_axes);
                }
                *cur = Arc::new(s);
                #[cfg(target_os = "macos")]
                self.sh.applied_snap_gen.fetch_max(seq, Ordering::SeqCst);
            }
        }
        self.sh.changed();
    }

    /// Opens a session window to `id` (one per device).
    pub fn control(&self, id: EndpointId, name: &str) {
        if PREVIEW {
            let Ok(exe) = std::env::current_exe() else { return };
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("preview-view").arg("--name").arg(name);
            if name.contains("无头") {
                cmd.arg("--no-display");
            }
            cmd.env("RC_PREVIEW_THEME", if crate::theme::light() { "light" } else { "dark" });
            if let Err(e) = cmd.spawn() {
                self.sh.note(Tone::Err, format!("{e}"));
            }
            return;
        }
        let click_at = Instant::now();
        {
            let mut s = self.sh.sessions.lock().unwrap();
            if s.contains_key(&id) {
                return;
            }
            s.insert(
                id,
                SessionEntry {
                    name: name.to_string(),
                    state: SessionState::Connecting,
                    since: click_at,
                    route: None,
                    #[cfg(not(windows))] child_pid: None, #[cfg(windows)] viewer: None,
                    cancelled: false,
                },
            );
        }
        self.sh.changed();
        let sh = self.sh.clone();
        let name = name.to_string();
        let r = std::thread::Builder::new().name("session".into()).spawn(move || {
            if let Err(e) = session(&sh, id, &name, click_at) {
                let msg = if crate::i18n::is_en() {
                    format!("Could not control \"{name}\": {e:#}")
                } else {
                    format!("无法控制「{name}」：{e:#}")
                };
                sh.note(Tone::Err, msg);
            }
            sh.sessions.lock().unwrap().remove(&id);
            sh.changed();
        });
        if let Err(e) = r {
            self.sh.sessions.lock().unwrap().remove(&id);
            self.sh.changed();
            self.sh.note(Tone::Err, format!("{e}"));
        }
    }

    pub fn cancel_control(&self, id: EndpointId) {
        let mut sessions = self.sh.sessions.lock().unwrap();
        let Some(e) = sessions.get_mut(&id) else { return };
        e.cancelled = true;
        #[cfg(windows)]
        if let Some(viewer) = e.viewer.as_ref() { viewer.close(); }
        #[cfg(not(windows))]
        if let Some(pid) = e.child_pid.take() { unsafe { libc::kill(pid as i32, libc::SIGTERM) }; }
        drop(sessions);
        self.sh.changed();
    }

    #[cfg(not(win_mac_desktop))]
    fn start_service_setup(&self, _install: bool) {
        if PREVIEW {
            return self.preview_only();
        }
        self.sh.note(
            Tone::Warn,
            crate::i18n::tr("Linux 不支持后台服务安装", "Background service installation is not supported on Linux"),
        );
    }
    pub fn service(&self, install: bool) {
        #[cfg(win_mac_desktop)]
        self.start_service_setup(install, None);
        #[cfg(not(win_mac_desktop))]
        self.start_service_setup(install);
    }

    #[cfg(win_mac_desktop)]
    pub fn service_after_deploy(&self, receipt: crate::deploy::DeployReceipt) {
        self.start_service_setup(true, Some(receipt));
    }

    #[cfg(win_mac_desktop)]
    fn start_service_setup(&self, install: bool, receipt: Option<crate::deploy::DeployReceipt>) {
        if PREVIEW {
            return self.preview_only();
        }
        {
            let mut busy = self.sh.busy.lock().unwrap();
            if busy.is_some() {
                return;
            }
            *busy = Some(
                if install {
                    crate::i18n::tr(
                        "正在安装后台服务，请在系统授权弹窗中点击「是」",
                        "Installing background service — click \"Yes\" in the UAC prompt",
                    )
                } else {
                    crate::i18n::tr(
                        "正在卸载后台服务，请在系统授权弹窗中点击「是」",
                        "Uninstalling background service — click \"Yes\" in the UAC prompt",
                    )
                }
                .into(),
            );
        }
        self.sh.changed();
        let sh = self.sh.clone();
        let spawned = std::thread::Builder::new().name("service-setup".into()).spawn(move || {
            struct BusyGuard(Arc<Sh>);
            impl Drop for BusyGuard {
                fn drop(&mut self) {
                    *self.0.busy.lock().unwrap() = None;
                    self.0.changed();
                }
            }
            let _guard = BusyGuard(sh.clone());
            if install {
                // The service goes online with this computer's device key: this
                // process must be offline first.
                sh.stop_local_handoff();
            }
            let update = install && install::service_running().is_some();
            let on_started = || {
                *sh.busy.lock().unwrap() = Some(
                    if install {
                        crate::i18n::tr("正在安装后台服务…", "Installing background service…")
                    } else {
                        crate::i18n::tr("正在卸载后台服务…", "Uninstalling background service…")
                    }
                    .into(),
                );
                sh.changed();
            };
            let r = run_elevated(install, &sh.key, on_started).and_then(|msg| {
                if let Some(receipt) = receipt {
                    crate::deploy::ensure_running().context("deploy.toml retained for retry")?;
                    receipt.finish()?;
                }
                Ok(msg)
            });
            let ok = r.is_ok();
            match r {
                Ok(_) if update => sh.note(
                    Tone::Ok,
                    crate::i18n::tr("后台服务已切换至此版本", "Background service updated to use this executable"),
                ),
                Ok(t) => sh.note(Tone::Ok, t),
                Err(e) => {
                    let msg = if crate::i18n::is_en() {
                        format!("{} failed: {e:#}", if install { "Install" } else { "Uninstall" })
                    } else {
                        format!("{}失败：{e:#}", if install { "安装" } else { "卸载" })
                    };
                    sh.note(Tone::Err, msg);
                }
            }
            if !install && ok {
                sh.stop_local();
                *sh.mode.lock().unwrap() = Mode::Off;
            }
            sh.refresh_service_cache();
            #[cfg(windows)]
            super::host::bring_to_front();
        });
        if let Err(e) = spawned {
            *self.sh.busy.lock().unwrap() = None;
            let msg = if crate::i18n::is_en() {
                format!("{} failed: {e}", if install { "Install" } else { "Uninstall" })
            } else {
                format!("{}失败：{e}", if install { "安装" } else { "卸载" })
            };
            self.sh.note(Tone::Err, msg);
            self.sh.changed();
        }
    }

    pub fn service_installed(&self) -> bool {
        self.sh.service_installed.load(Ordering::SeqCst)
    }

    pub fn service_other(&self) -> bool {
        self.sh.service_other.load(Ordering::SeqCst)
    }

    pub fn retired(&self) -> bool {
        self.sh.retired.load(Ordering::SeqCst)
    }

    pub fn service_missing(&self) -> bool {
        self.sh.service_missing.load(Ordering::SeqCst)
    }

    pub fn vdisplay_busy(&self) -> bool {
        self.sh.vdisplay_busy.load(Ordering::SeqCst)
    }

    pub fn vdisplay_add(&self, width: u16, height: u16, hz: u16) {
        if self.sh.vdisplay_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let b = self.clone();
        b.sh.changed();
        let _ = std::thread::Builder::new().name("vdisplay-add".into()).spawn(move || {
            b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
            if let Err(e) = b.sh.request(&format!("vdisplay-add\t{width}\t{height}\t{hz}")) {
                b.sh.note(Tone::Err, format!("{e:#}"));
            }
            b.sh.vdisplay_busy.store(false, Ordering::SeqCst);
            b.refresh();
        });
    }

    pub fn vdisplay_close(&self, id: String) {
        self.vdisplay_layout_request(format!("vdisplay-close\t{id}"), None);
    }

    #[cfg(target_os = "macos")]
    pub fn recover_local_layout(&self) {
        self.vdisplay_layout_request("privacy-recover-local".into(), Some(crate::i18n::tr(
            "已完成隐私屏恢复检查", "Privacy screen recovery check complete",
        )));
    }

    fn vdisplay_layout_request(&self, request: String, success_note: Option<&'static str>) {
        if self.sh.vdisplay_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let b = self.clone();
        b.sh.changed();
        if let Err(e) = std::thread::Builder::new().name("vdisplay-layout".into()).spawn(move || {
            b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
            match b.sh.request(&request) {
                Err(e) => b.sh.note(Tone::Err, format!("{e:#}")),
                Ok(_) => if let Some(note) = success_note { b.sh.note(Tone::Ok, note); },
            }
            b.sh.vdisplay_busy.store(false, Ordering::SeqCst);
            b.refresh();
        }) {
            self.sh.vdisplay_busy.store(false, Ordering::SeqCst);
            self.sh.note(Tone::Err, e.to_string());
        }
    }

    pub fn vdisplay_driver(&self, install: bool, service_running: bool) {
        // Mac settings only observes the native capability; never dispatch an installer.
        if cfg!(target_os = "macos") {
            return;
        }
        if PREVIEW {
            return self.preview_only();
        }
        if self.sh.vdisplay_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let b = self.clone();
        b.sh.changed();
        let _ = std::thread::Builder::new().name("vdisplay-driver".into()).spawn(move || {
            b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
            let res = if service_running || crate::vdisplay_driver::is_elevated() {
                let cmd = if install { "vdisplay-install" } else { "vdisplay-uninstall" };
                b.sh.request(cmd).map(|_| ())
            } else if install {
                crate::vdisplay_driver::check_install_supported()
                    .and_then(|()| run_elevated_vdisplay(true, &b.sh.key))
            } else {
                run_elevated_vdisplay(false, &b.sh.key)
            };
            match res {
                Ok(()) => {
                    let msg = if install {
                        crate::i18n::tr("虚拟屏驱动已安装", "Virtual display driver installed")
                    } else {
                        crate::i18n::tr("虚拟屏驱动已卸载", "Virtual display driver uninstalled")
                    };
                    b.sh.note(Tone::Ok, msg);
                }
                Err(e) => {
                    b.sh.note(Tone::Err, format!("{e:#}"));
                }
            }
            b.sh.vdisplay_busy.store(false, Ordering::SeqCst);
            b.refresh();
        });
    }

    pub fn gamepad_busy(&self) -> bool {
        self.sh.gamepad_busy.load(Ordering::SeqCst)
    }

    #[cfg(windows)]
    pub fn gamepad_driver(&self, install: bool, service_running: bool) {
        if PREVIEW {
            return self.preview_only();
        }
        if self.sh.gamepad_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let b = self.clone();
        b.sh.changed();
        if let Err(e) = std::thread::Builder::new().name("gamepad-driver".into()).spawn(move || {
            b.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
            let res = if service_running || crate::vdisplay_driver::is_elevated() {
                let cmd = if install { "gamepad-install" } else { "gamepad-uninstall" };
                b.sh.request(cmd).map(|_| ())
            } else {
                b.sh.rt.block_on(async {
                    if install {
                        crate::gamepad::install_driver().await
                    } else {
                        crate::gamepad::uninstall_driver().await
                    }
                })
            };
            match res {
                Ok(()) => {
                    let msg = if install {
                        crate::i18n::tr("虚拟手柄驱动已安装", "Virtual gamepad driver installed")
                    } else {
                        crate::i18n::tr("虚拟手柄驱动已卸载", "Virtual gamepad driver uninstalled")
                    };
                    b.sh.note(Tone::Ok, msg);
                }
                Err(e) => {
                    b.sh.note(Tone::Err, format!("{e:#}"));
                }
            }
            b.sh.gamepad_busy.store(false, Ordering::SeqCst);
            b.refresh();
        }) {
            self.sh.gamepad_busy.store(false, Ordering::SeqCst);
            self.sh.note(Tone::Err, e.to_string());
        }
    }

    /// The window shows (`true`) or went to the tray. Hidden, it does not
    /// count as open: connection codes are void and the temporary devices
    /// forgotten, as when it closed before there was a tray.
    pub fn set_visible(&self, on: bool) {
        #[cfg(target_os = "macos")]
        let _input = self.sh.visibility_input.lock().unwrap();
        if self.sh.visible.swap(on, Ordering::SeqCst) == on {
            return;
        }
        self.sh.snap_gen.fetch_add(1, Ordering::SeqCst);
        if on {
            self.sh.shown.fetch_add(1, Ordering::SeqCst);
        }
        #[cfg(target_os = "macos")]
        {
            // A queued wake already covers the latest counters. No I/O, thread
            // creation or fallback to the UI thread, including under load.
            let _ = self.sh.visibility_wake.try_send(());
        }
        #[cfg(not(target_os = "macos"))]
        {
            if !on {
                let _ = self.sh.request(&format!("lobby-closed\t{}", self.sh.window_id()));
            }
            self.refresh();
        }
    }

    /// 退出 in the tray: offline until the lobby is opened again. The
    /// service stops too (it starts again with the lobby, or with Windows),
    /// so nothing runs the exe any more.
    pub fn quit(&self) {
        self.flush_undoables();
        let remote = matches!(*self.sh.mode.lock().unwrap(), Mode::Remote(_));
        self.goodbye(net::CLOSE_STOPPED);
        if remote {
            *self.sh.busy.lock().unwrap() = Some(crate::i18n::tr("正在退出", "Quitting…").into());
            match install::stop_service_now() {
                Ok(()) => log!("lobby: quit: the service stopped"),
                Err(e) => log!("lobby: quit: stopping the service: {e:#}"),
            }
        }
        crate::goaway::done();
        std::process::exit(0);
    }

    pub fn prepare_for_self_update(&self) {
        self.flush_undoables();
        let is_remote = matches!(*self.sh.mode.lock().unwrap(), Mode::Remote(_));
        if is_remote {
            // Ask the background service helper to close hosted sessions with
            // `CLOSE_HANDOFF` so viewers automatically reconnect once the
            // updated service comes back up.
            if crate::pipe::call(node::PIPE, "prepare-update", Duration::from_secs(3)).is_err() {
                let _ = crate::pipe::call(node::PIPE, &format!("lobby-closed\t{}", self.sh.window_id()), Duration::from_secs(1));
            }
        } else {
            self.sh.stop_local_handoff();
        }
    }

    /// The window closes: sessions hosted here end with `code` (the
    /// service's go on). The service forgets the temporary devices now
    /// instead of when the snapshots stop coming.
    pub fn goodbye(&self, code: u32) {
        let node = match &*self.sh.mode.lock().unwrap() {
            Mode::Local(n, _) => Some(n.clone()),
            Mode::Remote(_) => {
                let _ = crate::pipe::call(node::PIPE, &format!("lobby-closed\t{}", self.sh.window_id()), Duration::from_secs(1));
                None
            }
            Mode::Off => None,
        };
        if let Some(n) = node {
            self.sh.rt.block_on(n.goodbye(code));
        }
    }

    pub(crate) fn spawn_goaway_watcher(&self) {
        let b = self.clone();
        self.sh.rt.spawn(async move {
            let code = crate::goaway::wait().await;
            let _ = tokio::task::spawn_blocking(move || {
                b.flush_undoables();
                b.goodbye(code);
                crate::goaway::done();
                std::process::exit(0);
            })
            .await;
        });
    }
}

/// Whether the service runs, starting it first if it is installed but
/// stopped (it was not set to start with the computer).
fn service_up() -> bool {
    match install::service_running() {
        Some(true) => true,
        Some(false) => {
            if let Err(e) = install::start_service() {
                log!("lobby: starting the service: {e:#}");
                return false;
            }
            log!("lobby: started the service");
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(5) {
                if install::service_running() == Some(true) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            false
        }
        None => false,
    }
}

#[cfg(not(windows))]
fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Keep the most recent two lobby attempts for a device. Do not truncate the
/// current file: a successful retry used to destroy the only record of failure.
fn open_session_log(latest: &Path) -> std::io::Result<std::fs::File> {
    use std::io::ErrorKind;
    let previous = latest.with_extension("previous.log");
    for _ in 0..4 {
        match std::fs::File::create_new(latest) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            result => return result,
        }
        match std::fs::symlink_metadata(latest) {
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(std::io::Error::other("session log is not a regular file")),
            Err(e) => return Err(e),
        }
        // Two lobby processes may race. Each new writer gets its own handle;
        // if the other process just moved the file, retry without truncating it.
        match std::fs::rename(latest, &previous) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            result => result?,
        }
    }
    std::fs::File::create_new(latest)
}

#[cfg(test)]
fn parse_session_route(text: &str) -> Option<SessionRoute> {
    match crate::view::ViewEvent::parse_status("route", text)? {
        crate::view::ViewEvent::Route(path, rtt_tenths_ms) => Some(SessionRoute { path, rtt_tenths_ms }),
        _ => None,
    }
}

#[cfg(any(not(windows), test))]
fn format_startup_ledger(name: &str, text: &str, click_to_frame_ms: u64) -> Option<String> {
    let f: Vec<&str> = text.split('\t').collect();
    if f.len() < 7 {
        return None;
    }
    let dial_ms: u64 = f[0].parse().ok()?;
    let conn_to_frame_ms: u64 = f[1].parse().ok()?;
    let viewer_total_ms: u64 = f[2].parse().ok()?;
    let init_path = f[3];
    let init_rtt = if f[4] == "-" { "pending".to_string() } else { format!("{} ms", f[4]) };
    let frame_path = f[5];
    let frame_rtt = if f[6] == "-" { "pending".to_string() } else { format!("{} ms", f[6]) };
    let flags = f.get(7).copied().unwrap_or("");
    let launch_est_ms = click_to_frame_ms.saturating_sub(viewer_total_ms);
    let flags_part = if flags.is_empty() {
        String::new()
    } else {
        format!(", flags={flags}")
    };
    Some(format!(
        "lobby: startup ledger for {name}: launch_est={launch_est_ms} ms, dial={dial_ms} ms, conn_to_frame={conn_to_frame_ms} ms, click_to_frame={click_to_frame_ms} ms, init={init_path} ({init_rtt}), frame={frame_path} ({frame_rtt}){flags_part}"
    ))
}

#[cfg(windows)]
fn start_hevc_probe(cache: crate::view::ViewerGpuCache) {
    let worker = std::thread::Builder::new().name("lobby-hevc-probe".into()).spawn(move || {
        if let Err(e) = crate::view::warm_gpu_cache(&cache) {
            log!("lobby: HEVC probe unavailable ({e:#}); viewers will probe");
        }
    });
    if let Err(e) = worker {
        log!("lobby: couldn't start HEVC probe ({e}); viewers will probe");
    }
}

#[cfg(windows)]
fn cached_hevc_hint<T: Clone>(caps: Option<&T>, extra: &[String]) -> Option<T> {
    if extra.iter().any(|a| a == "--hevc-caps" || a.starts_with("--hevc-caps=")) {
        None
    } else {
        caps.cloned()
    }
}

#[cfg(windows)]
fn session(sh: &Arc<Sh>, id: EndpointId, name: &str, click_at: Instant) -> Result<()> {
    let path = sh.key.with_file_name(format!("session-{}.log", id.fmt_short()));
    let sink = match open_session_log(&path) {
        Ok(file) => crate::session_log::Sink::new(file),
        Err(e) => { log!("lobby: could not open {}: {e}", path.display()); crate::session_log::Sink::Stderr }
    };
    crate::session_log::root(sink, || session_in_process(sh, id, name, click_at))
}

#[cfg(windows)]
fn session_in_process(sh: &Arc<Sh>, id: EndpointId, name: &str, click_at: Instant) -> Result<()> {
    let device = sh.snap.lock().unwrap().me.parse().context("missing local device identity")?;
    let source = ViewerSource { sh: sh.clone(), _outbound_user: sh.outbound_users.clone(), device };
    let plan = sh.rt.block_on(source.plan(id))?;
    let view = if sh.view_args.is_empty() {
        crate::view::ViewArgs::from_lobby(
            id,
            name.to_string(),
            &plan,
            Some(sh.key.clone()),
        )
    } else {
        use clap::Parser;
        let mut args = vec!["remote-control".to_owned(), "view".into(), id.to_string(), "--name".into(), name.into()];
        for addr in &plan.addrs { args.extend(["--addr".into(), addr.to_string()]); }
        for url in &plan.via { args.extend(["--via".into(), url.to_string()]); }
        for url in &plan.own { args.extend(["--relay".into(), url.to_string()]); }
        if !plan.public { args.push("--no-public".into()); }
        args.extend(sh.view_args.iter().cloned());
        if !sh.view_args.iter().any(|x| x == "--key" || x.starts_with("--key=")) {
            args.extend(["--key".into(), sh.key.display().to_string()]);
        }
        let Some(crate::Cmd::View(view)) = crate::Cli::try_parse_from(args)?.cmd else { unreachable!() };
        view
    };
    let current = Arc::downgrade(sh);
    let report = Arc::new(move |event| {
        let Some(sh) = current.upgrade() else { return };
        let mut sessions = sh.sessions.lock().unwrap();
        let Some(entry) = sessions.get_mut(&id) else { return };
        match entry.apply(event) {
            ViewerUpdate::Unchanged => return,
            ViewerUpdate::Closed(why) => {
                let name = entry.name.clone();
                drop(sessions);
                if !why.is_empty() {
                    let text = if crate::i18n::is_en() { format!("Disconnected from \"{name}\": {why}") }
                        else { format!("已和「{name}」断开：{why}") };
                    sh.note(Tone::Warn, text);
                }
                return;
            }
            ViewerUpdate::Changed => {}
        }
        drop(sessions);
        sh.changed();
    });
    let current = Arc::downgrade(sh);
    let register = Box::new(move |window: crate::window::ViewerWindowHandle| {
        if let Some(sh) = current.upgrade() && let Some(e) = sh.sessions.lock().unwrap().get_mut(&id) && !e.cancelled {
            e.viewer = Some(window);
            return true;
        }
        window.close();
        false
    });
    let gpu_cache = cached_hevc_hint(Some(&sh.hevc_caps), &sh.view_args);
    let launch = crate::view::LobbyLaunch { source, plan, click_at, report, register, gpu_cache };
    let result = crate::view::run_lobby(view, launch);
    if sh.sessions.lock().unwrap().get(&id).is_some_and(|e| e.cancelled) { Ok(()) } else { result }
}

#[cfg(not(windows))]
/// Runs `view` with a session key of its own and the node's proof for it,
/// following its `@status` lines. Errors are what the user is told.
fn session(sh: &Arc<Sh>, id: EndpointId, name: &str, click_at: Instant) -> Result<()> {
    let session_key = SecretKey::generate();
    let reply = sh.request(&format!("dial-proof\t{id}\t{}", session_key.public()))?;
    let (proof, dial, _) = dial_proof_reply(&reply, session_key.public())?;
    let f: Vec<&str> = dial.split('\t').collect();
    let list = |i: usize| -> Vec<String> {
        f.get(i).map_or(Vec::new(), |s| s.split(',').filter(|x| !x.is_empty()).map(String::from).collect())
    };
    let (addrs, via) = (list(0), list(1));
    let own = f.get(2).copied().unwrap_or("");
    let public = f.get(3) != Some(&"0");

    let mut args: Vec<String> = vec!["view".into(), id.to_string(), "--name".into(), name.into(), "--proof-stdin".into()];
    for a in &addrs {
        args.extend(["--addr".into(), a.clone()]);
    }
    for v in &via {
        args.extend(["--via".into(), v.clone()]);
    }
    for r in own.split(',').filter(|r| !r.is_empty()) {
        args.extend(["--relay".into(), r.into()]);
    }
    if !public {
        args.push("--no-public".into());
    }
    args.extend(sh.view_args.iter().cloned());
    let log_path = sh.key.with_file_name(format!("session-{}.log", id.fmt_short()));
    log!("lobby: session to {name}: {}", args.join(" "));
    if sh.sessions.lock().unwrap().get(&id).is_some_and(|e| e.cancelled) {
        return Ok(());
    }
    let (mut log_file, child_stderr) = match open_session_log(&log_path).and_then(|file| {
        let stderr = file.try_clone()?;
        Ok((file, stderr))
    }) {
        Ok((file, stderr)) => (Some(file), std::process::Stdio::from(stderr)),
        Err(e) => {
            // For example, an external log viewer may hold the old file without
            // delete sharing. Never erase it or prevent the connection for this.
            log!("lobby: could not open {}: {e}", log_path.display());
            (None, std::process::Stdio::null())
        }
    };
    let mut cmd = std::process::Command::new(install::live_exe()?);
    cmd.args(&args);
    if !sh.view_args.iter().any(|x| x == "--key" || x.starts_with("--key=")) {
        cmd.arg("--key").arg(&sh.key);
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(child_stderr);
    let mut child = cmd.spawn()?;
    {
        let mut s = sh.sessions.lock().unwrap();
        if let Some(e) = s.get_mut(&id) {
            if e.cancelled {
                drop(s);
                let _ = child.kill();
                let _ = child.wait();
                return Ok(());
            }
            e.child_pid = Some(child.id());
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::{runtime::NSObjectProtocol, sel};
        let pid = child.id() as i32;
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
                if app.respondsToSelector(sel!(yieldActivationToApplication:))
                    && let Some(target) = objc2_app_kit::NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
                {
                    app.yieldActivationToApplication(&target);
                }
            }
        });
    }
    {
        let mut stdin = child.stdin.take().expect("piped");
        writeln!(stdin, "{}\n{proof}", hex(&session_key.to_bytes()))?;
    }
    let out = child.stdout.take().expect("piped");
    let t = Instant::now();
    let mut ending: Option<Result<(), String>> = None;
    let mut first_frame_logged = false;
    for line in std::io::BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        if let Some(file) = &mut log_file {
            let _ = writeln!(file, "{line}");
        }
        let Some(st) = line.strip_prefix("@status ") else { continue };
        let (word, text) = st.split_once('\t').unwrap_or((st, ""));
        if word == "first_frame" {
            if !first_frame_logged {
                first_frame_logged = true;
                if let Some(ledger) = format_startup_ledger(name, text, click_at.elapsed().as_millis() as u64) {
                    log!("{ledger}");
                    if let Some(file) = &mut log_file {
                        let _ = writeln!(file, "{ledger}");
                    }
                }
            }
            continue;
        }
        if word == "failed" {
            ending = Some(Err(text.to_string()));
            continue;
        }
        if let Some(event) = crate::view::ViewEvent::parse_status(word, text) {
            let update = {
                let mut sessions = sh.sessions.lock().unwrap();
                sessions.get_mut(&id).map(|e| e.apply(event))
            };
            match update {
                Some(ViewerUpdate::Closed(why)) => {
                    ending = Some(Ok(()));
                    if !why.is_empty() {
                        let msg = if crate::i18n::is_en() {
                            format!("Disconnected from \"{name}\": {why}")
                        } else {
                            format!("已和「{name}」断开：{why}")
                        };
                        sh.note(Tone::Warn, msg);
                    }
                }
                Some(ViewerUpdate::Changed) => sh.changed(),
                Some(ViewerUpdate::Unchanged) | None => {}
            }
        }
    }
    let status = child.wait()?;
    log!("lobby: session to {name} ended after {:.1} s ({status})", t.elapsed().as_secs_f64());
    if sh.sessions.lock().unwrap().get(&id).is_some_and(|e| e.cancelled) {
        return Ok(());
    }
    match ending {
        Some(Err(e)) => Err(anyhow!("{e}")),
        None if !status.success() && log_file.is_none() => Err(anyhow!(
            "{} ({status})", crate::i18n::tr("会话窗口异常退出，无法写入会话日志", "Session window exited unexpectedly; could not write session log")
        )),
        None if !status.success() => Err(anyhow!(
            "{}",
            if crate::i18n::is_en() {
                format!("Session window exited unexpectedly ({status}); see {}", log_path.display())
            } else {
                format!("会话窗口异常退出（{status}），详情见 {}", log_path.display())
            }
        )),
        _ => Ok(()),
    }
}

/// Runs `vdisplay install` or `vdisplay uninstall` elevated (when service is not running).
#[cfg(windows)]
fn run_elevated_vdisplay(install: bool, key: &Path) -> Result<()> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_HIDE,
            },
        },
        core::{HSTRING, w},
    };
    let exe = install::live_exe()?;
    let sub = if install { "install" } else { "uninstall" };
    let params = format!("vdisplay {sub} --key \"{}\"", key.display());
    let (file, params) = (HSTRING::from(exe.as_os_str()), HSTRING::from(params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let code = unsafe {
        ShellExecuteExW(&mut info).map_err(|e: windows::core::Error| {
            if e.code().0 as u32 == 0x8007_04C7 {
                anyhow!("{}", crate::i18n::tr("已取消管理员授权", "Administrator prompt was cancelled"))
            } else {
                anyhow!("{e}")
            }
        })?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        code
    };
    if code != 0 {
        return Err(anyhow!(
            "{}",
            if crate::i18n::is_en() {
                format!("Driver {sub} exited with code {code}")
            } else {
                format!("驱动{}失败（退出码 {code}）", if install { "安装" } else { "卸载" })
            }
        ));
    }
    Ok(())
}

/// Runs install-service / uninstall-service elevated (one UAC prompt) and
/// returns what to tell the user.
#[cfg(windows)]
fn run_elevated(install: bool, key: &Path, on_started: impl FnOnce()) -> Result<String> {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::{
                Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
                Threading::{GetExitCodeProcess, WaitForSingleObject},
            },
            UI::{
                Shell::{SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_HIDE,
            },
        },
        core::{HSTRING, w},
    };
    const ELEVATED_TIMEOUT_MS: u32 = 60_000;
    struct ComStaGuard(bool);
    impl Drop for ComStaGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com = ComStaGuard(unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok()
    });
    let report = key.with_file_name("service-setup.log");
    let _ = std::fs::remove_file(&report);
    let exe = install::live_exe()?;
    if install && install::retired_image(&exe) {
        anyhow::bail!("cannot reinstall from a retired update backup");
    }
    let params = format!(
        "{} --from-lobby \"{}\" --lobby-pid {}",
        if install { "install-service" } else { "uninstall-service" },
        key.display(),
        std::process::id()
    );
    let (file, params) = (HSTRING::from(exe.as_os_str()), HSTRING::from(params));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        hwnd: super::host::lobby_hwnd().unwrap_or_default(),
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|e: windows::core::Error| {
            if e.code().0 as u32 == 0x8007_04C7 {
                anyhow!("{}", crate::i18n::tr("已取消管理员授权", "Administrator prompt was cancelled"))
            } else {
                anyhow!("{e}")
            }
        })?;
    }
    on_started();
    let wait = unsafe { WaitForSingleObject(info.hProcess, ELEVATED_TIMEOUT_MS) };
    let code = if wait == WAIT_OBJECT_0 {
        let mut code = 1u32;
        unsafe {
            let _ = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
        }
        code
    } else {
        unsafe { let _ = CloseHandle(info.hProcess); }
        let out = std::fs::read_to_string(&report).unwrap_or_default();
        let verb = if install { "install-service" } else { "uninstall-service" };
        log!("{verb} wait {:?}:\n{out}", wait);
        if wait == WAIT_TIMEOUT {
            let last = out.lines().rev().find(|l| !l.trim().is_empty()).map(str::trim);
            return Err(match last {
                Some(line) => anyhow!(
                    "{} ({line})",
                    crate::i18n::tr("等待后台服务操作超时", "Timed out waiting for background service setup")
                ),
                None => anyhow!(
                    "{}",
                    crate::i18n::tr("等待后台服务操作超时", "Timed out waiting for background service setup")
                ),
            });
        }
        return Err(anyhow!("wait for {verb} failed ({wait:?})"));
    };
    let out = std::fs::read_to_string(&report).unwrap_or_default();
    log!("{} exit {code}:\n{out}", if install { "install-service" } else { "uninstall-service" });
    if code != 0 {
        let why = out
            .lines()
            .rev()
            .find_map(|l| l.strip_prefix("Error: "))
            .unwrap_or_else(|| crate::i18n::tr("没有输出", "no output"));
        return Err(anyhow!("{why}"));
    }
    Ok(if install {
        crate::i18n::tr("后台服务安装成功", "Background service installed").into()
    } else {
        crate::i18n::tr("后台服务已卸载", "Background service uninstalled").into()
    })
}

/// macOS: no virtual display driver.
#[cfg(not(windows))]
fn run_elevated_vdisplay(_install: bool, _key: &Path) -> Result<()> {
    Err(anyhow!("{}", crate::i18n::tr("macOS 上没有虚拟显示器驱动", "There is no virtual display driver on macOS")))
}

/// macOS: the background service is a launch agent of this user's; no
/// administrator is needed (`service.rs`).
#[cfg(not(windows))]
fn run_elevated(install: bool, key: &Path, on_started: impl FnOnce()) -> Result<String> {
    on_started();
    let exe = install::live_exe()?;
    let out = std::process::Command::new(exe)
        .arg(if install { "install-service" } else { "uninstall-service" })
        .arg("--from-lobby")
        .arg(key)
        .arg("--lobby-pid")
        .arg(std::process::id().to_string())
        .output()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    log!("{} exit {:?}:\n{text}", if install { "install-service" } else { "uninstall-service" }, out.status.code());
    if !out.status.success() {
        let why = text.lines().rev().find_map(|l| l.strip_prefix("Error: ")).unwrap_or_else(|| crate::i18n::tr("没有输出", "no output"));
        return Err(anyhow!("{why}"));
    }
    Ok(if install {
        crate::i18n::tr("后台服务安装成功", "Background service installed").into()
    } else {
        crate::i18n::tr("后台服务已卸载", "Background service uninstalled").into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn visibility_coalesced_reopens_retire_only_the_advertised_window() {
        let pid = std::process::id();
        let mut reported = ReportedWindow::default();
        let mut lines = Vec::new();
        // Several showings can come and go before the worker gets the node lock.
        for state in [(true, 0), (true, 3), (false, 3)] {
            reported.query(state, |s| { lines.push(s.to_owned()); Ok(String::new()) }).unwrap();
        }
        assert_eq!(lines, [
            format!("snapshot\t{pid}-0\tfile-text"), format!("lobby-closed\t{pid}-0"),
            format!("snapshot\t{pid}-3\tfile-text"), format!("lobby-closed\t{pid}-3"),
            format!("peek\t{pid}-3\tfile-text"),
        ]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn visibility_lost_open_reply_or_failed_close_never_skips_retirement() {
        let mut reported = ReportedWindow::default();
        assert!(reported.query((true, 2), |_| Err(anyhow!("lost reply"))).is_err());
        let old = format!("lobby-closed\t{}-2", std::process::id());
        let mut count = 0;
        assert!(reported.query((true, 3), |s| {
            count += 1; assert_eq!(s, old); Err(anyhow!("unavailable"))
        }).is_err());
        assert_eq!(count, 1);
        assert_eq!(reported.0, Some(2));
        let mut lines = Vec::new();
        reported.query((false, 3), |s| { lines.push(s.to_owned()); Ok(String::new()) }).unwrap();
        assert_eq!(lines, [old, format!("peek\t{}-3\tfile-text", std::process::id())]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn visibility_long_wait_cannot_announce_an_old_window() {
        let snap = "name\tlocal\ngen\t17\n";
        let pid = std::process::id();
        let tray = format!("wait-snapshot\t17\t{pid}-2\tfile-text\ttray");
        let visible = format!("wait-snapshot\t17\t{pid}-2\tfile-text\tvisible");
        assert_eq!(ReportedWindow::passive_wait(false, 2, Some(17), snap), Some(tray));
        assert_eq!(ReportedWindow::passive_wait(true, 2, Some(17), snap), Some(visible));
        assert_eq!(ReportedWindow::passive_wait(false, 2, Some(16), snap), None);
        assert_eq!(ReportedWindow::passive_wait(true, 2, None, snap), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_autostart_requires_our_service_and_its_first_snapshot() {
        for (boot, expected) in [(None, None), (Some(false), Some(false)), (Some(true), Some(true))] {
            assert_eq!(windows_autostart_want(&Ok(Some(true)), boot), expected);
            assert_eq!(windows_autostart_want(&Ok(None), boot), Some(false));
            assert_eq!(windows_autostart_want(&Ok(Some(false)), boot), None);
            assert_eq!(windows_autostart_want(&Err(anyhow!("SCM unavailable")), boot), None);
        }
    }

    #[cfg(windows)]
    #[test]
    fn lobby_hevc_hint_needs_a_ready_cache_and_no_user_override() {
        assert_eq!(cached_hevc_hint(None::<&u8>, &[]), None);
        assert_eq!(cached_hevc_hint(Some(&3), &[]), Some(3));
        assert_eq!(cached_hevc_hint(Some(&3), &["--hevc-caps".into(), "1".into()]), None);
        assert_eq!(cached_hevc_hint(Some(&3), &["--hevc-caps=1".into()]), None);
    }

    #[test]
    fn autostart_errors_deduplicate_by_preference_exe_and_message_until_success() {
        let mut s = AutostartStatus::default();
        let a = Path::new("/a");
        let b = Path::new("/b");
        assert!(s.failure(true, a, "denied"));
        assert!(!s.failure(true, a, "denied"));
        assert!(s.failure(false, a, "denied"));
        assert!(s.failure(false, b, "denied"));
        assert!(s.failure(false, b, "other"));
        s.success(false, b.into());
        assert!(s.failure(false, b, "other"));
        assert!(s.applied.is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn autostart_failed_tuple_waits_for_explicit_retry_or_changed_inputs() {
        let mut s = AutostartStatus::default();
        let a = Path::new("/a");
        let b = Path::new("/b");
        assert!(s.should_attempt(true, a, false));
        assert!(s.failure(true, a, "denied"));
        assert!(!s.should_attempt(true, a, false));
        assert!(s.should_attempt(true, a, true));
        assert!(s.should_attempt(false, a, false));
        assert!(s.should_attempt(true, b, false));
        s.success(false, b.into());
        assert!(!s.should_attempt(false, b, false));
        assert!(s.should_attempt(true, a, false));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn boot_explicit_gen_waits_for_applied_snapshot_and_is_consumed_once() {
        let explicit_gen = AtomicU64::new(0);
        assert_eq!(take_boot_explicit(&explicit_gen, 0), Some(false));
        explicit_gen.store(5, Ordering::SeqCst);
        assert_eq!(take_boot_explicit(&explicit_gen, 4), None);
        assert_eq!(explicit_gen.load(Ordering::SeqCst), 5);
        assert_eq!(take_boot_explicit(&explicit_gen, 5), Some(true));
        assert_eq!(explicit_gen.load(Ordering::SeqCst), 0);
        assert_eq!(take_boot_explicit(&explicit_gen, 5), Some(false));
        // Even if a later snapshot jumps past target (e.g. concurrent flip), it is still consumed.
        explicit_gen.store(6, Ordering::SeqCst);
        assert_eq!(take_boot_explicit(&explicit_gen, 9), Some(true));
        assert_eq!(explicit_gen.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn parse_session_route_handles_valid_and_pending_samples() {
        assert_eq!(
            parse_session_route("direct\t3.2"),
            Some(SessionRoute { path: PathKind::Direct, rtt_tenths_ms: Some(32) })
        );
        assert_eq!(
            parse_session_route("relay\t0.4"),
            Some(SessionRoute { path: PathKind::Relay, rtt_tenths_ms: Some(4) })
        );
        assert_eq!(
            parse_session_route("public\t-"),
            Some(SessionRoute { path: PathKind::Public, rtt_tenths_ms: None })
        );
        assert_eq!(
            parse_session_route("none\t12.0"),
            Some(SessionRoute { path: PathKind::None, rtt_tenths_ms: None })
        );
        assert_eq!(parse_session_route("unknown\t5.0"), None);
    }

    #[test]
    fn format_startup_ledger_computes_estimated_launch_and_flags() {
        let line = format_startup_ledger(
            "PC",
            "2460\t3550\t6010\trelay\t1200.0\tdirect\t3.0\twaited_approval",
            6350,
        )
        .unwrap();
        assert!(line.contains("launch_est=340 ms"));
        assert!(line.contains("dial=2460 ms"));
        assert!(line.contains("conn_to_frame=3550 ms"));
        assert!(line.contains("click_to_frame=6350 ms"));
        assert!(line.contains("init=relay (1200.0 ms)"));
        assert!(line.contains("frame=direct (3.0 ms)"));
        assert!(line.contains("flags=waited_approval"));
    }

    #[test]
    fn text_send_follows_online_and_trust_changes() {
        let peer = SecretKey::generate().public();
        let mut snap = parse(&format!("dev\t{peer}\t1\t0\tlan\tonline\t0\t0\t0\tPC\t-\t0\t0\t\t0\t\n"));
        let device = &mut snap.devs[0];
        assert_eq!(device.send_online(), Some(true));
        device.status = Status::Offline;
        assert_eq!(device.send_online(), None);
        device.auto = true;
        assert_eq!(device.send_online(), Some(false));
        device.listed = false;
        assert_eq!(device.send_online(), None);
        device.status = Status::Online { rtt_ms: 1.0, path: PathKind::from_code(0) };
        assert_eq!(device.send_online(), Some(true));
    }

    #[test]
    fn file_event_keeps_completion_when_a_refresh_replaces_the_snapshot() {
        use crate::files::api::TransferSnapshot;

        let peer = SecretKey::generate().public();
        let mut events = Vec::new();
        queue_file_event(&mut events, FileUiEvent::Jobs { peer, jobs: vec![TransferSnapshot {
            id: 1, label: "file".into(), bytes_done: 1, bytes_total: 1, state: TransferState::Complete,
        }] });
        for _ in 0..2 {
            queue_file_event(&mut events, FileUiEvent::Jobs { peer, jobs: Vec::new() });
        }
        assert!(matches!(&events[..], [FileUiEvent::Jobs { jobs, .. }] if jobs.len() == 1
            && matches!(jobs[0].state, TransferState::Complete)));
        events.clear();
        queue_file_event(&mut events, FileUiEvent::Jobs { peer, jobs: Vec::new() });
        assert!(matches!(&events[..], [FileUiEvent::Jobs { jobs, .. }] if jobs.is_empty()));
    }

    #[test]
    fn session_log_retry_preserves_previous_attempt_and_bounds_history() {
        let dir = std::env::temp_dir().join(format!("rc-session-log-{}", SecretKey::generate().public()));
        std::fs::create_dir(&dir).unwrap();
        let latest = dir.join("session-one.log");
        let previous = latest.with_extension("previous.log");
        let other = dir.join("session-other.log");
        std::fs::write(&other, b"unrelated").unwrap();
        std::fs::write(&latest, b"failed").unwrap(); // Includes logs from an older build.
        let mut retry = open_session_log(&latest).unwrap();
        retry.write_all(b"retry").unwrap();
        assert_eq!(std::fs::read(&previous).unwrap(), b"failed");
        let mut next = open_session_log(&latest).unwrap();
        next.write_all(b"current").unwrap();
        retry.write_all(b"-finished").unwrap(); // Other lobby still holds its own handle.
        drop((retry, next));
        assert_eq!(std::fs::read(&previous).unwrap(), b"retry-finished");
        assert_eq!(std::fs::read(&latest).unwrap(), b"current");
        assert_eq!(std::fs::read(&other).unwrap(), b"unrelated");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);

        std::fs::remove_file(&previous).unwrap();
        std::fs::create_dir(&previous).unwrap(); // Never clobber an obstructed archive.
        assert!(open_session_log(&latest).is_err());
        assert_eq!(std::fs::read(&latest).unwrap(), b"current");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parse_snap_reads_gdriver_status_and_error() {
        assert_eq!(parse("").gdriver, None);
        let ok = parse("gdriver\tinstalled\t\n");
        assert_eq!(
            ok.gdriver,
            Some(GDriverSnap { status: "installed".into(), error: String::new() })
        );
        let err = parse("gdriver\tfailed\tUAC cancelled\n");
        assert_eq!(
            err.gdriver,
            Some(GDriverSnap { status: "failed".into(), error: "UAC cancelled".into() })
        );
    }

    #[test]
    fn current_settings_do_not_infer_primary_from_probe_and_reject_missing_columns() {
        let row = "settings\tPC\t\t1\t1\t0\t1\t0\ten\t0\tauto\t0\t\t1\tfolder";
        for primary in [false, true] {
            for wake in [false, true] {
                for state in ["home", "pdown", "wait", "fail"] {
                    let snap = parse(&format!("{row}\t{}\t{}\nrelay\thttps://a.test/\t{state}\t\t\n", primary as u8, wake as u8));
                    assert_eq!(snap.file_save_dir, "folder");
                    assert!(snap.fleet_mode && !snap.awake);
                    assert_eq!((snap.relay_primary, snap.wake_display_on_connect), (primary, wake));
                }
            }
        }
        for suffix in ["", "\t0", "\t0\t1\textra"] {
            assert!(parse_snap(&format!("{row}{suffix}")).is_err());
        }
    }

    #[test]
    fn current_device_row_requires_all_fields_and_preserves_explicit_unknowns() {
        let id = SecretKey::generate().public();
        let base = format!("dev\t{id}\t1\t0\tlan\tonline\t2.0\t1\t1\tLaptop\t-");
        for (phone, group) in [(false, ""), (true, "公司")] {
            let s = parse(&format!("{base}\t{}\t0\t\t0\t{group}", phone as u8));
            assert_eq!(s.devs.len(), 1);
            assert_eq!(s.devs[0].phone, phone);
            assert!(s.devs[0].version.is_empty());
            assert_eq!(s.devs[0].group, group);
        }
        for suffix in ["", "\t1", "\t1\t0", "\t1\t0\t", "\t1\t0\t\t0", "\t1\t0\t\t0\t公司\textra"] {
            assert!(parse_snap(&format!("{base}{suffix}")).is_err());
        }
    }

    #[test]
    fn preview_snapshot_uses_current_settings_schema() {
        let s = parse_snap(&preview_snap()).expect("valid preview snapshot").0;
        assert!(!s.relay_primary && s.wake_display_on_connect);
    }

    #[test]
    fn builtin_vdisplay_snapshot_keeps_local_capability_and_legacy_fields() {
        for token in ["installed", "unsupported", "unavailable", "not_installed", "failed"] {
            let s = parse(&format!("vdriver\t{token}\t1920\t1080\t60\told detail\n"));
            let d = s.vdriver.unwrap();
            assert_eq!(d.status, token);
            assert_eq!((d.last_width, d.last_height, d.last_hz), (1920, 1080, 60));
            assert_eq!(d.error, "old detail");
        }
        assert!(parse("").vdriver.is_none());
    }

    #[test]
    fn parse_snap_unavailable_vdriver_accepts_empty_fields() {
        let snap = parse_snap("vdriver\tunavailable\t\t\t\t\n").unwrap().0;
        let d = snap.vdriver.expect("completed unavailable snapshot");
        assert_eq!(d.status, "unavailable");
        assert_eq!((d.last_width, d.last_height, d.last_hz), (
            crate::vdisplay::DEFAULT_WIDTH, crate::vdisplay::DEFAULT_HEIGHT, crate::vdisplay::DEFAULT_HZ,
        ));
        assert!(d.error.is_empty());
    }

    #[test]
    fn parse_snap_reads_self_form_and_defaults_unknown() {
        let me = SecretKey::from_bytes(&[9u8; 32]).public();
        let with_form = parse(&format!("me\t{me}\t1\t{}\n", rc_proto::proto::FORM_LAPTOP));
        assert_eq!(with_form.form, rc_proto::proto::FORM_LAPTOP);
        assert!(with_form.service);

        assert!(parse_snap(&format!("me\t{me}\t0\n")).is_err());
        assert_eq!(parse(&format!("me\t{me}\t0\t\n")).form, rc_proto::proto::FORM_UNKNOWN);
    }

    #[test]
    fn can_remote_update_allows_windows_and_macos_desktops_only() {
        use rc_proto::proto::*;
        let make = |listed, phone, platform| Dev {
            id: SecretKey::from_bytes(&[10u8; 32]).public(),
            listed,
            auto: false,
            met: "-".into(),
            status: Status::Online { rtt_ms: 1.0, path: PathKind::Direct },
            on_lan: true,
            name: "host".into(),
            ask: Ask::None,
            phone,
            platform,
            form: FORM_UNKNOWN,
            version: String::new(),
            group: String::new(),
        };
        assert!(make(true, false, PLATFORM_WINDOWS).can_remote_update());
        assert!(make(true, false, PLATFORM_MACOS).can_remote_update());
        for platform in [PLATFORM_PC, PLATFORM_LINUX, PLATFORM_ANDROID] {
            assert!(!make(true, false, platform).can_remote_update());
        }
        assert!(!make(false, false, PLATFORM_WINDOWS).can_remote_update());
        assert!(!make(false, false, PLATFORM_MACOS).can_remote_update());
        assert!(!make(true, true, PLATFORM_WINDOWS).can_remote_update());
        assert!(!make(true, true, PLATFORM_MACOS).can_remote_update());
    }
}
