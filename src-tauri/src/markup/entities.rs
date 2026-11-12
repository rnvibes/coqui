//! Character references in prose: `&darr;` is `↓`, `&#8595;` and `&#x2193;` are too. Only a chosen set of
//! names is known (arrows, maths, logic, fractions, Greek, bullets); any other `&name;` stays as typed.
//! The text then holds the character itself, and the writer escapes it like any other text, so nothing a
//! reference stands for can become markup.

const NAMES: &[(&str, &str)] = &[
    // arrows
    ("larr", "←"), ("rarr", "→"), ("uarr", "↑"), ("darr", "↓"), ("harr", "↔"), ("varr", "↕"),
    ("lArr", "⇐"), ("rArr", "⇒"), ("uArr", "⇑"), ("dArr", "⇓"), ("hArr", "⇔"),
    ("nwarr", "↖"), ("nearr", "↗"), ("searr", "↘"), ("swarr", "↙"), ("crarr", "↵"),
    // arithmetic and relations
    ("plusmn", "±"), ("times", "×"), ("divide", "÷"), ("minus", "−"), ("lowast", "∗"), ("sdot", "⋅"),
    ("radic", "√"), ("infin", "∞"), ("sum", "∑"), ("prod", "∏"), ("int", "∫"), ("part", "∂"), ("nabla", "∇"),
    ("ne", "≠"), ("le", "≤"), ("ge", "≥"), ("asymp", "≈"), ("equiv", "≡"), ("prop", "∝"), ("sim", "∼"), ("cong", "≅"),
    ("ang", "∠"), ("perp", "⊥"), ("deg", "°"), ("micro", "µ"), ("permil", "‰"),
    ("sup1", "¹"), ("sup2", "²"), ("sup3", "³"),
    // sets and logic
    ("forall", "∀"), ("exist", "∃"), ("empty", "∅"), ("isin", "∈"), ("notin", "∉"), ("ni", "∋"),
    ("sub", "⊂"), ("sup", "⊃"), ("sube", "⊆"), ("supe", "⊇"), ("cap", "∩"), ("cup", "∪"),
    ("and", "∧"), ("or", "∨"), ("not", "¬"), ("oplus", "⊕"), ("top", "⊤"), ("bot", "⊥"),
    ("vdash", "⊢"), ("vDash", "⊨"), ("there4", "∴"), ("because", "∵"), ("check", "✓"), ("cross", "✗"),
    // fractions
    ("frac12", "½"), ("frac13", "⅓"), ("frac23", "⅔"), ("frac14", "¼"), ("frac34", "¾"),
    ("frac15", "⅕"), ("frac25", "⅖"), ("frac35", "⅗"), ("frac45", "⅘"), ("frac16", "⅙"), ("frac56", "⅚"),
    ("frac18", "⅛"), ("frac38", "⅜"), ("frac58", "⅝"), ("frac78", "⅞"), ("frasl", "⁄"),
    // bullets and marks
    ("bull", "•"), ("middot", "·"), ("cir", "○"), ("squ", "□"), ("squf", "▪"), ("loz", "◊"), ("hellip", "…"),
    ("ndash", "–"), ("mdash", "—"), ("nbsp", "\u{a0}"),
    // Greek
    ("alpha", "α"), ("beta", "β"), ("gamma", "γ"), ("delta", "δ"), ("epsilon", "ε"), ("zeta", "ζ"), ("eta", "η"),
    ("theta", "θ"), ("lambda", "λ"), ("mu", "μ"), ("pi", "π"), ("rho", "ρ"), ("sigma", "σ"), ("tau", "τ"),
    ("phi", "φ"), ("chi", "χ"), ("psi", "ψ"), ("omega", "ω"),
    ("Gamma", "Γ"), ("Delta", "Δ"), ("Theta", "Θ"), ("Lambda", "Λ"), ("Pi", "Π"), ("Sigma", "Σ"), ("Phi", "Φ"),
    ("Psi", "Ψ"), ("Omega", "Ω"),
    // the five a writer may want literally
    ("lt", "<"), ("gt", ">"), ("amp", "&"), ("quot", "\""), ("apos", "'"),
];

/// The reference at the start of `s`: its length in bytes and the text it stands for.
pub(super) fn entity(s: &str) -> Option<(usize, String)> {
    let body = s.strip_prefix('&')?;
    let end = body.bytes().take(32).position(|b| b == b';')?; // the longest name is far shorter
    let name = &body[..end];
    let text = if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) if !hex.is_empty() && hex.len() <= 6 => u32::from_str_radix(hex, 16).ok()?,
            Some(_) => return None,
            None if !num.is_empty() && num.len() <= 7 && num.bytes().all(|b| b.is_ascii_digit()) => num.parse().ok()?,
            None => return None,
        };
        let c = char::from_u32(code).filter(|c| !c.is_control())?;
        c.to_string()
    } else {
        NAMES.iter().find(|(n, _)| *n == name)?.1.to_string()
    };
    Some((end + 2, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_and_numbers_are_read() {
        assert_eq!(entity("&darr; x"), Some((6, "↓".into())));
        assert_eq!(entity("&#8595;"), Some((7, "↓".into())));
        assert_eq!(entity("&#x2193;"), Some((8, "↓".into())));
        assert_eq!(entity("&frac12;"), Some((8, "½".into())));
        assert_eq!(entity("&lArr;"), Some((6, "⇐".into())));
    }

    #[test]
    fn anything_else_is_left_alone() {
        for s in ["&foo;", "&darr", "& darr;", "&;", "&#;", "&#x;", "&#xZZ;", "&#0;", "&#1;", "&#99999999;", "&#xD800;", "&DARR;", "darr;"] {
            assert_eq!(entity(s), None, "{s}");
        }
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = NAMES.iter().map(|(n, _)| *n).collect();
        names.sort();
        let all = names.len();
        names.dedup();
        assert_eq!(names.len(), all);
    }
}
