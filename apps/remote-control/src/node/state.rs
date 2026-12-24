use super::*;
use super::hosting::hosting_over;
use super::relay::{map_urls, relays_of};

const DISCOVERY_EVERY: Duration = Duration::from_secs(6);
// Once a device is seen, allow for a lost reply before its ten-second LAN lease expires.
const DISCOVERY_TRACKING_EVERY: Duration = Duration::from_secs(4);
const DISCOVERY_WINDOW: Duration = Duration::from_millis(1500);
/// Cooldown before LAN discovery wakes `peer_loop` again to upgrade a
/// relay-only / server-side lobby connection onto LAN direct.
const LAN_UPGRADE_COOLDOWN: Duration = Duration::from_secs(20);
/// Expired codes are kept this long to tell their users so.
const CODE_KEEP: Duration = Duration::from_secs(24 * 3600);
/// Service mode: the lobby refreshes its heartbeat before this deadline.
pub(super) const LOBBY_GONE: Duration = Duration::from_secs(4);

fn short(id: &EndpointId) -> String {
    format!("{} {}", crate::i18n::tr("设备", "Device"), &id.to_string()[..6])
}

fn lobby_is_open(service: bool, known_window: bool, seen_age: Option<Duration>) -> bool {
    (!service && !known_window) || seen_age.is_some_and(|age| age < LOBBY_GONE)
}

fn has_temporary_roster(st: &St) -> bool {
    !st.settings.relays.is_empty() && (st.codes.iter().any(|c| c.by.is_none() && !c.expired())
        || st.peers.values().any(|p| p.met == Some(Met::Code)))
}

impl Issued {
    pub(super) fn expired(&self) -> bool {
        self.by.is_none() && self.made.elapsed() > CODE_LIFETIME
    }
}

#[cfg(all(target_os = "linux", feature = "desktop"))]
impl super::Node {
    pub(crate) fn on_change(&self, f: impl Fn() + Send + Sync + 'static) {
        *self.sh.repaint.lock().unwrap() = Some(Box::new(f));
    }
}

impl Node {
    pub(crate) fn state_generation(&self) -> u64 { *self.sh.generation.borrow() }

    pub(crate) async fn wait_generation(&self, last: u64, timeout: Duration) {
        let mut changes = self.sh.generation.subscribe();
        // wait_for examines the current value first, including a change before subscription.
        let _ = tokio::time::timeout(timeout, changes.wait_for(|&n| n != last)).await;
    }
}

impl Shared {
    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn changed(&self) {
        self.generation.send_modify(|n| *n = n.wrapping_add(1));
        if let Some(f) = self.repaint.lock().unwrap().as_ref() {
            f();
        }
    }

    /// Whether the lobby window shows. Without a lobby that reports (the
    /// `host` command), it counts as open.
    pub(super) fn lobby_open(&self, st: &St) -> bool {
        lobby_is_open(self.opts.service, st.lobby_window.is_some(), st.lobby_seen.map(|t| t.elapsed()))
    }

    /// Opening the lobby does not opt in to automatic discovery of strangers.
    pub(super) fn lan_open(&self, st: &St) -> bool {
        st.settings.lan_visible
    }

    /// Acts on the lobby window opening or closing (or going to the tray).
    pub(super) fn lobby_check(&self, st: &mut St) -> bool {
        let open = self.lobby_open(st);
        if open == st.lobby_was_open {
            return false;
        }
        st.lobby_was_open = open;
        if open {
            log!("the lobby window is open");
            if has_temporary_roster(st) { self.guests_wake.notify_one(); }
            // Someone looks at the list: devices waiting to be tried again are tried now.
            for p in st.peers.values() {
                if p.conn.is_none() {
                    p.wake.notify_one();
                }
            }
        } else {
            log!("the lobby window closed: connection codes void, temporary devices forgotten");
            self.forget_strangers(st);
        }
        true
    }

    pub(super) fn revoke_file_offers(&self, st: &mut St, peer: EndpointId) {
        self.files.disconnect(Some(peer));
        if let Err(e) = self.files.clear_offers(self.me, self.opts.service, |id| id == peer) {
            let prefix = crate::i18n::tr("无法清理待取文件：", "Couldn't clear pending files: ");
            self.notice(st, format!("{prefix}{e:#}"));
        }
    }

