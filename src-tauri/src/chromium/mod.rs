//! Chromium Chrome DevTools Protocol (CDP) connection manager and Tauri commands.
//!
//! Security & process model:
//! - Strictly loopback (`127.0.0.1` / `localhost` / `[::1]`): refuses non-loopback WebSocket URLs.
//! - Reuse-first discovery: probes the configured CDP port, then scans running Chromium PIDs for an
//!   existing `--remote-debugging-port=<N>` instance (or reports running PIDs without CDP enabled).
//! - Only launches a new Chromium instance with a dedicated `--user-data-dir` (required by Chrome 136+)
//!   when explicitly requested via `chromium_launch`.
//! - Shared `OnceLock<CdpManager>` singleton so both Tauri IPC commands and Steel Scheme workers
//!   (`script.rs`) operate on the same live connection, active tab, and page image dictionary.

pub mod extract;
pub mod input;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, Runtime, State};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

pub const DEFAULT_PORT: u16 = 9222;
const HTTP_TIMEOUT: Duration = Duration::from_secs(2);
const CALL_TIMEOUT: Duration = Duration::from_secs(8);

enum CallErr {
    /// Socket closed or I/O failure: worth one reconnect + retry.
    Transport(String),
    /// CDP returned a protocol error or timed out: fail immediately with the real reason.
    Fatal(String),
}

impl CallErr {
    fn into_string(self) -> String {
        match self {
            CallErr::Transport(s) | CallErr::Fatal(s) => s,
        }
    }
}

/// A detected running Chromium-family browser process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserProcess {
    pub pid: u32,
    pub name: String,
    pub debug_port: Option<u16>,
}

/// An inspectable browser tab (`type == "page"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TabTarget {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing)]
    pub ws_url: String,
}

/// An image discovered on the active page, keyed in the session dictionary by `name` (site filename).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PageImage {
    pub name: String,
    pub url: String,
    pub alt: String,
    pub width: u32,
    pub height: u32,
    pub x: f64,
    pub y: f64,
    pub rect_w: f64,
    pub rect_h: f64,
}

/// A hyperlink extracted from the active page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageLink {
    pub text: String,
    pub href: String,
}

/// A cookie from the active tab (value is masked/truncated by default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageCookie {
    pub name: String,
    pub value_preview: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: String,
}

/// Browser & page metadata for the sidebar `<details>/<summary>` inspector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageMeta {
    pub user_agent: String,
    pub js_version: String,
    pub protocol_version: String,
    pub viewport: String,
    pub language: String,
    pub description: String,
    pub dom_nodes: u64,
    pub link_count: u64,
    pub image_count: u64,
    pub cookies: Vec<PageCookie>,
}

/// Payload rendered into the Coqui main pane by the Browser (CDP) panel.
#[derive(Debug, Clone, Serialize)]
pub struct ChromiumViewOut {
    pub kind: String,
    pub title: String,
    pub url: String,
    pub html: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
}

