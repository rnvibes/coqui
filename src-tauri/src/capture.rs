//! Quick capture is a reusable floating webview over the existing note editor. It is opened from anywhere by ⌥C, a
//! hotkey registered with the system (so no other app sees it, and no permission is asked), or by double-tapping Option.
//! The double-Option listener observes only modifier transitions and whether a key intervened; it never reads or stores
//! typed characters.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

#[derive(Default)]
pub struct CaptureState {
    /// Double-tap Option, from any app.
    pub enabled: AtomicBool,
    pub listening: AtomicBool,
    starting: AtomicBool,
    previous: AtomicI32,
    /// ⌥C, from any app: whether it is wanted, and why it could not be had.
    hotkey: AtomicBool,
    hotkey_error: Mutex<Option<String>>,
}

impl CaptureState {
    /// Whether a shortcut can open capture with no window shown, so closing the main window keeps Coqui running.
    pub fn keeps_running(&self) -> bool { self.enabled.load(Ordering::SeqCst) || self.hotkey.load(Ordering::SeqCst) }
}

#[derive(serde::Serialize)]
pub struct Status {
    enabled: bool,
    listening: bool,
    permission: bool,
    supported: bool,
    hotkey: bool,
    hotkey_error: Option<String>,
}

/// What is kept in quick-capture.json. It once held only whether double-Option was on.
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
#[serde(default)]
struct Saved {
    option: bool,
    hotkey: bool,
}

impl Default for Saved {
    fn default() -> Self { Saved { option: false, hotkey: true } }
}

impl Saved {
    fn read(text: &str) -> Saved {
        match serde_json::from_str::<serde_json::Value>(text) {
            Ok(serde_json::Value::Bool(option)) => Saved { option, ..Saved::default() },
            Ok(value) => serde_json::from_value(value).unwrap_or_default(),
            Err(_) => Saved::default(),
        }
    }
}

fn settings_path<R: Runtime>(app: &AppHandle<R>) -> Result<std::path::PathBuf, String> {
    let path = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    Ok(path.join("quick-capture.json"))
}

fn save<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let state = app.state::<CaptureState>();
    let saved = Saved { option: state.enabled.load(Ordering::SeqCst), hotkey: state.hotkey.load(Ordering::SeqCst) };
    std::fs::write(settings_path(app)?, serde_json::to_string(&saved).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// ⌥C: Option and the key where C is on a US keyboard.
pub fn hotkey() -> Shortcut { Shortcut::new(Some(Modifiers::ALT), Code::KeyC) }

/// Take ⌥C from the system, or give it back. What went wrong is kept for the settings dialog.
fn set_hotkey<R: Runtime>(app: &AppHandle<R>, on: bool) {
    let state = app.state::<CaptureState>();
    state.hotkey.store(on, Ordering::SeqCst);
    let shortcuts = app.global_shortcut();
    let held = shortcuts.is_registered(hotkey());
    let result = match (on, held) {
        (true, false) => shortcuts.register(hotkey()).map_err(|e| format!("⌥C could not be taken: {e}. Another app may have it.")),
        (false, true) => shortcuts.unregister(hotkey()).map_err(|e| e.to_string()),
        _ => Ok(()),
    };
    *state.hotkey_error.lock().unwrap_or_else(|e| e.into_inner()) = result.err();
}

/// ⌥C was pressed. From anywhere it opens capture; pressed again in capture, it puts the draft away and goes to Coqui.
pub fn hotkey_pressed<R: Runtime>(app: &AppHandle<R>) {
    let in_capture = app.get_webview_window("capture").is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
    if !in_capture { let _ = open(app); return; }
    app.state::<CaptureState>().previous.store(0, Ordering::SeqCst); // Coqui comes to the front, not the app before it
    let _ = hide(app);
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.show();
        let _ = main.set_focus();
    }
}

#[derive(Default)]
struct OptionGesture {
    down: Option<std::time::Instant>,
    released: Option<std::time::Instant>,
    key: Option<u16>,
}

