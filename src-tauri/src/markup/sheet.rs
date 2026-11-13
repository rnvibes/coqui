//! Formulas in table cells. A body cell that starts with `=` holds a Scheme expression, worked out when the page is
//! shown; the cell shows the answer, and its source in the tooltip.
//!
//! The expression can name the table's cells the way a spreadsheet does, with the column's letter and the row's
//! number, the header being row 1: `B2` is a cell, `B2:C6` a block of cells, and a capital letter alone, `B`, is
//! every number below the header in that column. `(COL "Power level" :begin 2 :end 6)` is a column by the name in
//! its header, and the rows from `:begin` to `:end` (`:end` left out is the last). `SUM`, `AVG`, `MIN`, `MAX` and
//! `COUNT` take numbers and lists of them, and are the same in lower case. Everything else is the Scheme a
//! `<script>` has.
//!
//! An empty cell is 0 on its own and left out of a list; a cell of text is an error where a number is needed. A
//! formula can use the answer of another by naming its cell, but a column (`B`, `COL`) leaves the formula cells out.
//! A formula that comes back to itself is an error in its cell: `circular reference`.

use std::collections::HashMap;

use crate::node::Node;
use crate::script::{Session, Shown};

/// What a formula cell says, or None when the cell is not one: the text after `=`, without a closing `=`.
pub(super) fn formula_of(raw: &str) -> Option<&str> {
    let body = raw.trim().strip_prefix('=')?.trim();
    Some(body.strip_suffix('=').map(str::trim).unwrap_or(body))
}

/// A cell the formula names, as a column from 0 and a row from 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Ref {
    Cell(usize, usize),
    Block(usize, usize, usize, usize),
}

fn column_number(letters: &str) -> usize {
    letters.bytes().fold(0, |n, b| n * 26 + (b - b'A' + 1) as usize) - 1
}

/// `B2` as (column 1, row 2).
fn cell_ref(atom: &str) -> Option<(usize, usize)> {
    let letters = atom.bytes().take_while(u8::is_ascii_uppercase).count();
    let digits = &atom[letters..];
    if !(1..=2).contains(&letters) || digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) || digits.starts_with('0') {
        return None;
    }
    Some((column_number(&atom[..letters]), digits.parse().ok()?))
}

/// The formula as Scheme, with the cells it names, in the order they were found.
pub(super) fn rewrite(body: &str) -> (String, Vec<Ref>) {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut refs = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            // a string, as it is
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '"' {
                j += if chars[j] == '\\' { 2 } else { 1 };
            }
            let end = (j + 1).min(chars.len());
            out.extend(&chars[i..end]);
            i = end;
        } else if c == ';' {
            while i < chars.len() && chars[i] != '\n' {
                out.push(chars[i]);
                i += 1;
            }
        } else if c.is_whitespace() || "()'`,".contains(c) {
            out.push(c);
            i += 1;
        } else {
            let mut j = i;
            while j < chars.len() && !chars[j].is_whitespace() && !"()'`,\";".contains(chars[j]) {
                j += 1;
            }
            let atom: String = chars[i..j].iter().collect();
            out.push_str(&atom_source(&atom, &mut refs));
            i = j;
        }
    }
    (out, refs)
}

fn atom_source(atom: &str, refs: &mut Vec<Ref>) -> String {
    if let Some((a, b)) = atom.split_once(':') {
        if let (Some((c1, r1)), Some((c2, r2))) = (cell_ref(a), cell_ref(b)) {
            let (c1, c2, r1, r2) = (c1.min(c2), c1.max(c2), r1.min(r2), r1.max(r2));
            refs.push(Ref::Block(c1, r1, c2, r2));
            return format!("(__range __t {c1} {r1} {c2} {r2})");
        }
    }
    if let Some((c, r)) = cell_ref(atom) {
        refs.push(Ref::Cell(c, r));
        return format!("(__ref __t {c} {r})");
    }
    if atom.len() == 1 && atom.as_bytes()[0].is_ascii_uppercase() {
        return format!("(__column __t {})", column_number(atom));
    }
    match atom.to_ascii_lowercase().as_str() {
        "sum" => "SUM".into(),
        "avg" => "AVG".into(),
        "min" => "MIN".into(),
        "max" => "MAX".into(),
        "count" => "COUNT".into(),
        _ => atom.to_string(),
    }
}

/// A column's name as it is compared: letters and digits only, in lower case, so `Power level`, `:power-level` and
/// `powerLevel` are one name.
pub fn column_key(name: String) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A number as a cell's text says it: `1,234.5` is 1234.5.
pub(super) fn number_of(text: &str) -> Option<f64> {
    let t: String = text.trim().chars().filter(|&c| c != ',').collect();
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
        return None;
    }
    t.parse::<f64>().ok().filter(|n| n.is_finite())
}

