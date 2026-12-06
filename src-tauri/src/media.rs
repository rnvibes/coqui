//! Media files for the page. A file on disk is shown through the `media` scheme: the page gets
//! `<img src="media://localhost/file/<path>">` and the webview asks this module for the bytes, with
//! range requests so audio and video can seek. Nothing else decides what a file may be: the
//! operating system's permissions do.

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use std::io::{Read, Seek, SeekFrom};
use tauri::http::{header, Request, Response, StatusCode};

/// Everything but the characters `encodeURIComponent` leaves alone, so a whole path is one segment.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');

/// The most one response carries; a player asks again for the next part.
const CHUNK: u64 = 16 * 1024 * 1024;

/// Where the webview finds a custom scheme: its own on macOS and Linux, a host of http elsewhere.
pub(crate) const BASE: &str = if cfg!(any(windows, target_os = "android")) { "http://media.localhost" } else { "media://localhost" };

/// The address the page loads the file at `path` from.
pub fn file_url(path: &str) -> String {
    format!("{BASE}/file/{}", utf8_percent_encode(path, COMPONENT))
}

/// The file `file_url` gives the address of, for an address of one.
pub fn path_of(url: &str) -> Option<String> {
    let encoded = url.strip_prefix(BASE)?.strip_prefix("/file/")?;
    percent_decode_str(encoded).decode_utf8().ok().map(|p| p.into_owned())
}

/// The address the page loads the image kept in the note `id` from.
pub fn note_url(id: &str) -> String {
    format!("{BASE}/note/{}", utf8_percent_encode(id, COMPONENT))
}

/// The address an image in a keyring is loaded from: served only while its keyring is unlocked, and never kept by the
/// page (design/KEYRING.design.md). A note's `/note/` address is kept for good, so a member is never served at it.
pub fn sealed_url(id: &str) -> String {
    format!("{BASE}/sealed/{}", utf8_percent_encode(id, COMPONENT))
}

/// What a member of a locked keyring shows in its place.
const LOCKED_IMAGE: &str = "<svg xmlns='http://www.w3.org/2000/svg' width='240' height='80' viewBox='0 0 240 80'><rect width='240' height='80' rx='6' fill='#8884'/><text x='120' y='46' text-anchor='middle' font-family='sans-serif' font-size='14' fill='#888'>Locked image</text></svg>";

/// The type a file is served as, by its extension.
pub fn mime_of(path: &str) -> &'static str {
    let ext = std::path::Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "flac" => "audio/flac",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        _ => "application/octet-stream",
    }
}

/// `bytes=a-b`, `bytes=a-` or `bytes=-n` against a file of `len` bytes: the first and last byte wanted.
fn parse_range(value: &str, len: u64) -> Option<(u64, u64)> {
    let spec = value.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => {
            let n: u64 = n.parse().ok()?;
            (len.saturating_sub(n), len.checked_sub(1)?)
        }
        (a, "") => (a.parse().ok()?, len.checked_sub(1)?),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(len.checked_sub(1)?)),
    };
    (start <= end && start < len).then_some((start, end))
}

fn failure(status: StatusCode, message: impl Into<String>) -> Response<Vec<u8>> {
    Response::builder().status(status).header(header::CONTENT_TYPE, "text/plain").body(message.into().into_bytes()).unwrap()
}

/// The response to a request for `len` bytes of `mime`: all of them, or the range asked for, read by `read(first, last)`.
fn answer(request: &Request<Vec<u8>>, len: u64, mime: &str, cacheable: bool, read: &mut dyn FnMut(u64, u64) -> std::io::Result<Vec<u8>>) -> Response<Vec<u8>> {
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok()).map(|v| (v, parse_range(v, len)));
    let (status, start, end) = match range {
        Some((_, Some((start, end)))) => (StatusCode::PARTIAL_CONTENT, start, end.min(start + CHUNK - 1)),
        Some((_, None)) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(vec![])
                .unwrap()
        }
        None => (StatusCode::OK, 0, len.saturating_sub(1)),
    };
    let body = if len == 0 {
        vec![]
    } else {
        match read(start, end) {
            Ok(body) => body,
            Err(e) => return failure(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        }
    };
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if cacheable {
        response = response.header(header::CACHE_CONTROL, "private, max-age=31536000, immutable");
    }
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(body).unwrap()
}

