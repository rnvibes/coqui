//! Built-in pure-Rust UI primitives (`<callout>`, `<well>`, `<card>`, `<banner>`, `<quote>`,
//! `<toggle>`, `<columns>`, `<col>`, `<tabs>`, `<tab>`, `<spoiler>`, `<badge>`, `<pill>`,
//! `<kbd>`, `<progress>`, `<stat>`, `<backlinks/>`, `<toc/>`).
//!
//! Expanded during the resolve pass when no user `(def-xml ...)` script overrides the tag name.

use super::passes::Vault;
use crate::node::Node;

fn node_text(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(children) | Node::Element { children, .. } => {
            children.iter().for_each(|c| node_text(c, out));
        }
        Node::Rana(r) => crate::tree::kids(r).for_each(|c| node_text(c, out)),
    }
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let target = format!("x:{key}");
    attrs
        .iter()
        .find(|(k, _)| k == key || k == &target)
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

fn flag(attrs: &[(String, String)], key: &str) -> bool {
    let attr_key = format!("x:{key}");
    let flag_key = format!("flag:{key}");
    attrs
        .iter()
        .any(|(k, v)| (k == key || k == &attr_key || k == &flag_key) && v != "false" && v != "0")
}

pub(super) fn is_inline_ui_tag(name: &str) -> bool {
    matches!(name, "badge" | "pill" | "kbd" | "spoiler" | "progress")
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

fn clean_ident(s: &str, fallback: &str) -> String {
    let lower = s.trim().to_ascii_lowercase();
    if !lower.is_empty() && lower.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        lower
    } else {
        fallback.to_string()
    }
}

/// What an `icon="…"` draws, in a `span` of class `class`: `ph-NAME` is the Phosphor icon of that name
/// (`icon="ph-lightbulb"`, as phosphoricons.com names it, in its regular weight); anything else is the text itself.
fn icon_span(class: &str, icon: &str) -> Node {
    let phosphor = icon
        .strip_prefix("ph-")
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    let kid = match phosphor {
        Some(n) => Node::el_attrs("span", vec![("class", format!("ph ph-{n}"))], vec![]),
        None => Node::text(icon),
    };
    Node::el_attrs("span", vec![("class", class.into())], vec![kid])
}