/// A number as it is shown: no `.0` on a whole one, and no tail of digits on the sum 0.1 + 0.2.
fn pretty(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        return format!("{n:.0}");
    }
    let s = format!("{:.10}", n);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Steel's message without its `Error: Generic:` front, which says nothing to the person who wrote a cell.
fn tidy(why: &str) -> String {
    let why = why.trim().strip_prefix("Error:").unwrap_or(why).trim();
    match why.split_once(": ") {
        Some((kind, rest)) if !kind.is_empty() && kind.chars().all(|c| c.is_ascii_alphabetic()) && kind.starts_with(char::is_uppercase) && !kind.contains(' ') => rest.trim().to_string(),
        _ => why.to_string(),
    }
}

fn scheme_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn plain(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(c) => c.iter().for_each(|n| plain(n, out)),
        Node::Element { children, .. } => children.iter().for_each(|n| plain(n, out)),
    }
}

/// The rows of a table, header first, as the cells of each.
fn rows_of(table: &mut Node) -> (bool, Vec<&mut Vec<Node>>) {
    let mut header = false;
    let mut rows = Vec::new();
    if let Node::Element { children, .. } = table {
        for part in children.iter_mut() {
            if let Node::Element { tag, children: trs, .. } = part {
                header |= tag == "thead";
                for tr in trs.iter_mut() {
                    if let Node::Element { children: cells, .. } = tr {
                        rows.push(cells);
                    }
                }
            }
        }
    }
    (header, rows)
}

enum State {
    Working,
    Done(Result<String, String>),
}

struct Sheet {
    header: bool,
    /// Each cell's text, and the formula when it is one.
    cells: Vec<Vec<(String, Option<String>)>>,
    state: HashMap<(usize, usize), State>,
}

impl Sheet {
    fn is_formula(&self, row: usize, col: usize) -> bool {
        self.cells.get(row).and_then(|r| r.get(col)).is_some_and(|c| c.1.is_some())
    }

    /// The table as Scheme data: whether it has a header, then the rows. A formula cell is `(f answer)`.
    fn literal(&self) -> String {
        let mut out = String::from(if self.header { "'(#t" } else { "'(#f" });
        for (r, row) in self.cells.iter().enumerate() {
            out.push_str(" (");
            for (c, (text, formula)) in row.iter().enumerate() {
                if c > 0 {
                    out.push(' ');
                }
                if formula.is_some() {
                    let answer = match self.state.get(&(r, c)) {
                        Some(State::Done(Ok(a))) => number_of(a).map_or_else(|| scheme_string(a), |n| n.to_string()),
                        _ => "#f".into(),
                    };
                    out.push_str(&format!("(f {answer})"));
                } else if self.header && r == 0 {
                    out.push_str(&scheme_string(text));
                } else {
                    out.push_str(&number_of(text).map_or_else(|| scheme_string(text), |n| n.to_string()));
                }
            }
            out.push(')');
        }
        out.push(')');
        out
    }

    fn work(&mut self, row: usize, col: usize, session: &mut Session) -> Result<String, String> {
        match self.state.get(&(row, col)) {
            Some(State::Done(r)) => return r.clone(),
            Some(State::Working) => return Err("circular reference".into()),
            None => {}
        }
        self.state.insert((row, col), State::Working);
        let result = self.run(row, col, session);
        self.state.insert((row, col), State::Done(result.clone()));
        result
    }

    fn run(&mut self, row: usize, col: usize, session: &mut Session) -> Result<String, String> {
        let body = self.cells[row][col].1.clone().unwrap_or_default();
        if body.is_empty() {
            return Err("the formula is empty".into());
        }
        if !crate::script::is_pure(&body) {
            return Err("a formula cannot define names".into());
        }
        let (scheme, refs) = rewrite(&body);
        // what it names is worked out first
        for r in refs {
            let (c1, r1, c2, r2) = match r {
                Ref::Cell(c, r) => (c, r, c, r),
                Ref::Block(c1, r1, c2, r2) => (c1, r1, c2, r2),
            };
            for rr in r1.saturating_sub(1)..r2.min(self.cells.len()) {
                for cc in c1..=c2 {
                    if self.is_formula(rr, cc) {
                        // a loop is the answer of every formula in it; any other failure is only seen when its cell is read
                        if let Err(why) = self.work(rr, cc, session) {
                            if why == "circular reference" {
                                return Err(why);
                            }
                        }
                    }
                }
            }
        }
        let source = format!(
            "(let ([__t {}]) (let ([COL (lambda (name . opts) (__column-named __t name opts))]) (__show-answer {scheme})))",
            self.literal()
        );
        match session.eval(&source) {
            Ok(Shown::Text(t)) => Ok(number_of(&t).map_or(t, pretty)),
            Ok(Shown::Page(_)) => Err("a formula gives a number or text".into()),
            Err(why) => Err(tidy(&why)),
        }
    }
}

