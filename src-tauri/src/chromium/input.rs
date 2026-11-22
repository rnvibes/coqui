//! Synthesized pointer motion, clicking, and smooth wheel scrolling over CDP `Input.dispatchMouseEvent`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::CdpManager;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl Interpolation {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().trim_start_matches(':').trim_start_matches("#:").to_ascii_lowercase().as_str() {
            "linear" => Ok(Self::Linear),
            "ease-in" | "easein" => Ok(Self::EaseIn),
            "ease-out" | "easeout" => Ok(Self::EaseOut),
            "ease-in-out" | "easeinout" | "" => Ok(Self::EaseInOut),
            other => Err(format!("unknown :interpolation `{other}` (use :linear, :ease-in, :ease-out, or :ease-in-out)")),
        }
    }

    pub fn eval(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EaseIn => t * t,
            Self::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
            Self::EaseInOut => t * t * (3.0 - 2.0 * t),
        }
    }
}

/// Parameters controlling simulated pointer motion and wheel scrolling inside `(chromium:with-mouse-motion ...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionConfig {
    pub interpolation: Interpolation,
    pub duration_ms: u64,
    pub steps: u32,
    pub random_noise: bool,
    pub noise_px: f64,
    pub arc_px: f64,
    pub dwell_ms: u64,
    pub waypoint_offsets: Vec<(f64, f64)>,
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            interpolation: Interpolation::EaseInOut,
            duration_ms: 350,
            steps: 24,
            random_noise: false,
            noise_px: 2.5,
            arc_px: 0.0,
            dwell_ms: 65,
            waypoint_offsets: Vec::new(),
        }
    }
}

/// Fast deterministic xorshift64 PRNG for repeatable unit tests and lightweight micro-jitter.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9e3779b97f4a7c15 } else { seed })
    }
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    /// Uniform in `[-1.0, 1.0]`.
    fn next_signed(&mut self) -> f64 {
        let u = (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64);
        u * 2.0 - 1.0
    }
}

fn time_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
}

/// Evaluate a piecewise-linear path through `pts` at normalized progress `u ∈ [0, 1]`.
fn sample_polyline(pts: &[(f64, f64)], u: f64) -> (f64, f64) {
    if pts.is_empty() {
        return (0.0, 0.0);
    }
    if pts.len() == 1 || u <= 0.0 {
        return pts[0];
    }
    if u >= 1.0 {
        return *pts.last().unwrap();
    }
    let mut seg_lens = Vec::with_capacity(pts.len() - 1);
    let mut total = 0.0;
    for w in pts.windows(2) {
        let len = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        seg_lens.push(len);
        total += len;
    }
    if total <= 1e-6 {
        return *pts.last().unwrap();
    }
    let target_dist = u * total;
    let mut acc = 0.0;
    for (i, &len) in seg_lens.iter().enumerate() {
        if acc + len >= target_dist || i + 1 == seg_lens.len() {
            let local = if len <= 1e-6 { 1.0 } else { (target_dist - acc) / len };
            let a = pts[i];
            let b = pts[i + 1];
            return (a.0 + (b.0 - a.0) * local, a.1 + (b.1 - a.1) * local);
        }
        acc += len;
    }
    *pts.last().unwrap()
}

/// Plan the pointer coordinates from `start` to `target` using easing, optional `:waypoint-offsets`,
/// lateral `:arc-px`, and endpoint-tapered `:random-noise`.
pub fn plan_mouse_path(start: (f64, f64), target: (f64, f64), cfg: &MotionConfig, seed: u64) -> Vec<(f64, f64)> {
    let steps = cfg.steps.clamp(1, 200) as usize;
    let mut control = Vec::with_capacity(2 + cfg.waypoint_offsets.len());
    control.push(start);
    for &(dx, dy) in &cfg.waypoint_offsets {
        control.push((start.0 + dx, start.1 + dy));
    }
    control.push(target);

    // Unit perpendicular vector for optional natural wrist arc.
    let dx = target.0 - start.0;
    let dy = target.1 - start.1;
    let dist = dx.hypot(dy);
    let (px, py) = if dist > 1e-6 { (-dy / dist, dx / dist) } else { (0.0, 0.0) };

    let mut rng = Rng::new(seed);
    let mut out = Vec::with_capacity(steps);
    for i in 1..=steps {
        let raw_t = i as f64 / steps as f64;
        let u = cfg.interpolation.eval(raw_t);
        let (mut x, mut y) = sample_polyline(&control, u);
        let envelope = (std::f64::consts::PI * u).sin(); // 0 at start & end, 1 at midpoint
        if cfg.arc_px.abs() > 1e-6 {
            x += px * cfg.arc_px * envelope;
            y += py * cfg.arc_px * envelope;
        }
        if cfg.random_noise && i < steps && cfg.noise_px > 0.0 {
            x += rng.next_signed() * cfg.noise_px * envelope;
            y += rng.next_signed() * cfg.noise_px * envelope;
        }
        out.push((x.max(0.0), y.max(0.0)));
    }
    // Guarantee the final point lands squarely on `target`.
    if let Some(last) = out.last_mut() {
        *last = (target.0.max(0.0), target.1.max(0.0));
    }
    out
}