pub(super) fn expand(
    name: &str,
    attrs: &[(String, String)],
    children: &mut Vec<Node>,
    explicit_inline: bool,
    vault: &dyn Vault,
    scope: Option<&str>,
) -> Option<Node> {
    match name {
        "chart" => Some(super::chart::expand_chart_xml(attrs, children)),
        "axis" | "indicator" | "series" | "slice" | "node" | "edge" | "option" => {
            Some(super::chart::expand_chart_child_xml(name, attrs, std::mem::take(children)))
        }
        "callout" => {
            let raw_type = attr(attrs, "type").unwrap_or("note");
            let kind = match raw_type.trim().to_ascii_lowercase().as_str() {
                "warning" => "warn".to_string(),
                "error" => "danger".to_string(),
                "success" => "tip".to_string(),
                other => clean_ident(other, "note"),
            };
            let icon = attr(attrs, "icon").unwrap_or(match kind.as_str() {
                "info" => "ℹ",
                "warn" => "⚠",
                "tip" => "✦",
                "danger" => "✕",
                _ => "✎",
            });
            let title = attr(attrs, "title");
            let fold = flag(attrs, "fold");
            let open = flag(attrs, "open");
            let class = format!("ui-callout ui-callout-{kind}");
            let body = Node::el_attrs(
                "div",
                vec![("class", "ui-callout-body".into())],
                std::mem::take(children),
            );
            let icon_node = icon_span("ui-callout-icon", icon);
            if fold {
                let summary_label = title.map(str::to_string).unwrap_or_else(|| capitalize(&kind));
                let summary = Node::el_attrs(
                    "summary",
                    vec![("class", "ui-callout-title".into())],
                    vec![icon_node, Node::el("strong", vec![Node::text(summary_label)])],
                );
                let mut el_attrs = vec![("class", class)];
                if open {
                    el_attrs.push(("open", String::new()));
                }
                Some(Node::el_attrs("details", el_attrs, vec![summary, body]))
            } else if let Some(t) = title {
                let header = Node::el_attrs(
                    "div",
                    vec![("class", "ui-callout-title".into())],
                    vec![icon_node, Node::el("strong", vec![Node::text(t)])],
                );
                Some(Node::el_attrs("aside", vec![("class", class)], vec![header, body]))
            } else {
                Some(Node::el_attrs("aside", vec![("class", class)], vec![icon_node, body]))
            }
        }
        "well" => Some(Node::el_attrs(
            "div",
            vec![("class", "ui-well".into())],
            std::mem::take(children),
        )),
        "card" => {
            let title = attr(attrs, "title");
            let subtitle = attr(attrs, "subtitle");
            let footer = attr(attrs, "footer");
            let mut card_kids = Vec::new();
            if title.is_some() || subtitle.is_some() {
                let mut hdr_kids = Vec::new();
                if let Some(t) = title {
                    hdr_kids.push(Node::el_attrs(
                        "strong",
                        vec![("class", "ui-card-title".into())],
                        vec![Node::text(t)],
                    ));
                }
                if let Some(sub) = subtitle {
                    hdr_kids.push(Node::el_attrs(
                        "span",
                        vec![("class", "ui-card-subtitle".into())],
                        vec![Node::text(sub)],
                    ));
                }
                card_kids.push(Node::el_attrs(
                    "header",
                    vec![("class", "ui-card-header".into())],
                    hdr_kids,
                ));
            }
            card_kids.push(Node::el_attrs(
                "div",
                vec![("class", "ui-card-body".into())],
                std::mem::take(children),
            ));
            if let Some(f) = footer {
                card_kids.push(Node::el_attrs(
                    "footer",
                    vec![("class", "ui-card-footer".into())],
                    vec![Node::text(f)],
                ));
            }
            Some(Node::el_attrs("div", vec![("class", "ui-card".into())], card_kids))
        }
        "banner" => {
            let icon = attr(attrs, "icon");
            let title = attr(attrs, "title");
            let mut banner_kids = Vec::new();
            if let Some(ic) = icon {
                banner_kids.push(icon_span("ui-banner-icon", ic));
            }
            let mut content_kids = Vec::new();
            if let Some(t) = title {
                content_kids.push(Node::el_attrs(
                    "strong",
                    vec![("class", "ui-banner-title".into())],
                    vec![Node::text(t)],
                ));
            }
            let body_kids = std::mem::take(children);
            if !body_kids.is_empty() {
                content_kids.push(Node::el_attrs(
                    "div",
                    vec![("class", "ui-banner-body".into())],
                    body_kids,
                ));
            }
            banner_kids.push(Node::el_attrs(
                "div",
                vec![("class", "ui-banner-content".into())],
                content_kids,
            ));
            Some(Node::el_attrs(
                "header",
                vec![("class", "ui-banner".into())],
                banner_kids,
            ))
        }
        "quote" => {
            let by = attr(attrs, "by").or_else(|| attr(attrs, "author"));
            let cite = attr(attrs, "cite").or_else(|| attr(attrs, "source"));
            let mut quote_kids = vec![Node::el_attrs(
                "div",
                vec![("class", "ui-quote-body".into())],
                std::mem::take(children),
            )];
            if by.is_some() || cite.is_some() {
                let mut footer_kids = Vec::new();
                match (by, cite) {
                    (Some(b), Some(c)) => {
                        footer_kids.push(Node::text(format!("— {b}, ")));
                        footer_kids.push(Node::el("cite", vec![Node::text(c)]));
                    }
                    (Some(b), None) => {
                        footer_kids.push(Node::text(format!("— {b}")));
                    }
                    (None, Some(c)) => {
                        footer_kids.push(Node::text("— "));
                        footer_kids.push(Node::el("cite", vec![Node::text(c)]));
                    }
                    (None, None) => {}
                }
                quote_kids.push(Node::el_attrs(
                    "footer",
                    vec![("class", "ui-quote-footer".into())],
                    footer_kids,
                ));
            }
            Some(Node::el_attrs(
                "blockquote",
                vec![("class", "ui-quote".into())],
                quote_kids,
            ))
        }
        "toggle" => {
            let title = attr(attrs, "title")
                .or_else(|| attr(attrs, "summary"))
                .unwrap_or("Details");
            let open = flag(attrs, "open");
            let mut el_attrs = vec![("class", "ui-toggle".into())];
            if open {
                el_attrs.push(("open", String::new()));
            }
            let summary = Node::el_attrs(
                "summary",
                vec![("class", "ui-toggle-summary".into())],
                vec![Node::text(title)],
            );
            let body = Node::el_attrs(
                "div",
                vec![("class", "ui-toggle-body".into())],
                std::mem::take(children),
            );
            Some(Node::el_attrs("details", el_attrs, vec![summary, body]))
        }
        "columns" => Some(Node::el_attrs(
            "div",
            vec![("class", "ui-columns".into())],
            std::mem::take(children),
        )),
        "col" => {
            let mut el_attrs = vec![("class", "ui-col".into())];
            if let Some(span) = attr(attrs, "span").and_then(|s| s.trim().parse::<u8>().ok()).filter(|&n| n > 0) {
                el_attrs.push(("style", format!("flex: {span}")));
            }
            Some(Node::el_attrs("div", el_attrs, std::mem::take(children)))
        }
        "tab" => {
            let label = attr(attrs, "label")
                .or_else(|| attr(attrs, "title"))
                .unwrap_or("Tab");
            Some(Node::el_attrs(
                "div",
                vec![
                    ("class", "ui-tab-panel".into()),
                    ("data-tab-label", label.to_string()),
                ],
                std::mem::take(children),
            ))
        }
        "tabs" => {
            let raw_kids = std::mem::take(children);
            let mut panels = Vec::new();
            collect_tab_panels(raw_kids, &mut panels);
            let mut buttons = Vec::new();
            let mut out_panels = Vec::new();
            for (idx, panel) in panels.into_iter().enumerate() {
                if let Node::Element { attrs: mut p_attrs, children: p_kids, .. } = panel {
                    let label = p_attrs
                        .iter()
                        .find(|(k, _)| k == "data-tab-label")
                        .map(|(_, v)| v.clone())
                        .unwrap_or_else(|| format!("Tab {}", idx + 1));
                    let active = idx == 0;
                    buttons.push(Node::el_attrs(
                        "span",
                        vec![
                            ("class", if active { "ui-tab-btn active".into() } else { "ui-tab-btn".into() }),
                            ("role", "tab".into()),
                            ("tabindex", "0".into()),
                            ("data-tab-index", idx.to_string()),
                            ("aria-selected", if active { "true".into() } else { "false".into() }),
                        ],
                        vec![Node::text(label)],
                    ));
                    p_attrs.push(("role".into(), "tabpanel".into()));
                    p_attrs.push(("data-tab-panel".into(), idx.to_string()));
                    if !active {
                        p_attrs.push(("hidden".into(), String::new()));
                    }
                    out_panels.push(Node::Element {
                        tag: "div".into(),
                        attrs: p_attrs,
                        children: p_kids,
                    });
                }
            }
            let tab_bar = Node::el_attrs(
                "div",
                vec![("class", "ui-tab-bar".into()), ("role", "tablist".into())],
                buttons,
            );
            let mut all = Vec::with_capacity(1 + out_panels.len());
            all.push(tab_bar);
            all.extend(out_panels);
            Some(Node::el_attrs("div", vec![("class", "ui-tabs".into())], all))
        }
        "spoiler" => {
            if explicit_inline {
                return None;
            }
            Some(Node::el_attrs(
                "span",
                vec![
                    ("class", "ui-spoiler".into()),
                    ("tabindex", "0".into()),
                    ("role", "button".into()),
                    ("aria-label", "Spoiler".into()),
                ],
                std::mem::take(children),
            ))
        }
        "badge" | "pill" => {
            if name == "badge" && explicit_inline {
                return None;
            }
            let color = attr(attrs, "color").or_else(|| attr(attrs, "type"));
            let icon = attr(attrs, "icon");
            let class = if name == "pill" { "ui-badge ui-pill" } else { "ui-badge" };
            let mut el_attrs = vec![("class", class.to_string())];
            if let Some(c) = color {
                el_attrs.push(("data-color", c.to_string()));
            }
            let mut kids = Vec::new();
            if let Some(ic) = icon {
                kids.push(icon_span("ui-badge-icon", ic));
            }
            let mut body_kids = std::mem::take(children);
            if body_kids.is_empty() {
                if let Some(lbl) = attr(attrs, "label").or_else(|| attr(attrs, "text")) {
                    body_kids.push(Node::text(lbl));
                }
            }
            kids.extend(body_kids);
            Some(Node::el_attrs("span", el_attrs, kids))
        }
        "kbd" => {
            let mut kids = std::mem::take(children);
            if kids.is_empty() {
                if let Some(k) = attr(attrs, "key") {
                    kids.push(Node::text(k));
                }
            }
            Some(Node::el_attrs("kbd", vec![("class", "ui-kbd".into())], kids))
        }
        "progress" => {
            let value = attr(attrs, "value").unwrap_or("0");
            let max = attr(attrs, "max").unwrap_or("100");
            let label = attr(attrs, "label");
            let mut kids = Vec::new();
            if let Some(l) = label {
                kids.push(Node::el_attrs(
                    "span",
                    vec![("class", "ui-progress-label".into())],
                    vec![Node::text(l)],
                ));
            }
            let prog_kids = std::mem::take(children);
            kids.push(Node::el_attrs(
                "progress",
                vec![("value", value.to_string()), ("max", max.to_string())],
                prog_kids,
            ));
            Some(Node::el_attrs("span", vec![("class", "ui-progress".into())], kids))
        }
        "stat" => {
            let label = attr(attrs, "label").or_else(|| attr(attrs, "title"));
            let value = attr(attrs, "value");
            let unit = attr(attrs, "unit");
            let delta = attr(attrs, "delta");
            let mut kids = Vec::new();
            if let Some(l) = label {
                kids.push(Node::el_attrs(
                    "span",
                    vec![("class", "ui-stat-label".into())],
                    vec![Node::text(l)],
                ));
            }
            let val_kids = match value {
                Some(v) => vec![Node::text(v)],
                None => std::mem::take(children),
            };
            kids.push(Node::el_attrs(
                "strong",
                vec![("class", "ui-stat-value".into())],
                val_kids,
            ));
            if let Some(u) = unit {
                kids.push(Node::el_attrs(
                    "span",
                    vec![("class", "ui-stat-unit".into())],
                    vec![Node::text(u)],
                ));
            }
            if let Some(d) = delta {
                kids.push(Node::el_attrs(
                    "span",
                    vec![("class", "ui-stat-delta".into())],
                    vec![Node::text(d)],
                ));
            }
            Some(Node::el_attrs("div", vec![("class", "ui-stat".into())], kids))
        }
        "backlinks" => {
            let edges = scope.map(|id| vault.edges(id, true)).unwrap_or_default();
            Some(build_backlinks(attrs, edges.into_iter().map(|e| e.title)))
        }
        "toc" => {
            let max_level = attr(attrs, "max")
                .and_then(|s| s.trim().parse::<u8>().ok())
                .unwrap_or(4)
                .clamp(1, 6);
            let mut nav_attrs = vec![
                ("class", "ui-toc".into()),
                ("aria-label", "Table of contents".into()),
                ("data-toc-max", max_level.to_string()),
            ];
            if let Some(t) = attr(attrs, "title") {
                nav_attrs.push(("data-toc-title", t.to_string()));
            }
            Some(Node::el_attrs("nav", nav_attrs, Vec::new()))
        }
        "citation" => Some(build_citation(attrs, children, explicit_inline, |title| citation_from_vault(vault, title))),
        _ => None,
    }
}

