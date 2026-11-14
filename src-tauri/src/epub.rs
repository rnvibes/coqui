//! EPUB reading via `epub-rs` (`epub::doc::EpubDoc`): chapter-paged HTML viewing and single-chapter Rana import.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use epub::doc::{EpubDoc, NavPoint};

use crate::node::Node;

pub fn is_epub(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

pub struct EpubImport {
    pub title: Option<String>,
    pub chapter_title: Option<String>,
    pub author: Option<String>,
    pub content: String,
    pub chapter_path: Option<PathBuf>,
}

pub struct EpubBookends {
    pub title: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
    pub publisher: Option<String>,
    pub text: String,
}

fn strip_html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut in_tag = false;
    let mut last_space = true;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                if !last_space {
                    out.push(' ');
                    last_space = true;
                }
            }
            _ if !in_tag => {
                if ch.is_whitespace() {
                    if !last_space {
                        out.push(if ch == '\n' { '\n' } else { ' ' });
                        last_space = true;
                    }
                } else {
                    out.push(ch);
                    last_space = false;
                }
            }
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Extract EPUB OPF metadata and plain text from the first `head_chapters` and last `tail_chapters`.
pub fn extract_bookends(path: &str, head_chapters: usize, tail_chapters: usize) -> Result<EpubBookends, String> {
    let mut doc = EpubDoc::new(path).map_err(|e| format!("can't open epub {path}: {e}"))?;
    let meta_val = |d: &EpubDoc<std::io::BufReader<std::fs::File>>, key: &str| {
        d.mdata(key)
            .map(|m| m.value.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let title = doc.get_title().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let author = meta_val(&doc, "creator");
    let date = meta_val(&doc, "date");
    let publisher = meta_val(&doc, "publisher");

    let total = doc.get_num_chapters();
    let mut indices: Vec<usize> = (0..total.min(head_chapters)).collect();
    let tail_start = total.saturating_sub(tail_chapters);
    for idx in tail_start..total {
        if !indices.contains(&idx) {
            indices.push(idx);
        }
    }

    let mut text = String::new();
    for idx in indices {
        if text.chars().count() >= 6000 {
            break;
        }
        if !doc.set_current_chapter(idx) {
            continue;
        }
        if let Some((xhtml, _mime)) = doc.get_current_str() {
            let plain = strip_html_text(&xhtml);
            if !plain.is_empty() {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&plain);
            }
        }
    }
    if text.chars().count() > 6000 {
        text = text.chars().take(6000).collect();
    }

    Ok(EpubBookends {
        title,
        author,
        date,
        publisher,
        text,
    })
}

/// Inspect an EPUB and return its total spine chapter count.
pub fn inspect(path: &str) -> Result<usize, String> {
    let doc = EpubDoc::new(path).map_err(|e| format!("can't open epub {path}: {e}"))?;
    let total = doc.get_num_chapters();
    if total == 0 {
        return Err("epub has no chapters".to_string());
    }
    Ok(total)
}

fn collect_toc_labels(points: &[NavPoint], out: &mut HashMap<String, String>) {
    for pt in points {
        let raw = pt.content.to_string_lossy();
        let path_part = raw.split('#').next().unwrap_or("");
        let norm = normalize_zip_path(Path::new(path_part));
        if !norm.is_empty() && !pt.label.trim().is_empty() {
            out.entry(norm).or_insert_with(|| pt.label.trim().to_string());
        }
        collect_toc_labels(&pt.children, out);
    }
}

fn chapter_label(toc_map: &HashMap<String, String>, chapter_path: Option<&Path>) -> Option<String> {
    let p = chapter_path?;
    let norm = normalize_zip_path(p);
    toc_map.get(&norm).cloned()
}

/// Render 1-based chapters `[start_chapter, start_chapter + count)` into viewer `Node`s without resolving images.
pub fn render_chapters(path: &str, start_chapter: usize, count: usize, total_chapters: usize) -> Result<Node, String> {
    let mut doc = EpubDoc::new(path).map_err(|e| format!("can't open epub {path}: {e}"))?;
    let mut toc_map = HashMap::new();
    collect_toc_labels(&doc.toc, &mut toc_map);

    let start = start_chapter.max(1);
    let end = (start + count).min(total_chapters + 1);
    let mut sections = Vec::new();

    for ch in start..end {
        if !doc.set_current_chapter(ch - 1) {
            continue;
        }
        let ch_path = doc.get_current_path();
        let label = chapter_label(&toc_map, ch_path.as_deref());
        let heading = label.unwrap_or_else(|| format!("Section {ch}"));
        let mut children = vec![Node::el("h2", vec![Node::text(heading)])];
        if let Some((xhtml, _mime)) = doc.get_current_str() {
            let body = crate::htmlview::to_node(&xhtml, None);
            children.push(body);
        }
        sections.push(Node::el_attrs("section", vec![("class", "epub-chapter".to_string())], children));
    }

    Ok(Node::Fragment(sections))
}

/// Extract a single 1-based chapter as Rana markup (images remain `<image src="..."/>` until `import.rs` resolves them).
pub fn to_rana_chapter(path: &str, chapter_num: usize) -> Result<EpubImport, String> {
    let mut doc = EpubDoc::new(path).map_err(|e| format!("can't open epub {path}: {e}"))?;
    let total = doc.get_num_chapters();
    if total == 0 {
        return Err("epub has no chapters".to_string());
    }
    let ch = chapter_num.clamp(1, total);
    if !doc.set_current_chapter(ch - 1) {
        return Err(format!("epub chapter {ch} not found"));
    }
    let mut toc_map = HashMap::new();
    collect_toc_labels(&doc.toc, &mut toc_map);

    let chapter_path = doc.get_current_path();
    let chapter_title = chapter_label(&toc_map, chapter_path.as_deref());
    let title = doc.get_title().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let author = doc.mdata("creator").map(|m| m.value.trim().to_string()).filter(|a| !a.is_empty());

    let (xhtml, _mime) = doc.get_current_str().ok_or_else(|| format!("can't read epub chapter {ch}"))?;
    let imp = crate::htmlview::to_rana(&xhtml, None);

    Ok(EpubImport {
        title,
        chapter_title: chapter_title.or(imp.title),
        author,
        content: imp.content,
        chapter_path,
    })
}

/// Resolve a relative resource path (like `../Images/fig1.png`) against `chapter_path` inside the EPUB
/// and read `(internal_path, mime, bytes)`.
pub fn read_chapter_resource(path: &str, chapter_path: Option<&Path>, rel_src: &str) -> Option<(String, String, Vec<u8>)> {
    let clean_src = rel_src.split('#').next().unwrap_or("").split('?').next().unwrap_or("").trim();
    if clean_src.is_empty() || clean_src.contains("://") || clean_src.starts_with("data:") {
        return None;
    }
    let decoded = percent_encoding::percent_decode_str(clean_src).decode_utf8_lossy().into_owned();
    let base_dir = chapter_path.and_then(|p| p.parent()).unwrap_or_else(|| Path::new(""));
    let joined = if let Some(stripped) = decoded.strip_prefix('/') {
        PathBuf::from(stripped)
    } else {
        base_dir.join(&decoded)
    };
    let normalized = normalize_zip_path(&joined);
    if normalized.is_empty() {
        return None;
    }

    let mut doc = EpubDoc::new(path).ok()?;
    let bytes = doc.get_resource_by_path(&normalized)?;
    let mime = doc
        .get_resource_mime_by_path(&normalized)
        .unwrap_or_else(|| crate::media::mime_of(&normalized).to_string());
    Some((normalized, mime, bytes))
}

fn normalize_zip_path(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(s) => {
                let st = s.to_string_lossy();
                if !st.is_empty() {
                    parts.push(st.into_owned());
                }
            }
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_epub_extension() {
        assert!(is_epub("book.epub"));
        assert!(is_epub("/tmp/BOOK.EPUB"));
        assert!(!is_epub("book.pdf"));
    }

    #[test]
    fn normalizes_relative_zip_paths() {
        assert_eq!(normalize_zip_path(Path::new("OEBPS/Text/../Images/fig1.png")), "OEBPS/Images/fig1.png");
        assert_eq!(normalize_zip_path(Path::new("./ch1.xhtml")), "ch1.xhtml");
    }
}
