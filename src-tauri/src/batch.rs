//! Combo search, saved searches, batch operations over selected notes, and operation logs.
//!
//! Search combines Coqui's structured `query::Query` engine with full-text search (`search::search_in`).
//! Batch operations preview every change before applying them atomically via `writes::apply`, so title
//! changes automatically relink every reference in other notes' text, tags, fields, icons, and scripts.
//! Saved searches live in `app_data` (`search.saved`); operation logs are real notes tagged `operation-log`.

use std::collections::{HashMap, HashSet};

use jiff::Zoned;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use crate::links::title_problem;
use crate::note::{infer, is_builtin_id, label_of, load_note, FieldValue, NoteOut, RESERVED};
use crate::query::{compile, Cond, Operand, Query, Sort, MAX_LIMIT};
use crate::template::unique_title;
use crate::writes::{apply, Edit, Request, Target};

/// `app_data` namespace for saved search filter combinations.
pub const SAVED_SEARCH_NS: &str = "search.saved";
/// Tag applied to operation log notes.
pub const LOG_TAG: &str = "operation-log";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchFilter {
    pub text: String,
    /// `text` is a regular expression, tried against the title (scopes `["title"]`) or the text of each note, not searched
    /// as words.
    pub regex: bool,
    /// Optional subset of `["title", "content", "tag", "field"]`. Empty means all four.
    pub scopes: Vec<String>,
    pub tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    pub untagged: bool,
    /// `""`, `"contains"`, `"starts_with"`, or `"ends_with"`.
    pub title_mode: String,
    pub title_text: String,
    pub field_name: String,
    /// `""`, `"has"`, `"missing"`, `"equals"`, `"word"`, `"above"`, or `"below"`.
    pub field_op: String,
    pub field_value: String,
    pub content_type: String,
    pub linked_to: String,
    pub linked_from: String,
    pub include_system: bool,
    /// `"modified"`, `"title"`, or `"created"`.
    pub sort: String,
    pub desc: bool,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub label: String,
    pub content_type: String,
    pub icon: Option<String>,
    pub icon_src: Option<String>,
    pub media: bool,
    pub locked: bool,
    pub system: bool,
    pub created: String,
    pub modified: String,
    pub tags: Vec<String>,
    pub snippet: String,
    pub field_value: Option<String>,
}