fn citation_from_vault(vault: &dyn Vault, title: &str) -> Option<crate::citation::Citation> {
    let loaded = vault.load(title)?;
    let key = vault.value(&loaded.id, "title").unwrap_or_else(|| title.to_string());
    let values: Vec<(String, String)> = crate::citation::known_note_field_names()
        .into_iter()
        .filter_map(|name| vault.value(&loaded.id, &format!("fields.{name}")).map(|v| (name, v)))
        .collect();
    Some(crate::citation::Citation::from_note_fields(&key, values.iter().map(|(n, v)| (n.as_str(), v.as_str()))))
}

fn has_visible_content(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Text(t) => !t.trim().is_empty(),
        Node::Fragment(kids) => has_visible_content(kids),
        Node::Element { .. } | Node::Rana(_) => true,
    })
}

/// `<citation note="key" format="apa7"/>`: the reference note `key`, cited in its style (`apa7`, the default, `mla9`,
/// `chicago`, `chicago-notes` or `bibtex`). `inline` gives the in-text citation, `(Jaynes, 2003)`, and `narrative` the
/// form that runs in a sentence, `Jaynes (2003)`; `page="98"` (or `98-99`, or `chap. 3`) says where. Anything inside the
/// tag is shown under the entry, as what you made of it.
fn build_citation(
    attrs: &[(String, String)],
    children: &mut Vec<Node>,
    explicit_inline: bool,
    lookup: impl FnOnce(&str) -> Option<crate::citation::Citation>,
) -> Node {
    use crate::citation::{create_renderer, CitationStyle, Locator};
    let note_title = attr(attrs, "note").unwrap_or_default().trim();
    if note_title.is_empty() {
        return Node::el_attrs("span", vec![("class", "ui-citation-error".into())], vec![Node::text("citation requires note=\"...\"")]);
    }
    let style = CitationStyle::from_name(attr(attrs, "format").unwrap_or("apa7"), CitationStyle::Apa7);
    let renderer = create_renderer(style);
    let locator = attr(attrs, "page").or_else(|| attr(attrs, "pages")).map(Locator::parse).unwrap_or_default();
    let narrative = flag(attrs, "narrative");
    let cite = lookup(note_title);

    if explicit_inline || flag(attrs, "inline") || narrative {
        let label = match &cite {
            Some(c) if narrative => renderer.cite_narrative(c, &locator),
            Some(c) if style == CitationStyle::ChicagoNotes => renderer.cite_footnote(c, &locator),
            Some(c) => renderer.cite_inline(c, &locator),
            None => format!("({note_title})"),
        };
        return Node::el_attrs(
            "a",
            vec![
                ("class", "ui-citation ui-citation-inline".into()),
                ("data-target", note_title.to_string()),
                ("data-citation-format", renderer.style().as_str().into()),
            ],
            vec![Node::text(label)],
        );
    }

    let entry_children = match &cite {
        Some(c) if style == CitationStyle::BibTeX => vec![Node::el("pre", vec![Node::text(renderer.cite(c))])],
        Some(c) => entry_nodes(&renderer.cite(c), c.field("title").trim(), note_title),
        None => vec![
            Node::el_attrs("a", vec![("data-target", note_title.to_string())], vec![Node::text(note_title.to_string())]),
            Node::text(" (citation note not found)"),
        ],
    };
    let mut out = vec![Node::el_attrs("cite", vec![("class", "ui-citation-entry".into())], entry_children)];
    let body = std::mem::take(children);
    if has_visible_content(&body) {
        out.push(Node::el_attrs("div", vec![("class", "ui-citation-annotation".into())], body));
    }
    Node::el_attrs(
        "div",
        vec![("class", "ui-citation ui-citation-ref".into()), ("data-citation-format", style.as_str().into())],
        out,
    )
}

