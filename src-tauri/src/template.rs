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
/// Fields that describe the template itself, not the note it makes (including its `label`, which names the template in
/// lists). Every other field, `coqui:` ones included
/// (a chat keeps its model in one), is copied.
const META: [&str; 4] = [CREATES, TITLE, "label", crate::builtin::SYSTEM_ICON_FIELD];
/// The title the clone gets when none is given, written with variables (`@:/journal/{yyyy}/{mm}/{dd}`). It describes the
/// template, so it is not carried onto the clone.
pub const TITLE: &str = "coqui:title";

/// What a caller knows when it makes a note from a template: `{name}` in the template's text, field values, tags and
/// title becomes `vars["name"]`. A `{word}` that is not one of the variables is left as written, so text that happens
/// to have braces in it is not damaged.
pub type Vars = std::collections::HashMap<String, String>;

/// The names written `{name}` in `text`, each once, in the order they first appear. A name is letters, digits, `_` and `-`:
/// the same words `fill` replaces.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if close > 0 && after[..close].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') => {
                if !out.iter().any(|n| n == &after[..close]) {
                    out.push(after[..close].to_string());
                }
                rest = &after[close + 1..];
            }
            _ => rest = after,
        }
    }
    out
}

pub fn fill(text: &str, vars: &Vars) -> String {
    if vars.is_empty() || !text.contains('{') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) if after[..close].chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') && !after[..close].is_empty() => {
                match vars.get(&after[..close]) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&rest[open..open + close + 2]),
                }
                rest = &after[close + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// What the clone of `template` starts as: the template's text, tags and fields, minus what describes the template.
/// `title` is the clone's. An error says why the note cannot be cloned.
pub fn clone_of(template: &NoteOut, id: &str, title: &str) -> Result<NoteIn, String> {
    clone_with(template, id, title, &Vars::new())
}

/// `clone_of` with variables filled in. An empty `title` is the template's `coqui:title` pattern, filled.
pub fn clone_with(template: &NoteOut, id: &str, title: &str, vars: &Vars) -> Result<NoteIn, String> {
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
    let title = if title.trim().is_empty() {
        template.fields.iter().find(|f| f.name == TITLE).map(|f| fill(f.text.trim(), vars)).unwrap_or_default()
    } else {
        title.to_string()
    };
    Ok(NoteIn {
        id: id.to_string(),
        title,
        content: fill(&template.content, vars),
        content_type: creates.to_string(),
        tags: template.tags.iter().filter(|t| *t != TEMPLATE_TAG).map(|t| fill(t, vars)).filter(|t| !t.trim().is_empty()).collect(),
        fields: template
            .fields
            .iter()
            .filter(|f| !META.contains(&f.name.as_str()))
            .map(|f| FieldIn { name: f.name.clone(), text: fill(&f.text, vars) })
            .collect(),
    })
}

/// What the template titled `template` would make, not written: `None` when there is no such template or it cannot be
/// cloned. Callers that have a built-in way to make the note use it then, so a damaged template never stops the feature.
pub fn prefab_in(conn: &Connection, template: &str, title: &str, vars: &Vars) -> Option<NoteIn> {
    let id = find_note_id(conn, template).ok()?;
    let template = load_note(conn, &id).ok()??;
    clone_with(&template, &uuid::Uuid::new_v4().to_string(), title, vars).ok()
}

/// `prefab_in` for the page, which prefills a form from it.
#[tauri::command]
pub fn fill_template(state: State<'_, crate::vault::AppState>, template: String, title: Option<String>, vars: Option<Vars>) -> Result<Option<NoteIn>, String> {
    let guard = state.session.lock().unwrap();
    let session = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    Ok(prefab_in(&session.conn, &template, title.as_deref().unwrap_or(""), &vars.unwrap_or_default()))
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
    fn variables_fill_content_fields_tags_and_the_title_pattern_and_leave_other_braces_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                content: "> {quote}\n{not a var} {unknown} {{quote}}".into(),
                tags: vec![TEMPLATE_TAG.into(), "annotation".into(), "{reference}".into(), "{nothing}".into()],
                fields: vec![
                    FieldIn { name: CREATES.into(), text: crate::content_type::NOTE.into() },
                    FieldIn { name: TITLE.into(), text: "@:/x/{yyyy}/{mm}".into() },
                    FieldIn { name: "coqui:captured-path".into(), text: "{path}".into() },
                ],
                ..template("")
            },
        )
        .unwrap();
        let vars: Vars = [("quote", "q"), ("reference", "Ref2020"), ("path", "/a/b.pdf"), ("yyyy", "2026"), ("mm", "11"), ("nothing", "")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let n = prefab_in(&conn, "@:/template/x", "", &vars).unwrap();
        assert_eq!(n.title, "@:/x/2026/11", "an empty title is the pattern, filled");
        assert_eq!(n.content, "> q\n{not a var} {unknown} {q}");
        assert_eq!(n.tags, ["annotation", "Ref2020"], "the template tag goes, and a tag that fills to nothing goes");
        assert_eq!(n.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("coqui:captured-path", "/a/b.pdf")]);
        assert_eq!(prefab_in(&conn, "@:/template/x", "Mine", &vars).unwrap().title, "Mine");
        assert!(prefab_in(&conn, "@:/template/missing", "", &vars).is_none());
    }

    #[test]
    fn a_template_shows_its_inputs_as_badges_and_not_as_errors() {
        let page = |content: &str| crate::note::render_page(None, content, crate::content_type::TEMPLATE, None);
        // a tag that wants a day and was given {date}: a badge with the complaint as its hover text, no error
        let html = page("# {heading}\n\n<event-log date=\"{date}\"/>\n");
        assert!(html.contains("<span class=\"ui-template-input\">input: {heading}</span>"), "{html}");
        assert!(html.contains("<div class=\"ui-template-input\" title=\"") && html.contains("input: {date}"), "{html}");
        assert!(!html.contains("class=\"error\""), "{html}");
        // a mistake that is not about an input is still an error, and braces that are no input are left alone
        let html = page("{keep this} <event-log date=\"nope\"/> and {quote}");
        assert!(html.contains("class=\"error\"") && html.contains("{keep this}"), "{html}");
        assert!(html.contains("input: {quote}"), "{html}");
        // code is shown as written
        let html = page("`{quote}` and {quote}");
        assert!(html.contains("<code>{quote}</code>") && html.matches("ui-template-input").count() == 1, "{html}");
        // only a template is read this way: another note keeps its braces
        let html = crate::note::render_page(None, "{quote}", crate::content_type::NOTE, None);
        assert!(html.contains("{quote}") && !html.contains("ui-template-input"), "{html}");
        // what the names are is worked out from the text
        assert_eq!(placeholders("{a} x {b-c} {a} {not one} {} {1_2}"), ["a", "b-c", "1_2"]);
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
