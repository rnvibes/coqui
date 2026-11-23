//! PDF text and layout extraction via `pdfium-render` (dynamically loaded `libpdfium`),
//! normalized into `doc_ir` for chunked viewing, quote annotation, and Rana import.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use pdfium_render::prelude::*;

use crate::doc_ir::{self, DocBlock, DocInline, DocListItem};
use crate::node::Node;

pub fn is_pdf(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub struct PdfImport {
    pub title: Option<String>,
    pub content: String,
}

pub struct PdfBookends {
    pub title: Option<String>,
    pub author: Option<String>,
    pub creation_date: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub(crate) struct PdfSpan {
    pub text: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct PdfLine {
    pub top: f32,
    pub bottom: f32,
    pub spans: Vec<PdfSpan>,
}

/// What an open of a password-protected PDF fails with when no password, or a wrong one, was given. The viewer
/// watches for these to ask for the password.
pub const PASSWORD_REQUIRED: &str = "PDF_PASSWORD_REQUIRED";
pub const PASSWORD_INVALID: &str = "PDF_PASSWORD_INVALID";

/// Passwords the user has given this run, by path. Kept in memory only, so the later pages of a long file open too.
/// Leaked on purpose: pdfium's document borrows its password for as long as it lives, and a few bytes per unlock is all it costs.
fn passwords() -> &'static Mutex<HashMap<String, &'static str>> {
    static PASSWORDS: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    PASSWORDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_password_error(e: &PdfiumError) -> bool {
    matches!(e, PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError))
}

fn load<'a>(pdfium: &'a Pdfium, path: &str) -> Result<PdfDocument<'a>, String> {
    let known: Option<&'static str> = passwords().lock().unwrap().get(path).copied();
    match pdfium.load_pdf_from_file(path, known) {
        Ok(doc) => Ok(doc),
        Err(e) if is_password_error(&e) => {
            Err(if known.is_some() { PASSWORD_INVALID } else { PASSWORD_REQUIRED }.to_string())
        }
        Err(e) => Err(format!("cannot open PDF {path}: {e}")),
    }
}

/// Try `password` on the PDF at `path`; when it opens the file it is kept for this run.
pub fn unlock(path: &str, password: &str) -> Result<(), String> {
    let pdfium = bind_pdfium()?;
    let opened = pdfium.load_pdf_from_file(path, Some(password)).map(|_| ());
    match opened {
        Ok(()) => {
            passwords().lock().unwrap().insert(path.to_string(), Box::leak(password.to_string().into_boxed_str()));
            Ok(())
        }
        Err(e) if is_password_error(&e) => {
            passwords().lock().unwrap().remove(path);
            Err(PASSWORD_INVALID.to_string())
        }
        Err(e) => Err(format!("cannot open PDF {path}: {e}")),
    }
}

fn bind_pdfium() -> Result<Pdfium, String> {
    let lib_name = Pdfium::pdfium_platform_library_name();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("PDFIUM_LIB_PATH") {
        let pb = PathBuf::from(p);
        candidates.push(if pb.is_dir() { pb.join(&lib_name) } else { pb });
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(&lib_name));
            candidates.push(dir.join("../Frameworks").join(&lib_name));
            candidates.push(dir.join("../Resources").join(&lib_name));
        }
    }
    candidates.push(PathBuf::from("/opt/homebrew/lib").join(&lib_name));
    candidates.push(PathBuf::from("/usr/local/lib").join(&lib_name));

    for path in &candidates {
        if path.is_file() {
            if let Ok(bindings) = Pdfium::bind_to_library(path) {
                return Ok(Pdfium::new(bindings));
            }
        }
    }
    if let Ok(bindings) = Pdfium::bind_to_system_library() {
        return Ok(Pdfium::new(bindings));
    }
    Err(format!(
        "PDF viewing requires {} (not found in app bundle, /opt/homebrew/lib, /usr/local/lib, or system library paths)",
        lib_name.to_string_lossy()
    ))
}

