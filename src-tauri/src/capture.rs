//! Quick capture is a reusable floating webview over the existing note editor. The native listener observes only
//! modifier transitions and whether a key intervened; it never reads or stores typed characters.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use tauri::{AppHandle, Emitter, Manager, Runtime, State};

#[derive(Default)]
pub struct CaptureState {
    pub enabled: AtomicBool,
    pub listening: AtomicBool,
    starting: AtomicBool,
    previous: AtomicI32,
}

#[derive(serde::Serialize)]
pub struct Status {
    enabled: bool,
    listening: bool,
    permission: bool,
    supported: bool,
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
    let enabled = app.path().app_config_dir().ok().and_then(|p| std::fs::read_to_string(p.join("quick-capture.json")).ok())
        .and_then(|s| serde_json::from_str::<bool>(&s).ok()).unwrap_or(false);
    app.state::<CaptureState>().enabled.store(enabled, Ordering::SeqCst);
    if enabled { start_listener(app); }
}

#[tauri::command]
pub fn capture_status<R: Runtime>(_app: AppHandle<R>, state: State<CaptureState>) -> Status {
    Status { enabled: state.enabled.load(Ordering::SeqCst), listening: state.listening.load(Ordering::SeqCst), permission: permission(false), supported: cfg!(target_os = "macos") }
}

#[tauri::command]
pub fn capture_shortcut<R: Runtime>(app: AppHandle<R>, state: State<CaptureState>, enabled: bool) -> Result<Status, String> {
    if !cfg!(target_os = "macos") { return Err("double-Option capture is available on macOS".into()); }
    let path = app.path().app_config_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    std::fs::write(path.join("quick-capture.json"), enabled.to_string()).map_err(|e| e.to_string())?;
    state.enabled.store(enabled, Ordering::SeqCst);
    if enabled { permission(true); start_listener(&app); }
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