impl OptionGesture {
    fn cancel(&mut self) { *self = Self::default(); }
    fn press(&mut self, key: u16, at: std::time::Instant) {
        if self.down.is_some() { self.cancel(); return; }
        if self.released.is_some_and(|t| at.duration_since(t).as_millis() > 300) { self.released = None; }
        self.down = Some(at);
        self.key = Some(key);
    }
    fn release(&mut self, key: u16, at: std::time::Instant) -> bool {
        let Some(down) = self.down.take() else { self.cancel(); return false };
        if self.key.take() != Some(key) || at.duration_since(down).as_millis() > 300 { self.cancel(); return false; }
        if self.released.take().is_some() { self.cancel(); return true; }
        self.released = Some(at);
        false
    }
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    let saved = app.path().app_config_dir().ok().and_then(|p| std::fs::read_to_string(p.join("quick-capture.json")).ok())
        .map(|s| Saved::read(&s)).unwrap_or_default();
    app.state::<CaptureState>().enabled.store(saved.option && cfg!(target_os = "macos"), Ordering::SeqCst);
    if saved.option { start_listener(app); }
    set_hotkey(app, saved.hotkey);
}

#[tauri::command]
pub fn capture_status<R: Runtime>(_app: AppHandle<R>, state: State<CaptureState>) -> Status {
    Status {
        enabled: state.enabled.load(Ordering::SeqCst),
        listening: state.listening.load(Ordering::SeqCst),
        permission: permission(false),
        supported: cfg!(target_os = "macos"),
        hotkey: state.hotkey.load(Ordering::SeqCst),
        hotkey_error: state.hotkey_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}

#[tauri::command]
pub fn capture_shortcut<R: Runtime>(app: AppHandle<R>, state: State<CaptureState>, enabled: bool) -> Result<Status, String> {
    if !cfg!(target_os = "macos") { return Err("double-Option capture is available on macOS".into()); }
    state.enabled.store(enabled, Ordering::SeqCst);
    save(&app)?;
    if enabled { permission(true); start_listener(&app); }
    Ok(capture_status(app.clone(), app.state::<CaptureState>()))
}

/// Turn ⌥C on or off.
#[tauri::command]
pub fn capture_hotkey<R: Runtime>(app: AppHandle<R>, enabled: bool) -> Result<Status, String> {
    set_hotkey(&app, enabled);
    save(&app)?;
    Ok(capture_status(app.clone(), app.state::<CaptureState>()))
}

#[cfg(target_os = "macos")]
fn permission(request: bool) -> bool { unsafe { if request { mac::CGRequestListenEventAccess() } else { mac::CGPreflightListenEventAccess() } } }
#[cfg(not(target_os = "macos"))]
fn permission(_: bool) -> bool { false }

#[cfg(target_os = "macos")]
fn start_listener<R: Runtime>(app: &AppHandle<R>) { mac::listen(app.clone()); }
#[cfg(not(target_os = "macos"))]
fn start_listener<R: Runtime>(_: &AppHandle<R>) {}

#[tauri::command]
pub fn capture_open<R: Runtime>(app: AppHandle<R>) -> Result<(), String> { open(&app) }

pub fn open<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let pid = mac::frontmost();
        let already_visible = app.get_webview_window("capture").is_some_and(|w| w.is_visible().unwrap_or(false));
        if pid != std::process::id() as i32 || !already_visible {
            app.state::<CaptureState>().previous.store(if pid == std::process::id() as i32 { 0 } else { pid }, Ordering::SeqCst);
        }
    }
    let window = match app.get_webview_window("capture") {
        Some(w) => w,
        None => {
            let w = tauri::WebviewWindowBuilder::new(app, "capture", tauri::WebviewUrl::App("index.html?capture=1".into()))
                .title("Quick Capture — Coqui").inner_size(620., 400.).min_inner_size(420., 260.)
                .visible(false).decorations(false).always_on_top(true).skip_taskbar(true).accept_first_mouse(true).build().map_err(|e| e.to_string())?;
            let handle = app.clone();
            w.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event { api.prevent_close(); let _ = hide(&handle); }
            });
            w
        }
    };
    #[cfg(target_os = "macos")]
    mac::configure(&window);
    // Pick the pointer's display; do not move an already visible draft away from the user.
    if !window.is_visible().unwrap_or(false) {
        if let Ok(point) = window.cursor_position() {
            if let Ok(Some(monitor)) = window.monitor_from_point(point.x, point.y) {
                let scale = monitor.scale_factor();
                let work = monitor.work_area();
                let x = work.position.x as f64 + (work.size.width as f64 - 620. * scale) / 2.;
                let y = work.position.y as f64 + work.size.height as f64 * 0.20;
                let _ = window.set_position(tauri::PhysicalPosition::new(x.max(work.position.x as f64), y));
            }
        }
    }
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    let _ = window.emit("capture:focus", ());
    Ok(())
}