/// Mask and truncate a cookie value so sensitive tokens are never flashed in full by default.
pub fn mask_cookie_value(val: &str) -> String {
    let chars: Vec<char> = val.chars().collect();
    let n = chars.len();
    if n == 0 {
        return "(empty)".into();
    }
    if n <= 6 {
        return "••••••".into();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[n - 2..].iter().collect();
    format!("{head}••••{tail} ({n})")
}

/// Snapshot of connection state returned to the UI and `(chromium:status)`.
#[derive(Debug, Clone, Serialize)]
pub struct ChromiumStatus {
    pub state: String,
    pub connected: bool,
    pub port: u16,
    pub pid: Option<u32>,
    pub browser: Option<String>,
    pub targets: Vec<TabTarget>,
    pub active_target_id: Option<String>,
    pub active_title: Option<String>,
    pub active_url: Option<String>,
    pub running_pids: Vec<BrowserProcess>,
    pub last_error: Option<String>,
    pub images: Vec<PageImage>,
    pub meta: Option<PageMeta>,
}

struct WsConn {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    target_id: String,
    next_id: u64,
}

struct Inner {
    state: String,
    port: u16,
    pid: Option<u32>,
    browser: Option<String>,
    targets: Vec<TabTarget>,
    active_target_id: Option<String>,
    last_error: Option<String>,
    /// Cached image dictionary for the current `(target_id, page_url)`.
    image_cache_key: Option<(String, String)>,
    image_list: Vec<PageImage>,
    image_map: HashMap<String, PageImage>,
    /// Cached browser/page metadata & masked cookies for the sidebar inspector.
    page_meta: Option<PageMeta>,
    /// Last synthesized pointer position `(x, y)` for smooth consecutive mouse moves.
    pointer_pos: (f64, f64),
    /// Active `(chromium:with-mouse-motion ...)` config stack.
    motion_stack: Vec<input::MotionConfig>,
    /// Optional app data dir for launching a dedicated Chromium profile.
    profile_dir: Option<PathBuf>,
}

impl Default for Inner {
    fn default() -> Self {
        Self {
            state: "disconnected".into(),
            port: DEFAULT_PORT,
            pid: None,
            browser: None,
            targets: Vec::new(),
            active_target_id: None,
            last_error: None,
            image_cache_key: None,
            image_list: Vec::new(),
            image_map: HashMap::new(),
            page_meta: None,
            pointer_pos: (0.0, 0.0),
            motion_stack: Vec::new(),
            profile_dir: None,
        }
    }
}

type EmitFn = Box<dyn Fn(Value) + Send + Sync>;

pub struct CdpManager {
    inner: Mutex<Inner>,
    ws: Mutex<Option<WsConn>>,
    emitter: Mutex<Option<EmitFn>>,
}

impl CdpManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            ws: Mutex::new(None),
            emitter: Mutex::new(None),
        }
    }

    pub fn set_emitter(&self, f: EmitFn) {
        *self.emitter.lock().unwrap() = Some(f);
    }

    pub fn set_profile_dir(&self, dir: PathBuf) {
        self.inner.lock().unwrap().profile_dir = Some(dir);
    }

    fn notify(&self) {
        let payload = serde_json::to_value(self.status_without_pid_scan()).unwrap_or(Value::Null);
        if let Some(emit) = self.emitter.lock().unwrap().as_ref() {
            emit(payload);
        }
    }

    fn status_without_pid_scan(&self) -> ChromiumStatus {
        let g = self.inner.lock().unwrap();
        let active = g
            .active_target_id
            .as_deref()
            .and_then(|id| g.targets.iter().find(|t| t.id == id))
            .or_else(|| g.targets.first());
        ChromiumStatus {
            state: g.state.clone(),
            connected: g.state == "connected",
            port: g.port,
            pid: g.pid,
            browser: g.browser.clone(),
            targets: g.targets.clone(),
            active_target_id: active.map(|t| t.id.clone()),
            active_title: active.map(|t| t.title.clone()),
            active_url: active.map(|t| t.url.clone()),
            running_pids: Vec::new(),
            last_error: g.last_error.clone(),
            images: g.image_list.clone(),
            meta: g.page_meta.clone(),
        }
    }

    pub fn status(&self) -> ChromiumStatus {
        let mut s = self.status_without_pid_scan();
        s.running_pids = scan_chromium_processes();
        s
    }

    /// Fast in-memory status snapshot without spawning `ps` (used by Scheme/thumbnail previews).
    pub fn cached_status(&self) -> ChromiumStatus {
        self.status_without_pid_scan()
    }

    /// Connect to a running Chromium instance. Reuse-first:
    /// 1. If `port` is given, probes `127.0.0.1:<port>`.
    /// 2. Otherwise probes current/default port, then scans running Chromium PIDs for `--remote-debugging-port=<N>`.
    pub fn connect(&self, requested_port: Option<u16>) -> Result<ChromiumStatus, String> {
        let procs = scan_chromium_processes();
        let mut candidates: Vec<(u16, Option<u32>)> = Vec::new();
        if let Some(p) = requested_port {
            if p == 0 {
                return Err("port must be between 1 and 65535".into());
            }
            let pid = procs.iter().find(|pr| pr.debug_port == Some(p)).map(|pr| pr.pid);
            candidates.push((p, pid));
        } else {
            let current_port = self.inner.lock().unwrap().port;
            let current_pid = procs.iter().find(|pr| pr.debug_port == Some(current_port)).map(|pr| pr.pid);
            candidates.push((current_port, current_pid));
            for pr in &procs {
                if let Some(dp) = pr.debug_port {
                    if dp != current_port {
                        candidates.push((dp, Some(pr.pid)));
                    }
                }
            }
        }

        {
            let mut g = self.inner.lock().unwrap();
            g.state = "connecting".into();
            g.last_error = None;
        }

        let mut last_err = String::new();
        for (port, pid) in candidates {
            match self.connect_port(port, pid) {
                Ok(()) => {
                    self.notify();
                    return Ok(self.status());
                }
                Err(e) => last_err = e,
            }
        }

        let msg = if procs.iter().any(|p| p.debug_port.is_none()) {
            let pids: Vec<String> = procs.iter().map(|p| format!("{} (PID {})", p.name, p.pid)).collect();
            format!(
                "Could not reach CDP ({last_err}). Found running browser without --remote-debugging-port: {}. Relaunch with --remote-debugging-port={} --user-data-dir=<dir> or click Launch Chromium.",
                pids.join(", "),
                requested_port.unwrap_or(DEFAULT_PORT)
            )
        } else {
            format!(
                "Could not connect to Chromium CDP on 127.0.0.1:{} ({last_err}). Start Chromium with --remote-debugging-port={} --user-data-dir=<dir> or click Launch Chromium.",
                requested_port.unwrap_or(DEFAULT_PORT),
                requested_port.unwrap_or(DEFAULT_PORT)
            )
        };

        {
            let mut g = self.inner.lock().unwrap();
            g.state = "disconnected".into();
            g.last_error = Some(msg.clone());
        }
        self.notify();
        Err(msg)
    }

    fn connect_port(&self, port: u16, pid: Option<u32>) -> Result<(), String> {
        let ver = http_get_json(port, "/json/version")?;
        let browser = ver
            .get("Browser")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| Some("Chromium".into()));
        let targets = fetch_page_targets(port)?;
        let active_id = {
            let g = self.inner.lock().unwrap();
            g.active_target_id
                .as_deref()
                .filter(|id| targets.iter().any(|t| t.id == *id))
                .map(str::to_string)
                .or_else(|| targets.first().map(|t| t.id.clone()))
        };

        // Attach WebSocket if there is an active target.
        if let Some(target) = active_id.as_deref().and_then(|id| targets.iter().find(|t| t.id == id)) {
            self.attach_ws(target)?;
        } else {
            *self.ws.lock().unwrap() = None;
        }

        {
            let mut g = self.inner.lock().unwrap();
            g.state = "connected".into();
            g.port = port;
            g.pid = pid;
            g.browser = browser;
            g.targets = targets;
            g.active_target_id = active_id;
            g.last_error = None;
        }
        Ok(())
    }

    fn attach_ws(&self, target: &TabTarget) -> Result<(), String> {
        validate_loopback_ws_url(&target.ws_url)?;
        // Close any previous target socket before opening the new one.
        if let Some(mut old) = self.ws.lock().unwrap().take() {
            let _ = old.ws.close(None);
        }
        let (mut ws, _resp) = tungstenite::connect(target.ws_url.as_str())
            .map_err(|e| format!("CDP WebSocket connect failed: {e}"))?;
        if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
            let _ = stream.set_write_timeout(Some(CALL_TIMEOUT));
        }
        *self.ws.lock().unwrap() = Some(WsConn {
            ws,
            target_id: target.id.clone(),
            next_id: 1,
        });
        Ok(())
    }

    pub fn disconnect(&self) -> ChromiumStatus {
        if let Some(mut conn) = self.ws.lock().unwrap().take() {
            let _ = conn.ws.close(None);
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.state = "disconnected".into();
            g.pid = None;
            g.browser = None;
            g.targets.clear();
            g.active_target_id = None;
            g.image_cache_key = None;
            g.image_list.clear();
            g.image_map.clear();
            g.page_meta = None;
            g.last_error = None;
        }
        self.notify();
        self.status()
    }

    /// Reuse an existing debuggable Chromium if present; otherwise launch a new Chromium instance
    /// with `--remote-debugging-port=<port>` and a dedicated `--user-data-dir`, then connect.
    pub fn launch_or_reuse(&self, requested_port: Option<u16>) -> Result<ChromiumStatus, String> {
        // Always try reusing an existing debuggable instance first.
        if let Ok(status) = self.connect(requested_port) {
            return Ok(status);
        }

        let port = requested_port.unwrap_or_else(|| self.inner.lock().unwrap().port);
        let bin = find_chromium().ok_or_else(|| {
            "No Chromium/Chrome binary found. Set COQUI_CHROMIUM_PATH or launch your browser with --remote-debugging-port=9222 --user-data-dir=<dir>.".to_string()
        })?;

        let profile_dir = self
            .inner
            .lock()
            .unwrap()
            .profile_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("coqui-chromium-profile"));
        let _ = std::fs::create_dir_all(&profile_dir);

        let child = Command::new(&bin)
            .arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={}", profile_dir.display()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch {}: {e}", bin.display()))?;
        let spawned_pid = child.id();

        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            if self.connect_port(port, Some(spawned_pid)).is_ok() {
                self.notify();
                return Ok(self.status());
            }
            std::thread::sleep(Duration::from_millis(200));
        }

        Err(format!(
            "Launched {} (PID {spawned_pid}) on port {port}, but CDP did not become ready within 8s.",
            bin.display()
        ))
    }

    /// Open an external `http://` or `https://` URL in the Chromium browser instance,
    /// reusing an existing debuggable instance or launching one if none exists.
    /// Returns the newly created tab's target ID when available.
    pub fn open_url(&self, url: &str) -> Result<String, String> {
        let u = url.trim();
        let lower = u.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return Err(format!("open_url only accepts http:// or https:// URLs, got `{u}`"));
        }

        if self.inner.lock().unwrap().state != "connected" {
            self.launch_or_reuse(None)?;
        }

        let created = match self.open_url_in_connected(u) {
            Ok(tid) => Ok(tid),
            Err(_) => {
                self.launch_or_reuse(None)?;
                self.open_url_in_connected(u)
            }
        }?;

        let _ = self.refresh_tabs();
        if !created.is_empty() {
            let _ = self.select_tab(&created);
            let _ = self.cdp_call("Target.activateTarget", json!({ "targetId": created }));
        }
        Ok(created)
    }

    fn open_url_in_connected(&self, url: &str) -> Result<String, String> {
        if let Ok(res) = self.cdp_call("Target.createTarget", json!({ "url": url })) {
            return Ok(res
                .get("targetId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string());
        }
        let port = self.inner.lock().unwrap().port;
        let path = format!("/json/new?{}", encode_url_query(url));
        let val = http_json("PUT", port, &path)?;
        Ok(val.get("id").and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// Refresh open page tabs from `/json/list` while preserving the selected tab if still open.
    pub fn refresh_tabs(&self) -> Result<ChromiumStatus, String> {
        let port = self.inner.lock().unwrap().port;
        let targets = fetch_page_targets(port)?;
        let next_active = {
            let g = self.inner.lock().unwrap();
            g.active_target_id
                .as_deref()
                .filter(|id| targets.iter().any(|t| t.id == *id))
                .map(str::to_string)
                .or_else(|| targets.first().map(|t| t.id.clone()))
        };
        let need_reattach = {
            let ws = self.ws.lock().unwrap();
            match (&*ws, next_active.as_deref()) {
                (Some(c), Some(id)) => c.target_id != id,
                (None, Some(_)) => true,
                _ => false,
            }
        };
        if need_reattach {
            if let Some(t) = next_active.as_deref().and_then(|id| targets.iter().find(|t| t.id == id)) {
                self.attach_ws(t)?;
            }
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.state = "connected".into();
            g.targets = targets;
            g.active_target_id = next_active;
            g.last_error = None;
        }
        self.notify();
        Ok(self.status())
    }

    /// Select a specific tab by 1-based index (1, 2, 3, ...) and attach the WebSocket to it.
    pub fn select_tab_index(&self, index: usize) -> Result<ChromiumStatus, String> {
        if index == 0 {
            return Err("Tab index is 1-based (1, 2, 3, ...)".into());
        }
        let is_connected = self.inner.lock().unwrap().state == "connected";
        if !is_connected {
            self.connect(None)?;
        }
        let port = self.inner.lock().unwrap().port;
        let targets = fetch_page_targets(port)?;
        if index > targets.len() {
            return Err(format!(
                "Tab {index} is out of range ({} open tab{})",
                targets.len(),
                if targets.len() == 1 { "" } else { "s" }
            ));
        }
        let target = targets[index - 1].clone();
        let already_attached = self
            .ws
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|c| c.target_id == target.id);
        if !already_attached {
            self.attach_ws(&target)?;
        }
        {
            let mut g = self.inner.lock().unwrap();
            let switched = g.active_target_id.as_deref() != Some(target.id.as_str());
            g.state = "connected".into();
            g.targets = targets;
            g.active_target_id = Some(target.id);
            if switched {
                g.image_cache_key = None;
                g.image_list.clear();
                g.image_map.clear();
            }
            g.last_error = None;
        }
        self.notify();
        Ok(self.status_without_pid_scan())
    }

    /// Select a specific tab by target id and attach the WebSocket to it.
    pub fn select_tab(&self, target_id: &str) -> Result<ChromiumStatus, String> {
        let port = self.inner.lock().unwrap().port;
        let targets = fetch_page_targets(port)?;
        let target = targets
            .iter()
            .find(|t| t.id == target_id)
            .ok_or_else(|| format!("Tab `{target_id}` is no longer open"))?
            .clone();
        self.attach_ws(&target)?;
        {
            let mut g = self.inner.lock().unwrap();
            g.state = "connected".into();
            g.targets = targets;
            g.active_target_id = Some(target.id);
            g.image_cache_key = None;
            g.image_list.clear();
            g.image_map.clear();
            g.last_error = None;
        }
        self.notify();
        Ok(self.status())
    }

    /// Ensure we have an active WebSocket attached to a live tab (auto-connecting to a running
    /// Chromium instance if currently disconnected).
    pub fn ensure_attached(&self) -> Result<TabTarget, String> {
        let is_connected = self.inner.lock().unwrap().state == "connected" && self.ws.lock().unwrap().is_some();
        if !is_connected {
            self.connect(None)?;
        }
        let g = self.inner.lock().unwrap();
        let target = g
            .active_target_id
            .as_deref()
            .and_then(|id| g.targets.iter().find(|t| t.id == id))
            .or_else(|| g.targets.first())
            .cloned()
            .ok_or_else(|| "Chromium is connected, but no open web page tab was found".to_string())?;
        Ok(target)
    }

    /// Send a CDP JSON-RPC command to the active tab and wait for its matching response.
    /// Automatically retries once after refreshing/reattaching only when the WebSocket transport dropped.
    pub fn cdp_call(&self, method: &str, params: Value) -> Result<Value, String> {
        let _ = self.ensure_attached()?;
        match self.cdp_call_once(method, &params) {
            Ok(v) => Ok(v),
            Err(CallErr::Fatal(msg)) => Err(msg),
            Err(CallErr::Transport(first_err)) => {
                // Socket dropped (e.g. tab navigated or reloaded); try one reattach.
                if self.refresh_tabs().is_ok() {
                    self.cdp_call_once(method, &params)
                        .map_err(|e| format!("{} (after reconnect from: {first_err})", e.into_string()))
                } else {
                    {
                        let mut g = self.inner.lock().unwrap();
                        g.state = "disconnected".into();
                        g.last_error = Some(first_err.clone());
                    }
                    self.notify();
                    Err(first_err)
                }
            }
        }
    }

    fn cdp_call_once(&self, method: &str, params: &Value) -> Result<Value, CallErr> {
        let mut guard = self.ws.lock().unwrap();
        let conn = guard
            .as_mut()
            .ok_or_else(|| CallErr::Transport("Not attached to a Chromium tab".to_string()))?;
        let id = conn.next_id;
        conn.next_id += 1;

        let req = json!({ "id": id, "method": method, "params": params });
        if let Err(e) = conn.ws.send(Message::Text(req.to_string().into())) {
            *guard = None;
            return Err(CallErr::Transport(format!("CDP send `{method}` failed: {e}")));
        }

        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            if Instant::now() > deadline {
                return Err(CallErr::Fatal(format!(
                    "CDP `{method}` timed out after {}s",
                    CALL_TIMEOUT.as_secs()
                )));
            }
            match conn.ws.read() {
                Ok(Message::Text(txt)) => {
                    let Ok(val) = serde_json::from_str::<Value>(&txt) else { continue };
                    if val.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(err) = val.get("error") {
                            let msg = err.get("message").and_then(Value::as_str).unwrap_or("unknown CDP error");
                            return Err(CallErr::Fatal(format!("CDP `{method}` error: {msg}")));
                        }
                        return Ok(val.get("result").cloned().unwrap_or(Value::Null));
                    }
                }
                Ok(Message::Ping(payload)) => {
                    let _ = conn.ws.send(Message::Pong(payload));
                }
                Ok(Message::Close(_)) => {
                    *guard = None;
                    return Err(CallErr::Transport(format!("CDP WebSocket closed during `{method}`")));
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(ref io_err))
                    if matches!(io_err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                {
                    continue;
                }
                Err(e) => {
                    *guard = None;
                    return Err(CallErr::Transport(format!("CDP read error during `{method}`: {e}")));
                }
            }
        }
    }

    /// Evaluate a JS expression (with `awaitPromise: true, returnByValue: true`) on the active tab.
    pub fn eval_js(&self, expression: &str) -> Result<Value, String> {
        let res = self.cdp_call(
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "returnByValue": true,
                "awaitPromise": true,
            }),
        )?;
        if let Some(exc) = res.get("exceptionDetails") {
            let desc = exc
                .pointer("/exception/description")
                .or_else(|| exc.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("JavaScript exception");
            return Err(format!("Browser JS error: {desc}"));
        }
        Ok(res.pointer("/result/value").cloned().unwrap_or(Value::Null))
    }

    pub fn set_image_cache(&self, target_id: String, page_url: String, list: Vec<PageImage>) {
        let mut map = HashMap::with_capacity(list.len());
        for img in &list {
            map.insert(img.name.clone(), img.clone());
        }
        let mut g = self.inner.lock().unwrap();
        g.image_cache_key = Some((target_id, page_url));
        g.image_list = list;
        g.image_map = map;
    }

    pub fn cached_image(&self, target_id: &str, page_url: &str, name: &str) -> Option<PageImage> {
        let g = self.inner.lock().unwrap();
        if g.image_cache_key.as_ref() == Some(&(target_id.to_string(), page_url.to_string())) {
            g.image_map.get(name).cloned()
        } else {
            None
        }
    }

    pub fn cached_images(&self) -> Vec<PageImage> {
        self.inner.lock().unwrap().image_list.clone()
    }

    pub fn set_page_meta(&self, meta: PageMeta) {
        self.inner.lock().unwrap().page_meta = Some(meta);
    }

    pub fn current_port(&self) -> u16 {
        self.inner.lock().unwrap().port
    }

    pub fn pointer_pos(&self) -> (f64, f64) {
        self.inner.lock().unwrap().pointer_pos
    }

    pub fn set_pointer_pos(&self, x: f64, y: f64) {
        self.inner.lock().unwrap().pointer_pos = (x, y);
    }

    pub fn push_motion(&self, cfg: input::MotionConfig) {
        self.inner.lock().unwrap().motion_stack.push(cfg);
    }

    pub fn pop_motion(&self) {
        self.inner.lock().unwrap().motion_stack.pop();
    }

    pub fn current_motion(&self) -> Option<input::MotionConfig> {
        self.inner.lock().unwrap().motion_stack.last().cloned()
    }
}