/// A style's entry as nodes: `*...*` is italic, the work's title links to its reference note, and a link (a DOI's, a
/// URL) is a link.
fn entry_nodes(text: &str, title: &str, target: &str) -> Vec<Node> {
    let mut out = Vec::new();
    let mut linked = title.is_empty();
    for (i, segment) in text.split('*').enumerate() {
        if segment.is_empty() {
            continue;
        }
        let mut kids = Vec::new();
        match segment.find(title).filter(|_| !linked) {
            Some(at) => {
                push_with_links(&mut kids, &segment[..at]);
                kids.push(Node::el_attrs(
                    "a",
                    vec![("class", "ui-citation-title".into()), ("data-target", target.to_string())],
                    vec![Node::text(title.to_string())],
                ));
                linked = true;
                push_with_links(&mut kids, &segment[at + title.len()..]);
            }
            None => push_with_links(&mut kids, segment),
        }
        if i % 2 == 1 {
            out.push(Node::el("em", kids));
        } else {
            out.extend(kids);
        }
    }
    out
}

/// `text`, with each `http(s)://` address in it a link that opens outside the app.
fn push_with_links(out: &mut Vec<Node>, text: &str) {
    let Some(at) = text.find("https://").or_else(|| text.find("http://")) else {
        if !text.is_empty() {
            out.push(Node::text(text.to_string()));
        }
        return;
    };
    if at > 0 {
        out.push(Node::text(text[..at].to_string()));
    }
    let end = text[at..].find(char::is_whitespace).map_or(text.len(), |e| at + e);
    let url = text[at..end].to_string();
    out.push(Node::el_attrs(
        "a",
        vec![
            ("class", "ui-citation-doi".into()),
            ("href", url.clone()),
            ("target", "_blank".into()),
            ("rel", "noopener noreferrer".into()),
        ],
        vec![Node::text(url)],
    ));
    push_with_links(out, &text[end..]);
}