/// Move the browser's synthetic pointer to `(tx, ty)`, using the active `MotionConfig` if inside
/// `(chromium:with-mouse-motion ...)`.
pub fn move_pointer(mgr: &CdpManager, tx: f64, ty: f64) -> Result<(), String> {
    let start = mgr.pointer_pos();
    if let Some(cfg) = mgr.current_motion() {
        let path = plan_mouse_path(start, (tx, ty), &cfg, time_seed());
        let step_ms = if cfg.duration_ms == 0 || path.is_empty() {
            0
        } else {
            (cfg.duration_ms.min(5000)) / (path.len() as u64)
        };
        for (x, y) in path {
            mgr.cdp_call(
                "Input.dispatchMouseEvent",
                json!({ "type": "mouseMoved", "x": x, "y": y }),
            )?;
            if step_ms > 0 {
                std::thread::sleep(Duration::from_millis(step_ms));
            }
        }
    } else {
        mgr.cdp_call(
            "Input.dispatchMouseEvent",
            json!({ "type": "mouseMoved", "x": tx, "y": ty }),
        )?;
    }
    mgr.set_pointer_pos(tx, ty);
    Ok(())
}

/// Click a link or element on the active tab by `href`, `text`, or CSS `selector`.
/// Scrolls the element into view if needed, moves the pointer (eased if inside `with-mouse-motion`),
/// and dispatches trusted `mousePressed` + `mouseReleased` events.
pub fn click_link(
    mgr: &CdpManager,
    href: Option<&str>,
    text: Option<&str>,
    selector: Option<&str>,
) -> Result<String, String> {
    let _ = mgr.ensure_attached()?;
    // Chromium throttles/suspends the compositor on background tabs, causing
    // Input.dispatchMouseEvent to hang until the tab is brought to the front.
    let _ = mgr.cdp_call("Page.bringToFront", json!({}));
    let href_json = serde_json::to_string(&href).map_err(|e| e.to_string())?;
    let text_json = serde_json::to_string(&text).map_err(|e| e.to_string())?;
    let sel_json = serde_json::to_string(&selector).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(() => {{
            const wantHref = {href_json};
            const wantText = {text_json};
            const wantSel = {sel_json};
            const base = document.baseURI;
            let el = null;
            if (wantSel) {{
                try {{ el = document.querySelector(wantSel); }}
                catch (e) {{ return {{ error: 'Invalid CSS selector `' + wantSel + '`: ' + String(e) }}; }}
            }} else {{
                const links = Array.from(document.querySelectorAll('a[href]'));
                const norm = (a) => {{
                    try {{ return new URL(a.getAttribute('href'), base).href; }} catch {{ return a.getAttribute('href') || ''; }}
                }};
                const txt = (a) => (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
                if (wantHref && wantText) {{
                    el = links.find(a => norm(a) === wantHref && txt(a) === wantText)
                      || links.find(a => norm(a) === wantHref);
                }} else if (wantHref) {{
                    el = links.find(a => norm(a) === wantHref)
                      || links.find(a => (a.getAttribute('href') || '') === wantHref);
                }} else if (wantText) {{
                    const low = wantText.toLowerCase();
                    el = links.find(a => txt(a).toLowerCase() === low)
                      || links.find(a => txt(a).toLowerCase().includes(low));
                }}
            }}
            if (!el) return {{ error: 'No matching link or element found on the current page' }};
            const r0 = el.getBoundingClientRect();
            if (r0.top < 0 || r0.bottom > window.innerHeight || r0.left < 0 || r0.right > window.innerWidth) {{
                el.scrollIntoView({{ block: 'center', inline: 'center', behavior: 'instant' }});
            }}
            const r = el.getBoundingClientRect();
            if (r.width <= 0 && r.height <= 0) return {{ error: 'Matched element has zero visible size' }};
            return {{
                x: r.left + r.width / 2,
                y: r.top + r.height / 2,
                label: (el.innerText || el.textContent || el.getAttribute('href') || el.tagName).replace(/\s+/g, ' ').trim()
            }};
        }})()"#
    );
    let val = mgr.eval_js(&js)?;
    if let Some(err) = val.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let x = val.get("x").and_then(Value::as_f64).ok_or("element coordinates missing")?;
    let y = val.get("y").and_then(Value::as_f64).ok_or("element coordinates missing")?;
    let label = val.get("label").and_then(Value::as_str).unwrap_or("").to_string();

    move_pointer(mgr, x, y)?;
    let dwell = mgr.current_motion().map(|c| c.dwell_ms.min(500)).unwrap_or(20);
    mgr.cdp_call(
        "Input.dispatchMouseEvent",
        json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }),
    )?;
    if dwell > 0 {
        std::thread::sleep(Duration::from_millis(dwell));
    }
    mgr.cdp_call(
        "Input.dispatchMouseEvent",
        json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }),
    )?;
    Ok(label)
}

