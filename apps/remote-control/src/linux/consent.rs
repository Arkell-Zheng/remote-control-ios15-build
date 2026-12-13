//! Local, one-use desktop grants. A saved device alone never grants a screen.
use std::{
    sync::{Mutex, atomic::{AtomicBool, Ordering}},
    time::Duration,
};

use iroh::endpoint::Connection;
use tokio::sync::oneshot;

pub struct Request {
    pub peer: String,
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

async fn ask(peer: &str, purpose: &str, preview: Option<&str>) -> bool {
    if lobby_active() {
        let purpose = match preview {
            Some(text) => format!("{purpose}\n{text}"),
            None => purpose.to_owned(),
        };
        let (reply, answer) = oneshot::channel();
        {
            let mut pending = REQUEST.lock().unwrap();
            if !lobby_active() || pending.as_ref().is_some_and(|r| !r.reply.is_closed()) {
                return false;
            }
            *pending = Some(Request { peer: peer.to_owned(), purpose, reply });
        }
        let mut answer = PendingAnswer(answer);
        loop {
            tokio::select! {
                reply = &mut answer.0 => return reply.unwrap_or(false) && lobby_active(),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {
                    if !lobby_active() || !crate::wayland::unlocked().await.unwrap_or(false) {
                        return false;
                    }
                }
            }
        }
    }

    if preview.is_some() { return false; }

    // The foreground host has no lobby. Use the installed desktop's question
    // dialog, never a background default. Cancelling the future closes it.
    let text = format!("Device: {peer}\n\n{purpose}");
    let mut prompt = tokio::process::Command::new("zenity");
    prompt.args(["--question", "--no-markup", "--default-cancel", "--title=Remote Control", "--text", &text]);
    let mut child = match prompt.kill_on_drop(true).spawn() {
        Ok(child) => child,
        Err(_) => {
            crate::log!("desktop: local approval requires the lobby or zenity");
            return false;
        }
    };
    child.wait().await.is_ok_and(|status| status.success())
}

#[cfg(test)]
#[tokio::test]
async fn cancelling_text_consent_clears_only_its_own_pending_preview() {
    lobby_visible(true);
    let poll_once = async |peer: &'static str| {
        let mut prompt = Box::pin(ask(peer, "Accept?", Some("preview")));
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

pub(super) async fn approved(conn: &Connection, peer: &str, purpose: &str) -> bool {
    approved_with_preview(conn, peer, purpose, None).await
}

pub(super) async fn approved_with_preview(conn: &Connection, peer: &str, purpose: &str, preview: Option<&str>) -> bool {
    tokio::select! {
        biased;
        _ = conn.closed() => false,
        a = tokio::time::timeout(Duration::from_secs(30), ask(peer, purpose, preview)) => a.unwrap_or(false),
    }
}
