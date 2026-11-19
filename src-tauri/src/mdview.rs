//! A Markdown file shown in the viewer, a piece at a time. The file is read whole and cut into pieces at
//! the starts of its top-level blocks (a paragraph, a list, a table, a code block), each about `PIECE`
//! bytes of source. The first piece is drawn at once and the page asks for the next as it is scrolled to,
//! so a very large file is only drawn as far as it is read.
//!
//! Each piece is read as a file of its own, so the file's link definitions (`[x]: url`), which can be
//! anywhere in it, are collected first and given to every piece. Images are looked for from the file's folder.
//!
//! What is open is kept here by number until the page closes it, and at most `OPEN` at a time.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use pulldown_cmark::{Event, Options, Parser};

use crate::markdown::{label, Defs};

/// About how much source one piece holds.
const PIECE: usize = 200 * 1024;

/// About how many PDF pages one piece holds.
const PDF_PAGES_PER_PIECE: usize = 10;

/// About how many EPUB chapters one piece holds.
const EPUB_CHAPTERS_PER_PIECE: usize = 3;

/// How many files stay open at once; the oldest is let go past this.
const OPEN: usize = 8;

/// An opened piece of the page.
pub struct Piece {
    /// The file's number, for asking for the rest.
    pub id: u64,
    pub html: String,
    /// Whether more of the file follows.
    pub more: bool,
}

enum DocKind {
    Markdown(Defs),
    Org,
    Tid {
        title: Option<String>,
        kind: crate::tid::TidBodyKind,
    },
    Html,
    Pdf {
        path: String,
        total_pages: usize,
        median_size: f32,
    },
    Epub {
        path: String,
        total_chapters: usize,
    },
    Ooxml {
        path: String,
    },
}

struct Doc {
    text: String,
    base: PathBuf,
    /// Where each piece starts, and the end of the text.
    cuts: Vec<usize>,
    next: usize,
    kind: DocKind,
}

fn open_docs() -> &'static Mutex<(u64, BTreeMap<u64, Doc>)> {
    static DOCS: OnceLock<Mutex<(u64, BTreeMap<u64, Doc>)>> = OnceLock::new();
    DOCS.get_or_init(|| Mutex::new((0, BTreeMap::new())))
}

/// Whether the viewer reads the file as Markdown.
pub fn is_markdown(path: &str) -> bool {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    ext == "md" || ext == "markdown"
}

