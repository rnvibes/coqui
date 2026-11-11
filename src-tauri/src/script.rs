//! Scheme (Steel) for `<script>`: a fresh sandboxed engine per script, with the
//! note in scope as `*self*` and the vault readable through `(note "Title")`.

use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use steel::rvals::IntoSteelVal;
use steel::steel_vm::engine::Engine;
use steel::steel_vm::register_fn::RegisterFn;
use steel::SteelVal;

use crate::markup::Vault;
use crate::node::Node;
use crate::query::{Cond, Operand, Query, Sort, DEFAULT_LIMIT, MAX_LIMIT};

/// A field value as scripts see it.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Text(String),
    Number(f64),
    Bool(bool),
    /// A span [start, end) in UTC.
    Time { start: String, end: String },
}

/// A note, as plain data that can cross to the script's thread.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteData {
    pub id: String,
    pub title: String,
    pub content: String,
    pub content_type: String,
    pub created: String,
    pub modified: String,
    pub tags: Vec<String>,
    /// Field name and its values, in order. One value is shown as itself, several as a list.
    pub fields: Vec<(String, Vec<Val>)>,
}

/// What a script gave: text, or a page built from nodes.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Text(String),
    Page(Node),
}

/// What the script's thread asks of the thread that owns the vault.
enum Msg {
    /// The worker has taken the script up.
    Started,
    Done(Result<Shown, String>),
    /// `None` is the note in scope; `Some(title)` is another note.
    Load(Option<String>, Sender<Option<NoteData>>),
    /// The notes a query finds.
    Select(Query, Sender<Result<Vec<NoteData>, String>>),
    /// A script defined a tag: the tag, and the name of the function that renders it.
    Defined(String, String),
    /// A script wrote a style rule: the class it selects, and its declarations.
    Styled(String, String),
    /// A table cell: a field of a note, as `<view>` shows it.
    Cell(String, String, Sender<Node>),
}

