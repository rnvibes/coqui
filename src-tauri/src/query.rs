//! Queries over the notes: one plain-data description, compiled to one SQL
//! statement. `select` in scripts builds these; saved views and the dependency
//! table can use the same type, since it is data and compares by value.
//!
//! All conditions must hold. There is one engine: nothing narrows a list in
//! memory with different rules.

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

/// Most notes one query may return.
pub const MAX_LIMIT: usize = 1000;
/// How many it returns when no limit is given.
pub const DEFAULT_LIMIT: usize = 100;

/// What a field is compared with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Operand {
    Text(String),
    Number(f64),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Cond {
    /// Has this tag.
    Tag(String),
    /// The title contains this text (any case).
    Title(String),
    /// The title starts with this text (any case).
    StartsWith(String),
    /// The title ends with this text (any case).
    EndsWith(String),
    /// The title matches this `*`-wildcard glob (any case).
    TitleGlob(String),
    /// Every word of this text starts a word in the title, the content, a tag or a field (any case, any accent, any
    /// order), as the sidebar searches: `soup` finds "Soupy", not "bowl of soup" by `oup`. Read from the full-text index
    /// (`search`), which `ready` brings up to date.
    Search(String),
    /// A field holds exactly this value, of this type.
    Field(String, Operand),
    /// A text field holds this word, among words separated by spaces, commas or line
    /// breaks (any case): `mcp` is in `mcp, index` and not in `mcps`.
    FieldWord(String, String),
    /// A number field above / below this.
    Above(String, f64),
    Below(String, f64),
    /// A time field whose span [value_time_start, value_time_end) intersects [start, end) in UTC.
    TimeIntersects {
        field: String,
        start: String,
        end: String,
    },
    /// Has a field of this name.
    Has(String),
    /// Has a field whose name matches this `*`-wildcard glob (any case).
    HasGlob(String),
    /// Has this content type; a value ending in `/` is a family (`image/` is every image).
    Type(String),
    /// Has no tags.
    Untagged,
    /// Is (`true`) or is not (`false`) a system note: one of the app's own, which carries `coqui:system`.
    System(bool),
    /// Links to the note with this title.
    LinkedTo(String),
    /// Is linked from the note with this title.
    LinkedFrom(String),
    /// All inner conditions must hold.
    And(Vec<Cond>),
    /// At least one inner condition must hold.
    Or(Vec<Cond>),
    /// The inner condition must not hold.
    Not(Box<Cond>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    Title,
    Modified,
    Created,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Query {
    /// Select from these notes only, in this order, instead of from every note.
    /// This is how one select follows another: the notes the first found are the
    /// source of the second.
    pub from: Option<Vec<String>>,
    pub conds: Vec<Cond>,
    /// With no sort, a query from a list keeps the list's order; any other sorts by title.
    pub sort: Option<Sort>,
    pub desc: bool,
    /// With no limit: 100, or as many as the source has (at most 1000) when there is a source.
    pub limit: Option<usize>,
}

impl Default for Query {
    fn default() -> Self {
        Query { from: None, conds: Vec::new(), sort: None, desc: false, limit: None }
    }
}

/// Escape `%`, `_`, and `\` for SQLite `LIKE ... ESCAPE '\'`.
fn escape_like(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `%text%` for LIKE, with `%`, `_` and the escape character made literal.
fn contains(text: &str) -> String {
    format!("%{}%", escape_like(text))
}

/// `text%` for LIKE, with `%`, `_` and the escape character made literal.
fn starts_with(text: &str) -> String {
    format!("{}%", escape_like(text))
}

/// Convert a `*`-wildcard glob to a SQLite `LIKE ... ESCAPE '\'` pattern.
pub fn glob_to_like(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    for c in pattern.chars() {
        match c {
            '*' => out.push('%'),
            '%' | '_' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// `%text` for LIKE, with `%`, `_` and the escape character made literal.
fn ends_with(text: &str) -> String {
    format!("%{}", escape_like(text))
}

/// Compile one condition to a SQL expression on `n`, adding bound parameters via `add`.
fn compile_cond(c: &Cond, add: &mut impl FnMut(Value) -> usize) -> String {
    match c {
        Cond::Tag(t) => {
            let p = add(Value::Text(t.clone()));
            format!("EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id AND t.tag = ?{p})")
        }
        Cond::Title(t) => {
            let p = add(Value::Text(contains(t)));
            format!("n.title LIKE ?{p} ESCAPE '\\'")
        }
        Cond::StartsWith(t) => {
            let p = add(Value::Text(starts_with(t)));
            format!("n.title LIKE ?{p} ESCAPE '\\'")
        }
        Cond::EndsWith(t) => {
            let p = add(Value::Text(ends_with(t)));
            format!("n.title LIKE ?{p} ESCAPE '\\'")
        }
        Cond::TitleGlob(t) => {
            let p = add(Value::Text(glob_to_like(t)));
            format!("n.title LIKE ?{p} ESCAPE '\\'")
        }
        // the full-text index, as the sidebar searches: one lookup, not a read of every note's text
        Cond::Search(t) => match crate::search::match_expr(t) {
            None => "1=1".into(),
            Some(expr) => {
                let p = add(Value::Text(expr));
                format!("n.id IN (SELECT k.note_id FROM note_search s JOIN note_search_key k ON k.n = s.rowid WHERE note_search MATCH ?{p})")
            }
        },
        Cond::Field(name, value) => {
            if let Some(col) = match name.as_str() {
                "id" => Some("n.id"),
                "title" => Some("n.title"),
                "content" => Some("n.content"),
                "content-type" | "content_type" => Some("n.content_type"),
                "created" => Some("n.created"),
                "modified" => Some("n.modified"),
                _ => None,
            } {
                return match value {
                    Operand::Text(s) => format!("{col} = ?{}", add(Value::Text(s.clone()))),
                    _ => "1=0".into(),
                };
            }
            if matches!(name.as_str(), "tag" | "tags") {
                return match value {
                    Operand::Text(s) => {
                        let p = add(Value::Text(s.clone()));
                        format!("EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id AND t.tag = ?{p})")
                    }
                    _ => "1=0".into(),
                };
            }
            let n = add(Value::Text(name.clone()));
            let test = match value {
                Operand::Text(s) => {
                    if let crate::note::FieldValue::Time { start, end, .. } = crate::note::infer(s) {
                        let t = add(Value::Text(s.clone()));
                        let ts = add(Value::Text(start));
                        let te = add(Value::Text(end));
                        format!(
                            "((f.value_type = 'text' AND f.value_text = ?{t}) OR \
                             (f.value_type = 'time' AND f.value_time_start < ?{te} AND f.value_time_end > ?{ts}))"
                        )
                    } else {
                        format!("f.value_type = 'text' AND f.value_text = ?{}", add(Value::Text(s.clone())))
                    }
                }
                Operand::Number(x) => format!("f.value_type = 'number' AND f.value_num = ?{}", add(Value::Real(*x))),
                Operand::Bool(b) => format!("f.value_type = 'boolean' AND f.value_bool = ?{}", add(Value::Integer(*b as i64))),
            };
            format!("EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?{n} AND {test})")
        }
        Cond::TimeIntersects { field, start, end } => {
            let n = add(Value::Text(field.clone()));
            let s = add(Value::Text(start.clone()));
            let e = add(Value::Text(end.clone()));
            format!(
                "EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?{n} \
                 AND f.value_type = 'time' AND f.value_time_start < ?{e} AND f.value_time_end > ?{s})"
            )
        }
        Cond::FieldWord(name, word) => {
            let n = add(Value::Text(name.clone()));
            let w = add(Value::Text(contains(&format!(" {} ", word.to_lowercase()))));
            format!(
                "EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?{n} AND f.value_type = 'text' \
                 AND ' ' || replace(replace(replace(lower(f.value_text), ',', ' '), char(10), ' '), char(13), ' ') || ' ' LIKE ?{w} ESCAPE '\\')"
            )
        }
        Cond::Above(name, x) | Cond::Below(name, x) => {
            let n = add(Value::Text(name.clone()));
            let op = if matches!(c, Cond::Above(..)) { ">" } else { "<" };
            let v = add(Value::Real(*x));
            format!("EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?{n} AND f.value_type = 'number' AND f.value_num {op} ?{v})")
        }
        Cond::Type(t) => {
            if let Some(family) = t.strip_suffix('/') {
                let p = add(Value::Text(format!("{}/%", escape_like(family))));
                format!("n.content_type LIKE ?{p} ESCAPE '\\'")
            } else {
                format!("n.content_type = ?{}", add(Value::Text(t.clone())))
            }
        }
        Cond::Untagged => "NOT EXISTS (SELECT 1 FROM note_tag t WHERE t.note_id = n.id)".into(),
        Cond::System(want) => {
            // only the app's own notes count, whatever a stored field says
            let is = format!("(n.id LIKE 'builtin:%' AND EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = '{}'))", crate::note::SYSTEM_FIELD);
            if *want { is } else { format!("NOT {is}") }
        }
        Cond::Has(name) => {
            let n = add(Value::Text(name.clone()));
            format!("EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = ?{n})")
        }
        Cond::HasGlob(pattern) => {
            let n = add(Value::Text(glob_to_like(pattern)));
            format!("EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name LIKE ?{n} ESCAPE '\\')")
        }
        Cond::LinkedTo(title) => {
            let p = add(Value::Text(title.clone()));
            format!("EXISTS (SELECT 1 FROM note_edge e JOIN notes d ON d.id = e.dst_id WHERE e.src_id = n.id AND e.kind IN ('link', 'script') AND d.title = ?{p})")
        }
        Cond::LinkedFrom(title) => {
            let p = add(Value::Text(title.clone()));
            format!("EXISTS (SELECT 1 FROM note_edge e JOIN notes s ON s.id = e.src_id WHERE e.dst_id = n.id AND e.kind IN ('link', 'script') AND s.title = ?{p})")
        }
        Cond::And(cs) => {
            if cs.is_empty() {
                "1=1".into()
            } else {
                let parts: Vec<String> = cs.iter().map(|inner| compile_cond(inner, add)).collect();
                format!("({})", parts.join(" AND "))
            }
        }
        Cond::Or(cs) => {
            if cs.is_empty() {
                "1=0".into()
            } else {
                let parts: Vec<String> = cs.iter().map(|inner| compile_cond(inner, add)).collect();
                format!("({})", parts.join(" OR "))
            }
        }
        Cond::Not(inner) => format!("NOT ({})", compile_cond(inner, add)),
    }
}

impl Cond {
    /// Whether this condition reads the full-text index.
    fn searches(&self) -> bool {
        match self {
            Cond::Search(_) => true,
            Cond::And(cs) | Cond::Or(cs) => cs.iter().any(Cond::searches),
            Cond::Not(c) => c.searches(),
            _ => false,
        }
    }
}

/// Make the vault ready to run `q`: a query that searches reads the full-text index, which takes in the notes changed
/// since it was last read. Call before running what `compile` or `compile_member` gave.
pub fn ready(conn: &rusqlite::Connection, q: &Query) -> Result<(), String> {
    if q.conds.iter().any(Cond::searches) {
        crate::search::flush(conn)?;
    }
    Ok(())
}

/// The conditions of a query as SQL tests on `n`, each parameter added to `params`.
fn conditions(q: &Query, params: &mut Vec<Value>) -> Vec<String> {
    let mut add = |v: Value| {
        params.push(v);
        params.len()
    };
    q.conds.iter().map(|c| compile_cond(c, &mut add)).collect()
}

/// A locked note is not in the vault for a query or a script: its tags and fields are sealed, so it could only be wrong
/// about them (`:untagged`, a count). A query that asks for the type by name (`:type "encrypted"`) is how to see them.
fn locked_skipped(q: &Query) -> Option<String> {
    let asks = q.conds.iter().any(|c| matches!(c, Cond::Type(t) if t.eq_ignore_ascii_case("encrypted") || t == crate::content_type::ENCRYPTED));
    (!asks).then(|| format!("n.content_type <> '{}'", crate::content_type::ENCRYPTED))
}

/// The ids of the matching notes, in order: SQL and its parameters.
pub fn compile(q: &Query) -> (String, Vec<Value>) {
    let mut params: Vec<Value> = Vec::new();
    let mut wheres = conditions(q, &mut params);
    wheres.splice(0..0, locked_skipped(q));
    let mut add = |v: Value| {
        params.push(v);
        params.len()
    };
    let mut sql = match &q.from {
        None => String::from("SELECT n.id FROM notes n"),
        Some(ids) => {
            let list = serde_json::to_string(ids).expect("a list of text is JSON");
            let p = add(Value::Text(list));
            format!("SELECT n.id FROM json_each(?{p}) j JOIN notes n ON n.id = j.value")
        }
    };
    if !wheres.is_empty() {
        sql.push_str(" WHERE ");
        sql.push_str(&wheres.join(" AND "));
    }
    let dir = if q.desc { "DESC" } else { "ASC" };
    let order = match (q.sort, &q.from) {
        (Some(Sort::Title), _) | (None, None) => format!("n.title {dir}, n.id"),
        (Some(Sort::Modified), _) => format!("n.modified {dir}, n.id"),
        (Some(Sort::Created), _) => format!("n.created {dir}, n.id"),
        (None, Some(_)) => format!("j.key {dir}"),
    };
    let limit = q.limit.unwrap_or(if q.from.is_some() { MAX_LIMIT } else { DEFAULT_LIMIT });
    let limit = add(Value::Integer(limit.min(MAX_LIMIT) as i64));
    sql.push_str(&format!(" ORDER BY {order} LIMIT ?{limit}"));
    (sql, params)
}

impl Query {
    /// What a page that ran this query depends on: the conditions alone. The source,
    /// the order and the limit decide what the query returns, not which notes could be
    /// in it, and a change to any note that meets the conditions may matter.
    pub fn dependency(&self) -> Query {
        Query { conds: self.conds.clone(), ..Query::default() }
    }
}

/// SQL that returns a row when the note `id` meets the conditions of `q`, whatever its
/// source, order or limit.
pub fn compile_member(q: &Query, id: &str) -> (String, Vec<Value>) {
    let mut params = vec![Value::Text(id.to_string())];
    let mut sql = String::from("SELECT 1 FROM notes n WHERE n.id = ?1");
    for w in locked_skipped(q).into_iter().chain(conditions(q, &mut params)) {
        sql.push_str(" AND ");
        sql.push_str(&w);
    }
    (sql, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_is_exact_or_a_family_and_untagged_is_no_tag_at_all() {
        let (sql, params) = compile(&Query { conds: vec![Cond::Type("vnd.note-chat".into()), Cond::Type("image/".into()), Cond::Untagged], ..Query::default() });
        assert!(sql.contains("n.content_type = ?1") && sql.contains("n.content_type LIKE ?2 ESCAPE") && sql.contains("NOT EXISTS (SELECT 1 FROM note_tag"), "{sql}");
        assert_eq!(params[..2], [Value::Text("vnd.note-chat".into()), Value::Text("image/%".into())]);
    }

    #[test]
    fn like_text_has_its_wildcards_made_literal() {
        assert_eq!(contains("50%_off\\"), "%50\\%\\_off\\\\%");
    }

    #[test]
    fn no_conditions_is_every_note_in_order_with_a_limit() {
        let (sql, params) = compile(&Query::default());
        assert_eq!(sql, "SELECT n.id FROM notes n WHERE n.content_type <> 'vnd.note-encrypted' ORDER BY n.title ASC, n.id LIMIT ?1");
        assert_eq!(params, vec![Value::Integer(100)]);
    }

    #[test]
    fn a_word_in_a_field_is_a_parameter_padded_with_spaces_and_made_literal() {
        let q = Query { conds: vec![Cond::FieldWord("p".into(), "MC_P".into())], ..Query::default() };
        let (sql, params) = compile(&q);
        assert!(sql.contains("LIKE ?2 ESCAPE"));
        assert_eq!(params[1], Value::Text("% mc\\_p %".into()));
    }

    #[test]
    fn a_search_is_one_lookup_in_the_full_text_index_with_the_words_as_prefixes() {
        let q = Query { conds: vec![Cond::Not(Box::new(Cond::Search("soup \"pot\"".into())))], ..Query::default() };
        let (sql, params) = compile(&q);
        assert!(sql.contains("NOT (n.id IN (SELECT k.note_id FROM note_search s JOIN note_search_key k ON k.n = s.rowid WHERE note_search MATCH ?1))"), "{sql}");
        assert_eq!(params[0], Value::Text("\"soup\"* \"pot\"*".into()), "what is typed is never FTS5's own syntax");
        assert!(q.conds[0].searches());
        let (sql, _) = compile(&Query { conds: vec![Cond::Search(" %% ".into())], ..Query::default() });
        assert!(sql.contains("1=1") && !sql.contains("MATCH"), "no words is no condition: {sql}");
    }

    #[test]
    fn the_limit_is_capped() {
        let (_, params) = compile(&Query { limit: Some(1_000_000), ..Query::default() });
        assert_eq!(params, vec![Value::Integer(MAX_LIMIT as i64)]);
    }

    #[test]
    fn values_are_parameters_never_text_in_the_statement() {
        let q = Query { conds: vec![Cond::Tag("x'; DROP TABLE notes; --".into())], ..Query::default() };
        let (sql, params) = compile(&q);
        assert!(!sql.contains("DROP"));
        assert_eq!(params[0], Value::Text("x'; DROP TABLE notes; --".into()));
    }

    #[test]
    fn a_query_from_a_list_keeps_the_lists_order_unless_sorted() {
        let from = Some(vec!["b".to_string(), "a".to_string()]);
        let (sql, params) = compile(&Query { from: from.clone(), ..Query::default() });
        assert!(sql.starts_with("SELECT n.id FROM json_each(?1) j JOIN notes n ON n.id = j.value"));
        assert!(sql.ends_with("ORDER BY j.key ASC LIMIT ?2"), "{sql}");
        assert_eq!(params[0], Value::Text("[\"b\",\"a\"]".into()));
        assert_eq!(params[1], Value::Integer(MAX_LIMIT as i64), "a source is not cut at the default");
        let (sql, _) = compile(&Query { from, sort: Some(Sort::Title), ..Query::default() });
        assert!(sql.contains("ORDER BY n.title ASC"), "{sql}");
    }

    #[test]
    fn a_query_compares_by_value() {
        let a = Query { conds: vec![Cond::Tag("a".into())], ..Query::default() };
        assert_eq!(a, a.clone());
        assert_ne!(a, Query::default());
        let json = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<Query>(&json).unwrap(), a);
    }

    #[test]
    fn field_condition_handles_builtin_note_properties_uniformly() {
        let (sql, params) = compile(&Query {
            conds: vec![Cond::Field("content-type".into(), Operand::Text("vnd.note-chat".into()))],
            ..Query::default()
        });
        assert!(sql.contains("n.content_type = ?1"), "{sql}");
        assert_eq!(params[0], Value::Text("vnd.note-chat".into()));

        let (sql, params) = compile(&Query {
            conds: vec![Cond::Field("tags".into(), Operand::Text("medical".into()))],
            ..Query::default()
        });
        assert!(sql.contains("FROM note_tag t WHERE t.note_id = n.id AND t.tag = ?1"), "{sql}");
        assert_eq!(params[0], Value::Text("medical".into()));
    }
}