/// A file on disk, at `/file/<path>`.
fn serve_file(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(encoded) = request.uri().path().strip_prefix("/file/") else {
        return failure(StatusCode::NOT_FOUND, "not found");
    };
    let Ok(path) = percent_decode_str(encoded).decode_utf8() else {
        return failure(StatusCode::BAD_REQUEST, "bad path");
    };
    let mut file = match std::fs::File::open(path.as_ref()) {
        Ok(f) => f,
        Err(e) => return failure(StatusCode::NOT_FOUND, e.to_string()),
    };
    let len = match file.metadata() {
        Ok(m) if m.is_file() => m.len(),
        Ok(_) => return failure(StatusCode::NOT_FOUND, "not a file"),
        Err(e) => return failure(StatusCode::NOT_FOUND, e.to_string()),
    };
    answer(request, len, mime_of(&path), false, &mut |start, end| {
        let mut body = vec![0u8; (end - start + 1) as usize];
        file.seek(SeekFrom::Start(start)).and_then(|_| file.read_exact(&mut body)).map(|_| body)
    })
}

/// The image kept in a note, at `/note/<id>`. Only an image note answers, and its bytes never change.
fn serve_note(request: &Request<Vec<u8>>, conn: &rusqlite::Connection) -> Response<Vec<u8>> {
    let Some(encoded) = request.uri().path().strip_prefix("/note/") else {
        return failure(StatusCode::NOT_FOUND, "not found");
    };
    let Ok(id) = percent_decode_str(encoded).decode_utf8() else {
        return failure(StatusCode::BAD_REQUEST, "bad id");
    };
    match crate::import::image_of(conn, &id) {
        Ok(Some((mime, bytes))) => answer(request, bytes.len() as u64, &mime, true, &mut |start, end| Ok(bytes[start as usize..=end as usize].to_vec())),
        Ok(None) => failure(StatusCode::NOT_FOUND, "no such image"),
        Err(e) => failure(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

/// An image in a keyring, at `/sealed/<id>`: its bytes while its keyring is unlocked, else a picture that says it is locked.
/// Neither is to be kept: the same address answers differently once the keyring is locked again.
fn serve_sealed(request: &Request<Vec<u8>>, session: &crate::vault::Session) -> Response<Vec<u8>> {
    let Some(encoded) = request.uri().path().strip_prefix("/sealed/") else {
        return failure(StatusCode::NOT_FOUND, "not found");
    };
    let Ok(id) = percent_decode_str(encoded).decode_utf8() else {
        return failure(StatusCode::BAD_REQUEST, "bad id");
    };
    let (mime, bytes) = session.sealed_image(&id).unwrap_or_else(|| ("image/svg+xml".into(), LOCKED_IMAGE.as_bytes().to_vec()));
    let mut response = answer(request, bytes.len() as u64, &mime, false, &mut |start, end| Ok(bytes[start as usize..=end as usize].to_vec()));
    response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    response
}

/// Answer one request of the `media` scheme: a file on disk, or an image in the open vault.
pub fn serve<R: tauri::Runtime>(app: &tauri::AppHandle<R>, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    use tauri::Manager;
    let path = request.uri().path();
    if path.starts_with("/note/") || path.starts_with("/sealed/") {
        let vault_id = request.uri().query().and_then(|q| url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == "vaultId").map(|(_, v)| v.into_owned()));
        let vault = match vault_id {
            Some(id) => match crate::session::lookup(app, &id) { Ok(vault) => vault, Err(e) => return failure(StatusCode::NOT_FOUND, e) },
            None => app.state::<crate::vault::AppState>().session.clone(),
        };
        let guard = crate::vault::hold(&vault);
        return match guard.as_ref() {
            Some(session) if request.uri().path().starts_with("/sealed/") => serve_sealed(&request, session),
            Some(session) => serve_note(&request, &session.conn),
            None => failure(StatusCode::NOT_FOUND, "no vault is open"),
        };
    }
    serve_file(&request)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_in_a_keyring_is_never_kept_and_says_it_is_locked_while_its_keyring_is() {
        let conn = crate::db::open_scratch().unwrap();
        let session = crate::vault::Session { conn, path: None, pages: Default::default(), last_viewed_file: None, safe_mode: false, open: Default::default() };
        let request = Request::builder().uri(sealed_url("some-id")).body(vec![]).unwrap();
        let r = serve_sealed(&request, &session);
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/svg+xml");
        assert!(String::from_utf8_lossy(r.body()).contains("Locked image"));
    }

    fn get(url: &str, range: Option<&str>) -> Response<Vec<u8>> {
        let mut request = Request::builder().uri(url);
        if let Some(r) = range {
            request = request.header(header::RANGE, r);
        }
        serve_file(&request.body(vec![]).unwrap())
    }

    #[test]
    fn a_path_is_one_url_segment_and_comes_back() {
        let path = "/Users/me/My Pictures/a b#c?d.png";
        let url = file_url(path);
        assert!(url.ends_with("/file/%2FUsers%2Fme%2FMy%20Pictures%2Fa%20b%23c%3Fd.png"), "{url}");
        let uri: tauri::http::Uri = url.parse().unwrap();
        let back = percent_decode_str(uri.path().strip_prefix("/file/").unwrap()).decode_utf8().unwrap();
        assert_eq!(back, path);
    }

    #[test]
    fn an_image_kept_in_a_note_is_served_whole_or_by_range_and_only_when_it_is_one() {
        let conn = crate::db::open_scratch().unwrap();
        let add = |id: &str, ty: &str, data: Option<&[u8]>| {
            conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified, data) VALUES (?1, ?1, 'text', ?2, 'x', 'x', ?3)", rusqlite::params![id, ty, data]).unwrap();
        };
        add("img", "image/png", Some(b"0123456789"));
        add("txt", "text/plain", None);
        add("sneaky", "text/plain", Some(b"secret")); // bytes under a type that is not an image are not served
        let ask = |id: &str, range: Option<&str>| {
            let mut r = Request::builder().uri(note_url(id));
            if let Some(range) = range {
                r = r.header(header::RANGE, range);
            }
            serve_note(&r.body(vec![]).unwrap(), &conn)
        };
        let whole = ask("img", None);
        assert_eq!((whole.status(), whole.body().as_slice()), (StatusCode::OK, &b"0123456789"[..]));
        assert_eq!(whole.headers()[header::CONTENT_TYPE], "image/png");
        assert!(whole.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
        let part = ask("img", Some("bytes=3-5"));
        assert_eq!((part.status(), part.body().as_slice()), (StatusCode::PARTIAL_CONTENT, &b"345"[..]));
        assert_eq!(ask("img", Some("bytes=50-")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        for id in ["txt", "sneaky", "nothing", "../img"] {
            assert_eq!(ask(id, None).status(), StatusCode::NOT_FOUND, "{id}");
        }
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-3", 10), Some((0, 3)));
        assert_eq!(parse_range("bytes=4-", 10), Some((4, 9)));
        assert_eq!(parse_range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(parse_range("bytes=2-99", 10), Some((2, 9)));
        assert_eq!(parse_range("bytes=10-", 10), None);
        assert_eq!(parse_range("bytes=5-2", 10), None);
        assert_eq!(parse_range("items=0-1", 10), None);
        assert_eq!(parse_range("bytes=0-1", 0), None);
    }

    #[test]
    fn a_file_is_served_whole_or_by_range_with_its_type() {
        let file = std::env::temp_dir().join("coqui-media-serve.mp3");
        std::fs::write(&file, b"0123456789").unwrap();
        let url = file_url(&file.to_string_lossy());
        let whole = get(&url, None);
        assert_eq!((whole.status(), whole.body().as_slice()), (StatusCode::OK, &b"0123456789"[..]));
        assert_eq!(whole.headers()[header::CONTENT_TYPE], "audio/mpeg");
        let part = get(&url, Some("bytes=2-4"));
        assert_eq!((part.status(), part.body().as_slice()), (StatusCode::PARTIAL_CONTENT, &b"234"[..]));
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 2-4/10");
        assert_eq!(get(&url, Some("bytes=20-")).status(), StatusCode::RANGE_NOT_SATISFIABLE);
        std::fs::remove_file(file).ok();
        assert_eq!(get(&url, None).status(), StatusCode::NOT_FOUND);
        assert_eq!(get("media://localhost/other", None).status(), StatusCode::NOT_FOUND);
    }
}
