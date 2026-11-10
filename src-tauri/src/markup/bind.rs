//! `<input bind="dose" type="slider">`: a control bound to a property or field
//! of a note (the one in scope, or the one `note="Title"` names). The parser checks what the tag says; this pass, which
//! runs with the vault, looks at the current value and picks the control.
//!
//! The value's inferred type fixes its category (text, number, true/false, date
//! or time), and `type` chooses a control within that category. A control from
//! another category is an error and falls back to the category's default.

use super::passes::Vault;
use crate::node::Node;
use crate::note::{infer, FieldValue, RESERVED};

/// Every `type` an input tag may ask for.
///
/// The HTML input types that hold a value are all here, under their HTML names,
/// plus `textarea`, `dropdown`, `slider` (`range`), `switch` and `datetime`
/// (`datetime-local`).
pub(super) const TYPES: &[&str] = &[
    "text", "textarea", "dropdown", "radio", "search", "email", "url", "tel", "password", "color", "month", "week", "number", "slider",
    "range", "checkbox", "switch", "date", "time", "datetime", "datetime-local",
];

/// HTML input types a note cannot use, and why.
pub(super) fn excluded(t: &str) -> Option<&'static str> {
    match t {
        "file" => Some("there is no file storage yet"),
        "hidden" => Some("it shows nothing to bind"),
        "button" | "submit" | "reset" | "image" => Some("nothing here submits a form"),
        _ => None,
    }
}

/// A control by one name: `range` is the `slider`, `datetime-local` the `datetime`.
fn canonical_type(t: &str) -> &str {
    match t {
        "range" => "slider",
        "datetime-local" => "datetime",
        other => other,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Category {
    Text,
    Number,
    Boolean,
    Time,
}

impl Category {
    fn controls(self) -> &'static [&'static str] {
        match self {
            Category::Text => &["text", "textarea", "dropdown", "radio", "search", "email", "url", "tel", "password", "color", "month", "week"],
            Category::Number => &["number", "slider", "dropdown", "radio"],
            Category::Boolean => &["checkbox", "switch"],
            Category::Time => &["date", "time", "datetime"],
        }
    }

    pub(super) fn named(self) -> &'static str {
        match self {
            Category::Text => "text",
            Category::Number => "a number",
            Category::Boolean => "true or false",
            Category::Time => "a date or time",
        }
    }

    /// The category a control belongs to when nothing else decides it.
    fn of_control(kind: &str) -> Category {
        match kind {
            "number" | "slider" => Category::Number,
            "checkbox" | "switch" => Category::Boolean,
            "date" | "time" | "datetime" => Category::Time,
            _ => Category::Text,
        }
    }
}

/// What `bind="X"` names, as the property it means: `title`, `content`,
/// `created`, `modified`, `id`, or `fields.NAME`. A name that is not a note
/// property is a field, so `bind="dose"` is the field `dose`. Properties are
/// checked first, which is why their names are reserved and cannot be field names.
pub(super) fn canonical(bind: &str) -> Result<String, String> {
    let name = bind.trim();
    if name.is_empty() {
        return Err("bind names nothing".into());
    }
    if matches!(name, "title" | "content" | "created" | "modified" | "id") {
        return Ok(name.to_string());
    }
    if RESERVED.contains(&name) {
        return Err(format!("`{name}` is a built-in note property that an input cannot be bound to"));
    }
    Ok(format!("fields.{name}"))
}