/// Extract PDF metadata and plain text from the first `head_pages` and last `tail_pages`.
pub fn extract_bookends(path: &str, head_pages: usize, tail_pages: usize) -> Result<PdfBookends, String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let meta = doc.metadata();
    let get_meta = |tag: PdfDocumentMetadataTagType| {
        meta.get(tag)
            .map(|t| t.value().trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let title = get_meta(PdfDocumentMetadataTagType::Title);
    let author = get_meta(PdfDocumentMetadataTagType::Author);
    let creation_date = get_meta(PdfDocumentMetadataTagType::CreationDate);

    let total = doc.pages().len() as usize;
    let mut indices: Vec<usize> = (0..total.min(head_pages)).collect();
    let tail_start = total.saturating_sub(tail_pages);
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
        let Ok(page) = doc.pages().get(idx as u16) else {
            continue;
        };
        let Ok(lines) = extract_page_lines(&page) else {
            continue;
        };
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&format!("[Page {}]\n", idx + 1));
        for line in lines {
            let line_str: String = line.spans.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
            let trimmed = line_str.trim();
            if !trimmed.is_empty() {
                text.push_str(trimmed);
                text.push('\n');
            }
        }
    }
    if text.chars().count() > 6000 {
        text = text.chars().take(6000).collect();
    }

    Ok(PdfBookends {
        title,
        author,
        creation_date,
        text,
    })
}

/// The file's own claims about itself: the PDF info dictionary.
#[derive(Debug, Clone, Default)]
pub struct PdfInfo {
    pub title: String,
    pub author: String,
    pub subject: String,
    pub keywords: String,
}

/// The info dictionary and the text of the pages a bibliographic scan reads: the first `front` pages and the last
/// `back`, one string per page, with the last entries being the document's real last pages. A document shorter than
/// `front + back` is returned whole.
pub fn read_identity_pages(path: &str, front: usize, back: usize) -> Result<(PdfInfo, Vec<String>, usize), String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let meta = doc.metadata();
    let get = |tag: PdfDocumentMetadataTagType| meta.get(tag).map(|t| t.value().trim().to_string()).unwrap_or_default();
    let info = PdfInfo {
        title: get(PdfDocumentMetadataTagType::Title),
        author: get(PdfDocumentMetadataTagType::Author),
        subject: get(PdfDocumentMetadataTagType::Subject),
        keywords: get(PdfDocumentMetadataTagType::Keywords),
    };
    let total = doc.pages().len() as usize;
    let indices: Vec<usize> = (0..total.min(front)).chain(total.saturating_sub(back).max(front.min(total))..total).collect();
    let mut pages = Vec::with_capacity(indices.len());
    for idx in indices {
        let text = doc
            .pages()
            .get(idx as u16)
            .ok()
            .and_then(|page| extract_page_lines(&page).ok())
            .map(|lines| {
                lines
                    .iter()
                    .map(|l| l.spans.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" "))
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        pages.push(text);
    }
    Ok((info, pages, total))
}

/// Inspect a PDF file and return `(total_pages, median_font_size)`.
pub fn inspect(path: &str) -> Result<(usize, f32), String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let total = doc.pages().len() as usize;
    let sample_end = total.min(5);
    let mut sizes = Vec::new();
    for idx in 0..sample_end {
        if let Ok(page) = doc.pages().get(idx as u16) {
            if let Ok(lines) = extract_page_lines(&page) {
                for l in &lines {
                    for s in &l.spans {
                        if s.size > 1.0 && !s.text.trim().is_empty() {
                            sizes.push((s.size, s.text.len()));
                        }
                    }
                }
            }
        }
    }
    Ok((total, weighted_median(&sizes).unwrap_or(11.0)))
}

/// Render `pages` (0-based range `start..end`) of `path` to an HTML fragment via `doc_ir`.
pub fn render_pages(path: &str, start: usize, end: usize, median_size: f32, total_pages: usize) -> Result<Node, String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let mut blocks = Vec::new();
    let clamped_end = end.min(doc.pages().len() as usize);
    for idx in start..clamped_end {
        if total_pages > 1 {
            if !blocks.is_empty() {
                blocks.push(DocBlock::Hr);
            }
            blocks.push(DocBlock::Heading {
                level: 2,
                inlines: vec![DocInline::Text(format!("Page {}", idx + 1))],
            });
        }
        let page = doc
            .pages()
            .get(idx as u16)
            .map_err(|e| format!("cannot read PDF page {}: {e}", idx + 1))?;
        let lines = extract_page_lines(&page)?;
        blocks.extend(normalize_page_lines(&lines, median_size));
    }
    Ok(doc_ir::to_node(&blocks, Path::new(path).parent()))
}

