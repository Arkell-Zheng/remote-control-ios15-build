//! macOS: the popup asking whether a device may control this Mac. AppKit
//! windows belong to the main thread, which the lobby's event loop owns (and
//! a headless `host` has none), so the popup is a system dialog shown by
//! `osascript` in a process of its own. As on Windows: Return does not
//! allow (the default button is Deny), Esc denies, and no answer within the
//! countdown denies. A trusted device also gets "Always allow", which makes
//! it one of "my devices" so it is not asked again (reaching the Mac from
//! outside would otherwise need someone at it to click).

use std::{
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::sync::oneshot;

use crate::i18n::{is_en, tr};

static ACTIVE_PROMPTS: AtomicUsize = AtomicUsize::new(0);

struct PromptGuard;

impl PromptGuard {
    fn enter() -> Self {
        ACTIVE_PROMPTS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for PromptGuard {
    fn drop(&mut self) {
        ACTIVE_PROMPTS.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) fn is_prompt_active() -> bool {
    ACTIVE_PROMPTS.load(Ordering::Acquire) > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    New { via_code: bool },
    Trusted,
    Terminal { trusted: bool, via_code: bool },
    Remember,
    Files,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum Answer {
    Allow,
    /// Allow, and from now on without asking (makes it "my device").
    AllowAlways,
    Deny,
    NoAnswer,
    Cancelled,
}

struct Prompt<C> {
    cancelled: bool,
    child: Option<C>,
}

impl<C> Prompt<C> {
    fn new() -> Self {
        Self { cancelled: false, child: None }
    }

    fn register(&mut self, child: C) -> Result<(), C> {
        if self.cancelled {
            return Err(child);
        }
        self.child = Some(child);
        Ok(())
    }

    fn cancel(&mut self, stop: impl FnOnce(&mut C)) {
        if !self.cancelled {
            self.cancelled = true;
            if let Some(child) = &mut self.child {
                stop(child);
            }
        }
    }

    fn answer(&self, answer: Answer) -> Answer {
        if self.cancelled { Answer::Cancelled } else { answer }
    }
}

pub struct Asking {
    prompt: Arc<Mutex<Prompt<Child>>>,
    pub rx: oneshot::Receiver<Answer>,
}

impl Asking {
    pub fn cancel(&self) {
        self.prompt.lock().unwrap().cancel(|child| {
            let _ = child.kill(); // The worker reaps it.
        });
    }
}

/// AppleScript string literal.
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Shows the popup; the answer arrives on `Asking::rx`.
pub fn ask(name: &str, kind: Kind, wait: Duration) -> Asking {
    ask_with_preview(name, kind, wait, "")
}

pub fn ask_with_preview(name: &str, kind: Kind, wait: Duration, preview: &str) -> Asking {
    let (tx, rx) = oneshot::channel();
    let prompt = Arc::new(Mutex::new(Prompt::new()));
    let wait_s = wait.as_secs().max(1);
    let heading = match (kind, is_en()) {
        (Kind::Remember, true) => format!("{name} wants to remember this Mac"),
        (Kind::Remember, false) => format!("{name} 请求互相记住本机"),
        (Kind::Text, true) => format!("{name} wants to send text"),
        (Kind::Text, false) => format!("{name} 想发送文字"),
        (Kind::Files, true) => format!("{name} wants to send files"),
        (Kind::Files, false) => format!("{name} 想给本机发送文件"),
        (Kind::Terminal { .. }, true) => format!("{name} wants terminal / Agent control on this Mac"),
        (Kind::Terminal { .. }, false) => format!("{name} 请求终端 / Agent 控制本机"),
        (_, true) => format!("{name} wants to control this Mac"),
        (_, false) => format!("{name} 请求控制本机"),
    };
    let what = match kind {
        Kind::Trusted => tr(
            "信任设备（「始终允许」将设为我的设备，免确认远控及远程管理）",
            "Trusted device (\"Always Allow\" adds to My Devices for unattended control & management)",
        ),
        Kind::Terminal { trusted: true, .. } => tr(
            "信任设备 · 允许后 10 分钟内连续操作免重复确认（「始终允许」将设为我的设备）",
            "Trusted device · 10 min idle grace (\"Always Allow\" adds to My Devices)",
        ),
        Kind::Terminal { trusted: false, via_code: true } => tr(
            "临时设备 · 经连接码 · 10 分钟内免重复确认",
            "Temporary device · via code · 10 min idle grace",
        ),
        Kind::Terminal { trusted: false, via_code: false } => tr(
            "临时设备 · 来自局域网 · 10 分钟内免重复确认",
            "Temporary device · on LAN · 10 min idle grace",
        ),
        Kind::New { via_code: true } => tr("临时设备 · 经连接码", "Temporary device · via code"),
        Kind::New { via_code: false } => tr("临时设备 · 来自局域网", "Temporary device · on LAN"),
        Kind::Remember => tr("同意后仅互相可见，控制仍需确认", "Visible after agreeing; control still asks"),
        Kind::Text => preview,
        Kind::Files => tr("仅本次允许接收文件", "Accept files for this connection only"),
    };
    let left = if is_en() {
        format!("{what}\nAuto-deny in {wait_s} s")
    } else {
        format!("{what}\n{wait_s} 秒后自动拒绝")
    };
    let allow = if kind == Kind::Remember { tr("同意", "Agree") } else { tr("允许", "Allow") };
    let deny = tr("拒绝", "Deny");
    let always = tr("始终允许", "Always Allow");
    // Only a remembered device can become "my device"; a temporary one is
    // remembered first.
    let buttons = if matches!(kind, Kind::Trusted | Kind::Terminal { trusted: true, .. }) {
        format!("{{{}, {}, {}}}", quote(deny), quote(always), quote(allow))
    } else {
        format!("{{{}, {}}}", quote(deny), quote(allow))
    };
    let script = format!(
        "display dialog {} with title {} buttons {} default button {} cancel button {} giving up after {} with icon caution",
        quote(&format!("{heading}\n\n{left}")),
        quote(tr("远程控制", "Remote Control")),
        buttons,
        quote(deny),
        quote(deny),
        wait_s
    );
    let worker = prompt.clone();
    let allow = allow.to_string();
    let guard = PromptGuard::enter();
    if let Err(e) = std::thread::Builder::new()
        .name("consent".into())
        .spawn(move || {
            let _guard = guard;
            if worker.lock().unwrap().cancelled || tx.is_closed() {
                let _ = tx.send(Answer::Cancelled);
                return;
            }
            let spawned = Command::new("/usr/bin/osascript")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let mut c = match spawned {
                Ok(c) => c,
                Err(e) => {
                    crate::log!("consent: osascript: {e}");
                    let _ = tx.send(worker.lock().unwrap().answer(Answer::NoAnswer));
                    return;
                }
            };
            let input = c.stdin.take();
            let stdout = c.stdout.take();
            // Publish the process before writing: even a blocked pipe write must be cancellable.
            let registered = worker.lock().unwrap().register(c);
            if let Err(mut c) = registered {
                drop(input);
                drop(stdout);
                let _ = c.kill();
                let _ = c.wait();
                let _ = tx.send(Answer::Cancelled);
                return;
            }
            let wrote = input.is_some_and(|mut s| std::io::Write::write_all(&mut s, script.as_bytes()).is_ok());
            let mut out = String::new();
            let read = wrote && stdout.is_some_and(|mut s| std::io::Read::read_to_string(&mut s, &mut out).is_ok());
            if !read && let Some(c) = &mut worker.lock().unwrap().child {
                let _ = c.kill();
            }
            // EOF usually coincides with exit. Keep the child reachable by cancel() if it doesn't.
            let status = loop {
                let mut state = worker.lock().unwrap();
                let Some(child) = &mut state.child else { break None };
                match child.try_wait() {
                    Ok(Some(status)) => {
                        state.child.take();
                        break Some(status);
                    }
                    Err(e) => {
                        crate::log!("consent: waiting for osascript: {e}");
                        let mut child = state.child.take().unwrap();
                        drop(state);
                        let _ = child.kill();
                        let _ = child.wait();
                        break None;
                    }
                    Ok(None) => {}
                }
                drop(state);
                std::thread::sleep(Duration::from_millis(10));
            };
            let answer = if !read || out.contains("gave up:true") {
                Answer::NoAnswer
            } else if status.is_some_and(|s| s.success()) && out.contains(&format!("button returned:{always}")) {
                Answer::AllowAlways
            } else if status.is_some_and(|s| s.success()) && out.contains(&format!("button returned:{allow}")) {
                Answer::Allow
            } else {
                Answer::Deny
            };
            let _ = tx.send(worker.lock().unwrap().answer(answer));
        })
    {
        crate::log!("consent: starting worker: {e}");
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Answer::NoAnswer);
        return Asking { prompt, rx };
    }
    Asking { prompt, rx }
}

/// Brings the popup forward (the lobby's "Show" on its banner).
pub fn peek() {
    // Start the waiter first: failure to create the thread cannot orphan a child.
    if let Err(e) = std::thread::Builder::new().name("consent-peek".into()).spawn(|| {
        if let Err(e) = Command::new("/usr/bin/osascript")
            .arg("-e")
            .arg("tell application \"System Events\" to set frontmost of (first process whose name is \"osascript\") to true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            crate::log!("consent: showing dialog: {e}");
        }
    }) {
        crate::log!("consent: starting peek worker: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_before_register_returns_child_to_worker_for_reaping() {
        let mut prompt = Prompt::new();
        prompt.cancel(|_: &mut u8| panic!("no child yet"));
        assert_eq!(prompt.register(7), Err(7));
        assert!(prompt.child.is_none());
        assert_eq!(prompt.answer(Answer::AllowAlways), Answer::Cancelled);
    }

    #[test]
    fn cancel_after_register_stops_once_and_preserves_worker_ownership() {
        let mut prompt = Prompt::new();
        assert_eq!(prompt.register(0), Ok(()));
        prompt.cancel(|stops| *stops += 1);
        prompt.cancel(|_| panic!("already cancelled"));
        assert_eq!(prompt.child.take(), Some(1));
        assert_eq!(prompt.answer(Answer::Allow), Answer::Cancelled);
    }

    #[test]
    fn uncancelled_prompt_preserves_its_answer() {
        let mut prompt = Prompt::new();
        assert_eq!(prompt.register(9), Ok(()));
        assert_eq!(prompt.child.take(), Some(9));
        assert_eq!(prompt.answer(Answer::Deny), Answer::Deny);
        assert_eq!(prompt.answer(Answer::NoAnswer), Answer::NoAnswer);
        assert_eq!(prompt.answer(Answer::Allow), Answer::Allow);
    }

    #[test]
    fn prompt_guard_tracks_active_dialog_count() {
        let g1 = PromptGuard::enter();
        assert!(is_prompt_active());
        let g2 = PromptGuard::enter();
        assert!(is_prompt_active());
        drop(g1);
        assert!(is_prompt_active());
        drop(g2);
        assert!(!is_prompt_active());
    }
}
