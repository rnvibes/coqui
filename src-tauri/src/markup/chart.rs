//! Declarative Apache ECharts builder shared by Rana XML (`<chart ...>`) and Scheme (`(chart ...)`).
//!
//! Both frontends normalize into the exact same JSON spec embedded on
//! `<div class="ui-chart" data-chart="..." data-chart-renderer="svg|canvas" style="height: ..."></div>`,
//! which `ui/charts.js` hydrates via `echarts/core` during `decorate()`.

use serde_json::{json, Map, Value};

use crate::node::Node;

pub fn normalize_chart_type(raw: &str) -> &'static str {
    match raw.trim().trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase().as_str() {
        "spider" | "radar" => "radar",
        "line" => "line",
        "area" => "area",
        "bar" => "bar",
        "scatter" => "scatter",
        "pie" => "pie",
        "donut" | "doughnut" => "donut",
        "funnel" => "funnel",
        "gauge" => "gauge",
        "heatmap" => "heatmap",
        "treemap" => "treemap",
        "sankey" => "sankey",
        "boxplot" => "boxplot",
        "candlestick" => "candlestick",
        "graph" => "graph",
        "sunburst" => "sunburst",
        _ => "line",
    }
}

pub fn normalize_height(raw: Option<&str>) -> String {
    let Some(h) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return "340px".into();
    };
    if h.chars().all(|c| c.is_ascii_digit() || c == '.') {
        format!("{h}px")
    } else if h.ends_with("px") || h.ends_with("rem") || h.ends_with("em") || h.ends_with('%') || h.ends_with("vh") {
        h.to_string()
    } else {
        "340px".into()
    }
}

pub fn normalize_renderer(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.trim().trim_start_matches("#:").trim_start_matches(':').to_ascii_lowercase()).as_deref() {
        Some("canvas") => "canvas",
        _ => "svg",
    }
}

/// Emit the canonical `<div class="ui-chart" ...>` node from a normalized chart spec JSON.
pub fn build_chart_node(spec: &Value, height: &str, renderer: &str) -> Node {
    let json_str = serde_json::to_string(spec).unwrap_or_else(|_| "{}".into());
    Node::el_attrs(
        "div",
        vec![
            ("class", "ui-chart".into()),
            ("data-chart", json_str),
            ("data-chart-renderer", renderer.to_string()),
            ("style", format!("height: {height}")),
        ],
        vec![],
    )
}

fn attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    let target = format!("x:{key}");
    attrs
        .iter()
        .find(|(k, _)| k == key || k == &target)
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

fn flag_opt(attrs: &[(String, String)], key: &str) -> Option<bool> {
    let attr_key = format!("x:{key}");
    let flag_key = format!("flag:{key}");
    attrs
        .iter()
        .find(|(k, _)| k == key || k == &attr_key || k == &flag_key)
        .map(|(_, v)| {
            let low = v.trim().to_ascii_lowercase();
            !matches!(low.as_str(), "false" | "0" | "no" | "off" | "#f")
        })
}

fn node_text(node: &Node, out: &mut String) {
    match node {
        Node::Text(t) => out.push_str(t),
        Node::Fragment(children) | Node::Element { children, .. } => {
            for c in children {
                node_text(c, out);
            }
        }
        Node::Rana(r) => crate::tree::kids(r).for_each(|c| node_text(c, out)),
    }
}

fn split_csv(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

fn parse_series_values(raw: &str) -> Value {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') {
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            return v;
        }
    }
    let nums: Vec<Value> = trimmed
        .split(|c: char| c == ',' || c == '\n' || c == ';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if let Ok(n) = s.parse::<f64>() {
                json!(n)
            } else if s.eq_ignore_ascii_case("null") || s == "-" {
                Value::Null
            } else {
                json!(s)
            }
        })
        .collect();
    Value::Array(nums)
}

