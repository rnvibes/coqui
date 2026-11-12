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
const BASE: &str = if cfg!(any(windows, target_os = "android")) { "http://media.localhost" } else { "media://localhost" };

/// The address the page loads the file at `path` from.
pub fn file_url(path: &str) -> String {
    format!("{BASE}/file/{}", utf8_percent_encode(path, COMPONENT))
}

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

/// Answer one request of the `media` scheme.
pub fn serve(request: Request<Vec<u8>>) -> Response<Vec<u8>> {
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
    let mut body = vec![0u8; if len == 0 { 0 } else { (end - start + 1) as usize }];
    if let Err(e) = file.seek(SeekFrom::Start(start)).and_then(|_| file.read_exact(&mut body)) {
        return failure(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, mime_of(&path))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, body.len())
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
    if status == StatusCode::PARTIAL_CONTENT {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(body).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(url: &str, range: Option<&str>) -> Response<Vec<u8>> {
        let mut request = Request::builder().uri(url);
        if let Some(r) = range {
            request = request.header(header::RANGE, r);
        }
        serve(request.body(vec![]).unwrap())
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
