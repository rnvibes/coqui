//! The setup of a model, for a person who knows nothing of `.gguf` files: one that is searched for on Hugging Face, or a
//! file they have. The choosing is teke's (`teke_select`): what this machine can run, the search, the download, and which
//! projector may be a model's. This presents it to the page, and saves what was chosen as the notes an import makes.

use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

use rusqlite::Connection;
use serde::Serialize;
use tauri::State;
use teke_select::pair::{self, file_name, Projector};
use teke_select::{Download, Found, Machine, Opened, Order, Selector, Web};

use crate::gguf::Header;
use crate::model_note::{self, plain, FIELD_FILE, FIELD_PATH};
use crate::note::{load_note, write_note, FieldIn, NoteIn, NoteOut};
use crate::vault::AppState;

/// Teke's way to the internet: Coqui's one way, and only to Hugging Face.
struct Hub;

impl Web for Hub {
    fn text(&self, url: &str, max: u64) -> Result<String, String> {
        crate::net::read_text(hub(url)?, max)
    }
    fn open(&self, url: &str, from: u64) -> Result<Opened, String> {
        let (resumed, body) = crate::net::open_file(hub(url)?, from)?;
        Ok((resumed, body as Box<dyn Read>))
    }
}

fn hub(url: &str) -> Result<&str, String> {
    url.starts_with("https://huggingface.co/").then_some(url).ok_or_else(|| "a model comes only from huggingface.co".into())
}

static SELECTOR: LazyLock<Selector> = LazyLock::new(|| Selector::new(Hub));

/// The folder proposed for a first download.
fn folder() -> String {
    crate::llm::expand_tilde("~/Models")
}

#[derive(Serialize)]
pub struct Setup {
    machine: Machine,
    folder: String,
    download: Download,
}

/// Whether new chats have no model.
pub fn needed(conn: &Connection) -> Result<bool, String> {
    let Ok(id) = crate::note::find_note_id(conn, crate::llm::CHAT_TEMPLATE) else { return Ok(false) };
    Ok(load_note(conn, &id)?.is_some_and(|t| model_note::spec_of(&t).is_empty()))
}

#[tauri::command(async)]
pub fn setup_needed(state: State<AppState>) -> Result<bool, String> {
    let guard = crate::vault::hold(&state.session);
    needed(&guard.as_ref().ok_or_else(crate::note::no_vault)?.conn)
}

/// What the setup begins with. Nothing is asked of the internet.
#[tauri::command(async)]
pub fn setup_state() -> Setup {
    let folder = folder();
    Setup { machine: Machine::probe(Path::new(&folder)), folder, download: SELECTOR.status() }
}

/// Only the words and the order are sent: what does not fit is left out here.
#[tauri::command(async)]
pub fn setup_search(words: String, order: Order) -> Result<Found, String> {
    SELECTOR.search(&Machine::probe(Path::new(&folder())), &words, order)
}

#[tauri::command(async)]
pub fn setup_download(repo: String, choice: String, projector: Option<String>, folder: String) -> Result<Download, String> {
    SELECTOR.download(&repo, &choice, projector.as_deref(), Path::new(&crate::llm::expand_tilde(folder.trim())))
}

#[tauri::command(async)]
pub fn setup_download_resume() -> Result<Download, String> {
    SELECTOR.resume()
}

#[tauri::command]
pub fn setup_download_status() -> Download {
    SELECTOR.status()
}

#[tauri::command]
pub fn setup_download_stop() {
    SELECTOR.stop()
}

/// Put away a download that was stopped or failed. Its files are left, and downloading it again goes on from them.
#[tauri::command]
pub fn setup_download_clear() {
    SELECTOR.clear()
}

// ---- a file there is ----

#[derive(Serialize, Debug)]
pub struct Look {
    title: String,
    path: String,
    file: String,
    size: u64,
    capabilities: String,
    /// The settings its chats begin with, for Advanced.
    settings: Vec<(String, String)>,
    /// The projector the note it has already names, as written.
    mmproj: String,
    /// What may be its projectors: a guess, for a person to say yes to.
    projectors: Vec<Projector>,
}