static MANAGER: OnceLock<Arc<CdpManager>> = OnceLock::new();

pub fn manager() -> Arc<CdpManager> {
    MANAGER.get_or_init(|| Arc::new(CdpManager::new())).clone()
}

/// Wire the Tauri `AppHandle` into the global `CdpManager` for event emission and profile storage.
pub fn init<R: Runtime>(app: AppHandle<R>) {
    let mgr = manager();
    if let Ok(dir) = app.path().app_data_dir() {
        mgr.set_profile_dir(dir.join("chromium-profile"));
    }
    let handle = app.clone();
    mgr.set_emitter(Box::new(move |payload| {
        crate::events::emit(&handle, &crate::events::Event::chromium(payload));
    }));
}

// ---- Loopback HTTP/1.1 & WebSocket helpers -----------------------------------------------

/// Enforce that CDP WebSocket URLs strictly target localhost / loopback.
pub fn validate_loopback_ws_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("ws://")
        .ok_or_else(|| format!("CDP WebSocket URL must use ws:// on loopback, got `{url}`"))?;
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if host_port.starts_with('[') {
        host_port.split(']').next().unwrap_or("").trim_start_matches('[')
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    if matches!(host, "127.0.0.1" | "localhost" | "::1") {
        Ok(())
    } else {
        Err(format!("Refusing non-loopback CDP host `{host}`"))
    }
}

