//! Scheme (Steel) for `<script>`: a fresh sandboxed engine per script, with the
//! note in scope as `*self*` and the vault readable through `(note-field "Title" 'field)`.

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
/// A parameter of a Scheme tool declared with `def-tool`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToolParam {
    pub name: String,
    pub kind: String,
    pub description: String,
    pub required: bool,
}

/// A Scheme tool declared with `(def-tool ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ToolDef {
    pub name: String,
    pub fn_name: String,
    pub description: String,
    pub params: Vec<ToolParam>,
}

impl ToolDef {
    /// JSON Schema for `arguments_schema` in `teke::tool::ToolSpec`.
    pub fn arguments_schema(&self) -> serde_json::Value {
        let mut props = serde_json::Map::new();
        let mut required = Vec::new();
        for p in &self.params {
            let ty = match p.kind.as_str() {
                "number" | "float" => "number",
                "integer" | "int" => "integer",
                "boolean" | "bool" => "boolean",
                _ => "string",
            };
            let mut obj = serde_json::Map::new();
            obj.insert("type".into(), serde_json::Value::String(ty.into()));
            if !p.description.is_empty() {
                obj.insert("description".into(), serde_json::Value::String(p.description.clone()));
            }
            props.insert(p.name.clone(), serde_json::Value::Object(obj));
            if p.required {
                required.push(serde_json::Value::String(p.name.clone()));
            }
        }
        serde_json::json!({
            "type": "object",
            "properties": props,
            "required": required,
            "additionalProperties": false,
        })
    }
}

enum Msg {
    /// The worker has taken the script up.
    Started,
    Done(Result<Shown, String>),
    /// `None` is the note in scope; `Some(title)` is another note.
    Load(Option<String>, Sender<Option<NoteData>>),
    /// The notes a query finds.
    Select(Query, Sender<Result<Vec<NoteData>, String>>),
    /// The notes a note links to (or, with `true`, is linked from), as titles the asker may see.
    Edges(String, bool, Sender<Vec<String>>),
    /// Of these tags (each the title of a note, if there is one), the ones the asker may see.
    VisibleTags(Vec<String>, Sender<Vec<String>>),
    /// What an input of the prompt gives, as it goes in the scratch note.
    NoteText(String, bool, bool),
    /// The RANA prompt asked for a write: it is queued, with the input's others, once the input has run.
    Edit(crate::writes::Request),
    /// A REPL asked for a chat: it is made and started once the input has run.
    Chat(ChatCall),
    /// `coqui:make-note` wants a title: the one asked for if it is free, else the first free `Note`, `Note/1`, ... It is
    /// kept for this input, so two notes made by it cannot take one.
    Claim(Option<String>, Sender<Result<String, String>>),
    /// A script printed something (`display` and its kin): kept for the REPL to log, and dropped by anything else.
    Output(String),
    /// What was printed so far is not the input's (the prelude's): forget it.
    OutputClear,
    /// A script asked for an event (`(display :toast "...")`): kept for the REPL to send, and dropped by anything else.
    Event(crate::events::Event),
    /// A script acted on the browser or the vault (see `may_act`).
    Acted,
    /// A script defined a tag: the tag, and the name of the function that renders it.
    Defined(String, String, bool),
    /// A script defined a tool via `def-tool`.
    ToolDefined(ToolDef),
    /// A script wrote a style rule: the class it selects, and its declarations.
    Styled(String, String),
    /// The way to stop the engine that took the job, sent when it starts.
    Controller(steel::steel_vm::ThreadStateController),
    /// A table cell: a field of a note, as `<view>` shows it.
    Cell(String, String, Sender<Node>),
    /// A parameter given to the note in scope, by name.
    Param(String, Sender<Option<String>>),
    /// Import image bytes fetched from Chromium CDP into the vault as a regular image note.
    ImportImage {
        title_hint: String,
        mime_hint: Option<String>,
        source_url: String,
        page_url: Option<String>,
        bytes: Vec<u8>,
        reply: Sender<Result<String, String>>,
    },
}

