//! Linux lobby. Device state, trust and connection-code parsing belong to Node;
//! incoming desktop/audio prompts are local, single-use and default to decline.
#[path = "../lobby/ui/card_files.rs"]
mod card_files;

use crate::{
    files::api::{FileCommand, FileTransferHandle, FileUiEvent, TransferSnapshot, TransferState},
    host,
    i18n::tr,
    node::Node,
    view::gui::{self, Wake},
};
use anyhow::{Result, ensure};
use clap::Args;
use iroh::EndpointId;
use ksni::blocking::TrayMethods;
use std::{
    collections::HashMap,
    path::PathBuf,
    process::{Child, Command},
    sync::mpsc,
    time::{Duration, Instant},
};
use winit::{event_loop::EventLoopProxy, window::Window};

#[derive(Default, Args)]
pub struct LobbyArgs {
    #[arg(long)]
    key: Option<PathBuf>,
    #[arg(long)]
    no_lan: bool,
    /// End this lobby automatically (for graphical smoke tests).
    #[arg(long, hide = true)]
    seconds: Option<u64>,
}

struct Tray(EventLoopProxy<Wake>);
impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "remote-control".into()
    }
    fn icon_name(&self) -> String {
        "computer".into()
    }
    fn title(&self) -> String {
        "Remote Control".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.0.send_event(Wake::Show);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Open Remote Control".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.0.send_event(Wake::Show);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit lobby".into(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.0.send_event(Wake::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn run(args: LobbyArgs) -> Result<()> {
    let runtime = crate::runtime()?;
    let node = runtime.block_on(crate::headless::start(
        args.key.clone(),
        vec![],
        !args.no_lan,
    ))?;
    let deadline = args
        .seconds
        .and_then(|s| Instant::now().checked_add(Duration::from_secs(s)));
    let mut tray = None;
    let result = gui::run("Remote Control".into(), [820., 580.], |proxy| {
        // GNOME may not have a StatusNotifier watcher. Never hide the only
        // available control surface on close when the tray is unavailable.
        tray = Tray(proxy.clone()).spawn().ok();
        host::lobby_visible(true);
        let (tx, file_events) = mpsc::channel();
        let repaint = proxy;
        let file_worker = node.file_worker(move |event| {
            if tx.send(event).is_ok() { let _ = repaint.send_event(Wake::Repaint); }
        });
        Ok(Box::new(Lobby {
            key: args.key,
            node: node.clone(),
            deadline,
            request: None,
            code: String::new(),
            incoming: String::new(),
            message: String::new(),
            snapshot: String::new(),
            refresh: Instant::now(),
            children: Vec::new(),
            file_worker,
            file_events,
            file_picker: None,
            text_send: None,
            incoming_text: None,
            file_jobs: HashMap::new(),
            save_dir_edit: None,
            next_files: Instant::now(),
        }))
    });
    host::lobby_visible(false);
    drop(tray);
    runtime.block_on(node.stop());
    runtime.shutdown_timeout(Duration::from_secs(2));
    result
}

struct Lobby {
    key: Option<PathBuf>,
    node: Node,
    deadline: Option<Instant>,
    request: Option<(host::Request, Instant)>,
    code: String,
    incoming: String,
    message: String,
    snapshot: String,
    refresh: Instant,
    children: Vec<Child>,
    file_worker: FileTransferHandle,
    file_events: mpsc::Receiver<FileUiEvent>,
    file_picker: Option<(EndpointId, card_files::PickResult)>,
    text_send: Option<card_files::TextSendModal>,
    incoming_text: Option<(String, String)>,
    file_jobs: HashMap<EndpointId, Vec<TransferSnapshot>>,
    save_dir_edit: Option<String>,
    next_files: Instant,
}

fn response(raw: &str) -> Result<&str> {
    let Some(text) = raw.strip_prefix("ok\t") else {
        anyhow::bail!(
            "{}",
            raw.strip_prefix("err\t").unwrap_or("Invalid node reply")
        );
    };
    Ok(text.trim_end_matches(['\r', '\n']))
}

fn file_controls_enabled(snapshot: &str) -> bool {
    snapshot.lines().find_map(|line| line.strip_prefix("settings\t"))
        .and_then(|settings| settings.split('\t').nth(8)) == Some("0")
}

fn text_target_online(snapshot: &str, id: EndpointId) -> Option<bool> {
    if !file_controls_enabled(snapshot) { return None; }
    let prefix = format!("dev\t{id}\t");
    let row = snapshot.lines().find_map(|line| line.strip_prefix(&prefix))?;
    let mut fields = row.split('\t');
    let listed = fields.next()? == "1";
    let auto = fields.next()? == "1";
    let online = fields.nth(1)? == "online"; // skip the "met" column
    (online || listed && auto).then_some(online)
}

#[cfg(test)]
#[test]
fn text_send_follows_linux_device_snapshot() {
    let id = iroh::SecretKey::generate().public();
    let snap = |row: &str| format!("settings\tPC\t-\t0\t0\t0\t0\t0\tzh\t0\ndev\t{id}\t{row}\n");
    assert_eq!(text_target_online(&snap("1\t0\tlan\tonline"), id), Some(true));
    assert_eq!(text_target_online(&snap("1\t0\tlan\toffline"), id), None);
    assert_eq!(text_target_online(&snap("1\t1\tlan\toffline"), id), Some(false));
    assert_eq!(text_target_online(&snap("1\t1\tlan\tonline"), id), Some(true));
    assert_eq!(text_target_online("", id), None);
}

impl Lobby {
    fn file_request(&mut self, command: FileCommand) {
        if let Err(e) = self.file_worker.request(command) {
            self.message = e.to_string();
        }
    }

    fn launch(&mut self, id: EndpointId, watch: bool) -> Result<()> {
        let raw = self.node.request(&format!("dial\t{id}"));
        let fields: Vec<_> = response(&raw)?.split('\t').collect();
        ensure!(fields.len() >= 4, "Missing dial plan");
        let mut child = Command::new(std::env::current_exe()?);
        child.arg("view").arg(id.to_string());
        for (list, flag) in fields.iter().take(3).zip(["--addr", "--via", "--relay"]) {
            for item in list.split(',').filter(|s| !s.is_empty()) {
                child.arg(format!("{flag}={item}"));
            }
        }
        if fields[3] == "0" {
            child.arg("--no-public");
        }
        if watch {
            child.arg("--view-only");
        }
        if let Some(key) = &self.key {
            child.arg("--key").arg(key);
        }
        self.children.push(child.spawn()?);
        Ok(())
    }
    fn request(&mut self, command: &str) {
        let raw = self.node.request(command);
        self.message = match response(&raw) {
            Ok(_) => "Request accepted by the local node".into(),
            Err(e) => e.to_string(),
        };
        self.refresh = Instant::now();
    }
    fn answer(&mut self, allow: bool) {
        if let Some((r, _)) = self.request.take() {
            let _ = r.reply.send(allow);
        }
    }
}

impl Drop for Lobby {
    fn drop(&mut self) {
        self.answer(false);
    }
}
impl gui::App for Lobby {
    fn finished(&self) -> bool {
        self.deadline.is_some_and(|d| Instant::now() >= d)
    }
    fn poll(&mut self, w: &Window) {
        if w.is_visible() == Some(false) {
            self.next_files = Instant::now();
        }
        if let Some((peer, picker)) = &self.file_picker {
            match picker.try_recv() {
                Ok(result) => {
                    let peer = *peer;
                    self.file_picker = None;
                    match result {
                        Ok(sources) if !sources.is_empty() => self.file_request(FileCommand::Send { peer, sources }),
                        Ok(_) => {}
                        Err(e) => self.message = e.to_string(),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.file_picker = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let text = if self.incoming_text.is_none() { self.node.take_text() } else { None };
        for event in self.file_events.try_iter().chain(text) {
            match event {
                FileUiEvent::Text { from, text } => self.incoming_text = Some((from, text)),
                FileUiEvent::Jobs { peer, jobs } => {
                    let previous = self.file_jobs.entry(peer).or_default();
                    if jobs.iter().any(|j| matches!(j.state, TransferState::Complete)
                        && !previous.iter().any(|old| old.id == j.id && matches!(old.state, TransferState::Complete)))
                    {
                        self.message = tr("已送达", "Delivered").into();
                    }
                    *previous = jobs;
                }
                FileUiEvent::Error { message, .. } => self.message = message,
            }
            w.request_redraw();
        }
        if self
            .request
            .as_ref()
            .is_some_and(|(q, _)| q.reply.is_closed())
        {
            self.request = None;
            w.request_redraw();
        }
        if self.request.is_none()
            && let Some(req) = host::take_request()
        {
            self.request = Some((req, Instant::now()));
            w.set_visible(true);
            w.set_minimized(false);
            w.request_user_attention(Some(winit::window::UserAttentionType::Critical));
            w.request_redraw();
        }
        if Instant::now() >= self.refresh {
            self.refresh = Instant::now() + Duration::from_millis(600);
            self.snapshot = self.node.request("snapshot");
            self.children
                .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            w.request_redraw();
        }
    }
    fn ui(&mut self, ui: &mut egui::Ui, w: &Window) {
        ui.add_space(10.);
        ui.heading("Remote Control");
        ui.add_space(8.);
        if let Some((r, since)) = &self.request {
            ui.heading("Incoming request");
            ui.label("Device");
            ui.monospace(&r.peer);
            ui.strong(&r.purpose);
            ui.label("Allow only if you recognize this device and expected this request.");
            let enabled = since.elapsed() >= Duration::from_millis(800) && !r.reply.is_closed();
            ui.horizontal(|ui| {
                if ui.button("Decline").clicked() {
                    self.answer(false);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Allow once"))
                    .clicked()
                {
                    self.answer(true);
                }
            });
            return;
        }
        if let Some(mut m) = self.text_send.take() {
            let online = text_target_online(&self.snapshot, m.id);
            m.offline = online != Some(true);
            let mut send = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
            let modal = egui::Modal::new(egui::Id::new("text_send")).show(ui.ctx(), |ui| {
                ui.set_width(340.);
                ui.add(egui::Label::new(format!("{} {}", tr("发给", "Send to"), m.name)).truncate());
                egui::ScrollArea::vertical().max_height(132.).show(ui, |ui| {
                    let edit = ui.add(egui::TextEdit::multiline(&mut m.body)
                        .id(egui::Id::new("text_send_input")).desired_rows(4).desired_width(f32::INFINITY));
                    if m.focus {
                        edit.request_focus();
                        m.focus = false;
                    }
                });
                let error = m.error();
                if let Some(hint) = error {
                    ui.colored_label(ui.visuals().error_fg_color, hint);
                }
                let enabled = online.is_some() && error.is_none() && !m.body.trim().is_empty();
                send &= enabled;
                ui.horizontal(|ui| {
                    if ui.button(tr("取消", "Cancel")).clicked() {
                        ui.close();
                    }
                    let label = if online.is_none() {
                        tr("不可发送", "Unavailable")
                    } else if m.offline { tr("存入待取", "Queue") } else { tr("发送", "Send") };
                    send |= ui.add_enabled(enabled, egui::Button::new(label)).clicked();
                });
            });
            let cancel = modal.should_close();
            if cancel || send {
                card_files::clear_text_input(ui.ctx());
                if !cancel {
                    self.file_request(FileCommand::SendText { peer: m.id, text: m.body });
                }
            } else {
                self.text_send = Some(m);
            }
        } else {
            card_files::text_card(ui.ctx(), &mut self.incoming_text);
        }
        let n = crate::sessions::session_count();
        if self.node.file_sessions_active() && ui.button("Stop file transfers").clicked() {
            self.node.disconnect_files();
        }
        if n > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    egui::Color32::YELLOW,
                    format!("{n} active remote session(s)"),
                );
                if ui.button("Disconnect all sessions").clicked() {
                    self.node.disconnect_files();
                    crate::sessions::close_sessions(crate::net::CLOSE_DISCONNECTED);
                }
            });
        }
        if host::can_share_text()
            && ui
                .button("Share clipboard text once with the connected viewer…")
                .clicked()
        {
            self.message = if host::share_text_once() {
                "Confirm sharing on this computer."
            } else {
                "Clipboard sharing unavailable"
            }
            .into();
        }
        let snapshot = self.snapshot.clone();
        let body = snapshot.strip_prefix("ok\t").unwrap_or(&snapshot);
        if let Some(settings) = body.lines().find(|line| line.starts_with("settings\t")) {
            let dir = settings.split('\t').nth(14).unwrap_or("");
            ui.horizontal(|ui| {
                if ui.button("Default download folder…").clicked() {
                    self.save_dir_edit = Some(dir.to_owned());
                }
                if let Some(draft) = &mut self.save_dir_edit {
                    ui.add(egui::TextEdit::singleline(draft).hint_text("~/Downloads/RemoteControl"));
                    let apply = ui.button("Save").clicked();
                    let reset = ui.button("Reset").clicked();
                    if apply || reset {
                        let selected = if reset { "" } else { draft.as_str() };
                        let command = format!("set-file-save-dir\t{selected}");
                        self.save_dir_edit = None;
                        self.request(&command);
                    }
                }
            });
        }
        if let Some(me) = body
            .lines()
            .find_map(|line| line.strip_prefix("me\t").and_then(|s| s.split('\t').next()))
        {
            ui.horizontal_wrapped(|ui| {
                ui.label("This device");
                ui.monospace(me);
                if ui.button("Copy ID").clicked() {
                    ui.ctx().copy_text(me.into());
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.code.is_empty(),
                    egui::Button::new("Create connection code"),
                )
                .clicked()
            {
                let reply = self.node.request("code");
                match response(&reply) {
                    Ok(s) => {
                        self.code = s.into();
                        self.message = "Share only with the intended peer.".into();
                    }
                    Err(e) => self.message = e.to_string(),
                }
            }
            if !self.code.is_empty() {
                if ui.button("Copy code").clicked() {
                    ui.ctx().copy_text(self.code.clone());
                }
                if ui.button("Revoke code").clicked() {
                    let list = self.node.request("snapshot");
                    let token = list.lines().find_map(|line| {
                        let mut row = line.split('\t');
                        if row.next() != Some("code") {
                            return None;
                        }
                        let token = row.next()?;
                        (row.nth(1) == Some(self.code.as_str())).then_some(token)
                    });
                    if let Some(token) = token {
                        let reply = self.node.request(&format!("revoke\t{token}"));
                        match response(&reply) {
                            Ok(_) => {
                                self.code.clear();
                                self.message = "Code revoked".into();
                            }
                            Err(e) => self.message = e.to_string(),
                        }
                    } else {
                        self.code.clear();
                        self.message = "Code is no longer active".into();
                    }
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.incoming)
                    .hint_text("Paste a connection code")
                    .password(true),
            );
            if ui.button("Add device").clicked() {
                let input = std::mem::take(&mut self.incoming);
                if !input.trim().contains(['\n', '\r', '\t']) {
                    self.request(&format!("paste\t{}", input.trim()));
                } else {
                    self.message = "Paste one code only".into();
                }
            }
        });
        ui.label(&self.message);
        ui.separator();
        ui.heading("Devices");
        let show_files = file_controls_enabled(body);
        let refresh = show_files && w.is_visible() != Some(false) && Instant::now() >= self.next_files;
        if refresh { self.next_files = Instant::now() + Duration::from_secs(5); }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut count = 0;
            for row in body.lines() {
                let fields: Vec<_> = row.split('\t').collect();
                if fields.len() < 11 || fields[0] != "dev" {
                    continue;
                }
                let Ok(id) = fields[1].parse::<EndpointId>() else {
                    continue;
                };
                count += 1;
                let online = fields[5] == "online";
                let own = fields[2] == "1" && fields[3] == "1";
                let eligible = online || own;
                let phone = fields.get(11) == Some(&"1");
                if refresh && (eligible || self.file_jobs.get(&id).is_some_and(|jobs| jobs.iter().any(|job| {
                    matches!(job.state, TransferState::Queued | TransferState::Running | TransferState::Interrupted)
                }))) {
                    self.file_request(FileCommand::Refresh { peer: id });
                }
                let card = ui.push_id(id.to_string(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if online { ui.strong(fields[9]); } else { ui.weak(fields[9]); }
                        ui.weak(fields[5]);
                        if fields[10] == "in" {
                            if ui.button("Decline pairing").clicked() {
                                self.request(&format!("refuse\t{id}"));
                            }
                            if ui.button("Accept pairing").clicked() {
                                self.request(&format!("agree\t{id}"));
                            }
                        } else if fields[2] != "1" {
                            if ui.button("Request pairing").clicked() {
                                self.request(&format!("remember\t{id}"));
                            }
                        } else if fields.get(11) != Some(&"1") {
                            for (name, watch) in [("View only", true), ("Control", false)] {
                                if ui.button(name).clicked()
                                    && let Err(e) = self.launch(id, watch)
                                {
                                    self.message = e.to_string();
                                }
                            }
                        }
                        if show_files {
                            ui.menu_button("…", |ui| {
                                ui.horizontal(|ui| {
                                    let can_pick = self.file_picker.is_none();
                                    let options = [
                                        (tr("文件", "Files"), eligible && can_pick),
                                        (tr("文件夹", "Folder"), online && !phone && can_pick),
                                        (tr("文字", "Text"), eligible),
                                    ];
                                    for (i, (label, enabled)) in options.into_iter().enumerate() {
                                        let tile = ui.add_enabled(enabled, egui::Button::new("").min_size(egui::vec2(62., 52.)));
                                        tile.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
                                        let color = if enabled { ui.visuals().text_color() } else { ui.visuals().weak_text_color() };
                                        let center = tile.rect.center();
                                        card_files::send_icon(ui.painter(), center - egui::vec2(0., 9.), i, color);
                                        ui.painter().text(center + egui::vec2(0., 12.), egui::Align2::CENTER_CENTER,
                                            label, egui::FontId::proportional(12.), color);
                                        if tile.clicked() {
                                            if i == 2 {
                                                self.text_send = Some(card_files::TextSendModal::new(id, fields[9].into(), online));
                                            } else {
                                                self.file_picker = Some((id, card_files::start_picker(ui, i == 1)));
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                            });
                        }
                    });
                    if show_files && let Some(jobs) = self.file_jobs.get(&id)
                        && let Some(label) = card_files::badge(jobs, own)
                        && let Some(job) = card_files::cancel_menu(&ui.button(label), jobs, own)
                    {
                        self.file_request(FileCommand::Cancel { peer: id, job });
                    }
                    ui.monospace(fields[1]);
                    ui.separator();
                });
                if show_files {
                    let sources = card_files::take_drop(ui, card.response.rect);
                    if !sources.is_empty() {
                        if let Some(error) = card_files::drop_error(&sources, online, phone, own) {
                            self.message = error.into();
                            ui.ctx().request_repaint();
                        } else {
                            self.file_request(FileCommand::Send { peer: id, sources });
                        }
                    }
                }
            }
            if count == 0 {
                ui.weak("No devices yet. Pair with a code or discover a nearby device.");
            }
        });
    }
}
