//! Read-only AT-SPI2 accessibility bus client for Linux desktop `agent_gui`.
//!
//! Strictly never mutates `org.a11y.Status.IsEnabled` or desktop settings.
//! Every D-Bus call is bounded by a short timeout; unresponsive applications
//! are added to a per-request skip set so one hung process cannot stall the tree.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    hash::{Hash, Hasher},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use zbus::OwnedObjectPath;

use crate::term::UiNodeInfo;

const CALL_TIMEOUT: Duration = Duration::from_millis(400);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(1000);
const WINDOWS_BUDGET: Duration = Duration::from_secs(3);
const TREE_BUDGET: Duration = Duration::from_secs(5);
const MAX_CACHED_HANDLES: usize = 512;

const ATSPI_REGISTRY_BUS: &str = "org.a11y.atspi.Registry";
const ATSPI_ROOT_PATH: &str = "/org/a11y/atspi/accessible/root";
const IFACE_ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const IFACE_COMPONENT: &str = "org.a11y.atspi.Component";
const IFACE_ACTION: &str = "org.a11y.atspi.Action";
const IFACE_TEXT: &str = "org.a11y.atspi.Text";
const IFACE_EDITABLE_TEXT: &str = "org.a11y.atspi.EditableText";
const IFACE_VALUE: &str = "org.a11y.atspi.Value";
const IFACE_SELECTION: &str = "org.a11y.atspi.Selection";

const ATSPI_COORD_TYPE_SCREEN: u32 = 0;
// Bit positions from AtspiStateType in atspi-constants.h.
const STATE_ENABLED: u32 = 8;
const STATE_ICONIFIED: u32 = 15;
const STATE_SHOWING: u32 = 25;
const STATE_VISIBLE: u32 = 30;

#[derive(Clone, Debug)]
pub(crate) struct AtspiWindow {
    pub hwnd: u64,
    pub bus: String,
    pub path: String,
    pub title: String,
    pub app_name: String,
    pub pid: Option<u32>,
    pub minimized: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

static HANDLE_CACHE: LazyLock<Mutex<HashMap<u64, (String, String)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Synthetic 64-bit handle with high bit set so it never collides with 32-bit X11 XIDs or 0.
fn synthetic_hwnd(bus: &str, path: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bus.hash(&mut h);
    path.hash(&mut h);
    h.finish() | (1u64 << 63)
}

fn cache_handle(hwnd: u64, bus: &str, path: &str) {
    let mut map = HANDLE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= MAX_CACHED_HANDLES {
        map.clear();
    }
    map.insert(hwnd, (bus.to_string(), path.to_string()));
}

fn lookup_cached_handle(hwnd: u64) -> Option<(String, String)> {
    HANDLE_CACHE.lock().unwrap_or_else(|e| e.into_inner()).get(&hwnd).cloned()
}

pub(crate) struct Client {
    conn: zbus::Connection,
    hung: HashSet<String>,
}

impl Client {
    pub(crate) async fn connect() -> Result<Self> {
        let addr = match std::env::var("AT_SPI_BUS_ADDRESS") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => tokio::time::timeout(CONNECT_TIMEOUT, async {
                let session = zbus::Connection::session().await.context("connect session D-Bus")?;
                let proxy = zbus::Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")
                    .await
                    .context("open org.a11y.Bus proxy")?;
                let addr: String = proxy.call("GetAddress", &()).await.context("org.a11y.Bus.GetAddress")?;
                Ok::<_, anyhow::Error>(addr)
            })
            .await
            .map_err(|_| anyhow!("AT-SPI2 bus lookup timed out"))??,
        };

        let addr = addr.trim();
        if addr.is_empty() {
            bail!("AT-SPI2 accessibility bus address is empty");
        }
        let conn = tokio::time::timeout(CONNECT_TIMEOUT, async {
            zbus::connection::Builder::address(addr)
                .build()
                .await
                .context("connect AT-SPI2 bus")
        })
        .await
        .map_err(|_| anyhow!("AT-SPI2 bus connect timed out"))??;