/// Work out the formulas of a table whose cells say `data-formula`, and put the answers in their cells.
pub(super) fn evaluate(table: &mut Node, session: &mut Session) {
    let (header, rows) = rows_of(table);
    let mut sheet = Sheet { header, cells: Vec::new(), state: HashMap::new() };
    for (r, row) in rows.iter().enumerate() {
        let mut cells = Vec::new();
        for cell in row.iter() {
            let formula = match cell {
                Node::Element { attrs, .. } if !(header && r == 0) => attrs.iter().find(|(k, _)| k == "data-formula").and_then(|(_, v)| formula_of(v)).map(str::to_string),
                _ => None,
            };
            let mut text = String::new();
            plain(cell, &mut text);
            cells.push((text.trim().to_string(), formula));
        }
        sheet.cells.push(cells);
    }
    let positions: Vec<(usize, usize)> = (0..sheet.cells.len()).flat_map(|r| (0..sheet.cells[r].len()).map(move |c| (r, c))).filter(|&(r, c)| sheet.is_formula(r, c)).collect();
    for &(r, c) in &positions {
        let _ = sheet.work(r, c, session);
    }
    let (_, mut rows) = rows_of(table);
    for (r, c) in positions {
        let Some(Node::Element { attrs, children, .. }) = rows.get_mut(r).and_then(|row| row.get_mut(c)) else { continue };
        let source = attrs.iter().find(|(k, _)| k == "data-formula").map(|(_, v)| v.clone()).unwrap_or_default();
        attrs.retain(|(k, _)| k != "data-formula");
        let (class, text) = match sheet.state.remove(&(r, c)) {
            Some(State::Done(Ok(answer))) => ("formula", answer),
            Some(State::Done(Err(why))) => ("formula error", why),
            _ => ("formula error", "not worked out".into()),
        };
        attrs.push(("class".into(), class.into()));
        attrs.push(("title".into(), source));
        *children = vec![Node::text(text)];
    }
    if let Node::Element { attrs, .. } = table {
        attrs.retain(|(k, _)| k != "data-sheet");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_formula_is_the_text_after_the_equals_sign() {
        assert_eq!(formula_of("= (SUM B)"), Some("(SUM B)"));
        assert_eq!(formula_of("=(SUM B)"), Some("(SUM B)"));
        assert_eq!(formula_of(" = fold+ 0 = "), Some("fold+ 0"));
        assert_eq!(formula_of("=B2"), Some("B2"));
        assert_eq!(formula_of("2 = 2"), None);
        assert_eq!(formula_of("\\= not one"), None);
        assert_eq!(formula_of(""), None);
    }

    #[test]
    fn cells_blocks_and_columns_are_named_like_a_spreadsheet() {
        let (s, refs) = rewrite("(SUM B2:C6 B A10 AB3 (* B2 c2) \"B2 in a string\" ; B9\n sum)");
        assert_eq!(
            s,
            "(SUM (__range __t 1 2 2 6) (__column __t 1) (__ref __t 0 10) (__ref __t 27 3) (* (__ref __t 1 2) c2) \"B2 in a string\" ; B9\n SUM)"
        );
        assert_eq!(refs, [Ref::Block(1, 2, 2, 6), Ref::Cell(0, 10), Ref::Cell(27, 3), Ref::Cell(1, 2)]);
        // only a capital letter alone is a column; a word is a word
        let (s, _) = rewrite("(IF x Total B0 B01 ABC1 :begin)");
        assert_eq!(s, "(IF x Total B0 B01 ABC1 :begin)");
        // a block written backwards is the same block
        assert_eq!(rewrite("C6:B2").1, [Ref::Block(1, 2, 2, 6)]);
    }

    #[test]
    fn numbers_are_read_as_people_write_them() {
        assert_eq!(number_of("1,234.5"), Some(1234.5));
        assert_eq!(number_of(" -7 "), Some(-7.0));
        assert_eq!(number_of("132999"), Some(132999.0));
        for no in ["", "n/a", "12 apples", "-", "1.2.3", "inf", "NaN"] {
            assert_eq!(number_of(no), None, "{no}");
        }
    }
}
