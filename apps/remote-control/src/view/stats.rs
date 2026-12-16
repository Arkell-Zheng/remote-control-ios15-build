use super::*;
use super::session::{privacy_rebind, rejoin_for};

/// How long "Ctrl+Alt+Del did not go through" stays up.
const NO_SAS_SHOWN: Duration = Duration::from_secs(6);

/// The badge and the lines under it for a hint from the host.
pub(super) fn hint_text(what: u8) -> Option<(&'static str, Vec<(String, String)>)> {
    use crate::proto::{
        HINT_ELEVATED, HINT_LOCKED, HINT_MAC_PERMISSION, HINT_NO_DISPLAY, HINT_NO_SAS, HINT_RDP, HINT_UAC,
    };
    let row = |k: &str, v: &str| (k.to_string(), v.to_string());
    Some(match what {
        HINT_RDP => (
            tr("对方正被 Windows 远程桌面 (RDP) 占用", "Remote PC is in a Windows Remote Desktop (RDP) session"),
            vec![
                row(
                    tr("原因", "Reason"),
                    tr(
                        "Windows RDP 会将图形桌面从控制台移走，无法直接采集画面",
                        "Windows RDP detaches the console graphics session, preventing screen capture",
                    ),
                ),
                row(
                    tr("恢复", "Resume"),
                    tr(
                        "断开 Windows 远程桌面 (RDP) 后，画面会自动恢复",
                        "Disconnect the Windows RDP session and the display will return automatically",
                    ),
                ),
            ],
        ),
        HINT_MAC_PERMISSION => (
            tr("对方的 Mac 还没允许录制屏幕", "The remote Mac has not allowed screen recording yet"),
            vec![
                row(
                    tr("对方操作", "On the Mac"),
                    tr(
                        "系统设置 › 隐私与安全性 › 录屏与系统录音，打开 Remote Control，再重新打开它",
                        "System Settings › Privacy & Security › Screen & System Audio Recording: turn on Remote Control, then reopen it",
                    ),
                ),
                row(
                    tr("键鼠", "Input"),
                    tr("同一页的「辅助功能」也要打开 Remote Control", "Also turn it on under Accessibility on the same page"),
                ),
            ],
        ),
        HINT_NO_DISPLAY => (
            tr("对方没有可用的屏幕", "No display available on remote PC"),
            vec![
                row(
                    tr("原因", "Reason"),
                    tr("屏幕未开启、显示器未连接或笔记本合上了盖子", "Display is off/disconnected, or laptop lid is closed"),
                ),
                row(
                    tr("画面", "Display"),
                    tr("唤醒屏幕、接上显示器或打开盖子后自动回来", "Will return automatically when a display becomes active"),
                ),
            ],
        ),
        HINT_UAC => (
            tr(
                "对方屏幕上有管理员确认，请对方在自己电脑上核对并操作",
                "UAC prompt on remote PC — ask them to review and respond on their screen",
            ),
            vec![
                row(
                    tr("画面", "Display"),
                    tr("对方处理完后自动回来", "Will return automatically once handled"),
                ),
                row(
                    tr("以后", "Tip"),
                    tr(
                        "对方装上后台服务，就能远程点管理员确认",
                        "Install the background service on remote PC to interact with UAC",
                    ),
                ),
            ],
        ),
        HINT_LOCKED => (
            tr("对方已锁屏，请对方解锁", "Remote PC is locked — ask them to unlock"),
            vec![
                row(
                    tr("画面", "Display"),
                    tr("对方解锁后自动回来", "Will return automatically once unlocked"),
                ),
                row(
                    tr("以后", "Tip"),
                    tr(
                        "Windows 端安装后台服务后，锁屏时也能远程解锁",
                        "On Windows, install the background service to unlock remotely",
                    ),
                ),
            ],
        ),
        HINT_NO_SAS => (
            tr("Ctrl+Alt+Del 没发过去", "Could not send Ctrl+Alt+Del"),
            vec![row(
                tr("原因", "Reason"),
                tr(
                    "对方未安装或未运行 Windows 后台服务，无法远程发送 Ctrl+Alt+Del",
                    "Windows background service is not installed or not running on the remote PC",
                ),
            )],
        ),
        HINT_ELEVATED => (
            tr("当前焦点为管理员窗口，无法远程操作", "Focused window requires administrator privileges"),
            vec![
                row(
                    tr("原因", "Reason"),
                    tr(
                        "被控端未安装后台服务，Windows 拦截了向管理员窗口的键鼠输入",
                        "Remote PC has no background service, so Windows blocks input to elevated windows",
                    ),
                ),
                row(
                    tr("解决", "Fix"),
                    tr(
                        "在被控端安装后台服务，或切换回普通窗口即可恢复控制",
                        "Install the background service on the remote PC, or switch back to a normal window",
                    ),
                ),
            ],
        ),
        _ => return None,
    })
}