/// The settings that Advanced offers, with the least and the most each may be.
const ADVANCED: [(&str, f64, f64); 7] = [
    ("context-window", 512.0, 10_000_000.0),
    ("max-tokens", 1.0, 10_000_000.0),
    ("temperature", 0.0, 5.0),
    ("top-p", 0.0, 1.0),
    ("top-k", 0.0, 100_000.0),
    ("min-p", 0.0, 1.0),
    ("repeat-penalty", 0.0, 10.0),
];
const WHOLE: [&str; 3] = ["context-window", "max-tokens", "top-k"];

/// The projectors that have a note.
fn known_projectors(conn: &Connection) -> Result<Vec<String>, String> {
    let paths = conn
        .prepare(
            "SELECT p.value_text FROM note_field p JOIN note_field c ON c.note_id = p.note_id AND c.name = 'capabilities'
             WHERE p.name = ?1 AND c.value_text LIKE '%projector%' ORDER BY p.value_text",
        )
        .and_then(|mut s| s.query_map([FIELD_PATH], |r| r.get::<_, Option<String>>(0))?.collect::<Result<Vec<_>, _>>())
        .map_err(|e| e.to_string())?;
    Ok(paths.into_iter().flatten().collect())
}

/// What a file someone chose is, and what it would be saved as.
pub fn look(conn: &Connection, path: &str) -> Result<Look, String> {
    let path = model_note::file_path(path)?;
    let h = Header::read(Path::new(&path))?;
    let caps = h.capabilities().join(" ");
    if h.is_projector() {
        return Err(format!("{} is a projector, the part of a model that looks at pictures. Choose the model itself: the larger file", file_name(&path)));
    }
    if caps == "embed" {
        return Err(format!("{} is a model for search, and does not answer. Choose one that chats", file_name(&path)));
    }
    let kept = match model_note::with_path(conn, &path)? {
        Some((id, _)) => load_note(conn, &id)?,
        None => None,
    };
    let settings = match &kept {
        Some(n) => ADVANCED.iter().map(|(name, ..)| (name.to_string(), plain(n, name).to_string())).collect(),
        None => {
            let fields = model_note::fields_of(&path, &h);
            ADVANCED.iter().map(|(name, ..)| (name.to_string(), fields.iter().find(|f| f.name == *name).map(|f| f.text.clone()).unwrap_or_default())).collect()
        }
    };
    Ok(Look {
        mmproj: kept.as_ref().map(|n| plain(n, crate::llm::FIELD_MMPROJ).to_string()).unwrap_or_default(),
        title: kept.map_or_else(|| model_note::titled(&path, &h), |n| n.title),
        file: file_name(&path),
        size: std::fs::metadata(&path).map_or(0, |m| m.len()),
        capabilities: caps,
        settings,
        projectors: pair::projectors(&path, &h, known_projectors(conn)?),
        path,
    })
}

#[tauri::command(async)]
pub fn setup_look(state: State<AppState>, path: String) -> Result<Look, String> {
    let guard = crate::vault::hold(&state.session);
    look(&guard.as_ref().ok_or_else(crate::note::no_vault)?.conn, &path)
}

/// A projector someone chose by hand.
#[tauri::command(async)]
pub fn setup_projector(path: String) -> Result<Projector, String> {
    Projector::read(&model_note::file_path(&path)?)
}

fn checked(settings: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for (name, text) in settings {
        let text = text.trim();
        let Some((_, least, most)) = ADVANCED.iter().find(|(n, ..)| n == name) else {
            return Err(format!("`{name}` is not a setting of the setup"));
        };
        // what a note says by an expression is its own
        if !text.is_empty() && !model_note::is_expression(text) {
            let n: f64 = text.parse().map_err(|_| format!("`{name}` is a number, and not \"{text}\""))?;
            if !n.is_finite() || n < *least || n > *most || (WHOLE.contains(&name.as_str()) && n.fract() != 0.0) {
                return Err(format!("`{name}` cannot be {text}"));
            }
        }
        out.push((name.clone(), text.to_string()));
    }
    Ok(out)
}

fn with_fields(conn: &Connection, id: &str, set: &[(String, String)]) -> Result<NoteOut, String> {
    let n = load_note(conn, id)?.ok_or_else(|| "that note is gone".to_string())?;
    let mut fields: Vec<FieldIn> = n.fields.into_iter().map(|f| FieldIn { name: f.name, text: f.text }).collect();
    for (name, text) in set {
        match fields.iter_mut().find(|f| f.name == *name) {
            Some(f) => f.text = text.clone(),
            None if text.is_empty() => {}
            None => fields.push(FieldIn { name: name.clone(), text: text.clone() }),
        }
    }
    write_note(conn, &NoteIn { id: n.id, title: n.title, content: n.content, content_type: n.content_type, tags: n.tags, fields })?;
    load_note(conn, id)?.ok_or_else(|| "that note is gone".to_string())
}

