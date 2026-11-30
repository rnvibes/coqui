//! Page extraction, Rana conversion, raw element selection, and CDP image import.

use std::collections::HashMap;

use base64::Engine as _;
use percent_encoding::percent_decode_str;
use serde_json::{json, Value};

use super::{CdpManager, PageImage, PageLink};
use crate::markup::Vault;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadMode {
    Article,
    Full,
}

#[derive(Debug, Clone)]
pub struct SiteContent {
    pub title: String,
    pub url: String,
    pub rana: String,
}

/// Extract the active page's HTML via CDP and convert it to Rana using Coqui's existing `htmlview::to_rana`.
pub fn read_site_parts(mgr: &CdpManager, mode: ReadMode) -> Result<SiteContent, String> {
    read_site_parts_opts(mgr, mode, false)
}

fn read_site_raw_html(mgr: &CdpManager, mode: ReadMode, strip_images: bool) -> Result<(String, String, String), String> {
    let article = matches!(mode, ReadMode::Article);
    let drop = match (article, strip_images) {
        (true, true) => r#"script, style, noscript, template, svg, img, picture, figure, nav, footer, aside, [aria-hidden="true"], [hidden]"#,
        (true, false) => r#"script, style, noscript, template, svg, nav, footer, aside, [aria-hidden="true"], [hidden]"#,
        (false, true) => "script, style, noscript, template, svg, img, picture",
        (false, false) => "script, style, noscript, template",
    };
    let drop_json = serde_json::to_string(drop).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(async () => {{
            if (document.readyState !== 'complete') {{
                await new Promise((resolve) => {{
                    const timer = setTimeout(resolve, 4000);
                    const done = () => {{ clearTimeout(timer); resolve(); }};
                    if (document.readyState === 'complete') return done();
                    window.addEventListener('load', done, {{ once: true }});
                }});
            }}
            const articleMode = {article};
            const base = document.baseURI;
            const root = (articleMode && (document.querySelector('article') || document.querySelector('main') || document.querySelector('[role="main"]'))) || document.body || document.documentElement;
            if (!root) return {{ title: document.title || '', url: location.href, html: '' }};
            const clone = root.cloneNode(true);
            clone.querySelectorAll({drop_json}).forEach(el => el.remove());
            clone.querySelectorAll('a[href]').forEach(a => {{
                try {{ a.setAttribute('href', new URL(a.getAttribute('href'), base).href); }} catch {{}}
            }});
            clone.querySelectorAll('img[src]').forEach(img => {{
                try {{ img.setAttribute('src', new URL(img.getAttribute('src'), base).href); }} catch {{}}
            }});
            return {{
                title: document.title || '',
                url: location.href,
                html: clone.innerHTML
            }};
        }})()"#
    );
    let val = mgr.eval_js(&js)?;
    let title = val.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let url = val.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let html = val.get("html").and_then(Value::as_str).unwrap_or("").to_string();
    Ok((title, url, html))
}

pub fn read_site_parts_opts(mgr: &CdpManager, mode: ReadMode, strip_images: bool) -> Result<SiteContent, String> {
    let (title, url, html) = read_site_raw_html(mgr, mode, strip_images)?;
    let converted = crate::htmlview::to_rana(&html, None);
    let mut rana = String::new();
    if !title.is_empty() {
        rana.push_str("# ");
        rana.push_str(&title);
        rana.push_str("\n\n");
    }
    if !url.is_empty() {
        rana.push_str("Source: ");
        rana.push_str(&url);
        rana.push_str("\n\n");
    }
    rana.push_str(converted.content.trim());
    Ok(SiteContent { title, url, rana })
}

/// Extract the active page as a flattened Rana-subset Scheme AST (no scripts, no images).
pub fn read_site_ast(mgr: &CdpManager, mode: ReadMode) -> Result<(String, String, Vec<crate::htmlview::HtmlSexpr>), String> {
    let (title, url, html) = read_site_raw_html(mgr, mode, true)?;
    let ast = crate::htmlview::to_rana_ast(&html);
    Ok((title, url, ast))
}

/// Collect browser version, User-Agent, page stats, and masked cookies via CDP.
pub fn inspect_meta(mgr: &CdpManager) -> Result<super::PageMeta, String> {
    let target = mgr.ensure_attached()?;
    let port = mgr.current_port();
    let ver = super::http_get_json(port, "/json/version").unwrap_or(Value::Null);
    let js_version = ver.get("V8-Version").and_then(Value::as_str).unwrap_or("").to_string();
    let protocol_version = ver.get("Protocol-Version").and_then(Value::as_str).unwrap_or("").to_string();
    let ua_ver = ver.get("User-Agent").and_then(Value::as_str).unwrap_or("").to_string();

    let js = r#"(() => {
        const desc = document.querySelector('meta[name="description"], meta[property="og:description"]');
        return {
            ua: navigator.userAgent || '',
            viewport: (window.innerWidth || 0) + '×' + (window.innerHeight || 0) + ' @' + (window.devicePixelRatio || 1) + 'x',
            lang: navigator.language || '',
            desc: desc ? (desc.getAttribute('content') || '').trim() : '',
            dom: document.querySelectorAll('*').length,
            links: document.querySelectorAll('a[href]').length,
            images: document.querySelectorAll('img').length,
            url: location.href || ''
        };
    })()"#;
    let val = mgr.eval_js(js).unwrap_or(Value::Null);
    let user_agent = val
        .get("ua")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(ua_ver);
    let page_url = val
        .get("url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(&target.url)
        .to_string();

    let mut cookies = Vec::new();
    let cookie_res = if page_url.starts_with("http://") || page_url.starts_with("https://") {
        mgr.cdp_call("Network.getCookies", json!({ "urls": [page_url] }))
    } else {
        mgr.cdp_call("Network.getCookies", json!({}))
    };
    if let Ok(res) = cookie_res {
        if let Some(arr) = res.get("cookies").and_then(Value::as_array) {
            for c in arr {
                let name = c.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let raw_val = c.get("value").and_then(Value::as_str).unwrap_or("");
                cookies.push(super::PageCookie {
                    name,
                    value_preview: super::mask_cookie_value(raw_val),
                    domain: c.get("domain").and_then(Value::as_str).unwrap_or("").to_string(),
                    path: c.get("path").and_then(Value::as_str).unwrap_or("/").to_string(),
                    secure: c.get("secure").and_then(Value::as_bool).unwrap_or(false),
                    http_only: c.get("httpOnly").and_then(Value::as_bool).unwrap_or(false),
                    same_site: c.get("sameSite").and_then(Value::as_str).unwrap_or("").to_string(),
                });
            }
        }
    }

    Ok(super::PageMeta {
        user_agent,
        js_version,
        protocol_version,
        viewport: val.get("viewport").and_then(Value::as_str).unwrap_or("").to_string(),
        language: val.get("lang").and_then(Value::as_str).unwrap_or("").to_string(),
        description: val.get("desc").and_then(Value::as_str).unwrap_or("").to_string(),
        dom_nodes: val.get("dom").and_then(Value::as_u64).unwrap_or(0),
        link_count: val.get("links").and_then(Value::as_u64).unwrap_or(0),
        image_count: val.get("images").and_then(Value::as_u64).unwrap_or(0),
        cookies,
    })
}