/// Properties the app sets itself.
pub(super) fn read_only(prop: &str) -> bool {
    matches!(prop, "created" | "modified" | "id")
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// The date and the hour:minute written in a time field's text, if any.
/// `2026-11-09`, `2026-11-09T14:30`, `2026-11-09 14:30:15` and `T14:30` all work.
fn time_parts(text: &str) -> (Option<String>, Option<String>) {
    fn clock(s: &str) -> Option<String> {
        let h = s.get(..5)?;
        let ok = h.as_bytes()[2] == b':' && h.bytes().enumerate().all(|(i, b)| i == 2 || b.is_ascii_digit());
        ok.then(|| h.to_string())
    }
    let t = text.trim();
    if let Some(rest) = t.strip_prefix('T') {
        return (None, clock(rest));
    }
    let date = t.get(..10).filter(|d| {
        let b = d.as_bytes();
        b[4] == b'-' && b[7] == b'-' && d.bytes().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    });
    match date {
        Some(d) => (Some(d.to_string()), clock(t[10..].trim_start_matches(['T', ' ']))),
        None => (None, None),
    }
}

/// The node for a bound input. `note="Title"` names the note it is bound to;
/// without it the control is bound to the note in scope. With no note at all
/// the control is shown but disabled.
pub(super) fn control(attrs: &[(String, String)], scope: Option<&str>, vault: &dyn Vault) -> Node {
    let named = attr(attrs, "note").map(str::trim).filter(|t| !t.is_empty());
    let scope = match named {
        Some(title) => match vault.load(title) {
            Some(loaded) => Some(loaded.id),
            None => {
                let msg = format!("no note titled \"{title}\" yet");
                return Node::el_attrs("span", vec![("class", "missing".into()), ("style", "font-style: italic".into())], vec![Node::text(msg)]);
            }
        },
        None => scope.map(str::to_string),
    };
    let scope = scope.as_deref();
    let prop = attr(attrs, "bind").and_then(|b| canonical(b).ok()).unwrap_or_default();
    let prop = prop.as_str();
    let current = scope.and_then(|id| vault.value(id, prop));
    let requested = attr(attrs, "type").filter(|t| TYPES.contains(t)).map(canonical_type);

    let held = current.as_deref().filter(|c| !c.trim().is_empty());
    let (category, default) = match prop {
        "content" => (Category::Text, "textarea"),
        "title" | "created" | "modified" | "id" => (Category::Text, "text"),
        _ => match held {
            Some(text) => match infer(text) {
                FieldValue::Number(_) => (Category::Number, "number"),
                FieldValue::Boolean(_) => (Category::Boolean, "checkbox"),
                FieldValue::Time { .. } => {
                    let (date, clock) = time_parts(text);
                    (Category::Time, if date.is_none() { "time" } else if clock.is_none() { "date" } else { "datetime" })
                }
                FieldValue::Text(_) => (Category::Text, "text"),
            },
            // a field that does not exist yet: the control you chose decides what it will hold
            None => {
                let cat = requested.map_or(Category::Text, Category::of_control);
                let default = match cat {
                    Category::Text => "text",
                    Category::Number => "number",
                    Category::Boolean => "checkbox",
                    Category::Time => "datetime",
                };
                (cat, default)
            }
        },
    };

    let mut problem = None;
    let kind = match requested {
        None => default,
        Some(t) if category.controls().contains(&t) => t,
        Some(t) => {
            problem = Some(format!(
                "`{t}` does not fit {}: this holds {}, so use {}",
                prop.strip_prefix("fields.").unwrap_or(prop),
                category.named(),
                category.controls().join(", ")
            ));
            default
        }
    };

    let value = current.clone().unwrap_or_default();
    let mut a: Vec<(&str, String)> = vec![("data-bind", prop.to_string()), ("data-note", scope.unwrap_or("").to_string())];
    if scope.is_none() {
        a.push(("disabled", String::new()));
    }
    if read_only(prop) {
        a.push(("readonly", String::new()));
    }
    // what a browser checks or shows on a text-like control, passed through as written
    for name in ["placeholder", "pattern", "minlength", "maxlength"] {
        if let Some(v) = attr(attrs, name).filter(|v| !v.is_empty()) {
            if kind != "checkbox" && kind != "switch" && (!name.ends_with("length") || v.trim().parse::<u32>().is_ok()) {
                a.push((name, v.trim().to_string()));
            }
        }
    }
    if attrs.iter().any(|(k, _)| k == "required") {
        a.push(("required", String::new()));
    }
    let raw = |name: &'static str, a: &mut Vec<(&str, String)>| {
        if let Some(v) = attr(attrs, name).filter(|v| !v.trim().is_empty()) {
            a.push((name, v.trim().to_string()));
        }
    };
    let numeric = |name: &'static str, a: &mut Vec<(&str, String)>| {
        if let Some(v) = attr(attrs, name).filter(|v| v.trim().parse::<f64>().is_ok()) {
            a.push((name, v.trim().to_string()));
        }
    };

    let node = match kind {
        "textarea" => {
            let rows = attr(attrs, "rows").filter(|r| r.trim().parse::<u8>().is_ok()).map_or(if prop == "content" { "10" } else { "4" }, str::trim);
            a.push(("rows", rows.to_string()));
            Node::el_attrs("textarea", a, vec![Node::text(value)])
        }
        "dropdown" => {
            let options: Vec<&str> = attr(attrs, "options").unwrap_or("").split(',').map(str::trim).filter(|o| !o.is_empty()).collect();
            let mut kids = Vec::new();
            let option = |v: &str, label: &str, selected: bool| {
                let mut oa = vec![("value", v.to_string())];
                if selected {
                    oa.push(("selected", String::new()));
                }
                Node::el_attrs("option", oa, vec![Node::text(label)])
            };
            if value.is_empty() {
                kids.push(option("", "", true));
            } else if !options.contains(&value.as_str()) {
                kids.push(option(&value, &value, true));
            }
            kids.extend(options.iter().map(|o| option(o, o, *o == value)));
            Node::el_attrs("select", a, kids)
        }
        "checkbox" | "switch" => {
            a.push(("type", "checkbox".into()));
            if kind == "switch" {
                a.push(("role", "switch".into()));
            }
            if matches!(infer(&value), FieldValue::Boolean(true)) {
                a.push(("checked", String::new()));
            }
            Node::el_attrs("input", a, vec![])
        }
        "slider" => {
            a.push(("type", "range".into()));
            numeric("min", &mut a);
            numeric("max", &mut a);
            a.push(("step", attr(attrs, "step").filter(|s| s.trim().parse::<f64>().is_ok()).unwrap_or("1").trim().to_string()));
            if !value.is_empty() {
                a.push(("value", value));
            }
            Node::el_attrs("input", a, vec![])
        }
        "number" => {
            a.push(("type", "number".into()));
            numeric("min", &mut a);
            numeric("max", &mut a);
            a.push(("step", attr(attrs, "step").filter(|s| s.trim().parse::<f64>().is_ok()).unwrap_or("any").trim().to_string()));
            a.push(("value", value));
            Node::el_attrs("input", a, vec![])
        }
        "radio" => {
            let options: Vec<&str> = attr(attrs, "options").unwrap_or("").split(',').map(str::trim).filter(|o| !o.is_empty()).collect();
            let group = format!("{}:{prop}", scope.unwrap_or(""));
            let choices = options
                .iter()
                .map(|o| {
                    let mut ra = a.clone();
                    ra.push(("type", "radio".into()));
                    ra.push(("name", group.clone()));
                    ra.push(("value", o.to_string()));
                    if *o == value {
                        ra.push(("checked", String::new()));
                    }
                    Node::el("label", vec![Node::el_attrs("input", ra, vec![]), Node::text(format!(" {o} "))])
                })
                .collect();
            Node::Fragment(choices)
        }
        "color" => {
            a.push(("type", "color".into()));
            if value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
                a.push(("value", value));
            }
            Node::el_attrs("input", a, vec![])
        }
        "text" | "search" | "email" | "url" | "tel" | "password" | "month" | "week" => {
            a.push(("type", kind.into()));
            if kind == "month" || kind == "week" {
                raw("min", &mut a);
                raw("max", &mut a);
            }
            a.push(("value", value));
            Node::el_attrs("input", a, vec![])
        }
        "date" | "time" | "datetime" => {
            raw("min", &mut a);
            raw("max", &mut a);
            raw("step", &mut a);
            let (date, clock) = time_parts(&value);
            let (html_type, shown) = match kind {
                "date" => ("date", date),
                "time" => ("time", clock),
                _ => ("datetime-local", date.map(|d| format!("{d}T{}", clock.unwrap_or_else(|| "00:00".into())))),
            };
            a.push(("type", html_type.into()));
            a.push(("value", shown.unwrap_or_default()));
            Node::el_attrs("input", a, vec![])
        }
        _ => {
            a.push(("type", "text".into()));
            a.push(("value", value));
            Node::el_attrs("input", a, vec![])
        }
    };

    match problem {
        Some(msg) => Node::Fragment(vec![node, Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(msg)])]),
        None => node,
    }
}