fn build_backlinks(attrs: &[(String, String)], titles: impl IntoIterator<Item = String>) -> Node {
    let title = attr(attrs, "title");
    let mut seen = Vec::new();
    for t in titles {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    let mut nav_kids = Vec::new();
    if let Some(t) = title {
        nav_kids.push(Node::el_attrs(
            "strong",
            vec![("class", "ui-backlinks-title".into())],
            vec![Node::text(t)],
        ));
    }
    if seen.is_empty() {
        nav_kids.push(Node::el_attrs(
            "p",
            vec![("class", "ui-backlinks-empty".into())],
            vec![Node::text("No backlinks.")],
        ));
    } else {
        let items = seen
            .into_iter()
            .map(|target| {
                Node::el(
                    "li",
                    vec![Node::el_attrs(
                        "a",
                        vec![("data-target", target.clone())],
                        vec![Node::text(target)],
                    )],
                )
            })
            .collect();
        nav_kids.push(Node::el_attrs(
            "ul",
            vec![("class", "ui-backlinks-list".into())],
            items,
        ));
    }
    Node::el_attrs(
        "nav",
        vec![
            ("class", "ui-backlinks".into()),
            ("aria-label", "Backlinks".into()),
        ],
        nav_kids,
    )
}

pub(crate) fn build_from_scheme(
    name: &str,
    attrs: &[(String, String)],
    mut children: Vec<Node>,
    backlinks_titles: Vec<String>,
    citation_fields: Option<crate::citation::Citation>,
) -> Option<Node> {
    if name == "backlinks" {
        return Some(build_backlinks(attrs, backlinks_titles));
    }
    if name == "citation" {
        let mut cell = citation_fields;
        return Some(build_citation(attrs, &mut children, false, |_| cell.take()));
    }
    expand(name, attrs, &mut children, false, &super::passes::NoVault, None)
}

fn is_tab_panel(node: &Node) -> bool {
    matches!(
        node,
        Node::Element { tag, attrs, .. }
            if tag == "div" && attrs.iter().any(|(k, v)| k == "class" && v == "ui-tab-panel")
    )
}

fn collect_tab_panels(nodes: Vec<Node>, out: &mut Vec<Node>) {
    for n in nodes {
        if is_tab_panel(&n) {
            out.push(n);
            continue;
        }
        match n {
            Node::Fragment(kids) => collect_tab_panels(kids, out),
            Node::Element { tag, children, .. } if tag == "p" => collect_tab_panels(children, out),
            _ => {}
        }
    }
}

fn has_toc(node: &Node) -> bool {
    match node {
        Node::Text(_) => false,
        Node::Fragment(kids) => kids.iter().any(has_toc),
        Node::Rana(r) => crate::tree::kids(r).any(has_toc),
        Node::Element { tag, attrs, children } => {
            (tag == "nav" && attrs.iter().any(|(k, v)| k == "class" && v == "ui-toc"))
                || children.iter().any(has_toc)
        }
    }
}

fn slugify(text: &str, index: usize) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        format!("heading-{index}")
    } else {
        slug.to_string()
    }
}