/// Case-insensitive fuzzy subsequence match: every character of `needle` appears in `haystack` in order.
pub fn fuzzy_match(haystack: &str, needle: &str) -> bool {
    let mut h = haystack.chars().flat_map(char::to_lowercase);
    for nc in needle.chars().flat_map(char::to_lowercase) {
        if !h.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

/// Case-insensitive `*`-wildcard glob match.
pub fn glob_match(haystack: &str, pattern: &str) -> bool {
    let h: Vec<char> = haystack.chars().flat_map(char::to_lowercase).collect();
    let p: Vec<char> = pattern.chars().flat_map(char::to_lowercase).collect();
    let (mut hi, mut pi) = (0, 0);
    let (mut star, mut match_i) = (None, 0);
    while hi < h.len() {
        if pi < p.len() && p[pi] == h[hi] {
            hi += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            match_i = hi;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            match_i += 1;
            hi = match_i;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub name: String,
    pub filter: SearchFilter,
}

fn build_query(filter: &SearchFilter) -> Result<Query, String> {
    let mut conds = Vec::new();
    for tag in filter.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        conds.push(Cond::Tag(tag.to_string()));
    }
    for tag in filter.exclude_tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        conds.push(Cond::Not(Box::new(Cond::Tag(tag.to_string()))));
    }
    if filter.untagged {
        conds.push(Cond::Untagged);
    }
    let title_text = filter.title_text.trim();
    if !title_text.is_empty() {
        match filter.title_mode.as_str() {
            "starts_with" => conds.push(Cond::StartsWith(title_text.to_string())),
            "ends_with" => conds.push(Cond::EndsWith(title_text.to_string())),
            "glob" => conds.push(Cond::TitleGlob(title_text.to_string())),
            _ => conds.push(Cond::Title(title_text.to_string())),
        }
    }
    let fname = filter.field_name.trim();
    let fval = filter.field_value.trim();
    if !fname.is_empty() {
        let is_glob = fname.contains('*');
        if is_glob {
            if filter.field_op == "missing" {
                conds.push(Cond::Not(Box::new(Cond::HasGlob(fname.to_string()))));
            } else {
                conds.push(Cond::HasGlob(fname.to_string()));
            }
        } else {
            match filter.field_op.as_str() {
                "has" | "fuzzy" | "glob" | "" => conds.push(Cond::Has(fname.to_string())),
                "missing" => conds.push(Cond::Not(Box::new(Cond::Has(fname.to_string())))),
            "word" => {
                if !fval.is_empty() {
                    conds.push(Cond::FieldWord(fname.to_string(), fval.to_string()));
                } else {
                    conds.push(Cond::Has(fname.to_string()));
                }
            }
            "above" => {
                let n: f64 = fval.parse().map_err(|_| format!("`{fval}` is not a number"))?;
                conds.push(Cond::Above(fname.to_string(), n));
            }
            "below" => {
                let n: f64 = fval.parse().map_err(|_| format!("`{fval}` is not a number"))?;
                conds.push(Cond::Below(fname.to_string(), n));
            }
            "equals" => {
                let op = match infer(fval) {
                    FieldValue::Number(n) => Operand::Number(n),
                    FieldValue::Boolean(b) => Operand::Bool(b),
                    FieldValue::Text(_) | FieldValue::Time { .. } => Operand::Text(fval.to_string()),
                };
                conds.push(Cond::Field(fname.to_string(), op));
            }
            _ => conds.push(Cond::Has(fname.to_string())),
            }
        }
    }
    let ctype = filter.content_type.trim();
    if !ctype.is_empty() {
        conds.push(Cond::Type(ctype.to_string()));
    }
    let linked_to = filter.linked_to.trim();
    if !linked_to.is_empty() {
        conds.push(Cond::LinkedTo(linked_to.to_string()));
    }
    let linked_from = filter.linked_from.trim();
    if !linked_from.is_empty() {
        conds.push(Cond::LinkedFrom(linked_from.to_string()));
    }
    let sort = match filter.sort.as_str() {
        "title" => Some(Sort::Title),
        "created" => Some(Sort::Created),
        "modified" => Some(Sort::Modified),
        _ => Some(Sort::Modified),
    };
    let limit = Some(filter.limit.unwrap_or(200).min(MAX_LIMIT));
    Ok(Query { from: None, conds, sort, desc: filter.desc, limit })
}

/// Run a combo search combining full-text search (when `filter.text` is non-empty) and structured `Query` conditions.
pub fn search_notes_in(conn: &Connection, filter: &SearchFilter) -> Result<Vec<SearchResult>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let internal = crate::builtin::internal_ids(conn)?;

    let mut q = build_query(filter)?;
    let mut snippets: HashMap<String, String> = HashMap::new();
    let typed = filter.text.trim();
    let by_regex = if filter.regex && !typed.is_empty() {
        Some(regex::RegexBuilder::new(typed).case_insensitive(true).build().map_err(|e| format!("not a pattern: {e}"))?)
    } else {
        None
    };
    let regex_on_text = filter.scopes.iter().any(|s| matches!(s.as_str(), "content" | "body"));
    if !typed.is_empty() && by_regex.is_none() {
        let cols: Vec<&str> = filter
            .scopes
            .iter()
            .filter_map(|s| match s.as_str() {
                "title" => Some("title"),
                "content" | "body" => Some("body"),
                "tag" | "tags" => Some("tags"),
                "field" | "fields" => Some("fields"),
                _ => None,
            })
            .collect();
        let hits = crate::search::search_in_columns(conn, typed, &cols, MAX_LIMIT, filter.include_system)?;
        if hits.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = hits
            .into_iter()
            .map(|h| {
                snippets.insert(h.id.clone(), h.snippet);
                h.id
            })
            .collect();
        q.from = Some(ids);
        // When FTS is active and no explicit sort was chosen, keep FTS relevance order.
        if filter.sort.is_empty() {
            q.sort = None;
            q.desc = false;
        }
    }

    crate::query::ready(conn, &q)?;
    let (sql, params) = compile(&q);
    let mut stmt = conn.prepare(&sql).map_err(err)?;
    let ids: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |r| r.get::<_, String>(0))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;

    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if internal.contains(&id) {
            continue;
        }
        let row: Option<(String, String, String, String, bool)> = conn
            .query_row(
                "SELECT title, content_type, created, modified, data IS NOT NULL FROM notes WHERE id = ?1",
                [&id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((title, content_type, created, modified, has_data)) = row else {
            continue;
        };
        if let Some(re) = &by_regex {
            if content_type == crate::content_type::ENCRYPTED {
                continue;
            }
            let hay: String = if regex_on_text {
                conn.query_row("SELECT content FROM notes WHERE id = ?1", [&id], |r| r.get(0)).map_err(err)?
            } else {
                title.clone()
            };
            if !re.is_match(&hay) {
                continue;
            }
        }
        let is_sys = crate::search::is_system(conn, &id, &title)?;
        if is_sys && !filter.include_system {
            continue;
        }
        let tags: Vec<String> = conn
            .prepare("SELECT tag FROM note_tag WHERE note_id = ?1 ORDER BY lower(tag), tag")
            .map_err(err)?
            .query_map([&id], |r| r.get::<_, String>(0))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let raw_icon: Option<String> = conn
            .query_row("SELECT value_text FROM note_field WHERE note_id = ?1 AND name = 'icon'", [&id], |r| r.get::<_, Option<String>>(0))
            .optional()
            .map_err(err)?
            .flatten()
            .filter(|s: &String| !s.trim().is_empty());
        let (icon, icon_src) = match raw_icon {
            Some(i) => match i.strip_prefix("icon:") {
                Some(name) => (Some(name.to_string()), None),
                None => (None, Some(crate::media::note_url(&i))),
            },
            None => (None, None),
        };
        let locked = content_type == crate::content_type::ENCRYPTED;
        let media = has_data && crate::content_type::is_media(&content_type);
        let fname = filter.field_name.trim();
        let field_value: Option<String> = if !fname.is_empty() {
            let is_glob = fname.contains('*');
            let pairs: Vec<(String, String)> = if is_glob {
                let pat = crate::query::glob_to_like(fname);
                conn.prepare("SELECT name, coalesce(value_text, '') FROM note_field WHERE note_id = ?1 AND name LIKE ?2 ESCAPE '\\' ORDER BY lower(name), name")
                    .map_err(err)?
                    .query_map([id.as_str(), pat.as_str()], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(err)?
                    .collect::<Result<_, _>>()
                    .map_err(err)?
            } else {
                conn.prepare("SELECT name, coalesce(value_text, '') FROM note_field WHERE note_id = ?1 AND name = ?2")
                    .map_err(err)?
                    .query_map([id.as_str(), fname], |r| Ok((r.get(0)?, r.get(1)?)))
                    .map_err(err)?
                    .collect::<Result<_, _>>()
                    .map_err(err)?
            };
            let needle = filter.field_value.trim();
            let matched: Vec<(String, String)> = if !needle.is_empty() && matches!(filter.field_op.as_str(), "fuzzy" | "glob") {
                pairs
                    .into_iter()
                    .filter(|(_, v)| {
                        if filter.field_op == "glob" {
                            glob_match(v, needle)
                        } else {
                            fuzzy_match(v, needle)
                        }
                    })
                    .collect()
            } else {
                pairs
            };
            if !needle.is_empty() && matches!(filter.field_op.as_str(), "fuzzy" | "glob") && matched.is_empty() {
                continue;
            }
            if is_glob {
                Some(matched.into_iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n"))
            } else {
                matched.into_iter().next().map(|(_, v)| v)
            }
        } else {
            None
        };
        out.push(SearchResult {
            label: label_of(&id, &title),
            snippet: snippets.remove(&id).unwrap_or_default(),
            id,
            title,
            content_type,
            icon,
            icon_src,
            media,
            locked,
            system: is_sys,
            created,
            modified,
            tags,
            field_value,
        });
    }
    Ok(out)
}

pub fn saved_searches_list_in(conn: &Connection) -> Result<Vec<SavedSearch>, String> {
    let rows = crate::app_data::list(conn, SAVED_SEARCH_NS)?;
    let mut out = Vec::with_capacity(rows.len());
    for (name, raw) in rows {
        if let Ok(filter) = serde_json::from_str::<SearchFilter>(&raw) {
            out.push(SavedSearch { name, filter });
        }
    }
    Ok(out)
}

pub fn saved_search_save_in(conn: &Connection, name: &str, filter: &SearchFilter) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("name the saved search".into());
    }
    let json = serde_json::to_string(filter).map_err(|e| e.to_string())?;
    crate::app_data::set(conn, SAVED_SEARCH_NS, name, &json)
}

pub fn saved_search_delete_in(conn: &Connection, name: &str) -> Result<(), String> {
    crate::app_data::delete(conn, SAVED_SEARCH_NS, name.trim())
}

// ---- Batch operations -------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BatchOp {
    TitleAddPrefix { prefix: String },
    TitleRemovePrefix { prefix: String },
    TitleAddSuffix { suffix: String },
    TitleRemoveSuffix { suffix: String },
    TitleTrimStart { count: usize },
    TitleTrimEnd { count: usize },
    TagAdd { tags: Vec<String> },
    TagRemove { tags: Vec<String> },
    TagReplace { from: String, to: String },
    FieldSet { name: String, value: String },
    FieldRemove { name: String },
    FieldRename { from: String, to: String },
    SearchReplace {
        find: String,
        replace: String,
        /// `"content"`, `"title"`, `"tags"`, `"field"`, `"all_fields"`, or `"all"`.
        scope: String,
        field: Option<String>,
        case_sensitive: bool,
        whole_word: bool,
        /// `"plain"` (the default), `"glob"` or `"regex"`: see `Pattern`.
        #[serde(default)]
        mode: String,
    },
    BulkCreate {
        titles: Vec<String>,
        content: String,
        content_type: Option<String>,
        template: Option<String>,
        tags: Vec<String>,
        fields: Vec<(String, String)>,
    },
    BulkDelete,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchPreviewItem {
    pub id: String,
    pub title: String,
    /// `"change"`, `"skip"`, or `"error"`.
    pub status: String,
    pub detail: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchPreview {
    pub summary: String,
    pub affected: usize,
    pub skipped: usize,
    pub errors: usize,
    pub items: Vec<BatchPreviewItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchResult {
    pub applied: usize,
    pub skipped: usize,
    pub summary: String,
    pub log_note_id: Option<String>,
    pub log_note_title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub id: String,
    pub title: String,
    pub created: String,
    pub modified: String,
    pub operation: String,
    pub applied: String,
}

/// How the text to find is read: as it is (`plain`), with `*` and `?` standing for anything (`glob`), or as a regular
/// expression (`regex`). In `glob` each `*` and `?` is a numbered group, `$1`, `$2`, ... in the replacement; in `regex` the
/// groups are the pattern's own (`(...)`, and `(?<name>...)` as `${name}`). `plain` has none, and its replacement is
/// taken as it is. Write `${1}x` for a group followed by a letter, `$$` for a dollar.
pub struct Pattern {
    re: regex::Regex,
    literal: bool,
}

impl Pattern {
    pub fn new(mode: &str, find: &str, case_sensitive: bool, whole_word: bool) -> Result<Pattern, String> {
        let body = match mode {
            "" | "plain" => regex::escape(find),
            "glob" => {
                let mut out = String::new();
                let mut lit = String::new();
                for c in find.chars() {
                    match c {
                        '*' | '?' => {
                            out.push_str(&regex::escape(&lit));
                            lit.clear();
                            out.push_str(if c == '*' { "(.*)" } else { "(.)" });
                        }
                        _ => lit.push(c),
                    }
                }
                out.push_str(&regex::escape(&lit));
                out
            }
            "regex" => find.to_string(),
            other => return Err(format!("unknown way to read the text to find: {other}")),
        };
        let body = if whole_word { format!(r"\b(?:{body})\b") } else { body };
        let re = regex::RegexBuilder::new(&body)
            .case_insensitive(!case_sensitive)
            .build()
            .map_err(|e| format!("not a pattern: {e}"))?;
        Ok(Pattern { re, literal: matches!(mode, "" | "plain") })
    }

    /// How many groups the pattern has (not counting the whole match).
    pub fn groups(&self) -> usize {
        self.re.captures_len() - 1
    }

    /// The replacement names a group the pattern does not have.
    pub fn check_replacement(&self, replace: &str) -> Result<(), String> {
        if self.literal {
            return Ok(());
        }
        let names: Vec<&str> = self.re.capture_names().flatten().collect();
        let b = replace.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] != b'$' {
                i += 1;
                continue;
            }
            if b.get(i + 1) == Some(&b'$') {
                i += 2;
                continue;
            }
            let (name, next) = if b.get(i + 1) == Some(&b'{') {
                match replace[i + 2..].find('}') {
                    Some(end) => (&replace[i + 2..i + 2 + end], i + 3 + end),
                    None => return Err("a `${` in the replacement is not closed".into()),
                }
            } else {
                let end = replace[i + 1..].find(|c: char| !(c.is_alphanumeric() || c == '_')).map_or(replace.len(), |n| i + 1 + n);
                (&replace[i + 1..end], end)
            };
            if let Ok(n) = name.parse::<usize>() {
                if n > self.groups() {
                    return Err(format!("the replacement uses ${n}, and the pattern has {} group{}", self.groups(), if self.groups() == 1 { "" } else { "s" }));
                }
            } else if !name.is_empty() && !names.contains(&name) {
                return Err(format!("the replacement uses ${{{name}}}, and the pattern has no group of that name"));
            }
            i = next.max(i + 1);
        }
        Ok(())
    }

    pub fn replace(&self, haystack: &str, replacement: &str) -> (String, usize) {
        let hits = self.re.find_iter(haystack).filter(|m| !m.as_str().is_empty()).count();
        if hits == 0 {
            return (haystack.to_string(), 0);
        }
        let out = if self.literal {
            self.re.replace_all(haystack, regex::NoExpand(replacement)).into_owned()
        } else {
            self.re.replace_all(haystack, replacement).into_owned()
        };
        (out, hits)
    }
}

fn op_summary(op: &BatchOp) -> String {
    match op {
        BatchOp::TitleAddPrefix { prefix } => format!("Add title prefix “{prefix}”"),
        BatchOp::TitleRemovePrefix { prefix } => format!("Remove title prefix “{prefix}”"),
        BatchOp::TitleAddSuffix { suffix } => format!("Add title suffix “{suffix}”"),
        BatchOp::TitleRemoveSuffix { suffix } => format!("Remove title suffix “{suffix}”"),
        BatchOp::TitleTrimStart { count } => format!("Remove {count} char(s) from start of title"),
        BatchOp::TitleTrimEnd { count } => format!("Remove {count} char(s) from end of title"),
        BatchOp::TagAdd { tags } => format!("Add tag(s): {}", tags.join(", ")),
        BatchOp::TagRemove { tags } => format!("Remove tag(s): {}", tags.join(", ")),
        BatchOp::TagReplace { from, to } => format!("Replace tag “{from}” with “{to}”"),
        BatchOp::FieldSet { name, value } => format!("Set field `{name}` = “{value}”"),
        BatchOp::FieldRemove { name } => format!("Remove field `{name}`"),
        BatchOp::FieldRename { from, to } => format!("Rename field `{from}` to `{to}`"),
        BatchOp::SearchReplace { find, replace, scope, field, .. } => {
            let target = match (scope.as_str(), field.as_deref()) {
                ("field", Some(f)) if !f.trim().is_empty() => format!("field `{}`", f.trim()),
                (s, _) => s.to_string(),
            };
            format!("Replace “{find}” with “{replace}” in {target}")
        }
        BatchOp::BulkCreate { titles, .. } => format!("Create {} note(s)", titles.len()),
        BatchOp::BulkDelete => "Delete selected notes".to_string(),
    }
}

fn is_protected_note(conn: &Connection, id: &str, note: &NoteOut, internal: &HashSet<String>, allow_delete: bool) -> Option<String> {
    if internal.contains(id) {
        return Some("Internal app note cannot be modified".into());
    }
    if is_builtin_id(id) {
        return Some("Shipped guide note cannot be modified".into());
    }
    if !allow_delete {
        if note.content_type == crate::content_type::ENCRYPTED {
            return Some("Locked note cannot be batch-edited".into());
        }
        if note.content_type == crate::content_type::KEYRING {
            return Some("Keyring note cannot be batch-edited".into());
        }
        if note.media {
            return Some("Image note cannot be batch-edited".into());
        }
    } else if note.content_type == crate::content_type::KEYRING {
        return Some("Keyring note cannot be bulk-deleted".into());
    }
    let _ = conn;
    None
}

fn validate_user_field(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err("a field needs a name".into());
    }
    if RESERVED.contains(&n) {
        return Err(format!("`{n}` is a built-in note property and cannot be edited as a field"));
    }
    if n.starts_with("coqui:") {
        return Err(format!("`{n}` is an internal app field and cannot be batch-edited"));
    }
    Ok(n.to_string())
}

