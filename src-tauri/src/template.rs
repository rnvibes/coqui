//! Notes made by cloning another. A note of type `vnd.note-template` is never opened as what it makes: it is a
//! filled-out example, kept as it is, and a clone of it is the new note. Editing the template changes what later
//! clones start with; the template itself is untouched by cloning.

use rusqlite::Connection;
use tauri::State;

use crate::note::{find_note_id, load_note, write_note, FieldIn, NoteIn, NoteOut};

/// The field that says what type of note the template makes.
pub const CREATES: &str = "coqui:creates";
/// The tag that marks a template. It is how templates are listed, and it is not carried onto a clone.
pub const TEMPLATE_TAG: &str = "template";
/// Fields that describe the template itself, not the note it makes. Every other field, `coqui:` ones included
/// (a chat keeps its model in one), is copied.
const META: [&str; 2] = [CREATES, crate::builtin::SYSTEM_ICON_FIELD];

/// What the clone of `template` starts as: the template's text, tags and fields, minus what describes the template.
/// `title` is the clone's. An error says why the note cannot be cloned.
pub fn clone_of(template: &NoteOut, id: &str, title: &str) -> Result<NoteIn, String> {
    if !crate::content_type::is_template(&template.content_type) {
        return Err(format!("\"{}\" is not a template", template.title));
    }
    let creates = template.fields.iter().find(|f| f.name == CREATES).map(|f| f.text.trim()).unwrap_or("");
    if creates.is_empty() {
        return Err(format!("the template \"{}\" has no `{CREATES}` field saying what it makes", template.title));
    }
    if crate::content_type::is_template(creates) {
        return Err(format!("a template cannot make another template (`{CREATES}` of \"{}\")", template.title));
    }
    if !crate::content_type::known(creates) {
        return Err(format!("the template \"{}\" makes \"{creates}\", which is not a note type", template.title));
    }
    Ok(NoteIn {
        id: id.to_string(),
        title: title.to_string(),
        content: template.content.clone(),
        content_type: creates.to_string(),
        tags: template.tags.iter().filter(|t| *t != TEMPLATE_TAG).cloned().collect(),
        fields: template.fields.iter().filter(|f| !META.contains(&f.name.as_str())).map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
    })
}

/// Write the clone of the template titled `template` as a new note called `title`, and return it.
pub fn new_from_template_in(conn: &Connection, template: &str, title: &str) -> Result<NoteOut, String> {
    let template_id = find_note_id(conn, template)?;
    let template = load_note(conn, &template_id)?.ok_or_else(|| format!("no template titled \"{template}\""))?;
    let id = uuid::Uuid::new_v4().to_string();
    let note = clone_of(&template, &id, title)?;
    write_note(conn, &note)?;
    load_note(conn, &id)?.ok_or_else(|| "the new note is gone".to_string())
}

#[tauri::command]
pub fn new_from_template(state: State<'_, crate::vault::AppState>, template: String, title: String) -> Result<NoteOut, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    new_from_template_in(&session.conn, &template, &title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(creates: &str) -> NoteIn {
        NoteIn {
            id: "t".into(),
            title: "@:/template/x".into(),
            content: "hello".into(),
            content_type: crate::content_type::TEMPLATE.into(),
            tags: vec![TEMPLATE_TAG.into(), "kept".into()],
            fields: vec![
                FieldIn { name: CREATES.into(), text: creates.into() },
                FieldIn { name: crate::builtin::SYSTEM_ICON_FIELD.into(), text: "icon:at".into() },
                FieldIn { name: "coqui:llm-model".into(), text: "m".into() },
                FieldIn { name: "year".into(), text: "1965".into() },
            ],
        }
    }

    #[test]
    fn a_clone_keeps_the_payload_and_drops_what_describes_the_template() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &template(crate::content_type::LLM)).unwrap();
        let a = new_from_template_in(&conn, "@:/template/x", "One").unwrap();
        let b = new_from_template_in(&conn, "@:/template/x", "Two").unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!((a.content_type.as_str(), a.content.as_str(), a.tags.clone()), (crate::content_type::LLM, "hello", vec!["kept".to_string()]));
        let names: Vec<&str> = a.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["coqui:llm-model", "year"]);
        let t = load_note(&conn, "t").unwrap().unwrap();
        assert_eq!((t.content_type.as_str(), t.fields.len()), (crate::content_type::TEMPLATE, 4), "the template is left as it was");
    }

    #[test]
    fn what_cannot_be_cloned_says_why() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &template(crate::content_type::TEMPLATE)).unwrap();
        assert!(new_from_template_in(&conn, "@:/template/x", "A").unwrap_err().contains("another template"));
        write_note(&conn, &NoteIn { fields: vec![], ..template("") }).unwrap();
        assert!(new_from_template_in(&conn, "@:/template/x", "A").unwrap_err().contains("coqui:creates"));
        write_note(&conn, &NoteIn { fields: vec![FieldIn { name: CREATES.into(), text: "nope/x".into() }], ..template("") }).unwrap();
        assert!(new_from_template_in(&conn, "@:/template/x", "A").unwrap_err().contains("not a note type"));
        write_note(&conn, &NoteIn { id: "p".into(), title: "plain".into(), content_type: crate::content_type::NOTE.into(), ..template("") }).unwrap();
        assert!(new_from_template_in(&conn, "plain", "A").unwrap_err().contains("not a template"));
    }
}