    /// Codes void, temporary devices forgotten (`lobby_closed`), and their
    /// meet connections closed now, so their cards go at once over there.
    pub(super) fn forget_strangers(&self, st: &mut St) {
        if has_temporary_roster(st) { self.guests_wake.notify_one(); }
        lobby_closed(st);
        let abandoned = |id: EndpointId| st.store.get(&id).is_none()
            && !st.peers.get(&id).is_some_and(|p| matches!(p.met, Some(Met::Lan | Met::Room)));
        for c in self.meets.lock().unwrap().iter() {
            if abandoned(c.remote_id()) { c.close(0u32.into(), b"forgotten"); }
        }
        for &id in st.peers.keys().filter(|&&id| abandoned(id)) {
            self.files.disconnect(Some(id));
        }
        if let Err(e) = self.files.clear_offers(self.me, self.opts.service, abandoned) {
            log!("clear forgotten file offers: {e:#}");
        }
    }

    /// The endpoint now. Cheap: a handle.
    pub(super) fn ep(&self) -> Endpoint {
        self.ep.read().unwrap().clone()
    }

    /// Keeps `conn` to close with a reason when this computer goes away.
    pub(super) fn track(&self, conn: &Connection) {
        let mut m = self.meets.lock().unwrap();
        m.retain(|c| c.close_reason().is_none());
        m.push(conn.clone());
    }

    /// A live meet connection to `id` other than `conn`, the newest (the
    /// device called again, so it may have given `conn` up).
    pub(super) fn rival(&self, id: &EndpointId, conn: &Connection) -> Option<Connection> {
        let m = self.meets.lock().unwrap();
        m.iter()
            .rev()
            .find(|c| c.remote_id() == *id && c.stable_id() != conn.stable_id() && c.close_reason().is_none())
            .cloned()
    }

    /// Closes every meet connection (keepers too) with `code`, so the other
    /// sides know at once and the endpoint's close does not wait for them.
    pub(super) fn close_meets(&self, code: u32, reason: &[u8]) {
        for c in std::mem::take(&mut *self.meets.lock().unwrap()) {
            c.close(code.into(), reason);
        }
        for p in self.st.lock().unwrap().peers.values_mut() {
            if let Some(k) = p.keeper.take() {
                k.conn.close(code.into(), reason);
            }
            if let Some(c) = &p.conn {
                c.close(code.into(), reason);
            }
        }
    }

    /// Closes the endpoint, waiting at most `wait`: after the connections
    /// have said goodbye, iroh closes its relay connections.
    pub(super) async fn close_endpoint(&self, wait: Duration) {
        // Do not release the identity lock while a replacement is still binding.
        let _gate = self.applied_relays.lock().await;
        let t = Instant::now();
        let ep = self.ep();
        match tokio::time::timeout(wait, ep.close()).await {
            Ok(()) => log!("endpoint closed in {} ms", t.elapsed().as_millis()),
            Err(_) => log!("endpoint not closed within {} ms: its relay connections may linger", wait.as_millis()),
        }
    }

    pub(super) fn notice(&self, st: &mut St, text: impl Into<String>) {
        let t = text.into();
        log!("notice: {t}");
        st.notice_seq += 1;
        st.notice = Some((st.notice_seq, t));
    }

    pub(super) fn save(&self, st: &mut St) {
        if let Err(e) = st.store.save() {
            log!("{e:#}");
            let prefix = crate::i18n::tr("设备列表保存失败：", "Failed to save device list: ");
            self.notice(st, format!("{prefix}{e:#}"));
        }
    }

    pub(super) fn easytier_has_peer(&self, id: EndpointId) -> bool {
        #[cfg(feature = "desktop")]
        {
            self.easytier.has_peer(id)
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = id;
            false
        }
    }

    /// Whether `id` should have a card and a meet connection.
    pub(super) fn wanted(&self, st: &St, id: &EndpointId) -> bool {
        if self.is_stopped() {
            return false;
        }
        if st.store.devices.iter().any(|d| d.id == *id) || st.pending_enrolls.entries.contains_key(id) {
            return true;
        }
        let Some(p) = st.peers.get(id) else { return false };
        match p.met {
            Some(Met::Code) => self.lobby_open(st),
            Some(Met::Lan) => self.lan_open(st) && p.lan_active(),
            Some(Met::Room) => self.easytier_has_peer(*id),
            None => false,
        }
    }

