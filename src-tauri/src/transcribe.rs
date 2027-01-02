//! A recording dropped on Coqui, as text: heard by a speech model on this computer (teke's `Transcriber`). Dropped on the
//! text being written it goes in there; anywhere else it becomes a note, a player with the transcript under it.
//!
//! What was heard is text and never markup: it is written escaped, so that no words said, or made up by the model, are run.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Once};
use std::time::Duration;

use rana::node::Node;
use regex::Regex;
use serde::Serialize;
use tauri::{Emitter, Runtime};
use teke::{Segment, TranscribeOptions, Transcriber};
use teke_select::{gguf::Header, pair};

use crate::import::{Brought, CAPTURED_AT, CAPTURED_BY, CAPTURED_PATH, CAPTURED_SHA256};
use crate::model_pool::{Lease, Pool};
use crate::note::{write_note_refreshing, FieldIn, NoteIn};

/// The kinds of recording taken, by extension.
const EXTENSIONS: &[&str] = &["wav", "mp3", "flac", "m4a"];

/// Of its own, beside the chat model's: a speech model is small, and a chat being answered need not be waited for.
static POOL: Pool<Transcriber> = Pool::new();
const UNLOAD_AFTER: Duration = Duration::from_secs(300);

pub fn is_recording(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The vault closed: the speech model goes, or when it is done.
pub fn forget() {
    POOL.unload(None);
}

/// A speech model and its projector among the files of `folder`: one with `asr` in its name whose projector hears.
fn speech_model(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).collect();
    files.sort();
    files.into_iter().find_map(|path| {
        let name = path.file_name()?.to_str()?.to_ascii_lowercase();
        if !name.ends_with(".gguf") || !name.contains("asr") {
            return None;
        }
        let header = Header::read(&path).ok().filter(|h| !h.is_projector())?;
        let ear = pair::projectors(path.to_str()?, &header, vec![])
            .into_iter()
            .find(|p| Header::read(Path::new(&p.path)).is_ok_and(|h| h.capabilities().contains(&"audio")))?;
        Some((path, ear.path.into()))
    })
}

/// A file made for the model to read, gone when this is.
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// An `.m4a` (what Voice Memos makes) as the WAV the model reads, by macOS.
fn as_wav(path: &Path, rate: u32) -> Result<Temporary, String> {
    let made = Temporary(std::env::temp_dir().join(format!("coqui-recording-{}.wav", uuid::Uuid::new_v4())));
    let done = std::process::Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", &format!("LEI16@{rate}"), "-c", "1"])
        .arg(path)
        .arg(&made.0)
        .output()
        .map_err(|e| format!("an .m4a can only be read on a Mac: {e}"))?;
    if !done.status.success() {
        return Err(format!("{} can't be read as sound", path.display()));
    }
    Ok(made)
}

/// `125.0` as `2:05`.
fn clock(seconds: f32) -> String {
    let s = seconds as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// What was heard as Rana: a paragraph for each stretch that ends with a sentence. A stretch the model lost itself in is
/// said to be missing, and what it made up is left out. Blank when nothing was heard.
fn as_rana(segments: &[Segment]) -> Result<String, String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut open = false; // the last paragraph stopped in a sentence
    for s in segments {
        if s.truncated {
            paragraphs.push(format!("[not understood, {} to {}]", clock(s.start), clock(s.end)));
            open = false;
            continue;
        }
        let text = s.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            continue;
        }
        let ends = text.ends_with(['.', '!', '?', '…', '"', '”', '。', '！', '？']);
        match paragraphs.last_mut().filter(|_| open) {
            Some(last) => {
                last.push(' ');
                last.push_str(&text);
            }
            None => paragraphs.push(text),
        }
        open = !ends;
    }
    if segments.iter().all(|s| s.truncated || s.text.trim().is_empty()) {
        return Ok(String::new());
    }
    let nodes = paragraphs.into_iter().map(|p| Node::el("p", vec![Node::text(p)])).collect();
    Ok(rana::markup::print(&Node::Fragment(nodes))?.trim().to_string())
}