/// Minimal synchronous loopback HTTP/1.1 GET returning parsed JSON.
/// Stops reading immediately once `Content-Length` bytes (or chunked terminator) arrive,
/// because Chromium's CDP HTTP server keeps HTTP/1.1 connections open even with `Connection: close`.
pub fn http_get_json(port: u16, path: &str) -> Result<Value, String> {
    http_json("GET", port, path)
}

fn http_json(method: &str, port: u16, path: &str) -> Result<Value, String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&addr, HTTP_TIMEOUT)
        .map_err(|e| format!("127.0.0.1:{port} unreachable ({e})"))?;
    let _ = stream.set_read_timeout(Some(HTTP_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HTTP_TIMEOUT));

    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).map_err(|e| format!("HTTP write failed: {e}"))?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end: Option<usize> = None;
    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;

    loop {
        if let Some(split) = header_end {
            let body_so_far = &raw[split + 4..];
            if let Some(len) = content_length {
                if body_so_far.len() >= len {
                    break;
                }
            } else if is_chunked && body_so_far.windows(5).any(|w| w == b"0\r\n\r\n") {
                break;
            }
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if header_end.is_none() {
                    if let Some(split) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                        header_end = Some(split);
                        let head = String::from_utf8_lossy(&raw[..split]);
                        for line in head.lines().skip(1) {
                            let lower = line.to_ascii_lowercase();
                            if let Some(v) = lower.strip_prefix("content-length:") {
                                content_length = v.trim().parse::<usize>().ok();
                            } else if lower.starts_with("transfer-encoding:") && lower.contains("chunked") {
                                is_chunked = true;
                            }
                        }
                    }
                }
            }
            Err(e) => return Err(format!("HTTP read failed: {e}")),
        }
    }

    let split = header_end.ok_or_else(|| "Malformed HTTP response from CDP endpoint".to_string())?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let status_line = head.lines().next().unwrap_or("");
    if !status_line.contains(" 200 ") {
        return Err(format!("CDP endpoint returned `{status_line}` for {path}"));
    }
    let body_bytes = match content_length {
        Some(len) => &raw[split + 4..(split + 4 + len).min(raw.len())],
        None => &raw[split + 4..],
    };
    let body = if is_chunked { decode_chunked(body_bytes)? } else { body_bytes.to_vec() };
    serde_json::from_slice(&body).map_err(|e| format!("Invalid JSON from {path}: {e}"))
}

