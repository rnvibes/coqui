//! The Browser (Chromium CDP) sidebar component.
//!
//! Draws connection status, reuse/launch controls, open page tabs, and quick actions for the active tab
//! using `data-chromium-*` attributes handled by `ui/chromium.js` via `ui/sidebar.js`.

use super::{CQComponent, Cx};
use crate::node::Node;

pub struct ChromiumPanel;

impl CQComponent for ChromiumPanel {
    fn name(&self) -> &'static str {
        "chromium-panel"
    }

    fn params(&self) -> &'static [&'static str] {
        &["icon", "port"]
    }

    fn draw(&self, cx: &Cx) -> Result<Node, String> {
        let status = crate::chromium::manager().status();
        let default_port = cx
            .param("port")
            .and_then(|p| p.parse::<u16>().ok())
            .filter(|&p| p > 0)
            .unwrap_or(status.port);

        let mut children = Vec::new();

        // Header + status badge
        let badge_class = if status.connected { "chromium-badge connected" } else { "chromium-badge disconnected" };
        let badge_text = if status.connected { "Connected" } else { "Disconnected" };
        let mut head_kids = vec![
            Node::el("strong", vec![Node::text("Browser (CDP)")]),
            Node::el_attrs("span", vec![("class", badge_class.into())], vec![Node::text(badge_text)]),
        ];
        if let Some(ref browser) = status.browser {
            let mut meta = browser.clone();
            if let Some(pid) = status.pid {
                meta.push_str(&format!(" · PID {pid}"));
            }
            head_kids.push(Node::el_attrs("div", vec![("class", "chromium-meta".into())], vec![Node::text(&meta)]));
        }
        children.push(Node::el_attrs("div", vec![("class", "chromium-head".into())], head_kids));

        // Connection controls
        let port_input = Node::el_attrs(
            "input",
            vec![
                ("type", "number".into()),
                ("min", "1".into()),
                ("max", "65535".into()),
                ("value", default_port.to_string()),
                ("class", "chromium-port".into()),
                ("data-chromium-port", String::new()),
                ("aria-label", "CDP port".into()),
            ],
            vec![],
        );
        let mut ctrl_kids = vec![
            Node::el_attrs("label", vec![("class", "chromium-port-label".into())], vec![Node::text("Port "), port_input]),
        ];
        if status.connected {
            ctrl_kids.push(btn("Refresh", "refresh", "Refresh open browser tabs"));
            ctrl_kids.push(btn("Disconnect", "disconnect", "Disconnect from Chromium CDP"));
        } else {
            ctrl_kids.push(btn("Connect", "connect", "Attach to running Chromium on this port (or auto-detect PID)"));
            ctrl_kids.push(btn("Launch", "launch", "Reuse running debuggable Chromium or launch a new instance"));
        }
        children.push(Node::el_attrs("div", vec![("class", "chromium-controls".into())], ctrl_kids));

        if let Some(ref err) = status.last_error {
            children.push(Node::el_attrs("p", vec![("class", "chromium-error".into())], vec![Node::text(err)]));
        }

        if status.connected {
            // Open tabs
            let tab_items: Vec<Node> = if status.targets.is_empty() {
                vec![Node::el_attrs("li", vec![("class", "chromium-empty".into())], vec![Node::text("No open web page tabs.")])]
            } else {
                status
                    .targets
                    .iter()
                    .enumerate()
                    .map(|(idx, t)| {
                        let active = status.active_target_id.as_deref() == Some(t.id.as_str());
                        let raw_label = if t.title.trim().is_empty() { &t.url } else { &t.title };
                        let label = format!("{}. {}", idx + 1, raw_label);
                        let mut link_attrs = vec![
                            ("href", "#".into()),
                            ("data-chromium-tab", t.id.clone()),
                            ("title", t.url.clone()),
                        ];
                        if active {
                            link_attrs.push(("aria-current", "true".into()));
                        }
                        let mut li_attrs = Vec::new();
                        if active {
                            li_attrs.push(("class", "current".into()));
                        }
                        Node::el_attrs(
                            "li",
                            li_attrs,
                            vec![Node::el_attrs(
                                "a",
                                link_attrs,
                                vec![
                                    Node::el_attrs("span", vec![("class", "chromium-tab-title".into())], vec![Node::text(label)]),
                                    Node::el_attrs("span", vec![("class", "chromium-tab-url".into())], vec![Node::text(&t.url)]),
                                ],
                            )],
                        )
                    })
                    .collect()
            };
            children.push(Node::el_attrs(
                "section",
                vec![("class", "chromium-section".into())],
                vec![
                    Node::el_attrs("div", vec![("class", "chromium-section-title".into())], vec![Node::text("Tabs")]),
                    Node::el_attrs("ul", vec![("class", "chromium-tabs".into())], tab_items),
                ],
            ));

            // Quick actions for the active page (render directly in the main pane)
            children.push(Node::el_attrs(
                "section",
                vec![("class", "chromium-section".into())],
                vec![
                    Node::el_attrs("div", vec![("class", "chromium-section-title".into())], vec![Node::text("Active Page")]),
                    Node::el_attrs(
                        "div",
                        vec![("class", "chromium-actions".into())],
                        vec![
                            btn("read-site", "view-rana", "Render active page as Rana in the main pane"),
                            btn("AST", "view-ast", "Show flattened Rana-subset Scheme AST in the main pane"),
                            btn("links", "view-links", "Show page links as Scheme plists in the main pane"),
                            btn("image-list", "view-images", "Show page image list as Scheme plists in the main pane"),
                            btn("Clip to Note", "clip", "Save the active page as a Rana note"),
                        ],
                    ),
                ],
            ));

            // Collapsible Browser & Page metadata + Cookies (values masked by default)
            let meta_body = if let Some(ref m) = status.meta {
                let mut rows = Vec::new();
                let mut push_row = |k: &str, v: &str| {
                    if !v.is_empty() {
                        rows.push(Node::el("dt", vec![Node::text(k)]));
                        rows.push(Node::el("dd", vec![Node::text(v)]));
                    }
                };
                push_row("User-Agent", &m.user_agent);
                push_row("Viewport", &m.viewport);
                push_row("Language", &m.language);
                push_row("V8", &m.js_version);
                push_row("CDP", &m.protocol_version);
                push_row("DOM", &format!("{} nodes · {} links · {} imgs", m.dom_nodes, m.link_count, m.image_count));
                push_row("Description", &m.description);
                vec![Node::el_attrs("dl", vec![("class", "chromium-kv".into())], rows)]
            } else {
                vec![
                    Node::el_attrs("p", vec![("class", "chromium-empty".into())], vec![Node::text("Click a tab or Inspect to load metadata.")]),
                    btn("Inspect", "inspect-meta", "Load User-Agent, page info, and cookies"),
                ]
            };
            children.push(Node::el_attrs(
                "details",
                vec![("class", "chromium-details".into())],
                std::iter::once(Node::el("summary", vec![Node::text("Browser & Page")]))
                    .chain(meta_body)
                    .collect(),
            ));

            let cookie_count = status.meta.as_ref().map_or(0, |m| m.cookies.len());
            let cookie_summary = format!("Cookies ({cookie_count})");
            let cookie_body: Vec<Node> = match status.meta.as_ref() {
                Some(m) if !m.cookies.is_empty() => {
                    let items: Vec<Node> = m
                        .cookies
                        .iter()
                        .map(|c| {
                            let mut flags = Vec::new();
                            if c.http_only {
                                flags.push("HttpOnly");
                            }
                            if c.secure {
                                flags.push("Secure");
                            }
                            if !c.same_site.is_empty() {
                                flags.push(&c.same_site);
                            }
                            let meta_line = if flags.is_empty() {
                                format!("{}{}", c.domain, c.path)
                            } else {
                                format!("{}{} · {}", c.domain, c.path, flags.join(" · "))
                            };
                            Node::el(
                                "li",
                                vec![
                                    Node::el_attrs("span", vec![("class", "chromium-cookie-name".into())], vec![Node::text(&c.name)]),
                                    Node::el_attrs("span", vec![("class", "chromium-cookie-val".into())], vec![Node::text(&c.value_preview)]),
                                    Node::el_attrs("span", vec![("class", "chromium-cookie-meta".into())], vec![Node::text(&meta_line)]),
                                ],
                            )
                        })
                        .collect();
                    vec![Node::el_attrs("ul", vec![("class", "chromium-cookies".into())], items)]
                }
                Some(_) => vec![Node::el_attrs("p", vec![("class", "chromium-empty".into())], vec![Node::text("No cookies for this page.")])],
                None => vec![Node::el_attrs("p", vec![("class", "chromium-empty".into())], vec![Node::text("Click a tab or Inspect to load cookies.")])],
            };
            children.push(Node::el_attrs(
                "details",
                vec![("class", "chromium-details".into())],
                std::iter::once(Node::el("summary", vec![Node::text(&cookie_summary)]))
                    .chain(cookie_body)
                    .collect(),
            ));

            // Discovered images dictionary
            let img_items: Vec<Node> = if status.images.is_empty() {
                vec![Node::el_attrs(
                    "li",
                    vec![("class", "chromium-empty".into())],
                    vec![Node::text("Click Scan Images or run @(chromium:image-list).")],
                )]
            } else {
                status
                    .images
                    .iter()
                    .map(|img| {
                        let call = format!("@(chromium:select-image \"{}\")", img.name.replace('"', "\\\""));
                        let dims = format!("{}×{}", img.width, img.height);
                        Node::el(
                            "li",
                            vec![Node::el_attrs(
                                "a",
                                vec![
                                    ("href", "#".into()),
                                    ("data-chromium-copy", call),
                                    ("title", format!("Copy @(chromium:select-image \"{}\") — {}", img.name, img.url)),
                                ],
                                vec![
                                    Node::el_attrs("span", vec![("class", "chromium-img-name".into())], vec![Node::text(&img.name)]),
                                    Node::el_attrs("span", vec![("class", "chromium-img-dims".into())], vec![Node::text(&dims)]),
                                ],
                            )],
                        )
                    })
                    .collect()
            };
            children.push(Node::el_attrs(
                "section",
                vec![("class", "chromium-section".into())],
                vec![
                    Node::el_attrs(
                        "div",
                        vec![("class", "chromium-section-head".into())],
                        vec![
                            Node::el_attrs("span", vec![("class", "chromium-section-title".into())], vec![Node::text("Images")]),
                            btn("Scan", "list-images", "Scan images on the active tab"),
                        ],
                    ),
                    Node::el_attrs("ul", vec![("class", "chromium-images".into())], img_items),
                ],
            ));
        } else {
            // Disconnected help + detected PIDs
            if !status.running_pids.is_empty() {
                let items: Vec<Node> = status
                    .running_pids
                    .iter()
                    .map(|p| {
                        let detail = match p.debug_port {
                            Some(dp) => format!("{} (PID {}, CDP :{})", p.name, p.pid, dp),
                            None => format!("{} (PID {}, no CDP port)", p.name, p.pid),
                        };
                        Node::el("li", vec![Node::text(&detail)])
                    })
                    .collect();
                children.push(Node::el_attrs(
                    "section",
                    vec![("class", "chromium-section".into())],
                    vec![
                        Node::el_attrs("div", vec![("class", "chromium-section-title".into())], vec![Node::text("Detected Browsers")]),
                        Node::el_attrs("ul", vec![("class", "chromium-pids".into())], items),
                    ],
                ));
            }
            children.push(Node::el_attrs(
                "p",
                vec![("class", "chromium-hint".into())],
                vec![Node::text(
                    "Connect reuses any running Chromium with --remote-debugging-port, or click Launch to start one with a dedicated profile.",
                )],
            ));
        }

        // Interactive `select-elements` query mount (always present; Run disabled when disconnected or 0 tabs)
        let can_run = status.connected && !status.targets.is_empty();
        let active_tab_num = status
            .active_target_id
            .as_deref()
            .and_then(|id| status.targets.iter().position(|t| t.id == id))
            .map(|i| i + 1)
            .unwrap_or(1);
        let tab_label = if can_run { format!("Tab {active_tab_num}") } else { "No tab".into() };
        children.push(Node::el_attrs(
            "section",
            vec![("class", "chromium-section".into())],
            vec![
                Node::el_attrs(
                    "div",
                    vec![("class", "chromium-section-head".into())],
                    vec![
                        Node::el_attrs("span", vec![("class", "chromium-section-title".into())], vec![Node::text("select-elements")]),
                        Node::el_attrs("span", vec![("class", "chromium-tab-pill".into())], vec![Node::text(&tab_label)]),
                    ],
                ),
                Node::el_attrs(
                    "div",
                    vec![
                        ("data-mount", "chromium-select".into()),
                        ("data-chromium-can-run", if can_run { "true" } else { "false" }.into()),
                        ("data-chromium-tab-label", tab_label),
                    ],
                    vec![],
                ),
            ],
        ));

        Ok(Node::el_attrs(
            "div",
            vec![("class", "chromium-panel".into()), ("data-location", cx.location.to_string())],
            children,
        ))
    }
}

fn btn(label: &str, action: &str, title: &str) -> Node {
    Node::el_attrs(
        "a",
        vec![
            ("href", "#".into()),
            ("role", "button".into()),
            ("class", "chromium-btn".into()),
            ("data-chromium-action", action.into()),
            ("title", title.into()),
        ],
        vec![Node::text(label)],
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn chromium_panel_renders_without_disallowed_tags() {
        let conn = crate::db::open_scratch().unwrap();
        crate::builtin::seed(&conn).unwrap();
        let scene = crate::component::Scene::new(&conn, false).unwrap();
        let html = crate::node::to_html(&scene.draw("sidebar.chromium"));
        assert!(!html.contains("render error"), "unexpected render error: {html}");
        assert!(!html.contains("not allowed"), "unexpected disallowed tag: {html}");
        assert!(
            html.contains("data-chromium-action=\"connect\"")
                || html.contains("data-chromium-action=\"disconnect\""),
            "{html}"
        );
    }
}
