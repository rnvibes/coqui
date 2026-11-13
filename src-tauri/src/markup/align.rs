//! Lining up a pipe table's pipes in the source: every column as wide as its widest cell, the text of a cell
//! placed as its column is aligned (a `---:` column is padded on the left, so its numbers end together), and the row
//! of dashes redrawn to match. The cells say the same, so the page is the same; only the source is tidier.

use unicode_width::UnicodeWidthStr;

use super::table::{separator, split_row, Align};

/// A table's lines (each ending in a newline, but perhaps the last), lined up. The lines are those the parser read as one table.
pub fn align_table(text: &str) -> String {
    let had_final_newline = text.ends_with('\n');
    let lines: Vec<&str> = text.trim_end_matches('\n').split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let crlf = text.contains("\r\n");
    let indent: String = lines[0].chars().take_while(|c| c.is_whitespace()).collect();
    let aligns = lines.get(1).and_then(|l| separator(l));
    let rows: Vec<Option<Vec<String>>> = lines
        .iter()
        .enumerate()
        .map(|(n, line)| if n == 1 && aligns.is_some() { None } else { Some(split_row(line).into_iter().map(|(a, b)| line[a..b].trim().to_string()).collect()) })
        .collect();
    let columns = rows.iter().flatten().map(Vec::len).chain(aligns.iter().map(Vec::len)).max().unwrap_or(0);
    let mut width = vec![1usize; columns];
    for row in rows.iter().flatten() {
        for (c, cell) in row.iter().enumerate() {
            width[c] = width[c].max(cell.width());
        }
    }
    let align_of = |c: usize| aligns.as_ref().and_then(|a| a.get(c)).copied().unwrap_or(Align::None);

    let mut out = Vec::new();
    for row in &rows {
        let line = match row {
            Some(cells) => {
                let padded: Vec<String> = cells
                    .iter()
                    .enumerate()
                    .map(|(c, cell)| {
                        let gap = width[c] - cell.width();
                        match align_of(c) {
                            Align::Right => format!("{}{cell}", " ".repeat(gap)),
                            Align::Center => format!("{}{cell}{}", " ".repeat(gap / 2), " ".repeat(gap - gap / 2)),
                            _ => format!("{cell}{}", " ".repeat(gap)),
                        }
                    })
                    .collect();
                format!("{indent}| {} |", padded.join(" | ")).trim_end().to_string()
            }
            None => {
                let marks: Vec<String> = (0..aligns.as_ref().map_or(0, Vec::len))
                    .map(|c| {
                        let dashes = |n: usize| "-".repeat(n);
                        let w = width[c];
                        match align_of(c) {
                            Align::Left => format!(":{}", dashes(w + 1)),
                            Align::Right => format!("{}:", dashes(w + 1)),
                            Align::Center => format!(":{}:", dashes(w)),
                            Align::None => dashes(w + 2),
                        }
                    })
                    .collect();
                format!("{indent}|{}|", marks.join("|"))
            }
        };
        out.push(line);
    }
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut s = out.join(eol);
    if had_final_newline {
        s.push_str(eol);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_as_wide_as_their_widest_cell_and_pad_as_they_align() {
        let t = "Name | Power | Age\n|:---|---:|:-:|\n| Goku | 132999 | 24 |\n| Tien Shin Han | 2,231 | 28 |\n";
        assert_eq!(
            align_table(t),
            "| Name          |  Power | Age |\n|:--------------|-------:|:---:|\n| Goku          | 132999 | 24  |\n| Tien Shin Han |  2,231 | 28  |\n"
        );
    }

    #[test]
    fn it_changes_nothing_that_is_already_lined_up() {
        let t = "| a   | bb |\n|-----|----|\n| ccc | d  |\n";
        assert_eq!(align_table(t), t);
        let once = align_table("a|b\n-|-\nlonger cell|x\n");
        assert_eq!(align_table(&once), once);
    }

    #[test]
    fn pipes_in_code_links_and_escapes_are_not_cell_edges_and_wide_text_counts_double() {
        let t = "| a | `x|y` | [[T|label]] | \\| |\n|---|---|---|---|\n| 日本 | é | b | c |\n";
        let out = align_table(t);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "| a    | `x|y` | [[T|label]] | \\| |");
        assert_eq!(lines[2], "| 日本 | é     | b           | c  |");
    }

    #[test]
    fn a_short_row_stays_short_an_empty_cell_stays_and_no_header_is_fine() {
        assert_eq!(align_table("| Total | = (SUM B) | |\n| x |\n"), "| Total | = (SUM B) |   |\n| x     |\n");
        assert_eq!(align_table("1|22\n333|4\n"), "| 1   | 22 |\n| 333 | 4  |\n");
    }

    #[test]
    fn the_end_of_the_text_and_the_line_ends_are_kept() {
        assert_eq!(align_table("a|b\n-|-"), "| a | b |\n|---|---|");
        assert_eq!(align_table("a|b\r\n-|-\r\n"), "| a | b |\r\n|---|---|\r\n");
    }
}