    /// Local UI preference only; never announces a relay or changes host state.
    #[cfg(feature = "desktop")]
    pub(super) fn set_hotkeys(&self, keys: crate::hotkeys::Hotkeys) -> Result<String> {
        let mut st = self.st.lock().unwrap();
        st.settings.save_hotkeys(&store::settings_path(&self.opts.key), keys)?;
        Ok(st.settings.hotkeys.ipc_fields())
    }

    /// Local power preference only. Keep the lock until the runtime flag
    /// matches the committed value, even with concurrent lobby requests.
    #[cfg(win_mac_desktop)]
    pub(super) fn set_wake_display_on_connect(&self, on: bool) -> Result<()> {
        let mut st = self.st.lock().unwrap();
        st.settings.save_wake_display_on_connect(&store::settings_path(&self.opts.key), on)?;
        crate::power::set_wake_on_connect(on);
        Ok(())
    }

    pub(super) fn settings_changed(self: &Arc<Self>, st: &mut St, before: net::Relays) {
        if let Err(e) = st.settings.save_node(&store::settings_path(&self.opts.key)) {
            let prefix = crate::i18n::tr("设置保存失败：", "Failed to save settings: ");
            self.notice(st, format!("{prefix}{e:#}"));
        }
        self.publish_settings(st, before);
    }

    /// Update live LAN discovery and relay selection after a settings change.
    /// Another relay in use voids the connection codes not used yet: they
    /// point at where this computer no longer is.
    pub(super) fn publish_settings(self: &Arc<Self>, st: &mut St, before: net::Relays) {
        let visible = self.lan_open(st);
        let toggled = self.lan_visibility.send_if_modified(|old| {
            if *old == visible { return false; }
            *old = visible;
            true
        });
        if toggled && !visible {
            let closed = clear_lan_discovery_peers(&mut st.peers, &st.store, &st.pending_enrolls);
            for conn in self.meets.lock().unwrap().iter() {
                if closed.contains(&conn.remote_id()) {
                    // This is only the lobby connection, not an authorized remote session.
                    conn.close(0u32.into(), b"lan discovery disabled");
                }
            }
        }
        for p in st.peers.values() {
            p.wake.notify_one();
        }
        st.relay_active.retain(|k, u| st.settings.relays.iter().any(|g| g.first().is_some_and(|f| f.to_string() == *k) && g.contains(u)));
        let after = relays_of(&st.settings, &st.relay_active);
        net::set_primary(rc_node::peer_book::primary_of(&st.settings.relays, st.settings.primary).cloned().unwrap_or_default());
        // The publisher uses entire relay groups, not just the active URLs in `after`.
        if !before.own.is_empty() || !st.settings.relays.is_empty() {
            self.guests_wake.notify_one();
        }
        let (old, new) = (map_urls(&before), map_urls(&after));
        if old.iter().any(|u| !new.contains(u)) {
            let n = st.codes.iter().filter(|c| c.by.is_none()).count();
            st.codes.retain(|c| c.by.is_some());
            if n > 0 {
                log!("a relay was removed: {n} connection code(s) not used yet are void");
            }
        }
        if before != after {
            if !after.public || after.own.is_empty() {
                st.fallback = false;
            }
            let sh = self.clone();
            self.rt.spawn(async move { sh.sync_relays().await });
            self.fallback_wake.notify_one();
        }
    }

    pub(super) fn shown_name(&self, st: &St, id: &EndpointId) -> String {
        if let Some(d) = st.store.get(id)
            && !d.name.is_empty()
        {
            return d.name.clone();
        }
        match st.peers.get(id) {
            Some(p) if !p.name.is_empty() => p.name.clone(),
            _ => short(id),
        }
    }