struct Planned {
    preview: BatchPreview,
    requests: Vec<Request>,
}

fn plan_batch(conn: &Connection, note_ids: &[String], op: &BatchOp) -> Result<Planned, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let summary = op_summary(op);
    let internal = crate::builtin::internal_ids(conn)?;
    let mut items: Vec<BatchPreviewItem> = Vec::new();
    let mut requests: Vec<Request> = Vec::new();

    // BulkCreate operates on `titles`, not `note_ids`.
    if let BatchOp::BulkCreate { titles, content, content_type, template, tags, fields } = op {
        let mut seen: HashSet<String> = HashSet::new();
        let clean_tags: Vec<String> = tags.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        let mut clean_fields: Vec<(String, String)> = Vec::new();
        for (k, v) in fields {
            let k = validate_user_field(k)?;
            clean_fields.push((k, v.clone()));
        }
        let template_opt = template.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let ctype_opt = content_type.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);

        for raw in titles {
            let t = raw.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(problem) = title_problem(t) {
                items.push(BatchPreviewItem { id: String::new(), title: t.to_string(), status: "error".into(), detail: problem, before: None, after: None });
                continue;
            }
            let exists: bool = conn
                .query_row("SELECT 1 FROM notes WHERE title = ?1", [t], |_| Ok(()))
                .optional()
                .map_err(err)?
                .is_some();
            if exists || !seen.insert(t.to_string()) {
                items.push(BatchPreviewItem {
                    id: String::new(),
                    title: t.to_string(),
                    status: "error".into(),
                    detail: format!("a note titled “{t}” already exists"),
                    before: None,
                    after: None,
                });
                continue;
            }
            items.push(BatchPreviewItem {
                id: String::new(),
                title: t.to_string(),
                status: "change".into(),
                detail: "Create note".into(),
                before: None,
                after: Some(t.to_string()),
            });
            requests.push(Request {
                target: Target::Title(t.to_string()),
                edit: Edit::Create {
                    content: content.clone(),
                    content_type: ctype_opt.clone(),
                    from: template_opt.clone(),
                    tags: clean_tags.clone(),
                    fields: clean_fields.clone(),
                },
            });
        }
        let affected = items.iter().filter(|i| i.status == "change").count();
        let skipped = items.iter().filter(|i| i.status == "skip").count();
        let errors = items.iter().filter(|i| i.status == "error").count();
        return Ok(Planned { preview: BatchPreview { summary, affected, skipped, errors, items }, requests });
    }

    // Track proposed new titles to detect batch-internal title collisions.
    let mut existing_titles: HashMap<String, String> = HashMap::new();
    {
        let mut stmt = conn.prepare("SELECT id, title FROM notes WHERE title <> ''").map_err(err)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(err)?;
        for row in rows {
            let (id, t) = row.map_err(err)?;
            existing_titles.insert(t, id);
        }
    }
    let mut claimed_titles: HashSet<String> = HashSet::new();

    // Deduplicate note_ids while preserving order.
    let mut seen_ids: HashSet<&str> = HashSet::new();
    let unique_ids: Vec<&str> = note_ids.iter().map(String::as_str).filter(|id| seen_ids.insert(*id)).collect();

    for id in unique_ids {
        let Some(note) = load_note(conn, id)? else {
            items.push(BatchPreviewItem { id: id.to_string(), title: id.to_string(), status: "skip".into(), detail: "Note not found".into(), before: None, after: None });
            continue;
        };
        let is_delete = matches!(op, BatchOp::BulkDelete);
        if let Some(reason) = is_protected_note(conn, id, &note, &internal, is_delete) {
            items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: reason, before: None, after: None });
            continue;
        }

        match op {
            BatchOp::BulkDelete => {
                items.push(BatchPreviewItem {
                    id: note.id.clone(),
                    title: note.title.clone(),
                    status: "change".into(),
                    detail: "Delete note".into(),
                    before: Some(note.title),
                    after: None,
                });
                requests.push(Request { target: Target::Id(note.id), edit: Edit::Delete });
            }
            BatchOp::TitleAddPrefix { prefix }
            | BatchOp::TitleRemovePrefix { prefix } => {
                let is_add = matches!(op, BatchOp::TitleAddPrefix { .. });
                if prefix.is_empty() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Empty prefix".into(), before: None, after: None });
                    continue;
                }
                let next = if is_add {
                    format!("{prefix}{}", note.title)
                } else if let Some(rest) = note.title.strip_prefix(prefix.as_str()) {
                    rest.to_string()
                } else {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Does not start with prefix".into(), before: None, after: None });
                    continue;
                };
                plan_retitle(&note, next, &existing_titles, &mut claimed_titles, &mut items, &mut requests);
            }
            BatchOp::TitleAddSuffix { suffix }
            | BatchOp::TitleRemoveSuffix { suffix } => {
                let is_add = matches!(op, BatchOp::TitleAddSuffix { .. });
                if suffix.is_empty() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Empty suffix".into(), before: None, after: None });
                    continue;
                }
                let next = if is_add {
                    format!("{}{suffix}", note.title)
                } else if let Some(rest) = note.title.strip_suffix(suffix.as_str()) {
                    rest.to_string()
                } else {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Does not end with suffix".into(), before: None, after: None });
                    continue;
                };
                plan_retitle(&note, next, &existing_titles, &mut claimed_titles, &mut items, &mut requests);
            }
            BatchOp::TitleTrimStart { count } => {
                if *count == 0 {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Count is 0".into(), before: None, after: None });
                    continue;
                }
                let chars: Vec<char> = note.title.chars().collect();
                let next: String = chars.into_iter().skip(*count).collect();
                plan_retitle(&note, next, &existing_titles, &mut claimed_titles, &mut items, &mut requests);
            }
            BatchOp::TitleTrimEnd { count } => {
                if *count == 0 {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Count is 0".into(), before: None, after: None });
                    continue;
                }
                let chars: Vec<char> = note.title.chars().collect();
                let keep = chars.len().saturating_sub(*count);
                let next: String = chars.into_iter().take(keep).collect();
                plan_retitle(&note, next, &existing_titles, &mut claimed_titles, &mut items, &mut requests);
            }
            BatchOp::TagAdd { tags } => {
                let to_add: Vec<String> = tags.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
                let mut next = note.tags.clone();
                let mut added = Vec::new();
                for t in &to_add {
                    if !next.iter().any(|x| x == t) {
                        next.push(t.clone());
                        added.push(t.clone());
                    }
                }
                if added.is_empty() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Already has tag(s)".into(), before: None, after: None });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        status: "change".into(),
                        detail: format!("+ {}", added.join(", ")),
                        before: Some(note.tags.join(", ")),
                        after: Some(next.join(", ")),
                    });
                    requests.push(Request { target: Target::Id(note.id), edit: Edit::SetTags(next) });
                }
            }
            BatchOp::TagRemove { tags } => {
                let to_rem: HashSet<&str> = tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect();
                let next: Vec<String> = note.tags.iter().filter(|t| !to_rem.contains(t.as_str())).cloned().collect();
                if next.len() == note.tags.len() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Does not have tag(s)".into(), before: None, after: None });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        status: "change".into(),
                        detail: "Remove tag(s)".into(),
                        before: Some(note.tags.join(", ")),
                        after: Some(next.join(", ")),
                    });
                    requests.push(Request { target: Target::Id(note.id), edit: Edit::SetTags(next) });
                }
            }
            BatchOp::TagReplace { from, to } => {
                let from = from.trim();
                let to = to.trim();
                if from.is_empty() || to.is_empty() {
                    return Err("both source and replacement tags are required".into());
                }
                if !note.tags.iter().any(|t| t == from) {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: format!("No tag “{from}”"), before: None, after: None });
                    continue;
                }
                let mut next = Vec::with_capacity(note.tags.len());
                for t in &note.tags {
                    let v = if t == from { to } else { t.as_str() };
                    if !next.iter().any(|x: &String| x == v) {
                        next.push(v.to_string());
                    }
                }
                items.push(BatchPreviewItem {
                    id: note.id.clone(),
                    title: note.title.clone(),
                    status: "change".into(),
                    detail: format!("{from} → {to}"),
                    before: Some(note.tags.join(", ")),
                    after: Some(next.join(", ")),
                });
                requests.push(Request { target: Target::Id(note.id), edit: Edit::SetTags(next) });
            }
            BatchOp::FieldSet { name, value } => {
                let name = validate_user_field(name)?;
                let prev = note.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
                if prev.as_deref() == Some(value.as_str()) {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: format!("`{name}` already has that value"), before: prev, after: Some(value.clone()) });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        status: "change".into(),
                        detail: format!("Set `{name}`"),
                        before: prev,
                        after: Some(value.clone()),
                    });
                    requests.push(Request { target: Target::Id(note.id), edit: Edit::WriteField { field: name, value: value.clone() } });
                }
            }
            BatchOp::FieldRemove { name } => {
                let name = validate_user_field(name)?;
                let prev = note.fields.iter().find(|f| f.name == name).map(|f| f.text.clone());
                if prev.is_none() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: format!("No field `{name}`"), before: None, after: None });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        status: "change".into(),
                        detail: format!("Remove `{name}`"),
                        before: prev,
                        after: None,
                    });
                    requests.push(Request { target: Target::Id(note.id), edit: Edit::RemoveField(name) });
                }
            }
            BatchOp::FieldRename { from, to } => {
                let from = validate_user_field(from)?;
                let to = validate_user_field(to)?;
                if from == to {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "Same field name".into(), before: None, after: None });
                    continue;
                }
                let has_from = note.fields.iter().any(|f| f.name == from);
                let has_to = note.fields.iter().any(|f| f.name == to);
                if !has_from {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: format!("No field `{from}`"), before: None, after: None });
                } else if has_to {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "error".into(), detail: format!("Already has field `{to}`"), before: None, after: None });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id.clone(),
                        title: note.title.clone(),
                        status: "change".into(),
                        detail: format!("`{from}` → `{to}`"),
                        before: Some(from.clone()),
                        after: Some(to.clone()),
                    });
                    requests.push(Request { target: Target::Id(note.id), edit: Edit::RenameField { from, to } });
                }
            }
            BatchOp::SearchReplace { find, replace, scope, field, case_sensitive, whole_word, mode } => {
                if find.is_empty() {
                    return Err("enter text to find".into());
                }
                let pattern = Pattern::new(mode, find, *case_sensitive, *whole_word)?;
                pattern.check_replacement(replace)?;
                let do_content = matches!(scope.as_str(), "content" | "all");
                let do_title = matches!(scope.as_str(), "title" | "all");
                let do_tags = matches!(scope.as_str(), "tags" | "all");
                let do_all_fields = matches!(scope.as_str(), "all_fields" | "all");
                let target_field = if scope == "field" {
                    Some(validate_user_field(field.as_deref().unwrap_or(""))?)
                } else {
                    None
                };

                let mut note_reqs: Vec<Request> = Vec::new();
                let mut parts: Vec<String> = Vec::new();
                let mut before_sample: Option<String> = None;
                let mut after_sample: Option<String> = None;
                let mut title_err: Option<String> = None;

                if do_title {
                    let (next_title, hits) = pattern.replace(&note.title, replace);
                    if hits > 0 {
                        let trimmed = next_title.trim().to_string();
                        if trimmed.is_empty() {
                            title_err = Some("title would become empty".into());
                        } else if let Some(problem) = title_problem(&trimmed) {
                            title_err = Some(problem);
                        } else if existing_titles.get(&trimmed).is_some_and(|oid| oid != &note.id) || claimed_titles.contains(&trimmed) {
                            title_err = Some(format!("title “{trimmed}” already exists"));
                        } else {
                            claimed_titles.insert(trimmed.clone());
                            parts.push(format!("title ({hits})"));
                            before_sample = Some(note.title.clone());
                            after_sample = Some(trimmed.clone());
                            note_reqs.push(Request { target: Target::Id(note.id.clone()), edit: Edit::Retitle(trimmed) });
                        }
                    }
                }
                if let Some(err_msg) = title_err {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "error".into(), detail: err_msg, before: None, after: None });
                    continue;
                }
                if do_content {
                    let (next_content, hits) = pattern.replace(&note.content, replace);
                    if hits > 0 {
                        parts.push(format!("content ({hits})"));
                        if before_sample.is_none() {
                            before_sample = Some(format!("{hits} match(es) in content"));
                            after_sample = Some(format!("replaced with “{replace}”"));
                        }
                        note_reqs.push(Request { target: Target::Id(note.id.clone()), edit: Edit::Write(next_content) });
                    }
                }
                if do_tags {
                    let mut next_tags = Vec::with_capacity(note.tags.len());
                    let mut tag_hits = 0usize;
                    for t in &note.tags {
                        let (nt, hits) = pattern.replace(t, replace);
                        tag_hits += hits;
                        let nt = nt.trim().to_string();
                        if !nt.is_empty() && !next_tags.iter().any(|x| x == &nt) {
                            next_tags.push(nt);
                        }
                    }
                    if tag_hits > 0 {
                        parts.push(format!("tags ({tag_hits})"));
                        if before_sample.is_none() {
                            before_sample = Some(note.tags.join(", "));
                            after_sample = Some(next_tags.join(", "));
                        }
                        note_reqs.push(Request { target: Target::Id(note.id.clone()), edit: Edit::SetTags(next_tags) });
                    }
                }
                if do_all_fields || target_field.is_some() {
                    let mut field_hits = 0usize;
                    for f in &note.fields {
                        if f.name.starts_with("coqui:") || RESERVED.contains(&f.name.as_str()) {
                            continue;
                        }
                        if let Some(ref want) = target_field {
                            if &f.name != want {
                                continue;
                            }
                        }
                        let (nv, hits) = pattern.replace(&f.text, replace);
                        if hits > 0 {
                            field_hits += hits;
                            if before_sample.is_none() {
                                before_sample = Some(format!("{}: {}", f.name, f.text));
                                after_sample = Some(format!("{}: {}", f.name, nv));
                            }
                            note_reqs.push(Request {
                                target: Target::Id(note.id.clone()),
                                edit: Edit::WriteField { field: f.name.clone(), value: nv },
                            });
                        }
                    }
                    if field_hits > 0 {
                        parts.push(format!("fields ({field_hits})"));
                    }
                }

                if note_reqs.is_empty() {
                    items.push(BatchPreviewItem { id: note.id, title: note.title, status: "skip".into(), detail: "No matches".into(), before: None, after: None });
                } else {
                    items.push(BatchPreviewItem {
                        id: note.id,
                        title: note.title,
                        status: "change".into(),
                        detail: parts.join(", "),
                        before: before_sample,
                        after: after_sample,
                    });
                    requests.extend(note_reqs);
                }
            }
            BatchOp::BulkCreate { .. } => unreachable!(),
        }
    }

    let affected = items.iter().filter(|i| i.status == "change").count();
    let skipped = items.iter().filter(|i| i.status == "skip").count();
    let errors = items.iter().filter(|i| i.status == "error").count();
    Ok(Planned { preview: BatchPreview { summary, affected, skipped, errors, items }, requests })
}