/// The names every script starts with. `__note` is the struct; scripts see it
/// through `note?` and the `note-...` readers, which default to `*self*`, and
/// through `field`, whose key is a keyword: `(field #:dose)` or `(field #:dose #:note n)`.
const PRELUDE: &str = r##"
(struct time-span (start end))
(struct __note (id title content content-type created modified tags fields))
(define nil '())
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
(define (__note-in-scope)
  (let ([d (__self)])
    (if (null? d) (__note "" "" "" "text/vnd.coqui" "" "" '() (hash)) (__build d))))
(define *self* (__note-in-scope))
;; a note is a note, or its title: wherever one is asked for, the title will do
(define (__note-of title) (__build (__load title)))
(define (__as-note n) (if (string? n) (__note-of n) n))
;; (note-get "Vegeta"): the note with exactly that title, or #f
(define (note-get title)
  (if (string? title) (__note-of title) (error! "note-get: a title in quotes, like (note-get \"Vegeta\")")))
(define (note? x) (__note? x))
(define (note-id [n *self*]) (__note-id (__as-note n)))
(define (note-title [n *self*]) (__note-title (__as-note n)))
(define (note-content [n *self*]) (__note-content (__as-note n)))
(define (note-content-type [n *self*]) (__note-content-type (__as-note n)))
(define (note-created [n *self*]) (__note-created (__as-note n)))
(define (note-modified [n *self*]) (__note-modified (__as-note n)))
(define (note-tags [n *self*]) (__note-tags (__as-note n)))
(define (note-fields [n *self*]) (__note-fields (__as-note n)))
(define (__field-name k)
  (cond [(string? k) k]
        [(symbol? k)
         (let ([s (symbol->string k)])
           (if (and (> (string-length s) 2) (equal? (substring s 0 2) "#:")) (substring s 2) s))]
        [else (error! "a field is a name in quotes, a keyword like :title, or a quoted symbol like 'title")]))
(define (coqui:read #:note [n *self*]) (note-content (__as-note n)))
(define (__ends-newline? a)
  (let ([n (string-length a)]) (and (> n 0) (equal? (substring a (- n 1) n) "\n"))))
(define (__join a b)
  (cond [(equal? a "") b]
        [(equal? b "") a]
        [(__ends-newline? a) (string-append a b)]
        [else (string-append a "\n" b)]))
(define (coqui:concatenate-notes . ns)
  (let loop ([rest ns] [text ""])
    (if (null? rest)
        text
        (let ([n (__as-note (car rest))])
          (if n
              (loop (cdr rest) (__join text (note-content n)))
              (error! "coqui:concatenate-notes: there is no such note"))))))
(define (coqui:read-field k #:note [n0 *self*])
  (let ([n (__as-note n0)] [name (__field-name k)])
    (cond [(equal? name "id") (__note-id n)]
          [(equal? name "title") (__note-title n)]
          [(equal? name "content") (__note-content n)]
          [(equal? name "content-type") (__note-content-type n)]
          [(equal? name "created") (__note-created n)]
          [(equal? name "modified") (__note-modified n)]
          [(equal? name "tags") (__note-tags n)]
          [else (hash-try-get (__note-fields n) name)])))
(define (coqui:note-exists? n) (if (string? n) (if (__note-of n) #t #f) (__note? n)))
(define (coqui:field-exists? f #:note [n0 *self*])
  (let ([n (__as-note n0)] [name (__field-name f)])
    (cond [(not n) #f]
          [(member name '("id" "title" "content" "content-type" "created" "modified" "tags")) #t]
          [else (hash-contains? (__note-fields n) name)])))
(define (coqui:note-tags [n0 *self*])
  (let ([n (__as-note n0)]) (if n (__visible-tags (__note-tags n)) '())))
(define (coqui:tag-exists? tag #:note [n *self*])
  (if (member (__field-name tag) (coqui:note-tags n)) #t #f))
(define (coqui:note-links [n0 *self*])
  (let ([n (__as-note n0)]) (if n (__edges (__note-id n) #f) '())))
(define (coqui:note-backlinks [n0 *self*])
  (let ([n (__as-note n0)]) (if n (__edges (__note-id n) #t) '())))
(define (coqui:note-age [n0 *self*])
  (let ([n (__as-note n0)]) (if n (__age (__note-created n)) #f)))
;; (param :servings): what {{Note|servings=4}} gave this note by that name, as text, or #f
(define (param k) (__param (__field-name k)))
;; The `note:` functions. Each takes the note first, as a note or a title; leave it out and it is the note in scope:
;; (note:read :title) is (note:read *self* :title). A field is named by a keyword, `:power-level`.
(define (__note-and-rest args)
  (if (and (pair? args) (or (__note? (car args)) (string? (car args))))
      (cons (__as-note (car args)) (cdr args))
      (cons *self* args)))
;; a field of a note, or one of what every note has: #f when the note or the field is not there
(define (__read n name)
  (cond [(not n) #f]
        [(equal? name "id") (__note-id n)]
        [(equal? name "title") (__note-title n)]
        [(equal? name "content") (__note-content n)]
        [(equal? name "content-type") (__note-content-type n)]
        [(equal? name "created") (__note-created n)]
        [(equal? name "modified") (__note-modified n)]
        [(equal? name "tags") (__visible-tags (__note-tags n))]
        [(equal? name "links") (__edges (__note-id n) #f)]
        [(equal? name "backlinks") (__edges (__note-id n) #t)]
        [else (hash-try-get (__note-fields n) name)]))
(define (__field-arg who rest)
  (if (null? rest) (error! (string-append who ": which field? as in (" who " :title)")) (__field-name (car rest))))
;; (note:read n :power-level): the value of the field, or #f when there is no such field or note
(define (note:read . args)
  (let ([na (__note-and-rest args)]) (__read (car na) (__field-arg "note:read" (cdr na)))))
;; the same: the value, which is true whenever the field is there (an empty field is ""), or #f
(define (note:field-exists? . args)
  (let ([na (__note-and-rest args)]) (__read (car na) (__field-arg "note:field-exists?" (cdr na)))))
(define (note:links . args) (or (__read (car (__note-and-rest args)) "links") '()))
(define (note:backlinks . args) (or (__read (car (__note-and-rest args)) "backlinks") '()))
;; how long ago the note was made, in seconds, or #f
(define (note:age . args)
  (let ([n (car (__note-and-rest args))]) (if n (__age (__note-created n)) #f)))
;; whether there is such a note: a title, or a note
(define (note:exists? n) (if (string? n) (if (__note-of n) #t #f) (__note? n)))
;; (note:tag-exists? n tag): whether the note has the tag
(define (note:tag-exists? . args)
  (let* ([na (__note-and-rest args)] [tags (__read (car na) "tags")])
    (if (and tags (member (__field-arg "note:tag-exists?" (cdr na)) tags)) #t #f)))
;; (note-field n 'power-level): the value of a field of a note (a title, or a note), typed: a number, a list of tags, a
;; date. The field is the content when it is left out, and the content is markup that `render` reads as that note.
;; #f when there is no such note or field.
(define (note-field n . k)
  (let ([nn (__as-note n)] [name (if (null? k) "content" (__field-name (car k)))])
    (cond [(not nn) #f]
          [(equal? name "content") (__markup (__note-content nn) (__note-title nn))]
          [else (__read nn name)])))
(define (__key-is? x name) (and (__keyword? x) (equal? (__key-name x) name)))
(define (__title-of n)
  (cond [(string? n) n]
        [(__note? n) (__note-title n)]
        [else (error! "view: :note is a title in quotes, or a note")]))
;; (view :note "Vegeta" :field 'power-level fallback ...), as <view note="Vegeta" field="power-level">fallback</view>
(define (view . args)
  (let loop ([l args] [n "self"] [f ""] [kids '()])
    (cond [(null? l) (__view (__title-of n) f (reverse kids))]
          [(or (__key-is? (car l) "note") (__key-is? (car l) "field"))
           (if (null? (cdr l)) (error! (string-append "view: :" (__key-name (car l)) " needs a value")) #t)
           (if (__key-is? (car l) "note")
               (loop (cddr l) (cadr l) f kids)
               (loop (cddr l) n (__field-name (cadr l)) kids))]
          [(__keyword? (car l)) (error! (string-append "view: no option :" (__key-name (car l)) "; use :note and :field"))]
          [else (loop (cdr l) n f (cons (car l) kids))])))
;; (note "Vegeta" ...) is (view :note "Vegeta" ...): with nothing more, (render (note-field "Vegeta" 'content))
(define (note title . rest) (apply view (cons (string->symbol "#:note") (cons title rest))))
;; (field 'power-level ...) is (view :field 'power-level ...)
;; (field 'power-level "Vegeta" ...) is (view :note "Vegeta" :field 'power-level ...): a note, or the title of one there is.
;; Any other text is the fallback
(define (field k . rest)
  (let* ([n (if (pair? rest) (car rest) #f)]
         [note? (or (__note? n) (and (string? n) (if (__note-of n) #t #f)))]
         [of (cons (string->symbol "#:field") (cons k (if note? (cdr rest) rest)))])
    (apply view (if note? (cons (string->symbol "#:note") (cons n of)) of))))
(define (__note-id-of n0)
  (let ([n (__as-note n0)])
    (if (__note? n) (__note-id n) (error! "note-query: the source must be a list of notes, or their titles"))))
(struct __all-notes ())
(define *all-notes* (__all-notes))
(define (__select-from source args)
  (map __build (__select (if (__all-notes? source) #f (map __note-id-of source)) args)))
(define (q:or . clauses) (cons 'or clauses))
(define (q:and . clauses) (cons 'and clauses))
(define (q:not clause) (list 'not clause))
(define (__clause? x)
  (and (list? x) (not (null? x))
       (or (__keyword? (car x)) (equal? (car x) 'or) (equal? (car x) 'and) (equal? (car x) 'not))))
(define (note-query . all)
  (cond [(null? all) (__select-from *all-notes* '())]
        [(__all-notes? (car all)) (__select-from (car all) (cdr all))]
        [(__clause? (car all)) (__select-from *all-notes* all)]
        [(list? (car all)) (__select-from (car all) (cdr all))]
        [(symbol? (car all)) (__select-from *all-notes* all)]
        [else (error! "note-query: the first argument is the notes to select from (*all-notes* or a list of notes), or a keyword")]))
;; (note-search "saiyan prince" ...): the notes with every word in the title, text or tags, as TiddlyWiki searches;
;; the rest are note-query's conditions
(define (note-search text . opts)
  (if (string? text)
      (apply note-query (cons #:search (cons text opts)))
      (error! "note-search: the words in quotes, like (note-search \"saiyan prince\")")))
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
                         (__before? (__sortable (coqui:read-field key #:note a)) (__sortable (coqui:read-field key #:note b)))))])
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
          (__cell-content (on-cell i key (if (__has? n key) (coqui:read-field key #:note n) #f)))
          (__default-cell n key))))
(define (__body rows spec on-cell)
  (let loop ([rs rows] [i 1] [out '()])
    (if (null? rs)
        (reverse out)
        (loop (cdr rs) (+ i 1)
              (cons (tr (map (lambda (f) (__cell-of (car rs) (car f) on-cell i)) spec)) out)))))
(define (notes->table rows . opts) (apply __notes->table (cons (if (list? rows) (map __as-note rows) rows) opts)))
(define (__notes->table rows . opts)
  (if (not (list? rows)) (error! "notes->table: the first argument is a list of notes, like (note-query :tag \"x\")") #t)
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
(define (repeat x n) (__repeat x n))
(define (cycle lst n) (__cycle lst n))
(define (drop lst n) (__drop lst n))
(define (contains lst x) (__contains lst x))
(define (any pred lst) (contains? pred lst))
(define (format kind fmt . rest)
  (cond [(not (string? fmt)) (error! "format: the second argument is the text to fill in, in quotes")]
        [(equal? kind #:string) (__format-string fmt rest)]
        [(equal? kind #:time) (__format-time fmt rest)]
        [else (error! "format: the first argument says what is formatted: :string or :time")]))
(define (__letter c)
  (if (< c 26)
      (substring "ABCDEFGHIJKLMNOPQRSTUVWXYZ" c (+ c 1))
      (string-append "column " (number->string (+ c 1)))))
(define (__where c r) (string-append (__letter c) (number->string r)))
(define (__header? t) (car t))
(define (__first-row t) (if (__header? t) 2 1))
(define (__cell-at t c r)
  (let ([rows (cdr t)])
    (if (or (< r 1) (> r (length rows)))
        (error! (string-append "there is no row " (number->string r) " in this table"))
        (let ([row (list-ref rows (- r 1))])
          (if (< c (length row)) (list-ref row c) "")))))
(define (__cell-number c r x)
  (cond [(number? x) x]
        [(pair? x)
         (let ([v (car (cdr x))])
           (cond [(number? v) v]
                 [(not v) (error! (string-append (__where c r) " has no value: its formula failed"))]
                 [else (error! (string-append (__where c r) " is text, not a number: " v))]))]
        [(equal? x "") 0]
        [else (error! (string-append (__where c r) " is text, not a number: " x))]))
(define (__ref t c r) (__cell-number c r (__cell-at t c r)))
(define (__collect t c from to formulas?)
  (let ([last (if to (min to (length (cdr t))) (length (cdr t)))])
    (let loop ([r from] [out '()])
      (if (> r last)
          (reverse out)
          (let ([x (__cell-at t c r)])
            (loop (+ r 1)
                  (cond [(equal? x "") out]
                        [(pair? x) (if formulas? (cons (__cell-number c r x) out) out)]
                        [else (cons (__cell-number c r x) out)])))))))
(define (__column t c) (__collect t c (__first-row t) #f #f))
(define (__range t c1 r1 c2 r2)
  (let loop ([c c1] [out '()])
    (if (> c c2)
        out
        (loop (+ c 1) (append out (__collect t c (max r1 1) r2 #t))))))
(define (__column-named t name opts)
  (if (not (string? name)) (error! "COL: the first argument is the name of a column, in quotes") #t)
  (if (not (__header? t)) (error! "COL: this table has no header row to find a column by") #t)
  (__opt-check opts '(#:begin #:end) "COL")
  (let* ([want (__norm name)]
         [c (let loop ([hs (car (cdr t))] [i 0])
              (cond [(null? hs) #f]
                    [(equal? (__norm (car hs)) want) i]
                    [else (loop (cdr hs) (+ i 1))]))])
    (if c
        (__collect t c (__opt opts #:begin (__first-row t)) (__opt opts #:end #f) #f)
        (error! (string-append "COL: there is no column named " name)))))
(define (__nums xs)
  (cond [(null? xs) '()]
        [(list? (car xs)) (append (__nums (car xs)) (__nums (cdr xs)))]
        [(number? (car xs)) (cons (car xs) (__nums (cdr xs)))]
        [else (error! "expected numbers, or lists of numbers")]))
(define (SUM . xs) (apply + (__nums xs)))
(define (COUNT . xs) (length (__nums xs)))
(define (AVG . xs)
  (let ([n (__nums xs)])
    (if (null? n) (error! "AVG: there are no numbers to average") (/ (apply + n) (* 1.0 (length n))))))
(define (MIN . xs)
  (let ([n (__nums xs)]) (if (null? n) (error! "MIN: there are no numbers") (apply min n))))
(define (MAX . xs)
  (let ([n (__nums xs)]) (if (null? n) (error! "MAX: there are no numbers") (apply max n))))
(define (__show-answer v)
  (cond [(string? v) v]
        [(number? v) (if (integer? v) v (* 1.0 v))]
        [(boolean? v) (if v "true" "false")]
        [else (error! "a formula gives a number or text")]))
(define (__markup-fn name params inline defaults f)
  (if (boolean? inline) (__def-markup-tag name inline) #f)
  (lambda args (apply f (cons (car args) (__markup-args name params defaults (cdr args))))))
(define (__markup-call f) (lambda args (apply f (cons '() args))))
(define (__markup-error name text) (error! (string-append (symbol->string name) ": " text)))
(define (__markup-given name params args given)
  (cond [(null? args) given]
        [(__keyword? (car args))
         (let ([p (string->symbol (__key-name (car args)))])
           (cond [(not (member p params)) (__markup-error name (string-append "it has no :" (symbol->string p)))]
                 [(assoc p given) (__markup-error name (string-append ":" (symbol->string p) " is given twice"))]
                 [(null? (cdr args)) (__markup-error name (string-append ":" (symbol->string p) " needs a value"))]
                 [else (__markup-given name params (cddr args) (cons (cons p (list (cadr args))) given))]))]
        [else
         (let ([free (filter (lambda (p) (not (assoc p given))) params)])
           (if (null? free)
               (__markup-error name "it was given too much")
               (__markup-given name params (cdr args) (cons (cons (car free) (list (car args))) given))))]))
(define (__markup-args name params defaults args)
  (let ([given (__markup-given name params args '())])
    (map (lambda (p default)
           (let ([g (assoc p given)])
             (cond [g (cadr g)]
                   [default (default)]
                   [else (__markup-error name (string-append "it needs :" (symbol->string p)))])))
         params defaults)))
(define-syntax def-xml
  (syntax-rules ()
    ((_ name . opts) (define name (__def-xml 'name (list . opts))))))
(define-syntax def-css
  (syntax-rules ()
    ((_ name . opts) (define name (__def-css 'name (list . opts))))))
(define-syntax def-tool
  (syntax-rules ()
    ((_ name . opts) (define name (__def-tool 'name (list . opts))))))
(define-syntax def
  (syntax-rules ()
    ((_ (n . a) b ...) (define (n . a) b ...))
    ((_ n v) (define n v))))

;; Chromium CDP browser functions (composable with def-tool for optional LLM use)
(define (__chromium-maybe-tab! rest)
  (let ([t (member #:tab rest)])
    (when t
      (let ([idx (cadr t)])
        (if (and (integer? idx) (>= idx 1))
            (__chromium-select-tab-index idx)
            (error! "chromium: :tab must be a 1-based integer (1, 2, 3, ...)"))))))

(define (chromium:read-site . rest)
  (__chromium-maybe-tab! rest)
  (let* ([m (member #:mode rest)]
         [mode (if m (let ([v (cadr m)]) (if (symbol? v) (symbol->string v) (if (string? v) v "article"))) "article")])
    (__chromium-read-site mode)))

(define (chromium:ast . rest)
  (__chromium-maybe-tab! rest)
  (let* ([m (member #:mode rest)]
         [mode (if m (let ([v (cadr m)]) (if (symbol? v) (symbol->string v) (if (string? v) v "article"))) "article")])
    (__chromium-ast mode)))

(define (chromium:links . rest)
  (__chromium-maybe-tab! rest)
  (let* ([s (member #:selector rest)]
         [f (member #:filter rest)]
         [sel (if s (cadr s) "")]
         [flt (if f (cadr f) "")])
    (__chromium-links sel flt)))

;; XML / HTML S-expression AST: '(div :class "body" :id "p1" (p "hello") ...)
(define (html->sexpr src . rest)
  (let* ([l (member #:links rest)]
         [im (member #:images rest)]
         [js (member #:javascript rest)]
         [links (if l (and (cadr l) #t) #t)]
         [images (if im (and (cadr im) #t) #t)]
         [javascript (if js (and (cadr js) #t) #f)])
    (if (list? src)
        (map (lambda (s) (__html->sexpr s links images javascript)) src)
        (__html->sexpr src links images javascript))))

(define (xml:element? v)
  (and (pair? v) (symbol? (car v))))

(define (xml:element-tag el)
  (if (xml:element? el) (car el) #f))

(define (__xml-kw? v)
  (and (symbol? v) (starts-with? (symbol->string v) "#:")))

(define (xml:element-attrs el)
  (if (not (xml:element? el))
      '()
      (let loop ([xs (cdr el)] [acc '()])
        (cond [(and (pair? xs) (pair? (cdr xs)) (__xml-kw? (car xs)))
               (loop (cddr xs) (cons (cadr xs) (cons (car xs) acc)))]
              [else (reverse acc)]))))

(define (xml:element-attr el key)
  (let ([hit (member key (xml:element-attrs el))])
    (if (and hit (pair? (cdr hit))) (cadr hit) #f)))

(define (xml:element-children el)
  (if (not (xml:element? el))
      '()
      (let loop ([xs (cdr el)])
        (cond [(and (pair? xs) (pair? (cdr xs)) (__xml-kw? (car xs))) (loop (cddr xs))]
              [else xs]))))

(define (xml:element-text el)
  (cond [(string? el) el]
        [(xml:element? el) (apply string-append (map xml:element-text (xml:element-children el)))]
        [(list? el) (apply string-append (map xml:element-text el))]
        [else ""]))

(define (xml:element-classes el)
  (let ([c (xml:element-attr el #:class)])
    (if (and (string? c) (not (equal? (trim c) "")))
        (filter (lambda (s) (not (equal? s ""))) (split-whitespace c))
        '())))

(define (xml:element-has-class? el cls)
  (and (member cls (xml:element-classes el)) #t))

(define (__take-n xs n)
  (cond [(or (null? xs) (<= n 0)) '()]
        [else (cons (car xs) (__take-n (cdr xs) (- n 1)))]))

(define (__html-inner-text raw)
  (trim (xml:element-text (html->sexpr raw))))

(define (chromium:select-element selector . rest)
  (__chromium-maybe-tab! rest)
  (let* ([a (member #:all rest)]
         [as-opt (member #:as rest)]
         [as-val (if as-opt (cadr as-opt) 'html)]
         [all (if a (and (cadr a) #t) #f)]
         [as-sexpr (or (equal? as-val 'sexpr) (equal? as-val 'ast))]
         [as-text (equal? as-val 'text)]
         [raw (__chromium-select-element selector all)])
    (cond [as-sexpr (if all (map html->sexpr raw) (html->sexpr raw))]
          [as-text (if all
                       (filter (lambda (s) (not (equal? s ""))) (map __html-inner-text raw))
                       (__html-inner-text raw))]
          [else raw])))

(define (chromium:select-elements selector . rest)
  (__chromium-maybe-tab! rest)
  (let* ([w (member #:where rest)]
         [l (member #:limit rest)]
         [as-opt (member #:as rest)]
         [as-val (if as-opt (cadr as-opt) 'html)]
         [pred (if w (cadr w) #f)]
         [lim (if l
                  (let ([v (cadr l)])
                    (if (and (integer? v) (>= v 0)) v (error! "chromium:select-elements: :limit must be a non-negative integer")))
                  -1)]
         [as-sexpr (or (equal? as-val 'sexpr) (equal? as-val 'ast))]
         [as-text (equal? as-val 'text)]
         ;; Fetch all matches when filtering (:where or :as 'text dropping empties) so :limit applies AFTER filtering.
         [fetch-lim (if (or pred as-text) -1 lim)]
         [raw (__chromium-select-elements selector fetch-lim)]
         [items (cond [as-sexpr (map html->sexpr raw)]
                      [as-text (filter (lambda (s) (not (equal? s ""))) (map __html-inner-text raw))]
                      [else raw])]
         [filtered (if pred (filter pred items) items)])
    (if (>= lim 0) (__take-n filtered lim) filtered)))

(define (chromium:image-list . rest)
  (__chromium-maybe-tab! rest)
  (__chromium-image-list))

(define (chromium:select-image name . rest)
  (__chromium-maybe-tab! rest)
  (__chromium-select-image name))

(define (chromium:screenshot . rest)
  (__chromium-maybe-tab! rest)
  (let* ([s (member #:selector rest)]
         [f (member #:full rest)]
         [mw (member #:max-width rest)]
         [mh (member #:max-height rest)]
         [sel (if s (cadr s) "")]
         [full (if f (and (cadr f) #t) #f)]
         [max-w (if mw (cadr mw) -1)]
         [max-h (if mh (cadr mh) -1)])
    (__chromium-screenshot sel full max-w max-h)))

(define (chromium:status)
  (__chromium-status))

(define (chromium:tabs)
  (__chromium-tabs))

(define (chromium:tab-list)
  (__chromium-tab-list))

(define (__chromium-motion-plist params)
  ;; Accept either a plist directly OR a note (or note title string) whose fields hold motion parameters.
  (let ([n (cond [(__note? params) params]
                 [(string? params) (note-get params)]
                 [else #f])])
    (if n
        (let* ([f (lambda (k) (note-field n k))]
               [out '()]
               [add (lambda (k v) (when v (set! out (append out (list k v)))))])
          (add #:interpolation (f #:interpolation))
          (add #:duration-ms (f #:duration-ms))
          (add #:steps (f #:steps))
          (add #:random-noise (f #:random-noise))
          (add #:noise-px (f #:noise-px))
          (add #:arc-px (f #:arc-px))
          (add #:dwell-ms (f #:dwell-ms))
          out)
        params)))

(define-syntax chromium:with-mouse-motion
  (syntax-rules ()
    ((_ params body ...)
     (dynamic-wind
       (lambda () (__chromium-push-motion (__chromium-motion-plist params)))
       (lambda () body ...)
       (lambda () (__chromium-pop-motion))))))

(define (chromium:click-link! target . rest)
  (__chromium-maybe-tab! rest)
  (let* ([sel-opt (member #:selector rest)]
         [href (cond [(and (list? target) (member #:href target)) (cadr (member #:href target))]
                     [(and (string? target) (or (starts-with? target "http://") (starts-with? target "https://") (starts-with? target "/"))) target]
                     [else ""])]
         [text (cond [(and (list? target) (member #:text target)) (cadr (member #:text target))]
                     [(and (string? target) (equal? href "") (not (starts-with? target ".")) (not (starts-with? target "#"))) target]
                     [else ""])]
         [sel (cond [sel-opt (cadr sel-opt)]
                    [(and (string? target) (equal? href "") (equal? text "")) target]
                    [else ""])])
    (__chromium-click-link href text sel)))

(define (chromium:scroll-window! . rest)
  (__chromium-maybe-tab! rest)
  (let* ([x-opt (member #:x rest)]
         [y-opt (member #:y rest)]
         [dx (if x-opt (cadr x-opt) 0)]
         [dy (if y-opt (cadr y-opt) 0)])
    (__chromium-scroll-window dx dy)))

(define chromium:scroll chromium:scroll-window!)

(define (__model-coerce-text x)
  (cond [(string? x) x]
        [(and (list? x) (not (null? x)) (string? (car x)))
         (let ([c (note-content x)]) (if (string? c) c ""))]
        [(not x) ""]
        [else (to-string x)]))

(define-syntax model:with-state
  (syntax-rules ()
    [(_ state body ...)
     (let ([s (__model-coerce-text state)])
       (dynamic-wind
         (lambda () (__model-push-state s))
         (lambda () body ...)
         (lambda () (__model-pop-state))))]))

(define (model:believes statement . rest)
  (let* ([state-opt (member #:state rest)]
         [state (if state-opt (__model-coerce-text (cadr state-opt)) (__model-current-state))]
         [given-opt (or (member #:given rest) (member #:choices rest))]
         [given (if given-opt (cadr given-opt) #f)]
         [ind-opt (member #:independent rest)]
         [independent (if ind-opt (if (cadr ind-opt) #t #f) #f)]
         [ord-opt (member #:ordered rest)]
         [ordered (if ord-opt (if (cadr ord-opt) #t #f) #f)]
         [score-opt (member #:score rest)]
         [score (if score-opt (cadr score-opt) #f)]
         [temp-opt (member #:temperature rest)]
         [temp (if temp-opt (cadr temp-opt) #f)]
         [settings (note "Settings")]
         [m-path (if (and (list? settings) (not (null? settings)))
                     (or (note-field settings "decision-model") "")
                     "")]
         [m-ngl (if (and (list? settings) (not (null? settings)))
                    (or (note-field settings "decision-gpu-layers") 999)
                    999)])
    (__model-believes m-path m-ngl state statement given (list independent ordered score temp))))

(define (__model-field title field)
  (let ([v (note:read title field)]) (if v (to-string v) "")))

(define (__model-path title)
  (let ([p (__model-field title "path")])
    (if (equal? p "") (error! "there is no model note titled" title) p)))

(define (model:status title) (__model-status (__model-path title)))
(define (model:loaded? title) (if (member (model:status title) '("loaded" "busy")) #t #f))
(define (model:load! title) (__model-load! (__model-path title) (__model-field title "unload-after")))
(define (model:unload! title) (__model-unload! (__model-path title)))

(define (model:relevant? content . rest)
  (let* ([topics-opt (or (member #:topics rest) (member #:given rest))]
         [topics (if topics-opt (cadr topics-opt) (error! "model:relevant?: :topics is required"))]
         [score-opt (member #:score rest)]
         [score (if score-opt (cadr score-opt) 0.55)]
         [temp-opt (member #:temperature rest)]
         [temp (if temp-opt (cadr temp-opt) #f)])
    (model:believes
      "Is the passage relevant to this topic?"
      #:state content
      #:given topics
      #:independent #t
      #:score score
      #:temperature temp)))

(define (series name data . opts)
  (cons '__chart-series (cons name (cons data opts))))

(define (axis name . opts)
  (cons '__chart-axis (cons name opts)))

(define (slice name value . opts)
  (cons '__chart-slice (cons name (cons value opts))))

(define (chart . args)
  (__chart-build args))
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

/// A parameter given to the note in scope (see `with_params`), or `#f`.
fn param(name: String) -> SteelVal {
    let given = CURRENT.with(|c| c.borrow().clone()).and_then(|tx| {
        let (reply, answer) = channel();
        tx.send(Msg::Param(name, reply)).ok()?;
        answer.recv().ok().flatten()
    });
    given.map_or(SteelVal::BoolV(false), |v| SteelVal::StringV(v.into()))
}

/// Read a `select` call's keywords and boolean clauses into a query.
fn parse_query(args: &[SteelVal]) -> Result<Query, String> {
    const KEYWORDS: &str = ":tag :title :starts-with :ends-with :search :type :untagged :system :not-system :all :field :above :below :has :linked-to :linked-from :where :sort :desc :limit";
    let keyword = |v: &SteelVal| match v {
        SteelVal::SymbolV(s) => s.strip_prefix("#:").map(str::to_string),
        _ => None,
    };
    let name = |v: Option<&SteelVal>, who: &str| -> Result<String, String> {
        match v {
            Some(SteelVal::StringV(s)) => Ok(s.to_string()),
            Some(SteelVal::SymbolV(s)) => Ok(s.strip_prefix("#:").unwrap_or(s.as_str()).to_string()),
            Some(_) => Err(format!("note-query: {who} needs a field name, like :dose or \"dose\"")),
            None => Err(format!("note-query: {who} needs a field name")),
        }
    };
    let text = |v: Option<&SteelVal>, who: &str| -> Result<String, String> {
        match v {
            Some(SteelVal::StringV(s)) => Ok(s.to_string()),
            Some(SteelVal::SymbolV(s)) if !s.starts_with("#:") => Ok(s.to_string()),
            Some(other) => Err(format!("note-query: {who} needs text, not {other}")),
            None => Err(format!("note-query: {who} needs a value")),
        }
    };
    let number = |v: Option<&SteelVal>, who: &str| -> Result<f64, String> {
        match v {
            Some(SteelVal::IntV(i)) => Ok(*i as f64),
            Some(SteelVal::NumV(n)) => Ok(*n),
            _ => Err(format!("note-query: {who} needs a number")),
        }
    };

    enum Step {
        Cond(Cond),
        Sort(Sort),
        Desc(bool),
        Limit(usize),
        IncludeAll,
    }

    fn parse_step(
        key: &str,
        a: Option<&SteelVal>,
        b: Option<&SteelVal>,
        keyword: &dyn Fn(&SteelVal) -> Option<String>,
        name: &dyn Fn(Option<&SteelVal>, &str) -> Result<String, String>,
        text: &dyn Fn(Option<&SteelVal>, &str) -> Result<String, String>,
        number: &dyn Fn(Option<&SteelVal>, &str) -> Result<f64, String>,
        allow_query_opts: bool,
    ) -> Result<(Step, usize), String> {
        let cond = match key {
            "tag" => Cond::Tag(text(a, ":tag")?),
            "title" => Cond::Title(text(a, ":title")?),
            "starts-with" => Cond::StartsWith(text(a, ":starts-with")?),
            "ends-with" => Cond::EndsWith(text(a, ":ends-with")?),
            "search" => Cond::Search(text(a, ":search")?),
            "linked-to" => Cond::LinkedTo(text(a, ":linked-to")?),
            "linked-from" => Cond::LinkedFrom(text(a, ":linked-from")?),
            "has" => Cond::Has(name(a, ":has")?),
            "type" => Cond::Type(crate::content_type::by_name(&text(a, ":type")?).map_err(|e| format!("note-query: {e}"))?),
            // takes no value, so it uses one slot (except :system "role" shorthand)
            "untagged" => return Ok((Step::Cond(Cond::Untagged), 1)),
            "system" => {
                if let Some(SteelVal::StringV(role)) = a {
                    return Ok((
                        Step::Cond(Cond::And(vec![
                            Cond::System(true),
                            Cond::Field("coqui:system".into(), Operand::Text(role.to_string())),
                        ])),
                        2,
                    ));
                }
                return Ok((Step::Cond(Cond::System(true)), 1));
            }
            "not-system" => return Ok((Step::Cond(Cond::System(false)), 1)),
            "all" if allow_query_opts => return Ok((Step::IncludeAll, 1)),
            "where" => {
                let Some(v) = a else {
                    return Err("note-query: :where needs a condition".into());
                };
                return Ok((Step::Cond(parse_cond(v, keyword, name, text, number)?), 2));
            }
            "above" => return Ok((Step::Cond(Cond::Above(name(a, ":above")?, number(b, ":above")?)), 3)),
            "below" => return Ok((Step::Cond(Cond::Below(name(a, ":below")?, number(b, ":below")?)), 3)),
            "during" => {
                let f = name(a, ":during")?;
                let raw = text(b, ":during")?;
                let crate::note::FieldValue::Time { start, end, .. } = crate::note::infer(&raw) else {
                    return Err(format!("note-query: :during needs a date or time like \"2027-01-17\", not \"{raw}\""));
                };
                return Ok((Step::Cond(Cond::TimeIntersects { field: f, start, end }), 3));
            }
            "field" => {
                let value = match b {
                    Some(SteelVal::StringV(s)) => Operand::Text(s.to_string()),
                    Some(SteelVal::IntV(n)) => Operand::Number(*n as f64),
                    Some(SteelVal::NumV(n)) => Operand::Number(*n),
                    Some(SteelVal::BoolV(v)) => Operand::Bool(*v),
                    _ => return Err("note-query: :field needs a name and a value: text, a number or true/false".into()),
                };
                return Ok((Step::Cond(Cond::Field(name(a, ":field")?, value)), 3));
            }
            "sort" if allow_query_opts => {
                let by = match a {
                    Some(SteelVal::StringV(s)) => Some(s.to_string()),
                    Some(v) => keyword(v),
                    None => None,
                };
                let s = match by.as_deref() {
                    Some("title") => Sort::Title,
                    Some("modified") => Sort::Modified,
                    Some("created") => Sort::Created,
                    _ => return Err("note-query: :sort must be :title, :modified or :created".into()),
                };
                return Ok((Step::Sort(s), 2));
            }
            "desc" if allow_query_opts => {
                return match a {
                    Some(SteelVal::BoolV(v)) => Ok((Step::Desc(*v), 2)),
                    _ => Err("note-query: :desc needs #t or #f".into()),
                };
            }
            "limit" if allow_query_opts => {
                return match a {
                    Some(SteelVal::IntV(n)) if *n >= 0 => Ok((Step::Limit((*n as usize).min(MAX_LIMIT)), 2)),
                    _ => Err(format!("note-query: :limit needs a count (at most {MAX_LIMIT}; the default is {DEFAULT_LIMIT})")),
                };
            }
            other => return Err(format!("note-query: no keyword :{other}; use {KEYWORDS}")),
        };
        Ok((Step::Cond(cond), 2))
    }

    fn parse_cond(
        v: &SteelVal,
        keyword: &dyn Fn(&SteelVal) -> Option<String>,
        name: &dyn Fn(Option<&SteelVal>, &str) -> Result<String, String>,
        text: &dyn Fn(Option<&SteelVal>, &str) -> Result<String, String>,
        number: &dyn Fn(Option<&SteelVal>, &str) -> Result<f64, String>,
    ) -> Result<Cond, String> {
        let SteelVal::ListV(items) = v else {
            return Err(format!("note-query: expected a condition list like '(:tag \"x\") or '(or ...), not {v}"));
        };
        if items.is_empty() {
            return Err("note-query: condition list cannot be empty".into());
        }
        if let Some(SteelVal::SymbolV(sym)) = items.first() {
            match sym.as_str() {
                "and" => {
                    let mut out = Vec::with_capacity(items.len() - 1);
                    for item in items.iter().skip(1) {
                        out.push(parse_cond(item, keyword, name, text, number)?);
                    }
                    return Ok(Cond::And(out));
                }
                "or" => {
                    let mut out = Vec::with_capacity(items.len() - 1);
                    for item in items.iter().skip(1) {
                        out.push(parse_cond(item, keyword, name, text, number)?);
                    }
                    return Ok(Cond::Or(out));
                }
                "not" => {
                    if items.len() != 2 {
                        return Err("note-query: not expects 1 condition".into());
                    }
                    return Ok(Cond::Not(Box::new(parse_cond(&items[1], keyword, name, text, number)?)));
                }
                "during" => {
                    // (during (scheduled "2027-01-17"))
                    let Some(SteelVal::ListV(pair)) = items.get(1) else {
                        return Err("note-query: during expects (field \"date\"), e.g. (during (scheduled \"2027-01-17\"))".into());
                    };
                    if pair.len() != 2 {
                        return Err("note-query: during expects (field \"date\")".into());
                    }
                    let f = name(pair.first(), "during")?;
                    let raw = text(pair.get(1), "during")?;
                    let crate::note::FieldValue::Time { start, end, .. } = crate::note::infer(&raw) else {
                        return Err(format!("note-query: during needs a date or time like \"2027-01-17\", not \"{raw}\""));
                    };
                    return Ok(Cond::TimeIntersects { field: f, start, end });
                }
                "tag" | "title" | "starts-with" | "ends-with" | "search" | "type" | "untagged" | "system" | "not-system" | "linked-to" | "linked-from" | "has" | "above" | "below" | "field" => {
                    let (Step::Cond(c), _) = parse_step(sym.as_str(), items.get(1), items.get(2), keyword, name, text, number, false)? else {
                        unreachable!();
                    };
                    return Ok(c);
                }
                _ => {}
            }
        }
        let mut conds = Vec::new();
        let mut i = 0;
        while i < items.len() {
            if matches!(items[i], SteelVal::ListV(_)) {
                conds.push(parse_cond(&items[i], keyword, name, text, number)?);
                i += 1;
                continue;
            }
            let Some(key) = keyword(&items[i]) else {
                return Err(format!("note-query: expected a keyword or condition list, not {}", items[i]));
            };
            let (Step::Cond(c), step) = parse_step(&key, items.get(i + 1), items.get(i + 2), keyword, name, text, number, false)? else {
                unreachable!();
            };
            conds.push(c);
            i += step;
        }
        Ok(if conds.len() == 1 { conds.pop().unwrap() } else { Cond::And(conds) })
    }

    fn mentions_system(c: &Cond) -> bool {
        match c {
            Cond::System(_) => true,
            Cond::Field(f, _) | Cond::Has(f) if f == "coqui:system" => true,
            Cond::And(v) | Cond::Or(v) => v.iter().any(mentions_system),
            Cond::Not(inner) => mentions_system(inner),
            _ => false,
        }
    }

    let mut q = Query::default();
    let mut include_all = false;
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i], SteelVal::ListV(_)) {
            q.conds.push(parse_cond(&args[i], &keyword, &name, &text, &number)?);
            i += 1;
            continue;
        }
        let Some(key) = keyword(&args[i]) else {
            return Err(format!("note-query: expected a keyword like :tag, not {}; use {KEYWORDS}", args[i]));
        };
        let (step_val, advance) = parse_step(&key, args.get(i + 1), args.get(i + 2), &keyword, &name, &text, &number, true)?;
        match step_val {
            Step::Cond(c) => q.conds.push(c),
            Step::Sort(s) => q.sort = Some(s),
            Step::Desc(d) => q.desc = d,
            Step::Limit(l) => q.limit = Some(l),
            Step::IncludeAll => include_all = true,
        }
        i += advance;
    }
    if !include_all && !q.conds.iter().any(mentions_system) {
        q.conds.push(Cond::System(false));
    }
    Ok(q)
}

/// `(__select source args)`: the notes a query finds, each as the list `__build` reads.
/// `source` is `#f`, or the ids of the notes to select from.
fn note_query(source: SteelVal, args: Vec<SteelVal>) -> steel::rvals::Result<Vec<SteelVal>> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let mut q = parse_query(&args).map_err(fail)?;
    if let SteelVal::ListV(ids) = &source {
        let mut from = Vec::new();
        for id in ids.iter() {
            match id {
                SteelVal::StringV(s) => from.push(s.to_string()),
                other => return Err(fail(format!("note-query: the source must be a list of notes, not {other}"))),
            }
        }
        q.from = Some(from);
    }
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return Ok(vec![]) };
    let (reply, answer) = channel();
    tx.send(Msg::Select(q, reply)).map_err(|_| fail("note-query: the vault is not available".into()))?;
    let notes = answer.recv().map_err(|_| fail("note-query: the vault did not answer".into()))?.map_err(|e| fail(format!("note-query: {e}")))?;
    Ok(notes.into_iter().map(|n| to_steel(Some(n)).into_steelval().expect("a list is a value")).collect())
}

thread_local! {
    /// Where the script now running on this thread sends its requests.
    static CURRENT: std::cell::RefCell<Option<Sender<Msg>>> = const { std::cell::RefCell::new(None) };
    /// Whether the script now running on this thread may act (see `may_act`). Off unless the job running turned it on.
    static ACTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What the note being read on this thread was given by `{{Note|name=value}}`.
    static PARAMS: std::cell::RefCell<Params> = const { std::cell::RefCell::new(Vec::new()) };
}

pub type Params = Vec<(String, String)>;

/// Do `read` with `params` given to the note it reads. They are that note's alone: what it transcludes in turn has only
/// what it gives it.
pub fn with_params<T>(params: Params, read: impl FnOnce() -> T) -> T {
    struct Back(Option<Params>);
    impl Drop for Back {
        fn drop(&mut self) {
            let before = self.0.take().unwrap_or_default();
            PARAMS.with(|p| *p.borrow_mut() = before);
        }
    }
    let _back = Back(Some(PARAMS.with(|p| p.replace(params))));
    read()
}

/// What a script that may not act is told, after the name of what it called.
pub const MAY_NOT_ACT: &str = "a page being drawn cannot do this, nor can a prelude, a sidebar list or a thumbnail";

/// Asked by every function that acts at once on something outside the script: the browser, or the vault. A script that is
/// run to show something is run again whenever it is drawn, so it would act each time. Only what a person (or a tool call)
/// asked to run once may act: a REPL's input, a call in a chat, a tool.
fn may_act(name: &str) -> steel::rvals::Result<()> {
    if !ACTS.with(|a| a.get()) {
        return Err(chromium_err(format!("{name}: {MAY_NOT_ACT}; run it in a REPL")));
    }
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Acted);
    }
    Ok(())
}

/// Lets scripts act while it is held, if `on`; they may not once it is dropped.
struct Acting;
impl Acting {
    fn new(on: bool) -> Self {
        ACTS.with(|a| a.set(on));
        Acting
    }
}
impl Drop for Acting {
    fn drop(&mut self) {
        ACTS.with(|a| a.set(false));
    }
}

/// What a worker is asked to do. A worker holds one script's engine at a time, so its
/// jobs arrive in order.
enum Job {
    Begin { global_sources: Vec<String>, reply: Sender<Msg> },
    Eval { source: String, acts: bool, reply: Sender<Msg> },
    /// Run a component's note: its value as `{"notes": [ids]}` when it is a list of notes, else `{"text": ...}` or a page.
    EvalComponent { source: String, reply: Sender<Msg> },
    /// As `Eval`, but the result is the value Steel holds, written as Steel writes it: no page, no unquoting.
    Inspect { setup: String, source: String, acts: bool, reply: Sender<Msg> },
    /// Call the function a tag was defined with: the body as nodes, then the attributes as keywords.
    Expand { func: String, attrs: Vec<(String, String)>, children: Vec<Node>, reply: Sender<Msg> },
    End,
}

/// What only a REPL note's engine has: the writes, which are applied once the input has run.
const PROMPT_PRELUDE: &str = r##"
(define (__target n)
  (cond [(string? n) (list "title" n)]
        [(__note? n) (list "id" (__note-id n))]
        [else (error! "coqui:write: :note is a title in quotes, or a note, like *self* or (note \"Title\")")]))
(define (coqui:write-field content f #:note [n *self*])
  (let ([name (__field-name f)])
    (cond [(equal? name "content") (__edit "write" (__target n) "" content)]
          [(equal? name "title")
           (error! "coqui:write-field: a title is changed by renaming the note, which rewrites links in other notes; that is not a prompt write yet")]
          [else (__edit "write-field" (__target n) name content)])))
(define (coqui:write content #:note [n *self*]) (coqui:write-field content "content" #:note n))
(define (coqui:rename-field from to #:note [n *self*])
  (__edit "rename-field" (__target n) (__field-name from) (__field-name to)))
(define (coqui:append content #:note [n *self*]) (__edit "append" (__target n) "" content))
(define (coqui:make-note content . opts) (__make-note content opts))
;; (def-thumbnail note :show 'hover :locations '(chat editor) (lambda (title . rest) ...)): the note @:/thumbnail/note
(define-syntax def-thumbnail
  (syntax-rules ()
    ((_ name . rest) (__def-thumbnail 'name 'rest))))
(define (__opt x) (if x (if (string? x) x (number->string x)) ""))
(define (chat prompt #:note [n #f] #:new-note [nn #f] #:max-tokens [mt #f] #:context-window [cw #f] #:system-prompt [sp #f] #:model [m #f] #:thinking [th 'unset])
  (list 'chat-handle
        (__chat prompt (list (if n (if (string? n) n (note-title n)) "")
                             (if (string? nn) nn "")
                             (if nn "1" "")
                             (__opt mt) (__opt cw) (__opt sp) (__opt m)
                             (cond [(eq? th #f) "off"] [(eq? th #t) "on"] [else ""])))))
(define (__chat-id h)
  (if (and (list? h) (= (length h) 2) (eq? (list-ref h 0) 'chat-handle))
      (list-ref h 1)
      (error! "not a chat: (chat \"...\") gives one")))
(define (get h)
  (let* ([r (__chat_get (__chat-id h))] [kind (list-ref r 0)])
    (cond [(equal? kind "answer") (list-ref r 1)]
          [(equal? kind "thinking") 'model-thinking]
          [(equal? kind "responding") 'model-responding]
          [(equal? kind "queued") 'model-queued]
          [(equal? kind "not-found") 'model-not-found]
          [(equal? kind "cancelled") 'model-cancelled]
          [(equal? kind "unknown") (error! "no such chat: a chat starts when the input that asked for it has finished, so ask in the next input")]
          [else 'model-error])))
(define (why h) (__chat_why (__chat-id h)))
(define why? why)
(define (cancel h) (__chat_cancel (__chat-id h)))
(define (thinking? h) (eq? (get h) 'model-thinking))
(define (responding? h) (eq? (get h) 'model-responding))
"##;

/// What a REPL asked of `(chat ...)`. The chat is made and started once the input has run.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatCall {
    /// The handle `(chat ...)` gave back.
    pub handle: String,
    pub prompt: String,
    /// An existing chat note to ask in, by title.
    pub note: Option<String>,
    /// `:new-note`: start another chat, and not the one this REPL already has.
    pub new_chat: bool,
    /// `:thinking`: whether the model thinks for this one turn (`None`: as the chat note says).
    pub thinking: Option<bool>,
    /// The title of that new chat note, if `:new-note` gave one.
    pub title: Option<String>,
    pub overrides: crate::llm::ChatOverrides,
}

/// `(__chat prompt opts)`: `opts` is the note, the title of a new chat, whether it is new (`"1"`), `max-tokens`,
/// `context-window`, the system prompt and the model, then `on` or `off` for thinking, as text, an empty one for each that
/// was left out. Asks for the chat and gives its handle.
fn chat_request(prompt: String, opts: Vec<String>) -> steel::rvals::Result<String> {
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, m);
    let opt = |i: usize| opts.get(i).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let number = |i: usize, name: &str| -> steel::rvals::Result<Option<u32>> {
        match opt(i) {
            None => Ok(None),
            Some(t) => t.parse::<u32>().ok().filter(|n| *n > 0).map(Some).ok_or_else(|| fail(format!("chat: {name} needs a whole number above 0, not {t}"))),
        }
    };
    if prompt.trim().is_empty() {
        return Err(fail("chat: the prompt is empty".into()));
    }
    let overrides = crate::llm::ChatOverrides { max_tokens: number(3, ":max-tokens")?, context_window: number(4, ":context-window")?, system_prompt: opt(5), model: opt(6) };
    let (note, title, new_chat) = (opt(0), opt(1), opt(2).is_some());
    let thinking = match opt(7).as_deref() {
        None => None,
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some(other) => return Err(fail(format!("chat: :thinking is #t or #f, not {other}"))),
    };
    if note.is_some() && (new_chat || !overrides.is_empty()) {
        return Err(fail("chat: with :note the chat is the one that exists, so :new-note and the settings belong to its note, not to this call".into()));
    }
    let handle = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Chat(ChatCall { handle: handle.clone(), prompt, note, new_chat, thinking, title, overrides }));
    }
    Ok(handle)
}

/// A field's value as the text a field is saved from: a string is text, and one that reads as a number or a boolean is quoted so
/// that it stays text; a number or a boolean keeps its type.
fn field_text(value: &SteelVal) -> String {
    use crate::note::{infer, FieldValue};
    let t = match value {
        SteelVal::StringV(s) => s.to_string(),
        SteelVal::BoolV(b) => b.to_string(),
        other => other.to_string(),
    };
    if matches!(value, SteelVal::StringV(_)) && matches!(infer(&t), FieldValue::Number(_) | FieldValue::Boolean(_)) {
        return format!("\"{t}\"");
    }
    t
}

/// `(__make-note content opts)`: `opts` is what follows the text in `(coqui:make-note "text" :title "T" :tags '(a b) :type
/// "plain" :from "@:/template/x" :field value ...)`. `:title`, `:tags`, `:type` and `:from` are the call's own; any other
/// keyword is a field. Takes a free title for the note (the one asked for, or `Note`, `Note/1`, ...), asks for the note to
/// be made with the input's other writes, and gives the title.
fn make_note(content: String, opts: Vec<SteelVal>) -> steel::rvals::Result<String> {
    use crate::writes::{Edit, Request, Target};
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, m);
    let text_of = |v: &SteelVal, what: &str| -> steel::rvals::Result<String> {
        match v {
            SteelVal::StringV(s) => Ok(s.to_string()),
            other => Err(fail(format!("make-note: {what} is text in quotes, not {other}"))),
        }
    };
    let (mut title, mut content_type, mut from, mut tags, mut fields) = (None, None, None, Vec::new(), Vec::new());
    let mut i = 0;
    while i < opts.len() {
        let key = match &opts[i] {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").map(str::to_string),
            _ => None,
        }
        .ok_or_else(|| fail(format!("make-note: after the text, a keyword like :title or :tags, not {}", opts[i])))?;
        let value = opts.get(i + 1).ok_or_else(|| fail(format!("make-note: :{key} needs a value")))?;
        i += 2;
        match key.as_str() {
            "title" => title = Some(text_of(value, ":title")?),
            "type" => content_type = Some(text_of(value, ":type")?),
            "from" => from = Some(text_of(value, ":from")?),
            "tags" => {
                let items: Vec<SteelVal> = match value {
                    SteelVal::ListV(l) => l.iter().cloned().collect(),
                    other => vec![other.clone()],
                };
                for item in items {
                    tags.push(match &item {
                        SteelVal::StringV(s) => s.to_string(),
                        SteelVal::SymbolV(k) => k.strip_prefix("#:").unwrap_or(k.as_str()).to_string(),
                        other => return Err(fail(format!("make-note: a tag is a name, like :forest or \"forest\", not {other}"))),
                    });
                }
            }
            _ => fields.push((key, field_text(value))),
        }
    }
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return Err(fail("make-note: there is no vault to make a note in".into())) };
    let (reply, answer) = channel();
    tx.send(Msg::Claim(title, reply)).map_err(|_| fail("make-note: the script was stopped".into()))?;
    let title = answer.recv().map_err(|_| fail("make-note: the script was stopped".into()))?.map_err(|e| fail(format!("make-note: {e}")))?;
    let _ = tx.send(Msg::Edit(Request { target: Target::Title(title.clone()), edit: Edit::Create { content, content_type, from, tags, fields } }));
    Ok(title)
}

/// `(__def-thumbnail 'name '(:show hover :locations (chat editor) (lambda ...)))`: makes the note `@:/thumbnail/name`, the
/// thumbnail of calls of `name` (see thumbnail.rs), with the function as its text. A note of that title that is there
/// already is the thumbnail to edit, and is left as it is: what is given here never writes over it.
fn define_thumbnail(name: SteelVal, rest: SteelVal) -> steel::rvals::Result<String> {
    use crate::thumbnail::{KIND, KIND_FIELD, LOCATIONS_FIELD, NAME_FIELD, SHOW_FIELD, TITLE_PREFIX};
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, m);
    // a quoted value, as `'(chat editor)` is written inside what is quoted already, is the value
    let unquote = |v: &SteelVal| match v {
        SteelVal::ListV(l) if l.len() == 2 && matches!(l.iter().next(), Some(SteelVal::SymbolV(q)) if q.as_str() == "quote") => l.iter().nth(1).cloned().unwrap_or(SteelVal::Void),
        other => other.clone(),
    };
    let word = |v: &SteelVal| match v {
        SteelVal::StringV(s) => Some(s.to_string()),
        SteelVal::SymbolV(s) => Some(s.strip_prefix("#:").unwrap_or(s.as_str()).to_string()),
        _ => None,
    };
    let name = word(&name).ok_or_else(|| fail(format!("def-thumbnail: a name first, like note, not {name}")))?;
    let items: Vec<SteelVal> = match rest {
        SteelVal::ListV(l) => l.iter().cloned().collect(),
        other => vec![other],
    };
    let (mut show, mut places, mut body) = ("hover".to_string(), "chat".to_string(), None);
    let mut i = 0;
    while i < items.len() {
        let key = match &items[i] {
            SteelVal::SymbolV(k) if k.starts_with("#:") => k[2..].to_string(),
            other => {
                if i + 1 != items.len() {
                    return Err(fail(format!("def-thumbnail: the function comes last, after :show and :locations, not {other}")));
                }
                body = Some(other.to_string());
                break;
            }
        };
        let value = items.get(i + 1).map(unquote).ok_or_else(|| fail(format!("def-thumbnail: :{key} needs a value")))?;
        i += 2;
        match key.as_str() {
            "show" => show = word(&value).ok_or_else(|| fail(format!("def-thumbnail: :show is hover or inline, not {value}")))?,
            "locations" => {
                let list: Vec<SteelVal> = match &value {
                    SteelVal::ListV(l) => l.iter().cloned().collect(),
                    other => vec![other.clone()],
                };
                let words: Option<Vec<String>> = list.iter().map(word).collect();
                places = words.ok_or_else(|| fail(format!("def-thumbnail: :locations lists where it previews, like '(chat editor), not {value}")))?.join(" ");
            }
            other => return Err(fail(format!("def-thumbnail: :{other} is not one of its keywords: :show and :locations"))),
        }
    }
    if show != "hover" && show != "inline" {
        return Err(fail(format!("def-thumbnail: :show is hover or inline, not {show}")));
    }
    let body = body.ok_or_else(|| fail("def-thumbnail: the function comes last, as (lambda (title . rest) ...)".into()))?;
    let title = format!("{TITLE_PREFIX}{name}");
    if load_note_by_title(&title).is_some() {
        return Ok(format!("{title} is there already: edit that note to change the thumbnail"));
    }
    let text = |s: &str| SteelVal::StringV(s.into());
    let key = |k: &str| SteelVal::SymbolV(format!("#:{k}").into());
    make_note(
        format!("{body}\n"),
        vec![
            key("title"), text(&title),
            key("type"), text("scheme"),
            key(KIND_FIELD), text(KIND),
            key(NAME_FIELD), text(&name),
            key(SHOW_FIELD), text(&show),
            key(LOCATIONS_FIELD), text(&places),
        ],
    )
}

/// `(__edit kind target field value)`: queue a write. Text is written as it is, anything else as the prompt prints it; a
/// field's number or boolean keeps its type, and a string that reads as one is kept as text.
fn edit_request(kind: String, target: Vec<SteelVal>, field: String, value: SteelVal) -> steel::rvals::Result<SteelVal> {
    use crate::writes::{Edit, Request, Target};
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, m);
    let text = |v: &SteelVal| match v {
        SteelVal::StringV(s) => s.to_string(),
        SteelVal::BoolV(b) => b.to_string(),
        other => other.to_string(),
    };
    let word = |i: usize| target.get(i).map(text).unwrap_or_default();
    let target = match word(0).as_str() {
        "id" => Target::Id(word(1)),
        _ => Target::Title(word(1)),
    };
    let edit = match kind.as_str() {
        "write" => Edit::Write(text(&value)),
        "append" => Edit::Append(text(&value)),
        "write-field" => Edit::WriteField { field, value: field_text(&value) },
        "rename-field" => Edit::RenameField { from: field, to: text(&value) },
        other => return Err(fail(format!("unknown write: {other}"))),
    };
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Edit(Request { target, edit }));
    }
    Ok(SteelVal::Void)
}

/// How the value of an input shows in the prompt's log, and what goes in the scratch note. A page (a node, or a list of
/// them) is written as note text: the marks of a note where it has them (`(h1 "hi")` is `# hi`), HTML's tags where not;
/// one that has no spelling shows what is wrong with it and puts nothing in the note. A string is its text, not in quotes.
/// Text that goes in the note is written so that it reads back as text, whatever is in it. Anything else is as Steel writes it.
fn echo(v: &SteelVal) -> (String, String) {
    if let Some(node) = crate::html::as_node(v) {
        return match crate::markup::print(&node) {
            Ok(text) => (text.clone(), text),
            Err(why) => (format!("#<node: {why}>"), String::new()),
        };
    }
    let shown = match v {
        SteelVal::StringV(s) => s.to_string(),
        other => other.to_string(),
    };
    let note = if matches!(v, SteelVal::Void) { String::new() } else { prose(&shown) };
    (shown, note)
}

/// Text as paragraphs of a note, escaped: one paragraph for each run of lines, none for a blank text.
fn prose(text: &str) -> String {
    use crate::node::Node;
    let mut paragraphs = Vec::new();
    for chunk in text.split("\n\n").map(str::trim).filter(|c| !c.is_empty()) {
        match crate::markup::print(&Node::el("p", vec![Node::text(chunk)])) {
            Ok(written) => paragraphs.push(written),
            Err(_) => return String::new(),
        }
    }
    paragraphs.join("\n\n")
}

/// `(__edges id back)`: the titles a note links to, or is linked from.
fn edges_of(id: String, back: bool) -> Vec<String> {
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return vec![] };
    let (reply, answer) = channel();
    if tx.send(Msg::Edges(id, back, reply)).is_err() {
        return vec![];
    }
    answer.recv().unwrap_or_default()
}

/// Load a note by title through the active vault worker channel (for Scheme UI constructors).
pub(crate) fn load_note_by_title(title: &str) -> Option<NoteData> {
    let tx = CURRENT.with(|c| c.borrow().clone())?;
    let (reply, answer) = channel();
    if tx.send(Msg::Load(Some(title.to_string()), reply)).is_err() {
        return None;
    }
    answer.recv().ok().flatten()
}

/// The ID of the note currently in scope, if any.
pub(crate) fn current_note_id() -> Option<String> {
    let tx = CURRENT.with(|c| c.borrow().clone())?;
    let (reply, answer) = channel();
    tx.send(Msg::Load(None, reply)).ok()?;
    let note = answer.recv().ok().flatten()?;
    (!note.id.is_empty()).then_some(note.id)
}

/// The backlink titles of the note currently in scope, for `(backlinks ...)`.
pub(crate) fn current_backlinks() -> Vec<String> {
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return vec![] };
    let (reply, answer) = channel();
    if tx.send(Msg::Load(None, reply)).is_err() {
        return vec![];
    }
    let Some(note) = answer.recv().ok().flatten() else { return vec![] };
    if note.id.is_empty() {
        return vec![];
    }
    edges_of(note.id, true)
}

/// `(__visible-tags tags)`: of these tags, the ones whose note (if there is one) may be seen.
fn visible_tags(tags: Vec<String>) -> Vec<String> {
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return vec![] };
    let (reply, answer) = channel();
    if tx.send(Msg::VisibleTags(tags, reply)).is_err() {
        return vec![];
    }
    answer.recv().unwrap_or_default()
}

/// `(__age created)`: seconds from the time a note was made to now.
fn age_seconds(created: String) -> steel::rvals::Result<f64> {
    let made: jiff::Timestamp = created
        .parse()
        .map_err(|_| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, format!("coqui:note-age: `{created}` is not a time")))?;
    let now = jiff::Timestamp::now();
    Ok((now.as_millisecond() - made.as_millisecond()) as f64 / 1000.0)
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

/// The most items a list made by `repeat` or `cycle` may have: far more than a page shows, far less than a script
/// could use up the memory with before it is stopped.
const MAX_ITEMS: usize = 10_000;

/// A count: a whole number from 0 up to `MAX_ITEMS`, or why not.
fn count_of(who: &str, n: &SteelVal) -> steel::rvals::Result<usize> {
    use steel::rerrs::{ErrorKind, SteelErr};
    match n {
        SteelVal::IntV(n) if (0..=MAX_ITEMS as isize).contains(n) => Ok(*n as usize),
        other => Err(SteelErr::new(ErrorKind::Generic, format!("{who}: the count is a whole number from 0 to {MAX_ITEMS}, not {other}"))),
    }
}

fn items_of(who: &str, list: &SteelVal) -> steel::rvals::Result<Vec<SteelVal>> {
    use steel::rerrs::{ErrorKind, SteelErr};
    match list {
        SteelVal::ListV(items) => Ok(items.iter().cloned().collect()),
        other => Err(SteelErr::new(ErrorKind::Generic, format!("{who}: expected a list, not {other}"))),
    }
}

fn list_of(items: impl IntoIterator<Item = SteelVal>) -> SteelVal {
    SteelVal::ListV(items.into_iter().collect())
}

/// `(repeat x n)`: a list of `n` copies of `x`.
fn repeat(value: SteelVal, n: SteelVal) -> steel::rvals::Result<SteelVal> {
    Ok(list_of(std::iter::repeat_n(value, count_of("repeat", &n)?)))
}

/// `(cycle lst n)`: the first `n` items of `lst` going round and round. A list of nothing has nothing to go round.
fn cycle(list: SteelVal, n: SteelVal) -> steel::rvals::Result<SteelVal> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let items = items_of("cycle", &list)?;
    let n = count_of("cycle", &n)?;
    if items.is_empty() && n > 0 {
        return Err(SteelErr::new(ErrorKind::Generic, "cycle: there is nothing in the list to go round".into()));
    }
    Ok(list_of(items.into_iter().cycle().take(n)))
}

/// `(drop lst n)`: `lst` without its first `n` items; a list shorter than `n` leaves nothing.
fn drop_items(list: SteelVal, n: SteelVal) -> steel::rvals::Result<SteelVal> {
    let items = items_of("drop", &list)?;
    // the count is of the list's own length, not the cap on lists made: a long list can be dropped from
    let n = match &n {
        SteelVal::IntV(n) if *n >= 0 => *n as usize,
        other => return Err(steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, format!("drop: the count is a whole number, 0 or more, not {other}"))),
    };
    Ok(list_of(items.into_iter().skip(n)))
}

/// `(contains lst x)`: whether `x` is in `lst`, compared as `equal?` does.
fn contains(list: SteelVal, value: SteelVal) -> steel::rvals::Result<bool> {
    Ok(items_of("contains", &list)?.iter().any(|item| *item == value))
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

/// `(__def-xml 'name (list :tag "red" :renders f))`: say that the tag is defined, and give back `f`. With no `:tag` the tag
/// is written as the name is: `(def-xml callout ...)` is `<callout>`.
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
    let tag = tag.unwrap_or_else(|| name.clone());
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
            // the class every element a defined tag leaves carries
            let _ = tx.send(Msg::Styled(format!(".{tag}"), decls.join("; ")));
        }
        let _ = tx.send(Msg::Defined(tag, name, inline));
    }
    Ok(renders)
}

/// A `def` with a template in its body: the tag of the function's name, if it can be one. A name that no tag can have
/// (`row!`) is a function alone.
fn define_markup_tag(name: SteelVal, inline: bool) -> steel::rvals::Result<SteelVal> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let SteelVal::SymbolV(name) = &name else { return Ok(SteelVal::Void) };
    let can_be_a_tag = name.starts_with(|c: char| c.is_ascii_lowercase()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !can_be_a_tag {
        return Ok(SteelVal::Void);
    }
    if let Some(problem) = crate::markup::tag_name_problem(name) {
        return Err(SteelErr::new(ErrorKind::Generic, format!("def: {problem}")));
    }
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Defined(name.to_string(), format!("__tag:{}", name.as_str()), inline));
    }
    Ok(SteelVal::Void)
}

fn parse_tool_params(value: &SteelVal) -> steel::rvals::Result<Vec<ToolParam>> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let items = match value {
        SteelVal::ListV(l) => l.iter().collect::<Vec<_>>(),
        other => return Err(fail(format!("def-tool: :params must be a list, not {other}"))),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let parts = match item {
            SteelVal::ListV(l) => l.iter().collect::<Vec<_>>(),
            SteelVal::SymbolV(s) => {
                out.push(ToolParam {
                    name: s.to_string(),
                    kind: "string".into(),
                    description: String::new(),
                    required: true,
                });
                continue;
            }
            other => return Err(fail(format!("def-tool: each param must be a list or symbol, not {other}"))),
        };
        let pname = match parts.first() {
            Some(SteelVal::SymbolV(s)) => s.to_string(),
            Some(SteelVal::StringV(s)) => s.to_string(),
            _ => return Err(fail("def-tool: param entry needs a name first".into())),
        };
        let mut kind = "string".to_string();
        let mut description = String::new();
        let mut required = true;
        for part in parts.iter().skip(1) {
            match part {
                SteelVal::SymbolV(s) => {
                    let kw = s.strip_prefix("#:").unwrap_or(s.as_str());
                    if matches!(kw, "optional" | "opt") {
                        required = false;
                    } else if matches!(kw, "string" | "number" | "float" | "integer" | "int" | "boolean" | "bool") {
                        kind = kw.to_string();
                    }
                }
                SteelVal::StringV(s) => description = s.to_string(),
                _ => {}
            }
        }
        out.push(ToolParam { name: pname, kind, description, required });
    }
    Ok(out)
}

/// `(__def-tool 'name (list :description "..." :zip "5-digit zip" (lambda ...)))`:
/// registers a callable Scheme tool for `\tool:name{...}` and LLM tool calling, and returns the handler.
fn define_tool(name: SteelVal, opts: Vec<SteelVal>) -> steel::rvals::Result<SteelVal> {
    use steel::rerrs::{ErrorKind, SteelErr};
    let fail = |m: String| SteelErr::new(ErrorKind::Generic, m);
    let fn_name = match &name {
        SteelVal::SymbolV(s) => s.to_string(),
        other => return Err(fail(format!("def-tool: expected a name, not {other}"))),
    };
    let mut tool_name = fn_name.clone();
    let mut description = String::new();
    let mut params = Vec::new();
    let mut handler: Option<SteelVal> = None;

    let mut i = 0;
    while i < opts.len() {
        let key = match &opts[i] {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").map(str::to_string),
            _ => None,
        };
        if key.is_none() && i + 1 == opts.len() {
            handler = Some(opts[i].clone());
            break;
        }
        let key = key.ok_or_else(|| fail(format!("def-tool: expected a keyword like :description, not {}", opts[i])))?;
        let value = opts.get(i + 1).ok_or_else(|| fail("def-tool: every keyword needs a value".into()))?;
        match key.as_str() {
            "name" => match value {
                SteelVal::StringV(s) => tool_name = s.to_string(),
                other => return Err(fail(format!("def-tool: :name needs a string, not {other}"))),
            },
            "description" => match value {
                SteelVal::StringV(s) => description = s.to_string(),
                other => return Err(fail(format!("def-tool: :description needs a string, not {other}"))),
            },
            "params" => params = parse_tool_params(value)?,
            "fn" | "run" => handler = Some(value.clone()),
            other_param => {
                let desc = match value {
                    SteelVal::StringV(s) => s.to_string(),
                    other => other.to_string(),
                };
                params.push(ToolParam {
                    name: other_param.to_string(),
                    kind: "string".to_string(),
                    description: desc,
                    required: true,
                });
            }
        }
        i += 2;
    }

    let handler = handler.ok_or_else(|| fail("def-tool: missing handler function (pass :fn (lambda ...) or trailing (lambda ...))".into()))?;
    if !matches!(handler, SteelVal::Closure(_) | SteelVal::FuncV(_) | SteelVal::BoxedFunction(_)) {
        return Err(fail(format!("def-tool: handler must be a function, not {handler}")));
    }

    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::ToolDefined(ToolDef {
            name: tool_name,
            fn_name,
            description,
            params,
        }));
    }
    Ok(handler)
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

/// `(__def-css 'name (list :selector ".callout" :style '(:padding "1rem" ...)))`: a style rule for this
/// note, whose selector is written as CSS writes it (`small`, `.callout`, `td.hot`; see `selector_problem`). The properties are in `:style`, a quoted list of keywords and values,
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
                other => return Err(fail(format!("def-css: :selector needs a selector in quotes, like \".fine\", not {other}"))),
            },
            "style" => props.extend(style_list(value, "def-css")?),
            // any other keyword is a property written directly
            _ => props.extend([opts[i - 2].clone(), value.clone()]),
        }
    }
    let decls = css_decls(&props, "def-css")?;
    let Some(selector) = selector else { return Err(fail("def-css needs :selector \".class\" or an element name".into())) };
    if let Some(why) = crate::node::selector_problem(&selector) {
        return Err(fail(format!("def-css: {why}")));
    }
    if decls.is_empty() {
        return Err(fail("def-css needs at least one property, in :style '(:padding \"1rem\") or as :padding \"1rem\"".into()));
    }
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Styled(selector.clone(), decls.join("; ")));
    }
    Ok(SteelVal::StringV(selector.into()))
}

/// `(require "@:/lib/units")` loads a note of type `text/x-scheme` as a module: the note's text is handed to Steel as if
/// it were a file, so no file is ever read. The note is asked for through the vault's own thread, so a narrower audience
/// is refused a note it may not see, as for any other read. A title that is no Scheme note answers with a module that
/// fails to load and says why, so a path like `/etc/passwd` is an error here and never a file.
struct SchemeNotes;

impl SchemeNotes {
    fn source(key: &str) -> String {
        match load_note_by_title(key) {
            Some(n) if n.content_type == crate::content_type::SCHEME => crate::dialect::rewrite_library(&n.content),
            Some(_) => format!("(error! {:?})", format!("require: \"{key}\" is not a Scheme note")),
            None => format!("(error! {:?})", format!("require: there is no Scheme note \"{key}\"")),
        }
    }
}

impl steel::compiler::modules::SourceModuleResolver for SchemeNotes {
    fn resolve(&self, key: &str) -> Option<String> {
        Some(Self::source(key))
    }
    fn exists(&self, _key: &str) -> bool {
        true
    }
}

/// The most a script may print in one input (`display` and its kin); the rest is dropped.
pub const MAX_OUTPUT: usize = 1_000_000;

/// Steel's `display`, `print` and the rest write to the app's own console. Here they write to the script's output instead,
/// which a REPL logs (and a page's script drops): a script reaches no console and no file.
fn emit_output(text: String) -> steel::rvals::Result<SteelVal> {
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Output(text));
    }
    Ok(SteelVal::Void)
}

/// What the arguments print as: a string or character as it is (`display`) or as a reader would write it (`print`, `write`).
/// A port argument (`(display x (current-output-port))`) is not printed.
fn printed(args: &[SteelVal], as_written: bool) -> String {
    let mut out = String::new();
    for arg in args {
        match arg {
            SteelVal::PortV(_) => {}
            SteelVal::StringV(s) if !as_written => out.push_str(s),
            SteelVal::CharV(c) if !as_written => out.push(*c),
            other => out.push_str(&other.to_string()),
        }
    }
    out
}

/// `(display :toast "text")` and `(display :toast "text" :x 100 :y 300)`: not printed, but asked of the page, which shows the
/// text briefly at the pointer, or at the point given (pixels from the top left of the window). Like what a script prints, it is
/// kept for a REPL to send and dropped by a page's script, so a page being drawn never shows one. `display` with anything else
/// first prints, as it always did.
fn display_event(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, format!("display: {m}"));
    let SteelVal::SymbolV(kind) = &args[0] else { unreachable!("display_event is called with a keyword first") };
    let kind = kind.strip_prefix("#:").unwrap_or(kind.as_str());
    if kind != "toast" {
        return Err(fail(format!("there is no :{kind} to show; use :toast")));
    }
    let Some(SteelVal::StringV(text)) = args.get(1) else {
        return Err(fail("a :toast needs its text in quotes: (display :toast \"Hello, world!\")".into()));
    };
    let number = |v: &SteelVal, key: &str| -> steel::rvals::Result<f64> {
        match v {
            SteelVal::IntV(n) => Ok(*n as f64),
            SteelVal::NumV(n) if n.is_finite() => Ok(*n),
            other => Err(fail(format!(":{key} is a number of pixels, not {other}"))),
        }
    };
    let (mut x, mut y) = (None, None);
    let mut rest = args[2..].iter();
    while let Some(key) = rest.next() {
        let name = match key {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").unwrap_or(k.as_str()),
            other => return Err(fail(format!("expected :x or :y, not {other}"))),
        };
        let Some(value) = rest.next() else { return Err(fail(format!(":{name} needs a value"))) };
        match name {
            "x" => x = Some(number(value, "x")?),
            "y" => y = Some(number(value, "y")?),
            other => return Err(fail(format!("a :toast has :x and :y, not :{other}"))),
        }
    }
    let at = match (x, y) {
        (Some(x), Some(y)) => Some((x, y)),
        (None, None) => None,
        _ => return Err(fail("give :x and :y together, or neither for the pointer".into())),
    };
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Event(crate::events::Event::toast(text.as_str(), at)));
    }
    Ok(SteelVal::Void)
}

/// The most characters a modeline toast keeps of what it is given.
const MODELINE_TOAST_MAX: usize = 100;

/// `(modeline-toast "text")` and `(modeline-toast "text" :duration 2.5)`: a short message in the modeline's toast. The text is
/// read as inline markup (`**bold**`, `_italic_`, `__underline__`, `~strike~`, `` `code` ``) and cut to 100 characters. `:duration`
/// is seconds, a fraction is fine, and 0 keeps it until the next message. Like `(display :toast ...)` it is kept for a REPL to
/// send and dropped by a page's script.
fn modeline_toast_event(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    let fail = |m: String| steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, format!("modeline-toast: {m}"));
    let Some(SteelVal::StringV(text)) = args.first() else {
        return Err(fail("needs its text in quotes: (modeline-toast \"Saved\")".into()));
    };
    let mut seconds = None;
    let mut rest = args[1..].iter();
    while let Some(key) = rest.next() {
        let name = match key {
            SteelVal::SymbolV(k) => k.strip_prefix("#:").unwrap_or(k.as_str()),
            other => return Err(fail(format!("expected :duration, not {other}"))),
        };
        let Some(value) = rest.next() else { return Err(fail(format!(":{name} needs a value"))) };
        if name != "duration" {
            return Err(fail(format!("there is :duration, not :{name}")));
        }
        seconds = Some(match value {
            SteelVal::IntV(n) if *n >= 0 => *n as f64,
            SteelVal::NumV(n) if n.is_finite() && *n >= 0.0 => *n,
            other => return Err(fail(format!(":duration is a number of seconds, 0 or more, not {other}"))),
        });
    }
    let text: String = text.chars().take(MODELINE_TOAST_MAX).collect();
    let html = crate::node::to_html(&crate::node::Node::Fragment(crate::markup::inline_fragment(&text)));
    if let Some(tx) = CURRENT.with(|c| c.borrow().clone()) {
        let _ = tx.send(Msg::Event(crate::events::Event::modeline_toast(&text, &html, seconds)));
    }
    Ok(SteelVal::Void)
}

fn out_display(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    if matches!(args.first(), Some(SteelVal::SymbolV(k)) if k.starts_with("#:")) {
        return display_event(args);
    }
    emit_output(printed(args, false))
}
fn out_displayln(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    emit_output(format!("{}\n", printed(args, false)))
}
fn out_write(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    emit_output(printed(args, true))
}
fn out_writeln(args: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    emit_output(format!("{}\n", printed(args, true)))
}
fn out_newline(_: &[SteelVal]) -> steel::rvals::Result<SteelVal> {
    emit_output("\n".into())
}

fn register_printing(engine: &mut Engine) {
    for (name, f) in [
        ("display", out_display as fn(&[SteelVal]) -> steel::rvals::Result<SteelVal>),
        ("write-string", out_display),
        ("write-char", out_display),
        ("displayln", out_displayln),
        ("print", out_write),
        ("write", out_write),
        ("println", out_writeln),
        ("newline", out_newline),
        ("modeline-toast", modeline_toast_event),
    ] {
        engine.register_value(name, SteelVal::FuncV(f));
    }
}

fn chromium_err(msg: String) -> steel::rerrs::SteelErr {
    steel::rerrs::SteelErr::new(steel::rerrs::ErrorKind::Generic, msg)
}

fn kw_sym(name: &str) -> SteelVal {
    SteelVal::SymbolV(format!("#:{name}").into())
}

fn to_plist(pairs: Vec<(&str, SteelVal)>) -> steel::rvals::Result<SteelVal> {
    let mut items = Vec::with_capacity(pairs.len() * 2);
    for (k, v) in pairs {
        items.push(kw_sym(k));
        items.push(v);
    }
    items.into_steelval()
}

fn opt_str_val(v: Option<String>) -> SteelVal {
    match v {
        Some(s) => s.into_steelval().unwrap_or(SteelVal::BoolV(false)),
        None => SteelVal::BoolV(false),
    }
}

fn page_image_plist(img: &crate::chromium::PageImage) -> steel::rvals::Result<SteelVal> {
    to_plist(vec![
        ("name", img.name.clone().into_steelval()?),
        ("url", img.url.clone().into_steelval()?),
        ("alt", img.alt.clone().into_steelval()?),
        ("width", (img.width as isize).into_steelval()?),
        ("height", (img.height as isize).into_steelval()?),
    ])
}

fn html_sexpr_to_steel(node: crate::htmlview::HtmlSexpr) -> steel::rvals::Result<SteelVal> {
    match node {
        crate::htmlview::HtmlSexpr::Text(t) => t.into_steelval(),
        crate::htmlview::HtmlSexpr::El { tag, attrs, children } => {
            let mut items = Vec::with_capacity(1 + attrs.len() * 2 + children.len());
            items.push(SteelVal::SymbolV(tag.into()));
            for (k, v) in attrs {
                items.push(kw_sym(&k));
                items.push(v.into_steelval()?);
            }
            for c in children {
                items.push(html_sexpr_to_steel(c)?);
            }
            items.into_steelval()
        }
    }
}

fn html_to_sexpr_val(src: String, links: bool, images: bool, javascript: bool) -> steel::rvals::Result<SteelVal> {
    let nodes = crate::htmlview::to_sexpr_nodes(&src, links, images, javascript);
    if nodes.len() == 1 {
        html_sexpr_to_steel(nodes.into_iter().next().unwrap())
    } else {
        let mut items = Vec::with_capacity(nodes.len());
        for n in nodes {
            items.push(html_sexpr_to_steel(n)?);
        }
        items.into_steelval()
    }
}

fn chromium_read_site(mode: String) -> steel::rvals::Result<String> {
    let m = match mode.to_ascii_lowercase().as_str() {
        "full" => crate::chromium::extract::ReadMode::Full,
        "article" | "" => crate::chromium::extract::ReadMode::Article,
        other => return Err(chromium_err(format!("chromium:read-site: :mode is 'article or 'full, not `{other}`"))),
    };
    crate::chromium::extract::read_site(&crate::chromium::manager(), m).map_err(chromium_err)
}

fn chromium_ast(mode: String) -> steel::rvals::Result<SteelVal> {
    let m = match mode.to_ascii_lowercase().as_str() {
        "full" => crate::chromium::extract::ReadMode::Full,
        "article" | "" => crate::chromium::extract::ReadMode::Article,
        other => return Err(chromium_err(format!("chromium:ast: :mode is 'article or 'full, not `{other}`"))),
    };
    let (_title, _url, nodes) = crate::chromium::extract::read_site_ast(&crate::chromium::manager(), m).map_err(chromium_err)?;
    let mut items = Vec::with_capacity(nodes.len());
    for n in nodes {
        items.push(html_sexpr_to_steel(n)?);
    }
    items.into_steelval()
}

fn chromium_links(selector: String, filter: String) -> steel::rvals::Result<SteelVal> {
    let sel = (!selector.trim().is_empty()).then_some(selector.as_str());
    let flt = (!filter.trim().is_empty()).then_some(filter.as_str());
    let list = crate::chromium::extract::links(&crate::chromium::manager(), sel, flt).map_err(chromium_err)?;
    let mut items = Vec::with_capacity(list.len());
    for link in list {
        items.push(to_plist(vec![
            ("text", link.text.into_steelval()?),
            ("href", link.href.into_steelval()?),
        ])?);
    }
    items.into_steelval()
}

fn chromium_select_element(selector: String, all: bool) -> steel::rvals::Result<SteelVal> {
    let htmls = crate::chromium::extract::select_element(&crate::chromium::manager(), &selector, all).map_err(chromium_err)?;
    if all {
        htmls.into_steelval()
    } else {
        htmls.into_iter().next().unwrap_or_default().into_steelval()
    }
}

fn chromium_select_elements(selector: String, limit: isize) -> steel::rvals::Result<SteelVal> {
    let lim = (limit >= 0).then_some(limit as usize);
    let htmls = crate::chromium::extract::select_elements(&crate::chromium::manager(), &selector, lim).map_err(chromium_err)?;
    htmls.into_steelval()
}

fn chromium_image_list() -> steel::rvals::Result<SteelVal> {
    let imgs = crate::chromium::extract::image_list(&crate::chromium::manager()).map_err(chromium_err)?;
    let mut items = Vec::with_capacity(imgs.len());
    for img in &imgs {
        items.push(page_image_plist(img)?);
    }
    items.into_steelval()
}

fn chromium_cached_images_val() -> steel::rvals::Result<SteelVal> {
    let imgs = crate::chromium::manager().cached_images();
    let mut items = Vec::with_capacity(imgs.len());
    for img in &imgs {
        items.push(page_image_plist(img)?);
    }
    items.into_steelval()
}

struct WorkerImportVault;

impl Vault for WorkerImportVault {
    fn load(&self, _title: &str) -> Option<crate::markup::Loaded> {
        None
    }
    fn value(&self, _note_id: &str, _prop: &str) -> Option<String> {
        None
    }
    fn import_image(
        &self,
        title_hint: &str,
        mime_hint: Option<&str>,
        source_url: &str,
        page_url: Option<&str>,
        bytes: &[u8],
    ) -> Result<String, String> {
        let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else {
            return Err("no active vault available to import browser image".into());
        };
        let (reply, answer) = channel();
        tx.send(Msg::ImportImage {
            title_hint: title_hint.to_string(),
            mime_hint: mime_hint.map(str::to_string),
            source_url: source_url.to_string(),
            page_url: page_url.map(str::to_string),
            bytes: bytes.to_vec(),
            reply,
        })
        .map_err(|_| "vault channel closed while importing browser image".to_string())?;
        answer
            .recv()
            .map_err(|_| "vault did not reply to browser image import".to_string())?
    }
}

fn chromium_select_image(name: String) -> steel::rvals::Result<crate::html::NodeVal> {
    may_act("chromium:select-image")?;
    let (title, alt) =
        crate::chromium::extract::select_image(&crate::chromium::manager(), &WorkerImportVault, &name).map_err(chromium_err)?;
    Ok(crate::html::NodeVal(Node::el_attrs(
        "img",
        vec![("data-note-image".into(), title), ("alt".into(), alt)],
        vec![],
    )))
}

fn chromium_screenshot(selector: String, full: bool, max_w: isize, max_h: isize) -> steel::rvals::Result<crate::html::NodeVal> {
    may_act("chromium:screenshot")?;
    let opts = crate::chromium::extract::ScreenshotOpts {
        selector: (!selector.trim().is_empty()).then_some(selector),
        full,
        max_width: (max_w > 0).then_some(max_w as u32),
        max_height: (max_h > 0).then_some(max_h as u32),
    };
    let (title, alt) =
        crate::chromium::extract::screenshot(&crate::chromium::manager(), &WorkerImportVault, opts).map_err(chromium_err)?;
    Ok(crate::html::NodeVal(Node::el_attrs(
        "img",
        vec![("data-note-image".into(), title), ("alt".into(), alt)],
        vec![],
    )))
}

fn chromium_status_val() -> steel::rvals::Result<SteelVal> {
    let s = crate::chromium::manager().cached_status();
    to_plist(vec![
        ("connected", SteelVal::BoolV(s.connected)),
        ("state", s.state.into_steelval()?),
        ("port", (s.port as isize).into_steelval()?),
        ("pid", match s.pid { Some(p) => (p as isize).into_steelval()?, None => SteelVal::BoolV(false) }),
        ("browser", opt_str_val(s.browser)),
        ("title", opt_str_val(s.active_title)),
        ("url", opt_str_val(s.active_url)),
    ])
}

fn chromium_select_tab_index(index: isize) -> steel::rvals::Result<SteelVal> {
    may_act("chromium: :tab")?;
    if index < 1 {
        return Err(chromium_err("chromium: :tab must be a 1-based integer (1, 2, 3, ...)".into()));
    }
    crate::chromium::manager()
        .select_tab_index(index as usize)
        .map_err(chromium_err)?;
    Ok(SteelVal::BoolV(true))
}

fn steel_to_f64(v: &SteelVal) -> Option<f64> {
    match v {
        SteelVal::IntV(n) => Some(*n as f64),
        SteelVal::NumV(f) => Some(*f),
        SteelVal::StringV(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn steel_to_bool(v: &SteelVal) -> Option<bool> {
    match v {
        SteelVal::BoolV(b) => Some(*b),
        SteelVal::StringV(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "#t" | "#true" | "yes" | "1" => Some(true),
            "false" | "#f" | "#false" | "no" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn parse_motion_config(val: SteelVal) -> steel::rvals::Result<crate::chromium::input::MotionConfig> {
    let mut cfg = crate::chromium::input::MotionConfig::default();
    let items: Vec<SteelVal> = match val {
        SteelVal::ListV(l) => l.into_iter().collect(),
        SteelVal::BoolV(false) => return Ok(cfg),
        other => return Err(chromium_err(format!("chromium:with-mouse-motion expects a plist or note, got {other}"))),
    };
    let mut i = 0;
    while i + 1 < items.len() {
        let key = match &items[i] {
            SteelVal::SymbolV(s) => s.trim_start_matches("#:").trim_start_matches(':').to_string(),
            SteelVal::StringV(s) => s.trim_start_matches(':').to_string(),
            other => return Err(chromium_err(format!("chromium:with-mouse-motion: expected keyword key, got {other}"))),
        };
        let v = &items[i + 1];
        i += 2;
        match key.as_str() {
            "interpolation" => {
                let s = match v {
                    SteelVal::SymbolV(sym) => sym.to_string(),
                    SteelVal::StringV(st) => st.to_string(),
                    other => return Err(chromium_err(format!(":interpolation expects a keyword or string, got {other}"))),
                };
                cfg.interpolation = crate::chromium::input::Interpolation::parse(&s).map_err(chromium_err)?;
            }
            "duration-ms" => {
                let n = steel_to_f64(v).ok_or_else(|| chromium_err(format!(":duration-ms expects a number, got {v}")))?;
                cfg.duration_ms = n.clamp(0.0, 5000.0) as u64;
            }
            "steps" => {
                let n = steel_to_f64(v).ok_or_else(|| chromium_err(format!(":steps expects a number, got {v}")))?;
                cfg.steps = n.clamp(1.0, 200.0) as u32;
            }
            "random-noise" => {
                cfg.random_noise = steel_to_bool(v).ok_or_else(|| chromium_err(format!(":random-noise expects #t or #f, got {v}")))?;
            }
            "noise-px" => {
                let n = steel_to_f64(v).ok_or_else(|| chromium_err(format!(":noise-px expects a number, got {v}")))?;
                cfg.noise_px = n.clamp(0.0, 50.0);
            }
            "arc-px" => {
                let n = steel_to_f64(v).ok_or_else(|| chromium_err(format!(":arc-px expects a number, got {v}")))?;
                cfg.arc_px = n.clamp(-200.0, 200.0);
            }
            "dwell-ms" => {
                let n = steel_to_f64(v).ok_or_else(|| chromium_err(format!(":dwell-ms expects a number, got {v}")))?;
                cfg.dwell_ms = n.clamp(0.0, 500.0) as u64;
            }
            "waypoint-offsets" => {
                let SteelVal::ListV(pts) = v else {
                    return Err(chromium_err(format!(":waypoint-offsets expects a list of (dx dy) pairs, got {v}")));
                };
                let mut offsets = Vec::new();
                for pt in pts.iter() {
                    let SteelVal::ListV(pair) = pt else {
                        return Err(chromium_err(format!(":waypoint-offsets entry must be (dx dy), got {pt}")));
                    };
                    let coords: Vec<&SteelVal> = pair.iter().collect();
                    if coords.len() != 2 {
                        return Err(chromium_err(format!(":waypoint-offsets entry must have 2 numbers, got {pt}")));
                    }
                    let dx = steel_to_f64(coords[0]).ok_or_else(|| chromium_err(format!("waypoint dx must be a number, got {}", coords[0])))?;
                    let dy = steel_to_f64(coords[1]).ok_or_else(|| chromium_err(format!("waypoint dy must be a number, got {}", coords[1])))?;
                    offsets.push((dx, dy));
                }
                cfg.waypoint_offsets = offsets;
            }
            other => return Err(chromium_err(format!("chromium:with-mouse-motion: unknown option `:{other}`"))),
        }
    }
    Ok(cfg)
}

fn chromium_push_motion(params: SteelVal) -> steel::rvals::Result<SteelVal> {
    may_act("chromium:with-mouse-motion")?;
    let cfg = parse_motion_config(params)?;
    crate::chromium::manager().push_motion(cfg);
    Ok(SteelVal::Void)
}

fn chromium_pop_motion() -> steel::rvals::Result<SteelVal> {
    crate::chromium::manager().pop_motion();
    Ok(SteelVal::Void)
}

fn chromium_click_link(href: String, text: String, selector: String) -> steel::rvals::Result<String> {
    may_act("chromium:click-link!")?;
    let h = (!href.trim().is_empty()).then_some(href.as_str());
    let t = (!text.trim().is_empty()).then_some(text.as_str());
    let s = (!selector.trim().is_empty()).then_some(selector.as_str());
    crate::chromium::input::click_link(&crate::chromium::manager(), h, t, s).map_err(chromium_err)
}

fn chromium_scroll_window(dx: SteelVal, dy: SteelVal) -> steel::rvals::Result<SteelVal> {
    may_act("chromium:scroll-window!")?;
    let x = steel_to_f64(&dx).ok_or_else(|| chromium_err(format!("chromium:scroll-window! :x expects a number, got {dx}")))?;
    let y = steel_to_f64(&dy).ok_or_else(|| chromium_err(format!("chromium:scroll-window! :y expects a number, got {dy}")))?;
    crate::chromium::input::scroll_window(&crate::chromium::manager(), x, y).map_err(chromium_err)?;
    Ok(SteelVal::BoolV(true))
}

fn chromium_tab_list_val() -> steel::rvals::Result<SteelVal> {
    let mgr = crate::chromium::manager();
    let _ = mgr.ensure_attached().map_err(chromium_err)?;
    let st = mgr.refresh_tabs().map_err(chromium_err)?;
    let titles: Vec<String> = st
        .targets
        .into_iter()
        .map(|t| if t.title.trim().is_empty() { t.url } else { t.title })
        .collect();
    titles.into_steelval()
}

fn chromium_tabs_val() -> steel::rvals::Result<SteelVal> {
    let s = crate::chromium::manager().cached_status();
    let mut items = Vec::with_capacity(s.targets.len());
    for (i, t) in s.targets.into_iter().enumerate() {
        let active = s.active_target_id.as_deref() == Some(t.id.as_str());
        items.push(to_plist(vec![
            ("index", ((i + 1) as isize).into_steelval()?),
            ("id", t.id.into_steelval()?),
            ("title", t.title.into_steelval()?),
            ("url", t.url.into_steelval()?),
            ("active", SteelVal::BoolV(active)),
        ])?);
    }
    items.into_steelval()
}

fn parse_score_bound(val: &SteelVal) -> steel::rvals::Result<Option<teke::decision_manager::ScoreBound>> {
    match val {
        SteelVal::BoolV(false) => Ok(None),
        v if steel_to_f64(v).is_some() => {
            let min = steel_to_f64(v).unwrap();
            Ok(Some(teke::decision_manager::ScoreBound::Min(min)))
        }
        SteelVal::ListV(list) => {
            let items: Vec<SteelVal> = list.iter().cloned().collect();
            if items.len() < 2 || items.len() > 3 {
                return Err(chromium_err(
                    "model:believes :score range expects (min max) or (min max :inclusive|:exclusive)".into(),
                ));
            }
            let min = steel_to_f64(&items[0])
                .ok_or_else(|| chromium_err(format!("model:believes :score min expects a number, got {}", items[0])))?;
            let max = steel_to_f64(&items[1])
                .ok_or_else(|| chromium_err(format!("model:believes :score max expects a number, got {}", items[1])))?;
            let inclusive = if let Some(mode) = items.get(2) {
                let s = match mode {
                    SteelVal::SymbolV(sym) => sym.as_str().trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase(),
                    SteelVal::StringV(st) => st.as_str().trim_start_matches(':').to_ascii_lowercase(),
                    other => return Err(chromium_err(format!("model:believes :score mode must be :inclusive or :exclusive, got {other}"))),
                };
                match s.as_str() {
                    "inclusive" => true,
                    "exclusive" => false,
                    other => return Err(chromium_err(format!("model:believes :score mode must be :inclusive or :exclusive, got `:{other}`"))),
                }
            } else {
                true
            };
            Ok(Some(teke::decision_manager::ScoreBound::Range { min, max, inclusive }))
        }
        other => Err(chromium_err(format!("model:believes :score expects a number or (min max [:inclusive|:exclusive]), got {other}"))),
    }
}

fn parse_given_options(val: &SteelVal) -> steel::rvals::Result<Option<Vec<(String, Option<String>)>>> {
    match val {
        SteelVal::BoolV(false) => Ok(None),
        SteelVal::ListV(list) => {
            let mut out = Vec::new();
            for item in list.iter() {
                match item {
                    SteelVal::StringV(s) => out.push((s.as_str().to_string(), None)),
                    SteelVal::SymbolV(s) => out.push((s.as_str().to_string(), None)),
                    SteelVal::Pair(pair) => {
                        let k = match pair.car() {
                            SteelVal::StringV(s) => s.as_str().to_string(),
                            SteelVal::SymbolV(s) => s.as_str().to_string(),
                            other => other.to_string(),
                        };
                        let v = match pair.cdr() {
                            SteelVal::BoolV(false) => None,
                            SteelVal::StringV(s) => Some(s.as_str().to_string()),
                            SteelVal::ListV(sub) => sub.iter().next().and_then(|x| match x {
                                SteelVal::BoolV(false) => None,
                                SteelVal::StringV(s) => Some(s.as_str().to_string()),
                                other => Some(other.to_string()),
                            }),
                            other => Some(other.to_string()),
                        };
                        out.push((k, v));
                    }
                    SteelVal::ListV(sub) => {
                        let elems: Vec<SteelVal> = sub.iter().cloned().collect();
                        if elems.is_empty() {
                            return Err(chromium_err("model:believes :given contains an empty option".into()));
                        }
                        let k = match &elems[0] {
                            SteelVal::StringV(s) => s.as_str().to_string(),
                            SteelVal::SymbolV(s) => s.as_str().to_string(),
                            other => other.to_string(),
                        };
                        let v = elems.get(1).and_then(|x| match x {
                            SteelVal::BoolV(false) => None,
                            SteelVal::StringV(s) => Some(s.as_str().to_string()),
                            other => Some(other.to_string()),
                        });
                        out.push((k, v));
                    }
                    other => out.push((other.to_string(), None)),
                }
            }
            if out.is_empty() {
                return Err(chromium_err("model:believes :given list must not be empty".into()));
            }
            Ok(Some(out))
        }
        other => Err(chromium_err(format!("model:believes :given expects a list of options, got {other}"))),
    }
}

fn model_believes(
    model_spec: String,
    gpu_layers_val: SteelVal,
    state: String,
    statement: String,
    given_val: SteelVal,
    opts_val: SteelVal,
) -> steel::rvals::Result<SteelVal> {
    let gpu_layers = match &gpu_layers_val {
        SteelVal::StringV(s) => s.trim().parse::<i32>().unwrap_or(teke::decision_manager::DEFAULT_GPU_LAYERS),
        v => steel_to_f64(v).map(|n| n as i32).unwrap_or(teke::decision_manager::DEFAULT_GPU_LAYERS),
    };
    let opts: Vec<SteelVal> = match opts_val {
        SteelVal::ListV(l) => l.into_iter().collect(),
        _ => Vec::new(),
    };
    let independent = matches!(opts.first(), Some(SteelVal::BoolV(true)));
    let ordered = matches!(opts.get(1), Some(SteelVal::BoolV(true)));
    let bound = match opts.get(2) {
        Some(v) => parse_score_bound(v)?,
        None => None,
    };
    let temperature = match opts.get(3) {
        Some(SteelVal::BoolV(false)) | None => None,
        Some(v) => Some(
            steel_to_f64(v)
                .ok_or_else(|| chromium_err(format!("model:believes :temperature expects a number, got {v}")))?,
        ),
    };
    let given = parse_given_options(&given_val)?;

    // Mode 1: no :given -> single Noul (true/false)
    let Some(options) = given else {
        let q = teke::Question::noul(statement);
        let res = teke::decision_manager::decide_many(&model_spec, gpu_layers, &state, &[q], temperature)
            .map_err(chromium_err)?;
        let p_true = res[0].prob_true().unwrap_or(0.0);
        return match bound {
            Some(b) => Ok(SteelVal::BoolV(b.matches(p_true))),
            None => Ok(SteelVal::NumV(p_true)),
        };
    };

    // Mode 2: :independent #t -> one Noul per option over the shared cached state
    if independent {
        let questions: Vec<teke::Question> = options
            .iter()
            .map(|(name, desc)| {
                let ins = match desc.as_deref() {
                    Some(d) if !d.is_empty() => format!("{statement} {name}: {d}"),
                    _ => format!("{statement} {name}"),
                };
                teke::Question::noul(ins)
            })
            .collect();
        let results = teke::decision_manager::decide_many(&model_spec, gpu_layers, &state, &questions, temperature)
            .map_err(chromium_err)?;
        let pairs: Vec<(String, f64)> = options
            .into_iter()
            .zip(results.into_iter())
            .map(|((name, _), r)| (name, r.prob_true().unwrap_or(0.0)))
            .collect();
        return format_belief_plist(pairs, bound);
    }

    // Mode 3: :ordered #t -> Jev Score (2..=10 levels)
    if ordered {
        let levels: Vec<String> = options
            .into_iter()
            .map(|(name, desc)| match desc {
                Some(d) if !d.is_empty() => format!("{name}: {d}"),
                _ => name,
            })
            .collect();
        let q = teke::Question::score(statement, levels);
        let res = teke::decision_manager::decide_many(&model_spec, gpu_layers, &state, &[q], temperature)
            .map_err(chromium_err)?;
        return format_belief_plist(res[0].probabilities.clone(), bound);
    }

    // Mode 4: default -> Jev Choice (mutually exclusive softmax)
    let q = teke::Question::choice_with_descriptions(statement, options);
    let res = teke::decision_manager::decide_many(&model_spec, gpu_layers, &state, &[q], temperature)
        .map_err(chromium_err)?;
    format_belief_plist(res[0].probabilities.clone(), bound)
}

fn format_belief_plist(
    pairs: Vec<(String, f64)>,
    bound: Option<teke::decision_manager::ScoreBound>,
) -> steel::rvals::Result<SteelVal> {
    let mut out = Vec::new();
    for (k, p) in pairs {
        if let Some(b) = bound {
            if !b.matches(p) {
                continue;
            }
        }
        out.push(k.into_steelval()?);
        out.push(SteelVal::NumV(p));
    }
    if bound.is_some() && out.is_empty() {
        return Ok(SteelVal::BoolV(false));
    }
    out.into_steelval()
}

fn steel_to_json(val: &SteelVal) -> serde_json::Value {
    match val {
        SteelVal::BoolV(b) => serde_json::Value::Bool(*b),
        SteelVal::IntV(n) => serde_json::json!(*n),
        SteelVal::NumV(n) => serde_json::json!(*n),
        SteelVal::StringV(s) => serde_json::Value::String(s.as_str().to_string()),
        SteelVal::SymbolV(s) => serde_json::Value::String(s.as_str().trim_start_matches("#:").trim_start_matches(':').to_string()),
        SteelVal::Pair(p) => serde_json::Value::Array(vec![steel_to_json(&p.car()), steel_to_json(&p.cdr())]),
        SteelVal::ListV(list) => serde_json::Value::Array(list.iter().map(steel_to_json).collect()),
        SteelVal::VectorV(vec) => serde_json::Value::Array(vec.iter().map(steel_to_json).collect()),
        _ => serde_json::Value::Null,
    }
}

fn kw_name(val: &SteelVal) -> Option<String> {
    match val {
        SteelVal::SymbolV(s) => {
            let raw = s.as_str();
            if raw.starts_with("#:") || raw.starts_with(':') {
                Some(raw.trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn steel_str(val: &SteelVal) -> String {
    match val {
        SteelVal::StringV(s) => s.as_str().to_string(),
        SteelVal::SymbolV(s) => s.as_str().trim_start_matches("#:").trim_start_matches(':').to_string(),
        other => other.to_string(),
    }
}

fn parse_chart_axes(val: &SteelVal) -> Vec<serde_json::Value> {
    let SteelVal::ListV(list) = val else { return Vec::new() };
    let mut out = Vec::new();
    for item in list.iter() {
        match item {
            SteelVal::StringV(s) => out.push(serde_json::json!({ "name": s.as_str() })),
            SteelVal::SymbolV(s) => out.push(serde_json::json!({ "name": s.as_str() })),
            SteelVal::ListV(sub) => {
                let elems: Vec<SteelVal> = sub.iter().cloned().collect();
                if elems.is_empty() { continue; }
                let mut obj = serde_json::Map::new();
                obj.insert("name".into(), serde_json::json!(steel_str(&elems[0])));
                if let Some(m) = elems.get(1).and_then(steel_to_f64) {
                    obj.insert("max".into(), serde_json::json!(m));
                }
                if let Some(m) = elems.get(2).and_then(steel_to_f64) {
                    obj.insert("min".into(), serde_json::json!(m));
                }
                out.push(serde_json::Value::Object(obj));
            }
            SteelVal::Pair(p) => {
                let mut obj = serde_json::Map::new();
                obj.insert("name".into(), serde_json::json!(steel_str(&p.car())));
                if let Some(m) = steel_to_f64(&p.cdr()) {
                    obj.insert("max".into(), serde_json::json!(m));
                }
                out.push(serde_json::Value::Object(obj));
            }
            _ => {}
        }
    }
    out
}

fn parse_chart_data(val: &SteelVal) -> serde_json::Value {
    let SteelVal::ListV(list) = val else { return steel_to_json(val) };
    let elems: Vec<SteelVal> = list.iter().cloned().collect();
    if elems.is_empty() {
        return serde_json::Value::Array(Vec::new());
    }
    // Support plist shorthand: '("AI" 0.91 "Policy" 0.42) (e.g. directly from model:relevant?!)
    if elems.len() % 2 == 0
        && elems.iter().step_by(2).all(|v| matches!(v, SteelVal::StringV(_) | SteelVal::SymbolV(_)))
        && elems.iter().skip(1).step_by(2).all(|v| steel_to_f64(v).is_some())
    {
        let mut out = Vec::with_capacity(elems.len() / 2);
        for chunk in elems.chunks(2) {
            out.push(serde_json::json!({
                "name": steel_str(&chunk[0]),
                "value": steel_to_f64(&chunk[1]).unwrap_or(0.0),
            }));
        }
        return serde_json::Value::Array(out);
    }
    // Otherwise list of ("name" val [color]) or ("name" . val) pairs, or plain numbers
    let mut out = Vec::with_capacity(elems.len());
    for item in &elems {
        match item {
            SteelVal::ListV(sub) => {
                let s: Vec<SteelVal> = sub.iter().cloned().collect();
                if s.len() >= 2 && matches!(s[0], SteelVal::StringV(_) | SteelVal::SymbolV(_)) {
                    let mut obj = serde_json::Map::new();
                    obj.insert("name".into(), serde_json::json!(steel_str(&s[0])));
                    obj.insert("value".into(), steel_to_json(&s[1]));
                    if let Some(c) = s.get(2) {
                        obj.insert("color".into(), serde_json::json!(steel_str(c)));
                    }
                    out.push(serde_json::Value::Object(obj));
                } else {
                    out.push(steel_to_json(item));
                }
            }
            SteelVal::Pair(p) => {
                let mut obj = serde_json::Map::new();
                obj.insert("name".into(), serde_json::json!(steel_str(&p.car())));
                obj.insert("value".into(), steel_to_json(&p.cdr()));
                out.push(serde_json::Value::Object(obj));
            }
            _ => out.push(steel_to_json(item)),
        }
    }
    serde_json::Value::Array(out)
}

fn chart_build_val(args: SteelVal) -> steel::rvals::Result<crate::html::NodeVal> {
    let SteelVal::ListV(list) = args else {
        return Err(chromium_err("chart: expected arguments".into()));
    };
    let items: Vec<SteelVal> = list.into_iter().collect();
    let mut spec = serde_json::Map::new();
    let mut chart_type: Option<String> = None;
    let mut height: Option<String> = None;
    let mut renderer: Option<String> = None;
    let mut axes: Vec<serde_json::Value> = Vec::new();
    let mut series: Vec<serde_json::Value> = Vec::new();
    let mut slices: Vec<serde_json::Value> = Vec::new();

    let mut i = 0;
    // Allow leading chart-type keyword/symbol: (chart :spider ...) or (chart 'bar ...)
    if let Some(first) = items.first() {
        let maybe_t = match first {
            SteelVal::SymbolV(s) => {
                let name = s.as_str().trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase();
                if matches!(
                    name.as_str(),
                    "spider" | "radar" | "line" | "area" | "bar" | "scatter" | "pie" | "donut"
                        | "doughnut" | "funnel" | "gauge" | "heatmap" | "treemap" | "sankey"
                        | "boxplot" | "candlestick" | "graph" | "sunburst"
                ) {
                    Some(name)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(t) = maybe_t {
            chart_type = Some(t);
            i = 1;
        }
    }

    while i < items.len() {
        if let Some(k) = kw_name(&items[i]) {
            let Some(v) = items.get(i + 1) else {
                return Err(chromium_err(format!("chart: missing value for :{k}")));
            };
            match k.as_str() {
                "type" => chart_type = Some(steel_str(v)),
                "title" => { spec.insert("title".into(), serde_json::json!(steel_str(v))); }
                "subtitle" => { spec.insert("subtitle".into(), serde_json::json!(steel_str(v))); }
                "height" => height = Some(steel_str(v)),
                "renderer" => renderer = Some(steel_str(v)),
                "x" => { spec.insert("x".into(), steel_to_json(v)); }
                "y" => { spec.insert("y".into(), steel_to_json(v)); }
                "x-label" => { spec.insert("xLabel".into(), serde_json::json!(steel_str(v))); }
                "y-label" => { spec.insert("yLabel".into(), serde_json::json!(steel_str(v))); }
                "y-min" => { if let Some(n) = steel_to_f64(v) { spec.insert("yMin".into(), serde_json::json!(n)); } }
                "y-max" => { if let Some(n) = steel_to_f64(v) { spec.insert("yMax".into(), serde_json::json!(n)); } }
                "axes" | "indicators" => axes.extend(parse_chart_axes(v)),
                "data" => { spec.insert("data".into(), parse_chart_data(v)); }
                "nodes" => { spec.insert("nodes".into(), steel_to_json(v)); }
                "links" => { spec.insert("links".into(), steel_to_json(v)); }
                "legend" => { spec.insert("legend".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "stacked" => { spec.insert("stacked".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "horizontal" => { spec.insert("horizontal".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "smooth" => { spec.insert("smooth".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "area" => { spec.insert("area".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "toolbox" => { spec.insert("toolbox".into(), serde_json::json!(!matches!(v, SteelVal::BoolV(false)))); }
                "raw-option" | "option" => {
                    let ro = match v {
                        SteelVal::StringV(s) => serde_json::from_str(s.as_str()).unwrap_or(serde_json::Value::Null),
                        other => steel_to_json(other),
                    };
                    if !ro.is_null() {
                        spec.insert("rawOption".into(), ro);
                    }
                }
                other => return Err(chromium_err(format!("chart: unknown option `:{other}`"))),
            }
            i += 2;
            continue;
        }

        // Positional child: (series ...), (axis ...), (slice ...)
        if let SteelVal::ListV(child) = &items[i] {
            let elems: Vec<SteelVal> = child.iter().cloned().collect();
            if let Some(SteelVal::SymbolV(tag)) = elems.first() {
                match tag.as_str() {
                    "__chart-series" if elems.len() >= 3 => {
                        let mut obj = serde_json::Map::new();
                        obj.insert("name".into(), serde_json::json!(steel_str(&elems[1])));
                        obj.insert("data".into(), steel_to_json(&elems[2]));
                        let mut j = 3;
                        while j + 1 < elems.len() {
                            if let Some(sk) = kw_name(&elems[j]) {
                                let sv = &elems[j + 1];
                                match sk.as_str() {
                                    "type" => { obj.insert("type".into(), serde_json::json!(crate::markup::chart::normalize_chart_type(&steel_str(sv)))); }
                                    "color" => { obj.insert("color".into(), serde_json::json!(steel_str(sv))); }
                                    "stack" => { obj.insert("stack".into(), serde_json::json!(steel_str(sv))); }
                                    "smooth" => { obj.insert("smooth".into(), serde_json::json!(!matches!(sv, SteelVal::BoolV(false)))); }
                                    "area" => { obj.insert("area".into(), serde_json::json!(!matches!(sv, SteelVal::BoolV(false)))); }
                                    _ => {}
                                }
                                j += 2;
                            } else {
                                j += 1;
                            }
                        }
                        series.push(serde_json::Value::Object(obj));
                    }
                    "__chart-axis" if elems.len() >= 2 => {
                        let mut obj = serde_json::Map::new();
                        obj.insert("name".into(), serde_json::json!(steel_str(&elems[1])));
                        if let Some(m) = elems.get(2).and_then(steel_to_f64) {
                            obj.insert("max".into(), serde_json::json!(m));
                        } else {
                            let mut j = 2;
                            while j + 1 < elems.len() {
                                if let Some(ak) = kw_name(&elems[j]) {
                                    if let Some(n) = steel_to_f64(&elems[j + 1]) {
                                        obj.insert(ak, serde_json::json!(n));
                                    }
                                    j += 2;
                                } else {
                                    j += 1;
                                }
                            }
                        }
                        axes.push(serde_json::Value::Object(obj));
                    }
                    "__chart-slice" if elems.len() >= 3 => {
                        let mut obj = serde_json::Map::new();
                        obj.insert("name".into(), serde_json::json!(steel_str(&elems[1])));
                        obj.insert("value".into(), steel_to_json(&elems[2]));
                        let mut j = 3;
                        while j + 1 < elems.len() {
                            if let Some(sk) = kw_name(&elems[j]) {
                                if sk == "color" {
                                    obj.insert("color".into(), serde_json::json!(steel_str(&elems[j + 1])));
                                }
                                j += 2;
                            } else {
                                j += 1;
                            }
                        }
                        slices.push(serde_json::Value::Object(obj));
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }

    let ctype = crate::markup::chart::normalize_chart_type(chart_type.as_deref().unwrap_or("line"));
    spec.insert("type".into(), serde_json::json!(ctype));
    if !axes.is_empty() {
        spec.insert("axes".into(), serde_json::Value::Array(axes));
    }
    if !series.is_empty() {
        spec.insert("series".into(), serde_json::Value::Array(series));
    }
    if !slices.is_empty() {
        spec.insert("data".into(), serde_json::Value::Array(slices));
    }
    let h = crate::markup::chart::normalize_height(height.as_deref());
    let r = crate::markup::chart::normalize_renderer(renderer.as_deref());
    Ok(crate::html::NodeVal(crate::markup::chart::build_chart_node(&serde_json::Value::Object(spec), &h, r)))
}

/// The engine each worker copies from: every function, and the prelude. Takes about 70 ms, so not while a page waits.
///
/// A copy shares no names with it, but shares any value in it that can change, so the prelude may hold none
/// (`the_prelude_holds_nothing_that_can_change`), and no script runs in the template itself.
fn template() -> Result<Engine, String> {
    let mut built = Engine::new_sandboxed();
    built.register_source_module_resolver(SchemeNotes);
    crate::html::register(&mut built);
    register_printing(&mut built);
    built.register_fn("__self", || ask(None));
    built.register_fn("__param", param);
    built.register_fn("__load", |title: String| ask(Some(title)));
    built.register_fn("__select", note_query);
    built.register_fn("__def-xml", define_tag);
    built.register_fn("__def-markup-tag", define_markup_tag);
    built.register_fn("__def-tool", define_tool);
    built.register_fn("__def-css", define_css);
    built.register_fn("__cell", |id: String, key: String| cell(id, key));
    built.register_fn("__label", label);
    built.register_fn("__edges", edges_of);
    built.register_fn("__visible-tags", visible_tags);
    built.register_fn("__age", age_seconds);
    built.register_fn("__norm", crate::markup::column_key);
    built.register_fn("__time-format", format_time);
    built.register_fn("__format-string", format_string);
    built.register_fn("__repeat", repeat);
    built.register_fn("__cycle", cycle);
    built.register_fn("__drop", drop_items);
    built.register_fn("__contains", contains);
    built.register_fn("system-fonts", crate::fonts::fonts_for_scripts);
    built.register_fn("__html->sexpr", html_to_sexpr_val);
    built.register_fn("__chromium-read-site", chromium_read_site);
    built.register_fn("__chromium-ast", chromium_ast);
    built.register_fn("__chromium-links", chromium_links);
    built.register_fn("__chromium-select-element", chromium_select_element);
    built.register_fn("__chromium-select-elements", chromium_select_elements);
    built.register_fn("__chromium-image-list", chromium_image_list);
    built.register_fn("__chromium-select-image", chromium_select_image);
    built.register_fn("__chromium-screenshot", chromium_screenshot);
    built.register_fn("__chromium-select-tab-index", chromium_select_tab_index);
    built.register_fn("__chromium-push-motion", chromium_push_motion);
    built.register_fn("__chromium-pop-motion", chromium_pop_motion);
    built.register_fn("__chromium-click-link", chromium_click_link);
    built.register_fn("__chromium-scroll-window", chromium_scroll_window);
    built.register_fn("__chromium-status", chromium_status_val);
    built.register_fn("__chromium-tabs", chromium_tabs_val);
    built.register_fn("__chromium-tab-list", chromium_tab_list_val);
    built.register_fn("__chromium-cached-images", chromium_cached_images_val);
    built.register_fn("__model-push-state", |s: String| { teke::decision_manager::push_state(s); true });
    built.register_fn("__model-pop-state", || { teke::decision_manager::pop_state(); true });
    built.register_fn("__model-current-state", || teke::decision_manager::current_state().unwrap_or_default());
    built.register_fn("__model-believes", model_believes);
    built.register_fn("__model-status", |path: String| crate::model_note::status(&path));
    built.register_fn("__model-load!", |path: String, after: String| {
        may_act("model:load!")?;
        crate::model_note::load_later(&path, &after).map_err(chromium_err)
    });
    built.register_fn("__model-unload!", |path: String| {
        may_act("model:unload!")?;
        crate::model_note::unload(&path);
        steel::rvals::Result::Ok(true)
    });
    built.register_fn("__chart-build", chart_build_val);
    run(&mut built, PRELUDE)?;
    Ok(built)
}

/// What a copy runs before anything else: the prelude was run with no note in scope.
const SCOPE: &str = "(set! *self* (__note-in-scope))";

/// A thread that runs scripts. Steel engines cannot cross threads, so it keeps a template of its own. Each session runs
/// in a copy of it (about 1 ms), which is dropped when the session ends, with whatever its scripts defined.
fn worker(jobs: std::sync::mpsc::Receiver<Job>) {
    let template = template();
    let mut engine: Option<Engine> = None;
    for job in jobs {
        let reply = match &job {
            Job::End => {
                engine = None;
                continue;
            }
            Job::Begin { reply, .. }
            | Job::Eval { reply, .. }
            | Job::EvalComponent { reply, .. }
            | Job::Inspect { reply, .. }
            | Job::Expand { reply, .. } => reply.clone(),
        };
        let _ = reply.send(Msg::Started);
        CURRENT.with(|c| *c.borrow_mut() = Some(reply.clone()));
        crate::html::reset_count();
        let out: Result<Shown, String> = match job {
            Job::Begin { global_sources, .. } => {
                engine = None;
                match &template {
                    Ok(template) => {
                        let mut fresh = template.isolated_clone();
                        let _ = reply.send(Msg::Controller(fresh.get_thread_state_controller()));
                        let mut r = run(&mut fresh, SCOPE).map(|_| Shown::Text(String::new()));
                        if r.is_ok() && !global_sources.is_empty() {
                            // `GlobalScripts` already extracted tags/styles; silence `Msg::Defined`/`Msg::Styled` here.
                            CURRENT.with(|c| *c.borrow_mut() = None);
                            for src in global_sources {
                                if let Err(e) = run(&mut fresh, &crate::dialect::rewrite(&src)) {
                                    r = Err(e);
                                    break;
                                }
                            }
                            CURRENT.with(|c| *c.borrow_mut() = Some(reply.clone()));
                        }
                        engine = r.is_ok().then_some(fresh);
                        r
                    }
                    Err(why) => Err(why.clone()),
                }
            }
            Job::Eval { source, acts, .. } => match engine.as_mut() {
                Some(e) => {
                    let _acting = Acting::new(acts);
                    run(e, &crate::dialect::rewrite(&source)).map(shown)
                }
                None => Err("the scripts of this page were stopped".into()),
            },
            Job::EvalComponent { source, .. } => match engine.as_mut() {
                Some(e) => run(e, COMPONENT_PRELUDE).and_then(|_| run(e, &crate::dialect::rewrite(&source))).and_then(|v| {
                    let ids = e.call_function_by_name_with_args("__component-notes", vec![v.clone()]).map_err(|err| err.to_string())?;
                    let text = |s: String| serde_json::json!({ "text": s }).to_string();
                    Ok(match ids {
                        SteelVal::ListV(ids) => {
                            let ids: Vec<String> = ids.iter().map(|i| match i {
                                SteelVal::StringV(s) => s.to_string(),
                                other => other.to_string(),
                            }).collect();
                            Shown::Text(serde_json::json!({ "notes": ids }).to_string())
                        }
                        _ => match shown(v) {
                            Shown::Text(t) => Shown::Text(text(t)),
                            page => page,
                        },
                    })
                }),
                None => Err("the scripts of this page were stopped".into()),
            },
            Job::Inspect { setup, source, acts, .. } => match engine.as_mut() {
                Some(e) => {
                    // only this engine, which is used once and then let go, can ask for writes
                    e.register_fn("__edit", edit_request);
                    e.register_fn("__chat", chat_request);
                    e.register_fn("__make-note", make_note);
                    e.register_fn("__def-thumbnail", define_thumbnail);
                    e.register_fn("__chat_get", |id: String| {
                        let (kind, text) = crate::chat_jobs::report(&id);
                        vec![kind.to_string(), text]
                    });
                    e.register_fn("__chat_why", |id: String| crate::chat_jobs::why(&id));
                    e.register_fn("__chat_cancel", |id: String| crate::chat_jobs::cancel(&id));
                    e.register_fn("rana", |text: String| crate::html::NodeVal(crate::markup::parse_full(&text).tree));
                    // `setup` runs as a program of its own first, so what the input defines may redefine what it defined
                    run(e, PROMPT_PRELUDE)
                        .and_then(|_| if setup.trim().is_empty() { Ok(SteelVal::Void) } else { run(e, &crate::dialect::rewrite(&setup)) })
                        .inspect(|_| {
                            // what the prelude printed is not the input's
                            let _ = reply.send(Msg::OutputClear);
                        })
                        .and_then(|_| {
                            // the input may act; `setup`, which runs before every input, may not
                            let _acting = Acting::new(acts);
                            run(e, &crate::dialect::rewrite(&source))
                        })
                        .map(|v| {
                            let (log, note) = echo(&v);
                            let _ = reply.send(Msg::NoteText(note, crate::html::as_node(&v).is_some(), matches!(v, SteelVal::SymbolV(_))));
                            Shown::Text(log)
                        })
                }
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

/// Workers that are idle. A session takes one and gives it back.
struct Pool {
    idle: Vec<Sender<Job>>,
    /// Counts the vaults opened and closed, so a worker taken in one is not given back in another.
    vault: u64,
}

static POOL: std::sync::Mutex<Pool> = std::sync::Mutex::new(Pool { idle: Vec::new(), vault: 0 });

fn spawn_worker() -> Sender<Job> {
    let (tx, rx) = channel();
    std::thread::spawn(move || worker(rx));
    tx
}

impl Pool {
    /// A worker, and the vault count it was taken at.
    fn take(&mut self) -> (Sender<Job>, u64) {
        (self.idle.pop().unwrap_or_else(spawn_worker), self.vault)
    }

    /// Give a worker back. It ends, as nothing holds it, if the vault has changed since.
    fn give(&mut self, worker: Sender<Job>, vault: u64) {
        if worker.send(Job::End).is_ok() && self.vault == vault {
            self.idle.push(worker);
        }
    }

    /// Let go of every worker, those in use too.
    fn forget(&mut self) {
        self.vault += 1;
        self.idle.clear();
    }

    /// Have a worker ready, so building its engine is not paid for by the first script.
    fn warm(&mut self) {
        if self.idle.is_empty() {
            self.idle.push(spawn_worker());
        }
    }
}

/// Let go of every worker that has run in the vault that was open, and of what is kept of its global
/// scripts. For when a vault is opened or closed: what one vault's scripts made must not be there for the next.
pub fn forget_vault() {
    let mut pool = POOL.lock().unwrap();
    pool.forget();
    pool.warm();
    drop(pool);
    if let Ok(mut cached) = GLOBAL_CACHE.write() {
        *cached = None;
    }
}

/// Start a worker ahead of the first script.
pub fn warm() {
    POOL.lock().unwrap().warm();
}

/// How many vaults have been opened and closed.
#[cfg(test)]
pub fn vaults_forgotten() -> u64 {
    POOL.lock().unwrap().vault
}

/// Whether a script cannot define or change a name, as a formula may not. This reads the text a word at a
/// time, and is cautious: any word that is `define...`, `def` or `def-...` (as `def-xml` and `def-css`), `set!`,
/// `struct`, `eval`, `syntax...`, `macro`, `import`, `require` or `load` counts, even inside a string. A word that
/// only contains one, like `default`, does not.
pub fn is_pure(source: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || "-_!?*<>=/+".contains(c);
    !source.split(|c: char| !word(c)).any(|w| {
        w == "def" || w.starts_with("def-") || w.starts_with("define") || w.starts_with("syntax")
            || matches!(w, "set!" | "struct" | "eval" | "macro" | "import" | "require" | "load")
    })
}

/// Cached global script declarations (`coqui:global-script-decl` = true).
#[derive(Debug, Clone, Default)]
pub struct GlobalScripts {
    /// Non-zero hash of `sources` when non-empty; 0 means no global scripts.
    pub version: u64,
    pub sources: Vec<String>,
    pub tags: std::collections::HashMap<String, (String, bool)>,
    pub inline_tags: std::collections::HashSet<String>,
    pub styles: Vec<(String, String)>,
    pub tools: Vec<ToolDef>,
}

static GLOBAL_CACHE: std::sync::RwLock<Option<std::sync::Arc<GlobalScripts>>> = std::sync::RwLock::new(None);

/// The inline tags of the global scripts last built.
pub fn global_inline() -> std::collections::HashSet<String> {
    GLOBAL_CACHE.read().ok().and_then(|g| g.as_ref().map(|g| g.inline_tags.clone())).unwrap_or_default()
}

/// Build or reuse cached `GlobalScripts` from ordered `<script>` sources.
/// Safe for concurrent reads (`RwLock::read`); updates atomically on change.
pub fn global_scripts_from_sources(sources: Vec<String>) -> std::sync::Arc<GlobalScripts> {
    use std::hash::{Hash, Hasher};
    if sources.is_empty() {
        return std::sync::Arc::new(GlobalScripts::default());
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    sources.hash(&mut hasher);
    let version = hasher.finish().max(1);

    if let Ok(guard) = GLOBAL_CACHE.read() {
        if let Some(cached) = guard.as_ref() {
            if cached.version == version && cached.sources == sources {
                return std::sync::Arc::clone(cached);
            }
        }
    }

    // Evaluate with NoVault so top-level global scripts cannot bake in private vault data.
    let mut session = Session::new_plain(&crate::markup::NoVault, None);
    for src in &sources {
        let _ = session.eval(src);
    }
    let inline_tags = session
        .tags
        .iter()
        .filter_map(|(tag, (_, inline))| inline.then(|| tag.clone()))
        .collect();
    let built = std::sync::Arc::new(GlobalScripts {
        version,
        sources,
        tags: std::mem::take(&mut session.tags),
        inline_tags,
        styles: std::mem::take(&mut session.styles),
        tools: std::mem::take(&mut session.tools),
    });
    if let Ok(mut guard) = GLOBAL_CACHE.write() {
        *guard = Some(std::sync::Arc::clone(&built));
    }
    built
}

/// The scripts of one note on one page. They share one engine, so a definition in one script is there
/// for the scripts after it, and for the tags it defines wherever the note's prose uses them. The
/// engine is made when the first script runs, and kept until the page is done. Another note, one
/// included here for instance, has a session and an engine of its own. The note in scope is `*self*`.
///
/// A script that outruns the limit is stopped (see `exchange`), and the engine is let go: the
/// note's later scripts say so instead of running.
pub struct Session<'v> {
    vault: &'v dyn Vault,
    scope: Option<String>,
    /// What the note in scope was given when it was transcluded.
    params: Params,
    global_sources: Vec<String>,
    /// The note's engine, once a script has needed it.
    worker: Option<Sender<Job>>,
    /// The vault count the worker was taken at.
    taken_at: u64,
    /// Why there is no engine, when there is not: it could not start, or a script outran the limit.
    lost: Option<String>,
    /// How to stop the engine, if a script has to be stopped.
    controller: Option<steel::steel_vm::ThreadStateController>,
    /// Tags defined, and the function that renders each.
    tags: std::collections::HashMap<String, (String, bool)>,
    /// Tags the script now running is defining.
    defining: Vec<(String, String, bool)>,
    /// The style rules the note's scripts wrote: the class, and its declarations.
    styles: Vec<(String, String)>,
    /// Tools declared via `def-tool`.
    tools: Vec<ToolDef>,
    /// What the RANA prompt asked the app to run.
    /// The writes the prompt asked for.
    edits: Vec<crate::writes::Request>,
    /// What the last input of the prompt gives, as it goes in the scratch note.
    note_text: String,
    /// Whether the last input's value was a page (a node), whose note text is markup, not escaped prose.
    note_is_page: bool,
    /// Whether it was a symbol.
    note_is_symbol: bool,
    chats: Vec<ChatCall>,
    /// The events it asked for, in order.
    events: Vec<crate::events::Event>,
    /// What the input printed, and whether it printed more than `MAX_OUTPUT`.
    output: String,
    output_cut: bool,
    /// The titles `coqui:make-note` has taken in this input.
    claimed: Vec<String>,
    /// Whether what it runs may act (see `may_act`), and whether something did.
    acts: bool,
    acted: bool,
    limit: Duration,
}

impl<'v> Session<'v> {
    fn new_plain(vault: &'v dyn Vault, scope: Option<&str>) -> Self {
        Session {
            vault,
            scope: scope.map(str::to_string),
            params: PARAMS.with(|p| p.borrow().clone()),
            global_sources: Vec::new(),
            worker: None,
            taken_at: 0,
            lost: None,
            controller: None,
            tags: Default::default(),
            defining: Vec::new(),
            styles: Vec::new(),
            tools: Vec::new(),
            edits: Vec::new(),
            note_text: String::new(),
            note_is_page: false,
            note_is_symbol: false,
            chats: Vec::new(),
            events: Vec::new(),
            output: String::new(),
            output_cut: false,
            claimed: Vec::new(),
            acts: false,
            acted: false,
            limit: Duration::from_secs(2),
        }
    }

    pub fn new(vault: &'v dyn Vault, scope: Option<&str>) -> Self {
        let global = vault.global_scripts();
        Session {
            vault,
            scope: scope.map(str::to_string),
            params: PARAMS.with(|p| p.borrow().clone()),
            global_sources: global.sources.clone(),
            worker: None,
            taken_at: 0,
            lost: None,
            controller: None,
            tags: global.tags.clone(),
            defining: Vec::new(),
            styles: global.styles.clone(),
            tools: global.tools.clone(),
            edits: Vec::new(),
            note_text: String::new(),
            note_is_page: false,
            note_is_symbol: false,
            chats: Vec::new(),
            events: Vec::new(),
            output: String::new(),
            output_cut: false,
            claimed: Vec::new(),
            acts: false,
            acted: false,
            limit: Duration::from_secs(2),
        }
    }

    /// Give the worker back.
    fn finish(&mut self, worker: Sender<Job>) {
        POOL.lock().unwrap().give(worker, self.taken_at);
    }

    /// The note's engine, made now if no script has needed it yet.
    fn engine(&mut self) -> Result<Sender<Job>, String> {
        // the one way to an engine, so in safe mode nothing runs, whoever asks
        if self.vault.safe_mode() {
            return Err(SAFE_MODE.into());
        }
        if let Some(why) = &self.lost {
            return Err(why.clone());
        }
        if let Some(worker) = &self.worker {
            return Ok(worker.clone());
        }
        let (worker, taken_at) = POOL.lock().unwrap().take();
        self.taken_at = taken_at;
        let global_sources = self.global_sources.clone();
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Begin {
            global_sources,
            reply,
        });
        if gave_up {
            let why = "the scripts of this note were stopped: one took too long".to_string();
            self.lost = Some(why.clone());
            return Err(out.err().unwrap_or(why));
        }
        if let Err(why) = out {
            self.finish(worker);
            self.lost = Some(why.clone());
            return Err(why);
        }
        self.worker = Some(worker.clone());
        Ok(worker)
    }

    /// Run a script in the note's engine.
    pub fn eval(&mut self, source: &str) -> Result<Shown, String> {
        let worker = self.engine()?;
        self.defining.clear();
        let (source, acts) = (source.to_string(), self.acts);
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Eval { source, acts, reply });
        self.worker_after(gave_up);
        for (tag, func, inline) in self.defining.drain(..) {
            self.tags.insert(tag, (func, inline));
        }
        out
    }

    /// Run `source` and give back the value Steel sees, as Steel writes it (`"hi"` keeps its quotes, a node is not drawn).
    pub fn inspect(&mut self, setup: &str, source: &str) -> Result<String, String> {
        self.edits.clear();
        self.note_text.clear();
        self.note_is_page = false;
        self.note_is_symbol = false;
        self.chats.clear();
        self.events.clear();
        self.output.clear();
        self.output_cut = false;
        self.claimed.clear();
        self.acted = false;
        let worker = self.engine()?;
        let (setup, source, acts) = (setup.to_string(), source.to_string(), self.acts);
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Inspect { setup, source, acts, reply });
        self.worker_after(gave_up);
        out.map(|s| match s {
            Shown::Text(t) => t,
            Shown::Page(_) => unreachable!("inspect never builds a page"),
        })
    }

    /// The engine is let go when a script outran the limit: it is stuck, and cannot be stopped.
    fn worker_after(&mut self, gave_up: bool) {
        if gave_up {
            self.worker = None;
            self.controller = None;
            self.defining.clear();
            self.lost = Some("the scripts of this note were stopped: one took too long".into());
        }
    }

    /// The style rules the scripts so far have written.
    pub fn styles(&self) -> &[(String, String)] {
        &self.styles
    }

    /// Whether a script of this page has defined this tag.
    pub fn defines(&self, tag: &str) -> bool {
        self.tags.contains_key(tag)
    }

    pub fn is_inline(&self, tag: &str) -> bool {
        self.tags.get(tag).is_some_and(|(_, inline)| *inline)
    }

    /// The nodes a defined tag gives for this body and these attributes.
    pub fn expand(&mut self, tag: &str, attrs: Vec<(String, String)>, children: Vec<Node>) -> Result<Shown, String> {
        let Some((func, _)) = self.tags.get(tag).cloned() else { return Err(format!("no tag `{tag}` is defined")) };
        let worker = self.engine()?;
        let (out, gave_up) = self.exchange(&worker, move |reply| Job::Expand { func, attrs, children, reply });
        self.worker_after(gave_up);
        out
    }

    /// Send a job and answer what it asks of the vault until it is done. The flag says it outran
    /// the limit, so the engine is lost: it is stopped (Steel's thread state controller makes the
    /// running script fail at its next safepoint), and its thread ends once its channel is dropped.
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
                Ok(Msg::Controller(c)) => self.controller = Some(c),
                Ok(Msg::Defined(tag, func, inline)) => self.defining.push((tag, func, inline)),
                Ok(Msg::ToolDefined(def)) => {
                    self.tools.retain(|t| t.name != def.name);
                    self.tools.push(def);
                }
                Ok(Msg::Styled(class, decls)) => self.styles.push((class, decls)),
                Ok(Msg::Edit(request)) => self.edits.push(request),
                Ok(Msg::NoteText(text, page, symbol)) => {
                    self.note_text = text;
                    self.note_is_page = page;
                    self.note_is_symbol = symbol;
                }
                Ok(Msg::Chat(call)) => self.chats.push(call),
                Ok(Msg::Event(event)) => self.events.push(event),
                Ok(Msg::Acted) => self.acted = true,
                Ok(Msg::Claim(wanted, reply)) => {
                    let taken = |t: &str| self.claimed.iter().any(|c| c == t) || self.vault.load(t).is_some();
                    let got = match wanted.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                        Some(t) if taken(t) => Err(format!("a note titled \"{t}\" already exists")),
                        Some(t) => Ok(t.to_string()),
                        None => {
                            let mut title = crate::note::UNTITLED.to_string();
                            let mut n = 0;
                            while taken(&title) {
                                n += 1;
                                title = format!("{}/{n}", crate::note::UNTITLED);
                            }
                            Ok(title)
                        }
                    };
                    if let Ok(t) = &got {
                        self.claimed.push(t.clone());
                    }
                    let _ = reply.send(got);
                }
                Ok(Msg::OutputClear) => {
                    self.output.clear();
                    self.output_cut = false;
                    self.events.clear();
                }
                Ok(Msg::Output(text)) => {
                    if !self.output_cut {
                        let room = MAX_OUTPUT.saturating_sub(self.output.len());
                        if text.len() <= room {
                            self.output.push_str(&text);
                        } else {
                            let mut at = room;
                            while !text.is_char_boundary(at) {
                                at -= 1;
                            }
                            self.output.push_str(&text[..at]);
                            self.output_cut = true;
                        }
                    }
                }
                Ok(Msg::Select(q, reply)) => {
                    let found = self.vault.select(&q).map(|notes| notes.into_iter().filter(|n| self.vault.visible(&n.id)).collect());
                    let _ = reply.send(found);
                }
                Ok(Msg::Edges(id, back, reply)) => {
                    let _ = reply.send(self.edge_titles(&id, back));
                }
                Ok(Msg::VisibleTags(tags, reply)) => {
                    let shown = tags.into_iter().filter(|t| self.vault.tag_visible(t)).collect();
                    let _ = reply.send(shown);
                }
                Ok(Msg::Cell(id, key, reply)) => {
                    let _ = reply.send(crate::markup::cell(self.vault, &id, &key));
                }
                Ok(Msg::ImportImage { title_hint, mime_hint, source_url, page_url, bytes, reply }) => {
                    let res = self.vault.import_image(&title_hint, mime_hint.as_deref(), &source_url, page_url.as_deref(), &bytes);
                    let _ = reply.send(res);
                }
                Ok(Msg::Param(name, reply)) => {
                    let _ = reply.send(self.params.iter().find(|(n, _)| *n == name).map(|(_, v)| v.clone()));
                }
                Ok(Msg::Load(title, reply)) => {
                    let id = match title {
                        None => self.scope.clone(),
                        Some(t) => self.vault.load(&t).map(|l| l.id),
                    };
                    // a note the asker may not see is not there
                    let _ = reply.send(id.filter(|id| self.vault.visible(id)).and_then(|id| self.vault.note_data(&id)));
                }
                Err(_) => return (Err(self.stop(&rx)), true),
            }
        }
    }

    /// The titles of the notes a note is linked to or from, as the asker may see them.
    fn edge_titles(&self, id: &str, back: bool) -> Vec<String> {
        if !self.vault.visible(id) {
            return vec![];
        }
        let mut titles: Vec<String> = Vec::new();
        for e in self.vault.edges(id, back) {
            if e.id.as_deref().is_none_or(|n| self.vault.visible(n)) && !titles.contains(&e.title) {
                titles.push(e.title);
            }
        }
        titles
    }

    /// Stop the engine whose script outran the limit, and say whether it did stop. A script waiting
    /// for the vault is answered with nothing, so that it too can reach a safepoint.
    fn stop(&mut self, rx: &std::sync::mpsc::Receiver<Msg>) -> String {
        let Some(controller) = self.controller.take() else { return "the script took too long".into() };
        controller.interrupt();
        let end = Instant::now() + Duration::from_secs(1);
        while let Ok(msg) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if matches!(msg, Msg::Done(_)) {
                return "the script took too long and was stopped".into();
            }
        }
        "the script took too long".into()
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.finish(worker);
        }
    }
}

/// What anything that would run a script is told in safe mode.
pub const SAFE_MODE: &str = "scripts are off in safe mode";

/// Run one script on its own, for the note in scope, to show what it gives: it may not act (see `may_act`).
pub fn eval(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Shown, String> {
    eval_with("", source, vault, scope, false)
}

/// As `eval`, for what a person asked to run once: it may act.
pub fn eval_acting(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Shown, String> {
    eval_with("", source, vault, scope, true)
}

/// As `eval_acting`, after running `setup` (a REPL's header and prelude, which may not act) on the same session.
pub fn eval_acting_with_setup(setup: &str, source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Shown, String> {
    eval_with(setup, source, vault, scope, true)
}

fn eval_with(setup: &str, source: &str, vault: &dyn Vault, scope: Option<&str>, acts: bool) -> Result<Shown, String> {
    let has_setup = !setup.trim().is_empty();
    let mut session = Session::new(vault, scope);
    if source.contains("model:") || setup.contains("model:") {
        session.limit = Duration::from_secs(30);
    } else if source.contains("chromium:") || setup.contains("chromium:") {
        session.limit = Duration::from_secs(15);
    }
    if has_setup {
        session.eval(setup)?;
    }
    session.acts = acts;
    session.eval(source)
}

/// What a component's note gives when its text is run: the notes it found, or what any script shows.
#[derive(Debug)]
pub enum Given {
    Notes(Vec<String>),
    Shown(Shown),
}

/// Turns what a component's note gives into note ids, when it is a list of notes.
const COMPONENT_PRELUDE: &str = r##"
(define (__all-notes? v) (cond [(null? v) #t] [(__note? (car v)) (__all-notes? (cdr v))] [else #f]))
(define (__component-notes v) (if (and (list? v) (__all-notes? v)) (map __note-id v) #f))
"##;

/// Run the text of a component's note (see component/): a list of notes, as `(note-query :tag "pinned")` gives, is
/// those notes; anything else is shown as a script's value is.
pub fn eval_component(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Given, String> {
    run_component(&mut Session::new(vault, scope), source)
}

/// Run the texts of several component notes, `(note id, text)`, each for its own note, as `eval_component` does.
pub fn eval_components(scripts: &[(String, String)], vault: &dyn Vault) -> Vec<Result<Given, String>> {
    scripts.iter().map(|(id, source)| eval_component(source, vault, Some(id))).collect()
}

fn run_component(session: &mut Session, source: &str) -> Result<Given, String> {
    let worker = session.engine()?;
    let source = source.to_string();
    let (out, gave_up) = session.exchange(&worker, move |reply| Job::EvalComponent { source, reply });
    session.worker_after(gave_up);
    match out? {
        Shown::Text(json) => {
            let v: serde_json::Value = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            match (v.get("notes"), v.get("text")) {
                (Some(ids), _) => Ok(Given::Notes(serde_json::from_value(ids.clone()).map_err(|e| e.to_string())?)),
                (_, Some(t)) => Ok(Given::Shown(Shown::Text(t.as_str().unwrap_or_default().to_string()))),
                _ => Err("a component's script gave nothing readable".into()),
            }
        }
        page => Ok(Given::Shown(page)),
    }
}

fn skip_ws_and_comments(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
        } else if b == b';' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'#' && bytes.get(i + 1) == Some(&b'|') {
            let mut depth = 1usize;
            i += 2;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'#' && bytes.get(i + 1) == Some(&b'|') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'|' && bytes.get(i + 1) == Some(&b'#') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
        } else {
            break;
        }
    }
    i
}

fn sexpr_end(src: &str, start: usize) -> Result<usize, String> {
    let bytes = src.as_bytes();
    let Some(&first) = bytes.get(start) else {
        return Ok(start);
    };
    if first == b'\'' || first == b'`' {
        let next = skip_ws_and_comments(bytes, start + 1);
        return sexpr_end(src, next);
    }
    if first == b'(' || first == b'[' {
        let close = if first == b'(' { b')' } else { b']' };
        let mut i = start + 1;
        loop {
            i = skip_ws_and_comments(bytes, i);
            if i >= bytes.len() {
                return Err("a query has an unclosed '('".into());
            }
            if bytes[i] == close {
                return Ok(i + 1);
            }
            i = sexpr_end(src, i)?;
        }
    }
    if first == b'"' {
        let mut i = start + 1;
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => return Ok(i + 1),
                _ => i += 1,
            }
        }
        return Err("a query has an unclosed string".into());
    }
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || matches!(b, b'(' | b')' | b'[' | b']' | b'"' | b';') {
            break;
        }
        i += 1;
    }
    Ok(i)
}

fn split_top_forms(src: &str) -> Result<Vec<(usize, usize)>, String> {
    let bytes = src.as_bytes();
    let mut forms = Vec::new();
    let mut i = skip_ws_and_comments(bytes, 0);
    while i < bytes.len() {
        let end = sexpr_end(src, i)?;
        forms.push((i, end));
        i = skip_ws_and_comments(bytes, end);
    }
    Ok(forms)
}

fn split_list_items(form: &str) -> Result<Vec<&str>, String> {
    let trimmed = form.trim();
    if !((trimmed.starts_with('(') && trimmed.ends_with(')')) || (trimmed.starts_with('[') && trimmed.ends_with(']'))) {
        return Err("sidebar: expected a list".into());
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let spans = split_top_forms(inner)?;
    Ok(spans.into_iter().map(|(s, e)| &inner[s..e]).collect())
}

fn parse_query_token(raw: &str) -> Result<SteelVal, String> {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix('\'') {
        let rest = rest.trim_start();
        if (rest.starts_with('(') && rest.ends_with(')')) || (rest.starts_with('[') && rest.ends_with(']')) {
            return parse_query_list(rest);
        }
        return Ok(SteelVal::SymbolV(rest.into()));
    }
    if (t.starts_with('(') && t.ends_with(')')) || (t.starts_with('[') && t.ends_with(']')) {
        return parse_query_list(t);
    }
    if t.starts_with('"') && t.ends_with('"') && t.len() >= 2 {
        let inner = &t[1..t.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        return Ok(SteelVal::StringV(out.into()));
    }
    if matches!(t, "#t" | "#true" | "true") {
        return Ok(SteelVal::BoolV(true));
    }
    if matches!(t, "#f" | "#false" | "false") {
        return Ok(SteelVal::BoolV(false));
    }
    if let Some(kw) = t.strip_prefix("#:").or_else(|| t.strip_prefix(':')) {
        return Ok(SteelVal::SymbolV(format!("#:{kw}").into()));
    }
    if let Ok(i) = t.parse::<isize>() {
        return Ok(SteelVal::IntV(i));
    }
    if let Ok(n) = t.parse::<f64>() {
        if n.is_finite() {
            return Ok(SteelVal::NumV(n));
        }
    }
    let mapped = match t {
        "q:and" => "and",
        "q:or" => "or",
        "q:not" => "not",
        other => other,
    };
    Ok(SteelVal::SymbolV(mapped.into()))
}

fn parse_query_list(raw: &str) -> Result<SteelVal, String> {
    let items = split_list_items(raw)?;
    let mut vals = Vec::with_capacity(items.len());
    for item in items {
        vals.push(parse_query_token(item)?);
    }
    Ok(SteelVal::ListV(vals.into()))
}

/// Parse a `note-query` query expression string (such as `:tag "appointment"` or
/// `'(or (:tag "event") (:has :scheduled))`) directly into a `Query`.
pub fn parse_query_source(src: &str) -> Result<Query, String> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return Ok(Query::default());
    }
    let spans = split_top_forms(trimmed)?;
    let forms: Vec<&str> = spans.into_iter().map(|(s, e)| trimmed[s..e].trim()).collect();
    if forms.len() == 1 {
        let f = forms[0];
        if (f.starts_with('(') && f.ends_with(')')) || (f.starts_with('[') && f.ends_with(']')) {
            let items = split_list_items(f)?;
            if items.first().copied() == Some("note-query") {
                let start = if items.get(1).copied() == Some("*all-notes*") { 2 } else { 1 };
                let mut vals = Vec::new();
                for item in &items[start..] {
                    vals.push(parse_query_token(item)?);
                }
                return parse_query(&vals);
            }
        }
    }
    let mut vals = Vec::with_capacity(forms.len());
    for f in forms {
        vals.push(parse_query_token(f)?);
    }
    parse_query(&vals)
}

/// Run one input of the RANA prompt: the value Steel sees, as Steel writes it.
/// What one input of the prompt gave.
#[derive(Debug, PartialEq)]
pub struct Inspected {
    /// The value Steel sees, as Steel writes it.
    pub value: String,
    /// The writes it asked for, in order.
    pub edits: Vec<crate::writes::Request>,
    /// What goes in the scratch note: the value as note text, or nothing.
    pub note: String,
    /// Whether the value was a page, so `note` is markup.
    pub page: bool,
    /// Whether the value was a symbol.
    pub symbol: bool,
    /// What the input printed with `display` and its kin, and whether it printed more than `MAX_OUTPUT`.
    pub output: String,
    pub output_cut: bool,
    /// The chats it asked for, in order.
    pub chats: Vec<ChatCall>,
    /// The events it asked for (`(display :toast ...)`), in order.
    pub events: Vec<crate::events::Event>,
    /// Whether it acted on the browser or the vault (see `may_act`).
    pub acted: bool,
}

/// The engine is never a shared one, so the writes exist here and in no note's scripts.
/// `setup` is run first as a program of its own (a REPL note's header and prelude), then `source`.
/// It may not act (see `may_act`): this is for trying something out.
pub fn inspect(setup: &str, source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Inspected, String> {
    inspect_with(setup, source, vault, scope, false)
}

/// As `inspect`, for an input a person ran: `source` may act, and `setup` may not.
pub fn inspect_acting(setup: &str, source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Inspected, String> {
    inspect_with(setup, source, vault, scope, true)
}

fn inspect_with(setup: &str, source: &str, vault: &dyn Vault, scope: Option<&str>, acts: bool) -> Result<Inspected, String> {
    let mut session = Session::new(vault, scope);
    session.acts = acts;
    if source.contains("model:") || setup.contains("model:") {
        session.limit = Duration::from_secs(30);
    } else if source.contains("chromium:") || setup.contains("chromium:") {
        session.limit = Duration::from_secs(15);
    }
    let value = session.inspect(setup, source)?;
    Ok(Inspected { value, edits: std::mem::take(&mut session.edits), note: std::mem::take(&mut session.note_text), page: session.note_is_page, symbol: session.note_is_symbol, chats: std::mem::take(&mut session.chats), events: std::mem::take(&mut session.events), output: std::mem::take(&mut session.output), output_cut: session.output_cut, acted: session.acted })
}

/// Evaluate a Scheme tool call expression, returning its literal payload (text or HTML) and any queued writes.
pub fn eval_tool(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<(String, Vec<crate::writes::Request>), String> {
    let mut session = Session::new(vault, scope);
    session.acts = true;
    if source.contains("model:") {
        session.limit = Duration::from_secs(30);
    } else if source.contains("chromium:") {
        session.limit = Duration::from_secs(15);
    }
    let output = match session.eval(source)? {
        Shown::Text(t) => t,
        Shown::Page(node) => crate::node::to_html(&node),
    };
    Ok((output, std::mem::take(&mut session.edits)))
}

/// Parse `zip=04462, city="New York"` into `[("zip", "04462"), ("city", "New York")]`.
pub fn parse_tool_call_args(raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = raw.trim();
    while !rest.is_empty() {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        if rest.is_empty() {
            break;
        }
        let Some(eq) = rest.find('=') else {
            break;
        };
        let key = rest[..eq].trim();
        if key.is_empty() || key.contains(char::is_whitespace) {
            break;
        }
        let after_eq = rest[eq + 1..].trim_start();
        let (val, next) = if let Some(quote) = after_eq.chars().next().filter(|&c| c == '"' || c == '\'') {
            let mut end = None;
            let mut escaped = false;
            for (idx, ch) in after_eq[1..].char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                } else if ch == quote {
                    end = Some(1 + idx);
                    break;
                }
            }
            if let Some(e) = end {
                (after_eq[1..e].replace("\\\"", "\"").replace("\\\\", "\\"), &after_eq[e + 1..])
            } else {
                (after_eq[1..].to_string(), "")
            }
        } else {
            let end = after_eq
                .find(|c: char| c.is_whitespace() || c == ',')
                .unwrap_or(after_eq.len());
            (after_eq[..end].to_string(), &after_eq[end..])
        };
        out.push((key.to_string(), val));
        rest = next;
    }
    out
}

fn scheme_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Format `(fn_name :k1 "v1" :k2 "v2")` for Coqui's Scheme dialect.
pub fn build_scheme_tool_call(fn_name: &str, args: &[(String, String)]) -> String {
    let mut parts = vec![fn_name.to_string()];
    for (k, v) in args {
        parts.push(format!(":{k}"));
        parts.push(scheme_quote(v));
    }
    format!("({})", parts.join(" "))
}

/// Invoke a globally declared `def-tool` by name with string `key=val` arguments.
pub fn run_tool_call(
    tool_name: &str,
    args: &[(String, String)],
    vault: &dyn Vault,
    scope: Option<&str>,
) -> Result<(String, Vec<crate::writes::Request>), String> {
    let global = vault.global_scripts();
    let tool = global
        .tools
        .iter()
        .find(|t| t.name == tool_name)
        .ok_or_else(|| format!("unknown tool `{tool_name}`"))?;
    let call_src = build_scheme_tool_call(&tool.fn_name, args);
    eval_tool(&call_src, vault, scope)
}

/// How a result reads on the page: nodes as a page, a string as itself, anything else as Scheme writes it.
fn shown(v: SteelVal) -> Shown {
    if let Some(node) = crate::html::as_node(&v) {
        return Shown::Page(node);
    }
    if let Ok(m) = <crate::html::Markup as steel::rvals::FromSteelVal>::from_steelval(&v) {
        return Shown::Text(m.text);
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

    #[test]
    fn scheme_model_believes_and_relevant_end_to_end() {
        let path = teke::decision_manager::resolve_model_path("");
        if !path.is_file() {
            eprintln!("skipping live Scheme decision test: {} not found", path.display());
            return;
        }
        let conn = crate::db::open_scratch().unwrap();
        let vault = crate::note::ConnVault::new(&conn);

        // 1. Noul with :score threshold -> #t
        let cal = crate::script::eval(
            r#"(model:believes "Is attendance for this meeting likely to be low?"
                 :state "{\"app\": \"Calendar\", \"event\": \"Team sync\", \"invitees\": 14, \"accepted\": 3}"
                 :score 0.80)"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(cal, crate::script::Shown::Text("#true".into()));

        // 2. Choice with :given pairs -> plist starting with "ask_user" when filtered by :score 0.55
        let choice = crate::script::eval(
            r#"(car (model:believes "What should the assistant do next?"
                 :state "The user said: 'Write a reply to Bob with the Q3 report attached, but let me check it before it goes out.' The draft is written and the report is attached."
                 :given '(("send" . "press Send now")
                          ("ask_user" . "ask the user to review the draft")
                          ("discard" . "delete the draft"))
                 :score 0.55))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(choice, crate::script::Shown::Text("ask_user".into()));

        // 3. model:relevant? branching sugar: on-topic passes, off-topic returns #f
        let on_topic = crate::script::eval(
            r#"(if (model:relevant? "Local grocery store announces 50% off fresh produce and dairy this weekend."
                     :topics '("news about trump" "crypto currency scandal" "grocery deals")
                     :score 0.55)
                   "matched"
                   "nope")"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(on_topic, crate::script::Shown::Text("matched".into()));

        let off_topic = crate::script::eval(
            r#"(if (model:relevant? "How to prune rose bushes in early spring for healthier blooms."
                     :topics '("news about trump" "crypto currency scandal" "grocery deals")
                     :score 0.55)
                   "matched"
                   "nope")"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(off_topic, crate::script::Shown::Text("nope".into()));

        // 4. model:with-state shares cached state across multiple calls
        let with_state = crate::script::eval(
            r#"(model:with-state "{\"app\": \"Mail\", \"draft_to\": \"bob@example.com\", \"attachment\": \"Q3-report.pdf\", \"sent\": false}"
                 (list (model:believes "Has the email been sent?" :score 0.5)
                       (model:believes "Is a report attached to the draft?" :score 0.5)))"#,
            &vault,
            None,
        )
        .unwrap();
        assert_eq!(with_state, crate::script::Shown::Text("(#false #true)".into()));
        assert!(teke::decision_manager::current_state().is_none());
    }

    use super::*;
    use crate::markup::NoVault;

    fn text(r: Result<Shown, String>) -> Result<String, String> {
        r.map(|s| match s {
            Shown::Text(t) => t,
            Shown::Page(n) => format!("PAGE {}", crate::node::to_html(&n)),
        })
    }

    /// A vault whose global scripts are these.
    struct WithGlobals(&'static [&'static str]);

    impl Vault for WithGlobals {
        fn load(&self, _: &str) -> Option<crate::markup::Loaded> {
            None
        }
        fn value(&self, _: &str, _: &str) -> Option<String> {
            None
        }
        fn global_scripts(&self) -> std::sync::Arc<GlobalScripts> {
            global_scripts_from_sources(self.0.iter().map(|s| s.to_string()).collect())
        }
    }

    #[test]
    fn a_global_script_turned_off_leaves_nothing_behind() {
        let plain = || WithGlobals(&[]);
        let seen = |v: &WithGlobals, src: &str| text(eval(src, v, None));
        for (global, probe, with, without) in [
            (&["(define (map f l) 'mine)"], "(map (lambda (x) (* 2 x)) '(1 2))", "mine", "(2 4)"),
            (&["(define (string-append . l) \"mine\")"], "(string-append \"a\" \"b\")", "mine", "ab"),
        ] {
            let on = WithGlobals(global);
            for _ in 0..3 {
                assert_eq!(seen(&on, probe).as_deref(), Ok(with), "{global:?}");
                assert_eq!(seen(&plain(), probe).as_deref(), Ok(without), "{global:?}");
            }
        }
        assert_eq!(seen(&WithGlobals(&["(define zzq 5)"]), "zzq").as_deref(), Ok("5"));
        let gone = seen(&plain(), "zzq").unwrap_err();
        assert!(gone.contains("zzq"), "a name that is gone is not defined: {gone}");
    }

    #[test]
    fn a_global_script_gives_the_same_on_every_draw() {
        let wrap: &[&str] = &["(define builtin-map map)", "(define (map f l) (cons 'mine (builtin-map f l)))"];
        let early: &[&str] = &["(define doubled (map (lambda (x) (* 2 x)) '(1 2)))", "(define (map f l) 'mine)"];
        let inside: &[&str] = &["(define (string-append . l) \"mine\")"];
        for (global, probe, want) in [
            (wrap, "(map (lambda (x) (* 2 x)) '(1 2))", "(mine 2 4)"),
            (early, "doubled", "(2 4)"),
            (inside, "(p (a \"x\" :href \"y\") (strong \"z\"))", "PAGE <p><a href=\"y\">x</a><strong>z</strong></p>"),
        ] {
            let v = WithGlobals(global);
            for draw in 1..=3 {
                assert_eq!(text(eval(probe, &v, None)).as_deref(), Ok(want), "{global:?}, draw {draw}");
            }
        }
    }

    #[test]
    fn a_macro_of_a_global_script_cannot_break_the_next_note() {
        let v = WithGlobals(&["(define-syntax mk (syntax-rules () ((_ n v) (define n v))))"]);
        let seen = |src: &str| text(eval(src, &v, None));
        assert_eq!(seen("(mk map 5) map").as_deref(), Ok("5"));
        assert_eq!(seen("(map (lambda (x) x) '(1))").as_deref(), Ok("(1)"));
        seen("(mk leaky 5)").unwrap();
        assert!(seen("leaky").unwrap_err().contains("leaky"));
    }

    #[test]
    fn a_pool_gives_back_the_worker_it_was_given_and_forgets_at_a_new_vault() {
        let mut pool = Pool { idle: Vec::new(), vault: 0 };
        let (worker, at) = pool.take();
        pool.give(worker, at);
        assert_eq!(pool.idle.len(), 1);
        let (worker, at) = pool.take();
        assert!(pool.idle.is_empty(), "the idle worker is the one taken");
        // one in use when the vault changes is not given back, and an idle one is let go
        pool.warm();
        pool.forget();
        assert!(pool.idle.is_empty());
        pool.give(worker, at);
        assert!(pool.idle.is_empty());
    }

    #[test]
    fn the_copies_of_one_engine_share_nothing() {
        let t = template().unwrap();
        let (mut a, mut b) = (t.isolated_clone(), t.isolated_clone());
        // both live, each defining while the other runs
        run(&mut a, "(define only-a 1) (define (map f . l) 'mine) (struct sa (x)) (define-syntax ma (syntax-rules () ((_ x) (+ x 1))))").unwrap();
        run(&mut b, "(define only-b 2)").unwrap();
        let mut late = t.isolated_clone();
        for e in [&mut b, &mut late] {
            for gone in ["only-a", "(sa 1)", "(ma 1)"] {
                assert!(run(e, gone).is_err(), "{gone}");
            }
            assert_eq!(run(e, "(map (lambda (x) (* 2 x)) '(1 2))").unwrap().to_string(), "(2 4)");
        }
        assert!(run(&mut late, "only-b").is_err());
        assert_eq!(run(&mut a, "(list only-a (map + '(1)) (ma 1))").unwrap().to_string(), "(1 mine 2)");
        assert_eq!(run(&mut b, "only-b").unwrap().to_string(), "2");
    }

    /// A macro that runs code is expanded by an engine of its own, and each copy needs one of its own.
    #[test]
    fn the_copies_of_one_engine_share_no_macro_code() {
        let t = template().unwrap();
        let (mut a, mut b) = (t.isolated_clone(), t.isolated_clone());
        run(&mut a, "(define-syntax pm (lambda (stx) (syntax-case stx () ((_ x) #'(+ x 1)))))").unwrap();
        assert_eq!(run(&mut a, "(pm 1)").unwrap().to_string(), "2", "it works where it was defined");
        for e in [&mut b, &mut t.isolated_clone()] {
            assert!(run(e, "(pm 1)").unwrap_err().contains("pm"));
            assert_eq!(run(e, "(define (pm x) 'plain) (pm 1)").unwrap().to_string(), "plain");
        }
        assert_eq!(run(&mut a, "(pm 1)").unwrap().to_string(), "2");
    }

    #[test]
    fn what_is_kept_of_global_scripts_goes_with_the_vault() {
        let scripts = || global_scripts_from_sources(vec!["(define kept-of-globals 1)".into()]);
        let before = scripts();
        forget_vault();
        assert!(!std::sync::Arc::ptr_eq(&before, &scripts()));
    }

    /// Copies of an engine share a value that can change, so the prelude may define only functions, structs and these.
    #[test]
    fn the_prelude_holds_nothing_that_can_change() {
        let odd: Vec<&str> = PRELUDE.lines().filter(|l| l.starts_with('(') && !l.starts_with("(define (") && !l.starts_with("(struct ") && !l.starts_with("(define-syntax ")).collect();
        assert_eq!(odd, ["(define nil '())", "(define *self* (__note-in-scope))", "(define *all-notes* (__all-notes))", "(define chromium:scroll chromium:scroll-window!)"]);
    }

    #[test]
    fn inspect_gives_the_value_steel_sees() {
        let seen = |src: &str| inspect("", src, &NoVault, None).map(|i| i.value);
        assert_eq!(seen("(+ 1 2 3)"), Ok("6".to_string()));
        assert_eq!(seen("\"hi\""), Ok("hi".to_string()), "a string is its text");
        assert_eq!(seen("'(1 2)"), Ok("(1 2)".to_string()));
        assert!(seen("(").is_err());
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
        fn global_scripts(&self) -> std::sync::Arc<GlobalScripts> {
            std::sync::Arc::new(GlobalScripts { version: 1, ..GlobalScripts::default() })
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
    fn require_loads_a_scheme_note_and_nothing_else() {
        let mut lib = note("l", "@:/lib/units", vec![]);
        lib.content_type = crate::content_type::SCHEME.into();
        lib.content = "(provide triple)\n(define (triple x) (* 3 x))".into();
        let mut prose = note("p", "Prose", vec![]);
        prose.content = "(define (nope) 1)".into();
        let v = Notes(vec![lib, prose]);
        let run = |src: &str| text(eval(src, &v, None));
        assert_eq!(run("(require \"@:/lib/units\") (triple 4)").unwrap(), "12");
        assert!(run("(require \"Prose\")").unwrap_err().contains("is not a Scheme note"));
        assert!(run("(require \"Nowhere\")").unwrap_err().contains("no Scheme note"));
        assert!(run("(require \"/etc/passwd\")").unwrap_err().contains("no Scheme note"));
        assert!(run("(triple 4)").is_err(), "nothing is imported without a require");
    }

    #[test]
    fn a_library_note_gives_only_what_it_provides() {
        let mut lib = note("l", "@:/lib/two", vec![]);
        lib.content_type = crate::content_type::SCHEME.into();
        lib.content = "(provide shown)\n(define (hidden) 1)\n(define (shown) (+ 1 (hidden)))".into();
        let v = Notes(vec![lib]);
        let run = |src: &str| text(eval(src, &v, None));
        assert_eq!(run("(require \"@:/lib/two\") (shown)").unwrap(), "2");
        assert!(run("(require \"@:/lib/two\") (hidden)").is_err());
    }

    #[test]
    fn runaway_loop_is_given_up_on() {
        let t = Instant::now();
        let mut session = Session::new(&NoVault, None);
        session.limit = Duration::from_millis(300);
        let r = session.eval("(define (f) (f)) (f)");
        assert!(r.as_ref().is_err_and(|e| e.contains("was stopped")), "the script is stopped, not just waited out: {r:?}");
        assert!(t.elapsed() < Duration::from_secs(2));
        // the stuck engine was let go: the note's later scripts say so, and the next page gets a working one
        let later = text(session.eval("(+ 1 2)")).unwrap_err();
        assert!(later.contains("stopped"), "{later}");
        assert_eq!(run_plain("(+ 1 2)").unwrap(), "3");
    }

    #[test]
    fn a_runaway_named_let_is_stopped_too() {
        let t = Instant::now();
        let mut session = Session::new(&NoVault, None);
        session.limit = Duration::from_millis(300);
        let r = session.eval("(let loop () (loop))");
        assert!(r.as_ref().is_err_and(|e| e.contains("was stopped")), "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(2));
        // the pool is not poisoned: the next page's pure script runs
        assert_eq!(run_plain("(+ 1 2)").unwrap(), "3");
    }

    #[test]
    fn keywords_are_written_with_a_bare_colon() {
        assert_eq!(with_vault("(note-field *self* :title)").unwrap(), "Aspirin");
        assert_eq!(with_vault("(note-field \"Bromide\" :labels)").unwrap(), "(\"x\" \"y\")");
        assert_eq!(with_vault("(note-field *self* #:title)").unwrap(), "Aspirin", "Steel's own spelling still works");
        assert_eq!(with_vault("\":title\"").unwrap(), ":title", "a string is not rewritten");
    }

    #[test]
    fn constructors_build_nodes() {
        assert_eq!(html("(p \"a\" (strong \"b\"))").unwrap(), "<p>a<strong>b</strong></p>");
        assert_eq!(html("(a :href \"https://x.org\" :class \"c\" \"go\")").unwrap(), "<a href=\"https://x.org\" class=\"c\">go</a>");
        assert_eq!(html("(ul (map (lambda (x) (li x)) '(\"a\" 2)))").unwrap(), "<ul><li>a</li><li>2</li></ul>");
        assert_eq!(html("(br)").unwrap(), "<br>");
        assert_eq!(html("(p (note-field *self* :title))").unwrap(), "<p>Aspirin</p>");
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
    fn a_bound_control_can_name_the_note_it_is_bound_to() {
        let here = html("(html:input :bind \"dose\")").unwrap();
        assert!(here.contains("data-note=\"a\"") && here.contains("data-bind=\"fields.dose\""), "{here}");
        let there = html("(html:select :note \"Bromide\" :bind \"dose\" (html:option :value \"1\" \"one\"))").unwrap();
        assert!(there.contains("data-note=\"b\"") && there.contains("data-bind=\"fields.dose\""), "{there}");
        assert!(html("(html:input :note \"Nowhere\" :bind \"dose\")").unwrap_err().contains("no note titled \"Nowhere\""));
        assert!(html("(html:input :note \"Bromide\")").unwrap_err().contains("needs :bind"));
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
            html("(ul (map %(li (note-title _)) (list \"Aspirin\" \"Bromide\")))").unwrap(),
            "<ul><li>Aspirin</li><li>Bromide</li></ul>"
        );
        assert_eq!(with_vault("(map %(note-field _ :dose) (list \"Aspirin\"))").unwrap(), "(75)");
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
    fn repeat_cycle_take_drop_contains_and_any_work_on_lists() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        assert_eq!(f("(repeat \"| |\" 3)").unwrap(), "(\"| |\" \"| |\" \"| |\")");
        assert_eq!(f("(string-join (repeat \"| | |\" 3) \"\\n\")").unwrap(), "| | |\n| | |\n| | |");
        assert_eq!(f("(repeat 1 0)").unwrap(), "()");
        assert_eq!(f("(cycle '(1 2) 5)").unwrap(), "(1 2 1 2 1)");
        assert_eq!(f("(cycle '(1 2 3) 2)").unwrap(), "(1 2)");
        assert_eq!(f("(cycle '() 0)").unwrap(), "()");
        assert_eq!(f("(take '(1 2 3) 2)").unwrap(), "(1 2)");
        assert_eq!(f("(take '(1 2) 5)").unwrap(), "(1 2)");
        assert_eq!(f("(drop '(1 2 3) 1)").unwrap(), "(2 3)");
        assert_eq!(f("(drop '(1 2) 5)").unwrap(), "()");
        assert_eq!(f("(drop '(1 2) 0)").unwrap(), "(1 2)");
        assert_eq!(f("(contains '(1 2 3) 2)").unwrap(), "#true");
        assert_eq!(f("(contains '(1 2 3) 9)").unwrap(), "#false");
        assert_eq!(f("(contains '(\"a\" \"b\") \"b\")").unwrap(), "#true");
        assert_eq!(f("(contains '((1 2) (3 4)) '(3 4))").unwrap(), "#true");
        assert_eq!(f("(any even? '(1 3 4))").unwrap(), "#true");
        assert_eq!(f("(any even? '(1 3))").unwrap(), "#false");
        assert_eq!(f("(any even? '())").unwrap(), "#false");
        // a row of cells, built by repeating
        assert_eq!(f("(string-append \"| \" (string-join (repeat \"0\" 3) \" | \") \" |\")").unwrap(), "| 0 | 0 | 0 |");
    }

    #[test]
    fn the_list_primitives_say_what_is_wrong_and_cap_what_they_make() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        for (src, says) in [
            ("(repeat 1 -1)", "whole number from 0 to 10000"),
            ("(repeat 1 2.5)", "whole number from 0 to 10000"),
            ("(repeat 1 \"3\")", "whole number from 0 to 10000"),
            ("(repeat 1 10001)", "whole number from 0 to 10000"),
            ("(cycle '() 3)", "nothing in the list"),
            ("(cycle 5 3)", "expected a list"),
            ("(cycle '(1) 100000)", "whole number from 0 to 10000"),
            ("(drop '(1 2) -1)", "0 or more"),
            ("(drop 5 1)", "expected a list"),
            ("(contains 5 1)", "expected a list"),
        ] {
            let why = f(src).unwrap_err();
            assert!(why.contains(says), "{src}: {why}");
        }
        assert!(f("(repeat 1 10000)").is_ok(), "the cap itself is allowed");
    }

    #[test]
    fn def_xml_without_renders_uses_the_element_of_that_name_or_a_div_or_a_span() {
        let f = |src: &str| text(eval(src, &NoVault, None));
        assert!(f("(def-xml a :tag \"table\")").is_ok(), "an element that exists and is not built in");
        assert!(f("(def-xml a :tag \"small\")").unwrap_err().contains("built-in"), "a formatting tag is built in");
        assert!(f("(def-xml a :tag \"section\")").unwrap_err().contains("built-in"), "so is each of HTML's");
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
            with_vault("(time-format (note-field \"Bromide\" :when) \"%Y-%m-%d\" :zone \"UTC\")").unwrap(),
            "2026-03-01"
        );
        assert_eq!(with_vault("(time-format (note-field *self* :modified) \"%B\" :zone \"UTC\")").unwrap(), "February");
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
        for pure in ["(ul (map %(li (note-title _)) (note-query :tag \"x\")))", "(+ 1 2)", "(string-append \"default\" \"undefined\")", "(let loop ([i 0]) (if (< i 3) (loop (+ i 1)) i))", "(notes->table (note-query) :fields '(:title))"] {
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
            assert_eq!(with_vault("(note-title \"Bromide\")").unwrap(), "Bromide");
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
        assert_eq!(with_vault("(note-field *self* #:title)").unwrap(), "Aspirin");
        assert_eq!(text(eval("(format :string \"%s is %s\" (note-field *self* :title) \"ridiculous\")", &vault(), Some("b"))).unwrap(), "Bromide is ridiculous");
        assert_eq!(text(eval("(format :string \"%s is %s\" (note-field *self* :title) \"ridiculous\")", &vault(), Some("a"))).unwrap(), "Aspirin is ridiculous");
        assert_eq!(with_vault("(note-content)").unwrap(), "body of Aspirin");
        assert_eq!(with_vault("(list (note-id) (note-modified))").unwrap(), "(\"a\" \"2026-02-01T00:00:00Z\")");
        assert_eq!(with_vault("(note? *self*)").unwrap(), "#true");
    }

    #[test]
    fn fields_keep_their_types() {
        assert_eq!(with_vault("(+ (note-field *self* #:dose) 25)").unwrap(), "100");
        assert_eq!(with_vault("(note-field *self* #:brand)").unwrap(), "Bayer");
        assert_eq!(with_vault("(note-field *self* #:on)").unwrap(), "#true");
        assert_eq!(with_vault("(note-field *self* #:nothing)").unwrap(), "#false");
    }

    #[test]
    fn another_note_is_read_by_title_and_may_be_missing() {
        assert_eq!(with_vault("(note-title \"Bromide\")").unwrap(), "Bromide");
        assert_eq!(with_vault("(note-field \"Bromide\" #:labels)").unwrap(), "(\"x\" \"y\")");
        assert_eq!(with_vault("(note-field \"Nope\" :title)").unwrap(), "#false");
        assert_eq!(with_vault("(time-span? (note-field \"Bromide\" #:when))").unwrap(), "#true");
    }

    #[test]
    fn with_no_note_in_scope_self_is_blank() {
        assert_eq!(run_plain("(note-title)").unwrap(), "");
        assert_eq!(run_plain("(note-field *self* #:dose)").unwrap(), "#false");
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