/// Convert a single 1-based `page_num` of a PDF file into Rana markup (`text/vnd.coqui`).
pub fn to_rana_page(path: &str, page_num: usize) -> Result<PdfImport, String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let title = doc
        .metadata()
        .get(PdfDocumentMetadataTagType::Title)
        .map(|t| t.value().trim().to_string())
        .filter(|t| !t.is_empty());

    let total = doc.pages().len() as usize;
    if total == 0 {
        return Ok(PdfImport { title, content: String::new() });
    }
    let idx = page_num.saturating_sub(1).min(total - 1);
    let page = doc
        .pages()
        .get(idx as u16)
        .map_err(|e| format!("cannot read PDF page {}: {e}", idx + 1))?;
    let lines = extract_page_lines(&page)?;
    let mut sizes = Vec::new();
    for l in &lines {
        for s in &l.spans {
            if s.size > 1.0 && !s.text.trim().is_empty() {
                sizes.push((s.size, s.text.len()));
            }
        }
    }
    let median = weighted_median(&sizes).unwrap_or(11.0);
    let blocks = normalize_page_lines(&lines, median);
    Ok(PdfImport {
        title,
        content: doc_ir::to_rana(&blocks, Path::new(path).parent()),
    })
}

/// Convert a PDF file into Rana markup (`text/vnd.coqui`) for importing into the vault.
pub fn to_rana(path: &str) -> Result<PdfImport, String> {
    let pdfium = bind_pdfium()?;
    let doc = load(&pdfium, path)?;
    let title = doc
        .metadata()
        .get(PdfDocumentMetadataTagType::Title)
        .map(|t| t.value().trim().to_string())
        .filter(|t| !t.is_empty());

    let total = doc.pages().len() as usize;
    let mut page_lines = Vec::with_capacity(total);
    let mut sizes = Vec::new();
    for idx in 0..total {
        let page = doc
            .pages()
            .get(idx as u16)
            .map_err(|e| format!("cannot read PDF page {}: {e}", idx + 1))?;
        let lines = extract_page_lines(&page)?;
        for l in &lines {
            for s in &l.spans {
                if s.size > 1.0 && !s.text.trim().is_empty() {
                    sizes.push((s.size, s.text.len()));
                }
            }
        }
        page_lines.push(lines);
    }
    let median = weighted_median(&sizes).unwrap_or(11.0);
    let mut blocks = Vec::new();
    for (idx, lines) in page_lines.iter().enumerate() {
        if total > 1 {
            if !blocks.is_empty() {
                blocks.push(DocBlock::Hr);
            }
            blocks.push(DocBlock::Heading {
                level: 2,
                inlines: vec![DocInline::Text(format!("Page {}", idx + 1))],
            });
        }
        blocks.extend(normalize_page_lines(lines, median));
    }
    Ok(PdfImport {
        title,
        content: doc_ir::to_rana(&blocks, Path::new(path).parent()),
    })
}