#[tauri::command]
pub fn capture_hide<R: Runtime>(app: AppHandle<R>) -> Result<(), String> { hide(&app) }

fn hide<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("capture") {
        let owned = window.is_focused().unwrap_or(false);
        window.hide().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        if owned {
            let pid = app.state::<CaptureState>().previous.swap(0, Ordering::SeqCst);
            if pid > 0 { mac::activate(pid); }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use std::ffi::{c_char, c_void};
    type Ptr = *mut c_void;
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn CGPreflightListenEventAccess() -> bool;
        pub fn CGRequestListenEventAccess() -> bool;
        fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, callback: unsafe extern "C" fn(Ptr, u32, Ptr, Ptr) -> Ptr, info: Ptr) -> Ptr;
        fn CGEventGetFlags(event: Ptr) -> u64;
        fn CGEventGetIntegerValueField(event: Ptr, field: u32) -> i64;
        fn CGEventTapEnable(tap: Ptr, enable: bool);
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFMachPortCreateRunLoopSource(allocator: Ptr, port: Ptr, order: isize) -> Ptr;
        fn CFRunLoopGetCurrent() -> Ptr;
        fn CFRunLoopAddSource(run_loop: Ptr, source: Ptr, mode: Ptr);
        fn CFRunLoopRemoveSource(run_loop: Ptr, source: Ptr, mode: Ptr);
        fn CFRunLoopRunInMode(mode: Ptr, seconds: f64, return_after_source: bool) -> i32;
        fn CFRelease(object: Ptr);
        static kCFRunLoopDefaultMode: Ptr;
    }
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Ptr;
        fn sel_registerName(name: *const c_char) -> Ptr;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> Ptr;
        fn objc_autoreleasePoolPop(pool: Ptr);
    }
    unsafe fn get(object: Ptr, name: &'static std::ffi::CStr) -> Ptr {
        let send: unsafe extern "C" fn(Ptr, Ptr) -> Ptr = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        send(object, sel_registerName(name.as_ptr()))
    }
    pub fn frontmost() -> i32 { unsafe {
        let pool = objc_autoreleasePoolPush();
        let workspace = get(objc_getClass(c"NSWorkspace".as_ptr()), c"sharedWorkspace");
        let running = get(workspace, c"frontmostApplication");
        let send: unsafe extern "C" fn(Ptr, Ptr) -> i32 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let pid = if running.is_null() { 0 } else { send(running, sel_registerName(c"processIdentifier".as_ptr())) };
        objc_autoreleasePoolPop(pool);
        pid
    } }
    pub fn activate(pid: i32) { unsafe {
        let pool = objc_autoreleasePoolPush();
        let find: unsafe extern "C" fn(Ptr, Ptr, i32) -> Ptr = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let running = find(objc_getClass(c"NSRunningApplication".as_ptr()), sel_registerName(c"runningApplicationWithProcessIdentifier:".as_ptr()), pid);
        if !running.is_null() {
            let activate: unsafe extern "C" fn(Ptr, Ptr, usize) -> bool = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            activate(running, sel_registerName(c"activateWithOptions:".as_ptr()), 2);
        }
        objc_autoreleasePoolPop(pool);
    } }
    pub fn configure<R: Runtime>(window: &tauri::WebviewWindow<R>) { unsafe {
        if let Ok(native) = window.ns_window() {
            let send: unsafe extern "C" fn(Ptr, Ptr, usize) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            send(native, sel_registerName(c"setCollectionBehavior:".as_ptr()), (1 << 1) | (1 << 8)); // moveToActiveSpace, fullScreenAuxiliary
            let flag: unsafe extern "C" fn(Ptr, Ptr, bool) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            flag(native, sel_registerName(c"setOpaque:".as_ptr()), false);
            flag(native, sel_registerName(c"setHasShadow:".as_ptr()), true);
            let color = get(objc_getClass(c"NSColor".as_ptr()), c"clearColor");
            let object: unsafe extern "C" fn(Ptr, Ptr, Ptr) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
            object(native, sel_registerName(c"setBackgroundColor:".as_ptr()), color);
            let content = get(native, c"contentView");
            flag(content, sel_registerName(c"setWantsLayer:".as_ptr()), true);
            let layer = get(content, c"layer");
            if !layer.is_null() {
                let number: unsafe extern "C" fn(Ptr, Ptr, f64) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
                number(layer, sel_registerName(c"setCornerRadius:".as_ptr()), 14.);
                flag(layer, sel_registerName(c"setMasksToBounds:".as_ptr()), true);
            }
        }
    } }
    struct Listener<R: Runtime> { app: AppHandle<R>, gesture: OptionGesture, tap: Ptr }
    unsafe extern "C" fn event<R: Runtime>(_: Ptr, kind: u32, event: Ptr, user: Ptr) -> Ptr {
        let listener = &mut *(user as *mut Listener<R>);
        if !listener.app.state::<CaptureState>().enabled.load(Ordering::SeqCst) { listener.gesture.cancel(); return event; }
        if kind == 0xffff_fffe || kind == 0xffff_ffff { listener.gesture.cancel(); CGEventTapEnable(listener.tap, true); return event; }
        if kind != 12 { listener.gesture.cancel(); return event; }
        let key = CGEventGetIntegerValueField(event, 9) as u16;
        let flags = CGEventGetFlags(event);
        if !matches!(key, 58 | 61) || flags & ((1 << 17) | (1 << 18) | (1 << 20) | (1 << 23)) != 0 { listener.gesture.cancel(); return event; }
        let now = std::time::Instant::now();
        if flags & (1 << 19) != 0 { listener.gesture.press(key, now); }
        else if listener.gesture.release(key, now) && frontmost() != std::process::id() as i32 {
            let app = listener.app.clone();
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || { let _ = super::open(&handle); });
        }
        event
    }
    pub fn listen<R: Runtime>(app: AppHandle<R>) {
        let state = app.state::<CaptureState>();
        if !super::permission(false) || state.starting.swap(true, Ordering::SeqCst) { return; }
        std::thread::spawn(move || unsafe {
            let mut listener = Box::new(Listener { app: app.clone(), gesture: OptionGesture::default(), tap: std::ptr::null_mut() });
            let ptr = &mut *listener as *mut Listener<R> as Ptr;
            // Session event tap, passive; ordinary key events only cancel the gesture.
            let tap = CGEventTapCreate(1, 0, 1, (1 << 10) | (1 << 11) | (1 << 12), event::<R>, ptr);
            if !tap.is_null() {
                listener.tap = tap;
                let source = CFMachPortCreateRunLoopSource(std::ptr::null_mut(), tap, 0);
                if !source.is_null() {
                    CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
                    app.state::<CaptureState>().listening.store(true, Ordering::SeqCst);
                    while app.state::<CaptureState>().enabled.load(Ordering::SeqCst) {
                        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.5, false);
                    }
                    app.state::<CaptureState>().listening.store(false, Ordering::SeqCst);
                    CFRunLoopRemoveSource(CFRunLoopGetCurrent(), source, kCFRunLoopDefaultMode);
                    CFRelease(source);
                }
                CGEventTapEnable(tap, false);
                CFRelease(tap);
            }
            app.state::<CaptureState>().starting.store(false, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn saved_settings_read_the_old_form_and_have_the_hotkey_on_by_default() {
        assert_eq!(Saved::read("true"), Saved { option: true, hotkey: true });
        assert_eq!(Saved::read("false"), Saved { option: false, hotkey: true });
        assert_eq!(Saved::read(r#"{"option":false,"hotkey":false}"#), Saved { option: false, hotkey: false });
        assert_eq!(Saved::read(r#"{"option":true}"#), Saved { option: true, hotkey: true });
        assert_eq!(Saved::read("not json"), Saved::default());
    }
    #[test]
    fn two_complete_short_option_taps_trigger_once() {
        let t = Instant::now();
        let mut g = OptionGesture::default();
        g.press(58, t);
        assert!(!g.release(58, t + Duration::from_millis(50)));
        g.press(61, t + Duration::from_millis(150));
        assert!(g.release(61, t + Duration::from_millis(200)));
        assert!(!g.release(61, t + Duration::from_millis(210)));
    }
    #[test]
    fn holds_chords_and_intervening_keys_cancel() {
        let t = Instant::now();
        let mut g = OptionGesture::default();
        g.press(58, t);
        assert!(!g.release(58, t + Duration::from_millis(400)));
        g.press(58, t + Duration::from_millis(410));
        assert!(!g.release(58, t + Duration::from_millis(450)));
        g.cancel();
        g.press(58, t + Duration::from_millis(500));
        assert!(!g.release(58, t + Duration::from_millis(550)));
        g.press(58, t + Duration::from_millis(600));
        g.press(61, t + Duration::from_millis(610));
        assert!(!g.release(61, t + Duration::from_millis(620)));
    }
}