fn plan_retitle(
    note: &NoteOut,
    next: String,
    existing_titles: &HashMap<String, String>,
    claimed_titles: &mut HashSet<String>,
    items: &mut Vec<BatchPreviewItem>,
    requests: &mut Vec<Request>,
) {
    let trimmed = next.trim().to_string();
    if trimmed == note.title {
        items.push(BatchPreviewItem { id: note.id.clone(), title: note.title.clone(), status: "skip".into(), detail: "Unchanged".into(), before: None, after: None });
        return;
    }
    if trimmed.is_empty() {
        items.push(BatchPreviewItem { id: note.id.clone(), title: note.title.clone(), status: "error".into(), detail: "Title would become empty".into(), before: Some(note.title.clone()), after: None });
        return;
    }
    if let Some(problem) = title_problem(&trimmed) {
        items.push(BatchPreviewItem { id: note.id.clone(), title: note.title.clone(), status: "error".into(), detail: problem, before: Some(note.title.clone()), after: Some(trimmed) });
        return;
    }
    if existing_titles.get(&trimmed).is_some_and(|oid| oid != &note.id) || !claimed_titles.insert(trimmed.clone()) {
        items.push(BatchPreviewItem {
            id: note.id.clone(),
            title: note.title.clone(),
            status: "error".into(),
            detail: format!("a note titled “{trimmed}” already exists"),
            before: Some(note.title.clone()),
            after: Some(trimmed),
        });
        return;
    }
    items.push(BatchPreviewItem {
        id: note.id.clone(),
        title: note.title.clone(),
        status: "change".into(),
        detail: "Rename (links updated)".into(),
        before: Some(note.title.clone()),
        after: Some(trimmed.clone()),
    });
    requests.push(Request { target: Target::Id(note.id.clone()), edit: Edit::Retitle(trimmed) });
}