        Ok(Self { conn, hung: HashSet::new() })
    }

    async fn build_proxy<'a>(
        conn: &'a zbus::Connection,
        bus: &'a str,
        path: &'a str,
        iface: &'a str,
    ) -> std::result::Result<zbus::Proxy<'a>, zbus::Error> {
        zbus::proxy::Builder::new(conn)
            .destination(bus)
            .path(path)
            .interface(iface)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await
    }

    fn finish_call<T>(
        &mut self,
        bus: &str,
        label: &str,
        res: std::result::Result<Result<T>, tokio::time::error::Elapsed>,
    ) -> Result<T> {
        match res {
            Ok(v) => v,
            Err(_) => {
                self.hung.insert(bus.to_string());
                bail!("AT-SPI2 {label} timed out on {bus}")
            }
        }
    }

    async fn call<B, R>(&mut self, bus: &str, path: &str, iface: &str, method: &str, body: &B) -> Result<R>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'a> serde::Deserialize<'a> + zbus::zvariant::Type,
    {
        if self.hung.contains(bus) {
            bail!("skipping unresponsive AT-SPI2 bus {bus}");
        }
        let res = tokio::time::timeout(CALL_TIMEOUT, async {
            Ok(Self::build_proxy(&self.conn, bus, path, iface).await?.call(method, body).await?)
        })
        .await;
        self.finish_call(bus, &format!("{iface}.{method}"), res)
    }

    async fn get_prop<R>(&mut self, bus: &str, path: &str, iface: &str, prop: &str) -> Result<R>
    where
        R: for<'a> serde::Deserialize<'a> + zbus::zvariant::Type,
    {
        if self.hung.contains(bus) {
            bail!("skipping unresponsive AT-SPI2 bus {bus}");
        }
        let res = tokio::time::timeout(CALL_TIMEOUT, async {
            Ok(Self::build_proxy(&self.conn, bus, path, iface).await?.get_property::<R>(prop).await?)
        })
        .await;
        self.finish_call(bus, &format!("{iface}.{prop}"), res)
    }

    async fn set_prop<V>(&mut self, bus: &str, path: &str, iface: &str, prop: &str, value: V) -> Result<()>
    where
        V: serde::Serialize + zbus::zvariant::Type,
    {
        if self.hung.contains(bus) {
            bail!("skipping unresponsive AT-SPI2 bus {bus}");
        }
        let res = tokio::time::timeout(CALL_TIMEOUT, async {
            Self::build_proxy(&self.conn, bus, path, iface).await?.set_property(prop, value).await?;
            Ok(())
        })
        .await;
        self.finish_call(bus, &format!("set {iface}.{prop}"), res)
    }

    async fn bus_pid(&mut self, bus: &str) -> Option<u32> {
        self.call::<_, u32>(
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetConnectionUnixProcessID",
            &(bus,),
        )
        .await
        .ok()
    }

    async fn children(&mut self, bus: &str, path: &str) -> Vec<(String, String)> {
        let count: i32 = match self.get_prop::<i32>(bus, path, IFACE_ACCESSIBLE, "ChildCount").await {
            Ok(c) if c > 0 => c.min(512),
            _ => return Vec::new(),
        };
        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..count {
            if self.hung.contains(bus) {
                break;
            }
            if let Ok((cbus, cpath)) = self
                .call::<_, (String, OwnedObjectPath)>(bus, path, IFACE_ACCESSIBLE, "GetChildAtIndex", &(idx,))
                .await
            {
                let cpath = cpath.as_str().to_string();
                if !cbus.is_empty() && !cpath.is_empty() && cpath != "/org/a11y/atspi/null" {
                    out.push((cbus, cpath));
                }
            }
        }
        out
    }

    pub(crate) async fn list_windows(&mut self) -> Result<Vec<AtspiWindow>> {
        let deadline = Instant::now() + WINDOWS_BUDGET;
        let apps = self.children(ATSPI_REGISTRY_BUS, ATSPI_ROOT_PATH).await;
        let mut windows = Vec::new();
        for (app_bus, app_path) in apps {
            if Instant::now() >= deadline {
                break;
            }
            if self.hung.contains(&app_bus) {
                continue;
            }
            let app_name = self
                .get_prop::<String>(&app_bus, &app_path, IFACE_ACCESSIBLE, "Name")
                .await
                .unwrap_or_default();
            let pid = self.bus_pid(&app_bus).await;
            let top_children = self.children(&app_bus, &app_path).await;
            for (wbus, wpath) in top_children {
                if Instant::now() >= deadline || self.hung.contains(&wbus) {
                    break;
                }
                let states = self
                    .call::<_, Vec<u32>>(&wbus, &wpath, IFACE_ACCESSIBLE, "GetState", &())
                    .await
                    .unwrap_or_default();
                let minimized = has_state(&states, STATE_ICONIFIED);
                let visible = has_state(&states, STATE_VISIBLE) || has_state(&states, STATE_SHOWING);
                if !visible && !minimized {
                    continue;
                }
                let title = self
                    .get_prop::<String>(&wbus, &wpath, IFACE_ACCESSIBLE, "Name")
                    .await
                    .unwrap_or_default();
                let (x, y, width, height) = self
                    .call::<_, (i32, i32, i32, i32)>(
                        &wbus,
                        &wpath,
                        IFACE_COMPONENT,
                        "GetExtents",
                        &(ATSPI_COORD_TYPE_SCREEN,),
                    )
                    .await
                    .unwrap_or((0, 0, 0, 0));
                if width <= 0 && height <= 0 && !minimized {
                    continue;
                }
                let hwnd = synthetic_hwnd(&wbus, &wpath);
                cache_handle(hwnd, &wbus, &wpath);
                windows.push(AtspiWindow {
                    hwnd,
                    bus: wbus,
                    path: wpath,
                    title,
                    app_name: app_name.clone(),
                    pid,
                    minimized,
                    x,
                    y,
                    width: width.max(0),
                    height: height.max(0),
                });
            }
        }
        Ok(windows)
    }

    pub(crate) async fn resolve_window(
        &mut self,
        hwnd: u64,
        x11_hint: Option<(Option<u32>, &str, &str)>,
    ) -> Result<(String, String)> {
        if let Some(cached) = lookup_cached_handle(hwnd) {
            return Ok(cached);
        }
        let wins = self.list_windows().await?;
        if let Some(w) = wins.iter().find(|w| w.hwnd == hwnd) {
            return Ok((w.bus.clone(), w.path.clone()));
        }
        if let Some((pid, wm_class, title)) = x11_hint {
            let class_low = wm_class.to_ascii_lowercase();
            let title_low = title.to_ascii_lowercase();
            if let Some(w) = wins.iter().find(|w| {
                let pid_ok = pid.is_some() && w.pid == pid;
                let title_ok = !title_low.is_empty() && w.title.to_ascii_lowercase() == title_low;
                pid_ok && title_ok
            }) {
                return Ok((w.bus.clone(), w.path.clone()));
            }
            if let Some(w) = wins.iter().find(|w| pid.is_some() && w.pid == pid) {
                return Ok((w.bus.clone(), w.path.clone()));
            }
            if !class_low.is_empty()
                && let Some(w) = wins.iter().find(|w| {
                    w.app_name.to_ascii_lowercase().contains(&class_low)
                        || (!title_low.is_empty() && w.title.to_ascii_lowercase() == title_low)
                })
            {
                return Ok((w.bus.clone(), w.path.clone()));
            }
        }
        bail!("window 0x{hwnd:x} not found in AT-SPI2 accessibility tree")
    }

    pub(crate) async fn window_rect(&mut self, bus: &str, path: &str) -> Result<[i32; 4]> {
        let (x, y, w, h) = self
            .call::<_, (i32, i32, i32, i32)>(bus, path, IFACE_COMPONENT, "GetExtents", &(ATSPI_COORD_TYPE_SCREEN,))
            .await
            .context("AT-SPI2 Component.GetExtents")?;
        Ok([x, y, w.max(0), h.max(0)])
    }

    pub(crate) async fn focus_window(&mut self, bus: &str, path: &str) -> Result<bool> {
        self.call::<_, bool>(bus, path, IFACE_COMPONENT, "GrabFocus", &())
            .await
            .context("AT-SPI2 Component.GrabFocus")
    }

    pub(crate) async fn ui_tree(
        &mut self,
        bus: &str,
        path: &str,
        max_depth: usize,
        max_nodes: usize,
    ) -> Result<Vec<UiNodeInfo>> {
        let deadline = Instant::now() + TREE_BUDGET;
        let mut out = Vec::new();
        let mut queue: VecDeque<(String, String, usize)> = VecDeque::new();
        queue.push_back((bus.to_string(), path.to_string(), 0));
        let mut visited = HashSet::new();

        while let Some((nbus, npath, depth)) = queue.pop_front() {
            if out.len() >= max_nodes || Instant::now() >= deadline {
                break;
            }
            if self.hung.contains(&nbus) || !visited.insert((nbus.clone(), npath.clone())) {
                continue;
            }
            let info = self.inspect_node(&nbus, &npath, depth, out.len() + 1).await;
            let keep = depth == 0
                || !info.name.is_empty()
                || !info.auto_id.is_empty()
                || !info.value.is_empty()
                || !info.patterns.is_empty();
            if keep {
                out.push(info);
            }
            if depth < max_depth && out.len() < max_nodes && Instant::now() < deadline {
                for (cbus, cpath) in self.children(&nbus, &npath).await {
                    queue.push_back((cbus, cpath, depth + 1));
                }
            }
        }
        Ok(out)
    }

    async fn inspect_node(&mut self, bus: &str, path: &str, depth: usize, seq: usize) -> UiNodeInfo {
        let role = self
            .call::<_, String>(bus, path, IFACE_ACCESSIBLE, "GetRoleName", &())
            .await
            .unwrap_or_default();
        let name = self
            .get_prop::<String>(bus, path, IFACE_ACCESSIBLE, "Name")
            .await
            .unwrap_or_default();
        let auto_id = self
            .get_prop::<String>(bus, path, IFACE_ACCESSIBLE, "AccessibleId")
            .await
            .unwrap_or_default();
        let ifaces = self
            .call::<_, Vec<String>>(bus, path, IFACE_ACCESSIBLE, "GetInterfaces", &())
            .await
            .unwrap_or_default();
        let states = self
            .call::<_, Vec<u32>>(bus, path, IFACE_ACCESSIBLE, "GetState", &())
            .await
            .unwrap_or_default();
        let rect = if ifaces.iter().any(|i| i == IFACE_COMPONENT) {
            self.call::<_, (i32, i32, i32, i32)>(bus, path, IFACE_COMPONENT, "GetExtents", &(ATSPI_COORD_TYPE_SCREEN,))
                .await
                .map(|(x, y, w, h)| [x, y, w.max(0), h.max(0)])
                .unwrap_or([0, 0, 0, 0])
        } else {
            [0, 0, 0, 0]
        };

        let mut patterns = Vec::new();
        if ifaces.iter().any(|i| i == IFACE_ACTION) {
            patterns.push("Invoke".to_string());
        }
        if ifaces.iter().any(|i| i == IFACE_EDITABLE_TEXT || i == IFACE_VALUE) {
            patterns.push("Value".to_string());
        }
        if ifaces.iter().any(|i| i == IFACE_SELECTION) {
            patterns.push("SelectionItem".to_string());
        }

        let mut value = String::new();
        if ifaces.iter().any(|i| i == IFACE_TEXT) {
            if let Ok(t) = self
                .call::<_, String>(bus, path, IFACE_TEXT, "GetText", &(0i32, 256i32))
                .await
                && !t.is_empty()
                && t != name
            {
                let mut end = t.len().min(120);
                while end > 0 && !t.is_char_boundary(end) {
                    end -= 1;
                }
                value = t[..end].to_string();
            }
        } else if ifaces.iter().any(|i| i == IFACE_VALUE)
            && let Ok(v) = self.get_prop::<f64>(bus, path, IFACE_VALUE, "CurrentValue").await
        {
            value = format!("{v}");
        }

        UiNodeInfo {
            id: format!("n{seq}"),
            control_type: normalize_role(&role),
            name,
            auto_id,
            value,
            rect,
            enabled: has_state(&states, STATE_ENABLED),
            patterns,
            depth,
        }
    }

    async fn find_matching_node(
        &mut self,
        bus: &str,
        path: &str,
        name: &str,
        auto_id: &str,
        control_type: &str,
    ) -> Result<(String, String, Vec<String>)> {
        let name_q = name.trim().to_ascii_lowercase();
        let aid_q = auto_id.trim().to_ascii_lowercase();
        let ct_q = control_type.trim().to_ascii_lowercase();
        if name_q.is_empty() && aid_q.is_empty() && ct_q.is_empty() {
            bail!("at least one of --name, --auto-id, or --control-type must be specified");
        }
        let deadline = Instant::now() + TREE_BUDGET;
        let mut queue: VecDeque<(String, String, usize)> = VecDeque::new();
        queue.push_back((bus.to_string(), path.to_string(), 0));
        let mut visited = HashSet::new();
        let mut scanned = 0usize;

        while let Some((nbus, npath, depth)) = queue.pop_front() {
            if scanned >= 400 || Instant::now() >= deadline {
                break;
            }
            if self.hung.contains(&nbus) || !visited.insert((nbus.clone(), npath.clone())) {
                continue;
            }
            scanned += 1;
            let n_name = self
                .get_prop::<String>(&nbus, &npath, IFACE_ACCESSIBLE, "Name")
                .await
                .unwrap_or_default();
            let n_aid = self
                .get_prop::<String>(&nbus, &npath, IFACE_ACCESSIBLE, "AccessibleId")
                .await
                .unwrap_or_default();
            let n_role = self
                .call::<_, String>(&nbus, &npath, IFACE_ACCESSIBLE, "GetRoleName", &())
                .await
                .unwrap_or_default();
            let n_ct = normalize_role(&n_role);

            let name_ok = name_q.is_empty() || n_name.to_ascii_lowercase().contains(&name_q);
            let aid_ok = aid_q.is_empty() || n_aid.to_ascii_lowercase() == aid_q;
            let ct_ok = ct_q.is_empty()
                || n_ct.to_ascii_lowercase() == ct_q
                || n_role.to_ascii_lowercase() == ct_q;

            if depth > 0 && name_ok && aid_ok && ct_ok {
                let ifaces = self
                    .call::<_, Vec<String>>(&nbus, &npath, IFACE_ACCESSIBLE, "GetInterfaces", &())
                    .await
                    .unwrap_or_default();
                return Ok((nbus, npath, ifaces));
            }
            if depth < 24 {
                for (cbus, cpath) in self.children(&nbus, &npath).await {
                    queue.push_back((cbus, cpath, depth + 1));
                }
            }
        }
        bail!("no matching AT-SPI2 control found (name={name:?}, auto_id={auto_id:?}, control_type={control_type:?})")
    }

    pub(crate) async fn ui_invoke(
        &mut self,
        bus: &str,
        path: &str,
        name: &str,
        auto_id: &str,
        control_type: &str,
    ) -> Result<&'static str> {
        let (nbus, npath, ifaces) = self.find_matching_node(bus, path, name, auto_id, control_type).await?;
        if !ifaces.iter().any(|i| i == IFACE_ACTION) {
            bail!("matched AT-SPI2 control does not support org.a11y.atspi.Action");
        }
        let ok: bool = self
            .call(&nbus, &npath, IFACE_ACTION, "DoAction", &(0i32,))
            .await
            .context("AT-SPI2 Action.DoAction(0)")?;
        if !ok {
            bail!("AT-SPI2 Action.DoAction(0) returned false");
        }
        Ok("atspi_action")
    }

    pub(crate) async fn ui_set_value(
        &mut self,
        bus: &str,
        path: &str,
        name: &str,
        auto_id: &str,
        value: &str,
    ) -> Result<()> {
        let (nbus, npath, ifaces) = self.find_matching_node(bus, path, name, auto_id, "").await?;
        if ifaces.iter().any(|i| i == IFACE_EDITABLE_TEXT) {
            let ok: bool = self
                .call(&nbus, &npath, IFACE_EDITABLE_TEXT, "SetTextContents", &(value,))
                .await
                .context("AT-SPI2 EditableText.SetTextContents")?;
            if !ok {
                bail!("AT-SPI2 EditableText.SetTextContents returned false");
            }
            return Ok(());
        }
        if ifaces.iter().any(|i| i == IFACE_VALUE) {
            let num: f64 = value
                .trim()
                .parse()
                .with_context(|| format!("control expects numeric AT-SPI2 Value, got {value:?}"))?;
            self.set_prop(&nbus, &npath, IFACE_VALUE, "CurrentValue", num)
                .await
                .context("AT-SPI2 Value.CurrentValue")?;
            return Ok(());
        }
        bail!("matched AT-SPI2 control does not support EditableText or Value")
    }
}