    /// Who an incoming connection is from, for the log: the device when the
    /// relay says or the address is one it was seen at, else the address.
    pub(super) fn incoming_from(&self, addr: &iroh::endpoint::IncomingAddr) -> String {
        use iroh::endpoint::IncomingAddr;
        let st = self.st.lock().unwrap();
        match addr {
            IncomingAddr::Relay { url, endpoint_id } => {
                format!("{} ({}) via {url}", endpoint_id.fmt_short(), self.shown_name(&st, endpoint_id))
            }
            IncomingAddr::Ip(sa) => {
                let seen = |id: &EndpointId| {
                    st.peers.get(id).is_some_and(|p| {
                        p.lan.is_some_and(|(a, _)| a == *sa) || p.reached_at == Some(*sa) || p.code_addrs.contains(sa)
                    }) || st.store.get(id).is_some_and(|d| d.addrs.contains(sa))
                };
                let ids = st.peers.keys().chain(st.store.devices.iter().map(|d| &d.id));
                match ids.into_iter().find(|id| seen(id)) {
                    Some(id) => format!("{sa} ({}, {})", id.fmt_short(), self.shown_name(&st, id)),
                    None => sa.to_string(),
                }
            }
            other => format!("{other:?}"),
        }
    }
}

struct LanSighting {
    was_seen: bool,
    addr_changed: bool,
    card_changed: bool,
    temp_guest_changed: bool,
}

/// Renewing the timestamp alone changes neither the card nor the relay roster.
fn record_lan_sighting(p: &mut Peer, addr: SocketAddr, name: &str, form: u8, forgotten: bool) -> LanSighting {
    let was_seen = p.on_lan();
    let addr_changed = p.lan.is_none_or(|(old, _)| addr != old);
    p.lan = Some((addr, Instant::now()));
    let form_changed = form != proto::FORM_UNKNOWN && form != p.form;
    if form_changed { p.form = form; }
    let name_changed = p.name.is_empty() && {
        p.name = clean(name);
        !p.name.is_empty()
    };
    let met_changed = p.met.is_none() && !forgotten;
    if met_changed { p.met = Some(Met::Lan); }
    LanSighting {
        was_seen,
        addr_changed,
        card_changed: !was_seen || addr_changed || name_changed || form_changed || met_changed,
        temp_guest_changed: p.met == Some(Met::Code) && (name_changed || form_changed),
    }
}

fn expire_lan_sighting(p: &mut Peer) -> bool {
    if p.lan.is_none() || p.on_lan() { return false; }
    p.lan = None;
    if p.met == Some(Met::Lan) { p.wake.notify_one(); }
    true
}