const CSV_HEADER: &str = "t_s,fps,mbps,rate_mbps,path,path_rtt_ms,frame_rtt_p50_ms,frame_rtt_p95_ms,host_p50_ms,host_p95_ms,encode_p50_ms,decode_p50_ms,local_p50_ms,local_p95_ms,total_est_ms,input_p50_ms,input_p95_ms,skipped_pct,size_p50_pct,size_max_pct,key_requests,lost,decode_errors,recovered,failed,sim_dropped,fec_pct,max_gap_ms,resend_asked,resend_saved";

/// One outstanding local write per viewer. A stalled helper cannot block stats,
/// decoding, or shutdown. Retry failure at most three times per refresh period.
#[derive(Default)]
struct DirectReport {
    observed: Option<SocketAddr>,
    next: Option<Instant>,
    attempts: u8,
    pending: Option<std::thread::JoinHandle<(SocketAddr, bool)>>,
}

impl DirectReport {
    fn observe(&mut self, conn: &Connection) {
        let now = Instant::now();
        let direct = net::direct_addr(conn);
        if self.observed != direct {
            self.observed = direct;
            self.next = None;
            self.attempts = 0;
        }
        if self.pending.as_ref().is_some_and(|h| h.is_finished()) {
            let outcome = self.pending.take().unwrap().join().ok();
            if let Some((addr, accepted)) = outcome
                && Some(addr) == direct
                && accepted
            {
                self.next = Some(now + crate::node::VIEW_HINT_TTL / 2);
                self.attempts = 0;
            }
        }
        let Some(addr) = direct else { return };
        if self.pending.is_some() || self.next.is_some_and(|due| now < due) {
            return;
        }
        self.attempts += 1;
        let delay = if self.attempts >= 3 {
            self.attempts = 0;
            crate::node::VIEW_HINT_TTL / 2
        } else {
            Duration::from_secs(2u64.pow(self.attempts.into()))
        };
        self.next = Some(now + delay);
        let req = format!("direct-seen\t{}\t{addr}", conn.remote_id());
        self.pending = std::thread::Builder::new().name("view-direct-seen".into()).spawn(move || {
            let accepted = crate::node::call_here_with_wait(&req, Duration::from_millis(250))
                .is_ok_and(|reply| reply == "ok\t");
            (addr, accepted)
        }).ok();
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn stats_loop(
    sh: Arc<Shared>,
    wstate: Arc<WindowState>,
    counters: Arc<Mutex<RxCounters>>,
    encoder: String,
    csv: Option<PathBuf>,
    seconds: Option<u64>,
    probe: bool,
    from_lobby: bool,
) -> Result<()> {
    use std::io::Write;
    let mut file = match &csv {
        Some(p) => {
            let new = !p.exists();
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p)?;
            if new {
                writeln!(f, "{CSV_HEADER}")?;
            }
            Some(f)
        }
        None => None,
    };
    let mut probe_done = !probe;
    let mut last_path = String::new();
    let mut direct_report = from_lobby.then(DirectReport::default);
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    for t in 1u64.. {
        tick.tick().await;
        if sh.quit.load(Ordering::Relaxed) || wstate.closed.load(Ordering::Relaxed) {
            return Ok(());
        }
        if sh.reconnecting.load(Ordering::Relaxed) {
            continue;
        }
        let conn = sh.active_conn.lock().unwrap().clone();
        // The task waiting on `closed()` shows why and closes the window, or
        // rejoins: then keep going even if it has not set `reconnecting` yet.
        if let Some(reason) = conn.close_reason() {
            if privacy_rebind(&reason) || rejoin_for(&reason, sh.silent.load(Ordering::SeqCst)).is_some() {
                continue;
            }
            return Ok(());
        }
        let r = std::mem::take(&mut *sh.render.lock().unwrap());
        let host = sh.host.lock().unwrap().take().unwrap_or_default();
        let inp = std::mem::take(&mut *sh.input_rtt.lock().unwrap());
        let k = std::mem::take(&mut *counters.lock().unwrap());
        let (path, path_addr, path_rtt) = net::selected_path(&conn);
        if path_addr != last_path {
            log!("path now {path_addr} ({path_rtt:.0} ms); open: {}", net::describe_paths(&conn));
            last_path = path_addr;
        }
        if let Some(report) = &mut direct_report {
            report.observe(&conn);
        }
        let ms = |us: u32| us as f64 / 1000.0;
        let (host_ms, local_ms) = (percentile(&r.host_ms, 50.0), percentile(&r.local_ms, 50.0));
        // One way for a whole frame: its round trip minus the ack's way back.
        let frame_rtt = ms(host.frame_rtt_p50_us);
        let net_ms = (frame_rtt - path_rtt / 2.0).max(path_rtt / 2.0);
        let total = host_ms + net_ms + local_ms;
        let (in50, in95) = (percentile(&inp, 50.0), percentile(&inp, 95.0));
        let skipped = host.skipped_pm as f64 / 10.0;
        let mbps = k.bytes as f64 * 8.0 / 1e6;
        let rate_mbps = host.rate_kbps as f64 / 1000.0;
        let decode_ms = percentile(&r.decode_ms, 50.0);
        let (sw, sh_) = *wstate.stream.lock().unwrap();
        let path_ui = match path {
            net::PathKind::None => tr("无通路", "No path"),
            net::PathKind::Direct => tr("直连", "Direct"),
            net::PathKind::Relay => tr("中转", "Relay"),
            net::PathKind::Public => tr("公共节点", "Public relay"),
        };
        let rows = vec![
            (
                tr("画面", "Display").to_string(),
                if is_en() {
                    format!("{sw}×{sh_} · {} fps · {mbps:.1} Mbps", r.presented)
                } else {
                    format!("{sw}×{sh_} · {} 帧/秒 · {mbps:.1} Mbps", r.presented)
                },
            ),
            (
                tr("线路", "Route").to_string(),
                if is_en() {
                    format!("{path_ui} · RTT {path_rtt:.0} ms")
                } else {
                    format!("{path_ui} · 往返 {path_rtt:.0} ms")
                },
            ),
            (tr("画面延迟约", "Display latency").to_string(), format!("{total:.0} ms")),
            (
                tr("被控端 + 网络 + 本机", "Host + Net + Local").to_string(),
                format!("{host_ms:.1} + {net_ms:.1} + {local_ms:.1} ms"),
            ),
            (tr("键鼠往返", "Input RTT").to_string(), format!("{in50:.0} ms")),
            (tr("跳帧", "Skipped frames").to_string(), format!("{skipped:.1}%")),
        ];
        let paused = sh.paused.load(Ordering::Relaxed);
        let raw_hint = sh.hint.load(Ordering::Relaxed);
        let hint = hint_text(raw_hint);
        let no_sas = sh.no_sas.lock().unwrap().is_some_and(|t| t.elapsed() < NO_SAS_SHOWN);
        let (tone, badge) = match path {
            _ if paused => (toolbar::Tone::Bad, tr("正在找直连…", "Finding direct path…").to_string()),
            net::PathKind::Direct => (toolbar::Tone::Good, format!("{} · {path_rtt:.0} ms", tr("直连", "Direct"))),
            net::PathKind::Relay => (toolbar::Tone::Fair, format!("{} · {path_rtt:.0} ms", tr("中转", "Relay"))),
            _ => (toolbar::Tone::Bad, path_ui.to_string()),
        };
        let shown = if no_sas && matches!(raw_hint, crate::proto::HINT_NONE | crate::proto::HINT_ELEVATED) {
            hint_text(crate::proto::HINT_NO_SAS)
        } else {
            hint
        };
        match shown {
            Some((text, lines)) => toolbar::update(toolbar::Tone::Bad, text.to_string(), [lines, rows].concat(), true),
            None => toolbar::update(tone, badge, rows, paused),
        }
        let my_window = net::path_congestion(&conn).map_or(0, |c| c.0 / 1000);
        println!(
            "{t:>4}s {:>3} fps {mbps:>5.1}/{rate_mbps:>4.1} Mbps {} {path_rtt:>5.1} ms | host {host_ms:>5.1} (enc {:>4.1}) net {net_ms:>5.1} local {local_ms:>5.1} = {total:>5.1} ms | decode {decode_ms:>4.1} ms | input {in50:>5.1}/{in95:>5.1} ms | skip {skipped:>4.1}% | size {:>3}/{:>4}% | lost {} keyreq {} resent {}/{} | fec {} rec {} fail {} gap {:.0} ms | own window {my_window} KB",
            r.presented,
            net::path_label(path),
            ms(host.encode_p50_us),
            host.size_p50_pct,
            host.size_max_pct,
            k.lost,
            k.key_requests,
            k.resend_saved,
            k.resend_asked,
            k.fec_pct,
            k.recovered,
            k.failed,
            r.max_gap_ms,
        );
        if let Some(f) = file.as_mut() {
            writeln!(
                f,
                "{t},{},{mbps:.2},{rate_mbps:.2},{},{path_rtt:.2},{frame_rtt:.2},{:.2},{host_ms:.2},{:.2},{:.2},{decode_ms:.2},{local_ms:.2},{:.2},{total:.2},{in50:.2},{in95:.2},{skipped:.1},{},{},{},{},{},{},{},{},{},{:.1},{},{}",
                r.presented,
                net::path_label(path),
                ms(host.frame_rtt_p95_us),
                percentile(&r.host_ms, 95.0),
                ms(host.encode_p50_us),
                percentile(&r.local_ms, 95.0),
                host.size_p50_pct,
                host.size_max_pct,
                k.key_requests,
                k.lost,
                r.errors,
                k.recovered,
                k.failed,
                k.sim_dropped,
                k.fec_pct,
                r.max_gap_ms,
                k.resend_asked,
                k.resend_saved,
            )?;
        }
        if t == 1 {
            log!("encoder on host: {encoder}");
        }
        if !probe_done && sh.first_present.is_completed() {
            probe_done = true;
            run_probe(&sh).await;
        }
        if seconds.is_some_and(|s| t >= s) {
            window::close();
            return Ok(());
        }
    }
    bail!("unreachable")
}

/// Moves the host's pointer to a few points and reports where it landed.
async fn run_probe(sh: &Shared) {
    let points = [(0.1, 0.1), (0.5, 0.5), (0.9, 0.2), (0.25, 0.85), (0.999, 0.999)];
    let mut worst: f64 = 0.0;
    for (fx, fy) in points {
        let (x, y) = ((fx * 65535.0) as u16, (fy * 65535.0) as u16);
        sh.probe.lock().unwrap().clear();
        let _ = sh.ctrl.send(Msg::Probe { x, y });
        let mut reply = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if let Some(p) = sh.probe.lock().unwrap().first().copied() {
                reply = Some(p);
                break;
            }
        }
        match reply {
            Some((rx, ry)) => {
                let ex = (rx as f64 - x as f64).abs() / 655.35;
                let ey = (ry as f64 - y as f64).abs() / 655.35;
                worst = worst.max(ex).max(ey);
                log!(
                    "probe ({fx:.3}, {fy:.3}) -> ({:.3}, {:.3}), error {ex:.2}% / {ey:.2}%",
                    rx as f64 / 65535.0,
                    ry as f64 / 65535.0
                );
            }
            None => log!("probe ({fx:.3}, {fy:.3}): no reply"),
        }
    }
    log!("probe worst error {worst:.2}% of the picture size");
}

