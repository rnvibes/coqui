//! One note out of Coqui, from its right-click menu: its text as Markdown, Org or HTML, and the view of it as a PNG, on
//! the clipboard (Copy To) or in a file the user picks (Export To).
//!
//! The text is written by `rana::convert`, so it says what that says and loses what that loses (a script, an input,
//! a view; a transclusion becomes a link). Only Rana and Markdown notes have text to convert. The picture is the
//! page as it is drawn, taken by the web view itself, so math, charts and fonts are as they look; it is what is on
//! the screen of the note, not the part of it scrolled out of sight.
//!
//! The place a file goes is asked for here, as `html_export` does, so that nothing in the page can choose it.

use rana::convert::Format;
use serde::Deserialize;
use tauri::{AppHandle, Runtime, Webview};

use crate::content_type as types;
use crate::html_export::{file_name, write, Written};

/// A format of the menu by its name: `md`, `org` or `html`.
fn format_named(to: &str) -> Result<Format, String> {
    match Format::from_name(to) {
        Some(f @ (Format::Markdown | Format::Org | Format::Html)) => Ok(f),
        _ => Err(format!("a note cannot be written as {to}")),
    }
}

/// The text of a note of `content_type` as `to`.
pub fn text_as(content: &str, content_type: &str, title: &str, to: Format) -> Result<String, String> {
    let rana = match content_type {
        types::NOTE => content.to_string(),
        types::MARKDOWN if to == Format::Markdown => return Ok(content.to_string()),
        types::MARKDOWN => rana::convert::import(content, Format::Markdown)?,
        other => return Err(format!("a {other} note has no text to write as .{}", to.extension())),
    };
    Ok(rana::convert::export(&rana, to, title)?.0)
}

/// Copy To ▸ Markdown, Org, HTML: the note's text as `to`, for the clipboard.
#[tauri::command]
pub fn note_as(content: String, content_type: String, title: String, to: String) -> Result<String, String> {
    text_as(&content, &content_type, &title, format_named(&to)?)
}

/// Export To ▸ Markdown, Org, HTML: the note's text as `to`, in a file the user picks. None if they picked none.
#[tauri::command]
pub async fn export_note<R: Runtime>(app: AppHandle<R>, content: String, content_type: String, title: String, to: String) -> Result<Option<Written>, String> {
    let format = format_named(&to)?;
    let text = text_as(&content, &content_type, &title, format)?;
    tauri::async_runtime::spawn_blocking(move || save(&app, &title, format.extension(), text.as_bytes())).await.map_err(|e| e.to_string())?
}

/// Where on the page the picture is taken: CSS pixels from the top left of the web view.
#[derive(Deserialize, Clone, Copy)]
pub struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// Copy To ▸ PNG: the note's view as it is on the screen, on the clipboard as a picture.
#[tauri::command]
pub async fn copy_view_png<R: Runtime>(webview: Webview<R>, area: Area) -> Result<(), String> {
    let png = snapshot(&webview, area).await?;
    put_on_clipboard(webview, png).await
}

/// Export To ▸ PNG: the note's view as it is on the screen, in a file the user picks. None if they picked none.
#[tauri::command]
pub async fn export_view_png<R: Runtime>(app: AppHandle<R>, webview: Webview<R>, title: String, area: Area) -> Result<Option<Written>, String> {
    let png = snapshot(&webview, area).await?; // before the dialog, so the page is as it was when it was asked for
    tauri::async_runtime::spawn_blocking(move || save(&app, &title, "png", &png)).await.map_err(|e| e.to_string())?
}

/// Ask where `title.ext` goes, and write it there.
fn save<R: Runtime>(app: &AppHandle<R>, title: &str, ext: &str, bytes: &[u8]) -> Result<Option<Written>, String> {
    use tauri_plugin_dialog::DialogExt;
    let label = ext_label(ext);
    let Some(to) = app.dialog().file().set_title(format!("Export as {label}")).add_filter(label, &[ext]).set_file_name(file_name(title, ext)).blocking_save_file() else {
        return Ok(None);
    };
    let path = to.into_path().map_err(|e| e.to_string())?;
    write(&path, bytes)?;
    Ok(Some(Written { path: path.to_string_lossy().into(), bytes: bytes.len() }))
}

fn ext_label(ext: &str) -> &'static str {
    match ext {
        "md" => "Markdown",
        "org" => "Org",
        "html" => "HTML",
        "png" => "PNG",
        _ => "File",
    }
}