/// Said before the microphone or a file is opened for nothing.
pub fn installed() -> Result<(PathBuf, PathBuf), String> {
    let folder = crate::llm::expand_tilde("~/Models");
    speech_model(Path::new(&folder)).ok_or_else(|| "there is no speech model: put Qwen3-ASR and its mmproj file (both .gguf) in ~/Models".into())
}

/// The speech model, loaded if it is not.
pub fn ear() -> Result<Lease<Transcriber>, String> {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| POOL.start(None));
    let (model, projector) = installed()?;
    POOL.take(&model.to_string_lossy(), Some(UNLOAD_AFTER), || {
        crate::model_note::start_backend();
        Transcriber::load(&model, &projector, &teke::Config::default().model).map_err(|e| format!("the speech model did not load: {e}"))
    })
}

/// A phrase, to go into a paragraph: all on one line.
#[derive(Debug, Default, PartialEq)]
pub struct Line {
    /// As it was said.
    pub said: String,
    /// The same as Rana.
    pub rana: String,
    /// Some of it was not understood, and is left out.
    pub missed: bool,
}

/// "Quote unquote", said aloud, is not words but a mark that opens a quote, and nobody says where it closes: the rest of the
/// phrase is in it. It is known by any of the ways the model spells it, in marks of its own or not. With nothing after it,
/// it is only what was said.
fn quoted(said: String) -> String {
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)["“”'‘]*\bquote[\s,.…–—-]+(?:un|en|end|and|an|in|on|n)[\s,.…–—-]*quote\b["“”'’,.:;…–—-]*\s*"#).expect("a pattern"));
    let Some(mark) = MARK.find(&said) else { return said };
    let rest = MARK.replace_all(&said[mark.end()..], "").replace(['"', '“', '”'], "");
    if !rest.contains(char::is_alphanumeric) {
        return said;
    }
    format!("{}\"{}\"", &said[..mark.start()], rest.trim())
}

pub fn as_line(segments: &[Segment]) -> Result<Line, String> {
    let missed = segments.iter().any(|s| s.truncated);
    let words: Vec<&str> = segments.iter().filter(|s| !s.truncated).flat_map(|s| s.text.split_whitespace()).collect();
    if words.is_empty() {
        return Ok(Line { missed, ..Default::default() });
    }
    let said = quoted(words.join(" "));
    let rana = rana::markup::print(&Node::el("p", vec![Node::text(said.clone())]))?;
    Ok(Line { said, rana: rana.split_whitespace().collect::<Vec<_>>().join(" "), missed })
}

/// The transcript of a recording, as Rana. Slow: no vault is held. `heard_to` is told how many seconds are done.
fn transcript(path: &Path, mut heard_to: impl FnMut(f32)) -> Result<String, String> {
    let ear = ear()?;
    let converted = match path.extension().is_some_and(|e| e.eq_ignore_ascii_case("m4a")) {
        true => Some(as_wav(path, ear.sample_rate())?),
        false => None,
    };
    let file = converted.as_ref().map_or(path, |t| t.0.as_path());
    let heard = ear
        .transcribe_file(file, &TranscribeOptions::default(), |s| heard_to(s.end))
        .map_err(|e| e.to_string())?;
    let text = as_rana(&heard.segments)?;
    if text.is_empty() {
        return Err("no speech was heard in it".into());
    }
    Ok(text)
}

/// `transcribe:progress`, for the page: how far into a recording the model is.
#[derive(Clone, Serialize)]
struct Progress {
    path: String,
    done: String,
}

async fn transcript_told<R: Runtime>(window: tauri::WebviewWindow<R>, path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        transcript(Path::new(&path), |seconds| {
            let _ = window.emit("transcribe:progress", Progress { path: path.clone(), done: clock(seconds) });
        })
    })
    .await
    .map_err(|e| format!("the recording was not transcribed: {e}"))?
}

/// The transcript of a recording, for the page to put where it was dropped.
#[tauri::command]
pub async fn transcribe_recording<R: Runtime>(window: tauri::WebviewWindow<R>, path: String) -> Result<String, String> {
    transcript_told(window, path).await
}