pub fn batch_preview_in(conn: &Connection, note_ids: &[String], op: &BatchOp) -> Result<BatchPreview, String> {
    Ok(plan_batch(conn, note_ids, op)?.preview)
}

pub fn batch_apply_in(conn: &Connection, note_ids: &[String], op: &BatchOp, write_log: bool) -> Result<BatchResult, String> {
    let planned = plan_batch(conn, note_ids, op)?;
    if planned.preview.errors > 0 {
        let first = planned.preview.items.iter().find(|i| i.status == "error").map(|i| format!("{}: {}", i.title, i.detail)).unwrap_or_default();
        return Err(format!("{} error(s) in batch ({first}); nothing was changed", planned.preview.errors));
    }
    if planned.requests.is_empty() {
        return Ok(BatchResult {
            applied: 0,
            skipped: planned.preview.skipped,
            summary: planned.preview.summary,
            log_note_id: None,
            log_note_title: None,
        });
    }

    let applied = apply(conn, planned.requests)?;

    let (log_note_id, log_note_title) = if write_log && applied > 0 {
        let now = Zoned::now();
        let stamp = now.strftime("%Y-%m-%d %H:%M:%S").to_string();
        let base_title = format!("@:/log/{stamp}");
        let log_title = unique_title(conn, &base_title)?;
        let is_delete = matches!(op, BatchOp::BulkDelete);
        let mut lines = vec![
            format!("# {}", planned.preview.summary),
            String::new(),
            format!("* Time: {stamp}"),
            format!("* Applied: {applied}"),
            format!("* Skipped: {}", planned.preview.skipped),
            String::new(),
            "## Changes".to_string(),
            String::new(),
        ];
        for item in planned.preview.items.iter().filter(|i| i.status == "change") {
            let link_title = item.after.as_deref().filter(|_| matches!(op, BatchOp::TitleAddPrefix { .. } | BatchOp::TitleRemovePrefix { .. } | BatchOp::TitleAddSuffix { .. } | BatchOp::TitleRemoveSuffix { .. } | BatchOp::TitleTrimStart { .. } | BatchOp::TitleTrimEnd { .. })).unwrap_or(&item.title);
            let name = if is_delete || link_title.is_empty() {
                format!("`{}`", item.title)
            } else {
                format!("[[{link_title}]]")
            };
            let change_desc = match (&item.before, &item.after) {
                (Some(b), Some(a)) if b != a => format!(" — `{b}` → `{a}`"),
                _ => format!(" — {}", item.detail),
            };
            lines.push(format!("* {name}{change_desc}"));
        }
        let log_content = lines.join("\n") + "\n";
        let req = Request {
            target: Target::Title(log_title.clone()),
            edit: Edit::Create {
                content: log_content,
                content_type: None,
                from: None,
                tags: vec![LOG_TAG.into()],
                fields: vec![
                    ("operation".into(), planned.preview.summary.clone()),
                    ("applied".into(), applied.to_string()),
                ],
            },
        };
        apply(conn, vec![req])?;
        let log_id = crate::note::find_note_id(conn, &log_title).ok();
        (log_id, Some(log_title))
    } else {
        (None, None)
    };

    Ok(BatchResult {
        applied,
        skipped: planned.preview.skipped,
        summary: planned.preview.summary,
        log_note_id,
        log_note_title,
    })
}