fn quote_scm(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn format_links_scheme(links: &[PageLink]) -> String {
    if links.is_empty() {
        return "()".into();
    }
    let mut out = String::from("(");
    for (i, l) in links.iter().enumerate() {
        if i > 0 {
            out.push_str("\n ");
        }
        out.push_str(&format!("(:text {} :href {})", quote_scm(&l.text), quote_scm(&l.href)));
    }
    out.push(')');
    out
}

pub fn format_images_scheme(images: &[PageImage]) -> String {
    if images.is_empty() {
        return "()".into();
    }
    let mut out = String::from("(");
    for (i, img) in images.iter().enumerate() {
        if i > 0 {
            out.push_str("\n ");
        }
        out.push_str(&format!(
            "(:name {} :width {} :height {} :alt {} :url {})",
            quote_scm(&img.name),
            img.width,
            img.height,
            quote_scm(&img.alt),
            quote_scm(&img.url)
        ));
    }
    out.push(')');
    out
}

pub fn read_site(mgr: &CdpManager, mode: ReadMode) -> Result<String, String> {
    Ok(read_site_parts(mgr, mode)?.rana)
}

/// Extract all hyperlinks (`<a href>`) on the active page, optionally scoped to a CSS selector or substring filter.
pub fn links(mgr: &CdpManager, selector: Option<&str>, filter: Option<&str>) -> Result<Vec<PageLink>, String> {
    let sel_json = serde_json::to_string(&selector).map_err(|e| e.to_string())?;
    let js = format!(
        r#"(() => {{
            const sel = {sel_json};
            const scope = sel ? document.querySelector(sel) : document;
            if (sel && !scope) return {{ error: 'No element matches selector: ' + sel }};
            const base = document.baseURI;
            const seen = new Set();
            const out = [];
            for (const a of scope.querySelectorAll('a[href]')) {{
                let href = '';
                try {{ href = new URL(a.getAttribute('href'), base).href; }} catch {{ continue; }}
                if (!href || seen.has(href)) continue;
                seen.add(href);
                const text = (a.innerText || a.textContent || '').replace(/\s+/g, ' ').trim();
                out.push({{ text, href }});
            }}
            return {{ links: out }};
        }})()"#
    );
    let val = mgr.eval_js(&js)?;
    if let Some(err) = val.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let arr = val.get("links").and_then(Value::as_array).cloned().unwrap_or_default();
    let filter_lower = filter.map(|f| f.to_ascii_lowercase());
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let text = item.get("text").and_then(Value::as_str).unwrap_or("").to_string();
        let href = item.get("href").and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(ref fl) = filter_lower {
            if !text.to_ascii_lowercase().contains(fl) && !href.to_ascii_lowercase().contains(fl) {
                continue;
            }
        }
        out.push(PageLink { text, href });
    }
    Ok(out)
}

/// Select DOM element(s) matching `selector` and return their raw `outerHTML` string(s) verbatim.
/// When `all` is true and `limit` is `Some(n)`, caps the results to the first `n` matches inside the browser.
pub fn select_element(mgr: &CdpManager, selector: &str, all: bool) -> Result<Vec<String>, String> {
    select_elements_with_limit(mgr, selector, all, None)
}

/// Select all DOM elements matching `selector` (optionally capped to `limit`) and return their raw `outerHTML` strings.
pub fn select_elements(mgr: &CdpManager, selector: &str, limit: Option<usize>) -> Result<Vec<String>, String> {
    if limit == Some(0) {
        return Ok(Vec::new());
    }
    select_elements_with_limit(mgr, selector, true, limit)
}

fn select_elements_with_limit(mgr: &CdpManager, selector: &str, all: bool, limit: Option<usize>) -> Result<Vec<String>, String> {
    if selector.trim().is_empty() {
        return Err("chromium:select-element requires a non-empty CSS selector".into());
    }
    let sel_json = serde_json::to_string(selector).map_err(|e| e.to_string())?;
    let lim_json = match limit {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    };
    let js = format!(
        r#"(() => {{
            const sel = {sel_json};
            const all = {all};
            const lim = {lim_json};
            try {{
                if (all) {{
                    const nodes = Array.from(document.querySelectorAll(sel));
                    const sliced = lim === null ? nodes : nodes.slice(0, lim);
                    return {{ htmls: sliced.map(n => n.outerHTML) }};
                }} else {{
                    const node = document.querySelector(sel);
                    return {{ htmls: node ? [node.outerHTML] : [] }};
                }}
            }} catch (e) {{
                return {{ error: 'Invalid CSS selector `' + sel + '`: ' + String(e) }};
            }}
        }})()"#
    );
    let val = mgr.eval_js(&js)?;
    if let Some(err) = val.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let htmls: Vec<String> = val
        .get("htmls")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    if htmls.is_empty() {
        return Err(format!("No element on the current page matches `{selector}`"));
    }
    Ok(htmls)
}

/// Derive a clean site-defined filename from an image URL (e.g. `https://example.com/a/some.jpeg?w=800` -> `some.jpeg`).
pub fn image_filename_from_url(url: &str, index: usize) -> String {
    if let Some(rest) = url.strip_prefix("data:image/") {
        let ext = rest.split([';', ',']).next().unwrap_or("png").replace("jpeg", "jpg").replace("svg+xml", "svg");
        return format!("image-{index}.{ext}");
    }
    let without_query = url.split(['?', '#']).next().unwrap_or(url);
    let last_seg = without_query.rsplit('/').next().unwrap_or("");
    let decoded = percent_decode_str(last_seg).decode_utf8_lossy().trim().to_string();
    let clean: String = decoded
        .chars()
        .map(|c| if matches!(c, '|' | '[' | ']' | '"' | '\n' | '\r' | '/' | '\\') { '_' } else { c })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        format!("image-{index}.png")
    } else {
        clean
    }
}