/// Where a projector's note is written in its model's: by its field, so that moving the file is one change, or by the path
/// when its title cannot be written between braces.
fn projector_field(projector: &NoteOut) -> String {
    let written = format!("{{{{{}::{FIELD_PATH}}}}}", projector.title);
    match rana::markup::transclude::transclusion(&written) {
        Some(Ok(t)) if t.len == written.len() && t.title(&written) == Some(projector.title.as_str()) => written,
        _ => plain(projector, FIELD_PATH).to_string(),
    }
}

/// Make the notes of the model (and of its projector) and have new chats use it. All of it or none.
pub fn save(conn: &Connection, path: &str, title: Option<&str>, mmproj: Option<&str>, settings: &[(String, String)]) -> Result<NoteOut, String> {
    let mut set = checked(settings)?;
    let template = crate::note::find_note_id(conn, crate::llm::CHAT_TEMPLATE)?;
    let scope = crate::note::Scope::begin(conn)?;
    if let Some(p) = mmproj.filter(|p| !p.trim().is_empty()) {
        if !Header::read(Path::new(&model_note::file_path(p)?))?.is_projector() {
            return Err(format!("{} is not a projector", file_name(p)));
        }
        let id = model_note::import_as(conn, p, title.map(|t| format!("{t} mmproj")).as_deref())?;
        let projector = load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string())?;
        set.push((crate::llm::FIELD_MMPROJ.to_string(), projector_field(&projector)));
    }
    let id = model_note::import_as(conn, path, title)?;
    let model = with_fields(conn, &id, &set)?;
    if plain(&model, FIELD_FILE).is_empty() {
        return Err(format!("\"{}\" is not a model's note", model.title));
    }
    model_note::set_model(conn, &template, plain(&model, FIELD_PATH))?;
    scope.commit()?;
    load_note(conn, &id)?.ok_or_else(|| "that note is gone".to_string())
}