fn extract_page_lines(page: &PdfPage) -> Result<Vec<PdfLine>, String> {
    let text = page.text().map_err(|e| format!("cannot extract PDF text: {e}"))?;
    struct RawChar {
        ch: char,
        left: f32,
        right: f32,
        top: f32,
        bottom: f32,
        size: f32,
        bold: bool,
        italic: bool,
        mono: bool,
    }

    let mut chars = Vec::new();
    for c in text.chars().iter() {
        let Some(ch) = c.unicode_char() else { continue };
        if ch == '\r' || ch == '\n' || (ch.is_control() && ch != '\t') {
            continue;
        }
        let Ok(bounds) = c.loose_bounds() else { continue };
        let size = c.unscaled_font_size().value;
        let font_name = c.font_name();
        let bold = c.font_is_bold_reenforced() || font_name.contains("Bold");
        let italic = c.font_is_italic();
        let mono = c.font_is_fixed_pitch()
            || font_name.contains("Mono")
            || font_name.contains("Courier")
            || font_name.contains("Consolas")
            || font_name.contains("Menlo");
        chars.push(RawChar {
            ch: if ch == '\t' { ' ' } else { ch },
            left: bounds.left().value,
            right: bounds.right().value,
            top: bounds.top().value,
            bottom: bounds.bottom().value,
            size,
            bold,
            italic,
            mono,
        });
    }

    // Group into lines by vertical overlap / baseline proximity.
    let mut groups: Vec<Vec<RawChar>> = Vec::new();
    for rc in chars {
        let tol = (rc.size * 0.45).max(3.0);
        if let Some(group) = groups.iter_mut().rev().find(|g| {
            let last = &g[0];
            (last.bottom - rc.bottom).abs() <= tol
        }) {
            group.push(rc);
        } else {
            groups.push(vec![rc]);
        }
    }

    // Sort lines top-to-bottom (higher PDF y = higher on page).
    groups.sort_by(|a, b| {
        let ay = a.iter().map(|c| c.top).fold(f32::NEG_INFINITY, f32::max);
        let by = b.iter().map(|c| c.top).fold(f32::NEG_INFINITY, f32::max);
        by.partial_cmp(&ay).unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut lines = Vec::new();
    for mut group in groups {
        group.sort_by(|a, b| a.left.partial_cmp(&b.left).unwrap_or(std::cmp::Ordering::Equal));
        let top = group.iter().map(|c| c.top).fold(f32::NEG_INFINITY, f32::max);
        let bottom = group.iter().map(|c| c.bottom).fold(f32::INFINITY, f32::min);

        let mut spans: Vec<PdfSpan> = Vec::new();
        let mut prev_right: Option<f32> = None;
        for c in group {
            if let Some(pr) = prev_right {
                if c.left - pr > (c.size * 0.22).max(1.5) {
                    if let Some(last) = spans.last_mut() {
                        if !last.text.ends_with(' ') {
                            last.text.push(' ');
                        }
                    }
                }
            }
            prev_right = Some(c.right);

            if let Some(last) = spans.last_mut() {
                if last.bold == c.bold && last.italic == c.italic && last.mono == c.mono && (last.size - c.size).abs() < 0.5 {
                    last.text.push(c.ch);
                    continue;
                }
            }
            spans.push(PdfSpan {
                text: c.ch.to_string(),
                size: c.size,
                bold: c.bold,
                italic: c.italic,
                mono: c.mono,
            });
        }
        let has_text = spans.iter().any(|s| !s.text.trim().is_empty());
        if has_text {
            lines.push(PdfLine { top, bottom, spans });
        }
    }
    Ok(lines)
}

fn weighted_median(samples: &[(f32, usize)]) -> Option<f32> {
    if samples.is_empty() {
        return None;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let total_w: usize = sorted.iter().map(|(_, w)| *w).sum();
    let mut acc = 0usize;
    for (val, w) in sorted {
        acc += w;
        if acc * 2 >= total_w {
            return Some(val);
        }
    }
    None
}

pub(crate) fn normalize_page_lines(lines: &[PdfLine], median_size: f32) -> Vec<DocBlock> {
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let text = line_plain_text(&lines[i]);
        let trimmed = text.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Heading detection by dominant font size
        let max_size = lines[i].spans.iter().map(|s| s.size).fold(0.0f32, f32::max);
        if trimmed.len() <= 140 && max_size >= median_size * 1.15 {
            let level = if max_size >= median_size * 1.5 {
                1
            } else if max_size >= median_size * 1.3 {
                2
            } else {
                3
            };
            blocks.push(DocBlock::Heading {
                level,
                inlines: spans_to_inlines(&lines[i].spans),
            });
            i += 1;
            continue;
        }

        // List detection
        if parse_list_prefix(trimmed).is_some() {
            let mut items = Vec::new();
            while i < lines.len() {
                let t = line_plain_text(&lines[i]);
                let tr = t.trim();
                if let Some((ordered, prefix_len)) = parse_list_prefix(tr) {
                    let mut inlines = spans_to_inlines(&lines[i].spans);
                    strip_leading_chars(&mut inlines, prefix_len);
                    items.push(DocListItem {
                        ordered,
                        depth: 0,
                        checked: None,
                        value: None,
                        inlines,
                    });
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(DocBlock::List(items));
            continue;
        }

        // Paragraph grouping with vertical gap check and de-hyphenation
        let mut para_inlines = spans_to_inlines(&lines[i].spans);
        let mut prev_bottom = lines[i].bottom;
        i += 1;

        while i < lines.len() {
            let next_text = line_plain_text(&lines[i]);
            let next_trimmed = next_text.trim();
            if next_trimmed.is_empty() || parse_list_prefix(next_trimmed).is_some() {
                break;
            }
            let next_size = lines[i].spans.iter().map(|s| s.size).fold(0.0f32, f32::max);
            if next_trimmed.len() <= 140 && next_size >= median_size * 1.15 {
                break;
            }
            let gap = prev_bottom - lines[i].top;
            if gap > median_size * 0.85 {
                break;
            }

            let next_inlines = spans_to_inlines(&lines[i].spans);
            append_line_with_dehyphenation(&mut para_inlines, next_inlines);
            prev_bottom = lines[i].bottom;
            i += 1;
        }

        blocks.push(DocBlock::Paragraph(para_inlines));
    }

    blocks
}

fn line_plain_text(line: &PdfLine) -> String {
    line.spans.iter().map(|s| s.text.as_str()).collect()
}

fn parse_list_prefix(s: &str) -> Option<(bool, usize)> {
    for bullet in ["• ", "- ", "* ", "◦ ", "▪ "] {
        if s.starts_with(bullet) {
            return Some((false, bullet.len()));
        }
    }
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && s.len() > digits + 1 {
        let sep = s.as_bytes()[digits];
        let sp = s.as_bytes()[digits + 1];
        if (sep == b'.' || sep == b')') && sp == b' ' {
            return Some((true, digits + 2));
        }
    }
    None
}

fn strip_leading_chars(inlines: &mut Vec<DocInline>, mut bytes_to_drop: usize) {
    while bytes_to_drop > 0 && !inlines.is_empty() {
        match &mut inlines[0] {
            DocInline::Text(t) => {
                let trimmed = t.trim_start();
                let lead = t.len() - trimmed.len();
                if lead > 0 {
                    *t = trimmed.to_string();
                }
                if t.len() <= bytes_to_drop {
                    bytes_to_drop -= t.len();
                    inlines.remove(0);
                } else {
                    *t = t[bytes_to_drop..].trim_start().to_string();
                    bytes_to_drop = 0;
                }
            }
            _ => break,
        }
    }
}

fn spans_to_inlines(spans: &[PdfSpan]) -> Vec<DocInline> {
    let mut out = Vec::new();
    for s in spans {
        if s.text.is_empty() {
            continue;
        }
        let node = if s.mono {
            DocInline::Code(s.text.clone())
        } else {
            let mut cur = DocInline::Text(s.text.clone());
            if s.italic {
                cur = DocInline::Italic(vec![cur]);
            }
            if s.bold {
                cur = DocInline::Bold(vec![cur]);
            }
            cur
        };
        out.push(node);
    }
    out
}

fn append_line_with_dehyphenation(para: &mut Vec<DocInline>, mut next: Vec<DocInline>) {
    let starts_lower = first_char(&next).is_some_and(|c| c.is_lowercase());
    if starts_lower && strip_trailing_hyphen(para) {
        para.append(&mut next);
    } else {
        para.push(DocInline::Text(" ".to_string()));
        para.append(&mut next);
    }
}

fn first_char(inlines: &[DocInline]) -> Option<char> {
    for i in inlines {
        match i {
            DocInline::Text(t) | DocInline::Code(t) => {
                if let Some(ch) = t.trim_start().chars().next() {
                    return Some(ch);
                }
            }
            DocInline::Bold(k) | DocInline::Italic(k) => {
                if let Some(ch) = first_char(k) {
                    return Some(ch);
                }
            }
            _ => {}
        }
    }
    None
}

fn strip_trailing_hyphen(inlines: &mut [DocInline]) -> bool {
    let Some(last) = inlines.last_mut() else { return false };
    match last {
        DocInline::Text(t) => {
            let tr = t.trim_end();
            if tr.ends_with('-') && tr.len() >= 2 && tr[..tr.len() - 1].chars().next_back().is_some_and(|c| c.is_alphabetic()) {
                *t = tr[..tr.len() - 1].to_string();
                return true;
            }
            false
        }
        DocInline::Bold(k) | DocInline::Italic(k) => strip_trailing_hyphen(k),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc_ir;

    #[test]
    fn normalizes_headings_dehyphenation_lists_and_styles() {
        let lines = vec![
            PdfLine {
                top: 750.0,
                bottom: 730.0,
                spans: vec![PdfSpan { text: "Introduction".into(), size: 18.0, bold: true, italic: false, mono: false }],
            },
            PdfLine {
                top: 710.0,
                bottom: 698.0,
                spans: vec![
                    PdfSpan { text: "This is a ".into(), size: 11.0, bold: false, italic: false, mono: false },
                    PdfSpan { text: "bold".into(), size: 11.0, bold: true, italic: false, mono: false },
                    PdfSpan { text: " hy-".into(), size: 11.0, bold: false, italic: false, mono: false },
                ],
            },
            PdfLine {
                top: 694.0,
                bottom: 682.0,
                spans: vec![PdfSpan { text: "phenated word.".into(), size: 11.0, bold: false, italic: false, mono: false }],
            },
            PdfLine {
                top: 660.0,
                bottom: 648.0,
                spans: vec![PdfSpan { text: "• First item".into(), size: 11.0, bold: false, italic: false, mono: false }],
            },
            PdfLine {
                top: 644.0,
                bottom: 632.0,
                spans: vec![PdfSpan { text: "• Second item".into(), size: 11.0, bold: false, italic: false, mono: false }],
            },
        ];

        let blocks = normalize_page_lines(&lines, 11.0);
        let rana = doc_ir::to_rana(&blocks, None);
        assert!(rana.contains("# **Introduction**"), "{rana}");
        assert!(rana.contains("This is a **bold** hyphenated word."), "{rana}");
        assert!(rana.contains("* First item\n* Second item"), "{rana}");
    }
}