/// The names every script starts with. `__note` is the struct; scripts see it
/// through `note?` and the `note-...` readers, which default to `*self*`, and
/// through `field`, whose key is a keyword: `(field #:dose)` or `(field #:dose #:note n)`.
const PRELUDE: &str = r##"
(struct time-span (start end))
(struct __note (id title content content-type created modified tags fields))
(define (__value v)
  (if (and (pair? v) (symbol? (car v)) (equal? (car v) 'span)) (time-span (cadr v) (caddr v)) v))
(define (__fields entries)
  (let loop ([es entries] [h (hash)])
    (if (null? es)
        h
        (loop (cdr es)
              (hash-insert h (car (car es))
                (let ([vs (map __value (cdr (car es)))])
                  (if (= (length vs) 1) (car vs) vs)))))))
(define (__build d)
  (if (null? d)
      #f
      (__note (list-ref d 0) (list-ref d 1) (list-ref d 2) (list-ref d 3)
              (list-ref d 4) (list-ref d 5) (list-ref d 6) (__fields (list-ref d 7)))))
(define *self*
  (let ([d (__self)])
    (if (null? d) (__note "" "" "" "text/vnd.coqui" "" "" '() (hash)) (__build d))))
(define (note title) (__build (__load title)))
(define (note? x) (__note? x))
(define (note-id [n *self*]) (__note-id n))
(define (note-title [n *self*]) (__note-title n))
(define (note-content [n *self*]) (__note-content n))
(define (note-content-type [n *self*]) (__note-content-type n))
(define (note-created [n *self*]) (__note-created n))
(define (note-modified [n *self*]) (__note-modified n))
(define (note-tags [n *self*]) (__note-tags n))
(define (note-fields [n *self*]) (__note-fields n))
(define (field k #:note [n *self*])
  (let ([name (substring (symbol->string k) 2)])
    (cond [(equal? name "id") (__note-id n)]
          [(equal? name "title") (__note-title n)]
          [(equal? name "content") (__note-content n)]
          [(equal? name "content-type") (__note-content-type n)]
          [(equal? name "created") (__note-created n)]
          [(equal? name "modified") (__note-modified n)]
          [(equal? name "tags") (__note-tags n)]
          [else (hash-try-get (__note-fields n) name)])))
(define (__note-id-of n)
  (if (__note? n) (__note-id n) (error! "select-notes: the source must be a list of notes")))
(struct __all-notes ())
(define *all-notes* (__all-notes))
(define (__select-from source args)
  (map __build (__select (if (__all-notes? source) #f (map __note-id-of source)) args)))
(define (select-notes . all)
  (cond [(null? all) (__select-from *all-notes* '())]
        [(__all-notes? (car all)) (__select-from (car all) (cdr all))]
        [(list? (car all)) (__select-from (car all) (cdr all))]
        [(symbol? (car all)) (__select-from *all-notes* all)]
        [else (error! "select-notes: the first argument is the notes to select from (*all-notes* or a list of notes), or a keyword")]))
(define (__keyword? x)
  (and (symbol? x)
       (let ([s (symbol->string x)])
         (and (> (string-length s) 2) (equal? (substring s 0 2) "#:")))))
(define (__key-name k) (substring (symbol->string k) 2))
(define (__has? n key)
  (let ([name (__key-name key)])
    (or (member name '("id" "title" "content" "content-type" "created" "modified" "tags"))
        (hash-contains? (__note-fields n) name))))
(define (__show v)
  (cond [(string? v) v]
        [(number? v) (number->string v)]
        [(boolean? v) (if v "true" "false")]
        [(time-span? v) (time-span-start v)]
        [else ""]))
(define (__sortable v)
  (cond [(number? v) v]
        [(boolean? v) (if v 1 0)]
        [(list? v) (string-downcase (string-join (map __show v) ", "))]
        [else (string-downcase (__show v))]))
(define (__before? a b)
  (if (and (number? a) (number? b)) (< a b) (string<? (__show a) (__show b))))
(define (__sort-rows rows key desc)
  (let* ([present (filter (lambda (n) (__has? n key)) rows)]
         [missing (filter (lambda (n) (not (__has? n key))) rows)]
         [sorted (sort present
                       (lambda (a b)
                         (__before? (__sortable (field key #:note a)) (__sortable (field key #:note b)))))])
    (append (if desc (reverse sorted) sorted) missing)))
(define (__fields-spec specs)
  (let loop ([l specs] [out '()])
    (cond [(null? l) (reverse out)]
          [(not (__keyword? (car l)))
           (error! "notes->table: :fields lists keywords, each with an optional label in quotes: '(:title \"Title\" :created)")]
          [(and (pair? (cdr l)) (string? (cadr l))) (loop (cddr l) (cons (cons (car l) (cadr l)) out))]
          [else (loop (cdr l) (cons (cons (car l) (__label (symbol->string (car l)))) out))])))
(define (__opt-check opts allowed who)
  (let loop ([l opts])
    (cond [(null? l) #t]
          [(not (__keyword? (car l)))
           (error! (string-append who ": expected an option like " (string-append ":" (__key-name (car allowed))) ", not a bare value"))]
          [(not (member (car l) allowed))
           (error! (string-append who ": no option :" (__key-name (car l)) "; use "
                                  (string-join (map (lambda (k) (string-append ":" (__key-name k))) allowed) ", ")))]
          [(null? (cdr l)) (error! (string-append who ": :" (__key-name (car l)) " needs a value"))]
          [else (loop (cddr l))])))
(define (__opt opts key default)
  (cond [(null? opts) default]
        [(equal? (car opts) key) (cadr opts)]
        [else (__opt (cddr opts) key default)]))
(define (__default-cell n key)
  (let ([name (__key-name key)])
    (cond [(equal? name "tags") (string-join (note-tags n) ", ")]
          [(equal? name "content-type") (note-content-type n)]
          [else (__cell (note-id n) name)])))
(define (__plain? v) (or (string? v) (number? v) (boolean? v) (time-span? v)))
(define (__all-plain? l) (or (null? l) (and (__plain? (car l)) (__all-plain? (cdr l)))))
(define (__cell-content v)
  (cond [(eq? v #f) ""]
        [(eq? v #t) "true"]
        [(time-span? v) (time-span-start v)]
        [(and (pair? v) (__all-plain? v)) (string-join (map __show v) ", ")]
        [else v]))
(define (__cell-of n key on-cell i)
  (td (if on-cell
          (__cell-content (on-cell i key (if (__has? n key) (field key #:note n) #f)))
          (__default-cell n key))))
(define (__body rows spec on-cell)
  (let loop ([rs rows] [i 1] [out '()])
    (if (null? rs)
        (reverse out)
        (loop (cdr rs) (+ i 1)
              (cons (tr (map (lambda (f) (__cell-of (car rs) (car f) on-cell i)) spec)) out)))))
(define (notes->table rows . opts)
  (if (not (list? rows)) (error! "notes->table: the first argument is a list of notes, like (select-notes :tag \"x\")") #t)
  (for-each (lambda (n) (if (not (__note? n)) (error! "notes->table: every row must be a note") #t)) rows)
  (__opt-check opts '(#:fields #:header #:empty-message #:on-cell #:sort) "notes->table")
  (let ([fields (__opt opts #:fields #f)])
    (if (not (list? fields))
        (error! "notes->table needs :fields, like :fields '(:title \"Title\" :created)")
        #t)
    (let* ([spec (__fields-spec fields)]
           [header (__opt opts #:header #t)]
           [empty (__opt opts #:empty-message #f)]
           [on-cell (__opt opts #:on-cell #f)]
           [sort-by (__opt opts #:sort #f)]
           [ordered (cond [(not sort-by) rows]
                          [(list? sort-by) (__sort-rows rows (car sort-by) (and (pair? (cdr sort-by)) (equal? (cadr sort-by) #:desc)))]
                          [else (__sort-rows rows sort-by #f)])])
      (if (and (null? ordered) empty)
          (p empty)
          (table (if header (thead (tr (map (lambda (f) (th (cdr f))) spec))) '())
                 (tbody (__body ordered spec on-cell)))))))
(define (__time-text v)
  (cond [(string? v) v]
        [(time-span? v) (time-span-start v)]
        [else (error! "format :time: the value is a time: text like \"2026-11-09T14:30:00Z\", or a time field")]))
(define (__format-time fmt rest)
  (if (null? rest)
      (error! "format :time needs a time after the text, like (format :time \"%H:%M\" t)")
      (begin
        (__opt-check (cdr rest) '(#:zone) "format :time")
        (if (not (car rest))
            ""
            (__time-format (__time-text (car rest)) fmt (__opt (cdr rest) #:zone "local"))))))
(define (time-format v fmt . opts) (__format-time fmt (cons v opts)))
(define (format kind fmt . rest)
  (cond [(not (string? fmt)) (error! "format: the second argument is the text to fill in, in quotes")]
        [(equal? kind #:string) (__format-string fmt rest)]
        [(equal? kind #:time) (__format-time fmt rest)]
        [else (error! "format: the first argument says what is formatted: :string or :time")]))
(define-syntax def-xml
  (syntax-rules ()
    ((_ name . opts) (define name (__def-xml 'name (list . opts))))))
(define-syntax def-css
  (syntax-rules ()
    ((_ name . opts) (define name (__def-css 'name (list . opts))))))
(define-syntax def
  (syntax-rules ()
    ((_ (n . a) b ...) (define (n . a) b ...))
    ((_ n v) (define n v))))
"##;

fn to_steel(d: Option<NoteData>) -> Vec<SteelVal> {
    let Some(d) = d else { return vec![] };
    let s = |x: String| x.into_steelval().expect("a string is a value");
    let fields: Vec<SteelVal> = d
        .fields
        .into_iter()
        .map(|(name, vals)| {
            let mut entry = vec![s(name)];
            for v in vals {
                entry.push(match v {
                    Val::Text(t) => s(t),
                    Val::Number(n) if n.fract() == 0.0 && n.abs() < 9e15 => (n as i64).into_steelval().expect("a number is a value"),
                    Val::Number(n) => n.into_steelval().expect("a number is a value"),
                    Val::Bool(b) => SteelVal::BoolV(b),
                    Val::Time { start, end } => {
                        vec![SteelVal::SymbolV("span".into()), s(start), s(end)].into_steelval().expect("a list is a value")
                    }
                });
            }
            entry.into_steelval().expect("a list is a value")
        })
        .collect();
    vec![
        s(d.id),
        s(d.title),
        s(d.content),
        s(d.content_type),
        s(d.created),
        s(d.modified),
        d.tags.into_steelval().expect("a list is a value"),
        fields.into_steelval().expect("a list is a value"),
    ]
}

/// Ask the vault's thread for a note and turn the answer into a Steel list (empty when there is none).
fn ask(title: Option<String>) -> Vec<SteelVal> {
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return vec![] };
    let (reply, answer) = channel();
    if tx.send(Msg::Load(title, reply)).is_err() {
        return vec![];
    }
    to_steel(answer.recv().ok().flatten())
}

/// Read a `select` call's keywords into a query.
fn parse_query(args: &[SteelVal]) -> Result<Query, String> {
    const KEYWORDS: &str = ":tag :title :search :field :above :below :has :linked-to :linked-from :sort :desc :limit";
    let keyword = |v: &SteelVal| match v {
        SteelVal::SymbolV(s) => s.strip_prefix("#:").map(str::to_string),
        _ => None,
    };
    // a name is a keyword (:dose) or a string
    let name = |v: Option<&SteelVal>, who: &str| -> Result<String, String> {
        match v {
            Some(SteelVal::StringV(s)) => Ok(s.to_string()),
            Some(v) => keyword(v).ok_or_else(|| format!("select-notes: {who} needs a field name, like :dose or \"dose\"")),
            None => Err(format!("select-notes: {who} needs a field name")),
        }
    };
    let text = |v: Option<&SteelVal>, who: &str| -> Result<String, String> {
        match v {
            Some(SteelVal::StringV(s)) => Ok(s.to_string()),
            Some(other) => Err(format!("select-notes: {who} needs text, not {other}")),
            None => Err(format!("select-notes: {who} needs a value")),
        }
    };
    let number = |v: Option<&SteelVal>, who: &str| -> Result<f64, String> {
        match v {
            Some(SteelVal::IntV(i)) => Ok(*i as f64),
            Some(SteelVal::NumV(n)) => Ok(*n),
            _ => Err(format!("select-notes: {who} needs a number")),
        }
    };
    let mut q = Query::default();
    let mut i = 0;
    while i < args.len() {
        let Some(key) = keyword(&args[i]) else {
            return Err(format!("select-notes: expected a keyword like :tag, not {}; use {KEYWORDS}", args[i]));
        };
        let (a, b) = (args.get(i + 1), args.get(i + 2));
        i += 2;
        match key.as_str() {
            "tag" => q.conds.push(Cond::Tag(text(a, ":tag")?)),
            "title" => q.conds.push(Cond::Title(text(a, ":title")?)),
            "search" => q.conds.push(Cond::Search(text(a, ":search")?)),
            "linked-to" => q.conds.push(Cond::LinkedTo(text(a, ":linked-to")?)),
            "linked-from" => q.conds.push(Cond::LinkedFrom(text(a, ":linked-from")?)),
            "has" => q.conds.push(Cond::Has(name(a, ":has")?)),
            "above" => {
                q.conds.push(Cond::Above(name(a, ":above")?, number(b, ":above")?));
                i += 1;
            }
            "below" => {
                q.conds.push(Cond::Below(name(a, ":below")?, number(b, ":below")?));
                i += 1;
            }
            "field" => {
                let value = match b {
                    Some(SteelVal::StringV(s)) => Operand::Text(s.to_string()),
                    Some(SteelVal::IntV(n)) => Operand::Number(*n as f64),
                    Some(SteelVal::NumV(n)) => Operand::Number(*n),
                    Some(SteelVal::BoolV(v)) => Operand::Bool(*v),
                    _ => return Err("select-notes: :field needs a name and a value: text, a number or true/false".into()),
                };
                q.conds.push(Cond::Field(name(a, ":field")?, value));
                i += 1;
            }
            "sort" => {
                let by = match a {
                    Some(SteelVal::StringV(s)) => Some(s.to_string()),
                    Some(v) => keyword(v),
                    None => None,
                };
                q.sort = Some(match by.as_deref() {
                    Some("title") => Sort::Title,
                    Some("modified") => Sort::Modified,
                    Some("created") => Sort::Created,
                    _ => return Err("select-notes: :sort must be :title, :modified or :created".into()),
                });
            }
            "desc" => match a {
                Some(SteelVal::BoolV(v)) => q.desc = *v,
                _ => return Err("select-notes: :desc needs #t or #f".into()),
            },
            "limit" => match a {
                Some(SteelVal::IntV(n)) if *n >= 0 => q.limit = Some((*n as usize).min(MAX_LIMIT)),
                _ => return Err(format!("select-notes: :limit needs a count (at most {MAX_LIMIT}; the default is {DEFAULT_LIMIT})")),
            },
            other => return Err(format!("select-notes: no keyword :{other}; use {KEYWORDS}")),
        }
    }
    Ok(q)
}

/// `(__select source args)`: the notes a query finds, each as the list `__build` reads.
/// `source` is `#f`, or the ids of the notes to select from.
fn select_notes(source: SteelVal, args: Vec<SteelVal>) -> steel::rvals::Result<Vec<SteelVal>> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let mut q = parse_query(&args).map_err(fail)?;
    if let SteelVal::ListV(ids) = &source {
        let mut from = Vec::new();
        for id in ids.iter() {
            match id {
                SteelVal::StringV(s) => from.push(s.to_string()),
                other => return Err(fail(format!("select-notes: the source must be a list of notes, not {other}"))),
            }
        }
        q.from = Some(from);
    }
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return Ok(vec![]) };
    let (reply, answer) = channel();
    tx.send(Msg::Select(q, reply)).map_err(|_| fail("select-notes: the vault is not available".into()))?;
    let notes = answer.recv().map_err(|_| fail("select-notes: the vault did not answer".into()))?.map_err(|e| fail(format!("select-notes: {e}")))?;
    Ok(notes.into_iter().map(|n| to_steel(Some(n)).into_steelval().expect("a list is a value")).collect())
}

thread_local! {
    /// Where the script now running on this thread sends its requests.
    static CURRENT: std::cell::RefCell<Option<Sender<Msg>>> = const { std::cell::RefCell::new(None) };
}

/// What a worker is asked to do. A worker holds one script's engine at a time, so its
/// jobs arrive in order.
enum Job {
    Begin { reply: Sender<Msg> },
    Eval { source: String, reply: Sender<Msg> },
    /// Call the function a tag was defined with: the body as nodes, then the attributes as keywords.
    Expand { func: String, attrs: Vec<(String, String)>, children: Vec<Node>, reply: Sender<Msg> },
    End,
}

/// A column's default label from its key: `#:doesnt-exist` is `Doesnt Exist`.
fn label(key: String) -> String {
    key.trim_start_matches("#:")
        .split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut cs = w.chars();
            cs.next().map(|c| c.to_uppercase().chain(cs).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `(format :time "%A %-d %B %Y" v :zone "UTC")` (or `(time-format v ...)`): a time, as `strftime` writes it, in the local
/// zone, UTC or a named one. A bare date is the start of that day in the zone.
fn format_time(text: String, fmt: String, zone: String) -> steel::rvals::Result<String> {
    use jiff::{civil, tz::TimeZone, Timestamp};
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let tz = match zone.as_str() {
        "local" => TimeZone::system(),
        "UTC" | "utc" => TimeZone::UTC,
        name => TimeZone::get(name)
            .map_err(|_| fail(format!("format :time: no time zone `{name}`; use \"local\", \"UTC\" or a name like \"Europe/Paris\"")))?,
    };
    let t = text.trim();
    let zoned = if let Ok(ts) = t.parse::<Timestamp>() {
        ts.to_zoned(tz)
    } else if let Ok(dt) = t.parse::<civil::DateTime>() {
        dt.to_zoned(tz).map_err(|e| fail(format!("format :time: {e}")))?
    } else if let Ok(d) = t.parse::<civil::Date>() {
        d.to_zoned(tz).map_err(|e| fail(format!("format :time: {e}")))?
    } else {
        return Err(fail(format!("format :time: `{t}` is not a time; use text like \"2026-11-09T14:30:00Z\" or \"2026-11-09\"")));
    };
    jiff::fmt::strtime::format(&fmt, &zoned).map_err(|e| fail(format!("format :time: bad format `{fmt}`: {e}")))
}

/// `(__format-string "%d items, %.2f" args)`: printf's `%d %f %s %%`, with the flags `-` `0` `+` and space,
/// a width and a precision. A mistake in the text or the values is an error, never a guess.
fn format_string(fmt: String, args: Vec<SteelVal>) -> steel::rvals::Result<String> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, format!("format: {m}"));
    const LIMIT: usize = 1000;
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    let mut values = args.iter();
    let mut directives = 0;
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let (mut left, mut zero, mut plus, mut space) = (false, false, false, false);
        while let Some(flag) = chars.peek().copied() {
            match flag {
                '-' => left = true,
                '0' => zero = true,
                '+' => plus = true,
                ' ' => space = true,
                _ => break,
            }
            chars.next();
        }
        let number = |chars: &mut std::iter::Peekable<std::str::Chars>| -> steel::rvals::Result<Option<usize>> {
            let mut n: Option<usize> = None;
            while let Some(d) = chars.peek().and_then(|c| c.to_digit(10)) {
                let next = n.unwrap_or(0) * 10 + d as usize;
                if next > LIMIT {
                    return Err(fail(format!("a width or precision is at most {LIMIT}")));
                }
                n = Some(next);
                chars.next();
            }
            Ok(n)
        };
        let width = number(&mut chars)?.unwrap_or(0);
        let precision = if chars.peek() == Some(&'.') {
            chars.next();
            Some(number(&mut chars)?.unwrap_or(0))
        } else {
            None
        };
        let Some(kind) = chars.next() else { return Err(fail("the text ends after a `%`; write `%%` for a percent sign".into())) };
        if kind == '%' {
            out.push('%');
            continue;
        }
        directives += 1;
        let Some(value) = values.next() else {
            return Err(fail(format!("`%{kind}` has no value: the text has more directives than there are values")));
        };
        // the sign and the digits are padded apart, so that `%05d` gives -0042
        let (sign, body) = match kind {
            'd' | 'i' => match value {
                SteelVal::IntV(n) => (if *n < 0 { "-" } else { "" }, n.unsigned_abs().to_string()),
                other => return Err(fail(format!("`%{kind}` needs a whole number, not {other}"))),
            },
            'f' => {
                let f = match value {
                    SteelVal::IntV(n) => *n as f64,
                    SteelVal::NumV(f) => *f,
                    other => return Err(fail(format!("`%f` needs a number, not {other}"))),
                };
                (if f.is_sign_negative() && f != 0.0 { "-" } else { "" }, format!("{:.*}", precision.unwrap_or(6), f.abs()))
            }
            's' => {
                let text = match value {
                    SteelVal::StringV(t) => t.to_string(),
                    SteelVal::Void => String::new(),
                    other => other.to_string(),
                };
                ("", precision.map_or(text.clone(), |p| text.chars().take(p).collect()))
            }
            other => return Err(fail(format!("there is no directive `%{other}`; use %d, %f, %s or %%"))),
        };
        let sign = match (sign, kind != 's' && plus, kind != 's' && space) {
            ("", true, _) => "+",
            ("", false, true) => " ",
            (s, _, _) => s,
        };
        let len = sign.chars().count() + body.chars().count();
        let fill = width.saturating_sub(len);
        if left {
            out.push_str(sign);
            out.push_str(&body);
            out.extend(std::iter::repeat(' ').take(fill));
        } else if zero && kind != 's' {
            out.push_str(sign);
            out.extend(std::iter::repeat('0').take(fill));
            out.push_str(&body);
        } else {
            out.extend(std::iter::repeat(' ').take(fill));
            out.push_str(sign);
            out.push_str(&body);
        }
    }
    if values.next().is_some() {
        return Err(fail(format!("the text has {directives} directive{} but there are more values", if directives == 1 { "" } else { "s" })));
    }
    Ok(out)
}

/// `(__cell note-id "field")`: the field of that note as `<view field="...">` shows it by default.
fn cell(id: String, key: String) -> crate::html::NodeVal {
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return crate::html::NodeVal(Node::Fragment(vec![])) };
    let (reply, answer) = channel();
    if tx.send(Msg::Cell(id, key, reply)).is_err() {
        return crate::html::NodeVal(Node::Fragment(vec![]));
    }
    crate::html::NodeVal(answer.recv().unwrap_or(Node::Fragment(vec![])))
}

/// `(__def-xml 'name (list :tag "red" :renders f))`: say that the tag is defined, and give back `f`.
fn define_tag(name: SteelVal, opts: Vec<SteelVal>) -> steel::rvals::Result<SteelVal> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let name = match &name {
        SteelVal::SymbolV(s) => s.to_string(),
        other => return Err(fail(format!("def-xml: expected a name, not {other}"))),
    };
    let (mut tag, mut renders, mut style, mut inline) = (None, None, Vec::new(), false);
    let mut i = 0;
    while i < opts.len() {
        let key = match &opts[i] {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").map(str::to_string),
            _ => None,
        };
        let value = opts.get(i + 1).ok_or_else(|| fail("def-xml: every keyword needs a value".into()))?;
        match key.as_deref() {
            Some("tag") => match value {
                SteelVal::StringV(t) => tag = Some(t.to_string()),
                other => return Err(fail(format!("def-xml: :tag needs a name in quotes, not {other}"))),
            },
            Some("renders") => renders = Some(value.clone()),
            // the same as a `def-css` for the class this tag leaves
            Some("style") => style = style_list(value, "def-xml")?,
            // the layout is read from the text before the page is laid out; here it only picks the default element
            Some("inline") => inline = matches!(value, SteelVal::BoolV(true)),
            Some("block") => {}
            Some(other) => return Err(fail(format!("def-xml: no keyword :{other}; use :tag, :renders, :style and :inline"))),
            None => return Err(fail(format!("def-xml: expected a keyword like :tag, not {}", opts[i]))),
        }
        i += 2;
    }
    let Some(tag) = tag else { return Err(fail("def-xml needs :tag \"name\"".into())) };
    if let Some(problem) = crate::markup::tag_name_problem(&tag) {
        return Err(fail(format!("def-xml: {problem}")));
    }
    // without :renders the tag is the element of its own name, if there is one, else a div or a span
    let renders = match renders {
        Some(r) => r,
        None => crate::html::constructor(&tag)
            .or_else(|| crate::html::constructor(if inline { "span" } else { "div" }))
            .expect("div and span are constructors"),
    };
    let decls = css_decls(&style, "def-xml")?;
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        if !decls.is_empty() {
            let _ = tx.send(Msg::Styled(tag.clone(), decls.join("; ")));
        }
        let _ = tx.send(Msg::Defined(tag, name));
    }
    Ok(renders)
}

/// Declarations from a list of keywords and values, like `(:padding "1rem" :color "gray")`: each
/// property is checked against the same list as `:style`. `who` names the caller in an error.
fn css_decls(items: &[SteelVal], who: &str) -> steel::rvals::Result<Vec<String>> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, format!("{who}: {m}"));
    let mut decls = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let key = match &items[i] {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").map(str::to_string),
            _ => None,
        }
        .ok_or_else(|| fail(format!("expected a property like :padding, not {}", items[i])))?;
        let value = items.get(i + 1).ok_or_else(|| fail(format!(":{key} needs a value")))?;
        let text = match value {
            SteelVal::StringV(t) => t.to_string(),
            SteelVal::IntV(n) => n.to_string(),
            SteelVal::NumV(n) => n.to_string(),
            other => return Err(fail(format!(":{key} needs a value in quotes, not {other}"))),
        };
        if let Some(why) = crate::node::style_problem(&key, &text) {
            return Err(fail(why));
        }
        decls.push(format!("{key}: {text}"));
        i += 2;
    }
    Ok(decls)
}

/// The list after `:style`.
fn style_list(value: &SteelVal, who: &str) -> steel::rvals::Result<Vec<SteelVal>> {
    match value {
        SteelVal::ListV(items) => Ok(items.iter().cloned().collect()),
        other => Err(steel::rerrs::SteelErr::new(
            steel::rerrs::ErrorKind::Generic,
            format!("{who}: :style needs a quoted list like '(:padding \"1rem\"), not {other}"),
        )),
    }
}

/// `(__def-css 'name (list :selector "callout" :style '(:padding "1rem" ...)))`: a style rule for the
/// class `callout` in this note. The properties are in `:style`, a quoted list of keywords and values,
/// or are written as keywords beside `:selector`. Gives back the selector.
fn define_css(name: SteelVal, opts: Vec<SteelVal>) -> steel::rvals::Result<SteelVal> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    if !matches!(name, SteelVal::SymbolV(_)) {
        return Err(fail(format!("def-css: expected a name, not {name}")));
    }
    let mut selector = None;
    let mut props = Vec::new();
    let mut i = 0;
    while i < opts.len() {
        let key = match &opts[i] {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").map(str::to_string),
            _ => None,
        }
        .ok_or_else(|| fail(format!("def-css: expected a keyword like :selector or :style, not {}", opts[i])))?;
        let value = opts.get(i + 1).ok_or_else(|| fail(format!("def-css: :{key} needs a value")))?;
        i += 2;
        match key.as_str() {
            "selector" => match value {
                SteelVal::StringV(t) => selector = Some(t.to_string()),
                other => return Err(fail(format!("def-css: :selector needs a class name in quotes, not {other}"))),
            },
            "style" => props.extend(style_list(value, "def-css")?),
            // any other keyword is a property written directly
            _ => props.extend([opts[i - 2].clone(), value.clone()]),
        }
    }
    let decls = css_decls(&props, "def-css")?;
    let Some(selector) = selector else { return Err(fail("def-css needs :selector \"name\"".into())) };
    if !crate::node::css_name_ok(&selector) {
        return Err(fail(format!("def-css: `{selector}` is not a class name: use lowercase letters, digits and hyphens, starting with a letter")));
    }
    if decls.is_empty() {
        return Err(fail("def-css needs at least one property, in :style '(:padding \"1rem\") or as :padding \"1rem\"".into()));
    }
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Styled(selector.clone(), decls.join("; ")));
    }
    Ok(SteelVal::StringV(selector.into()))
}

/// A thread that runs scripts on an engine it builds (about 70 ms, so not while a page waits).
/// Steel engines cannot cross threads, and engines cloned from one share more than they
/// should: a script that defines a name the engine already has, such as `a`, `map` or `+`,
/// changes it for every engine cloned from that one afterwards.
///
/// So there are two kinds of worker. A *reusable* one clones its engine for each page's
/// script, and is only given a script that cannot define a name (`is_pure`). A *single-use*
/// one runs its engine directly and ends with its session, so whatever a script defines
/// dies with it.
fn worker(jobs: std::sync::mpsc::Receiver<Job>, reusable: bool) {
    let mut built = Engine::new_sandboxed();
    crate::html::register(&mut built);
    built.register_fn("__self", || ask(None));
    built.register_fn("__load", |title: String| ask(Some(title)));
    built.register_fn("__select", select_notes);
    built.register_fn("__def-xml", define_tag);
    built.register_fn("__def-css", define_css);
    built.register_fn("__cell", |id: String, key: String| cell(id, key));
    built.register_fn("__label", label);
    built.register_fn("__time-format", format_time);
    built.register_fn("__format-string", format_string);
    let mut template = Some(built);
    let mut engine: Option<Engine> = None;
    for job in jobs {
        let reply = match &job {
            Job::End if reusable => {
                engine = None;
                continue;
            }
            Job::End => return,
            Job::Begin { reply } | Job::Eval { reply, .. } | Job::Expand { reply, .. } => reply.clone(),
        };
        let _ = reply.send(Msg::Started);
        CURRENT.with(|c| *c.borrow_mut() = Some(reply.clone()));
        crate::html::reset_count();
        let out: Result<Shown, String> = match job {
            Job::Begin { .. } => {
                // a reusable worker clones its engine; a single-use one hands it over, once
                let fresh = if reusable { template.clone() } else { template.take() };
                match fresh {
                    Some(mut fresh) => {
                        let r = run(&mut fresh, PRELUDE).map(shown);
                        engine = r.is_ok().then_some(fresh);
                        r
                    }
                    None => Err("this script engine was already used".into()),
                }
            }
            Job::Eval { source, .. } => match engine.as_mut() {
                Some(e) => run(e, &crate::dialect::rewrite(&source)).map(shown),
                None => Err("the scripts of this page were stopped".into()),
            },
            Job::Expand { func, attrs, children, .. } => match engine.as_mut() {
                Some(e) => expand(e, &func, attrs, children),
                None => Err("the scripts of this page were stopped".into()),
            },
            Job::End => unreachable!("handled above"),
        };
        CURRENT.with(|c| *c.borrow_mut() = None);
        let _ = reply.send(Msg::Done(out));
    }
}

/// Call a defined tag's function with the body, and with the attributes as keywords after it.
fn expand(engine: &mut Engine, func: &str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Result<Shown, String> {
    let kids: Vec<SteelVal> = children.into_iter().map(|n| crate::html::NodeVal(n).into_steelval().expect("a node is a value")).collect();
    let mut args = vec![kids.into_steelval().expect("a list is a value")];
    for (name, value) in attrs {
        args.push(SteelVal::SymbolV(format!("#:{name}").into()));
        args.push(value.into_steelval().expect("a string is a value"));
    }
    engine.call_function_by_name_with_args(func, args).map(shown).map_err(|e| e.to_string())
}

/// Idle reusable workers. A session takes one for a pure script and gives it back.
static REUSABLE: std::sync::Mutex<Vec<Sender<Job>>> = std::sync::Mutex::new(Vec::new());

/// Single-use workers that have built their engine and are waiting. Each one taken is
/// replaced at once, and the replacement builds on its own thread.
static SINGLE: std::sync::Mutex<Vec<Sender<Job>>> = std::sync::Mutex::new(Vec::new());

/// How many single-use workers are kept ready. An idle engine is about 28 MB.
const KEEP_READY: usize = 1;

fn spawn_worker(reusable: bool) -> Sender<Job> {
    let (tx, rx) = channel();
    std::thread::spawn(move || worker(rx, reusable));
    tx
}

fn acquire_reusable() -> Sender<Job> {
    REUSABLE.lock().unwrap().pop().unwrap_or_else(|| spawn_worker(true))
}

fn release_reusable(worker: Sender<Job>) {
    if worker.send(Job::End).is_ok() {
        REUSABLE.lock().unwrap().push(worker);
    }
}

fn acquire_single() -> Sender<Job> {
    let mut free = SINGLE.lock().unwrap();
    let taken = if free.is_empty() { None } else { Some(free.remove(0)) };
    while free.len() < KEEP_READY {
        free.push(spawn_worker(false));
    }
    drop(free);
    taken.unwrap_or_else(|| spawn_worker(false))
}

/// Start the workers ahead of the first script, so building their engines is not paid for then.
pub fn warm() {
    let mut reusable = REUSABLE.lock().unwrap();
    if reusable.is_empty() {
        reusable.push(spawn_worker(true));
    }
    drop(reusable);
    let mut single = SINGLE.lock().unwrap();
    while single.len() < KEEP_READY {
        single.push(spawn_worker(false));
    }
}

/// Whether a script cannot define or change a name, so it is safe on a reusable engine. This
/// reads the text, and is cautious: any `define`, `def` (which `def-xml` and `default` both
/// contain), `set!`, `struct`, `eval` or `syntax` sends it to a single-use engine. The only
/// cost of a script wrongly judged not pure is the time to build an engine for it.
pub fn is_pure(source: &str) -> bool {
    !["def", "set!", "struct", "eval", "syntax", "macro", "import", "require", "load"].iter().any(|w| source.contains(w))
}

/// The scripts of one note on one page. Each runs in an engine of its own, which is not used
/// again, so one script cannot see another's definitions. The exception is a script that
/// defines a tag with `def-xml`: its engine is kept until the page is done, so the tag can be
/// expanded wherever the note's prose uses it. The note in scope is `*self*`.
pub struct Session<'v> {
    vault: &'v dyn Vault,
    scope: Option<String>,
    /// Engines kept for the tags their scripts defined.
    kept: Vec<Option<Sender<Job>>>,
    /// Tags defined: where its engine is in `kept`, and the function that renders it.
    tags: std::collections::HashMap<String, (usize, String)>,
    /// Tags the script now running is defining.
    defining: Vec<(String, String)>,
    /// The style rules the note's scripts wrote: the class, and its declarations.
    styles: Vec<(String, String)>,
    limit: Duration,
}

impl<'v> Session<'v> {
    pub fn new(vault: &'v dyn Vault, scope: Option<&str>) -> Self {
        Session {
            vault,
            scope: scope.map(str::to_string),
            kept: Vec::new(),
            tags: Default::default(),
            defining: Vec::new(),
            styles: Vec::new(),
            limit: Duration::from_secs(2),
        }
    }

    /// Run a script in an engine of its own: a reusable one if the script cannot define a name,
    /// else a single-use one, which is kept if the script defines tags.
    pub fn eval(&mut self, source: &str) -> Result<Shown, String> {
        let pure = is_pure(source);
        let worker = if pure { acquire_reusable() } else { acquire_single() };
        let done = |worker: Sender<Job>| {
            if pure {
                release_reusable(worker);
            } else {
                let _ = worker.send(Job::End);
            }
        };
        let (out, gave_up) = self.exchange(&worker, |reply| Job::Begin { reply });
        if gave_up {
            return out; // the worker is stuck: let it go
        }
        if let Err(why) = out {
            done(worker);
            return Err(why);
        }
        self.defining.clear();
        let source = source.to_string();
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Eval { source, reply });
        if gave_up {
            self.defining.clear();
            return out;
        }
        if self.defining.is_empty() {
            done(worker);
        } else {
            let at = self.kept.len();
            self.kept.push(Some(worker));
            for (tag, func) in self.defining.drain(..) {
                self.tags.insert(tag, (at, func));
            }
        }
        out
    }

    /// The style rules the scripts so far have written.
    pub fn styles(&self) -> &[(String, String)] {
        &self.styles
    }

    /// Whether a script of this page has defined this tag.
    pub fn defines(&self, tag: &str) -> bool {
        self.tags.contains_key(tag)
    }

    /// The nodes a defined tag gives for this body and these attributes.
    pub fn expand(&mut self, tag: &str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Result<Shown, String> {
        let Some((at, func)) = self.tags.get(tag).cloned() else { return Err(format!("no tag `{tag}` is defined")) };
        let Some(worker) = self.kept.get(at).cloned().flatten() else {
            return Err("the script that defines this tag took too long".into());
        };
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Expand { func, attrs, children, reply });
        if gave_up {
            self.kept[at] = None; // stuck: let it go
        }
        out
    }

    /// Send a job and answer what it asks of the vault until it is done. The flag says
    /// it outran the limit, so the worker is lost. (Steel 0.8.3 stores an interrupt flag
    /// but never reads it, so a runaway script cannot be stopped: we stop waiting, and
    /// the worker keeps spinning until the app exits.)
    fn exchange(&mut self, worker: &Sender<Job>, make: impl FnOnce(Sender<Msg>) -> Job) -> (Result<Shown, String>, bool) {
        let (tx, rx) = channel::<Msg>();
        if worker.send(make(tx)).is_err() {
            return (Err("the script engine stopped; try again".into()), true);
        }
        // the clock starts when the worker takes the job up, not while it is still starting
        let mut deadline = None;
        loop {
            let wait = deadline.map_or(Duration::from_secs(60), |d: Instant| d.saturating_duration_since(Instant::now()));
            match rx.recv_timeout(wait) {
                Ok(Msg::Started) => deadline = Some(Instant::now() + self.limit),
                Ok(Msg::Done(r)) => return (r, false),
                Ok(Msg::Defined(tag, func)) => self.defining.push((tag, func)),
                Ok(Msg::Styled(class, decls)) => self.styles.push((class, decls)),
                Ok(Msg::Select(q, reply)) => {
                    let _ = reply.send(self.vault.select(&q));
                }
                Ok(Msg::Cell(id, key, reply)) => {
                    let _ = reply.send(crate::markup::cell(self.vault, &id, &key));
                }
                Ok(Msg::Load(title, reply)) => {
                    let id = match title {
                        None => self.scope.clone(),
                        Some(t) => self.vault.load(&t).map(|l| l.id),
                    };
                    let _ = reply.send(id.and_then(|id| self.vault.note_data(&id)));
                }
                Err(_) => return (Err("the script took too long".into()), true),
            }
        }
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        for worker in self.kept.drain(..).flatten() {
            let _ = worker.send(Job::End);
        }
    }
}

/// Run one script on its own, for the note in scope.
pub fn eval(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Shown, String> {
    Session::new(vault, scope).eval(source)
}

/// How a result reads on the page: nodes as a page, a string as itself, anything else as Scheme writes it.
fn shown(v: SteelVal) -> Shown {
    if let Some(node) = crate::html::as_node(&v) {
        return Shown::Page(node);
    }
    Shown::Text(match v {
        SteelVal::StringV(s) => s.to_string(),
        SteelVal::Void => String::new(),
        other => other.to_string(),
    })
}

/// Steel's message for a keyword used as a function says nothing about what to do; this does.
fn friendly(e: String) -> String {
    if let Some(at) = e.find("function type not supported: #:") {
        let name = e[at..].trim_start_matches("function type not supported: #:").split_whitespace().next().unwrap_or("");
        return format!("`:{name}` is a keyword, not a function. A list of keywords is written with a quote: '(:{name} ...)");
    }
    e
}

fn run(engine: &mut Engine, source: &str) -> Result<SteelVal, String> {
    let mut last = SteelVal::Void;
    for v in engine.run(source.to_string()).map_err(|e| friendly(e.to_string()))? {
        last = v;
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::NoVault;

    fn text(r: Result<Shown, String>) -> Result<String, String> {
        r.map(|s| match s {
            Shown::Text(t) => t,
            Shown::Page(n) => format!("PAGE {}", crate::node::to_html(&n)),
        })
    }

    fn run_plain(src: &str) -> Result<String, String> {
        text(eval(src, &NoVault, None))
    }

    /// The page a script builds, as HTML.
    fn html(src: &str) -> Result<String, String> {
        text(eval(src, &vault(), Some("a"))).map(|t| t.strip_prefix("PAGE ").unwrap_or(&t).to_string())
    }

    struct Notes(Vec<NoteData>);

    impl Vault for Notes {
        fn load(&self, title: &str) -> Option<crate::markup::Loaded> {
            let n = self.0.iter().find(|n| n.title == title)?;
            Some(crate::markup::Loaded { id: n.id.clone(), content: n.content.clone(), content_type: n.content_type.clone() })
        }
        fn value(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn note_data(&self, id: &str) -> Option<NoteData> {
            self.0.iter().find(|n| n.id == id).cloned()
        }
    }

    fn note(id: &str, title: &str, fields: Vec<(&str, Vec<Val>)>) -> NoteData {
        NoteData {
            id: id.into(),
            title: title.into(),
            content: format!("body of {title}"),
            content_type: "text/vnd.coqui".into(),
            created: "2026-01-01T00:00:00Z".into(),
            modified: "2026-02-01T00:00:00Z".into(),
            tags: vec![],
            fields: fields.into_iter().map(|(n, v)| (n.to_string(), v)).collect(),
        }
    }

    fn vault() -> Notes {
        Notes(vec![
            note("a", "Aspirin", vec![("dose", vec![Val::Number(75.0)]), ("brand", vec![Val::Text("Bayer".into())]), ("on", vec![Val::Bool(true)])]),
            note("b", "Bromide", vec![("labels", vec![Val::Text("x".into()), Val::Text("y".into())]), ("when", vec![Val::Time { start: "2026-03-01T00:00:00Z".into(), end: "2026-03-02T00:00:00Z".into() }])]),
        ])
    }

    fn with_vault(src: &str) -> Result<String, String> {
        text(eval(src, &vault(), Some("a")))
    }

    #[test]
    fn arithmetic_and_define() {
        assert_eq!(run_plain("(define (sq x) (* x x)) (sq 7)").unwrap(), "49");
    }

    #[test]
    fn strings_and_lists() {
        assert_eq!(run_plain("(string-append \"a\" \"b\")").unwrap(), "ab");
        assert_eq!(run_plain("(map (lambda (x) (+ x 1)) '(1 2 3))").unwrap(), "(2 3 4)");
    }

    #[test]
    fn errors_come_back_as_text() {
        assert!(!run_plain("(+ 1 \"a\")").unwrap_err().is_empty());
        assert!(run_plain("(").is_err());
    }

    #[test]
    fn sandbox_has_no_files_or_processes() {
        for src in ["(read-file \"/etc/passwd\")", "(command \"ls\")", "(open-input-file \"/etc/passwd\")"] {
            assert!(run_plain(src).is_err(), "{src} should not run");
        }
    }

    #[test]
    fn runaway_loop_is_given_up_on() {
        let t = Instant::now();
        let mut session = Session::new(&NoVault, None);
        session.limit = Duration::from_millis(300);
        let r = session.eval("(define (f) (f)) (f)");
        assert!(r.is_err(), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(5));
        // the stuck worker was let go: the page's next script, and the next page, get working ones
        assert_eq!(text(session.eval("(+ 1 2)")).unwrap(), "3");
        assert_eq!(run_plain("(+ 1 2)").unwrap(), "3");
    }

    #[test]
    fn keywords_are_written_with_a_bare_colon() {
        assert_eq!(with_vault("(field :title)").unwrap(), "Aspirin");
        assert_eq!(with_vault("(field :labels :note (note \"Bromide\"))").unwrap(), "(\"x\" \"y\")");
        assert_eq!(with_vault("(field #:title)").unwrap(), "Aspirin", "Steel's own spelling still works");
        assert_eq!(with_vault("\":title\"").unwrap(), ":title", "a string is not rewritten");
    }

    #[test]
    fn constructors_build_nodes() {
        assert_eq!(html("(p \"a\" (strong \"b\"))").unwrap(), "<p>a<strong>b</strong></p>");
        assert_eq!(html("(a :href \"https://x.org\" :class \"c\" \"go\")").unwrap(), "<a href=\"https://x.org\" class=\"c\">go</a>");
        assert_eq!(html("(ul (map (lambda (x) (li x)) '(\"a\" 2)))").unwrap(), "<ul><li>a</li><li>2</li></ul>");
        assert_eq!(html("(br)").unwrap(), "<br>");
        assert_eq!(html("(p (field :title))").unwrap(), "<p>Aspirin</p>");
    }

    #[test]
    fn a_list_of_nodes_is_a_page_and_text_is_escaped() {
        assert_eq!(html("(list (p \"a\") (p \"b\"))").unwrap(), "<p>a</p><p>b</p>");
        assert_eq!(html("(p \"<b>x</b> & y\")").unwrap(), "<p>&lt;b&gt;x&lt;/b&gt; &amp; y</p>");
        assert_eq!(with_vault("(list 1 2)").unwrap(), "(1 2)", "no node in it: still Scheme text");
    }

    #[test]
    fn attributes_checked_when_the_node_is_made() {
        for bad in [
            "(p :onclick \"x\" \"a\")",
            "(a :href \"javascript:alert(1)\" \"a\")",
            "(br \"content\")",
            "(p :class)",
            "(p #t)",
        ] {
            assert!(html(bad).is_err(), "{bad}");
        }
        assert!(html("(script \"x\")").is_err(), "no script constructor");
        assert!(html("(input)").is_err(), "controls are not built by scripts");
        assert_eq!(html("(td :colspan 2 \"x\")").unwrap(), "<td colspan=\"2\">x</td>");
        assert_eq!(html("(details :open #t (summary \"s\"))").unwrap(), "<details open=\"\"><summary>s</summary></details>");
        assert_eq!(html("(details :open #f \"x\")").unwrap(), "<details>x</details>");
    }

    #[test]
    fn link_builds_a_note_link_or_a_web_link() {
        assert_eq!(html("(link \"see\" :to \"Bromide\")").unwrap(), "<a data-target=\"Bromide\">see</a>");
        assert_eq!(html("(link :to \"Bromide\")").unwrap(), "<a data-target=\"Bromide\">Bromide</a>");
        assert_eq!(html("(link \"x\" :to \"https://x.org\")").unwrap(), "<a href=\"https://x.org\">x</a>");
        assert!(html("(link \"x\")").is_err());
    }

    #[test]
    fn a_script_cannot_make_unbounded_nodes() {
        let e = html("(define (go n) (if (> n 0) (cons (p \"x\") (go (- n 1))) '())) (go 100000)").unwrap_err();
        assert!(e.contains("more than"), "{e}");
    }

    #[test]
    fn percent_paren_makes_a_short_function() {
        assert_eq!(with_vault("(map %(+ _ 1) '(1 2 3))").unwrap(), "(2 3 4)");
        assert_eq!(with_vault("(map %(map %(* _ 10) _) '((1 2) (3)))").unwrap(), "((10 20) (30))");
        assert_eq!(
            html("(ul (map %(li (note-title _)) (list (note \"Aspirin\") (note \"Bromide\"))))").unwrap(),
            "<ul><li>Aspirin</li><li>Bromide</li></ul>"
        );
        assert_eq!(with_vault("(map %(field :dose :note _) (list (note \"Aspirin\")))").unwrap(), "(75)");
    }

    #[test]
    fn time_format_writes_a_time_the_way_strftime_does() {
        let f = |src: &str| run_plain(src);
        assert_eq!(f("(time-format \"2026-11-09T14:30:00Z\" \"%Y-%m-%d %H:%M\" :zone \"UTC\")").unwrap(), "2026-11-09 14:30");
        assert_eq!(f("(time-format \"2026-11-09T14:30:00Z\" \"%A %-d %B %Y\" :zone \"UTC\")").unwrap(), "Monday 9 November 2026");
        // a named zone moves the clock: New York is five hours behind in November
        assert_eq!(f("(time-format \"2026-11-09T14:30:00Z\" \"%H:%M %Z\" :zone \"America/New_York\")").unwrap(), "09:30 EST");
        // local is the default; whatever the machine's zone, the year of midsummer noon is the same
        assert_eq!(f("(time-format \"2026-06-15T12:00:00Z\" \"%Y\")").unwrap(), "2026");
        // a bare date, and a date and time with no zone, are read in the zone asked for
        assert_eq!(f("(time-format \"2026-11-09\" \"%a %d %b\" :zone \"UTC\")").unwrap(), "Mon 09 Nov");
        assert_eq!(f("(time-format \"2026-11-09T14:30\" \"%H:%M\" :zone \"UTC\")").unwrap(), "14:30");
        // a missing value, as an :on-cell sees for a field a note lacks, is blank
        assert_eq!(f("(time-format #f \"%Y\")").unwrap(), "");
    }

    #[test]
    fn def_xml_without_renders_uses_the_element_of_that_name_or_a_div_or_a_span() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        assert!(f("(def-xml a :tag \"small\")").is_ok(), "an element that exists");
        assert!(f("(def-xml a :tag \"mine\")").is_ok(), "a name that is no element");
        assert!(f("(def-xml a :tag \"mine\" :inline #t)").is_ok());
        assert!(f("(def-xml a :tag \"link\")").unwrap_err().contains("built-in"));
    }

    #[test]
    fn def_xml_style_is_a_def_css_for_its_class() {
        let src = "(def-xml note-box :tag \"note-box\" :renders %(div _) :style '(:padding \"1rem\" :color \"gray\"))";
        assert!(eval(src, &NoVault, None).is_ok());
        let bad = "(def-xml a :tag \"x\" :renders %(div _) :style '(:position \"fixed\"))";
        assert!(text(eval(bad, &NoVault, None)).unwrap_err().contains("def-xml: `position` is not an allowed"));
        let not_list = "(def-xml a :tag \"x\" :renders %(div _) :style \"color: red\")";
        assert!(text(eval(not_list, &NoVault, None)).unwrap_err().contains("needs a quoted list"));
    }

    #[test]
    fn format_string_fills_in_printf_style() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        assert_eq!(f("(format :string \"%d items, %.2f total, %s\" 3 4.5 \"ok\")").unwrap(), "3 items, 4.50 total, ok");
        assert_eq!(f("(format :string \"100%% of %s\" 'x)").unwrap(), "100% of x");
        assert_eq!(f("(format :string \"[%5d|%-5d|%05d|%+d|% d]\" 42 42 -42 7 7)").unwrap(), "[   42|42   |-0042|+7| 7]");
        assert_eq!(f("(format :string \"[%8.3f|%-8.1f|%.0f]\" 3.14159 2.0 2.5)").unwrap(), "[   3.142|2.0     |2]");
        assert_eq!(f("(format :string \"[%6s|%-6s|%.2s]\" \"ab\" \"ab\" \"abcdef\")").unwrap(), "[    ab|ab    |ab]");
        assert_eq!(f("(format :string \"%s %s\" '(1 2) #t)").unwrap(), "(1 2) #true");
        assert_eq!(f("(format :string \"no directives\")").unwrap(), "no directives");
        assert_eq!(f("(format :string \"%f\" 1)").unwrap(), "1.000000");
    }

    #[test]
    fn format_says_what_is_wrong_and_never_guesses() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        for (src, says) in [
            ("(format :string \"%d\")", "no value"),
            ("(format :string \"%d\" 1 2)", "more values"),
            ("(format :string \"%d\" 2.5)", "whole number"),
            ("(format :string \"%d\" \"x\")", "whole number"),
            ("(format :string \"%f\" \"x\")", "needs a number"),
            ("(format :string \"%q\" 1)", "no directive"),
            ("(format :string \"50%\")", "ends after"),
            ("(format :string \"%99999d\" 1)", "at most"),
            ("(format :lisp \"~a\" 1)", ":string or :time"),
            ("(format \"x\" \"y\")", ":string or :time"),
            ("(format :string 5)", "in quotes"),
            ("(format :time \"%Y\")", "needs a time"),
        ] {
            let e = f(src).unwrap_err();
            assert!(e.contains(says), "{src}: {e}");
        }
    }

    #[test]
    fn format_time_is_time_format_and_time_format_stays() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        assert_eq!(f("(format :time \"%A %-d %B %Y\" \"2026-11-09T14:30:00Z\" :zone \"UTC\")").unwrap(), "Monday 9 November 2026");
        assert_eq!(f("(format :time \"%Y\" #f)").unwrap(), "");
        assert_eq!(
            f("(format :time \"%H:%M\" \"2026-11-09T14:30:00Z\" :zone \"UTC\")").unwrap(),
            f("(time-format \"2026-11-09T14:30:00Z\" \"%H:%M\" :zone \"UTC\")").unwrap()
        );
        assert!(f("(format :time \"%Y\" \"2026-11-09\" :tz \"UTC\")").unwrap_err().contains("no option :tz"));
    }

    #[test]
    fn time_format_takes_a_time_field_and_says_what_is_wrong() {
        assert_eq!(
            with_vault("(time-format (field :when :note (note \"Bromide\")) \"%Y-%m-%d\" :zone \"UTC\")").unwrap(),
            "2026-03-01"
        );
        assert_eq!(with_vault("(time-format (field :modified) \"%B\" :zone \"UTC\")").unwrap(), "February");
        for (bad, says) in [
            ("(time-format \"hello\" \"%Y\")", "is not a time"),
            ("(time-format 5 \"%Y\")", "the value is a time"),
            ("(time-format \"2026-11-09\" \"%Y\" :zone \"Nowhere/Land\")", "no time zone"),
            ("(time-format \"2026-11-09\" \"%Y\" :tz \"UTC\")", "no option :tz"),
            ("(time-format \"2026-11-09\" \"%\")", "bad format"),
        ] {
            let e = run_plain(bad).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn only_a_script_that_cannot_define_a_name_is_judged_pure() {
        for pure in ["(ul (map %(li (note-title _)) (select-notes :tag \"x\")))", "(+ 1 2)", "(let loop ([i 0]) (if (< i 3) (loop (+ i 1)) i))", "(notes->table (select-notes) :fields '(:title))"] {
            assert!(is_pure(pure), "{pure}");
        }
        for impure in ["(define x 1)", "(def x 1)", "(def-xml r :tag \"r\" :renders %(em _))", "(set! x 1)", "(struct p (x))", "(define-syntax m (syntax-rules () ((_) 1)))", "(eval '(+ 1 2))", "(define-values (a b) (values 1 2))"] {
            assert!(!is_pure(impure), "{impure}");
        }
    }

    #[test]
    fn one_script_cannot_break_the_next_whatever_it_defines() {
        for _ in 0..4 {
            // names the engine already has: a constructor, a builtin, an operator, a prelude function
            run_plain("(define (a x) x) (define (map f l) 5) (define (+ x y) 0) (define (note t) 1) (define *self* 2) 1").unwrap();
            assert_eq!(html("(a :href \"https://x.org\" :class \"c\" \"go\")").unwrap(), "<a href=\"https://x.org\" class=\"c\">go</a>");
            assert_eq!(run_plain("(map (lambda (x) x) '(1 2))").unwrap(), "(1 2)");
            assert_eq!(run_plain("(+ 1 2)").unwrap(), "3");
            assert_eq!(with_vault("(note-title (note \"Bromide\"))").unwrap(), "Bromide");
            assert_eq!(with_vault("(note-title)").unwrap(), "Aspirin");
        }
    }

    #[test]
    fn def_defines_values_and_functions() {
        assert_eq!(run_plain("(def x 3) (def (sq y) (* y y)) (sq x)").unwrap(), "9");
    }

    #[test]
    fn self_is_the_note_in_scope() {
        assert_eq!(with_vault("(note-title)").unwrap(), "Aspirin");
        assert_eq!(with_vault("(field #:title)").unwrap(), "Aspirin");
        assert_eq!(with_vault("(note-content)").unwrap(), "body of Aspirin");
        assert_eq!(with_vault("(list (note-id) (note-modified))").unwrap(), "(\"a\" \"2026-02-01T00:00:00Z\")");
        assert_eq!(with_vault("(note? *self*)").unwrap(), "#true");
    }

    #[test]
    fn fields_keep_their_types() {
        assert_eq!(with_vault("(+ (field #:dose) 25)").unwrap(), "100");
        assert_eq!(with_vault("(field #:brand)").unwrap(), "Bayer");
        assert_eq!(with_vault("(field #:on)").unwrap(), "#true");
        assert_eq!(with_vault("(field #:nothing)").unwrap(), "#false");
    }

    #[test]
    fn another_note_is_read_by_title_and_may_be_missing() {
        assert_eq!(with_vault("(note-title (note \"Bromide\"))").unwrap(), "Bromide");
        assert_eq!(with_vault("(field #:labels #:note (note \"Bromide\"))").unwrap(), "(\"x\" \"y\")");
        assert_eq!(with_vault("(note \"Nope\")").unwrap(), "#false");
        assert_eq!(with_vault("(time-span? (field #:when #:note (note \"Bromide\")))").unwrap(), "#true");
    }

    #[test]
    fn with_no_note_in_scope_self_is_blank() {
        assert_eq!(run_plain("(note-title)").unwrap(), "");
        assert_eq!(run_plain("(field #:dose)").unwrap(), "#false");
    }

    #[test]
    fn the_whole_cost_of_a_script_is_small() {
        let t = Instant::now();
        for _ in 0..20 {
            with_vault("(note-title)").unwrap();
        }
        println!("20 scripts: {:?}", t.elapsed());
    }
}
