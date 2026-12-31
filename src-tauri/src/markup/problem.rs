//! What went wrong, as the page shows it: a flag that says what kind of mistake it is, then the message, with the names in
//! it set apart. Whatever finds a mistake writes an element of the class `error` with the message as its text, names in
//! backticks; this is the one place that says how it looks (`.error` in `ui/theme-base.css`).

use crate::node::Node;
use crate::tree;

/// The kinds Steel puts before a message (`Error: FreeIdentifier: ...`), and what each is called here.
const KINDS: &[(&str, &str)] = &[
    ("FreeIdentifier", "Undefined"),
    ("ArityMismatch", "Arguments"),
    ("TypeMismatch", "Type"),
    ("ContractViolation", "Contract"),
    ("ConversionError", "Conversion"),
    ("UnexpectedToken", "Syntax"),
    ("BadSyntax", "Syntax"),
    ("Parse", "Syntax"),
    ("Io", "File"),
    ("Infallible", "Error"),
    ("Generic", "Error"),
];

/// A message as its flag and what it says.
fn read(text: &str) -> (&'static str, String) {
    let text = text.trim();
    let text = text.strip_prefix("Error: ").unwrap_or(text);
    let (flag, message) = KINDS
        .iter()
        .find_map(|(kind, flag)| Some((*flag, text.strip_prefix(kind)?.strip_prefix(": ")?)))
        .unwrap_or(("Error", text));
    match message.strip_prefix("Cannot reference an identifier before its definition: ") {
        Some(name) => (flag, format!("`{name}` is not defined")),
        None => (flag, message.to_string()),
    }
}

/// The text of a message with each `name` in it as an `<em>`. One with a backtick left over is as it was.
fn names(message: &str) -> Vec<Node> {
    let bits: Vec<&str> = message.split('`').collect();
    if bits.len() % 2 == 0 {
        return vec![Node::text(message)];
    }
    let bit = |(i, s): (usize, &&str)| if i % 2 == 1 { Node::el("em", vec![Node::text(*s)]) } else { Node::text(*s) };
    bits.iter().enumerate().filter(|(_, s)| !s.is_empty()).map(bit).collect()
}

/// Give every error in the page its flag. One that has it is left alone, so a page put in another is not done twice.
pub(super) fn flag(node: &mut Node) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(children) => children.iter_mut().for_each(flag),
        Node::Rana(r) => tree::kids_mut(r).for_each(flag),
        Node::Element { attrs, children, .. } => {
            let message = match children.as_slice() {
                [Node::Text(text)] if attrs.iter().any(|(k, v)| k == "class" && v == "error") => Some(read(text)),
                _ => None,
            };
            let Some((flag_name, message)) = message else { return children.iter_mut().for_each(flag) };
            *children = vec![Node::el("strong", vec![Node::text(flag_name)]), Node::text(" ")];
            children.extend(names(&message));
        }
    }
}

/// The message of an error whose page has been drawn, without its flag and with its names in backticks again.
pub(crate) fn message(children: &[Node]) -> String {
    let said = match children {
        [Node::Element { tag, .. }, Node::Text(space), said @ ..] if tag == "strong" && space == " " => said,
        all => all,
    };
    said.iter()
        .map(|n| match n {
            Node::Text(t) => t.clone(),
            Node::Element { tag, children, .. } if tag == "em" => format!("`{}`", message(children)),
            Node::Element { children, .. } | Node::Fragment(children) => message(children),
            Node::Rana(_) => String::new(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::to_html;

    fn shown(said: &str) -> String {
        let mut node = Node::el_attrs("span", vec![("class", "error".into())], vec![Node::text(said)]);
        flag(&mut node);
        let once = to_html(&node);
        flag(&mut node);
        assert_eq!(to_html(&node), once);
        let Node::Element { children, .. } = &node else { unreachable!() };
        assert_eq!(message(children), read(said).1);
        once.trim_start_matches("<span class=\"error\">").trim_end_matches("</span>").to_string()
    }

    #[test]
    fn a_message_has_a_flag_and_its_names_are_set_apart() {
        assert_eq!(shown("Error: FreeIdentifier: Cannot reference an identifier before its definition: count"), "<strong>Undefined</strong> <em>count</em> is not defined");
        assert_eq!(shown("Error: Generic: no such thing"), "<strong>Error</strong> no such thing");
        assert_eq!(shown("`x` does not fit `y`"), "<strong>Error</strong> <em>x</em> does not fit <em>y</em>");
        assert_eq!(shown("a ` left over & <b>"), "<strong>Error</strong> a ` left over &amp; &lt;b&gt;");
    }
}
