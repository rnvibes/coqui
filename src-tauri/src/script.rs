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
}

/// The names every script starts with. `__note` is the struct; scripts see it
/// through `note?` and the `note-...` readers, which default to `*self*`, and
/// through `field`, whose key is a keyword: `(field #:dose)` or `(field #:dose #:note n)`.
const PRELUDE: &str = r#"
(struct span (start end))
(struct __note (id title content content-type created modified tags fields))
(define (__value v)
  (if (and (pair? v) (symbol? (car v)) (equal? (car v) 'span)) (span (cadr v) (caddr v)) v))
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
  (if (__note? n) (__note-id n) (error! "select: the source must be a list of notes")))
(struct __all-notes ())
(define *all-notes* (__all-notes))
(define (__select-from source args)
  (map __build (__select (if (__all-notes? source) #f (map __note-id-of source)) args)))
(define (select . all)
  (cond [(null? all) (__select-from *all-notes* '())]
        [(__all-notes? (car all)) (__select-from (car all) (cdr all))]
        [(list? (car all)) (__select-from (car all) (cdr all))]
        [(symbol? (car all)) (__select-from *all-notes* all)]
        [else (error! "select: the first argument is the notes to select from (*all-notes* or a list of notes), or a keyword")]))
(define-syntax def
  (syntax-rules ()
    ((_ (n . a) b ...) (define (n . a) b ...))
    ((_ n v) (define n v))))
"#;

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
            Some(v) => keyword(v).ok_or_else(|| format!("select: {who} needs a field name, like :dose or \"dose\"")),
            None => Err(format!("select: {who} needs a field name")),
        }
    };
    let text = |v: Option<&SteelVal>, who: &str| -> Result<String, String> {
        match v {
            Some(SteelVal::StringV(s)) => Ok(s.to_string()),
            Some(other) => Err(format!("select: {who} needs text, not {other}")),
            None => Err(format!("select: {who} needs a value")),
        }
    };
    let number = |v: Option<&SteelVal>, who: &str| -> Result<f64, String> {
        match v {
            Some(SteelVal::IntV(i)) => Ok(*i as f64),
            Some(SteelVal::NumV(n)) => Ok(*n),
            _ => Err(format!("select: {who} needs a number")),
        }
    };
    let mut q = Query::default();
    let mut i = 0;
    while i < args.len() {
        let Some(key) = keyword(&args[i]) else {
            return Err(format!("select: expected a keyword like :tag, not {}; use {KEYWORDS}", args[i]));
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
                    _ => return Err("select: :field needs a name and a value: text, a number or true/false".into()),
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
                    _ => return Err("select: :sort must be :title, :modified or :created".into()),
                });
            }
            "desc" => match a {
                Some(SteelVal::BoolV(v)) => q.desc = *v,
                _ => return Err("select: :desc needs #t or #f".into()),
            },
            "limit" => match a {
                Some(SteelVal::IntV(n)) if *n >= 0 => q.limit = Some((*n as usize).min(MAX_LIMIT)),
                _ => return Err(format!("select: :limit needs a count (at most {MAX_LIMIT}; the default is {DEFAULT_LIMIT})")),
            },
            other => return Err(format!("select: no keyword :{other}; use {KEYWORDS}")),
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
                other => return Err(fail(format!("select: the source must be a list of notes, not {other}"))),
            }
        }
        q.from = Some(from);
    }
    let Some(tx) = CURRENT.with(|c| c.borrow().clone()) else { return Ok(vec![]) };
    let (reply, answer) = channel();
    tx.send(Msg::Select(q, reply)).map_err(|_| fail("select: the vault is not available".into()))?;
    let notes = answer.recv().map_err(|_| fail("select: the vault did not answer".into()))?.map_err(|e| fail(format!("select: {e}")))?;
    Ok(notes.into_iter().map(|n| to_steel(Some(n)).into_steelval().expect("a list is a value")).collect())
}

thread_local! {
    /// Where the script now running on this thread sends its requests.
    static CURRENT: std::cell::RefCell<Option<Sender<Msg>>> = const { std::cell::RefCell::new(None) };
}

struct Job {
    source: String,
    reply: Sender<Msg>,
}

/// The thread that runs scripts. Building an engine is slow (over a second in a
/// debug build), cloning one is not, so it builds one template and clones it per
/// script. The prelude is not part of the template: Steel closures keep the
/// global they first saw, so `*self*` has to be defined fresh for each script. Steel engines cannot cross threads, so the template lives here.
fn worker(jobs: std::sync::mpsc::Receiver<Job>) {
    let mut template = Engine::new_sandboxed();
    crate::html::register(&mut template);
    template.register_fn("__self", || ask(None));
    template.register_fn("__load", |title: String| ask(Some(title)));
    template.register_fn("__select", select_notes);
    for job in jobs {
        let _ = job.reply.send(Msg::Started);
        CURRENT.with(|c| *c.borrow_mut() = Some(job.reply.clone()));
        crate::html::reset_count();
        let mut engine = template.clone();
        let out = run(&mut engine, PRELUDE).and_then(|_| run(&mut engine, &crate::dialect::rewrite(&job.source))).map(shown);
        CURRENT.with(|c| *c.borrow_mut() = None);
        let _ = job.reply.send(Msg::Done(out));
    }
}

static WORKER: std::sync::Mutex<Option<Sender<Job>>> = std::sync::Mutex::new(None);

/// The running worker, started if there is none.
fn jobs() -> Sender<Job> {
    let mut slot = WORKER.lock().unwrap();
    slot.get_or_insert_with(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || worker(rx));
        tx
    })
    .clone()
}

