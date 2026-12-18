//! Black-screen overlay compatibility mode (`WDA_EXCLUDEFROMCAPTURE`).
//!
//! Covers every active monitor with a fullscreen, topmost, pure-black,
//! click-through layered window excluded from WGC/DXGI desktop capture.
//! Runs in a dedicated child process (`remote-control privacy-overlay`) inside
//! the active console user session so `SetWindowDisplayAffinity` works under
//! DWM even when the host runs as a Session 0 `SYSTEM` service.
//!
//! Hard security & recovery invariants:
//! - `SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)` is ALWAYS applied
//!   BEFORE `ShowWindow(hwnd, SW_SHOWNOACTIVATE)`. Any failure destroys all
//!   windows, prints `ERR <reason>\n`, and exits non-zero.
//! - `SetWindowDisplayAffinity(hwnd, WDA_NONE)` is NEVER called on a visible
//!   window. On `WM_DISPLAYCHANGE`, `WM_DWMCOMPOSITIONCHANGED`, or
//!   `TaskbarCreated`, replacement windows are created hidden, configured with
//!   `WDA_EXCLUDEFROMCAPTURE`, and shown BEFORE old windows are destroyed.
//! - Both active shutdown (`QUIT\n` over stdin) and crash backstops (stdin EOF
//!   -> `WM_QUIT` plus `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) ensure the host
//!   user can never be left stuck behind an orphaned black screen.

use std::{
    cell::RefCell,
    ffi::c_void,
    fs::File,
    io::{BufRead, BufReader, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::{
    Win32::{
        Foundation::{
            COLORREF, CloseHandle, HANDLE, HWND, LPARAM, LRESULT, RECT, WAIT_OBJECT_0, WPARAM,
        },
        Graphics::Gdi::{
            BLACK_BRUSH, BeginPaint, EndPaint, EnumDisplayMonitors, FillRect, GetMonitorInfoW,
            GetStockObject, HBRUSH, HDC, HMONITOR, MONITORINFO, PAINTSTRUCT, UpdateWindow,
        },
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject, TerminateJobObject,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::{CREATE_NO_WINDOW, GetCurrentThreadId, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::{
            CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
            DispatchMessageW, GetClientRect, GetMessageW, GetWindowDisplayAffinity, HTTRANSPARENT,
            HWND_TOPMOST, IDC_ARROW, KillTimer, LWA_ALPHA, LoadCursorW, MA_NOACTIVATE, MSG,
            PostQuitMessage, PostThreadMessageW, RegisterClassW, RegisterWindowMessageW,
            SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SetLayeredWindowAttributes, SetTimer, SetWindowDisplayAffinity, SetWindowPos,
            ShowWindow, TranslateMessage, UnregisterClassW, WDA_EXCLUDEFROMCAPTURE, WM_APP,
            WM_DISPLAYCHANGE, WM_DWMCOMPOSITIONCHANGED, WM_ERASEBKGND, WM_MOUSEACTIVATE,
            WM_NCHITTEST, WM_PAINT, WM_QUIT, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        },
    },
    core::{BOOL, PCWSTR, w},
};

use crate::{log, term_proc};

const CLASS_NAME: PCWSTR = w!("RemoteControlPrivacyOverlay");
const WM_APP_REBUILD: u32 = WM_APP + 1;
const TOPMOST_TIMER_ID: usize = 1;
const TOPMOST_TIMER_MS: u32 = 250;
const READY_TIMEOUT: Duration = Duration::from_secs(5);
const STOP_WAIT_MS: u32 = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum OverlaySignal {
    Ready,
    Err(String),
    Other,
}

pub(crate) fn parse_overlay_signal(line: &str) -> OverlaySignal {
    let trimmed = line.trim();
    if trimmed == "READY" {
        OverlaySignal::Ready
    } else if let Some(rest) = trimmed.strip_prefix("ERR ") {
        OverlaySignal::Err(rest.trim().to_owned())
    } else if trimmed == "ERR" {
        OverlaySignal::Err("unknown error".to_owned())
    } else {
        OverlaySignal::Other
    }
}

pub(crate) fn normalize_monitor_rects(rects: Vec<RECT>) -> Vec<RECT> {
    let mut out: Vec<RECT> = rects
        .into_iter()
        .filter(|r| r.right > r.left && r.bottom > r.top)
        .collect();
    out.sort_by_key(|r| (r.left, r.top, r.right, r.bottom));
    out.dedup_by(|a, b| a.left == b.left && a.top == b.top && a.right == b.right && a.bottom == b.bottom);
    out
}

struct OverlayLoopState {
    main_tid: u32,
    taskbar_created_msg: u32,
    windows: Vec<HWND>,
    rebuild_pending: bool,
}

thread_local! {
    static LOOP_STATE: RefCell<Option<OverlayLoopState>> = const { RefCell::new(None) };
}

fn emit_line(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

struct MonitorEnumState {
    rects: Vec<RECT>,
    failed: bool,
}

unsafe extern "system" fn enum_monitors_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let state = unsafe { &mut *(lparam.0 as *mut MonitorEnumState) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(hmon, &mut info) }.as_bool() {
        state.failed = true;
        return BOOL(0);
    }
    state.rects.push(info.rcMonitor);
    BOOL(1)
}

fn enumerate_monitor_rects() -> Result<Vec<RECT>> {
    let mut state = MonitorEnumState {
        rects: Vec::new(),
        failed: false,
    };
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitors_proc),
            LPARAM(&mut state as *mut MonitorEnumState as isize),
        )
    };
    if state.failed {
        bail!("GetMonitorInfoW failed while enumerating monitors for black-screen overlay");
    }
    if !ok.as_bool() {
        bail!("EnumDisplayMonitors failed");
    }
    let rects = normalize_monitor_rects(state.rects);
    if rects.is_empty() {
        bail!("no active monitors found for black-screen overlay");
    }
    Ok(rects)
}