/// Deduplicate a filename within one page (`some.jpeg`, `some (2).jpeg`, `some (3).jpeg`, ...).
pub fn unique_page_name(base: &str, counts: &mut HashMap<String, usize>) -> String {
    let key = base.to_ascii_lowercase();
    let n = counts.entry(key).and_modify(|c| *c += 1).or_insert(1);
    if *n == 1 {
        return base.to_string();
    }
    if let Some((stem, ext)) = base.rsplit_once('.') {
        if !stem.is_empty() && !ext.is_empty() && ext.len() <= 8 {
            return format!("{stem} ({n}).{ext}");
        }
    }
    format!("{base} ({n})")
}

/// Scan images on the active page, populate the manager's image dictionary, and return the list.
pub fn image_list(mgr: &CdpManager) -> Result<Vec<PageImage>, String> {
    let target = mgr.ensure_attached()?;
    let js = r#"(() => {
        const base = document.baseURI;
        const out = [];
        for (const img of document.querySelectorAll('img')) {
            const rawSrc = img.currentSrc || img.getAttribute('src') || '';
            if (!rawSrc) continue;
            let url = rawSrc;
            if (!rawSrc.startsWith('data:')) {
                try { url = new URL(rawSrc, base).href; } catch {}
            }
            const rect = img.getBoundingClientRect();
            const w = img.naturalWidth || Math.round(rect.width) || 0;
            const h = img.naturalHeight || Math.round(rect.height) || 0;
            if (w <= 1 && h <= 1) continue; // skip 1x1 tracking pixels
            out.push({
                url,
                alt: (img.getAttribute('alt') || '').trim(),
                width: w,
                height: h,
                x: rect.left + window.scrollX,
                y: rect.top + window.scrollY,
                rect_w: rect.width,
                rect_h: rect.height
            });
        }
        return { page_url: location.href, images: out };
    })()"#;
    let val = mgr.eval_js(js)?;
    let page_url = val.get("page_url").and_then(Value::as_str).unwrap_or(&target.url).to_string();
    let arr = val.get("images").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut images = Vec::with_capacity(arr.len());
    for (idx, item) in arr.into_iter().enumerate() {
        let url = item.get("url").and_then(Value::as_str).unwrap_or("").to_string();
        let raw_name = image_filename_from_url(&url, idx + 1);
        let name = unique_page_name(&raw_name, &mut counts);
        images.push(PageImage {
            name,
            url,
            alt: item.get("alt").and_then(Value::as_str).unwrap_or("").to_string(),
            width: item.get("width").and_then(Value::as_u64).unwrap_or(0) as u32,
            height: item.get("height").and_then(Value::as_u64).unwrap_or(0) as u32,
            x: item.get("x").and_then(Value::as_f64).unwrap_or(0.0),
            y: item.get("y").and_then(Value::as_f64).unwrap_or(0.0),
            rect_w: item.get("rect_w").and_then(Value::as_f64).unwrap_or(0.0),
            rect_h: item.get("rect_h").and_then(Value::as_f64).unwrap_or(0.0),
        });
    }
    mgr.set_image_cache(target.id, page_url, images.clone());
    Ok(images)
}

/// Fetch raw image bytes through CDP (bypassing CORS):
/// 1. Data URI decoded directly.
/// 2. `Page.getResourceContent` from Chromium's resource cache (no CORS, no extra HTTP fetch).
/// 3. Fallback `Page.captureScreenshot` clipped to the image's bounding rect.
pub fn fetch_image_bytes(mgr: &CdpManager, img: &PageImage) -> Result<(Vec<u8>, Option<String>), String> {
    if let Some(rest) = img.url.strip_prefix("data:") {
        if let Some((meta, data)) = rest.split_once(',') {
            let mime = meta.split(';').next().map(str::to_string);
            if meta.contains(";base64") {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data.trim())
                    .map_err(|e| format!("Invalid base64 data URI: {e}"))?;
                return Ok((bytes, mime));
            } else {
                let decoded = percent_decode_str(data).collect::<Vec<u8>>();
                return Ok((decoded, mime));
            }
        }
    }

    // Try CDP Page.getResourceContent across the main frame (and child frames if any).
    let _ = mgr.cdp_call("Page.enable", json!({}));
    if let Ok(tree) = mgr.cdp_call("Page.getFrameTree", json!({})) {
        let mut frame_ids = Vec::new();
        collect_frame_ids(&tree, &mut frame_ids);
        for frame_id in frame_ids {
            if let Ok(res) = mgr.cdp_call(
                "Page.getResourceContent",
                json!({ "frameId": frame_id, "url": img.url }),
            ) {
                if let Some(content) = res.get("content").and_then(Value::as_str) {
                    let is_b64 = res.get("base64Encoded").and_then(Value::as_bool).unwrap_or(false);
                    let bytes = if is_b64 {
                        base64::engine::general_purpose::STANDARD
                            .decode(content)
                            .map_err(|e| format!("Failed to decode CDP image base64: {e}"))?
                    } else {
                        content.as_bytes().to_vec()
                    };
                    if !bytes.is_empty() {
                        return Ok((bytes, None));
                    }
                }
            }
        }
    }

    // Fallback: clipped screenshot of the image element via CDP.
    if img.rect_w > 0.0 && img.rect_h > 0.0 {
        let shot = mgr.cdp_call(
            "Page.captureScreenshot",
            json!({
                "format": "png",
                "fromSurface": true,
                "clip": {
                    "x": img.x.max(0.0),
                    "y": img.y.max(0.0),
                    "width": img.rect_w,
                    "height": img.rect_h,
                    "scale": 1
                }
            }),
        )?;
        if let Some(b64) = shot.get("data").and_then(Value::as_str) {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| format!("Failed to decode CDP screenshot base64: {e}"))?;
            return Ok((bytes, Some("image/png".into())));
        }
    }

    Err(format!("Could not retrieve image bytes for `{}` ({}) via CDP", img.name, img.url))
}