/// Runs the lines of `--script` as they are appended (see `ViewArgs::script`).
pub(super) async fn script_loop(sh: &Shared, path: &std::path::Path) {
    let mut done = 0usize;
    while !sh.quit.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let lines: Vec<&str> = text.split_inclusive('\n').filter(|l| l.ends_with('\n')).collect();
        for line in lines.iter().skip(done) {
            script_line(sh, line.trim()).await;
        }
        done = done.max(lines.len());
    }
}

/// `picture res auto|native|1440|1080|720`, `picture fps auto|N`, `picture mbps N`
/// (0 = 自动), `picture sharp on|off`: as a click in the 画面 menu.
fn picture_line(f: &[&str]) -> bool {
    use crate::quality::{self, Res};
    let res = match f.get(1).copied() {
        Some("auto") => Some(Res::Auto),
        Some("native") => Some(Res::Native),
        Some(v) => v.parse().ok().filter(|&v| v >= 240).map(Res::Short),
        None => None,
    };
    let num = f.get(1).and_then(|v| v.parse::<u16>().ok());
    match (f.first().copied(), res, num) {
        (Some("res"), Some(r), _) => quality::choose(|c| c.res = r),
        (Some("fps"), Some(Res::Auto), _) => quality::choose(|c| c.fps = 0),
        (Some("fps"), _, Some(n)) if n <= 255 => quality::choose(|c| c.fps = n as u8),
        (Some("mbps"), _, Some(n)) => quality::choose(|c| c.mbps = n),
        (Some("sharp"), _, _) if matches!(f.get(1).copied(), Some("on" | "off")) => {
            quality::choose(|c| c.sharp = f[1] == "on")
        }
        (Some("route"), _, _) if matches!(f.get(1).copied(), Some("auto" | "relay")) => {
            quality::choose(|c| c.relay_only = f[1] == "relay")
        }
        _ => return false,
    }
    true
}