/// Preserve a chart child tag (`<axis>`, `<series>`, `<slice>`, `<node>`, `<edge>`, `<option>`)
/// during bottom-up resolution so the enclosing `<chart>` can consume it.
pub fn expand_chart_child_xml(tag: &str, attrs: &[(String, String)], children: Vec<Node>) -> Node {
    let mut out_attrs: Vec<(String, String)> = Vec::with_capacity(attrs.len() + 1);
    out_attrs.push(("data-chart-child".into(), tag.to_string()));
    for (k, v) in attrs {
        out_attrs.push((k.clone(), v.clone()));
    }
    Node::Element {
        tag: "div".into(),
        attrs: out_attrs,
        children,
    }
}

/// Expand `<chart type="spider" ...>...</chart>` XML markup into a `.ui-chart` node.
pub fn expand_chart_xml(attrs: &[(String, String)], children: &[Node]) -> Node {
    let chart_type = normalize_chart_type(attr(attrs, "type").unwrap_or("line"));
    let height = normalize_height(attr(attrs, "height"));
    let renderer = normalize_renderer(attr(attrs, "renderer"));

    let mut axes: Vec<Value> = Vec::new();
    let mut series: Vec<Value> = Vec::new();
    let mut slices: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();
    let mut links: Vec<Value> = Vec::new();
    let mut raw_option: Option<Value> = None;

    fn walk(
        items: &[Node],
        axes: &mut Vec<Value>,
        series: &mut Vec<Value>,
        slices: &mut Vec<Value>,
        nodes: &mut Vec<Value>,
        links: &mut Vec<Value>,
        raw_option: &mut Option<Value>,
    ) {
        for child in items {
            match child {
                Node::Fragment(sub) => walk(sub, axes, series, slices, nodes, links, raw_option),
                Node::Element { tag, attrs: ca, children: cc } => {
                    let t = attr(ca, "data-chart-child")
                        .unwrap_or_else(|| tag.strip_prefix("x:").unwrap_or(tag.as_str()));
                    match t {
                        "p" => walk(cc, axes, series, slices, nodes, links, raw_option),
                        "axis" | "indicator" => {
                            let mut obj = Map::new();
                            let name = attr(ca, "name").unwrap_or("").to_string();
                            obj.insert("name".into(), json!(name));
                            if let Some(m) = attr(ca, "max").and_then(|v| v.parse::<f64>().ok()) {
                                obj.insert("max".into(), json!(m));
                            }
                            if let Some(m) = attr(ca, "min").and_then(|v| v.parse::<f64>().ok()) {
                                obj.insert("min".into(), json!(m));
                            }
                            axes.push(Value::Object(obj));
                        }
                        "series" => {
                            let mut obj = Map::new();
                            if let Some(name) = attr(ca, "name") {
                                obj.insert("name".into(), json!(name));
                            }
                            if let Some(st) = attr(ca, "type") {
                                obj.insert("type".into(), json!(normalize_chart_type(st)));
                            }
                            if let Some(c) = attr(ca, "color") {
                                obj.insert("color".into(), json!(c));
                            }
                            if let Some(st) = attr(ca, "stack") {
                                obj.insert("stack".into(), json!(st));
                            }
                            if let Some(b) = flag_opt(ca, "smooth") {
                                obj.insert("smooth".into(), json!(b));
                            }
                            if let Some(b) = flag_opt(ca, "area") {
                                obj.insert("area".into(), json!(b));
                            }
                            let mut txt = String::new();
                            for c in cc {
                                node_text(c, &mut txt);
                            }
                            let data_str = attr(ca, "data").unwrap_or(&txt);
                            obj.insert("data".into(), parse_series_values(data_str));
                            series.push(Value::Object(obj));
                        }
                        "slice" | "item" | "point" => {
                            let mut obj = Map::new();
                            let name = attr(ca, "name").unwrap_or("").to_string();
                            obj.insert("name".into(), json!(name));
                            if let Some(v) = attr(ca, "value").and_then(|v| v.parse::<f64>().ok()) {
                                obj.insert("value".into(), json!(v));
                            }
                            if let Some(c) = attr(ca, "color") {
                                obj.insert("color".into(), json!(c));
                            }
                            slices.push(Value::Object(obj));
                        }
                        "node" => {
                            let mut obj = Map::new();
                            if let Some(name) = attr(ca, "name") {
                                obj.insert("name".into(), json!(name));
                            }
                            if let Some(v) = attr(ca, "value").and_then(|v| v.parse::<f64>().ok()) {
                                obj.insert("value".into(), json!(v));
                            }
                            nodes.push(Value::Object(obj));
                        }
                        "link" | "edge" => {
                            let mut obj = Map::new();
                            if let Some(s) = attr(ca, "source") {
                                obj.insert("source".into(), json!(s));
                            }
                            if let Some(tg) = attr(ca, "target") {
                                obj.insert("target".into(), json!(tg));
                            }
                            if let Some(v) = attr(ca, "value").and_then(|v| v.parse::<f64>().ok()) {
                                obj.insert("value".into(), json!(v));
                            }
                            links.push(Value::Object(obj));
                        }
                        "option" => {
                            let mut txt = String::new();
                            for c in cc {
                                node_text(c, &mut txt);
                            }
                            if let Ok(v) = serde_json::from_str::<Value>(txt.trim()) {
                                *raw_option = Some(v);
                            }
                        }
                        _ => {}
                    }
                }
                Node::Text(_) | Node::Rana(_) => {}
            }
        }
    }

    walk(children, &mut axes, &mut series, &mut slices, &mut nodes, &mut links, &mut raw_option);

    let mut spec = Map::new();
    spec.insert("type".into(), json!(chart_type));
    if let Some(title) = attr(attrs, "title") {
        spec.insert("title".into(), json!(title));
    }
    if let Some(sub) = attr(attrs, "subtitle") {
        spec.insert("subtitle".into(), json!(sub));
    }
    if let Some(x) = attr(attrs, "x") {
        spec.insert("x".into(), json!(split_csv(x)));
    }
    if let Some(y) = attr(attrs, "y") {
        spec.insert("y".into(), json!(split_csv(y)));
    }
    if let Some(xl) = attr(attrs, "x-label") {
        spec.insert("xLabel".into(), json!(xl));
    }
    if let Some(yl) = attr(attrs, "y-label") {
        spec.insert("yLabel".into(), json!(yl));
    }
    if let Some(ymin) = attr(attrs, "y-min").and_then(|v| v.parse::<f64>().ok()) {
        spec.insert("yMin".into(), json!(ymin));
    }
    if let Some(ymax) = attr(attrs, "y-max").and_then(|v| v.parse::<f64>().ok()) {
        spec.insert("yMax".into(), json!(ymax));
    }
    if let Some(b) = flag_opt(attrs, "legend") {
        spec.insert("legend".into(), json!(b));
    }
    if let Some(b) = flag_opt(attrs, "stacked") {
        spec.insert("stacked".into(), json!(b));
    }
    if let Some(b) = flag_opt(attrs, "horizontal") {
        spec.insert("horizontal".into(), json!(b));
    }
    if let Some(b) = flag_opt(attrs, "smooth") {
        spec.insert("smooth".into(), json!(b));
    }
    if let Some(b) = flag_opt(attrs, "area") {
        spec.insert("area".into(), json!(b));
    }
    if let Some(b) = flag_opt(attrs, "toolbox") {
        spec.insert("toolbox".into(), json!(b));
    }
    if !axes.is_empty() {
        spec.insert("axes".into(), Value::Array(axes));
    }
    if !series.is_empty() {
        spec.insert("series".into(), Value::Array(series));
    }
    if !slices.is_empty() {
        spec.insert("data".into(), Value::Array(slices));
    }
    if !nodes.is_empty() {
        spec.insert("nodes".into(), Value::Array(nodes));
    }
    if !links.is_empty() {
        spec.insert("links".into(), Value::Array(links));
    }
    if let Some(ro) = raw_option {
        spec.insert("rawOption".into(), ro);
    }

    build_chart_node(&Value::Object(spec), &height, renderer)
}