/// A model that was just downloaded takes the title it was found by, which its header may not have.
#[tauri::command(async)]
pub fn setup_save(state: State<AppState>, path: String, mmproj: Option<String>, settings: Vec<(String, String)>) -> Result<NoteOut, String> {
    let download = SELECTOR.status();
    let downloaded = download.path.as_deref() == Some(Path::new(&path));
    let guard = crate::vault::hold(&state.session);
    let conn = &guard.as_ref().ok_or_else(crate::note::no_vault)?.conn;
    let saved = save(conn, &path, downloaded.then_some(download.title.as_str()), mmproj.as_deref(), &settings)?;
    // a download that has been put to use is not offered again
    if downloaded {
        SELECTOR.clear();
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use crate::gguf::{made, Value};

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Dir {
            let d = std::env::temp_dir().join(format!("coqui-setup-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&d).unwrap();
            Dir(d)
        }
        fn file(&self, name: &str, keys: &[(&str, &str)]) -> String {
            let p = self.0.join(name);
            let keys: Vec<(&str, Value)> = keys.iter().map(|(k, v)| (*k, Value::Text(v.to_string()))).collect();
            std::fs::write(&p, made::bytes(&keys)).unwrap();
            p.to_string_lossy().into_owned()
        }
        fn model(&self, file: &str, name: &str) -> String {
            self.file(file, &[("general.name", name), ("tokenizer.chat_template", "t")])
        }
        fn projector(&self, file: &str, name: &str) -> String {
            self.file(file, &[("general.name", name), ("general.type", "mmproj")])
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn vault() -> Connection {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        conn
    }

    fn names(l: &Look) -> Vec<&str> {
        l.projectors.iter().map(|p| p.file.as_str()).collect()
    }

    #[test]
    fn a_model_and_its_projector_become_notes_that_new_chats_use() {
        let (conn, dir) = (vault(), Dir::new());
        let (model, eye) = (dir.model("m.gguf", "Gemma"), dir.projector("mmproj.gguf", "Gemma"));
        assert!(needed(&conn).unwrap());
        let l = look(&conn, &model).unwrap();
        assert_eq!((l.title.as_str(), names(&l)), ("Gemma", vec!["mmproj.gguf"]));
        assert!(needed(&conn).unwrap() && crate::note::find_note_id(&conn, "Gemma").is_err(), "looking keeps nothing");
        let set = vec![("temperature".to_string(), "0.3".to_string()), ("top-k".to_string(), "".to_string())];
        let note = save(&conn, &model, None, Some(&eye), &set).unwrap();
        assert_eq!((plain(&note, "mmproj-model"), plain(&note, "temperature")), ("{{Gemma mmproj::path}}", "0.3"));
        assert!(!needed(&conn).unwrap());
        let chat = crate::llm::open_chat_in(&conn).unwrap();
        let chat = model_note::with_settings(&conn, &chat).unwrap();
        assert_eq!(model_note::choose(&conn, &chat).unwrap().path, model);
        assert_eq!(model_note::mmproj_of(&chat).unwrap(), eye);
        // the template and a new chat leave the projector blank, and show what it comes to: the model's
        for blank in [load_note(&conn, "builtin:template-chat").unwrap().unwrap(), crate::llm::open_chat_in(&conn).unwrap()] {
            assert_eq!(plain(&blank, "mmproj-model"), "", "{}", blank.title);
            let shown = model_note::inherited_settings(&conn, &blank).unwrap();
            let of = |name: &str| shown.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone());
            assert_eq!(of("mmproj-model").as_deref(), Some(eye.as_str()), "{}", blank.title);
            assert_eq!(of("temperature").as_deref(), Some("0.3"));
            assert_eq!(of("top-p").as_deref(), Some("llama.cpp's default"));
            assert_eq!((of("context-window").as_deref(), of("thinking-budget").as_deref()), (Some("32768"), Some("4096")));
            assert_eq!((of("model"), of("thinking")), (None, None), "what it says itself is not shown again");
        }
        // again is the same notes, and what it has is what is offered
        assert_eq!(look(&conn, &model).unwrap().settings.iter().find(|(n, _)| n == "temperature").unwrap().1, "0.3");
        assert_eq!(save(&conn, &model, None, None, &[]).unwrap().id, note.id);
        assert_eq!(plain(&load_note(&conn, &note.id).unwrap().unwrap(), "mmproj-model"), "{{Gemma mmproj::path}}", "a projector not chosen now is not taken away");
    }

    #[test]
    fn a_projector_is_paired_by_the_name_in_its_header_and_by_what_both_were_made_from() {
        let (conn, dir, other) = (vault(), Dir::new(), Dir::new());
        let base = |file: &str, name: &str, kind: &str, base: &str| dir.file(file, &[("general.name", name), ("general.type", kind), ("general.base_model.0.name", base)]);
        let e4b = base("e4b.gguf", "Hf", "model", "Gemma 4 E4B It");
        base("mmproj-e4b.gguf", "Hf", "mmproj", "Gemma 4 E4B It");
        base("mmproj-12b.gguf", "Hf", "mmproj", "Gemma 4 12B It");
        dir.projector("mmproj-nameless.gguf", "");
        dir.projector("mmproj-unsaid.gguf", "hf ");
        dir.projector("mmproj-other.gguf", "Qwen");
        dir.model("twin.gguf", "Hf");
        std::fs::write(dir.0.join("broken.gguf"), "x").unwrap();
        assert_eq!(names(&look(&conn, &e4b).unwrap()), ["mmproj-e4b.gguf", "mmproj-unsaid.gguf"]);
        let nameless = dir.model("n.gguf", "");
        assert!(names(&look(&conn, &nameless).unwrap()).is_empty(), "no name is not the same name");
        // one in the folder that has its note is there once
        model_note::import(&conn, &dir.0.join("mmproj-e4b.gguf").to_string_lossy()).unwrap();
        assert_eq!(names(&look(&conn, &e4b).unwrap()), ["mmproj-e4b.gguf", "mmproj-unsaid.gguf"]);
        // one in another folder that has its note
        let far = other.projector("far.gguf", "Qwen");
        model_note::import(&conn, &far).unwrap();
        let q = dir.model("q.gguf", "Qwen");
        assert_eq!(names(&look(&conn, &q).unwrap()), ["far.gguf", "mmproj-other.gguf"]);
    }

    #[test]
    fn what_cannot_be_used_is_said_and_nothing_is_kept() {
        let (conn, dir) = (vault(), Dir::new());
        let (model, eye) = (dir.model("m.gguf", "M"), dir.projector("p.gguf", "M"));
        let count = || conn.query_row("SELECT count(*) FROM notes", [], |r| r.get::<_, i64>(0)).unwrap();
        let before = count();
        assert!(look(&conn, &eye).unwrap_err().contains("projector"));
        let search = dir.0.join("e.gguf");
        std::fs::write(&search, made::bytes(&[("general.architecture", Value::Text("bert".into())), ("bert.pooling_type", Value::Int(1))])).unwrap();
        assert!(look(&conn, &search.to_string_lossy()).unwrap_err().contains("for search"));
        assert!(look(&conn, "m.gguf").unwrap_err().contains("full path"));
        assert!(setup_projector(model.clone()).unwrap_err().contains("not a projector"));
        assert!(save(&conn, &model, None, Some(&model), &[]).unwrap_err().contains("not a projector"));
        for (name, text) in [("temperature", "hot"), ("top-p", "2"), ("top-k", "1.5"), ("context-window", "10"), ("path", "/x"), ("min-p", "NaN")] {
            assert!(save(&conn, &model, None, Some(&eye), &[(name.into(), text.into())]).is_err(), "{name}");
        }
        // it fails after the projector's note was made
        assert!(save(&conn, &eye, None, Some(&eye), &[]).is_err());
        assert!(save(&conn, &dir.0.join("gone.gguf").to_string_lossy(), None, Some(&eye), &[]).is_err());
        assert_eq!(count(), before);
        assert!(needed(&conn).unwrap());
    }

    #[test]
    fn a_title_that_braces_cannot_hold_is_written_as_the_path() {
        let (conn, dir) = (vault(), Dir::new());
        let (model, eye) = (dir.model("m.gguf", "a::b"), dir.projector("p.gguf", "a::b"));
        assert_eq!(plain(&save(&conn, &model, None, Some(&eye), &[]).unwrap(), "mmproj-model"), eye);
    }

    #[test]
    fn a_downloaded_model_takes_the_title_it_was_found_by() {
        let (conn, dir) = (vault(), Dir::new());
        let (model, eye) = (dir.model("m.gguf", "Hf"), dir.projector("p.gguf", "Hf"));
        let note = save(&conn, &model, Some("Gemma 4 E4B"), Some(&eye), &[]).unwrap();
        assert_eq!((note.title.as_str(), plain(&note, "mmproj-model")), ("Gemma 4 E4B", "{{Gemma 4 E4B mmproj::path}}"));
    }

    #[test]
    fn a_model_comes_only_from_hugging_face() {
        assert!(hub("https://huggingface.co/api/models?search=x").is_ok());
        for bad in ["https://huggingface.co.evil.example/x", "http://huggingface.co/x", "https://example.com/https://huggingface.co/"] {
            assert!(hub(bad).is_err(), "{bad}");
            assert!(Hub.open(bad, 0).is_err() && Hub.text(bad, 1).is_err(), "{bad}");
        }
    }

    /// Reaches the internet: a search, and the last bytes of a file it found, as a download that goes on asks for.
    #[test]
    #[ignore]
    fn live_search() {
        let machine = Machine::probe(Path::new(&folder()));
        println!("{machine:?}");
        for words in ["uncensored", "abliterated", ""] {
            let found = SELECTOR.search(&machine, words, Order::Downloads).unwrap();
            println!("\n{words:?}: too big {}, unsupported {}, gated {}, unread {}", found.too_big, found.unsupported, found.gated, found.unread);
            for m in &found.models {
                let b = &m.choices[m.best];
                println!("{} [{}] {} of {}: {} {:.1} GB {:?}, {} projectors", m.repo, m.license, m.best + 1, m.choices.len(), b.quantization, b.size as f64 / 1e9, b.fit, m.projectors.len());
            }
            assert!(!found.models.is_empty());
            let m = &found.models[0];
            let part = m.part(m.choices[m.best].files.last().unwrap()).unwrap();
            let (resumed, mut body) = Hub.open(&part.url, part.size - 16).unwrap();
            let mut end = Vec::new();
            body.read_to_end(&mut end).unwrap();
            assert!(resumed && end.len() == 16, "{}", part.url);
        }
    }
}