async fn script_line(sh: &Shared, line: &str) {
    let f: Vec<&str> = line.split_whitespace().collect();
    let pos = |i: usize| f.get(i)?.parse::<f64>().ok().map(|v| (v.clamp(0.0, 1.0) * 65535.0).round() as u16);
    let pause = || tokio::time::sleep(Duration::from_millis(40));
    let ok = match f.first().copied() {
        Some(cmd @ ("move" | "click")) => match (pos(1), pos(2)) {
            (Some(x), Some(y)) => {
                let _ = sh.ctrl.send(Msg::MouseMove { x, y });
                if cmd == "click" {
                    pause().await;
                    let _ = sh.ctrl.send(Msg::MouseButton { button: 0, down: true });
                    pause().await;
                    let _ = sh.ctrl.send(Msg::MouseButton { button: 0, down: false });
                }
                true
            }
            _ => false,
        },
        Some("keys") => {
            let scans: Vec<u16> =
                f[1..].iter().filter_map(|s| u16::from_str_radix(s.trim_start_matches("0x"), 16).ok()).collect();
            for &scan in &scans {
                let _ = sh.ctrl.send(Msg::Key { scan, down: true });
                pause().await;
            }
            for &scan in scans.iter().rev() {
                let _ = sh.ctrl.send(Msg::Key { scan, down: false });
                pause().await;
            }
            !scans.is_empty()
        }
        Some("shot") if f.len() >= 2 => {
            // The rest of the line, so the path may contain spaces.
            *sh.shot.lock().unwrap() = Some(PathBuf::from(line["shot".len()..].trim()));
            true
        }
        Some("sas") => {
            let _ = sh.ctrl.send(Msg::ReleaseAll);
            let _ = sh.ctrl.send(Msg::SendSas);
            true
        }
        Some("monitor") => {
            use crate::keys::MonitorKey;
            let key = match f.get(1).copied() {
                Some("next") => Some(MonitorKey::Next),
                Some("prev") => Some(MonitorKey::Prev),
                Some(n) => n.parse::<u16>().ok().filter(|n| (1..=256).contains(n)).map(|n| MonitorKey::Pick((n - 1) as u8)),
                None => None,
            };
            if let Some(k) = key {
                window::pick_monitor(k);
            }
            key.is_some()
        }
        Some("probe") => {
            run_probe(sh).await;
            true
        }
        Some("picture") => picture_line(&f[1..]),
        Some("full") => {
            window::toggle_fullscreen();
            true
        }
        Some("privacy") => match f.get(1).copied() {
            Some("on") => {
                window::request_privacy_screen(true);
                true
            }
            Some("off") => {
                window::request_privacy_screen(false);
                true
            }
            _ => false,
        },
        _ => false,
    };
    log!("script: {line}{}", if ok { "" } else { " (not understood)" });
}