/// Looks for devices on the LAN while the lobby is open.
pub(super) async fn discovery_loop(sh: Arc<Shared>) {
    let mut logged = BTreeSet::new();
    let mut visibility = sh.lan_visibility.subscribe();
    let mut gen_rx = sh.generation.subscribe();
    loop {
        if sh.is_stopped() {
            return;
        }
        let visible = *visibility.borrow_and_update();
        let _ = gen_rx.borrow_and_update();
        if !visible || !sh.lobby_open(&sh.st.lock().unwrap()) {
            tokio::select! {
                biased;
                res = visibility.changed() => { if res.is_err() { return; } }
                res = gen_rx.changed() => { if res.is_err() { return; } }
            }
            continue;
        }
        let started = tokio::time::Instant::now();
        let scan = tokio::select! {
            biased;
            res = visibility.changed() => {
                if res.is_err() { return; }
                continue;
            }
            result = discovery::scan(DISCOVERY_WINDOW, &sh.me) => result,
        };
        let found = match scan {
            Ok(f) => f,
            Err(e) => {
                log!("LAN search: {e:#}");
                Vec::new()
            }
        };
        // Pre-classify discovered LAN addresses outside the state lock so no
        // OS route queries run while holding `sh.st`.
        let found_classified: Vec<(discovery::Found, bool)> = found
            .into_iter()
            .map(|f| {
                let phys = rc_net::select::is_physical_on_link(f.addr);
                (f, phys)
            })
            .collect();
        let mut try_direct = Vec::new();
        let mut changed = false;
        let mut tracking = false;
        {
            let mut st = sh.st.lock().unwrap();
            // A result from before a toggle (even off then on) is no longer current.
            if !sh.lobby_open(&st) || !sh.lan_open(&st) || visibility.has_changed().unwrap_or(true) {
                continue;
            }
            for (f, found_is_physical) in found_classified {
                if logged.insert(f.id) {
                    log!("found {} ({}) on the LAN at {}", f.name, f.id.fmt_short(), f.addr);
                }
                let forgotten = st.store.is_forgotten(&f.id);
                let on_roster = !st.settings.relays.is_empty() && st.store.get(&f.id).is_none();
                let p = st.peers.entry(f.id).or_insert_with(Peer::new);
                let LanSighting { was_seen, addr_changed, card_changed, temp_guest_changed } =
                    record_lan_sighting(p, f.addr, &f.name, f.form, forgotten);
                changed |= card_changed;
                if on_roster && temp_guest_changed { sh.guests_wake.notify_one(); }
                let live_conn = p.conn.as_ref().filter(|c| c.close_reason().is_none());
                let no_direct = live_conn.is_some_and(|c| !net::has_direct_path(c));
                let cur_direct = live_conn.and_then(net::direct_addr);
                let upgrade_to_physical = found_is_physical
                    && cur_direct.is_some_and(|a| a != f.addr && !rc_net::select::is_physical_on_link(a));
                let cooldown_ok = !was_seen
                    || addr_changed
                    || p.last_lan_upgrade.is_none_or(|t| t.elapsed() >= LAN_UPGRADE_COOLDOWN);
                if let Some(conn) = live_conn
                    && (!was_seen
                        || addr_changed
                        || !net::has_direct_path(conn)
                        || (upgrade_to_physical && cooldown_ok))
                {
                    try_direct.push((f.id, f.addr));
                }
                // Just appeared or moved to a new port: abort any stale dial and try now.
                // Also wake `peer_loop` (rate-limited) when the card is Online only over
                // a relay or non-physical overlay (e.g. an incoming server-side connection
                // where `try_direct_addr` is a no-op) so our own client-side dial can
                // upgrade directly over physical LAN.
                let online = matches!(p.status, Status::Online { .. });
                let lan_upgrade = (no_direct || upgrade_to_physical) && cooldown_ok;
                if lan_upgrade {
                    p.last_lan_upgrade = Some(Instant::now());
                }
                let kick = ((!was_seen || addr_changed) && !online) || lan_upgrade || !p.running;
                if addr_changed && !online {
                    p.redial = p.redial.wrapping_add(1);
                }
                if kick {
                    changed |= !p.running || lan_upgrade;
                    sh.ensure(&mut st, f.id);
                }
            }
            // A silent scan can lose a LAN badge. Consume each expiry only once.
            for p in st.peers.values_mut() {
                changed |= expire_lan_sighting(p);
                tracking |= p.lan.is_some();
            }
        }
        if !try_direct.is_empty() {
            let ep = sh.ep();
            for (id, addr) in try_direct {
                ep.try_direct_addr(id, addr);
            }
        }
        if changed { sh.changed(); }
        let next = started + if tracking { DISCOVERY_TRACKING_EVERY } else { DISCOVERY_EVERY };
        tokio::select! {
            biased;
            res = visibility.changed() => { if res.is_err() { return; } }
            _ = tokio::time::sleep_until(next) => {}
        }
    }
}

#[cfg(feature = "desktop")]
const EASYTIER_UPGRADE_RECHECK_EVERY: Duration = Duration::from_secs(20);

#[cfg(feature = "desktop")]
fn probe_easytier_direct(sh: &Shared, live_conns: Vec<(EndpointId, iroh::endpoint::Connection)>) {
    if live_conns.is_empty() || sh.is_stopped() {
        return;
    }
    let ep = sh.ep();
    for (id, conn) in live_conns {
        if let Some(addr) = sh.easytier.candidate(id)
            && !conn
                .paths()
                .iter()
                .any(|p| matches!(p.remote_addr(), iroh::TransportAddr::Ip(sa) if p.is_selected() || *sa == addr))
        {
            ep.try_direct_addr(id, addr);
        }
    }
}