fn collect_frame_ids(val: &Value, out: &mut Vec<String>) {
    if let Some(id) = val.pointer("/frameTree/frame/id").and_then(Value::as_str) {
        out.push(id.to_string());
    } else if let Some(id) = val.pointer("/frame/id").and_then(Value::as_str) {
        out.push(id.to_string());
    }
    if let Some(children) = val
        .pointer("/frameTree/childFrames")
        .or_else(|| val.get("childFrames"))
        .and_then(Value::as_array)
    {
        for child in children {
            collect_frame_ids(child, out);
        }
    }
}

/// Look up `name` in the active page's image dictionary, fetch bytes via CDP, import into the vault
/// as a regular image note, and return `(note_title, alt)`.
pub fn select_image(mgr: &CdpManager, vault: &dyn Vault, name: &str) -> Result<(String, String), String> {
    let target = mgr.ensure_attached()?;
    let page_url = mgr
        .eval_js("location.href")
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| target.url.clone());

    let found = match mgr.cached_image(&target.id, &page_url, name) {
        Some(img) => img,
        None => {
            let fresh = image_list(mgr)?;
            match fresh.into_iter().find(|i| i.name == name) {
                Some(img) => img,
                None => {
                    let avail: Vec<String> = mgr.cached_images().into_iter().map(|i| i.name).collect();
                    if avail.is_empty() {
                        return Err(format!("No image named `{name}`: the current page has no images."));
                    }
                    return Err(format!(
                        "No image named `{name}` on the current page. Available: {}",
                        avail.join(", ")
                    ));
                }
            }
        }
    };

    let (bytes, mime_hint) = fetch_image_bytes(mgr, &found)?;
    let title = vault.import_image(&found.name, mime_hint.as_deref(), &found.url, Some(&page_url), &bytes)?;
    Ok((title, found.alt))
}

/// Options for `(chromium:screenshot)`.
#[derive(Debug, Clone, Default)]
pub struct ScreenshotOpts {
    pub selector: Option<String>,
    pub full: bool,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
}

/// Compute an aspect-ratio-preserving CDP `clip.scale` (<= 1.0).
/// Defaults are orientation-aware: 800×600 for landscape (`w >= h`), 600×800 for portrait (`h > w`).
pub fn compute_screenshot_scale(w: f64, h: f64, max_width: Option<u32>, max_height: Option<u32>) -> f64 {
    if w <= 0.0 || h <= 0.0 {
        return 1.0;
    }
    let (def_w, def_h) = if w >= h { (800.0, 600.0) } else { (600.0, 800.0) };
    let mw = max_width.filter(|&v| v > 0).map(|v| v as f64).unwrap_or(def_w);
    let mh = max_height.filter(|&v| v > 0).map(|v| v as f64).unwrap_or(def_h);
    (mw / w).min(mh / h).min(1.0).max(0.05)
}

fn screenshot_slug(title: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
        if out.len() >= 40 {
            break;
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "screenshot.png".to_string()
    } else {
        format!("screenshot-{trimmed}.png")
    }
}

