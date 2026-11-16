//! OOXML (`.docx` and `.pptx`) extraction into `doc_ir` for stage viewing and Rana import.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use crate::doc_ir::{self, DocBlock, DocInline, DocListItem};
use crate::node::Node;

pub fn is_docx(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
}

pub fn is_pptx(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pptx"))
}

pub fn is_ooxml(path: &str) -> bool {
    is_docx(path) || is_pptx(path)
}

pub struct OoxmlImport {
    pub title: Option<String>,
    pub content: String,
}

fn read_zip_entry(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut s = String::new();
    entry.read_to_string(&mut s).ok()?;
    Some(s)
}

fn local_name(raw: &str) -> &str {
    match raw.rsplit_once(':') {
        Some((_, r)) => r,
        None => raw,
    }
}

fn attr_val(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if local_name(attr.key.as_ref()) == key {
            if let Ok(v) = quick_xml::escape::unescape(attr.value.as_ref()) {
                return Some(v.into_owned());
            }
        }
    }
    None
}

fn decode_text(e: &quick_xml::events::BytesText<'_>) -> Option<String> {
    quick_xml::escape::unescape(e.as_ref())
        .ok()
        .map(|c| c.into_owned())
}

fn core_title(archive: &mut ZipArchive<File>) -> Option<String> {
    let xml = read_zip_entry(archive, "docProps/core.xml")?;
    let mut reader = Reader::from_str(&xml);
    let mut in_title = false;
    let mut title = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if local_name(e.name().as_ref()) == "title" => in_title = true,
            Ok(Event::End(e)) if local_name(e.name().as_ref()) == "title" => break,
            Ok(Event::Text(e)) if in_title => {
                if let Some(t) = decode_text(&e) {
                    title.push_str(&t);
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let trimmed = title.trim().to_string();
    (!trimmed.is_empty()).then_some(trimmed)
}

#[derive(Default, Clone)]
struct RunStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

fn wrap_inlines(text: String, style: &RunStyle) -> DocInline {
    let mut node = DocInline::Text(text);
    if style.underline {
        node = DocInline::Underline(vec![node]);
    }
    if style.strike {
        node = DocInline::Strike(vec![node]);
    }
    if style.italic {
        node = DocInline::Italic(vec![node]);
    }
    if style.bold {
        node = DocInline::Bold(vec![node]);
    }
    node
}

fn push_paragraph_block(
    blocks: &mut Vec<DocBlock>,
    heading: Option<usize>,
    is_list: bool,
    list_depth: usize,
    inlines: Vec<DocInline>,
) {
    let has_text = inlines.iter().any(|i| !matches!(i, DocInline::Text(t) if t.trim().is_empty()));
    if !has_text {
        return;
    }
    if let Some(level) = heading {
        blocks.push(DocBlock::Heading {
            level: level.clamp(1, 6),
            inlines,
        });
    } else if is_list {
        let item = DocListItem {
            ordered: false,
            depth: list_depth,
            checked: None,
            value: None,
            inlines,
        };
        if let Some(DocBlock::List(items)) = blocks.last_mut() {
            items.push(item);
        } else {
            blocks.push(DocBlock::List(vec![item]));
        }
    } else {
        blocks.push(DocBlock::Paragraph(inlines));
    }
}

fn heading_level_from_style(style: &str) -> Option<usize> {
    let lower = style.to_ascii_lowercase();
    if lower == "title" {
        return Some(1);
    }
    if lower == "subtitle" {
        return Some(2);
    }
    if let Some(rest) = lower.strip_prefix("heading") {
        let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<usize>() {
            return Some(n.clamp(1, 6));
        }
    }
    None
}

fn parse_docx_xml(xml: &str) -> Vec<DocBlock> {
    let mut reader = Reader::from_str(xml);
    let mut blocks: Vec<DocBlock> = Vec::new();

    let mut in_p = false;
    let mut in_r = false;
    let mut in_rpr = false;
    let mut in_t = false;
    let mut p_heading: Option<usize> = None;
    let mut p_is_list = false;
    let mut p_list_depth = 0usize;
    let mut p_inlines: Vec<DocInline> = Vec::new();
    let mut r_style = RunStyle::default();
    let mut r_text = String::new();

    let mut in_tbl = false;
    let mut tbl_rows: Vec<Vec<Vec<DocInline>>> = Vec::new();
    let mut cur_row: Vec<Vec<DocInline>> = Vec::new();
    let mut cur_cell: Vec<DocInline> = Vec::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                "tbl" => {
                    in_tbl = true;
                    tbl_rows.clear();
                }
                "tr" if in_tbl => cur_row.clear(),
                "tc" if in_tbl => cur_cell.clear(),
                "p" => {
                    in_p = true;
                    p_heading = None;
                    p_is_list = false;
                    p_list_depth = 0;
                    p_inlines.clear();
                }
                "pStyle" if in_p => {
                    if let Some(val) = attr_val(&e, "val") {
                        p_heading = heading_level_from_style(&val);
                    }
                }
                "numPr" if in_p => p_is_list = true,
                "ilvl" if in_p && p_is_list => {
                    if let Some(val) = attr_val(&e, "val") {
                        p_list_depth = val.parse::<usize>().unwrap_or(0);
                    }
                }
                "r" if in_p => {
                    in_r = true;
                    r_style = RunStyle::default();
                    r_text.clear();
                }
                "rPr" if in_r => in_rpr = true,
                "b" if in_rpr => r_style.bold = attr_val(&e, "val").as_deref() != Some("0"),
                "i" if in_rpr => r_style.italic = attr_val(&e, "val").as_deref() != Some("0"),
                "u" if in_rpr => r_style.underline = attr_val(&e, "val").as_deref() != Some("none"),
                "strike" if in_rpr => r_style.strike = attr_val(&e, "val").as_deref() != Some("0"),
                "t" if in_r => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                "pStyle" if in_p => {
                    if let Some(val) = attr_val(&e, "val") {
                        p_heading = heading_level_from_style(&val);
                    }
                }
                "ilvl" if in_p && p_is_list => {
                    if let Some(val) = attr_val(&e, "val") {
                        p_list_depth = val.parse::<usize>().unwrap_or(0);
                    }
                }
                "b" if in_rpr => r_style.bold = attr_val(&e, "val").as_deref() != Some("0"),
                "i" if in_rpr => r_style.italic = attr_val(&e, "val").as_deref() != Some("0"),
                "u" if in_rpr => r_style.underline = attr_val(&e, "val").as_deref() != Some("none"),
                "strike" if in_rpr => r_style.strike = attr_val(&e, "val").as_deref() != Some("0"),
                "br" if in_r => {
                    if !r_text.is_empty() {
                        p_inlines.push(wrap_inlines(std::mem::take(&mut r_text), &r_style));
                    }
                    p_inlines.push(DocInline::Break);
                }
                "tab" if in_r => r_text.push('\t'),
                _ => {}
            },
            Ok(Event::Text(e)) if in_t => {
                if let Some(t) = decode_text(&e) {
                    r_text.push_str(&t);
                }
            }
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                "t" => in_t = false,
                "rPr" => in_rpr = false,
                "r" if in_r => {
                    in_r = false;
                    if !r_text.is_empty() {
                        p_inlines.push(wrap_inlines(std::mem::take(&mut r_text), &r_style));
                    }
                }
                "p" if in_p => {
                    in_p = false;
                    if in_tbl {
                        if !cur_cell.is_empty() && !p_inlines.is_empty() {
                            cur_cell.push(DocInline::Break);
                        }
                        cur_cell.append(&mut p_inlines);
                    } else {
                        let inlines = std::mem::take(&mut p_inlines);
                        push_paragraph_block(&mut blocks, p_heading, p_is_list, p_list_depth, inlines);
                    }
                }
                "tc" if in_tbl => cur_row.push(std::mem::take(&mut cur_cell)),
                "tr" if in_tbl => tbl_rows.push(std::mem::take(&mut cur_row)),
                "tbl" if in_tbl => {
                    in_tbl = false;
                    if !tbl_rows.is_empty() {
                        let mut rows = std::mem::take(&mut tbl_rows);
                        let head = Some(rows.remove(0));
                        blocks.push(DocBlock::Table { head, rows });
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    blocks
}

fn parse_pptx_slide_xml(xml: &str, slide_num: usize) -> Vec<DocBlock> {
    let mut reader = Reader::from_str(xml);
    let mut blocks: Vec<DocBlock> = vec![DocBlock::Heading {
        level: 2,
        inlines: vec![DocInline::Text(format!("Slide {slide_num}"))],
    }];

    let mut in_p = false;
    let mut in_r = false;
    let mut in_t = false;
    let mut p_inlines: Vec<DocInline> = Vec::new();
    let mut r_style = RunStyle::default();
    let mut r_text = String::new();

    let mut in_tbl = false;
    let mut tbl_rows: Vec<Vec<Vec<DocInline>>> = Vec::new();
    let mut cur_row: Vec<Vec<DocInline>> = Vec::new();
    let mut cur_cell: Vec<DocInline> = Vec::new();

    let apply_rpr = |e: &quick_xml::events::BytesStart<'_>, st: &mut RunStyle| {
        st.bold = attr_val(e, "b").as_deref() == Some("1");
        st.italic = attr_val(e, "i").as_deref() == Some("1");
        st.underline = attr_val(e, "u").is_some_and(|v| v != "none");
        st.strike = attr_val(e, "strike").is_some_and(|v| v != "noStrike");
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match local_name(e.name().as_ref()) {
                "tbl" => {
                    in_tbl = true;
                    tbl_rows.clear();
                }
                "tr" if in_tbl => cur_row.clear(),
                "tc" if in_tbl => cur_cell.clear(),
                "p" => {
                    in_p = true;
                    p_inlines.clear();
                }
                "r" if in_p => {
                    in_r = true;
                    r_style = RunStyle::default();
                    r_text.clear();
                }
                "rPr" if in_r => apply_rpr(&e, &mut r_style),
                "t" if in_r => in_t = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                "rPr" if in_r => apply_rpr(&e, &mut r_style),
                "br" if in_p => p_inlines.push(DocInline::Break),
                _ => {}
            },
            Ok(Event::Text(e)) if in_t => {
                if let Some(t) = decode_text(&e) {
                    r_text.push_str(&t);
                }
            }
            Ok(Event::End(e)) => match local_name(e.name().as_ref()) {
                "t" => in_t = false,
                "r" if in_r => {
                    in_r = false;
                    if !r_text.is_empty() {
                        p_inlines.push(wrap_inlines(std::mem::take(&mut r_text), &r_style));
                    }
                }
                "p" if in_p => {
                    in_p = false;
                    if in_tbl {
                        if !cur_cell.is_empty() && !p_inlines.is_empty() {
                            cur_cell.push(DocInline::Break);
                        }
                        cur_cell.append(&mut p_inlines);
                    } else {
                        let inlines = std::mem::take(&mut p_inlines);
                        push_paragraph_block(&mut blocks, None, false, 0, inlines);
                    }
                }
                "tc" if in_tbl => cur_row.push(std::mem::take(&mut cur_cell)),
                "tr" if in_tbl => tbl_rows.push(std::mem::take(&mut cur_row)),
                "tbl" if in_tbl => {
                    in_tbl = false;
                    if !tbl_rows.is_empty() {
                        let mut rows = std::mem::take(&mut tbl_rows);
                        let head = Some(rows.remove(0));
                        blocks.push(DocBlock::Table { head, rows });
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    blocks
}

fn open_blocks(path: &str) -> Result<(Option<String>, Vec<DocBlock>), String> {
    let file = File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("invalid office archive {path}: {e}"))?;
    let title = core_title(&mut archive);

    if is_docx(path) {
        let xml = read_zip_entry(&mut archive, "word/document.xml")
            .ok_or_else(|| format!("{path}: missing word/document.xml"))?;
        return Ok((title, parse_docx_xml(&xml)));
    }

    if is_pptx(path) {
        let mut slides: Vec<(usize, String)> = Vec::new();
        for i in 0..archive.len() {
            if let Ok(f) = archive.by_index(i) {
                if let Ok(name_cow) = f.name() {
                    let name = name_cow.into_owned();
                    if let Some(rest) = name.strip_prefix("ppt/slides/slide").and_then(|s| s.strip_suffix(".xml")) {
                        if let Ok(num) = rest.parse::<usize>() {
                            slides.push((num, name));
                        }
                    }
                }
            }
        }
        slides.sort_by_key(|(num, _)| *num);
        if slides.is_empty() {
            return Err(format!("{path}: no slides found"));
        }
        let mut blocks = Vec::new();
        for (num, name) in slides {
            if let Some(xml) = read_zip_entry(&mut archive, &name) {
                blocks.extend(parse_pptx_slide_xml(&xml, num));
            }
        }
        return Ok((title, blocks));
    }

    Err(format!("{path}: unsupported office format"))
}

/// Render `.docx` or `.pptx` into viewer `Node`s.
pub fn to_node(path: &str) -> Result<Node, String> {
    let (_title, blocks) = open_blocks(path)?;
    Ok(doc_ir::to_node(&blocks, Path::new(path).parent()))
}

/// Convert `.docx` or `.pptx` into Rana markup (`text/vnd.coqui`).
pub fn to_rana(path: &str) -> Result<OoxmlImport, String> {
    let (title, blocks) = open_blocks(path)?;
    Ok(OoxmlImport {
        title,
        content: doc_ir::to_rana(&blocks, Path::new(path).parent()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        let f = File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, body) in entries {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(body.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn parses_docx_into_node_and_rana() {
        let dir = std::env::temp_dir().join(format!("coqui-docx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("sample.docx");
        write_zip(
            &p,
            &[
                ("docProps/core.xml", "<cp:coreProperties xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>My Doc</dc:title></cp:coreProperties>"),
                (
                    "word/document.xml",
                    "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body>\
                     <w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Intro</w:t></w:r></w:p>\
                     <w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t> text</w:t></w:r></w:p>\
                     <w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/></w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>\
                     </w:body></w:document>",
                ),
            ],
        );

        let rana = to_rana(p.to_str().unwrap()).unwrap();
        assert_eq!(rana.title.as_deref(), Some("My Doc"));
        assert!(rana.content.contains("# Intro"), "{}", rana.content);
        assert!(rana.content.contains("**Bold** text"), "{}", rana.content);
        assert!(rana.content.contains("* Item"), "{}", rana.content);

        let html = crate::node::to_html(&to_node(p.to_str().unwrap()).unwrap());
        assert!(html.contains("<h1>Intro</h1>"), "{html}");
        assert!(html.contains("<strong>Bold</strong>"), "{html}");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn parses_pptx_slides_in_order() {
        let dir = std::env::temp_dir().join(format!("coqui-pptx-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("deck.pptx");
        write_zip(
            &p,
            &[
                ("ppt/slides/slide2.xml", "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:sld>"),
                ("ppt/slides/slide1.xml", "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:p><a:r><a:rPr b=\"1\"/><a:t>First</a:t></a:r></a:p></p:sld>"),
            ],
        );

        let rana = to_rana(p.to_str().unwrap()).unwrap();
        let i1 = rana.content.find("## Slide 1").unwrap();
        let i2 = rana.content.find("## Slide 2").unwrap();
        assert!(i1 < i2, "{}", rana.content);
        assert!(rana.content.contains("**First**"), "{}", rana.content);
        assert!(rana.content.contains("Second"), "{}", rana.content);

        let _ = std::fs::remove_dir_all(dir);
    }
}