#[cfg(feature = "desktop")]
pub(super) async fn easytier_discovery_loop(sh: Arc<Shared>) {
    let mut rx = sh.easytier.subscribe_peers();
    let mut recheck = tokio::time::interval(EASYTIER_UPGRADE_RECHECK_EVERY);
    recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    recheck.tick().await;
    loop {
        if sh.is_stopped() {
            return;
        }
        let changed = tokio::select! {
            biased;
            res = rx.changed() => {
                if res.is_err() {
                    return;
                }
                true
            }
            _ = recheck.tick() => false,
        };
        if !changed {
            let found: Vec<EndpointId> = rx.borrow().iter().copied().collect();
            if found.is_empty() {
                continue;
            }
            let live_conns = {
                let st = sh.st.lock().unwrap();
                found
                    .into_iter()
                    .filter(|&id| id != sh.me && !super::peer::is_lan_temp(&st, &id))
                    .filter_map(|id| {
                        let conn = st
                            .peers
                            .get(&id)?
                            .conn
                            .as_ref()
                            .filter(|c| c.close_reason().is_none())?
                            .clone();
                        Some((id, conn))
                    })
                    .collect()
            };
            probe_easytier_direct(&sh, live_conns);
            continue;
        }
        let found: BTreeSet<EndpointId> = rx.borrow_and_update().iter().copied().collect();
        let mut live_conns = Vec::new();
        {
            let mut st = sh.st.lock().unwrap();
            for &id in &found {
                if id == sh.me {
                    continue;
                }
                let forgotten = st.store.is_forgotten(&id);
                let lan_only = super::peer::is_lan_temp(&st, &id);
                let p = st.peers.entry(id).or_insert_with(Peer::new);
                if p.met.is_none() && !forgotten {
                    p.met = Some(Met::Room);
                }
                if !lan_only
                    && let Some(conn) = p.conn.as_ref().filter(|c| c.close_reason().is_none())
                {
                    live_conns.push((id, conn.clone()));
                }
                let online = matches!(p.status, Status::Online { .. });
                if !online || !p.running {
                    sh.ensure(&mut st, id);
                }
            }
            let St { peers, store, pending_enrolls, .. } = &mut *st;
            for (id, p) in peers.iter_mut() {
                if p.met == Some(Met::Room) && !found.contains(id) {
                    p.met = None;
                    if store.get(id).is_none() && pending_enrolls.code(id).is_none() {
                        p.ask = Ask::None;
                        p.say_no = false;
                        if let Some(c) = p.conn.take() {
                            c.close(0u32.into(), b"room left");
                        }
                        p.status = Status::Offline;
                    }
                    p.wake.notify_one();
                }
            }
        }
        probe_easytier_direct(&sh, live_conns);
        sh.changed();
    }
}

fn next_housekeeping_deadline(sh: &Shared, st: &St) -> Option<Instant> {
    let mut next: Option<Instant> = None;
    let mut push = |at: Instant| {
        next = Some(next.map_or(at, |cur| cur.min(at)));
    };
    for c in st.codes.iter().filter(|c| c.by.is_none()) {
        push(c.made + CODE_KEEP);
    }
    if let Some((_, _, deadline)) = st.handoff_host {
        push(deadline);
    }
    if let Some(h) = &st.hosting {
        if h.uses == 0
            && let Some(t) = h.idle_since
        {
            push(t + h.linger());
        }
        #[cfg(win_mac_desktop)]
        if h.term_granted {
            push(Instant::now() + Duration::from_secs(5));
        }
    }
    if st.lobby_was_open
        && (sh.opts.service || st.lobby_window.is_some())
        && let Some(t) = st.lobby_seen
    {
        push(t + LOBBY_GONE);
    }
    next
}

/// Event-driven housekeeping: retires expired codes, stale handoff leases,
/// lingered hostings, and in service mode what follows from the lobby window
/// closing (`target-plan` 6.5): codes void, temporary devices forgotten.
pub(super) async fn housekeeping(sh: Arc<Shared>) {
    let mut gen_rx = sh.generation.subscribe();
    loop {
        if sh.is_stopped() {
            return;
        }
        let _ = gen_rx.borrow_and_update();
        #[cfg(win_mac_desktop)]
        {
            let term_slot = sh.st.lock().unwrap().hosting.as_ref()
                .filter(|h| h.term_granted)
                .map(|h| (h.id, h.cut.clone()));
            if let Some((id, cut)) = term_slot && !super::hosting::desktop_unlocked() {
                let mut st = sh.st.lock().unwrap();
                if st.hosting.as_ref().is_some_and(|h| h.id == id && h.term_granted && Arc::ptr_eq(&h.cut, &cut)) {
                    if st.active_terms > 0 || st.hosting.as_ref().is_some_and(|h| h.uses == 0) {
                        sh.disconnect_hosted_device(st, id);
                    } else if let Some(h) = st.hosting.as_mut() {
                        h.term_granted = false;
                        drop(st);
                        sh.changed();
                    }
                }
            }
        }
        let (changed, deadline) = {
            let mut st = sh.st.lock().unwrap();
            st.codes.retain(|c| c.by.is_some() || c.made.elapsed() < CODE_KEEP);
            if st.handoff_host.as_ref().is_some_and(|(_, _, deadline)| Instant::now() >= *deadline) {
                st.handoff_host = None;
            }
            let over = hosting_over(&mut st);
            let lapsed = lapse_asks(&sh, &mut st);
            let changed = sh.lobby_check(&mut st) || over || lapsed;
            let deadline = next_housekeeping_deadline(&sh, &st);
            (changed, deadline)
        };
        if changed {
            sh.changed();
            let _ = gen_rx.borrow_and_update();
        }
        match deadline {
            Some(at) => {
                tokio::select! {
                    biased;
                    res = gen_rx.changed() => { if res.is_err() { return; } }
                    _ = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => {}
                }
            }
            None => {
                if gen_rx.changed().await.is_err() {
                    return;
                }
            }
        }
    }
}