fn encode_url_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b':' | b'/' | b'?' | b'&' | b'=' | b'@' | b'+' | b'!' | b'$' | b'\'' | b'(' | b')' | b'*' | b',' | b';') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode_chunked(mut data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(pos) = data.windows(2).position(|w| w == b"\r\n") else { break };
        let size_str = std::str::from_utf8(&data[..pos]).map_err(|e| e.to_string())?;
        let size_hex = size_str.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_hex, 16).map_err(|e| format!("Bad chunk size `{size_hex}`: {e}"))?;
        data = &data[pos + 2..];
        if size == 0 {
            break;
        }
        if data.len() < size {
            return Err("Truncated chunked HTTP response".into());
        }
        out.extend_from_slice(&data[..size]);
        data = &data[size..];
        if data.starts_with(b"\r\n") {
            data = &data[2..];
        }
    }
    Ok(out)
}

fn fetch_page_targets(port: u16) -> Result<Vec<TabTarget>, String> {
    let list = http_get_json(port, "/json/list")?;
    let arr = list.as_array().ok_or_else(|| "CDP /json/list did not return an array".to_string())?;
    let mut out = Vec::new();
    for item in arr {
        if item.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        let url = item.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        if url.starts_with("devtools://") || url.starts_with("chrome-extension://") {
            continue;
        }
        let Some(id) = item.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
        let Some(ws_url) = item.get("webSocketDebuggerUrl").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        if validate_loopback_ws_url(&ws_url).is_err() {
            continue;
        }
        let title = item.get("title").and_then(Value::as_str).unwrap_or("").to_string();
        out.push(TabTarget { id, title, url, ws_url });
    }
    Ok(out)
}