pub fn batch_logs_list_in(conn: &Connection) -> Result<Vec<LogEntry>, String> {
    let err = |e: rusqlite::Error| e.to_string();
    let mut stmt = conn
        .prepare(
            "SELECT n.id, n.title, n.created, n.modified,
                    coalesce((SELECT value_text FROM note_field f WHERE f.note_id = n.id AND f.name = 'operation'), ''),
                    coalesce((SELECT value_text FROM note_field f WHERE f.note_id = n.id AND f.name = 'applied'), '')
             FROM notes n
             JOIN note_tag t ON t.note_id = n.id
             WHERE t.tag = ?1
             ORDER BY n.created DESC, n.title DESC
             LIMIT 100",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map([LOG_TAG], |r| {
            Ok(LogEntry {
                id: r.get(0)?,
                title: r.get(1)?,
                created: r.get(2)?,
                modified: r.get(3)?,
                operation: r.get(4)?,
                applied: r.get(5)?,
            })
        })
        .map_err(err)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(err)
}

// ---- Tauri commands ---------------------------------------------------------

#[tauri::command(async)]
pub fn search_notes(state: crate::session::VaultState, filter: SearchFilter) -> Result<Vec<SearchResult>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    let _timed = crate::perf::time(&session.conn, "search");
    search_notes_in(&session.conn, &filter)
}