unsafe fn destroy_windows(hwnds: Vec<HWND>) {
    for (i, hwnd) in hwnds.into_iter().enumerate() {
        if i == 0 {
            let _ = unsafe { KillTimer(Some(hwnd), TOPMOST_TIMER_ID) };
        }
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

/// Creates a full set of per-monitor overlay windows, applying
/// `WDA_EXCLUDEFROMCAPTURE` to every window BEFORE showing any of them.
unsafe fn create_and_show_windows(hinstance: windows::Win32::Foundation::HMODULE) -> Result<Vec<HWND>> {
    let rects = enumerate_monitor_rects()?;
    let ex_style = WS_EX_TOPMOST
        | WS_EX_TRANSPARENT
        | WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE
        | WS_EX_LAYERED;

    let mut created = Vec::with_capacity(rects.len());
    for rect in &rects {
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let hwnd = match unsafe {
            CreateWindowExW(
                ex_style,
                CLASS_NAME,
                w!(""),
                WS_POPUP,
                rect.left,
                rect.top,
                width,
                height,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
        } {
            Ok(h) => h,
            Err(e) => {
                unsafe { destroy_windows(created) };
                return Err(anyhow!("CreateWindowExW failed: {e:#}"));
            }
        };
        created.push(hwnd);

        if let Err(e) = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA) } {
            unsafe { destroy_windows(created) };
            return Err(anyhow!("SetLayeredWindowAttributes failed: {e:#}"));
        }

        // HARD INVARIANT: apply WDA_EXCLUDEFROMCAPTURE BEFORE ShowWindow.
        if let Err(e) = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
            unsafe { destroy_windows(created) };
            return Err(anyhow!(
                "SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE) failed (requires Windows 10 2004+ with DWM): {e:#}"
            ));
        }
    }

    for (&hwnd, rect) in created.iter().zip(&rects) {
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        if let Err(e) = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        } {
            unsafe { destroy_windows(created) };
            return Err(anyhow!("SetWindowPos(HWND_TOPMOST) failed: {e:#}"));
        }
        let mut affinity = 0u32;
        if let Err(e) = unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) } {
            unsafe { destroy_windows(created) };
            return Err(anyhow!("GetWindowDisplayAffinity verify failed: {e:#}"));
        }
        if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
            unsafe { destroy_windows(created) };
            return Err(anyhow!(
                "display affinity mismatch after show: expected 0x{:X}, got 0x{:X}",
                WDA_EXCLUDEFROMCAPTURE.0,
                affinity
            ));
        }
        let _ = unsafe { UpdateWindow(hwnd) };
    }

    if let Some(&first) = created.first() {
        let _ = unsafe { SetTimer(Some(first), TOPMOST_TIMER_ID, TOPMOST_TIMER_MS, None) };
    }

    Ok(created)
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let hdc = HDC(wparam.0 as *mut c_void);
            let mut rc = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut rc) }.is_ok() {
                let brush = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
                let _ = unsafe { FillRect(hdc, &rc, brush) };
            }
            LRESULT(1)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_invalid() {
                let brush = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
                let _ = unsafe { FillRect(hdc, &ps.rcPaint, brush) };
                let _ = unsafe { EndPaint(hwnd, &ps) };
            }
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_TIMER if wparam.0 == TOPMOST_TIMER_ID => {
            let windows: Vec<HWND> = LOOP_STATE.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .map(|st| st.windows.clone())
                    .unwrap_or_default()
            });
            for w in windows {
                let _ = unsafe {
                    SetWindowPos(
                        w,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    )
                };
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DWMCOMPOSITIONCHANGED => {
            schedule_rebuild();
            LRESULT(0)
        }
        _ => {
            let is_taskbar_created = LOOP_STATE.with(|cell| {
                cell.borrow()
                    .as_ref()
                    .is_some_and(|st| st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg)
            });
            if is_taskbar_created {
                schedule_rebuild();
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn schedule_rebuild() {
    LOOP_STATE.with(|cell| {
        if let Some(st) = cell.borrow_mut().as_mut()
            && !st.rebuild_pending
        {
            if unsafe { PostThreadMessageW(st.main_tid, WM_APP_REBUILD, WPARAM(0), LPARAM(0)) }.is_ok() {
                st.rebuild_pending = true;
            } else {
                unsafe { PostQuitMessage(1) };
            }
        }
    });
}

/// Entry point for the `remote-control privacy-overlay` child process.
pub fn serve() -> Result<()> {
    let res = serve_inner();
    if let Err(e) = &res {
        let single_line = format!("{e:#}").replace(['\r', '\n'], " ");
        emit_line(&format!("ERR {single_line}"));
    }
    res
}

fn serve_inner() -> Result<()> {
    let hinstance = unsafe { GetModuleHandleW(None) }.context("GetModuleHandleW")?;
    let black_brush = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.ok().unwrap_or_default();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance.into(),
        hCursor: cursor,
        hbrBackground: black_brush,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    let atom = unsafe { RegisterClassW(&wc) };
    if atom == 0 {
        bail!("RegisterClassW failed");
    }

    let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let main_tid = unsafe { GetCurrentThreadId() };

    let initial_windows = match unsafe { create_and_show_windows(hinstance) } {
        Ok(w) => w,
        Err(e) => {
            let _ = unsafe { UnregisterClassW(CLASS_NAME, Some(hinstance.into())) };
            return Err(e);
        }
    };

    LOOP_STATE.with(|cell| {
        *cell.borrow_mut() = Some(OverlayLoopState {
            main_tid,
            taskbar_created_msg,
            windows: initial_windows,
            rebuild_pending: false,
        });
    });

    // Start stdin watchdog BEFORE signaling READY so parent crash/QUIT exit is guaranteed.
    if let Err(e) = thread::Builder::new()
        .name("privacy-overlay-stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            let mut reader = BufReader::new(stdin.lock());
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if line.trim().eq_ignore_ascii_case("QUIT") {
                            break;
                        }
                    }
                }
            }
            if unsafe { PostThreadMessageW(main_tid, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_err() {
                std::process::exit(0);
            }
        })
    {
        let leftover = LOOP_STATE.with(|cell| {
            cell.borrow_mut()
                .take()
                .map(|st| st.windows)
                .unwrap_or_default()
        });
        unsafe { destroy_windows(leftover) };
        let _ = unsafe { UnregisterClassW(CLASS_NAME, Some(hinstance.into())) };
        return Err(anyhow!("failed to start privacy-overlay stdin watchdog: {e:#}"));
    }

    // Signal readiness only after every monitor window has WDA_EXCLUDEFROMCAPTURE active, is shown,
    // and the stdin watchdog is running.
    emit_line("READY");

    let mut exit_err: Option<anyhow::Error> = None;
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        if msg.hwnd.0.is_null() && msg.message == WM_APP_REBUILD {
            LOOP_STATE.with(|cell| {
                if let Some(st) = cell.borrow_mut().as_mut() {
                    st.rebuild_pending = false;
                }
            });
            // Atomic replacement: create + apply WDA_EXCLUDEFROMCAPTURE + show new windows
            // BEFORE destroying old windows. Never call WDA_NONE on a visible window.
            match unsafe { create_and_show_windows(hinstance) } {
                Ok(new_windows) => {
                    let old_windows = LOOP_STATE.with(|cell| {
                        cell.borrow_mut()
                            .as_mut()
                            .map(|st| std::mem::replace(&mut st.windows, new_windows))
                            .unwrap_or_default()
                    });
                    unsafe { destroy_windows(old_windows) };
                }
                Err(e) => {
                    exit_err = Some(e);
                    unsafe { PostQuitMessage(1) };
                }
            }
            continue;
        }
        let _ = unsafe { TranslateMessage(&msg) };
        let _ = unsafe { DispatchMessageW(&msg) };
    }

    let leftover = LOOP_STATE.with(|cell| {
        cell.borrow_mut()
            .take()
            .map(|st| st.windows)
            .unwrap_or_default()
    });
    unsafe { destroy_windows(leftover) };
    let _ = unsafe { UnregisterClassW(CLASS_NAME, Some(hinstance.into())) };

    if let Some(e) = exit_err {
        return Err(e);
    }
    Ok(())
}