/// Whether the process with this id (as text, from the lobby) still runs.
/// Two lobby windows that both still run are not one reopened.
#[cfg(windows)]
pub(super) fn process_alive(pid: &str) -> bool {
    use windows::Win32::{
        Foundation::{CloseHandle, STILL_ACTIVE},
        System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let Ok(pid) = pid.split('-').next().unwrap_or(pid).parse::<u32>() else { return false };
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == STILL_ACTIVE.0 as u32;
        let _ = CloseHandle(h);
        alive
    }
}

#[cfg(not(windows))]
pub(super) fn process_alive(pid: &str) -> bool {
    let Ok(pid) = pid.split('-').next().unwrap_or(pid).parse::<i32>() else { return false };
    pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM))
}

/// Clears temporary discovery state without revoking an existing authorization.
pub(super) fn clear_lan_discovery_peers(
    peers: &mut BTreeMap<EndpointId, Peer>,
    store: &Store,
    pending: &crate::batch::PendingEnrolls,
) -> BTreeSet<EndpointId> {
    let mut closed = BTreeSet::new();
    for (id, p) in peers {
        if p.met != Some(Met::Lan) || store.get(id).is_some() {
            continue;
        }
        p.met = None;
        p.lan = None;
        p.ask = Ask::None;
        p.say_no = false;
        if !store.is_forgotten(id) && pending.code(id).is_none() {
            p.redial = p.redial.wrapping_add(1);
            p.conn = None;
            p.since = None;
            p.status = Status::Offline;
            closed.insert(*id);
        }
        p.wake.notify_one();
    }
    closed
}

/// What follows from the lobby window closing in service mode.
pub(super) fn lobby_closed(st: &mut St) {
    st.codes.clear();
    // Devices met on the LAN stay while "visible on the LAN" is on (see `lan_open`).
    let keep_lan = st.settings.lan_visible;
    for p in st.peers.values_mut() {
        if (keep_lan && p.met == Some(Met::Lan)) || p.met == Some(Met::Room) {
            continue;
        }
        p.met = None;
        p.token = None;
        p.invite = None;
        p.ask = Ask::None;
        p.say_no = false;
        p.wake.notify_one();
    }
}

fn should_lapse_ask(listed: bool, met: Option<Met>, ask: Ask, open: bool, lan_visible: bool) -> bool {
    let keep_headless = !open
        && ask != Ask::Out
        && ((lan_visible && met == Some(Met::Lan)) || met == Some(Met::Room));
    listed || met.is_none() || (!open && !keep_headless)
}

/// Requests to remember each other that are over: the two remember each
/// other now, or the other side went away without answering (its window
/// closed), which this computer's user is told.
fn lapse_asks(sh: &Shared, st: &mut St) -> bool {
    let open = sh.lobby_open(st);
    let lan_visible = st.settings.lan_visible;
    let mut unanswered = Vec::new();
    let mut any = false;
    for (id, p) in st.peers.iter_mut() {
        if p.ask == Ask::None && !p.say_no {
            continue;
        }
        let listed = st.store.get(id).is_some();
        if should_lapse_ask(listed, p.met, p.ask, open, lan_visible) {
            if p.ask == Ask::Out && !listed && open {
                unanswered.push(*id);
            }
            p.ask = Ask::None;
            p.say_no = false;
            any = true;
        }
    }
    for id in unanswered {
        let name = sh.shown_name(st, &id);
        log!("{} ({name}) went away without answering the request to remember each other", id.fmt_short());
        let msg = if crate::i18n::is_en() {
            format!("\"{name}\" did not respond")
        } else {
            format!("「{name}」没有回应")
        };
        sh.notice(st, msg);
    }
    any
}