#[tauri::command(async)]
pub fn saved_searches_list(state: crate::session::VaultState) -> Result<Vec<SavedSearch>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    saved_searches_list_in(&session.conn)
}

#[tauri::command(async)]
pub fn saved_search_save(state: crate::session::VaultState, name: String, filter: SearchFilter) -> Result<(), String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    saved_search_save_in(&session.conn, &name, &filter)
}

#[tauri::command(async)]
pub fn saved_search_delete(state: crate::session::VaultState, name: String) -> Result<(), String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    saved_search_delete_in(&session.conn, &name)
}

#[tauri::command(async)]
pub fn batch_preview(state: crate::session::VaultState, note_ids: Vec<String>, op: BatchOp) -> Result<BatchPreview, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    batch_preview_in(&session.conn, &note_ids, &op)
}

#[tauri::command(async)]
pub fn batch_apply(state: crate::session::VaultState, note_ids: Vec<String>, op: BatchOp, log: bool) -> Result<BatchResult, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    batch_apply_in(&session.conn, &note_ids, &op, log)
}

#[tauri::command(async)]
pub fn batch_logs_list(state: crate::session::VaultState) -> Result<Vec<LogEntry>, String> {
    let guard = crate::vault::hold(&state.session);
    let session = guard.as_ref().ok_or_else(|| "no vault is open".to_string())?;
    batch_logs_list_in(&session.conn)
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_glob_star_is_a_numbered_group() {
        let p = Pattern::new("glob", "Projects/*/Notes", false, false).unwrap();
        assert_eq!(p.groups(), 1);
        assert_eq!(p.replace("Projects/Coqui/Notes", "$1"), ("Coqui".to_string(), 1));
        let p = Pattern::new("glob", "*-?", false, false).unwrap();
        assert_eq!(p.replace("a-b-c", "${2}:${1}"), ("c:a-b".to_string(), 1));
    }

    #[test]
    fn a_regex_has_its_own_groups_and_names() {
        let p = Pattern::new("regex", r"(?<y>\d{4})-(\d{2})", true, false).unwrap();
        assert_eq!(p.groups(), 2);
        assert_eq!(p.replace("on 2026-12", "$2/${y}").0, "on 12/2026");
        assert!(p.check_replacement("$3").is_err());
        assert!(p.check_replacement("${nope}").is_err());
        assert!(p.check_replacement("$$5 ${y}").is_ok());
        assert!(Pattern::new("regex", "(", true, false).is_err());
    }

    #[test]
    fn plain_text_is_taken_as_it_is() {
        let p = Pattern::new("plain", "a.b", false, false).unwrap();
        assert_eq!(p.replace("a.b axb", "$1"), ("$1 axb".to_string(), 1));
        assert!(p.check_replacement("$9").is_ok());
        let w = Pattern::new("plain", "cat", false, true).unwrap();
        assert_eq!(w.replace("cat concat Cat", "dog").0, "dog concat dog");
    }
    use super::*;
    use crate::note::{write_note, FieldIn, NoteIn};

    fn put(conn: &Connection, id: &str, title: &str, content: &str, tags: &[&str], fields: &[(&str, &str)]) {
        write_note(
            conn,
            &NoteIn {
                id: id.into(),
                title: title.into(),
                content: content.into(),
                content_type: crate::content_type::NOTE.into(),
                tags: tags.iter().map(|t| t.to_string()).collect(),
                fields: fields.iter().map(|(n, v)| FieldIn { name: n.to_string(), text: v.to_string() }).collect(),
            },
        )
        .unwrap();
    }

    #[test]
    fn combo_search_combines_fts_tags_and_fields() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Dune", "Desert planet Arrakis", &["book", "scifi"], &[("year", "1965")]);
        put(&conn, "b", "Foundation", "Galactic empire", &["book", "scifi"], &[("year", "1951")]);
        put(&conn, "c", "Desert Cooking", "Spice recipes", &["recipe"], &[]);

        let res = search_notes_in(
            &conn,
            &SearchFilter {
                text: "desert".into(),
                tags: vec!["book".into()],
                field_name: "year".into(),
                field_op: "above".into(),
                field_value: "1960".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].title, "Dune");
    }

    #[test]
    fn saved_searches_roundtrip_in_app_data() {
        let conn = crate::db::open_scratch().unwrap();
        let f = SearchFilter { tags: vec!["book".into()], sort: "title".into(), ..Default::default() };
        saved_search_save_in(&conn, "All Books", &f).unwrap();
        let list = saved_searches_list_in(&conn).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "All Books");
        assert_eq!(list[0].filter, f);
        saved_search_delete_in(&conn, "All Books").unwrap();
        assert!(saved_searches_list_in(&conn).unwrap().is_empty());
    }

    #[test]
    fn title_prefix_relinks_other_notes_and_creates_log_note() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Alpha", "Body", &["draft"], &[]);
        put(&conn, "b", "Index", "See [[Alpha]]", &[], &[]);

        let res = batch_apply_in(&conn, &["a".into()], &BatchOp::TitleAddPrefix { prefix: "2026-".into() }, true).unwrap();
        assert_eq!(res.applied, 1);
        assert!(res.log_note_id.is_some());
        assert_eq!(load_note(&conn, "a").unwrap().unwrap().title, "2026-Alpha");
        assert_eq!(load_note(&conn, "b").unwrap().unwrap().content, "See [[2026-Alpha]]");

        let logs = batch_logs_list_in(&conn).unwrap();
        assert_eq!(logs.len(), 1);
        assert!(logs[0].operation.contains("Add title prefix"));
    }

    #[test]
    fn search_and_replace_works_across_content_tags_and_fields() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "a", "Note A", "foo bar FOO", &["foo-tag"], &[("note", "foo value")]);
        let res = batch_apply_in(
            &conn,
            &["a".into()],
            &BatchOp::SearchReplace {
                find: "foo".into(),
                replace: "baz".into(),
                scope: "all".into(),
                field: None,
                case_sensitive: false,
                whole_word: false,
                mode: String::new(),
            },
            false,
        )
        .unwrap();
        assert_eq!(res.applied, 1);
        let n = load_note(&conn, "a").unwrap().unwrap();
        assert_eq!(n.content, "baz bar baz");
        assert_eq!(n.tags, vec!["baz-tag"]);
        assert_eq!(n.fields[0].text, "baz value");
    }

    #[test]
    fn bulk_create_and_bulk_delete_work_atomically() {
        let conn = crate::db::open_scratch().unwrap();
        let created = batch_apply_in(
            &conn,
            &[],
            &BatchOp::BulkCreate {
                titles: vec!["One".into(), "Two".into()],
                content: "Hello".into(),
                content_type: None,
                template: None,
                tags: vec!["batch".into()],
                fields: vec![("status".into(), "open".into())],
            },
            false,
        )
        .unwrap();
        assert_eq!(created.applied, 2);
        let id1 = crate::note::find_note_id(&conn, "One").unwrap();
        let id2 = crate::note::find_note_id(&conn, "Two").unwrap();

        let deleted = batch_apply_in(&conn, &[id1.clone(), id2.clone()], &BatchOp::BulkDelete, false).unwrap();
        assert_eq!(deleted.applied, 2);
        assert!(load_note(&conn, &id1).unwrap().is_none());
        assert!(load_note(&conn, &id2).unwrap().is_none());
    }
}