#[cfg(target_os = "macos")]
async fn snapshot<R: Runtime>(webview: &Webview<R>, area: Area) -> Result<Vec<u8>, String> {
    if !(area.width >= 1.0 && area.height >= 1.0) {
        return Err("there is nothing of the note on the screen to take".into());
    }
    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<u8>, String>>();
    webview
        .with_webview(move |platform| {
            use block2::RcBlock;
            use objc2::MainThreadMarker;
            use objc2_app_kit::NSImage;
            use objc2_core_foundation::{CGPoint, CGRect, CGSize};
            use objc2_foundation::NSError;
            use objc2_web_kit::{WKSnapshotConfiguration, WKWebView};
            // SAFETY: Tauri runs this on the main thread, and on macOS the platform web view is a WKWebView
            let mtm = unsafe { MainThreadMarker::new_unchecked() };
            let view: &WKWebView = unsafe { &*platform.inner().cast() };
            let config = unsafe { WKSnapshotConfiguration::new(mtm) };
            unsafe {
                config.setRect(CGRect::new(CGPoint::new(area.x, area.y), CGSize::new(area.width, area.height)));
                config.setAfterScreenUpdates(true); // the right-click menu has gone by then
            }
            let done = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
                // SAFETY: WebKit passes an image or an error, each valid for the call
                let taken = match unsafe { (image.as_ref(), error.as_ref()) } {
                    (Some(image), _) => png_of(image),
                    (None, Some(error)) => Err(format!("could not take the picture: {}", error.localizedDescription())),
                    (None, None) => Err("could not take the picture".into()),
                };
                let _ = tx.send(taken);
            });
            unsafe { view.takeSnapshotWithConfiguration_completionHandler(Some(&config), &done) };
        })
        .map_err(|e| e.to_string())?;
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap_or_else(|_| Err("the picture was not taken in time".into())))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
fn png_of(image: &objc2_app_kit::NSImage) -> Result<Vec<u8>, String> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_foundation::NSDictionary;
    let tiff = image.TIFFRepresentation().ok_or("the picture has no pixels")?;
    let bitmap = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("the picture has no pixels")?;
    // SAFETY: an empty dictionary is a dictionary of properties
    let png = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.ok_or("could not make a PNG of the picture")?;
    Ok(png.to_vec())
}

#[cfg(target_os = "macos")]
async fn put_on_clipboard<R: Runtime>(webview: Webview<R>, png: Vec<u8>) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    // on the main thread, as AppKit's pasteboards are
    webview
        .run_on_main_thread(move || {
            use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
            use objc2_foundation::NSData;
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            // SAFETY: the name is a constant AppKit sets before the app runs
            let put = board.setData_forType(Some(&NSData::with_bytes(&png)), unsafe { NSPasteboardTypePNG });
            let _ = tx.send(put);
        })
        .map_err(|e| e.to_string())?;
    let put = tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false)).await.map_err(|e| e.to_string())?;
    if put { Ok(()) } else { Err("could not put the picture on the clipboard".into()) }
}

#[cfg(not(target_os = "macos"))]
async fn snapshot<R: Runtime>(_webview: &Webview<R>, _area: Area) -> Result<Vec<u8>, String> {
    Err("a picture of the note can be taken only on macOS so far".into())
}

#[cfg(not(target_os = "macos"))]
async fn put_on_clipboard<R: Runtime>(_webview: Webview<R>, _png: Vec<u8>) -> Result<(), String> {
    Err("a picture can be put on the clipboard only on macOS so far".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rana_note_is_written_as_each_format() {
        let rana = "# Hi\n\nsome **bold** and a [[Other]] link\n";
        let md = text_as(rana, types::NOTE, "T", Format::Markdown).unwrap();
        assert!(md.contains("**bold**") && md.contains("Other.md"), "{md}");
        let org = text_as(rana, types::NOTE, "T", Format::Org).unwrap();
        assert!(org.contains("* Hi") && org.contains("*bold*") && org.contains("Other.org"), "{org}");
        let html = text_as(rana, types::NOTE, "T", Format::Html).unwrap();
        assert!(html.contains("<title>T</title>") && (html.contains("<strong>bold</strong>") || html.contains("<b>bold</b>")), "{html}");
    }

    #[test]
    fn a_markdown_note_is_itself_as_markdown_and_read_for_the_rest() {
        let md = "# Hi\n\nsome **bold**\n";
        assert_eq!(text_as(md, types::MARKDOWN, "T", Format::Markdown).unwrap(), md);
        let org = text_as(md, types::MARKDOWN, "T", Format::Org).unwrap();
        assert!(org.contains("* Hi") && org.contains("*bold*"), "{org}");
    }

    #[test]
    fn only_the_menu_formats_and_text_notes() {
        assert!(format_named("rana").is_err() && format_named("txt").is_err() && format_named("md").is_ok());
        assert!(text_as("1", types::SCHEME, "T", Format::Markdown).is_err());
    }
}