// ---- Running Chromium PID discovery & binary lookup --------------------------------------

/// Parse one `ps -axo pid=,command=` line into a `BrowserProcess` if it is a main Chromium-family browser.
pub fn parse_ps_line(line: &str) -> Option<BrowserProcess> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let pid: u32 = parts.next()?.trim().parse().ok()?;
    let cmd = parts.next()?.trim();
    // Skip renderer, GPU, utility, and crashpad helper child processes.
    if cmd.contains("--type=") || cmd.contains("Helper") || cmd.contains("crashpad") {
        return None;
    }
    let lower = cmd.to_ascii_lowercase();
    let name = if lower.contains("google chrome") || lower.contains("google-chrome") {
        "Google Chrome"
    } else if lower.contains("brave browser") || lower.contains("brave-browser") {
        "Brave Browser"
    } else if lower.contains("microsoft edge") || lower.contains("msedge") {
        "Microsoft Edge"
    } else if lower.contains("vivaldi") {
        "Vivaldi"
    } else if lower.contains("arc.app") {
        "Arc"
    } else if lower.contains("chromium") {
        "Chromium"
    } else {
        return None;
    };

    let debug_port = cmd.split_whitespace().find_map(|tok| {
        tok.strip_prefix("--remote-debugging-port=")
            .and_then(|v| v.parse::<u16>().ok())
            .filter(|&p| p > 0)
    });

    Some(BrowserProcess {
        pid,
        name: name.into(),
        debug_port,
    })
}