fn collect_headings(node: &mut Node, out: &mut Vec<(u8, String, String)>) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(kids) => kids.iter_mut().for_each(|k| collect_headings(k, out)),
        Node::Rana(r) => crate::tree::kids_mut(r).for_each(|k| collect_headings(k, out)),
        Node::Element { tag, attrs, children } => {
            let level = match tag.as_str() {
                "h1" => Some(1),
                "h2" => Some(2),
                "h3" => Some(3),
                "h4" => Some(4),
                "h5" => Some(5),
                "h6" => Some(6),
                _ => None,
            };
            if let Some(lvl) = level {
                let mut text = String::new();
                for c in children.iter() {
                    node_text(c, &mut text);
                }
                let text = text.trim().to_string();
                let id = match attrs.iter().find(|(k, _)| k == "id").map(|(_, v)| v.clone()) {
                    Some(existing) if !existing.is_empty() => existing,
                    _ => {
                        let base = slugify(&text, out.len() + 1);
                        let unique = if out.iter().any(|(_, id, _)| id == &base) {
                            format!("{base}-{}", out.len() + 1)
                        } else {
                            base
                        };
                        attrs.retain(|(k, _)| k != "id");
                        attrs.push(("id".into(), unique.clone()));
                        unique
                    }
                };
                out.push((lvl, id, text));
            } else {
                children.iter_mut().for_each(|k| collect_headings(k, out));
            }
        }
    }
}