/// Start the worker ahead of the first script, so building the template is not paid for then.
pub fn warm() {
    let _ = jobs();
}

/// Steel 0.8.3 stores an interrupt flag but never reads it, so a runaway script
/// cannot be stopped. After `limit` we stop waiting and drop the worker; it keeps
/// spinning until the app exits, and the next script gets a new one. Meanwhile
/// this thread answers the script's requests for notes from the vault.
pub fn eval_within(source: &str, vault: &dyn Vault, scope: Option<&str>, limit: Duration) -> Result<Shown, String> {
    let (out, gave_up) = eval_on(&jobs(), source, vault, scope, limit);
    if gave_up {
        *WORKER.lock().unwrap() = None;
    }
    out
}

/// Run on this worker; the flag says the script outran `limit`, so the worker is lost.
fn eval_on(worker: &Sender<Job>, source: &str, vault: &dyn Vault, scope: Option<&str>, limit: Duration) -> (Result<Shown, String>, bool) {
    let (tx, rx) = channel::<Msg>();
    if worker.send(Job { source: source.to_string(), reply: tx }).is_err() {
        return (Err("the script engine stopped; try again".into()), true);
    }
    // the clock starts when the worker takes the script up, not while it is still starting
    let mut deadline = None;
    loop {
        let wait = deadline.map_or(Duration::from_secs(60), |d: Instant| d.saturating_duration_since(Instant::now()));
        match rx.recv_timeout(wait) {
            Ok(Msg::Started) => deadline = Some(Instant::now() + limit),
            Ok(Msg::Done(r)) => return (r, false),
            Ok(Msg::Select(q, reply)) => {
                let _ = reply.send(vault.select(&q));
            }
            Ok(Msg::Load(title, reply)) => {
                let id = match title {
                    None => scope.map(str::to_string),
                    Some(t) => vault.load(&t).map(|l| l.id),
                };
                let _ = reply.send(id.and_then(|id| vault.note_data(&id)));
            }
            Err(_) => return (Err("the script took too long".into()), true),
        }
    }
}

/// Run a script for the note in scope.
pub fn eval(source: &str, vault: &dyn Vault, scope: Option<&str>) -> Result<Shown, String> {
    eval_within(source, vault, scope, Duration::from_secs(2))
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

fn run(engine: &mut Engine, source: &str) -> Result<SteelVal, String> {
    let mut last = SteelVal::Void;
    for v in engine.run(source.to_string()).map_err(|e| e.to_string())? {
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
        // on a worker of its own, so the others tests share is not the one lost
        let (jobs, rx) = channel();
        std::thread::spawn(move || worker(rx));
        let (r, gave_up) = eval_on(&jobs, "(define (f) (f)) (f)", &NoVault, None, Duration::from_millis(300));
        assert!(r.is_err() && gave_up, "{r:?}");
        assert!(t.elapsed() < Duration::from_secs(2));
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
        assert_eq!(with_vault("(span? (field #:when #:note (note \"Bromide\")))").unwrap(), "#true");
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