/// Scroll the active browser tab by `(dx, dy)` pixels via CDP `Input.dispatchMouseEvent(mouseWheel)`.
/// Inside `(chromium:with-mouse-motion ...)`, distributes deltas across eased wheel ticks.
pub fn scroll_window(mgr: &CdpManager, dx: f64, dy: f64) -> Result<(), String> {
    let _ = mgr.ensure_attached()?;
    // Wake the tab's compositor so Input.dispatchMouseEvent(mouseWheel) does not hang on a background tab.
    let _ = mgr.cdp_call("Page.bringToFront", json!({}));
    let (mut x, mut y) = mgr.pointer_pos();
    if x <= 0.0 && y <= 0.0 {
        // Place wheel origin at viewport center so scrolling hits the document body.
        let vp = mgr
            .eval_js("({ w: window.innerWidth || 800, h: window.innerHeight || 600 })")
            .unwrap_or(Value::Null);
        x = vp.get("w").and_then(Value::as_f64).unwrap_or(800.0) / 2.0;
        y = vp.get("h").and_then(Value::as_f64).unwrap_or(600.0) / 2.0;
        mgr.set_pointer_pos(x, y);
    }

    if let Some(cfg) = mgr.current_motion() {
        let steps = cfg.steps.clamp(1, 60) as usize;
        let step_ms = if cfg.duration_ms == 0 {
            0
        } else {
            (cfg.duration_ms.min(5000)) / (steps as u64)
        };
        let mut prev_u = 0.0;
        for i in 1..=steps {
            let u = cfg.interpolation.eval(i as f64 / steps as f64);
            let du = u - prev_u;
            prev_u = u;
            mgr.cdp_call(
                "Input.dispatchMouseEvent",
                json!({
                    "type": "mouseWheel",
                    "x": x,
                    "y": y,
                    "deltaX": dx * du,
                    "deltaY": dy * du
                }),
            )?;
            if step_ms > 0 {
                std::thread::sleep(Duration::from_millis(step_ms));
            }
        }
    } else {
        mgr.cdp_call(
            "Input.dispatchMouseEvent",
            json!({
                "type": "mouseWheel",
                "x": x,
                "y": y,
                "deltaX": dx,
                "deltaY": dy
            }),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_path_respects_easing_waypoints_and_lands_exact_on_target() {
        let cfg = MotionConfig {
            interpolation: Interpolation::EaseInOut,
            duration_ms: 0,
            steps: 20,
            random_noise: true,
            noise_px: 4.0,
            arc_px: 10.0,
            dwell_ms: 0,
            waypoint_offsets: vec![(-30.0, 40.0), (0.0, 10.0)],
        };
        let path = plan_mouse_path((100.0, 100.0), (400.0, 300.0), &cfg, 42);
        assert_eq!(path.len(), 20);
        assert_eq!(*path.last().unwrap(), (400.0, 300.0), "final point must land squarely on target");
        // Midpoint should deviate from a straight line because of waypoints + arc + noise.
        let mid = path[9];
        assert!((mid.0 - 250.0).abs() > 1.0 || (mid.1 - 200.0).abs() > 1.0);
    }

    #[test]
    fn interpolation_endpoints_and_monotonicity() {
        for interp in [Interpolation::Linear, Interpolation::EaseIn, Interpolation::EaseOut, Interpolation::EaseInOut] {
            assert!((interp.eval(0.0) - 0.0).abs() < 1e-9);
            assert!((interp.eval(1.0) - 1.0).abs() < 1e-9);
            assert!(interp.eval(0.25) < interp.eval(0.75));
        }
    }
}