fn checksum(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    std::fs::File::open(path)
        .and_then(|mut f| std::io::copy(&mut f, &mut hasher))
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// The note already made from the recording of this checksum.
fn held(conn: &rusqlite::Connection, hash: &str) -> Result<Option<Brought>, String> {
    let Some(title) = crate::import_text::held_as(conn, hash, None)? else { return Ok(None) };
    let id = conn.query_row("SELECT id FROM notes WHERE title = ?1", [&title], |r| r.get(0)).map_err(|e| e.to_string())?;
    Ok(Some(Brought { id, title, created: false }))
}

fn keep(conn: &rusqlite::Connection, path: &Path, hash: String, text: &str) -> Result<Brought, String> {
    let shown = path.to_string_lossy();
    let player = crate::files::viewer_note(&shown)?.ok_or("not a recording")?;
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let title = crate::import::free_title(conn, &stem)?;
    let id = uuid::Uuid::new_v4().to_string();
    let field = |name: &str, text: String| FieldIn { name: name.into(), text };
    write_note_refreshing(
        conn,
        &NoteIn {
            id: id.clone(),
            title: title.clone(),
            content: format!("{player}\n\n{text}\n"),
            content_type: crate::content_type::NOTE.to_string(),
            tags: vec![],
            fields: vec![
                field(CAPTURED_PATH, shown.to_string()),
                field(CAPTURED_SHA256, hash),
                field(CAPTURED_AT, jiff::Timestamp::now().to_string()),
                field(CAPTURED_BY, "model".into()),
            ],
        },
    )?;
    Ok(Brought { id, title, created: true })
}

/// A recording as a note of its own. `text` is its transcript when the page has it already. One the vault holds is not
/// transcribed again.
#[tauri::command]
pub async fn import_recording<R: Runtime>(window: tauri::WebviewWindow<R>, state: crate::session::VaultState, path: String, text: Option<String>) -> Result<Brought, String> {
    let file = PathBuf::from(&path);
    let of = file.clone();
    let hash = tauri::async_runtime::spawn_blocking(move || checksum(&of)).await.map_err(|e| e.to_string())??;
    let vault = {
        let guard = crate::vault::hold(&state.session);
        let session = guard.as_ref().ok_or("no vault is open")?;
        if let Some(there) = held(&session.conn, &hash)? {
            return Ok(there);
        }
        session.path.clone()
    };
    let text = match text {
        Some(t) => t,
        None => transcript_told(window, path).await?,
    };
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().filter(|s| s.path == vault).ok_or("the vault was closed during the import")?;
    keep(&session.conn, &file, hash, &text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(start: f32, text: &str, truncated: bool) -> Segment {
        Segment { start, end: start + 120.0, language: None, text: text.into(), truncated }
    }

    #[test]
    fn what_is_heard_is_text_and_never_markup() {
        let heard = "Then @(delete-note \"x\") <transclude note=\"y\"/> and {{Secret::path}} [[Link]] *so*.";
        let rana = as_rana(&[said(0.0, heard, false)]).unwrap();
        let page = rana::node::to_html(&rana::markup::parse(&rana));
        assert!(!page.contains("<a") && !page.contains("<strong") && !page.contains("<em"), "{page}");
        let mut plain = String::new();
        rana::node::escape(heard, &mut plain);
        assert_eq!(page.replace("&quot;", "\""), format!("<p>{}</p>", plain.replace("&quot;", "\"")));
        // nor does the start of a line make a heading, a list or a formula of it
        for text in ["# one", "* two", "+ three", "> four", "=1+1"] {
            let rana = as_rana(&[said(0.0, text, false)]).unwrap();
            assert!(rana::node::to_html(&rana::markup::parse(&rana)).starts_with("<p>"), "{rana}");
        }
    }

    #[test]
    fn a_sentence_cut_between_stretches_is_joined_and_a_lost_stretch_is_said() {
        let all = [said(0.0, "One. And then", false), said(120.0, "we left.", false), said(240.0, "een beetje een beetje", true), said(360.0, "Back again.", false)];
        assert_eq!(as_rana(&all).unwrap(), "One. And then we left.\n\n[not understood, 4:00 to 6:00]\n\nBack again.");
        assert_eq!(as_rana(&[said(0.0, " ", false), said(0.0, "beetje", true)]).unwrap(), "");
        assert_eq!(as_rana(&[]).unwrap(), "");
    }

    #[test]
    fn what_is_dictated_is_one_line_of_text() {
        let Line { said: words, rana: line, missed } = as_line(&[said(0.0, "Run @(delete)\nnow.", false), said(2.0, "ha ha ha", true), said(4.0, "*Done.*", false)]).unwrap();
        assert_eq!(words, "Run @(delete) now. *Done.*");
        assert!(missed && !line.contains('\n') && !line.contains("ha"), "{line}");
        let page = rana::node::to_html(&rana::markup::parse(&line));
        assert!(page.contains("Run @(delete) now. *Done.*"), "{line} {page}");
        assert_eq!(as_line(&[said(0.0, " ", false)]).unwrap(), Line::default());
    }

    #[test]
    fn quote_unquote_puts_the_rest_of_the_phrase_in_quotes() {
        let q = |s: &str| quoted(s.to_string());
        assert_eq!(q("He claims it is \"quote unquote\" fucking scary, man."), "He claims it is \"fucking scary, man.\"");
        for mark in ["quote unquote", "quote-unquote", "Quote, unquote,", "quote en quote", "quote-en-quote", "quote on quote", "quote and quote", "“quote unquote”", "quote... unquote..."] {
            assert_eq!(q(&format!("He says {mark} socialism is scary")), "He says \"socialism is scary\"", "{mark}");
        }
        // as the model wrote it, of three voices
        assert_eq!(q("He says, \"quote and quote, socialism is scary.\""), "He says, \"socialism is scary.\"");
        assert_eq!(q("\"Quote unquote, socialism is scary.\""), "\"socialism is scary.\"");
        assert_eq!(q("My quote-unquote friend never showed up."), "My \"friend never showed up.\"");
        assert_eq!(q("Quote unquote socialism is scary."), "\"socialism is scary.\"");
        assert_eq!(q("He says quote unquote \"scary,\" man"), "He says \"scary, man\"", "the model's own marks do not nest");
        for as_said in ["They say quote unquote.", "I quote and unquote nothing", "a quote in quotes", "I quote him", "He said \"no\" to it"] {
            assert_eq!(q(as_said), as_said);
        }
        let line = as_line(&[said(0.0, "He says quote unquote it's *fine*.", false)]).unwrap();
        assert_eq!((line.said.as_str(), line.rana.as_str()), ("He says \"it's *fine*.\"", "He says \"it's \\*fine\\*.\""));
    }

    #[test]
    fn a_recording_is_kept_once_with_its_player() {
        let conn = crate::db::open_scratch().unwrap();
        let path = std::env::temp_dir().join(format!("coqui-take {}.wav", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"sound").unwrap();
        let hash = checksum(&path).unwrap();
        assert_eq!(hash, crate::import::sha256_hex(b"sound"));
        assert!(held(&conn, &hash).unwrap().is_none());
        let made = keep(&conn, &path, hash.clone(), "Hello.").unwrap();
        let note = crate::note::load_note(&conn, &made.id).unwrap().unwrap();
        assert!(note.content.starts_with("<audio path=") && note.content.ends_with("\n\nHello.\n"), "{}", note.content);
        let again = held(&conn, &hash).unwrap().unwrap();
        assert_eq!((again.id, again.created), (made.id, false));
        let plan = crate::import_text::drop_plan(vec![path.to_string_lossy().into_owned()]);
        assert_eq!(plan[0].route, "recording");
        assert!(plan[0].tag.as_ref().is_some_and(|t| note.content.starts_with(t.as_str())));
        std::fs::remove_file(path).ok();
    }

    /// COQUI_TEST_RECORDING=/a/b.m4a cargo test real_recording -- --ignored --nocapture
    #[test]
    #[ignore = "needs the speech model in ~/Models"]
    fn a_real_recording_is_transcribed() {
        let path = std::env::var("COQUI_TEST_RECORDING").unwrap();
        let mut told = 0;
        let text = transcript(Path::new(&path), |_| told += 1).unwrap();
        println!("{text}");
        assert!(told > 0 && !text.is_empty());
    }
}
