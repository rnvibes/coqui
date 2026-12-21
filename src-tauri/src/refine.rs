//! A text file Coqui has no routine for is offered to the model of new chats: markup it knows is translated to Rana, and
//! prose with a structure it can see gets headings and lists. Anything it does not recognize, and any answer that cannot
//! be trusted, leaves the file as it is: the caller then keeps the text verbatim.

use std::collections::HashMap;

/// What the model is told. It is asked for a small part of Rana, so that there is little to get wrong.
const SYSTEM: &str = "You convert a text file into Rana markup. Rana: `# Heading`, `## Subheading`; paragraphs are \
separated by a blank line; bullet lists use `* item` (nested `** item`); numbered lists use `+ item`; code is fenced \
with ```. Use nothing else. Never add, remove, reorder, summarize or correct any words: change only the markup. If the \
text is in another markup language, translate its markup. If it is plain prose with clear headings or lists, mark them. \
If you recognize no markup and no structure, or it is source code, data or a log, answer with exactly UNSTRUCTURED. \
Answer with the converted text only.";

const NO_STRUCTURE: &str = "UNSTRUCTURED";

/// The most of a file given to the model at once, and the most of a file given to it at all.
const CHUNK_BYTES: usize = 6000;
const MOST_BYTES: usize = 120_000;

/// Kinds of file whose lines mean what they say: code and data are never offered to the model.
const VERBATIM: &[&str] = &[
    "c", "cc", "cpp", "h", "hpp", "rs", "go", "java", "kt", "swift", "m", "js", "mjs", "ts", "jsx", "tsx", "py", "rb", "pl", "php", "lua", "sh", "zsh", "bash", "fish", "ps1", "sql", "scm", "lisp", "clj", "el", "hs", "ml", "ex", "exs", "css", "scss", "json", "jsonl", "yaml", "yml", "toml", "ini", "cfg", "conf", "env", "xml", "svg", "plist", "csv", "tsv", "log", "diff", "patch", "lock", "bib",
];

pub fn offered(path: &std::path::Path, text: &str) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    !VERBATIM.contains(&ext.as_str()) && !text.trim().is_empty() && text.len() <= MOST_BYTES
}

/// The text cut at blank lines into pieces the model can take, never inside a ``` fence. None when a piece would still
/// be too big.
fn chunks(text: &str) -> Option<Vec<String>> {
    let mut blocks = vec![String::new()];
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        blocks.last_mut()?.push_str(line);
        if !fenced && line.trim().is_empty() {
            blocks.push(String::new());
        }
    }
    let mut out = vec![String::new()];
    for block in blocks {
        if block.len() > CHUNK_BYTES {
            return None;
        }
        if out.last()?.len() + block.len() > CHUNK_BYTES {
            out.push(String::new());
        }
        out.last_mut()?.push_str(&block);
    }
    out.retain(|c| !c.trim().is_empty());
    Some(out)
}

fn words(text: &str) -> HashMap<String, usize> {
    let mut found = HashMap::new();
    for word in text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        *found.entry(word.to_lowercase()).or_insert(0) += 1;
    }
    found
}

/// Whether `answer` can stand for `source`: it makes up next to no words, keeps most of them (markup of another language
/// takes some with it), and brings in nothing that Rana would run or fetch.
fn trusted(source: &str, answer: &str) -> bool {
    if ["@(", "<transclude", "<image"].iter().any(|t| answer.contains(t)) {
        return false;
    }
    let (had, has) = (words(source), words(answer));
    let total = |m: &HashMap<String, usize>| m.values().sum::<usize>();
    let shared: usize = has.iter().map(|(w, n)| (*n).min(had.get(w).copied().unwrap_or(0))).sum();
    total(&has) > 0 && shared * 100 >= total(&has) * 95 && shared * 100 >= total(&had) * 70
}

/// The answer without the fence a model may put round the whole of it.
fn unwrapped(answer: &str) -> &str {
    let t = answer.trim();
    match t.strip_prefix("```").and_then(|rest| rest.strip_suffix("```")) {
        Some(inner) => inner.split_once('\n').map_or(t, |(_, body)| body.trim()),
        None => t,
    }
}

/// The text as Rana, asking `ask(system, piece)` for each piece. None when it is not recognized or an answer fails:
/// then none of it is used.
pub fn to_rana(text: &str, mut ask: impl FnMut(&str, &str) -> Result<String, String>) -> Option<String> {
    let mut out = Vec::new();
    for piece in chunks(text)? {
        let answer = ask(SYSTEM, &piece).ok()?;
        let answer = unwrapped(&answer);
        if answer.starts_with(NO_STRUCTURE) || !trusted(&piece, answer) {
            return None;
        }
        out.push(answer.to_string());
    }
    (!out.is_empty()).then(|| out.join("\n\n") + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RST: &str = "Soup\n====\n\nBring the stock to a boil.\n\n- onions\n- leeks\n";

    #[test]
    fn an_answer_that_only_changes_markup_is_used() {
        let rana = "# Soup\n\nBring the stock to a boil.\n\n* onions\n* leeks";
        assert_eq!(to_rana(RST, |_, _| Ok(format!("```rana\n{rana}\n```"))).as_deref(), Some(&*format!("{rana}\n")));
    }

    #[test]
    fn unrecognized_failed_invented_lost_or_runnable_answers_are_not_used() {
        for answer in [
            "UNSTRUCTURED",
            "# Soup\n\nA hearty winter recipe that the whole family will love.",
            "# Soup",
            "# Soup\n\nBring the stock to a boil. @(boom)\n\n* onions\n* leeks",
        ] {
            assert_eq!(to_rana(RST, |_, _| Ok(answer.to_string())), None, "{answer}");
        }
        assert_eq!(to_rana(RST, |_, _| Err("no model".to_string())), None);
    }

    #[test]
    fn a_long_text_is_asked_for_in_pieces_and_put_back_in_order() {
        let text: String = (0..400).map(|n| format!("Paragraph number {n} says something.\n\n")).collect();
        let mut asked = 0;
        let out = to_rana(&text, |_, piece| {
            asked += 1;
            assert!(piece.len() <= CHUNK_BYTES);
            Ok(piece.trim().to_string())
        })
        .unwrap();
        assert!(asked > 1);
        assert_eq!(words(&out), words(&text));
        assert!(out.find("number 3 ").unwrap() < out.find("number 399 ").unwrap());
    }

    #[test]
    fn code_and_data_are_not_offered() {
        assert!(!offered(std::path::Path::new("a.rs"), "fn main() {}"));
        assert!(offered(std::path::Path::new("a.rst"), RST));
        assert!(offered(std::path::Path::new("README"), RST));
    }
}