fn fill_toc_nodes(node: &mut Node, headings: &[(u8, String, String)]) {
    match node {
        Node::Text(_) => {}
        Node::Fragment(kids) => kids.iter_mut().for_each(|k| fill_toc_nodes(k, headings)),
        Node::Rana(r) => crate::tree::kids_mut(r).for_each(|k| fill_toc_nodes(k, headings)),
        Node::Element { tag, attrs, children } => {
            if tag == "nav" && attrs.iter().any(|(k, v)| k == "class" && v == "ui-toc") {
                let max_level = attrs
                    .iter()
                    .find(|(k, _)| k == "data-toc-max")
                    .and_then(|(_, v)| v.parse::<u8>().ok())
                    .unwrap_or(4);
                let title = attrs
                    .iter()
                    .find(|(k, _)| k == "data-toc-title")
                    .map(|(_, v)| v.clone());
                let mut nav_kids = Vec::new();
                if let Some(t) = title {
                    nav_kids.push(Node::el_attrs(
                        "strong",
                        vec![("class", "ui-toc-title".into())],
                        vec![Node::text(t)],
                    ));
                }
                let items: Vec<Node> = headings
                    .iter()
                    .filter(|(lvl, _, _)| *lvl <= max_level)
                    .map(|(lvl, id, text)| {
                        Node::el_attrs(
                            "li",
                            vec![("class", format!("ui-toc-item ui-toc-h{lvl}"))],
                            vec![Node::el_attrs(
                                "a",
                                vec![("href", format!("#{id}"))],
                                vec![Node::text(text.clone())],
                            )],
                        )
                    })
                    .collect();
                if items.is_empty() {
                    nav_kids.push(Node::el_attrs(
                        "p",
                        vec![("class", "ui-toc-empty".into())],
                        vec![Node::text("No headings.")],
                    ));
                } else {
                    nav_kids.push(Node::el_attrs(
                        "ul",
                        vec![("class", "ui-toc-list".into())],
                        items,
                    ));
                }
                *children = nav_kids;
            } else {
                children.iter_mut().for_each(|k| fill_toc_nodes(k, headings));
            }
        }
    }
}

pub(super) fn populate_toc(node: &mut Node) {
    if !has_toc(node) {
        return;
    }
    let mut headings = Vec::new();
    collect_headings(node, &mut headings);
    fill_toc_nodes(node, &headings);
}
