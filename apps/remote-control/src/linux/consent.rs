//! Local, one-use desktop grants. A saved device alone never grants a screen.
use std::{
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use iroh::{EndpointId, endpoint::Connection};
use tokio::sync::oneshot;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Approval {
    Allowed,
    Denied,
    NoAnswer,
    Busy,
    Locked,
    SessionUnavailable,
    Unavailable,
}

pub struct Request {
    pub peer: String,
    pub peer_id: Option<EndpointId>,
    pub purpose: String,
    pub reply: oneshot::Sender<bool>,
}

static LOBBY: AtomicBool = AtomicBool::new(false);
static REQUEST: Mutex<Option<Request>> = Mutex::new(None);

pub fn lobby_visible(visible: bool) {
    LOBBY.store(visible, Ordering::Release);
    if !visible {
        REQUEST.lock().unwrap().take();
    }
}

pub fn take_request() -> Option<Request> {
    REQUEST.lock().unwrap().take()
}

pub fn lobby_active() -> bool {
    LOBBY.load(Ordering::Acquire)
}

// The outer timeout or a disconnect drops ask() at any await. Close our own
// receiver before clearing the slot: the UI may already have taken this prompt
// and a new, unrelated request may be waiting.
struct PendingAnswer(oneshot::Receiver<bool>);

impl Drop for PendingAnswer {
    fn drop(&mut self) {
        let mut pending = REQUEST.lock().unwrap();
        self.0.close();
        if pending.as_ref().is_some_and(|r| r.reply.is_closed()) {
            pending.take();
        }
    }
}

async fn still_unlocked() -> Result<(), Approval> {
    match crate::wayland::unlocked().await {
        Ok(true) => Ok(()),
        Ok(false) => Err(Approval::Locked),
        Err(e) => {
            crate::log!("desktop: cannot verify lock during approval: {e:#}");
            Err(Approval::SessionUnavailable)
        }
    }
}

async fn ask(peer: &str, peer_id: Option<EndpointId>, purpose: &str, preview: Option<&str>) -> Approval {
    if lobby_active() {
        let purpose = match preview {
            Some(text) => format!("{purpose}\n{text}"),
            None => purpose.to_owned(),
        };
        let (reply, answer) = oneshot::channel();
        {
            let mut pending = REQUEST.lock().unwrap();
            if !lobby_active() {
                return Approval::NoAnswer;
            }
            if pending.as_ref().is_some_and(|r| !r.reply.is_closed()) {
                return Approval::Busy;
            }
            *pending = Some(Request { peer: peer.to_owned(), peer_id, purpose, reply });
        }
        let mut answer = PendingAnswer(answer);
        loop {
            tokio::select! {
                reply = &mut answer.0 => return match reply {
                    Ok(true) if lobby_active() => Approval::Allowed,
                    Ok(false) => Approval::Denied,
                    _ => Approval::NoAnswer,
                },
                _ = tokio::time::sleep(Duration::from_millis(300)) => {
                    if !lobby_active() {
                        return Approval::NoAnswer;
                    }
                    if let Err(rejection) = still_unlocked().await {
                        return rejection;
                    }
                }
            }
        }
    }

    if preview.is_some() { return Approval::Unavailable; }

    // The foreground host has no lobby. Use the installed desktop's question
    // dialog, never a background default. Cancelling the future closes it.
    let device_label = crate::i18n::tr("设备", "Device");
    let title = format!("--title={}", crate::i18n::tr("远程控制", "Remote Control"));
    let text = format!("{device_label}: {peer}\n\n{purpose}");
    let mut prompt = tokio::process::Command::new("zenity");
    prompt.args(["--question", "--no-markup", "--default-cancel", &title, "--text", &text]);
    let mut child = match prompt.kill_on_drop(true).spawn() {
        Ok(child) => child,
        Err(e) => {
            crate::log!("desktop: local approval requires the lobby or zenity: {e}");
            return Approval::Unavailable;
        }
    };
    loop {
        tokio::select! {
            status = child.wait() => return match status {
                Ok(status) if status.success() => Approval::Allowed,
                Ok(status) if status.code() == Some(1) => Approval::Denied,
                Ok(status) => {
                    crate::log!("desktop: zenity exited unexpectedly: {status}");
                    Approval::Unavailable
                }
                Err(e) => {
                    crate::log!("desktop: waiting for zenity failed: {e}");
                    Approval::Unavailable
                }
            },
            _ = tokio::time::sleep(Duration::from_millis(300)) => {
                // kill_on_drop also dismisses the dialog on a lock or lost session.
                if let Err(rejection) = still_unlocked().await {
                    return rejection;
                }
            }
        }
    }
}

#[cfg(test)]
static TEST_LOBBY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(test)]
#[tokio::test]
async fn cancelling_text_consent_clears_only_its_own_pending_preview() {
    let _lobby = TEST_LOBBY.lock().await;
    lobby_visible(true);
    let poll_once = async |peer: &'static str| {
        let mut prompt = Box::pin(ask(peer, None, "Accept?", Some("preview")));
        tokio::select! {
            biased;
            _ = &mut prompt => panic!("answer should still be pending"),
            _ = std::future::ready(()) => {}
        }
        prompt
    };
    let first = poll_once("first").await;
    let taken = take_request().unwrap();
    let second = poll_once("second").await;
    drop(first);
    assert!(taken.reply.is_closed());
    assert_eq!(REQUEST.lock().unwrap().as_ref().unwrap().peer, "second");
    drop(second);
    assert!(take_request().is_none());
    lobby_visible(false);
}

#[cfg(test)]
#[tokio::test]
async fn busy_preserves_the_pending_prompt_and_cancellation_is_not_denial() {
    let _lobby = TEST_LOBBY.lock().await;
    lobby_visible(true);
    for (reply, expected) in [
        (None, Approval::NoAnswer),
        (Some(false), Approval::Denied),
        (Some(true), Approval::Allowed),
    ] {
        let (answer, ()) = tokio::join!(
            biased;
            ask("first", None, "Accept?", Some("preview")),
            async {
                assert_eq!(ask("second", None, "Accept?", None).await, Approval::Busy);
                let first = take_request().unwrap();
                assert_eq!(first.peer, "first");
                if let Some(allow) = reply {
                    first.reply.send(allow).unwrap();
                }
            },
        );
        assert_eq!(answer, expected);
    }
    lobby_visible(false);
    assert_eq!(ask("first", None, "Accept?", Some("preview")).await, Approval::Unavailable);
}

pub(super) async fn approved_for_device(conn: &Connection, peer: &str, peer_id: EndpointId, purpose: &str) -> Approval {
    tokio::select! {
        biased;
        _ = conn.closed() => Approval::NoAnswer,
        a = tokio::time::timeout(Duration::from_secs(30), ask(peer, Some(peer_id), purpose, None)) => a.unwrap_or(Approval::NoAnswer),
    }
}

pub(super) async fn approved_with_preview(conn: &Connection, peer: &str, purpose: &str, preview: Option<&str>) -> bool {
    tokio::select! {
        biased;
        _ = conn.closed() => false,
        a = tokio::time::timeout(Duration::from_secs(30), ask(peer, None, purpose, preview)) => {
            a.is_ok_and(|answer| answer == Approval::Allowed)
        }
    }
}