struct OwnedJob(HANDLE);
unsafe impl Send for OwnedJob {}
unsafe impl Sync for OwnedJob {}

impl OwnedJob {
    fn create_kill_on_close() -> Result<Self> {
        unsafe {
            let job = CreateJobObjectW(None, PCWSTR::null()).context("CreateJobObjectW")?;
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if let Err(e) = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const c_void,
                size,
            ) {
                let _ = CloseHandle(job);
                return Err(e).context("SetInformationJobObject");
            }
            Ok(Self(job))
        }
    }

    fn assign(&self, proc: HANDLE) -> Result<()> {
        unsafe { AssignProcessToJobObject(self.0, proc) }.context("AssignProcessToJobObject")
    }

    fn terminate(&self) {
        unsafe {
            let _ = TerminateJobObject(self.0, 1);
        }
    }
}

impl Drop for OwnedJob {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

enum OverlayChild {
    Service {
        proc: term_proc::Proc,
        stdin: Option<File>,
    },
    User {
        child: Child,
        stdin: Option<ChildStdin>,
        job: Option<OwnedJob>,
    },
}

impl OverlayChild {
    fn stop_and_kill(&mut self) {
        match self {
            OverlayChild::Service { proc, stdin } => {
                if let Some(mut s) = stdin.take() {
                    let _ = s.write_all(b"QUIT\n").and_then(|()| s.flush());
                }
                let exited = unsafe { WaitForSingleObject(proc.handle(), STOP_WAIT_MS) == WAIT_OBJECT_0 };
                if !exited {
                    proc.kill();
                }
            }
            OverlayChild::User { child, stdin, job } => {
                if let Some(mut s) = stdin.take() {
                    let _ = s.write_all(b"QUIT\n").and_then(|()| s.flush());
                }
                let deadline = Instant::now() + Duration::from_millis(STOP_WAIT_MS as u64);
                let mut exited = false;
                while Instant::now() < deadline {
                    match child.try_wait() {
                        Ok(Some(_)) => {
                            exited = true;
                            break;
                        }
                        Ok(None) => thread::sleep(Duration::from_millis(20)),
                        Err(_) => break,
                    }
                }
                if !exited {
                    if let Some(j) = job.as_ref() {
                        j.terminate();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
    }
}

/// Parent-side guard managing the `privacy-overlay` child process lifecycle.
pub(crate) struct OverlayGuard {
    child: OverlayChild,
    alive: Arc<AtomicBool>,
    last_error: Arc<Mutex<Option<String>>>,
}

impl OverlayGuard {
    pub(crate) fn start(service: bool) -> Result<Self> {
        let alive = Arc::new(AtomicBool::new(false));
        let last_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();

        let (mut child, stdout_reader, stderr_reader): (
            OverlayChild,
            Box<dyn std::io::Read + Send>,
            Box<dyn std::io::Read + Send>,
        ) = if service {
            let term_proc::Exec { proc, stdin, stdout, stderr, .. } =
                term_proc::self_piped("privacy-overlay")
                    .context("failed to start privacy-overlay in console user session")?;
            (
                OverlayChild::Service { proc, stdin: Some(stdin) },
                Box::new(stdout),
                Box::new(stderr),
            )
        } else {
            let exe = crate::install::live_exe()
                .or_else(|_| std::env::current_exe().map_err(anyhow::Error::from))
                .context("resolve executable for privacy-overlay")?;
            let mut proc_child = Command::new(&exe)
                .arg("privacy-overlay")
                .creation_flags(CREATE_NO_WINDOW.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .with_context(|| format!("spawn {} privacy-overlay", exe.display()))?;
            let job = match OwnedJob::create_kill_on_close() {
                Ok(j) => {
                    let proc_handle = HANDLE(proc_child.as_raw_handle());
                    if let Err(e) = j.assign(proc_handle) {
                        log!("privacy-overlay: job assign failed (stdin EOF backstop active): {e:#}");
                        None
                    } else {
                        Some(j)
                    }
                }
                Err(e) => {
                    log!("privacy-overlay: job create failed (stdin EOF backstop active): {e:#}");
                    None
                }
            };
            let stdin = proc_child.stdin.take();
            let stdout = proc_child.stdout.take().ok_or_else(|| anyhow!("missing overlay stdout"))?;
            let stderr = proc_child.stderr.take().ok_or_else(|| anyhow!("missing overlay stderr"))?;
            (
                OverlayChild::User { child: proc_child, stdin, job },
                Box::new(stdout),
                Box::new(stderr),
            )
        };

        let _ = thread::Builder::new()
            .name("privacy-overlay-err".into())
            .spawn(move || {
                for line in BufReader::new(stderr_reader).lines().map_while(Result::ok) {
                    log!("privacy-overlay: {line}");
                }
            });

        let alive_reader = alive.clone();
        let err_reader = last_error.clone();
        let _ = thread::Builder::new()
            .name("privacy-overlay-out".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout_reader);
                let mut line = String::new();
                let mut ready_sent = false;
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => {
                            alive_reader.store(false, Ordering::SeqCst);
                            if !ready_sent {
                                let _ = ready_tx.send(Err(anyhow!(
                                    "privacy-overlay exited before becoming ready"
                                )));
                            }
                            break;
                        }
                        Ok(_) => match parse_overlay_signal(&line) {
                            OverlaySignal::Ready if !ready_sent => {
                                ready_sent = true;
                                alive_reader.store(true, Ordering::SeqCst);
                                let _ = ready_tx.send(Ok(()));
                            }
                            OverlaySignal::Err(msg) => {
                                alive_reader.store(false, Ordering::SeqCst);
                                *err_reader.lock().unwrap() = Some(msg.clone());
                                if !ready_sent {
                                    let _ = ready_tx.send(Err(anyhow!("{msg}")));
                                }
                                break;
                            }
                            _ => {}
                        },
                    }
                }
            });

        match ready_rx.recv_timeout(READY_TIMEOUT) {
            Ok(Ok(())) => Ok(Self { child, alive, last_error }),
            Ok(Err(e)) => {
                child.stop_and_kill();
                Err(e)
            }
            Err(_) => {
                child.stop_and_kill();
                bail!("privacy-overlay startup timed out after {}s", READY_TIMEOUT.as_secs());
            }
        }
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    #[allow(dead_code)]
    pub(crate) fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap().clone()
    }

    pub(crate) fn stop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        self.child.stop_and_kill();
    }
}

impl Drop for OverlayGuard {
    fn drop(&mut self) {
        self.stop();
    }
}