fn has_state(states: &[u32], state_bit: u32) -> bool {
    let word = (state_bit / 32) as usize;
    let bit = state_bit % 32;
    states.get(word).is_some_and(|w| (w & (1u32 << bit)) != 0)
}

fn normalize_role(role: &str) -> String {
    match role.trim().to_ascii_lowercase().as_str() {
        "push button" | "button" | "toggle button" => "Button".to_string(),
        "text" | "entry" | "password text" | "spin button" => "Edit".to_string(),
        "check box" | "check menu item" => "CheckBox".to_string(),
        "radio button" | "radio menu item" => "RadioButton".to_string(),
        "menu item" => "MenuItem".to_string(),
        "combo box" => "ComboBox".to_string(),
        "page tab" => "TabItem".to_string(),
        "list item" => "ListItem".to_string(),
        "link" => "Hyperlink".to_string(),
        "label" | "static" => "Text".to_string(),
        "frame" | "dialog" | "window" => "Window".to_string(),
        "" => "Unknown".to_string(),
        other => other
            .split_whitespace()
            .map(|w| {
                let mut cs = w.chars();
                match cs.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), cs.as_str()),
                    None => String::new(),
                }
            })
            .collect::<String>(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_hwnd_is_stable_and_high_bit_set() {
        let a = synthetic_hwnd(":1.42", "/org/a11y/atspi/accessible/1");
        let b = synthetic_hwnd(":1.42", "/org/a11y/atspi/accessible/1");
        let c = synthetic_hwnd(":1.42", "/org/a11y/atspi/accessible/2");
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_ne!(a, 0);
        assert_ne!(a & (1u64 << 63), 0);
    }

    #[test]
    fn role_and_state_helpers() {
        assert_eq!(normalize_role("push button"), "Button");
        assert_eq!(normalize_role("entry"), "Edit");
        assert_eq!(normalize_role("scroll bar"), "ScrollBar");
        assert_eq!((STATE_ENABLED, STATE_ICONIFIED, STATE_SHOWING, STATE_VISIBLE), (8, 15, 25, 30));
        let states = [1u32 << STATE_ENABLED | 1u32 << STATE_VISIBLE];
        assert!(has_state(&states, STATE_ENABLED));
        assert!(has_state(&states, STATE_VISIBLE));
        assert!(!has_state(&states, STATE_ICONIFIED));
    }
}