/// Whether the viewer reads the file as a paged text format (Markdown, Org, Tid, HTML, PDF, EPUB, DOCX, or PPTX).
pub fn is_viewed_text(path: &str) -> bool {
    is_markdown(path)
        || crate::org::is_org(path)
        || crate::tid::is_tid(path)
        || crate::htmlview::is_html(path)
        || crate::pdf::is_pdf(path)
        || crate::epub::is_epub(path)
        || crate::ooxml::is_ooxml(path)
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

/// Where pieces of about `piece` bytes start and end in `text`, and its link definitions.
fn plan(text: &str, piece: usize) -> (Vec<usize>, Defs) {
    let mut cuts = vec![0];
    let mut depth = 0usize;
    let mut it = Parser::new_ext(text, options()).into_offset_iter();
    for (event, range) in it.by_ref() {
        match event {
            Event::Start(_) => {
                if depth == 0 && range.start - cuts[cuts.len() - 1] >= piece {
                    cuts.push(range.start);
                }
                depth += 1;
            }
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Rule if depth == 0 && range.start - cuts[cuts.len() - 1] >= piece => cuts.push(range.start),
            _ => {}
        }
    }
    let mut defs = Defs::new();
    for (name, def) in it.reference_definitions().iter() {
        defs.entry(label(name)).or_insert_with(|| (def.dest.to_string(), def.title.as_ref().map(|t| t.to_string()).unwrap_or_default()));
    }
    cuts.push(text.len());
    (cuts, defs)
}

fn draw(doc: &mut Doc) -> (String, bool) {
    let first = doc.next == 0;
    let (from, to) = (doc.cuts[doc.next], doc.cuts[doc.next + 1]);
    doc.next += 1;
    let tree = match &doc.kind {
        DocKind::Markdown(defs) => crate::markdown::to_node_with(&doc.text[from..to], Some(&doc.base), Some(defs)),
        DocKind::Org => crate::org::to_node(&doc.text[from..to], Some(&doc.base)),
        DocKind::Tid { title, kind } => {
            let body = crate::tid::body_to_node(&doc.text[from..to], *kind, Some(&doc.base));
            if first {
                if let Some(t) = title {
                    crate::node::Node::Fragment(vec![crate::node::Node::el("h1", vec![crate::node::Node::text(t)]), body])
                } else {
                    body
                }
            } else {
                body
            }
        }
        DocKind::Html => crate::htmlview::to_node(&doc.text[from..to], Some(&doc.base)),
        DocKind::Pdf { path, total_pages, median_size } => {
            crate::pdf::render_pages(path, from, to, *median_size, *total_pages).unwrap_or_else(|e| crate::node::Node::el("p", vec![crate::node::Node::text(e)]))
        }
        DocKind::Epub { path, total_chapters } => {
            crate::epub::render_chapters(path, from + 1, to.saturating_sub(from), *total_chapters)
                .unwrap_or_else(|e| crate::node::Node::el("p", vec![crate::node::Node::text(e)]))
        }
        DocKind::Ooxml { path } => crate::ooxml::to_node(path)
            .unwrap_or_else(|e| crate::node::Node::el("p", vec![crate::node::Node::text(e)])),
    };
    (crate::node::to_html(&tree), doc.next + 1 < doc.cuts.len())
}

fn chunk_cuts(total: usize, per_piece: usize) -> Vec<usize> {
    let mut cuts = Vec::new();
    let mut i = 0usize;
    while i < total {
        cuts.push(i);
        i = (i + per_piece).min(total);
    }
    if cuts.is_empty() {
        cuts.push(0);
    }
    cuts.push(total);
    cuts
}

fn open_with(path: &str, piece: usize) -> Result<Piece, String> {
    let base = Path::new(path).parent().map(Path::to_path_buf).unwrap_or_default();
    let (text, cuts, kind) = if crate::pdf::is_pdf(path) {
        let (total_pages, median_size) = crate::pdf::inspect(path)?;
        (
            String::new(),
            chunk_cuts(total_pages, PDF_PAGES_PER_PIECE),
            DocKind::Pdf {
                path: path.to_string(),
                total_pages,
                median_size,
            },
        )
    } else if crate::epub::is_epub(path) {
        let total_chapters = crate::epub::inspect(path)?;
        (
            String::new(),
            chunk_cuts(total_chapters, EPUB_CHAPTERS_PER_PIECE),
            DocKind::Epub {
                path: path.to_string(),
                total_chapters,
            },
        )
    } else if crate::ooxml::is_ooxml(path) {
        (
            String::new(),
            vec![0, 1],
            DocKind::Ooxml {
                path: path.to_string(),
            },
        )
    } else {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let (cuts, kind) = if crate::org::is_org(path) {
            (crate::org::plan(&text, piece), DocKind::Org)
        } else if crate::tid::is_tid(path) {
            let offset = crate::tid::body_start_offset(&text);
            let (meta, body) = crate::tid::parse_tid(&text);
            let cuts = crate::tid::plan_body(body, offset, piece);
            (cuts, DocKind::Tid { title: meta.title, kind: meta.kind })
        } else if crate::htmlview::is_html(path) {
            (crate::htmlview::plan(&text, piece), DocKind::Html)
        } else {
            let (cuts, defs) = plan(&text, piece);
            (cuts, DocKind::Markdown(defs))
        };
        (text, cuts, kind)
    };
    let mut doc = Doc { text, base, cuts, next: 0, kind };
    let (html, more) = draw(&mut doc);
    let mut docs = open_docs().lock().unwrap();
    docs.0 += 1;
    let id = docs.0;
    if more {
        docs.1.insert(id, doc);
        while docs.1.len() > OPEN {
            docs.1.pop_first();
        }
    }
    Ok(Piece { id, html, more })
}

pub fn open(path: &str) -> Result<Piece, String> {
    open_with(path, PIECE)
}

/// The next piece of the open file `id`, and whether another follows. An empty page when it is not open.
pub fn more(id: u64) -> (String, bool) {
    let mut docs = open_docs().lock().unwrap();
    let Some(doc) = docs.1.get_mut(&id) else { return (String::new(), false) };
    let (html, more) = draw(doc);
    if !more {
        docs.1.remove(&id);
    }
    (html, more)
}

pub fn close(id: u64) {
    open_docs().lock().unwrap().1.remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(path: &str, piece: usize) -> String {
        let first = open_with(path, piece).unwrap();
        let mut html = first.html;
        let (id, mut more_left) = (first.id, first.more);
        while more_left {
            let (h, m) = more(id);
            html.push_str(&h);
            more_left = m;
        }
        html
    }

    fn file(name: &str, text: &str) -> String {
        let dir = std::env::temp_dir().join(format!("coqui-mdview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_string_lossy().to_string()
    }

    fn whole(text: &str) -> String {
        crate::node::to_html(&crate::markdown::to_node(text))
    }

    #[test]
    fn only_md_and_markdown_files_are_read_as_markdown() {
        assert!(is_markdown("/a/b.md") && is_markdown("/a/B.MARKDOWN"));
        assert!(!is_markdown("/a/b.txt") && !is_markdown("/a/md") && !is_markdown("/a/b.md.png"));
    }

    #[test]
    fn pieces_cut_at_block_starts_and_read_as_the_whole_does() {
        let mut text = String::new();
        for i in 0..60 {
            text.push_str(&format!("## Part {i}\n\nSome *words* here, {i}.\n\n- a\n- b\n  - c\n\n| x | y |\n|---|---|\n| {i} | 2 |\n\n```\ncode {i}\n```\n\n---\n\n"));
        }
        let path = file("long.md", &text);
        let (cuts, _) = plan(&text, 500);
        assert!(cuts.len() > 10, "cut into many pieces: {}", cuts.len());
        for w in cuts.windows(2) {
            assert!(w[0] < w[1] && text.is_char_boundary(w[0]));
        }
        assert_eq!(all(&path, 500), whole(&text));
        // a piece size bigger than the file is one piece, and nothing more is asked for
        let one = open_with(&path, usize::MAX).unwrap();
        assert!(!one.more && one.html == whole(&text));
        assert_eq!(more(one.id), (String::new(), false));
    }

    #[test]
    fn a_definition_at_the_bottom_serves_a_link_in_every_piece() {
        let mut text = String::new();
        for i in 0..30 {
            text.push_str(&format!("See [the site][Home Page] and [again] number {i}.\n\n"));
        }
        text.push_str("[home  page]: https://example.org/home \"Home\"\n[again]: https://example.org/again\n");
        let path = file("defs.md", &text);
        let html = all(&path, 200);
        assert_eq!(html.matches("href=\"https://example.org/home\"").count(), 30, "{html}");
        assert_eq!(html.matches("href=\"https://example.org/again\"").count(), 30);
        assert_eq!(html, whole(&text));
    }

    #[test]
    fn images_are_found_from_the_files_folder_and_a_missing_one_is_a_placeholder() {
        let dir = std::env::temp_dir().join(format!("coqui-mdview-img-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("pics")).unwrap();
        std::fs::write(dir.join("pics/a b.png"), b"x").unwrap();
        std::fs::write(dir.join("top.svg"), b"<svg/>").unwrap();
        let md = dir.join("doc.md");
        std::fs::write(&md, "![one](pics/a%20b.png) ![two](./top.svg) ![gone](pics/missing.png) ![up](../nowhere/x.jpg) ![web](https://x.org/i.png) ![data](data:image/png;base64,AA) ![text](notes.txt) ![abs]({ABS})").unwrap();
        let abs = dir.join("top.svg").to_string_lossy().to_string();
        std::fs::write(&md, std::fs::read_to_string(&md).unwrap().replace("{ABS}", &abs)).unwrap();
        let html = open(&md.to_string_lossy()).unwrap().html;
        let served = |name: &str| crate::media::file_url(&dir.join(name).to_string_lossy());
        assert!(html.contains(&format!("src=\"{}\" alt=\"one\"", served("pics/a b.png"))), "{html}");
        assert!(html.contains(&format!("src=\"{}\" alt=\"two\"", served("./top.svg"))), "{html}");
        assert!(html.contains(&format!("src=\"{}\" alt=\"abs\"", served("top.svg"))), "{html}");
        assert_eq!(html.matches("image not found").count(), 2, "{html}");
        assert!(html.contains("title=\"pics/missing.png\"") && html.contains("title=\"../nowhere/x.jpg\""), "{html}");
        assert!(!html.contains("src=\"https://x.org/i.png\"") && html.contains("image on the web, not shown"), "{html}");
        // not a path to an image: just its text, as in any Markdown note
        assert!(!html.contains("data:") && !html.contains("notes.txt\""), "{html}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_odd_file_still_opens() {
        let path = file("odd.md", "");
        let p = open(&path).unwrap();
        assert!(!p.more && p.html.is_empty());
        let bytes_path = {
            let dir = std::env::temp_dir().join(format!("coqui-mdview-{}", std::process::id()));
            let p = dir.join("bad.md");
            std::fs::write(&p, [b'#', b' ', 0xff, 0xfe, b'\n']).unwrap();
            p.to_string_lossy().to_string()
        };
        assert!(open(&bytes_path).unwrap().html.starts_with("<h1>"));
        assert!(open("/no/such/file.md").is_err());
    }

    #[test]
    fn a_big_file_draws_only_its_first_piece_quickly() {
        let line = "A paragraph of some words, with *emphasis* and a [link](https://example.org).\n\n";
        let text = line.repeat(100_000); // about 8 MB
        let path = file("big.md", &text);
        let start = std::time::Instant::now();
        let first = open(&path).unwrap();
        assert!(first.more && first.html.len() < 2 * 1024 * 1024);
        assert!(start.elapsed().as_secs() < 5, "opened in {:?}", start.elapsed());
        close(first.id);
        assert_eq!(more(first.id), (String::new(), false));
    }
}