/// Scan running Chromium-family browser processes by PID.
pub fn scan_chromium_processes() -> Vec<BrowserProcess> {
    #[cfg(unix)]
    {
        let Ok(out) = Command::new("ps").args(["-axo", "pid=,command="]).output() else {
            return Vec::new();
        };
        if !out.status.success() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().filter_map(parse_ps_line).collect()
    }
    #[cfg(not(unix))]
    {
        Vec::new()
    }
}

/// Locate a Chromium-family binary from `COQUI_CHROMIUM_PATH`, `PATH`, or standard OS install directories.
pub fn find_chromium() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("COQUI_CHROMIUM_PATH") {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mac_candidates = [
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Vivaldi.app/Contents/MacOS/Vivaldi",
        ];
        for c in mac_candidates {
            let p = PathBuf::from(c);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for name in ["chromium", "chromium-browser", "google-chrome", "google-chrome-stable", "brave-browser"] {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

// ---- Tauri IPC Commands ------------------------------------------------------------------

#[tauri::command(async)]
pub fn chromium_status() -> ChromiumStatus {
    manager().status()
}

#[tauri::command(async)]
pub fn chromium_connect(port: Option<u16>) -> Result<ChromiumStatus, String> {
    manager().connect(port)
}

#[tauri::command(async)]
pub fn chromium_disconnect() -> ChromiumStatus {
    manager().disconnect()
}

#[tauri::command(async)]
pub fn chromium_launch(port: Option<u16>) -> Result<ChromiumStatus, String> {
    manager().launch_or_reuse(port)
}

#[tauri::command(async)]
pub fn chromium_refresh_tabs() -> Result<ChromiumStatus, String> {
    manager().refresh_tabs()
}

#[tauri::command(async)]
pub fn chromium_select_tab(target_id: String) -> Result<ChromiumStatus, String> {
    manager().select_tab(&target_id)
}

#[tauri::command(async)]
pub fn chromium_list_images() -> Result<Vec<PageImage>, String> {
    extract::image_list(&manager())
}

#[tauri::command(async)]
pub fn chromium_inspect_meta() -> Result<PageMeta, String> {
    let mgr = manager();
    let meta = extract::inspect_meta(&mgr)?;
    mgr.set_page_meta(meta.clone());
    Ok(meta)
}

#[tauri::command(async)]
pub fn chromium_view_rana() -> Result<ChromiumViewOut, String> {
    let mgr = manager();
    let site = extract::read_site_parts_opts(&mgr, extract::ReadMode::Article, true)?;
    // Refresh metadata & masked cookies in the background of the tab view so the sidebar stays fresh.
    if let Ok(meta) = extract::inspect_meta(&mgr) {
        mgr.set_page_meta(meta);
    }
    let parsed = crate::markup::parse_full(&site.rana);
    let html = crate::node::to_html(&parsed.tree);
    Ok(ChromiumViewOut {
        kind: "rana".into(),
        title: site.title,
        url: site.url,
        html,
        source: site.rana,
        call: Some("@(chromium:read-site)".into()),
    })
}

#[tauri::command(async)]
pub fn chromium_view_ast() -> Result<ChromiumViewOut, String> {
    let mgr = manager();
    let (title, url, ast) = extract::read_site_ast(&mgr, extract::ReadMode::Article)?;
    let source = crate::htmlview::format_sexpr_pretty(&ast);
    Ok(ChromiumViewOut {
        kind: "scheme".into(),
        title,
        url,
        html: String::new(),
        source,
        call: Some("(chromium:ast)".into()),
    })
}

#[tauri::command(async)]
pub fn chromium_view_links() -> Result<ChromiumViewOut, String> {
    let mgr = manager();
    let target = mgr.ensure_attached()?;
    let list = extract::links(&mgr, None, None)?;
    let source = extract::format_links_scheme(&list);
    Ok(ChromiumViewOut {
        kind: "scheme".into(),
        title: format!("Links — {}", target.title),
        url: target.url,
        html: String::new(),
        source,
        call: Some("@(chromium:links)".into()),
    })
}

#[tauri::command(async)]
pub fn chromium_view_images() -> Result<ChromiumViewOut, String> {
    let mgr = manager();
    let target = mgr.ensure_attached()?;
    let list = extract::image_list(&mgr)?;
    let source = extract::format_images_scheme(&list);
    Ok(ChromiumViewOut {
        kind: "scheme".into(),
        title: format!("Images — {}", target.title),
        url: target.url,
        html: String::new(),
        source,
        call: Some("@(chromium:image-list)".into()),
    })
}

/// Build a `(chromium:select-elements ...)` Scheme expression from sidebar form parameters.
pub fn build_select_elements_expr(
    selector: &str,
    as_mode: Option<&str>,
    limit: Option<u32>,
    where_expr: Option<&str>,
) -> Result<String, String> {
    let sel = selector.trim();
    if sel.is_empty() {
        return Err("Enter a CSS selector (e.g. .body)".into());
    }
    let escaped = sel.replace('\\', "\\\\").replace('"', "\\\"");
    let mut expr = format!("(chromium:select-elements \"{escaped}\"");
    if let Some(mode) = as_mode.map(str::trim).filter(|m| !m.is_empty() && *m != "html") {
        if !matches!(mode, "sexpr" | "ast" | "text") {
            return Err(format!("Unsupported :as mode `{mode}` (use html, sexpr, or text)"));
        }
        expr.push_str(&format!(" :as '{mode}"));
    }
    if let Some(w) = where_expr.map(str::trim).filter(|w| !w.is_empty()) {
        expr.push_str(&format!(" :where {w}"));
    }
    if let Some(lim) = limit {
        expr.push_str(&format!(" :limit {lim}"));
    }
    expr.push(')');
    Ok(expr)
}

#[tauri::command(async)]
pub fn chromium_run_select_elements(
    selector: String,
    as_mode: Option<String>,
    limit: Option<u32>,
    where_expr: Option<String>,
) -> Result<ChromiumViewOut, String> {
    let mgr = manager();
    let status = mgr.cached_status();
    if !status.connected || status.targets.is_empty() {
        return Err("Connect to Chromium with at least one open tab first".into());
    }
    // Ensure we are attached to the active tab (defaulting to tab 1 if none explicitly chosen).
    let target = mgr.ensure_attached()?;
    let call_expr = build_select_elements_expr(
        &selector,
        as_mode.as_deref(),
        limit,
        where_expr.as_deref(),
    )?;
    let source = match crate::script::eval_acting(&call_expr, &crate::markup::NoVault, None)? {
        crate::script::Shown::Text(t) => t,
        crate::script::Shown::Page(node) => crate::node::to_html(&node),
    };
    Ok(ChromiumViewOut {
        kind: "scheme".into(),
        title: format!("select-elements — {}", target.title),
        url: target.url,
        html: String::new(),
        source,
        call: Some(call_expr),
    })
}

#[tauri::command(async)]
pub fn chromium_clip_note(state: State<'_, crate::vault::AppState>) -> Result<crate::note::NoteOut, String> {
    let mgr = manager();
    let clipped = extract::read_site_parts(&mgr, extract::ReadMode::Article)?;
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "No vault is open".to_string())?;
    let title = if clipped.title.trim().is_empty() {
        "Clipped Page".to_string()
    } else {
        clipped.title.trim().to_string()
    };
    let id = uuid::Uuid::new_v4().to_string();
    let note = crate::note::NoteIn {
        id: id.clone(),
        title,
        content: clipped.rana,
        content_type: crate::content_type::NOTE.to_string(),
        tags: vec!["web-clip".to_string()],
        fields: vec![crate::note::FieldIn {
            name: crate::import::CAPTURED_PAGE_URL.to_string(),
            text: clipped.url,
        }],
    };
    crate::note::write_note(&session.conn, &note)?;
    crate::note::load_note(&session.conn, &id)?.ok_or_else(|| "Clipped note is gone".to_string())
}