/// Capture a screenshot of the active Chromium tab (viewport, full page, or CSS selector),
/// downsampled inside Chromium's compositor preserving aspect ratio, import it as a regular vault
/// image note, and return `(note_title, alt)`.
pub fn screenshot(mgr: &CdpManager, vault: &dyn Vault, opts: ScreenshotOpts) -> Result<(String, String), String> {
    let _ = mgr.ensure_attached()?;
    let sel_json = serde_json::to_string(&opts.selector).map_err(|e| e.to_string())?;
    let full = opts.full;
    let js = format!(
        r#"(() => {{
            const sel = {sel_json};
            const full = {full};
            let x = window.scrollX || 0;
            let y = window.scrollY || 0;
            let width = window.innerWidth || document.documentElement.clientWidth || 800;
            let height = window.innerHeight || document.documentElement.clientHeight || 600;
            if (sel) {{
                let el = null;
                try {{ el = document.querySelector(sel); }} catch (e) {{ return {{ error: 'Invalid CSS selector `' + sel + '`: ' + String(e) }}; }}
                if (!el) return {{ error: 'No element on the current page matches `' + sel + '`' }};
                const r = el.getBoundingClientRect();
                x = r.left + (window.scrollX || 0);
                y = r.top + (window.scrollY || 0);
                width = r.width;
                height = r.height;
            }} else if (full) {{
                x = 0;
                y = 0;
                width = Math.max(document.documentElement.scrollWidth || 0, window.innerWidth || 800);
                height = Math.max(document.documentElement.scrollHeight || 0, window.innerHeight || 600);
            }}
            return {{
                title: document.title || '',
                url: location.href || '',
                x: Math.max(0, x),
                y: Math.max(0, y),
                width,
                height
            }};
        }})()"#
    );
    let val = mgr.eval_js(&js)?;
    if let Some(err) = val.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let page_title = val.get("title").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let page_url = val.get("url").and_then(Value::as_str).unwrap_or("").trim().to_string();
    let x = val.get("x").and_then(Value::as_f64).unwrap_or(0.0);
    let y = val.get("y").and_then(Value::as_f64).unwrap_or(0.0);
    let width = val.get("width").and_then(Value::as_f64).unwrap_or(800.0);
    let height = val.get("height").and_then(Value::as_f64).unwrap_or(600.0);
    if width <= 0.0 || height <= 0.0 {
        return Err("Screenshot target has zero width or height".into());
    }

    let scale = compute_screenshot_scale(width, height, opts.max_width, opts.max_height);
    let shot = mgr.cdp_call(
        "Page.captureScreenshot",
        json!({
            "format": "png",
            "fromSurface": true,
            "captureBeyondViewport": opts.full || opts.selector.is_some(),
            "clip": {
                "x": x,
                "y": y,
                "width": width,
                "height": height,
                "scale": scale
            }
        }),
    )?;
    let b64 = shot
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| "CDP Page.captureScreenshot returned no image data".to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| format!("Failed to decode CDP screenshot base64: {e}"))?;

    let title_hint = screenshot_slug(&page_title);
    let source = if page_url.is_empty() { "chromium:screenshot" } else { page_url.as_str() };
    let note_title = vault.import_image(&title_hint, Some("image/png"), source, Some(&page_url), &bytes)?;
    let alt = if page_title.is_empty() { note_title.clone() } else { page_title };
    Ok((note_title, alt))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chromium::{parse_ps_line, validate_loopback_ws_url, CdpManager};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use tungstenite::Message;

    #[test]
    fn loopback_validation_blocks_remote_hosts() {
        assert!(validate_loopback_ws_url("ws://127.0.0.1:9222/devtools/page/1").is_ok());
        assert!(validate_loopback_ws_url("ws://localhost:9222/devtools/page/1").is_ok());
        assert!(validate_loopback_ws_url("ws://[::1]:9222/devtools/page/1").is_ok());
        assert!(validate_loopback_ws_url("ws://192.168.1.5:9222/devtools/page/1").is_err());
        assert!(validate_loopback_ws_url("wss://example.com/devtools/page/1").is_err());
    }

    #[test]
    fn ps_line_parsing_finds_chromium_and_debug_port_and_skips_helpers() {
        let p = parse_ps_line("  4210 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome --remote-debugging-port=9222 --user-data-dir=/tmp/p").unwrap();
        assert_eq!(p.pid, 4210);
        assert_eq!(p.name, "Google Chrome");
        assert_eq!(p.debug_port, Some(9222));

        let p2 = parse_ps_line("  5001 /Applications/Chromium.app/Contents/MacOS/Chromium").unwrap();
        assert_eq!(p2.pid, 5001);
        assert_eq!(p2.debug_port, None);

        assert!(parse_ps_line("  5002 /Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (Renderer) --type=renderer").is_none());
        assert!(parse_ps_line("  5003 /usr/bin/vim foo.rs").is_none());
    }

    #[test]
    fn image_filenames_preserve_site_name_and_deduplicate() {
        assert_eq!(image_filename_from_url("https://example.com/img/some.jpeg?w=800#top", 1), "some.jpeg");
        assert_eq!(image_filename_from_url("https://example.com/my%20photo.png", 2), "my photo.png");
        assert_eq!(image_filename_from_url("data:image/png;base64,AAAA", 3), "image-3.png");

        let mut counts = HashMap::new();
        assert_eq!(unique_page_name("some.jpeg", &mut counts), "some.jpeg");
        assert_eq!(unique_page_name("some.jpeg", &mut counts), "some (2).jpeg");
        assert_eq!(unique_page_name("some.jpeg", &mut counts), "some (3).jpeg");
    }

    /// Minimal mock CDP HTTP + WebSocket server on ephemeral loopback ports for end-to-end tests.
    fn spawn_mock_cdp() -> u16 {
        let ws_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let ws_port = ws_listener.local_addr().unwrap().port();
        let http_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let http_port = http_listener.local_addr().unwrap().port();

        // 1x1 valid PNG (68 bytes)
        let tiny_png_b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

        std::thread::spawn(move || {
            for stream in http_listener.incoming().flatten() {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("GET /json/version") {
                    json!({ "Browser": "Chrome/136.0-mock" }).to_string()
                } else {
                    json!([
                        {
                            "id": "tab-1",
                            "type": "page",
                            "title": "Maine Notes",
                            "url": "https://example.com/maine",
                            "webSocketDebuggerUrl": format!("ws://127.0.0.1:{ws_port}/devtools/page/tab-1")
                        },
                        {
                            "id": "tab-2",
                            "type": "page",
                            "title": "Second Tab",
                            "url": "https://example.com/second",
                            "webSocketDebuggerUrl": format!("ws://127.0.0.1:{ws_port}/devtools/page/tab-2")
                        }
                    ])
                    .to_string()
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        std::thread::spawn(move || {
            for stream in ws_listener.incoming().flatten() {
                std::thread::spawn(move || {
                    let Ok(mut ws) = tungstenite::accept(stream) else { return };
                    while let Ok(msg) = ws.read() {
                    let Message::Text(txt) = msg else { continue };
                    let Ok(req) = serde_json::from_str::<Value>(&txt) else { continue };
                    let id = req.get("id").and_then(Value::as_u64).unwrap_or(0);
                    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
                    let result = match method {
                        "Runtime.evaluate" => {
                            let expr = req.pointer("/params/expression").and_then(Value::as_str).unwrap_or("");
                            if expr == "location.href" {
                                json!({ "result": { "value": "https://example.com/maine" } })
                            } else if expr.contains("articleMode") {
                                json!({ "result": { "value": { "title": "Maine Notes", "url": "https://example.com/maine", "html": "<h2>Coast</h2><p>Rocky <b>shore</b>.</p>" } } })
                            } else if expr.contains("wantHref") {
                                json!({ "result": { "value": { "x": 120.0, "y": 240.0, "label": "Docs" } } })
                            } else if expr.contains("querySelectorAll('a[href]')") {
                                json!({ "result": { "value": { "links": [
                                    { "text": "Docs", "href": "https://example.com/docs" },
                                    { "text": "About", "href": "https://example.com/about" }
                                ] } } })
                            } else if expr.contains("outerHTML") {
                                if expr.contains("\".empty\"") {
                                    json!({ "result": { "value": { "htmls": ["<div class=\"empty\"></div>", "<div class=\"empty\">   </div>"] } } })
                                } else if expr.contains("const lim = 1;") {
                                    json!({ "result": { "value": { "htmls": ["<div class=\"something\"><p>Hi</p></div>"] } } })
                                } else if expr.contains("const all = true;") {
                                    json!({ "result": { "value": { "htmls": [
                                        "<div class=\"something\"></div>",
                                        "<div class=\"something\"><p>Hi</p></div>",
                                        "<div class=\"something\"><p>Two</p></div>"
                                    ] } } })
                                } else {
                                    json!({ "result": { "value": { "htmls": ["<div class=\"something\"><p>Hi</p></div>"] } } })
                                }
                            } else if expr.contains("querySelectorAll('img')") {
                                json!({ "result": { "value": {
                                    "page_url": "https://example.com/maine",
                                    "images": [{
                                        "url": "https://example.com/img/some.png",
                                        "alt": "Lighthouse",
                                        "width": 1,
                                        "height": 1,
                                        "x": 0.0,
                                        "y": 0.0,
                                        "rect_w": 1.0,
                                        "rect_h": 1.0
                                    }]
                                } } })
                            } else if expr.contains("window.innerWidth || 800, h:") {
                                json!({ "result": { "value": { "w": 800.0, "h": 600.0 } } })
                            } else if expr.contains("window.innerWidth") {
                                json!({ "result": { "value": {
                                    "title": "Maine Notes",
                                    "url": "https://example.com/maine",
                                    "x": 0.0,
                                    "y": 0.0,
                                    "width": 1600.0,
                                    "height": 1000.0
                                } } })
                            } else {
                                json!({ "result": { "value": null } })
                            }
                        }
                        "Input.dispatchMouseEvent" => json!({}),
                        "Target.createTarget" => json!({ "targetId": "tab-2" }),
                        "Target.activateTarget" => json!({}),
                        "Page.enable" => json!({}),
                        "Page.getFrameTree" => json!({ "frameTree": { "frame": { "id": "F1" } } }),
                        "Page.getResourceContent" => json!({ "content": tiny_png_b64, "base64Encoded": true }),
                        "Page.captureScreenshot" => json!({ "data": tiny_png_b64 }),
                        _ => json!({}),
                    };
                    let reply = json!({ "id": id, "result": result });
                    let _ = ws.send(Message::Text(reply.to_string().into()));
                }
                });
            }
        });

        http_port
    }

    #[test]
    fn mock_cdp_end_to_end_read_links_element_and_vault_image_import() {
        let port = spawn_mock_cdp();
        let mgr = CdpManager::new();
        let st = mgr.connect(Some(port)).unwrap();
        assert!(st.connected);
        assert_eq!(st.targets.len(), 2);

        let rana = read_site(&mgr, ReadMode::Article).unwrap();
        assert!(rana.contains("# Maine Notes"), "{rana}");
        assert!(rana.contains("## Coast"), "{rana}");
        assert!(rana.contains("**shore**"), "{rana}");

        let ls = links(&mgr, None, Some("docs")).unwrap();
        assert_eq!(ls.len(), 1);
        assert_eq!(ls[0].href, "https://example.com/docs");

        let el = select_element(&mgr, ".something", false).unwrap();
        assert_eq!(el, vec!["<div class=\"something\"><p>Hi</p></div>"]);

        let imgs = image_list(&mgr).unwrap();
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].name, "some.png");

        let conn = crate::db::open_scratch().unwrap();
        let vault = crate::note::ConnVault::new(&conn);
        let (title1, alt) = select_image(&mgr, &vault, "some.png").unwrap();
        assert_eq!(title1, "some.png");
        assert_eq!(alt, "Lighthouse");
        // Calling again deduplicates by SHA-256 and returns the exact same note title.
        let (title2, _) = select_image(&mgr, &vault, "some.png").unwrap();
        assert_eq!(title2, "some.png");

        let loaded = vault.load("some.png").expect("imported image note exists in vault");
        assert_eq!(loaded.content_type, "image/png");
        assert_eq!(vault.value(&loaded.id, "fields.coqui:captured-url").as_deref(), Some("https://example.com/img/some.png"));
        assert_eq!(vault.value(&loaded.id, "fields.coqui:captured-page-url").as_deref(), Some("https://example.com/maine"));

        // External http(s) links open via CDP Target.createTarget and select the new tab; non-http(s) rejected.
        let tid = mgr.open_url("https://example.com/opened").unwrap();
        assert_eq!(tid, "tab-2");
        assert!(mgr.open_url("javascript:alert(1)").is_err());
        assert!(mgr.open_url("file:///etc/passwd").is_err());
    }

    #[test]
    fn scheme_and_chat_expansion_work_with_plists_outer_html_and_vault_image_import() {
        let port = spawn_mock_cdp();
        let mgr = crate::chromium::manager();
        mgr.connect(Some(port)).unwrap();

        let conn = crate::db::open_scratch().unwrap();
        let vault = crate::note::ConnVault::new(&conn);

        // (chromium:read-site) -> Rana string
        let site = crate::script::eval("(chromium:read-site)", &vault, None).unwrap();
        let crate::script::Shown::Text(site_text) = site else { panic!("expected text") };
        assert!(site_text.contains("# Maine Notes") && site_text.contains("## Coast"), "{site_text}");

        // (chromium:links) -> Scheme list of plists
        let href = crate::script::eval("(cadr (member :href (car (chromium:links))))", &vault, None).unwrap();
        assert_eq!(href, crate::script::Shown::Text("https://example.com/docs".into()));

        // (chromium:select-element ".something") -> raw outerHTML string
        let el = crate::script::eval(r#"(chromium:select-element ".something")"#, &vault, None).unwrap();
        assert_eq!(el, crate::script::Shown::Text("<div class=\"something\"><p>Hi</p></div>".into()));

        // (chromium:select-elements ".something" [:limit N]) -> list of raw outerHTML strings
        let all_len = crate::script::eval(r#"(length (chromium:select-elements ".something"))"#, &vault, None).unwrap();
        assert_eq!(all_len, crate::script::Shown::Text("3".into()));
        let lim1 = crate::script::eval(r#"(length (chromium:select-elements ".something" :limit 1))"#, &vault, None).unwrap();
        assert_eq!(lim1, crate::script::Shown::Text("1".into()));
        let lim0 = crate::script::eval(r#"(length (chromium:select-elements ".something" :limit 0))"#, &vault, None).unwrap();
        assert_eq!(lim0, crate::script::Shown::Text("0".into()));

        // :as 'text drops empty elements (no nil) before :limit, and returns () if all are empty
        let as_text = crate::script::eval(r#"(chromium:select-elements ".something" :as 'text)"#, &vault, None).unwrap();
        assert_eq!(as_text, crate::script::Shown::Text("(\"Hi\" \"Two\")".into()));
        let as_text_lim1 = crate::script::eval(r#"(chromium:select-elements ".something" :as 'text :limit 1)"#, &vault, None).unwrap();
        assert_eq!(as_text_lim1, crate::script::Shown::Text("(\"Hi\")".into()));
        let all_empty = crate::script::eval(r#"(chromium:select-elements ".empty" :as 'text)"#, &vault, None).unwrap();
        assert_eq!(all_empty, crate::script::Shown::Text("()".into()));

        // (html->sexpr ...) + (xml:element-*) + :where with :limit applied AFTER :where
        let sexpr_check = crate::script::eval(
            r#"(let ([el (html->sexpr "<div class=\"body contained-reply gold-member\" id=\"p1\"><p>Hi <a href=\"/x\">there</a></p><img src=\"a.png\"/><script>bad()</script></div>" :links #t :images #f :javascript #f)])
                 (list (xml:element-tag el)
                       (xml:element-attr el :id)
                       (xml:element-has-class? el "gold-member")
                       (xml:element-text el)))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(sexpr_check, crate::script::Shown::Text("(div \"p1\" #true \"Hi there\")".into()));

        // :where filters BEFORE :limit, so matching the 2nd item with :limit 1 still finds it!
        let where_hit = crate::script::eval(
            r#"(xml:element-text (car (chromium:select-elements ".something" :as 'sexpr :where (lambda (el) (equal? (xml:element-text el) "Two")) :limit 1)))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(where_hit, crate::script::Shown::Text("Two".into()));

        // (html->sexpr (chromium:select-elements ...)) maps over a list of HTML strings directly
        let list_sexpr = crate::script::eval(
            r#"(map xml:element-text (html->sexpr (chromium:select-elements ".something")))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(list_sexpr, crate::script::Shown::Text("(\"\" \"Hi\" \"Two\")".into()));

        // (chromium:image-list) -> Scheme list of plists with site filename
        let img_name = crate::script::eval("(cadr (member :name (car (chromium:image-list))))", &vault, None).unwrap();
        assert_eq!(img_name, crate::script::Shown::Text("some.png".into()));

        // @(chromium:select-image "some.png") in chat -> imports note & attaches media like @(image "some.png")
        let expanded = crate::llm::expand_calls(&conn, None, r#"Look at @(chromium:select-image "some.png")"#, 8192);
        assert_eq!(expanded, "Look at [image: some.png]");
        assert!(vault.load("some.png").is_some(), "some.png should now exist as a vault note");
        // And @(image "some.png") now works anywhere in Coqui!
        assert_eq!(crate::llm::expand_calls(&conn, None, r#"Again @(image "some.png")"#, 8192), "Again [image: some.png]");

        // In a REPL note, @(chromium:read-site) and @(chromium:select-image ...) append the expanded Rana literal
        // directly into note.content, NOT the `@(...)` call text.
        let repl = crate::note::NoteIn {
            id: "repl-chromium".into(),
            title: "REPL Chromium".into(),
            content: String::new(),
            content_type: crate::content_type::REPL.into(),
            tags: vec![],
            fields: vec![],
        };
        crate::note::write_note(&conn, &repl).unwrap();
        let after_read = crate::repl_note::run_input(&conn, "repl-chromium", "@(chromium:read-site)", None, jiff::Timestamp::now()).unwrap();
        // the input is logged as typed (in a fence, verbatim); what it gave is the literal, not the call
        let shown = crate::repl_note::given(&after_read.content);
        assert!(!shown.contains("@(chromium:read-site)"), "should not keep @(...) call: {shown}");
        assert!(after_read.content.contains("# Maine Notes") && after_read.content.contains("## Coast") && after_read.content.contains("**shore**"), "{}", after_read.content);
        let after_img = crate::repl_note::run_input(&conn, "repl-chromium", r#"@(chromium:select-image "some.png")"#, None, jiff::Timestamp::now()).unwrap();
        assert!(!crate::repl_note::given(&after_img.content).contains("@(chromium:select-image"), "{}", after_img.content);
        assert!(after_img.content.contains(r#"<image note="some.png"/>"#), "{}", after_img.content);

        // @(chromium:screenshot) imports a screenshot note and attaches it in chat & REPL
        let shot_chat = crate::llm::expand_calls(&conn, None, "See @(chromium:screenshot)", 8192);
        assert!(shot_chat.starts_with("See [image: "), "{shot_chat}");

        // :tab N (1-based) selects the tab and exposes :index in (chromium:tabs) and titles in (chromium:tab-list)
        let tab_list = crate::script::eval("(chromium:tab-list)", &vault, None).unwrap();
        assert_eq!(tab_list, crate::script::Shown::Text("(\"Maine Notes\" \"Second Tab\")".into()));
        let tab_indices = crate::script::eval("(map (lambda (t) (cadr (member :index t))) (chromium:tabs))", &vault, None).unwrap();
        assert_eq!(tab_indices, crate::script::Shown::Text("(1 2)".into()));
        let _ = crate::script::eval_acting("(chromium:read-site :tab 2)", &vault, None).unwrap();
        let active_url = crate::script::eval("(cadr (member :url (chromium:status)))", &vault, None).unwrap();
        assert_eq!(active_url, crate::script::Shown::Text("https://example.com/second".into()));
        assert!(crate::script::eval_acting("(chromium:read-site :tab 0)", &vault, None).is_err());
        assert!(crate::script::eval_acting("(chromium:read-site :tab 99)", &vault, None).is_err());

        // Phase 2: with-mouse-motion + click-link! + scroll-window! (plist & note-fields)
        let clicked = crate::script::eval_acting(
            r#"(chromium:with-mouse-motion
                 '(:interpolation :ease-in-out :duration-ms 0 :steps 5 :random-noise #t :waypoint-offsets ((-30 40) (0 10)))
                 (chromium:scroll-window! :x 0 :y 400)
                 (chromium:click-link! (car (chromium:links))))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(clicked, crate::script::Shown::Text("Docs".into()));
        assert!(mgr.current_motion().is_none(), "motion stack must pop after with-mouse-motion exits");

        // Motion config read directly from a note's fields (no plist note required)
        let profile = crate::note::NoteIn {
            id: "mouse-profile".into(),
            title: "Mouse Profile".into(),
            content: String::new(),
            content_type: crate::content_type::NOTE.into(),
            tags: vec![],
            fields: vec![
                crate::note::FieldIn { name: "interpolation".into(), text: "ease-in-out".into() },
                crate::note::FieldIn { name: "duration-ms".into(), text: "0".into() },
                crate::note::FieldIn { name: "steps".into(), text: "4".into() },
                crate::note::FieldIn { name: "random-noise".into(), text: "true".into() },
                crate::note::FieldIn { name: "noise-px".into(), text: "2.5".into() },
                crate::note::FieldIn { name: "arc-px".into(), text: "8".into() },
                crate::note::FieldIn { name: "dwell-ms".into(), text: "0".into() },
            ],
        };
        crate::note::write_note(&conn, &profile).unwrap();
        let clicked2 = crate::script::eval_acting(
            r#"(chromium:with-mouse-motion "Mouse Profile" (chromium:click-link! "https://example.com/docs"))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(clicked2, crate::script::Shown::Text("Docs".into()));
        assert!(mgr.current_motion().is_none());

        // a page being drawn may read the browser, but not act on it or bring anything into the vault
        let page = |script: &str| crate::note::render_page(Some(&conn), &format!("<script>{script}</script>"), crate::content_type::NOTE, None);
        assert!(page("(chromium:tab-list)").contains("Maine Notes"));
        for act in [
            r#"(chromium:click-link! "https://example.com/docs")"#,
            "(chromium:scroll-window! :x 0 :y 400)",
            "(chromium:read-site :tab 2)",
            r#"(chromium:select-image "some.png")"#,
            "(chromium:screenshot)",
            "(chromium:with-mouse-motion '(:steps 2) 1)",
        ] {
            let html = page(act);
            assert!(html.contains("a page being drawn"), "{act}: {html}");
        }

        // a REPL's input acts once: what it defines by acting is not kept to act again before every input
        let run = |input: &str| crate::repl_note::run_input(&conn, "repl-chromium", input, None, jiff::Timestamp::now()).unwrap();
        let after = run(r#"(define acted-url "https://example.com/docs") (define acted-on (chromium:click-link! acted-url)) (define (later) (chromium:click-link! acted-url))"#);
        let prelude = after.fields.iter().find(|f| f.name == "prelude").map(|f| f.text.clone()).unwrap_or_default();
        assert!(!prelude.contains("acted-on"), "{prelude}");
        assert!(prelude.contains("later"), "{prelude}");

        mgr.disconnect();
    }

    #[test]
    fn screenshot_scale_is_orientation_aware_and_preserves_aspect_ratio() {
        // Landscape 1600x1000 -> fits 800x600 at scale 0.5 (800x500)
        assert!((compute_screenshot_scale(1600.0, 1000.0, None, None) - 0.5).abs() < 1e-6);
        // Portrait 900x1200 -> fits 600x800 at scale 2/3 (600x800)
        assert!((compute_screenshot_scale(900.0, 1200.0, None, None) - (600.0 / 900.0)).abs() < 1e-6);
        // Already smaller than bounds -> never upscales (> 1.0)
        assert!((compute_screenshot_scale(400.0, 300.0, None, None) - 1.0).abs() < 1e-6);
        // Explicit bounds override orientation default
        assert!((compute_screenshot_scale(1600.0, 1000.0, Some(400), Some(400)) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn rana_ast_flattens_spans_omits_empty_spans_and_masks_cookies() {
        let html = r#"
            <div class="empty"><span>   </span></div>
            <section id="s1"><div class="wrap"><div class="inner">Loose text</div></div></section>
            <article class="post"><h2>Title</h2><p>Read <a href="https://example.com" class="x">here</a></p><img src="a.png"/><script>bad()</script></article>
        "#;
        let ast = crate::htmlview::to_rana_ast(html);
        let printed = crate::htmlview::format_sexpr_pretty(&ast);
        assert!(printed.contains("(span \"Loose text\")"), "nested divs should flatten into one bare span:\n{printed}");
        assert!(!printed.contains("(span)"), "empty spans must be omitted:\n{printed}");
        assert!(!printed.contains("img") && !printed.contains("script"), "images and scripts stripped:\n{printed}");
        assert!(printed.contains("(h2 \"Title\")"), "{printed}");
        assert!(printed.contains("(a :href \"https://example.com\" \"here\")"), "{printed}");

        assert_eq!(crate::chromium::mask_cookie_value(""), "(empty)");
        assert_eq!(crate::chromium::mask_cookie_value("short"), "••••••");
        assert_eq!(crate::chromium::mask_cookie_value("abcdef123456xyz"), "abcd••••yz (15)");

        assert_eq!(
            crate::chromium::build_select_elements_expr(".body", Some("html"), None, Some("   ")).unwrap(),
            "(chromium:select-elements \".body\")"
        );
        assert_eq!(
            crate::chromium::build_select_elements_expr(".body", Some("text"), Some(5), Some("(lambda (el) #t)")).unwrap(),
            "(chromium:select-elements \".body\" :as 'text :where (lambda (el) #t) :limit 5)"
        );
        assert!(crate::chromium::build_select_elements_expr("   ", None, None, None).is_err());
    }

    #[test]
    fn http_get_json_does_not_hang_on_keep_alive_cdp_socket() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let body = r#"{"Browser":"Chrome/136-keepalive"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
                // Keep socket open just like Chromium's net::HttpServer does.
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        });
        let start = std::time::Instant::now();
        let v = crate::chromium::http_get_json(port, "/json/version").unwrap();
        assert_eq!(v.get("Browser").and_then(Value::as_str), Some("Chrome/136-keepalive"));
        assert!(start.elapsed() < std::time::Duration::from_millis(500), "keep-alive response should return immediately");
    }

    #[test]
    fn html_to_rana_handles_multibyte_utf8_near_ampersand() {
        // Regression: `htmlview::decode_entities` previously sliced `rest[..12]` through multi-byte emoji bytes.
        let rana = crate::htmlview::to_rana("<p>R&amp;D &amp; test 1234 🇸🇪 flag</p><p>A&bcdefgh🇸🇪</p>", None);
        assert!(rana.content.contains("🇸🇪"), "{}", rana.content);
    }

    #[test]
    #[ignore]
    fn live_9222_read_site() {
        let t0 = std::time::Instant::now();
        let mgr = crate::chromium::manager();
        let st = mgr.connect(Some(9222)).expect("connect to 127.0.0.1:9222");
        eprintln!(
            "connected in {:?}: browser={:?} active={:?} url={:?} tabs={}",
            t0.elapsed(),
            st.browser,
            st.active_title,
            st.active_url,
            st.targets.len()
        );
        let t1 = std::time::Instant::now();
        let conn = crate::db::open_scratch().unwrap();
        let vault = crate::note::ConnVault::new(&conn);
        let res = crate::script::eval("(chromium:read-site)", &vault, None);
        eprintln!("(chromium:read-site) finished in {:?}", t1.elapsed());
        match res {
            Ok(crate::script::Shown::Text(txt)) => {
                let preview: String = txt.chars().take(600).collect();
                eprintln!("OK ({} bytes):\n{preview}", txt.len());
            }
            Ok(crate::script::Shown::Page(_)) => eprintln!("OK (page)"),
            Err(e) => panic!("(chromium:read-site) failed: {e}"),
        }
        mgr.disconnect();
    }
}