#[cfg(test)]
mod idle_state_tests {
    use super::*;

    #[test]
    fn lapse_ask_preserves_headless_lan_and_room_inbound_requests() {
        assert!(!should_lapse_ask(false, Some(Met::Lan), Ask::In, false, true));
        assert!(!should_lapse_ask(false, Some(Met::Lan), Ask::None, false, true));
        assert!(!should_lapse_ask(false, Some(Met::Room), Ask::In, false, false));
        assert!(should_lapse_ask(false, Some(Met::Lan), Ask::In, false, false));
        assert!(should_lapse_ask(false, Some(Met::Lan), Ask::Out, false, true));
        assert!(should_lapse_ask(false, Some(Met::Code), Ask::In, false, true));
        assert!(should_lapse_ask(true, Some(Met::Lan), Ask::In, false, true));
        assert!(should_lapse_ask(false, None, Ask::In, true, true));
    }

    #[test]
    fn lobby_visibility_respects_window_identity_and_heartbeat() {
        let fresh = Some(LOBBY_GONE - Duration::from_millis(1));
        let stale = Some(LOBBY_GONE);
        assert!(lobby_is_open(false, false, None)); // headless host
        assert!(!lobby_is_open(true, false, None));
        for service in [false, true] {
            assert!(lobby_is_open(service, true, fresh));
            assert!(!lobby_is_open(service, true, stale));
            assert!(!lobby_is_open(service, true, None)); // hidden local or closed service lobby
        }
        assert!(lobby_is_open(true, false, fresh)); // legacy heartbeat without a window ID
        assert!(!lobby_is_open(true, false, stale));
    }

    #[test]
    fn discovery_notifies_for_sightings_and_expiry_not_refreshes() {
        let mut p = Peer::new();
        let a = "192.0.2.1:1000".parse().unwrap();
        let b = "192.0.2.1:1001".parse().unwrap();
        assert!(!expire_lan_sighting(&mut p));
        let hit = record_lan_sighting(&mut p, a, "", proto::FORM_UNKNOWN, false);
        assert!(hit.card_changed && hit.addr_changed && !hit.was_seen);
        assert_eq!(p.met, Some(Met::Lan));
        assert!(!record_lan_sighting(&mut p, a, " ", proto::FORM_UNKNOWN, false).card_changed);
        assert!(record_lan_sighting(&mut p, a, " Desk ", proto::FORM_UNKNOWN, false).card_changed);
        assert_eq!(p.name, "Desk");
        assert!(record_lan_sighting(&mut p, a, "", proto::FORM_LAPTOP, false).card_changed);
        let same = record_lan_sighting(&mut p, a, "other", proto::FORM_UNKNOWN, false);
        assert!(same.was_seen && !same.card_changed && !same.temp_guest_changed);
        assert_eq!((&*p.name, p.form), ("Desk", proto::FORM_LAPTOP));
        assert!(record_lan_sighting(&mut p, b, "", proto::FORM_UNKNOWN, false).addr_changed);
        assert!(!expire_lan_sighting(&mut p));
        p.lan = Some((b, Instant::now() - Duration::from_secs(30)));
        assert!(expire_lan_sighting(&mut p));
        assert!(!expire_lan_sighting(&mut p));
        assert!(record_lan_sighting(&mut p, b, "", proto::FORM_UNKNOWN, false).card_changed);
    }

    #[test]
    fn discovery_distinguishes_temporary_roster_metadata_from_lan_only_state() {
        let a = "192.0.2.1:1000".parse().unwrap();
        let mut p = Peer::new();
        let first = record_lan_sighting(&mut p, a, "", proto::FORM_UNKNOWN, true);
        assert!(first.card_changed && !first.temp_guest_changed);
        assert_eq!(p.met, None);
        p.met = Some(Met::Code);
        let hit = record_lan_sighting(&mut p, a, "phone", proto::FORM_PHONE, false);
        assert!(hit.card_changed && hit.temp_guest_changed);
        let same = record_lan_sighting(&mut p, a, "phone", proto::FORM_PHONE, false);
        assert!(!same.card_changed && !same.temp_guest_changed);
        assert_eq!(p.met, Some(Met::Code));
    }
}
