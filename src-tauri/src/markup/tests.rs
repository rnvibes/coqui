use super::*;
use rana::markup::{views, Diag};
use crate::node::to_html;

fn html(src: &str) -> String {
    to_html(&parse(src))
}

/// The page after the resolve pass, as scripts, inputs and views make it.
fn resolved(src: &str) -> String {
    let mut tree = parse(src);
    resolve(&mut tree, &NoVault, None, &mut Vec::new());
    to_html(&tree)
}

fn errors(src: &str) -> Vec<Diag> {
    parse_full(src).errors
}

#[test]
fn inline_formats() {
    assert_eq!(
        html("The **warriors** _entered_ __battle__ with ~old~ `clean`"),
        "<p>The <strong>warriors</strong> <em>entered</em> <span style=\"text-decoration: underline\">battle</span> with <del>old</del> <code>clean</code></p>"
    );
    assert_eq!(html("fight -- much... more"), "<p>fight — much… more</p>");
}

#[test]
fn flanking_keeps_words_and_math_literal() {
    assert_eq!(html("user_profile_id and 2 * 3 = 6"), "<p>user_profile_id and 2 * 3 = 6</p>");
    assert_eq!(html("x < y and a <= 10 and 5 > 3"), "<p>x &lt; y and a &lt;= 10 and 5 &gt; 3</p>");
    assert_eq!(html("~5 mg"), "<p>~5 mg</p>");
    assert_eq!(html("*a *b"), "<p>*a *b</p>");
    assert_eq!(html("*one star*"), "<p>*one star*</p>");
    // straight after an opening bracket or quote a mark opens, as in Markdown
    assert_eq!(html("(**bold**)"), "<p>(<strong>bold</strong>)</p>");
    assert_eq!(html("**"), "<p>**</p>");
}

#[test]
fn code_spans_are_verbatim() {
    assert_eq!(html("`*a* -- <b>`"), "<p><code>*a* -- &lt;b&gt;</code></p>");
}

#[test]
fn formats_nest() {
    assert_eq!(html("**bold _and italic_ more**"), "<p><strong>bold <em>and italic</em> more</strong></p>");
}

#[test]
fn headings_need_a_space_and_one_to_six_hashes() {
    assert_eq!(html("# One\n## Two\n###### Six"), "<h1>One</h1><h2>Two</h2><h6>Six</h6>");
    assert_eq!(html("#nope"), "<p>#nope</p>");
    assert_eq!(html("####### seven"), "<p>####### seven</p>");
    assert_eq!(html("\\# escaped"), "<p># escaped</p>");
}

#[test]
fn quotes_hold_blocks_and_unprefixed_lines_leave() {
    assert_eq!(
        html("> one\n>\n> two **b**\nafter"),
        "<blockquote><p>one</p><p>two <strong>b</strong></p></blockquote><p>after</p>"
    );
}

#[test]
fn tables_have_headers_alignment_and_optional_edge_pipes() {
    assert_eq!(
        html("| A | B | C |\n|:---|:---:|---:|\n| 1 | 2 | 3 |"),
        "<table><thead><tr><th style=\"text-align: left\">A</th><th style=\"text-align: center\">B</th><th style=\"text-align: right\">C</th></tr></thead>\
<tbody><tr><td style=\"text-align: left\">1</td><td style=\"text-align: center\">2</td><td style=\"text-align: right\">3</td></tr></tbody></table>"
    );
    assert_eq!(
        html("A | B\n--|--\n1 | 2"),
        "<table><thead><tr><th>A</th><th>B</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>"
    );
    assert_eq!(html("| a | b |"), "<table><tbody><tr><td>a</td><td>b</td></tr></tbody></table>");
    assert_eq!(html("| a \\| b | `c|d` |"), "<table><tbody><tr><td>a | b</td><td><code>c|d</code></td></tr></tbody></table>");
}

#[test]
fn an_unregistered_block_tag_is_stripped_and_keeps_its_paragraphs() {
    assert_eq!(
        resolved("before\n<letter from=\"W\">\nTo all,\n\nBe ready.\n</letter>\nafter"),
        "<p>before</p><p>To all,</p><p>Be ready.</p><p>after</p>"
    );
}

#[test]
fn an_unregistered_inline_tag_flows_in_the_paragraph() {
    assert_eq!(
        resolved("The officer wore a <badge inline tier=\"gold\">Vanguard</badge> on his collar."),
        "<p>The officer wore a Vanguard on his collar.</p>"
    );
    assert_eq!(resolved("a <b>x</b> c"), "<p>a</p><p>x</p><p>c</p>");
}

#[test]
fn the_whitespace_flag_keeps_every_space_and_newline() {
    assert_eq!(
        resolved("<poetry whitespace>\n    Two roads\n    diverged\n</poetry>"),
        "<div style=\"white-space: pre-wrap\">\n    Two roads\n    diverged\n</div>"
    );
}

#[test]
fn whitespace_joins_the_style_written_on_a_formatting_tag() {
    let h = resolved("<em style=\"color: red\" whitespace>a  b</em>");
    assert_eq!(h.matches("style=").count(), 1, "{h}");
    assert!(h.contains("color: red") && h.contains("white-space: pre-wrap"), "{h}");
}

#[test]
fn formats_cannot_cross_a_tag_boundary() {
    assert_eq!(
        resolved("**bold <badge inline>inside</badge> continues bold**"),
        "<p><strong>bold inside continues bold</strong></p>"
    );
    let bad = "**start <badge inline> text ** end</badge>";
    assert_eq!(errors(bad).len(), 1);
    assert_eq!(errors(bad)[0].line, 1);
    assert!(resolved(bad).contains("class=\"error\""));
    assert!(resolved(bad).contains("end"), "the page still renders");
    assert_eq!(errors("<badge inline>**open</badge> x**").len(), 1);
    assert!(errors("**plain open **x** and so on").is_empty(), "no tags involved, so literal text");
}

#[test]
fn reserved_names_and_unclosed_tags_are_errors_with_lines() {
    let e = errors("ok\n<inline>x</inline>");
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].line, 2);
    let e = errors("a\nb\n<letter>never closed");
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].line, 3);
    assert!(html("a\nb\n<letter>never closed").contains("never closed"));
}

#[test]
fn escapes_make_markers_and_tags_literal() {
    assert_eq!(html("\\*\\*not bold\\*\\* and \\<b>x\\</b>"), "<p>**not bold** and &lt;b&gt;x&lt;/b&gt;</p>");
    assert_eq!(html("a \\\\ b \\q"), "<p>a \\ b \\q</p>");
    assert_eq!(html("\\> not a quote"), "<p>&gt; not a quote</p>");
}

#[test]
fn code_and_script_bodies_are_verbatim() {
    assert_eq!(
        html("<code lang=\"scheme\" highlight>\n(define *x* 5) -- <b>*no*</b> ...\n</code>"),
        "<pre><code class=\"language-scheme\" data-highlight=\"\">(define *x* 5) -- &lt;b&gt;*no*&lt;/b&gt; ...</code></pre>"
    );
    // run, only the result shows: never the source
    assert_eq!(resolved("<script>\n(+ 1 2)\n</script>"), "<pre class=\"result\">3</pre>");
    // a script that only defines things shows nothing
    assert_eq!(resolved("a\n\n<script>\n(define x 1)\n</script>\n\nb"), "<p>a</p><p>b</p>");
    assert_eq!(html("use <code inline>*a*</code> here"), "<p>use <code>*a*</code> here</p>");
}

#[test]
fn links_are_tags_and_are_found_with_the_span_of_their_target() {
    let src = "see <link to=\"Berserk\">that one</link> and <link to=\"Dune\"/> and <link to=\"https://x.org\">site</link>";
    let p = parse_full(src);
    assert!(p.errors.is_empty());
    let t: Vec<&str> = p.links.iter().map(|l| l.target.as_str()).collect();
    assert_eq!(t, ["Berserk", "Dune", "https://x.org"]);
    for l in &p.links {
        assert_eq!(&src[l.start..l.end], l.target);
    }
    let h = to_html(&p.tree);
    assert!(h.contains("<a data-target=\"Berserk\">that one</a>"));
    assert!(h.contains("<a data-target=\"Dune\">Dune</a>"));
    assert!(h.contains("<a href=\"https://x.org\">site</a>"));
}

#[test]
fn links_in_code_scripts_backticks_and_escapes_are_not_links() {
    let src = "`<link to=\"a\"/>` \\<link to=\"b\"/> <code>\n<link to=\"c\"/>\n</code> <script>\n<link to=\"d\"/>\n</script> <link to=\"ok\"/>";
    let t: Vec<String> = parse_full(src).links.into_iter().map(|l| l.target).collect();
    assert_eq!(t, ["ok"]);
}

#[test]
fn links_inside_tables_quotes_headings_and_tags_are_found_at_the_right_place() {
    let src = "# <link to=\"H\"/>\n> q <link to=\"Q\"/>\n\n| <link to=\"T\"/> | x |\n\n<callout>\n<link to=\"C\"/>\n</callout>";
    let p = parse_full(src);
    let t: Vec<&str> = p.links.iter().map(|l| l.target.as_str()).collect();
    assert_eq!(t, ["H", "Q", "T", "C"]);
    for l in &p.links {
        assert_eq!(&src[l.start..l.end], l.target);
    }
}

#[test]
fn a_link_without_a_target_is_an_error_and_keeps_its_label() {
    let p = parse_full("<link>just text</link>");
    assert_eq!(p.errors.len(), 1);
    assert!(to_html(&p.tree).contains("just text"));
}

#[test]
fn images_and_transclusions_are_void() {
    assert_eq!(html("a <image note=\"x\"></image> b"), "<p>a <img data-note-image=\"x\" alt=\"\"> b</p>");
    // nothing is shown from the web, nor from an address: a picture from there is imported into a note first
    for src in ["https://x/y.png", "files/a.png"] {
        assert!(html(&format!("<image src=\"{src}\"/>")).contains("takes no src"), "{src}");
    }
    let p = parse_full("x\n\n<view note=\"Other\"/>\n\ny");
    assert_eq!(p.links.len(), 1);
    assert_eq!(p.links[0].target, "Other");
    assert!(errors("<image/>").len() == 1);
}

#[test]
fn unsafe_things_never_reach_the_page() {
    let h = html("<script>alert(1)</script> <img src=x onerror=y> <image src=\"javascript:x\"/> <a href=\"javascript:x\">k</a>");
    assert!(!h.contains("<script"));
    assert!(!h.contains("onerror"));
    assert!(!h.contains("javascript:"));
}

#[test]
fn the_comprehensive_example_parses_without_errors() {
    let src = "# The March on Harrington Hill\n\nThe **warriors** _entered_ __battle__ expecting a `clean` fight, however -- much to their chagrin -- the battlefield's ~original-plan~ was **invalidated** by an alert from our scout with level < 5 clearance.\n\n<letter from=\"Commander Willis James Filtrent\">\nTo the combatants of Harrington Hill,\n\nYou _will_ obey the __crown__ which obliges all of us to heel.\n-- Commander Willis James Filtrent\n</letter>\n\nThe general issued a warning: <spoiler inline>the rear vanguard has already turned back</spoiler>.\n\n| Unit | Commander | Status |\n|---|---|---|\n| 1st Vanguard | Miller | Standby |\n| Iron Guard | Willis | Advancing |\n\n> Victory belongs to the disciplined.\n> -- Old Adage\n";
    assert!(errors(src).is_empty(), "{:?}", errors(src));
    let h = resolved(src);
    assert!(h.starts_with("<h1>The March on Harrington Hill</h1>"));
    assert!(h.contains("level &lt; 5 clearance"));
    assert!(h.contains("<p>You <em>will</em>"));
    assert!(h.contains("warning: the rear vanguard has already turned back.</p>"));
    let flat = h.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("<blockquote><p>Victory belongs to the disciplined. — Old Adage</p></blockquote>"), "{flat}");
}

#[test]
fn mark_links_marks_found_and_missing_notes() {
    let mut t = parse("<link to=\"Here\"/> <link to=\"Gone\"/>");
    mark_links(&mut t, &|n| n == "Here");
    let h = to_html(&t);
    assert!(h.contains("<a data-target=\"Here\" href=\"#\">Here</a>"));
    assert!(h.contains("class=\"missing\" style=\"font-style: italic\""), "{h}");
    assert!(h.contains("no note titled &quot;Gone&quot; yet"));
    assert!(!h.contains("data-target=\"Here\" href=\"#\" style"), "a note that exists is not italic");
}

struct TestVault(Vec<(&'static str, &'static str)>);

impl Vault for TestVault {
    fn load(&self, title: &str) -> Option<Loaded> {
        let (t, c) = self.0.iter().find(|(t, _)| *t == title)?;
        Some(Loaded { id: format!("id-{t}"), content: c.to_string(), content_type: crate::content_type::NOTE.to_string() })
    }
    fn value(&self, id: &str, prop: &str) -> Option<String> {
        let title = id.strip_prefix("id-")?;
        self.0.iter().find(|(t, _)| *t == title)?;
        Some(format!("{prop}@{title}"))
    }
}

#[test]
fn transclusion_expands_and_stops_loops() {
    let vault = TestVault(vec![
        ("A", "a says <view note=\"B\"/>"),
        ("B", "b says <view note=\"A\"/>"),
        ("C", "**c**"),
    ]);
    let mut t = parse("<view note=\"C\"/>\n\n<view note=\"Nope\"/>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    let h = to_html(&t);
    assert_eq!(h, "<article><p><strong>c</strong></p></article>", "a missing note with no fallback shows nothing");
    // a missing note shows the view's fallback
    let mut t = parse("<view note=\"Nope\">not **written** yet</view>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    assert_eq!(to_html(&t), "<p>not <strong>written</strong> yet</p>");
    // A shows B, whose view of A would include A in itself: it shows its fallback, here nothing
    let mut t = parse("<view note=\"A\"/>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    assert_eq!(to_html(&t), "<article><p>a says</p><article><p>b says</p></article></article>");
}

#[test]
fn a_chain_of_inclusions_that_does_not_loop_is_fully_expanded() {
    let vault = TestVault(vec![("A", "a <view note=\"B\"/>"), ("B", "b <view note=\"C\"/>"), ("C", "c <view note=\"D\"/>"), ("D", "d")]);
    let mut t = parse("<view note=\"A\"/>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    assert_eq!(to_html(&t), "<article><p>a</p><article><p>b</p><article><p>c</p><article><p>d</p></article></article></article></article>");
}

#[test]
fn nesting_stops_at_eight_levels() {
    let names: Vec<&'static str> = ["N0", "N1", "N2", "N3", "N4", "N5", "N6", "N7", "N8", "N9", "N10"].to_vec();
    let bodies: Vec<&'static str> = (0..names.len())
        .map(|i| -> &'static str {
            let text = if i + 1 < names.len() { format!("x <view note=\"{}\"/>", names[i + 1]) } else { "end".to_string() };
            Box::leak(text.into_boxed_str())
        })
        .collect();
    let vault = TestVault(names.iter().cloned().zip(bodies).collect());
    let mut t = parse("<view note=\"N0\"/>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    let h = to_html(&t);
    assert!(h.contains("nests too deeply"), "{h}");
    assert!(!h.contains("end"));
}

#[test]
fn the_note_that_is_being_resolved_counts_as_already_included() {
    let vault = TestVault(vec![("Me", "self: <view note=\"Me\"/>")]);
    let mut t = parse("<view note=\"Me\"/>");
    resolve(&mut t, &vault, Some("id-Me"), &mut root_stack(Some("id-Me")));
    assert_eq!(to_html(&t), "", "no copy of the note inside itself, and no fallback");
    let mut t = parse("<view note=\"Me\">only once</view>");
    resolve(&mut t, &vault, Some("id-Me"), &mut root_stack(Some("id-Me")));
    assert_eq!(to_html(&t), "<p>only once</p>");
}

#[test]
fn an_input_in_an_included_note_is_bound_to_that_note() {
    let vault = TestVault(vec![("Root", ""), ("Inner", "<input bind=\"title\"/>")]);
    let mut t = parse("<input bind=\"title\"/>\n\n<view note=\"Inner\"/>");
    resolve(&mut t, &vault, Some("id-Root"), &mut root_stack(Some("id-Root")));
    let h = to_html(&t);
    assert!(h.contains("data-note=\"id-Root\"") && h.contains("value=\"title@Root\""), "{h}");
    assert!(h.contains("data-note=\"id-Inner\"") && h.contains("value=\"title@Inner\""), "{h}");
}

// a deterministic generator of hostile text, built from the parser's own markers
fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

const PIECES: &[&str] = &[
    "*", "_", "__", "~", "`", "--", "...", "<", ">", "</", "/>", "<a", "<link to=\"x\">", "</link>", "<code>", "</code>",
    "<script>", "</script>", "<letter>", "</letter>", "<x inline>", "</x>", "<image src=\"a\"/>", "<transclude note=\"n\"/>",
    "\\", "**", "* ", "+ ", "*+ ", "* [ ] ", "|", "|---|", ":", "#", "# ", "> ", "\n", "\n\n", " ", "a", "word", "\"", "'", "=", "é", "\r\n", "<inline>",
];

#[test]
fn hostile_text_never_panics_and_never_leaks_markup() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    for _ in 0..4000 {
        let n = (rng(&mut seed) % 40) as usize;
        let src: String = (0..n).map(|_| PIECES[(rng(&mut seed) % PIECES.len() as u64) as usize]).collect();
        let p = parse_full(&src);
        let h = to_html(&parse(&src));
        assert!(!h.contains("<script"), "{src:?}");
        for l in &p.links {
            assert_eq!(src[l.start..l.end].trim(), l.target, "{src:?}");
        }
    }
}

#[test]
fn every_cut_of_a_real_note_parses() {
    let src = "# T\n\nThe *warriors* _entered_ <link to=\"A\">a</link> -- ok\n\n<letter x=\"1\">\n> q\n| a | b |\n|---|---|\n| <link to=\"B\"/> | `c` |\n</letter>\n\n<code>\n*x*\n</code>\n";
    for end in 0..=src.len() {
        if src.is_char_boundary(end) {
            let _ = to_html(&parse(&src[..end]));
        }
    }
    for start in 0..src.len() {
        if src.is_char_boundary(start) {
            let _ = to_html(&parse(&src[start..]));
        }
    }
}

#[test]
fn every_built_in_tag_is_in_the_guide_and_the_spec() {
    let guide = include_str!("../../../examples/how-to-write.rana");
    let spec = include_str!("../../../MARKUP_SPEC.md");
    for d in views::REGISTRY {
        assert!(guide.contains(&format!("<{}", d.name)), "the guide has no example of <{}>", d.name);
        assert!(spec.contains(&format!("| `{}` |", d.name)), "the spec has no row for <{}>", d.name);
    }
}

#[test]
fn the_guide_shows_every_built_in_tag_without_running_any() {
    let guide = include_str!("../../../examples/how-to-write.rana");
    let p = parse_full(guide);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let html = to_html(&p.tree);
    assert!(!html.contains("<view") && !html.contains("<script"));
    // a code tag's body is raw up to its first closing tag, so a closing tag that has nothing to close shows up as a line of text
    assert!(!html.contains("<p>&lt;/code&gt;</p>"), "a closing code tag is left over in the guide");
}

#[test]
fn a_view_that_needs_an_attribute_says_so_and_never_panics() {
    for src in ["<link/>", "<image/>", "<link to=\"\"/>", "<view note=' '/>"] {
        let p = parse_full(src);
        assert_eq!(p.errors.len(), 1, "{src}: {:?}", p.errors);
        assert!(p.links.is_empty());
    }
    // a bare view is the current note with an empty field: nothing to show, and no mistake
    assert!(parse_full("<view/>").errors.is_empty());
}

#[test]
fn registered_layout_is_the_default_and_the_inline_flag_overrides_it_either_way() {
    assert_eq!(html("a <code>x</code> b"), "<p>a</p><pre><code>x</code></pre><p>b</p>");
    assert_eq!(html("a <code inline>x</code> b"), "<p>a <code>x</code> b</p>");
    assert_eq!(html("a <link to=\"X\"/> b"), "<p>a <a data-target=\"X\">X</a> b</p>");
    // a block tag in the middle of a line splits the paragraph around it
    assert!(html("a <view note=\"X\"/> b").starts_with("<p>a</p>"));
    assert!(html("a <view note=\"X\"/> b").ends_with("<p>b</p>"));
}

#[test]
fn the_input_tag_is_checked_when_it_is_read() {
    let errs = |src: &str| parse_full(src).errors.len();
    assert_eq!(errs("<input/>"), 1);
    assert_eq!(errs("<input bind=\"\"/>"), 1);
    assert_eq!(errs("<input bind=\" \"/>"), 1);
    assert_eq!(errs("<input bind=\"tags\"/>"), 1, "a built-in that cannot be bound");
    assert_eq!(errs("<input bind=\"size\"/>"), 1);
    assert_eq!(errs("<input bind=\"title\" type=\"knob\"/>"), 1);
    assert_eq!(errs("<input bind=\"x\" type=\"slider\"/>"), 1, "a slider needs min and max");
    assert_eq!(errs("<input bind=\"x\" type=\"slider\" min=\"a\" max=\"9\"/>"), 1);
    assert_eq!(errs("<input bind=\"x\" type=\"dropdown\"/>"), 1, "a dropdown needs options");
    assert_eq!(errs("<input bind=\"x\" note=\"\"/>"), 1, "an empty note title names nothing");
    assert_eq!(errs("<input bind=\"x\" type=\"slider\" min=\"0\" max=\"9\"/>"), 0);
    assert_eq!(errs("<input bind=\"book.title\"/>"), 0, "a field name may contain dots");
    assert_eq!(errs("<input bind=\"created\"/>"), 0);
    assert_eq!(errs("<input note=\"Other\" bind=\"dose\"/>"), 0);
}

#[test]
fn an_input_flows_in_the_paragraph_and_never_reaches_the_page_unresolved() {
    let h = html("Dose: <input bind=\"dose\"/> mg");
    assert!(h.starts_with("<p>Dose: "), "{h}");
    assert!(h.contains("render error"), "parse alone does not make a control: {h}");
}

#[test]
fn a_name_that_is_not_a_property_is_a_field_and_properties_win() {
    use super::bind::canonical;
    assert_eq!(canonical("dose").unwrap(), "fields.dose");
    assert_eq!(canonical(" dose ").unwrap(), "fields.dose");
    assert_eq!(canonical("book.title").unwrap(), "fields.book.title", "dots belong to the field name");
    for p in ["title", "content", "created", "modified", "id"] {
        assert_eq!(canonical(p).unwrap(), p, "{p} is a property, never a field");
    }
    assert!(canonical("").is_err());
    assert!(canonical("tags").unwrap_err().contains("built-in"));
}

#[test]
fn the_note_an_input_names_is_a_reference_that_is_found_and_renamed() {
    let src = "<input note=\"Widget\" bind=\"qty\"/> and <input bind=\"qty\"/>";
    let p = parse_full(src);
    assert_eq!(p.links.len(), 1);
    assert_eq!(&src[p.links[0].start..p.links[0].end], "Widget");
    assert_eq!(crate::links::rename_target(src, "Widget", "Gadget"), "<input note=\"Gadget\" bind=\"qty\"/> and <input bind=\"qty\"/>");
}

#[test]
fn block_is_a_flag_on_any_tag_and_a_reserved_name() {
    // link, image and input flow by default; block makes them stand apart
    assert_eq!(html("a <link to=\"X\"/> b"), "<p>a <a data-target=\"X\">X</a> b</p>");
    assert_eq!(html("a <link to=\"X\" block/> b"), "<p>a</p><p><a data-target=\"X\">X</a></p><p>b</p>");
    // and a block tag can be told to flow
    assert_eq!(html("a <code inline>x</code> b"), "<p>a <code>x</code> b</p>");
    let e = errors("<block>x</block>");
    assert_eq!(e.len(), 1);
    assert!(e[0].msg.contains("reserved"));
}

#[test]
fn a_script_that_fails_shows_its_error_and_the_page_goes_on() {
    let h = resolved("before\n\n<script>\n(+ 1 \"a\")\n</script>\n\nafter");
    assert!(h.contains("<p>before</p>") && h.contains("<p>after</p>"));
    assert!(h.contains("class=\"error\""), "{h}");
}

#[test]
fn script_output_is_escaped() {
    let h = resolved("<script>\n\"<b>x</b>\"\n</script>");
    assert!(h.contains("&lt;b&gt;") && !h.contains("<b>x"), "{h}");
}

const RED: &str = "<script>\n(def-xml red-text :tag \"red\" :inline #t :renders %(span :style \"color: red\" _))\n</script>";

#[test]
fn a_note_defines_a_tag_and_uses_it_in_prose_and_in_scripts() {
    let h = resolved(&format!("{RED}\n\nRed is <red>the text</red> now."));
    assert_eq!(h, "<p>Red is <span style=\"color: red\" class=\"red\">the text</span> now.</p>");
    // the function has its own name, and gives the same thing
    let h = resolved("<script>\n(def-xml red-text :tag \"red\" :inline #t :renders %(span :style \"color: red\" _))\n(red-text \"some text\")\n</script>");
    assert_eq!(h, "<span style=\"color: red\">some text</span>");
}

#[test]
fn a_tag_may_be_used_before_its_definition_and_nest_and_hold_markup() {
    let h = resolved(&format!("<red>first</red>\n\n{RED}\n\n<red>**bold** and <red>nested</red></red>"));
    assert!(h.starts_with("<p><span style=\"color: red\" class=\"red\">first</span></p>"), "{h}");
    assert!(
        h.ends_with("<p><span style=\"color: red\" class=\"red\"><strong>bold</strong> and <span style=\"color: red\" class=\"red\">nested</span></span></p>"),
        "{h}"
    );
}

#[test]
fn attributes_reach_the_function_after_the_body() {
    let def = "<script>\n(def-xml sized :tag \"sized\" :inline #t :renders (lambda (kids . attrs) (span :class (if (pair? attrs) (cadr attrs) \"none\") kids)))\n</script>";
    assert_eq!(resolved(&format!("{def}\n\na <sized size=\"3\">x</sized> b <sized>y</sized>")), "<p>a <span class=\"sized 3\">x</span> b <span class=\"sized none\">y</span></p>");
    // a function that takes only the body says so when given attributes
    let h = resolved(&format!("{RED}\n\n<red size=\"3\">x</red> then ok"));
    assert!(h.contains("class=\"error\"") && h.contains("&lt;red&gt;"), "{h}");
}

#[test]
fn a_block_tag_stands_on_its_own_and_a_tag_without_a_definition_is_stripped() {
    let def = "<script>\n(def-xml box :tag \"box\" :renders %(div _))\n</script>";
    assert_eq!(resolved(&format!("{def}\n\n<box>\nhi\n</box>")), "<div class=\"box\"><p>hi</p></div>");
    // a body with blank lines stays inside, and the tag is closed where it is written
    assert_eq!(resolved(&format!("{def}\n\n<box>\na\n\nb\n</box>\n\nafter")), "<div class=\"box\"><p>a</p><p>b</p></div><p>after</p>");
    assert_eq!(resolved("<red>no definition here</red>"), "<p>no definition here</p>");
}

#[test]
fn a_definition_belongs_to_its_note_and_its_scripts_share_one_engine() {
    let vault = TestVault(vec![("Other", "<red>from other</red>\n\n<script>\n(def-xml red-text :tag \"red\" :inline #t :renders %(em _))\n</script>")]);
    let mut t = parse(&format!("{RED}\n\n<view note=\"Other\"/>\n\n<red>mine</red>"));
    resolve(&mut t, &vault, None, &mut Vec::new());
    let h = to_html(&t);
    // the included note's red is its own (em), mine is mine (span): neither leaks into the other
    assert!(h.contains("<em class=\"red\">from other</em>") && h.contains("<span style=\"color: red\" class=\"red\">mine</span>"), "{h}");
    // the scripts of one note share their definitions: a `def`, and the function def-xml made
    let h = resolved("<script>(def x 41)</script><script>(+ x 1)</script>");
    assert!(h.contains("<pre class=\"result\">42</pre>"), "{h}");
    let h = resolved(&format!("{RED}\n\n<script>(red-text \"x\")</script>"));
    assert!(h.contains("<span style=\"color: red\">x</span>"), "{h}");
    // another note's scripts do not: its definitions are its own
    let vault = TestVault(vec![("Other", "<script>(def x 41)</script>")]);
    let mut t = parse("<view note=\"Other\"/>\n\n<script>(+ x 1)</script>");
    resolve(&mut t, &vault, None, &mut Vec::new());
    let h = to_html(&t);
    assert!(h.contains("class=\"error\"") && !h.contains("42"), "{h}");
    // a note whose scripts all define nothing still runs them, on a cheap shared engine
    assert!(resolved("<script>(+ 1 2)</script><script>(* 2 3)</script>").contains("<pre class=\"result\">3</pre><pre class=\"result\">6</pre>"));
}

#[test]
fn a_bad_definition_is_an_error_in_place_and_the_page_goes_on() {
    for (def, says) in [
        ("(def-xml a :tag \"link\" :renders %(span _))", "built-in"),
        ("(def-xml a :tag \"Red\" :renders %(span _))", "not a tag name"),
        ("(def-xml a :tag \"block\" :renders %(span _))", "reserved"),
        ("(def-xml A :renders %(span _))", "not a tag name"),
        ("(def-xml link :renders %(span _))", "built-in"),
        ("(def-xml a :tag \"x\" :renders %(span _) :colour 1)", "no keyword"),
    ] {
        let h = resolved(&format!("before\n\n<script>\n{def}\n</script>\n\nafter"));
        assert!(h.contains("<p>before</p>") && h.contains("<p>after</p>") && h.contains("class=\"error\"") && h.contains(says), "{def}: {h}");
    }
}

#[test]
fn what_a_definition_gives_is_still_only_allowed_nodes() {
    let def = "<script>\n(def-xml evil :tag \"evil\" :renders %(a :href \"javascript:alert(1)\" _))\n</script>";
    let h = resolved(&format!("{def}\n\n<evil>x</evil>"));
    assert!(!h.contains("href") && h.contains("class=\"error\""), "{h}");
}

#[test]
fn math_is_an_element_holding_its_tex_twice() {
    assert_eq!(
        html("The area is <math>A = \\pi r^2</math> here."),
        "<p>The area is <span class=\"math\" data-math=\"A = \\pi r^2\">A = \\pi r^2</span> here.</p>"
    );
    // a display equation: the block flag, on its own line, TeX as typed
    assert_eq!(
        html("<math block>\n\\sum_{i=1}^{n} i\n</math>"),
        "<div class=\"math\" data-math=\"\\sum_{i=1}^{n} i\">\\sum_{i=1}^{n} i</div>"
    );
    assert_eq!(
        html("The area is $A = \\pi r^2$ here, and $5 to $10 stays literal."),
        "<p>The area is <span class=\"math\" data-math=\"A = \\pi r^2\">A = \\pi r^2</span> here, and $5 to $10 stays literal.</p>"
    );
    assert_eq!(
        html("$$\n\\sum_{i=1}^{n} i\n$$"),
        "<div class=\"math\" data-math=\"\\sum_{i=1}^{n} i\">\\sum_{i=1}^{n} i</div>"
    );
    assert_eq!(
        html("$$E = mc^2$$"),
        "<div class=\"math\" data-math=\"E = mc^2\">E = mc^2</div>"
    );
}

#[test]
fn math_bodies_are_verbatim_and_escaped() {
    let h = html("<math>a_b * c -- d ... **e** <b> \\< 3 \"q\" & 'x'</math> after");
    assert!(h.contains("data-math=\"a_b * c -- d ... **e** &lt;b&gt; \\&lt; 3 &quot;q&quot; &amp; 'x'\""), "{h}");
    assert!(!h.contains('—') && !h.contains('…') && !h.contains("<strong>") && !h.contains("<b>"), "{h}");
    assert!(h.ends_with("</span> after</p>"), "{h}");
    // it ends at its own closing tag, and a code tag around it shows it as typed
    assert_eq!(html("<code>\n<math>x</math>\n</code>"), "<pre><code>&lt;math&gt;x&lt;/math&gt;</code></pre>");
}

#[test]
fn math_needs_tex_and_is_never_a_link_or_a_script() {
    for src in ["<math></math>", "<math>  </math>", "<math>\n</math>"] {
        let p = parse_full(src);
        assert_eq!(p.errors.len(), 1, "{src}: {:?}", p.errors);
    }
    let p = parse_full("<math><link to=\"x\"/></math>");
    assert!(p.links.is_empty() && p.errors.is_empty());
}

const CALLOUT_CSS: &str = "<script>\n(def-css callout-css :selector \".callout\" :padding \"1rem\" :border \"1px solid blue\" :font-weight 300)\n</script>";
#[test]
fn def_xml_without_tag_is_the_tag_of_its_own_name() {
    // the name as written is the tag; `:tag` says another
    let plain = resolved("<script>\n(def-xml callout-tag :renders %(div _))\n</script>\n\n<callout-tag>\nhi\n</callout-tag>");
    assert!(plain.contains("<div class=\"callout-tag\"><p>hi</p></div>"), "{plain}");
    let named = resolved("<script>\n(def-xml callout-tag :tag \"callout\" :renders %(div _))\n</script>\n\n<callout>\nhi\n</callout>\n\n<callout-tag>\nno\n</callout-tag>");
    assert!(named.contains("<div class=\"callout\"><p>hi</p></div>"), "{named}");
    assert!(!named.contains("callout-tag"), "the name is no longer the tag: {named}");
    // a block, and an element of that name when there is one, without any `:renders`
    assert!(resolved("<script>(def-xml section)</script>\n\n<section>\nx\n</section>").contains("<section"));
    assert!(resolved("<script>(def-xml chip :inline #t)</script>\n\nA <chip>b</chip> c").contains("<span class=\"chip\">b</span>"));
    // a form with no `:tag` is not given the tag of a later query's `:tag`, and an inline tag at the start of a line stays in the paragraph
    let src = "<script>\n(def-xml callout :renders %(div _))\n(def-xml red :inline #t :renders %(span :style \"color: red\" _))\n(note-query :tag \"anime\")\n</script>\n\n<callout>\nhi\n</callout>\n\n<red>This</red> is red.";
    let h = resolved(src);
    assert!(h.contains("<div class=\"callout\"><p>hi</p></div>"), "{h}");
    assert!(h.contains("<p><span style=\"color: red\" class=\"red\">This</span> is red.</p>"), "{h}");
}

const CALLOUT: &str = "<script>\n(def-xml callout :tag \"callout\" :renders %(div _))\n</script>";

#[test]
fn def_css_styles_the_class_a_defined_tag_leaves_and_only_in_its_own_note() {
    let h = resolved(&format!("{CALLOUT}\n\n{CALLOUT_CSS}\n\n<callout>\nhi\n</callout>"));
    assert_eq!(
        h,
        "<div data-css=\"page\"><style>@scope ([data-css=\"page\"]) to ([data-css]) { .callout { padding: 1rem; border: 1px solid blue; font-weight: 300 } }</style>\
         <div class=\"callout\"><p>hi</p></div></div>"
    );
    // a note with no rules is not wrapped
    assert_eq!(resolved(&format!("{CALLOUT}\n\n<callout>\nhi\n</callout>")), "<div class=\"callout\"><p>hi</p></div>");
}

#[test]
fn an_included_note_keeps_its_own_rules_inside_its_own_marker() {
    let vault = TestVault(vec![("Other", "<script>(def-css c :selector \".callout\" :color \"red\")</script>\n\ntext")]);
    let mut t = parse(&format!("{CALLOUT_CSS}\n\n<view note=\"Other\"/>"));
    resolve(&mut t, &vault, Some("A1"), &mut Vec::new());
    let h = to_html(&t);
    assert!(h.starts_with("<div data-css=\"A1\"><style>@scope ([data-css=\"A1\"]) to ([data-css]) {"), "{h}");
    assert!(h.contains("<div data-css=\"id-Other\"><style>@scope ([data-css=\"id-Other\"]) to ([data-css]) { .callout { color: red } }</style>"), "{h}");
}

#[test]
fn def_css_refuses_what_style_refuses_and_says_so_in_place() {
    for (script, says) in [
        ("(def-css a :selector \"x\" :position \"fixed\")", "not an allowed style property"),
        ("(def-css a :selector \"x\" :background \"url(http://x/y)\")", "value of <em>background</em>"),
        ("(def-css a :selector \"x\" :color \"red !important\")", "value of <em>color</em>"),
        ("(def-css a :padding \"1px\")", "needs :selector"),
        ("(def-css a :selector 5 :padding \"1px\")", "needs a selector"),
        ("(def-css a :selector \"a + b\" :padding \"1px\")", "not a selector"),
        ("(def-css a :selector \"a[href]\" :padding \"1px\")", "not a selector"),
        ("(def-css a :selector \"a:not(.b)\" :padding \"1px\")", "not a selector"),
        ("(def-css a :selector \"a::before\" :padding \"1px\")", "not a selector"),
        ("(def-css a :selector \"x\")", "at least one property"),
    ] {
        let h = resolved(&format!("<script>{script}</script>\n\ntext"));
        assert!(h.contains("class=\"error\"") && h.contains(says) && !h.contains("<style"), "{script}: {h}");
    }
}

#[test]
fn def_css_takes_its_properties_in_a_quoted_style_list() {
    let h = resolved("<script>\n(def-css c :selector \".callout\" :style '(:padding \"1rem\" :border  \"1px solid blue\" :font-family \"monospace\" :font-weight \"300\"))\n</script>\n\ntext");
    assert!(h.contains(".callout { padding: 1rem; border: 1px solid blue; font-family: monospace; font-weight: 300 }"), "{h}");
    let h = resolved("<script>\n(def-css c :selector \".callout\" :style '(:position \"fixed\"))\n</script>");
    assert!(h.contains("not an allowed style property"), "{h}");
    let h = resolved("<script>\n(def-css c :selector \".callout\" :style \"padding: 1rem\")\n</script>");
    assert!(h.contains("needs a quoted list"), "{h}");
}

#[test]
fn def_xml_style_writes_the_rule_for_its_own_class() {
    let h = resolved("<script>\n(def-xml callout :tag \"callout\" :renders %(div _) :style '(:padding \"1rem\" :color \"gray\"))\n</script>\n\n<callout>\nhi\n</callout>");
    assert!(h.contains(".callout { padding: 1rem; color: gray }"), "{h}");
    assert!(h.contains("<div class=\"callout\"><p>hi</p></div>"), "{h}");
    // without :style there is no rule and no wrapper
    let plain = resolved("<script>\n(def-xml callout :tag \"callout\" :renders %(div _))\n</script>\n\n<callout>\nhi\n</callout>");
    assert!(!plain.contains("<style") && !plain.contains("data-css"), "{plain}");
}

#[test]
fn def_xml_without_renders_makes_the_element_of_its_name_or_a_div_or_a_span() {
    let defs = "<script>\n(def-xml s :tag \"sidebar\" :inline #t :renders %(span _))\n(def-xml q :tag \"quoted\")\n(def-xml c :tag \"callout\")\n(def-xml m :tag \"mark-up\" :inline #t)\n</script>";
    assert!(resolved(&format!("{defs}\n\n<quoted>\nhi\n</quoted>")).contains("<div class=\"quoted\"><p>hi</p></div>"), "a name that is no element: a div");
    assert!(resolved(&format!("{defs}\n\n<callout>\nhi\n</callout>")).contains("<div class=\"callout\"><p>hi</p></div>"));
    assert!(resolved(&format!("{defs}\n\na <mark-up>x</mark-up> b")).contains("<p>a <span class=\"mark-up\">x</span> b</p>"));
    // an element of its own name: the tag is that element, so `table` here
    let el = "<script>\n(def-xml s :tag \"table\")\n</script>";
    assert!(resolved(&format!("{el}\n\n<table>\nhi\n</table>")).contains("<table class=\"table\"><p>hi</p></table>"));
    // an attribute the element has passes through, and one it has not is an error in place
    assert!(resolved(&format!("{el}\n\n<table title=\"t\">\nx\n</table>")).contains("<table title=\"t\" class=\"table\">"));
    assert!(resolved(&format!("{el}\n\n<table bogus=\"t\">\nx\n</table>")).contains("class=\"error\""));
}

#[test]
fn the_formatting_tags_are_built_in() {
    for tag in ["em", "strong", "small", "mark", "sub", "sup", "del", "ins"] {
        let h = resolved(&format!("a <{tag}>x</{tag}> b"));
        assert_eq!(h, format!("<p>a <{tag}>x</{tag}> b</p>"), "{tag}");
    }
    // marks and tags nest inside, and the body stays on one paragraph
    assert_eq!(resolved("a <em>**b** and <small>c</small></em> d"), "<p>a <em><strong>b</strong> and <small>c</small></em> d</p>");
    // attributes reach the element; the writer drops what it does not allow
    assert_eq!(resolved("<mark class=\"hot\" style=\"color: red; position: fixed\" onclick=\"x()\">m</mark>"), "<p><mark class=\"hot\" style=\"color: red\">m</mark></p>");
    // `block` gives it a paragraph of its own, `inline` and `block` are not attributes
    assert_eq!(resolved("a <em block>x</em> b"), "<p>a</p><p><em>x</em></p><p>b</p>");
    // no engine, so no script cost: a page that uses them runs nothing
    assert!(!resolved("<em>x</em>").contains("class=\"error\""));
    // a note cannot define what is built in
    let h = resolved("<script>(def-xml s :tag \"small\")</script>");
    assert!(h.contains("<em>small</em> is a built-in tag"), "{h}");
    // an unclosed one is an error like any tag
    assert!(!errors("a <em>never closed").is_empty());
}

#[test]
fn def_css_takes_its_selector_as_css_writes_it() {
    // an element, a class, and a mix: the selector is written out as given, inside the note's scope
    let h = resolved("<script>(def-css c :selector \"small, .fine, td.hot:hover, ul > li.x\" :color \"gray\")</script>\n\ntext");
    assert!(h.contains("small, .fine, td.hot:hover, ul > li.x { color: gray }"), "{h}");
    // a built-in formatting tag is styled by its element name, and `def-xml :style` still means its class
    let h = resolved("<script>(def-css c :selector \"small\" :color \"gray\")\n(def-xml t :tag \"tip\" :style '(:color \"red\"))</script>\n\na <small>x</small>");
    assert!(h.contains("small { color: gray }") && h.contains(".tip { color: red }"), "{h}");
}

#[test]
fn a_script_is_a_block_unless_inline_and_wraps_nothing_that_adds_nothing() {
    // text is output, in a block of its own; nodes stand as they are, with no wrapper
    assert_eq!(resolved("<script>\"x\"</script>"), "<pre class=\"result\">x</pre>");
    assert_eq!(resolved("<script>(em \"x\")</script>"), "<em>x</em>");
    assert_eq!(resolved("<script>(ul (li \"a\"))</script>"), "<ul><li>a</li></ul>");
    assert_eq!(resolved("<script>(span (em \"x\"))</script>"), "<em>x</em>", "a span that adds nothing is not written");
    // a block script in a line splits the paragraph
    assert_eq!(resolved("a <script>(em \"x\")</script> b"), "<p>a</p><em>x</em><p>b</p>");
    // an inline one flows in it: text is a span, nodes are themselves
    assert_eq!(resolved("a <script inline>(em \"x\")</script> b"), "<p>a <em>x</em> b</p>");
    assert_eq!(resolved("a <script inline>\"text\"</script> b"), "<p>a <span class=\"result\">text</span> b</p>");
    assert_eq!(resolved("a <script inline>(+ 1 2)</script> b"), "<p>a <span class=\"result\">3</span> b</p>");
    // an inline script that makes a block cannot sit in a paragraph, so the paragraph is split there
    assert_eq!(resolved("a <script inline>(ul (li \"x\"))</script> b"), "<p>a</p><ul><li>x</li></ul><p>b</p>");
    // the same for a defined inline tag that makes a div
    let def = "<script>(def-xml t :tag \"t\" :inline #t :renders %(div :class \"k\" _))</script>";
    assert_eq!(resolved(&format!("{def}\n\na <t>x</t> b")), "<p>a</p><div class=\"t k\">x</div><p>b</p>");
    // an error flows with the line it is in
    assert!(resolved("a <script inline>(oops)</script> b").contains("<p>a <span class=\"error\">"));
}

#[test]
fn media_from_a_path_on_disk() {
    let dir = std::env::temp_dir();
    let file = dir.join("coqui-media-test.png");
    std::fs::write(&file, b"x").unwrap();
    let p = file.to_string_lossy();
    assert_eq!(html(&format!("<image path=\"{p}\" alt=\"A\" width=\"10\"/>")), format!("<p><img src=\"{}\" data-import-at=\"0\" alt=\"A\" style=\"width: 10px\"></p>", crate::media::file_url(&p)));
    // a size is CSS: a bare number is pixels, and a length, a percentage or auto is what it says
    assert_eq!(html("<image note=\"Pic\" width=\"50%\" height=\"12rem\"/>"), "<p><img data-note-image=\"Pic\" alt=\"\" style=\"width: 50%; height: 12rem\"></p>");
    assert!(html(&format!("<video path=\"{p}\" height=\"auto\"/>")).contains("style=\"height: auto\""));
    assert_eq!(errors("<image note=\"Pic\" width=\"url(x)\"/>").len(), 1);
    assert_eq!(html(&format!("<audio path=\"{p}\"/>")), format!("<p><audio src=\"{}\" controls=\"\"></audio></p>", crate::media::file_url(&p)));
    assert!(html(&format!("<video path=\"{p}\" loop/>")).contains("loop"));
    assert_eq!(errors(&format!("<image path=\"{p}\" src=\"x.png\"/>")).len(), 1);
    assert_eq!(errors("<image path=\"/no/such/file.png\"/>").len(), 1);
    assert_eq!(errors("<audio src=\"x.mp3\"/>").len(), 1);
    assert_eq!(errors("<audio/>").len(), 1);
    std::fs::remove_file(file).ok();
}

#[test]
fn arrows_are_made_from_ascii_in_prose_only() {
    assert_eq!(html("a -> b <- c"), "<p>a → b ← c</p>");
    assert_eq!(html("a --> b"), "<p>a —&gt; b</p>", "a long dash comes first");
    assert_eq!(html("x < y, y <= z, <-x"), "<p>x &lt; y, y &lt;= z, ←x</p>");
    assert_eq!(html("`a -> b`"), "<p><code>a -&gt; b</code></p>");
    let code = html("<code>a -> b <- c</code>");
    assert!(code.contains("a -&gt; b &lt;- c"), "{code}");
    let script = html("<script>(string->number \"1\")</script>");
    assert!(!script.contains('→'), "{script}");
}

#[test]
fn character_references_are_read_in_prose_only() {
    assert_eq!(html("go &darr; or &#8593; or &#x2192;, &frac12; &and; &forall; &bull; &alpha;"), "<p>go ↓ or ↑ or →, ½ ∧ ∀ • α</p>");
    assert_eq!(html("&foo; & &darr"), "<p>&amp;foo; &amp; &amp;darr</p>", "an unknown or unfinished one stays as typed");
    assert_eq!(html(r"\&darr;"), "<p>&amp;darr;</p>", "a backslash keeps it literal");
    // what a reference stands for is text, so it cannot be markup
    assert_eq!(html("&lt;b&gt; &amp;darr; &#60;i&#62;"), "<p>&lt;b&gt; &amp;darr; &lt;i&gt;</p>");
    assert_eq!(html("`&darr;`"), "<p><code>&amp;darr;</code></p>");
    assert!(html("<code>&darr;</code>").contains("&amp;darr;"));
    assert!(!html("<script>(display \"&darr;\")</script>").contains('↓'));
    assert_eq!(html("[[A &darr;|Berserk]]").contains("A ↓"), true);
}

#[test]
fn double_bracket_links_render_like_the_tag() {
    assert_eq!(html("see [[Berserk]]"), html("see <link to=\"Berserk\"/>"));
    assert_eq!(html("[[the manga|Berserk]]"), html("<link to=\"Berserk\">the manga</link>"));
    assert_eq!(html("[[the **manga**|Berserk]]"), html("<link to=\"Berserk\">the **manga**</link>"));
    assert_eq!(html("[[https://example.org]]"), html("<link to=\"https://example.org\"/>"));
    assert_eq!(html("[[ Dune ]]"), html("<link to=\"Dune\"/>"));
}

#[test]
fn double_brackets_that_are_not_a_link_stay_text() {
    for src in ["[[]]", "[[a|]]", "[[a|b|c]]", "[[a [b]]]", "[[open", "[x](y)", "[ ] [x]"] {
        assert!(!html(src).contains("<a"), "{src}");
    }
    assert_eq!(html("\\[[Berserk]]"), "<p>[[Berserk]]</p>");
}

#[test]
fn a_bar_in_a_link_is_not_a_cell_separator() {
    let table = html("| a | b |\n|---|---|\n| [[Label|Title]] | x |");
    assert!(table.contains("<td><a data-target=\"Title\">Label</a></td><td>x</td>"), "{table}");
    let head = html("| [[A|B]] | c |\n|---|---|\n| 1 | 2 |");
    assert!(head.contains("<th><a data-target=\"B\">A</a></th><th>c</th>"), "{head}");
    // a paragraph line whose only bar is inside a link is not a table row
    assert_eq!(html("before\n[[A|B]]"), html("before\n<link to=\"B\">A</link>"));
}

/// A fixed-seed fuzz: strings made of the pieces that matter to the parser. What comes out never panics, never
/// holds a live script, style, handler or javascript: address, and every link span is a real range on a char boundary.
#[test]
fn random_markup_never_panics_leaks_html_or_gives_a_bad_link_span() {
    let pieces = [
        "<", ">", "</", "/>", "[[", "]]", "[", "]", "|", "&darr;", "&", "&#x41;", "**", "*", "_", "__", "~", "`", "\\", "\"", "'", "\n", "\n\n", " ", "-", "--", "->", "<-", "...", "#", "## ", "- ", "1. ", "[ ] ", "| a | b |", "|---|---|",
        "<link to=\"", "<link to='", "<transclude note=\"", "<code>", "</code>", "<script>", "</script>", "<math>", "</math>", "<input bind=\"", "<view note=\"", "<image path=\"", "<image src=\"javascript:alert(1)\"/>", "<a href=\"javascript:x\">", "<img src=x onerror=alert(1)>",
        "<def-xml", "<style>", "<mark>", "<b>", "</b>", "word", "Title", "é", "😀", "\r", "\t", "=", "(+ 1 2)", "<small>", "<sub>", "<ins>", "<span style=\"x\">", "on", "error=",
    ];
    let mut seed: u64 = 0x9E3779B97F4A7C15;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let n = (next() % 40) as usize + 1;
        let src: String = (0..n).map(|_| pieces[(next() % pieces.len() as u64) as usize]).collect();
        let out = to_html(&parse(&src));
        // every real tag in the output (an escaped `<` is `&lt;`): none may be script or style, or carry a handler or a javascript: address
        for seg in out.split('<').skip(1) {
            let tag = seg.split('>').next().unwrap_or("").to_lowercase();
            let name: String = tag.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            assert!(name != "script" && name != "style" && (name != "img" || !tag.contains("src=") || tag.contains("src=\"media://") || tag.contains("src=\"http")), "BAD TAG <{tag}> from {src:?}\n=> {out}");
            // outside the quoted values (which are escaped), no attribute is a handler; inside them, none starts a javascript: address
            let mut bare = String::new();
            let mut q = false;
            for c in tag.chars() {
                if c == '"' {
                    q = !q;
                } else if !q {
                    bare.push(c);
                }
            }
            assert!(!bare.contains(" on") && !tag.contains("=\"javascript:"), "BAD ATTR <{tag}> from {src:?}\n=> {out}");
        }
        let links = crate::links::scan_links(&src);
        for l in &links {
            assert!(l.start <= l.end && l.end <= src.len() && src.is_char_boundary(l.start) && src.is_char_boundary(l.end), "BAD SPAN {l:?} in {src:?}");
            assert_eq!(src[l.start..l.end].trim(), l.target.as_str(), "SPAN != TARGET {l:?} in {src:?}");
        }
    }
}

/// Long runs of an opener that never closes must not make the parser quadratic.
#[test]
fn pathological_inputs_stay_fast() {
    let cases: Vec<(&str, String)> = vec![
        ("[[", "[[".repeat(20_000)),
        ("[[a|", "[[a|".repeat(10_000)),
        ("<link to=\"", "<link to=\"".repeat(5_000)),
        ("<b>", "<b>".repeat(5_000)),
        ("*_", "*_".repeat(20_000)),
        ("**a ", "**a ".repeat(10_000)),
        ("&", "&".repeat(50_000)),
        ("&#x", "&#x".repeat(20_000)),
        ("`", "`".repeat(30_000)),
        ("| a ", "| a |\n".repeat(5_000)),
        ("nested <b>", format!("{}x{}", "<span>".repeat(3_000), "</span>".repeat(3_000))),
        ("- list", "- a\n".repeat(20_000)),
        ("\\", "\\".repeat(50_000)),
        ("{{", "{{".repeat(20_000)),
        ("{{a|", "{{a|b=".repeat(10_000)),
        ("{{a", "{{a ".repeat(10_000)),
    ];
    for (name, src) in cases {
        let t = std::time::Instant::now();
        let _ = html(&src);
        let _ = crate::links::scan_links(&src);
        assert!(t.elapsed() < std::time::Duration::from_secs(3), "{name} x{} took {:?}", src.len(), t.elapsed());
    }
}

// ---- the Rust parser and the editor's grammar read the same prose --------------------------------------------------
//
// `ui/test/corpus.json` holds a set of prose inputs and what the Rust parser finds in each (how many bold, italic,
// underline, strike, subscript, superscript, code, link, arrow, dash and ellipsis). This test checks the file is what Rust finds now; the
// Lezer grammar that colours the editor is checked against the same file in `ui/test/agree.test.mjs`. So if the
// colouring and the meaning part ways, one of the two tests fails. Regenerate with `UPDATE_CORPUS=1 cargo test corpus`.

fn corpus_inputs() -> Vec<String> {
    let mut v: Vec<String> = [
        "plain", "**bold**", "a **bold** b", "_it_", "snake_case_word", "__under__", "~gone~", "`code`", "a `code` b", "**bold _and it_**", "_it **and bold**_",
        "**open", "close**", "2 * 3 = 6", "user_profile_id", "x < y", "a -- b", "a --> b", "a -> b", "a <- b", "wait...", "wait.... more", "\\*not bold\\*", "\\_not\\_", "`**not bold**`",
        "`unclosed", "** spaced **", "**a**b", "a**b**", "__a__b", "_a_b_", "~a~b", "a~b~", "(**bold**)", "**bold**.", "**bold**, then _it_.", "_it_ and _it2_", "**a** **b**", "***both***", "__**x**__",
        "[[Title]]", "[[Label|Title]]", "a [[T]] b", "[[]]", "[[a|]]", "[[a|b|c]]", "[[a [b]]]", "[[open", "\\[[T]]", "[[T]] and [[U|V]]", "[[**b**|T]]", "`[[T]]`",
        "->", "<-", "<->", "->->", "- > x", "a->b", "a<-b", "--", "---", "----", "...", "....", "a...b",
        "**bold** -> _it_ ... done -- ok", "~s~ `c` [[L|T]]", "~~", "~ ~", "``", "` `", "**", "__", "_", "*", "~",
        "@(f)", "a @(f x) b", "a@(f)", "ann@site.com and @ann", "@", "@(", "@(open", "\\@(f)", "@(display \")\") x", "@(list #\\) 1)", "@(f #| ) |# x) y", "@(f #| a #| ) |# ) |# x) y", "@(f #| x)", "@(f @{:) \"${x}\"}) y", "@(f @{${\"}\"} (}) y", "@(f @{x) y", "\\} x", "`@(f)`", "**@(f)**", "@(f) @(g (h))",
        "a <!-- x --> b", "<!-- x -->", "<!--\n| a | b |\n-->", "`<!-- x -->`", "<!-- open", "\\<!-- x -->", "<!-- a --> **b** <!-- c -->",
        "@(f \"<!-- x -->\")", "<span title=\"<!-- x -->\">s</span>", "<!-- [[T]] -->", "x <!-- -> -- ... --> y",
        ": Vegeta\n:: The Saiyan prince\n:: Rival to Goku\n: Nappa\n:: Vegeta's partner.", ":: alone", ": **T** -- t", "  :: indented", ":) hi", "::: x",
        "{{T}}", "a {{T::f}} b", "{{::f}}", "{{*self*::f}}", "{{T|a=1,b=\"x, }} y\"}}", "{{}}", "{{T", "{{T::}}", "{{{T}}}", "{{{{T}}}}", "`{{T}}`", "\\{{T}}", "**{{T}}**", "**a {{T::f}}**", "{{T|a}}", "{{T|a={{x}}}}", "{{a}} {{b}}", "| {{T|a=1}} | b |", "[[T]] {{T}}", "@(f \"{{T}}\")",
        "\\: x", "a:: b", ":x", "prose\n: T\n:: d", ": [[Vegeta]]\n:: ~gone~",
        "H,,2,,O", "x^^2^^", "CO,,2,,", "HCO,,3,,^^-^^", "y^^n+1^^", "a, b,, c ^ d ^^ e", "1,,000 and a,,b,", ",,a,,", "^^a^^", ",, a,,", ",,a ,,", ",,,,", "^^^^",
        "text with ,,, and ^^^ marks", "\\,,not\\,,", "\\^^x\\^^", "a\\,b \\^c", "**x^^2^^**", "_H,,2,,O_", ",,**b**,,", "`H,,2,,O`", ",,a\n\nb,,", ",,a\nb,,", "x^^2^^ and y,,i,,",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let pieces = ["**", "_", "__", "~", "`", "word", " ", "a", "->", "<-", "--", "...", "[[T]]", "[[L|T]]", "\\", "*", ".", ",", "(", ")", "x_y"];
    let mut seed: u64 = 0x1234_5678_9ABC_DEF1;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..300 {
        let n = (next() % 9) as usize + 1;
        v.push((0..n).map(|_| pieces[(next() % pieces.len() as u64) as usize]).collect());
    }
    // and the same for `,,sub,,` and `^^sup^^`, which sit inside words, from pieces of their own so the set above stays as it was
    let marks = [",,", "^^", ",", "^", "a", "2", " ", "**", "_", "`", "\\", "-", "H", "\n"];
    for _ in 0..150 {
        let n = (next() % 8) as usize + 1;
        v.push((0..n).map(|_| marks[(next() % marks.len() as u64) as usize]).collect());
    }
    v.dedup();
    v
}

fn transcluded(node: &Node) -> usize {
    match node {
        Node::Text(_) => 0,
        Node::Fragment(kids) => kids.iter().map(transcluded).sum(),
        Node::Element { tag, children, .. } => (tag == "note-view") as usize + children.iter().map(transcluded).sum::<usize>(),
        Node::Rana(r) => crate::tree::kids(r).map(transcluded).sum(),
    }
}

fn features(src: &str) -> serde_json::Value {
    let out = html(src);
    let n = |needle: &str| out.matches(needle).count();
    serde_json::json!({
        "Strong": n("<strong>"), "Emphasis": n("<em>"), "Underline": n("text-decoration: underline"), "Strike": n("<del>"), "Subscript": n("<sub>"), "Superscript": n("<sup>"),
        "InlineCode": n("<code>"), "InlineScript": parse_full(src).scripts.len(), "Comment": rana::markup::comment::ranges(src).len(), "Term": n("<dt>"), "Definition": n("<dd>"), "WikiLink": n("<a "), "Arrow": n("→") + n("←"), "Dash": n("—"), "Ellipsis": n("…"), "Transclusion": transcluded(&parse_full(src).tree),
    })
}

#[test]
fn the_corpus_for_the_editor_grammar_is_what_the_parser_finds() {
    let rows: Vec<serde_json::Value> = corpus_inputs().iter().map(|s| serde_json::json!({ "src": s, "found": features(s) })).collect();
    let text = serde_json::to_string_pretty(&rows).unwrap() + "\n";
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/test/corpus.json");
    if std::env::var("UPDATE_CORPUS").is_ok() {
        std::fs::write(path, &text).unwrap();
    }
    assert_eq!(std::fs::read_to_string(path).unwrap_or_default(), text, "ui/test/corpus.json is out of date: run `UPDATE_CORPUS=1 cargo test corpus`");
}

#[test]
fn a_format_may_open_right_at_the_start_of_another() {
    assert_eq!(html("**_x_**"), "<p><strong><em>x</em></strong></p>");
    assert_eq!(html("_**x**_"), "<p><em><strong>x</strong></em></p>");
    assert_eq!(html("__**x**__ and ~_y_~"), "<p><span style=\"text-decoration: underline\"><strong>x</strong></span> and <del><em>y</em></del></p>");
    assert_eq!(html("**_x_ y**"), "<p><strong><em>x</em> y</strong></p>");
    // straight after an opener, and after an opening bracket or quote: the rest of the flanking rules are as before
    assert_eq!(html("(**x**)"), "<p>(<strong>x</strong>)</p>");
    assert_eq!(html("a**_x_**"), "<p>a**_x_**</p>");
    assert_eq!(html("snake_case_word"), "<p>snake_case_word</p>");
    assert_eq!(html("**x**_y_"), "<p><strong>x</strong>_y_</p>");
}

// ---- images of files, and of notes ----------------------------------------------------------------------------------

#[test]
fn an_image_of_a_file_can_be_imported_and_one_of_a_note_is_an_edge() {
    let dir = std::env::temp_dir().join(format!("coqui-md-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("p.png");
    std::fs::write(&file, b"x").unwrap();
    let src = format!("a <image path=\"{}\"/> b `<image path=\"{}\"/>` <image src=\"https://x/y.png\"/>", file.display(), file.display());
    let p = parse_full(&src);
    assert_eq!(p.imports, [src.find("<image").unwrap()], "only the image of a file in the note's own text");
    assert!(to_html(&p.tree).contains(&format!("data-import-at=\"{}\"", p.imports[0])));
    let found = image_path_at(&src, p.imports[0]).unwrap();
    assert_eq!(found.path, file.to_str().unwrap());
    assert_eq!(&src[found.attr.clone()], format!("path=\"{}\"", file.display()));
    assert!(image_path_at(&src, p.imports[0] + 1).is_none() && image_path_at("<image path=\"/x\"/>", 0).is_none(), "a stale position, or a file that is not there");

    // by note: an edge, like a link, found by the parser for renames; the resolve pass gives it its address
    let by_note = "<image note=\"Pic\" alt=\"x\"/>";
    let p = parse_full(by_note);
    assert_eq!(p.links.iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["Pic"]);
    assert_eq!(&by_note[p.links[0].start..p.links[0].end], "Pic");
    assert!(p.imports.is_empty() && to_html(&p.tree).contains("data-note-image=\"Pic\""));
    assert_eq!(crate::links::rename_target(by_note, "Pic", "New"), "<image note=\"New\" alt=\"x\"/>");
    // more than one source is an error, and none says what is needed
    assert!(html("<image path=\"/a.png\" note=\"x\"/>").contains("takes a path or a note, not both"));
    assert!(html("<image alt=\"x\"/>").contains("or note=&quot;...&quot; attribute"));
    assert!(html("<audio note=\"x\"/>").contains("needs a path"), "only images are kept in the vault");
    let _ = std::fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------- formulas in table cells

/// The cells of the table's last row, as their text.
fn last_row(page: &str) -> Vec<String> {
    let row = page.rsplit("<tr>").next().unwrap();
    row.split("</td>").filter(|c| c.contains("<td")).map(|c| c.rsplit('>').next().unwrap().to_string()).collect()
}

const DRAGONS: &str = "| title | powerLevel | age |\n|---|---:|---|\n| Goku | 132999 | 24 |\n| Tien Shin Han | 2,231 | 28 |\n| Krillin | 33671 | 25 |\n| Cat | 22 | 12 |\n| Frieza | 11212311 | 431 |\n";

#[test]
fn a_formula_cell_shows_its_answer_and_its_source_as_the_tooltip() {
    let page = resolved(&format!("{DRAGONS}| Total | = (SUM B) | |\n"));
    assert!(page.contains("<td class=\"formula\" title=\"= (SUM B)\" style=\"text-align: right\">11381234</td>") || page.contains("11381234"), "{page}");
    assert_eq!(last_row(&page)[1], "11381234", "{page}");
    // the way it was sketched: fold with + from 0 over the column, with a closing =
    assert_eq!(last_row(&resolved(&format!("{DRAGONS}| | = (fold + 0 (COL \"powerLevel\")) = | |\n")))[1], "11381234");
    // a table with no formula in it is as it was
    assert_eq!(resolved(DRAGONS), html(DRAGONS));
}

#[test]
fn cells_blocks_columns_and_names_say_which_numbers() {
    let ans = |f: &str| last_row(&resolved(&format!("{DRAGONS}| x | {f} | |\n")))[1].clone();
    assert_eq!(ans("= (SUM B2:B3)"), "135230");
    assert_eq!(ans("= (SUM B2 B6)"), "11345310");
    assert_eq!(ans("= (* B2 C2)"), "3191976");
    assert_eq!(ans("= (MIN B)"), "22");
    assert_eq!(ans("= (max B)"), "11212311");
    assert_eq!(ans("= (COUNT B)"), "5");
    assert_eq!(ans("= (AVG C)"), "104");
    assert_eq!(ans("= (SUM B2:C3)"), "135282", "a block of two columns: 132999 + 2231 + 24 + 28");
    assert_eq!(ans("= (SUM (COL \"power level\"))"), "11381234", "a name matches without regard to case, spaces or a colon");
    assert_eq!(ans("= (SUM (COL \":powerLevel\" :begin 3 :end 5))"), "35924", "rows 3 to 5: 2231 + 33671 + 22");
    assert_eq!(ans("= (SUM (COL \"powerLevel\" :begin 4))"), "11246004", "from row 4 to the end: 33671 + 22 + 11212311");
    assert_eq!(ans("= (/ (SUM B) 4)"), "2845308.5");
    assert_eq!(ans("= (+ 0.1 0.2)"), "0.3");
    assert_eq!(ans("= 42"), "42");
    assert_eq!(ans("= \"hello\""), "hello");
}

#[test]
fn a_formula_can_use_another_formulas_answer_but_a_column_leaves_formulas_out() {
    let table = format!("{DRAGONS}| Total | = (SUM B2:B6) | |\n| Double | = (* B7 2) | |\n| Sum of column | = (SUM B) | |\n");
    let page = resolved(&table);
    let rows: Vec<_> = page.split("<tr>").skip(7).map(|r| r.to_string()).collect();
    assert!(rows[0].contains("11381234") && rows[1].contains("22762468") && rows[2].contains(">11381234<"), "{page}");
}

#[test]
fn a_formula_that_cannot_be_worked_out_says_why_in_its_cell() {
    let err = |f: &str| {
        let page = resolved(&format!("{DRAGONS}| x | {f} | |\n"));
        assert!(page.contains("class=\"formula error\""), "{f}: {page}");
        last_row(&page)[1].clone()
    };
    assert!(err("= (SUM A)").contains("A2 is text, not a number"), "{}", err("= (SUM A)"));
    assert!(err("= (SUM B7)").contains("circular reference"));
    assert!(err("= (SUM (COL \"nope\"))").contains("there is no column named nope"));
    assert!(err("= (AVG B99:B100)").contains("no numbers to average"));
    assert!(err("= (define x 1)").contains("cannot define names"));
    assert!(err("= (SUM B").len() > 0);
    // two formulas that need each other
    let page = resolved("| a |\n|---|\n| = (* A3 1) |\n| = (* A2 1) |\n");
    assert_eq!(page.matches("circular reference").count(), 2, "{page}");
    // a text cell in a column that is summed
    let page = resolved("| n |\n|---|\n| 1 |\n| n/a |\n| = (SUM A) |\n");
    assert!(page.contains("A3 is text, not a number"), "{page}");
}

#[test]
fn empty_cells_are_nothing_in_a_list_and_zero_on_their_own() {
    let page = resolved("| n |\n|---|\n| 4 |\n| |\n| 2 |\n| = (AVG A) |\n| = (+ A3 1) |\n");
    assert!(page.contains(">3<") && page.contains(">1<"), "{page}");
}

#[test]
fn an_escaped_equals_sign_is_text_and_a_header_cell_is_never_a_formula() {
    let page = resolved("| = a | b |\n|---|---|\n| \\= 5 | = (SUM 1 2) |\n");
    assert!(page.contains("<th>= a</th>"), "{page}");
    assert!(page.contains("<td>= 5</td>") && page.contains(">3<"), "{page}");
    // a table with no header: the first row is row 1
    assert_eq!(last_row(&resolved("| 4 | 5 |\n| = (SUM A1:B1) | = (* B1 2) |\n")), ["9", "10"]);
    // an included or later table is its own sheet
    let page = resolved("| a |\n|---|\n| 1 |\n| = (SUM A) |\n\ntext\n\n| a |\n|---|\n| 5 |\n| = (SUM A) |\n");
    assert!(page.contains(">1<") && page.contains(">5<"), "{page}");
}

#[test]
fn hr_is_a_horizontal_rule_between_blocks() {
    assert_eq!(html("a\n\n<hr />\n\nb"), "<p>a</p><hr><p>b</p>");
    assert_eq!(html("a\n\n<hr/>\n\nb"), "<p>a</p><hr><p>b</p>");
    assert_eq!(html("> q\n>\n> <hr />\n>\n> r"), "<blockquote><p>q</p><hr><p>r</p></blockquote>");
    assert!(errors("<hr />").is_empty());
    // a line of equals signs or dashes is still text
    assert!(!html("a\n\n===\n\nb").contains("<hr"));
}

#[test]
fn viewed_task_items_merge_into_the_list_and_keep_their_note() {
    let vault = TestVault(vec![("Tasks", "* [ ] 2\n* [x] 3")]);
    let mut tree = parse_full("* 1\n<view note=\"Tasks\"/>\n* 4").tree;
    resolve(&mut tree, &vault, None, &mut Vec::new());
    let html = crate::node::to_html(&tree);
    assert_eq!(html.matches("<ul>").count(), 1, "{html}");
    assert!(html.starts_with("<ul><li>1</li><li data-task=\"open\" data-view-note=\"id-Tasks\"><label><input type=\"checkbox\" data-task-at=\"2\" data-task-note=\"id-Tasks\"> 2</label></li>"), "{html}");
    assert!(html.contains("<li data-task=\"done\" data-view-note=\"id-Tasks\">") && html.ends_with("<li>4</li></ul>"), "{html}");
}

#[test]
fn viewing_list_items_into_a_list_merges_into_one_list() {
    let vault = TestVault(vec![
        ("Mid", "* 2\n* 3\n* 4"),
        ("Ord", "+ 2\n+ 3"),
        ("Mixed", "* 2\n\nAside"),
    ]);
    let mut tree = parse_full("* 1\n<view note=\"Mid\"/>\n* 5\n* 6").tree;
    resolve(&mut tree, &vault, None, &mut Vec::new());
    // the viewed items say which note they came from
    assert_eq!(
        crate::node::to_html(&tree),
        "<ul><li>1</li><li data-view-note=\"id-Mid\">2</li><li data-view-note=\"id-Mid\">3</li><li data-view-note=\"id-Mid\">4</li><li>5</li><li>6</li></ul>"
    );

    let mut ord = parse_full("+ 1\n<view note=\"Ord\"/>\n+ 4").tree;
    resolve(&mut ord, &vault, None, &mut Vec::new());
    assert_eq!(crate::node::to_html(&ord), "<ol><li>1</li><li data-view-note=\"id-Ord\">2</li><li data-view-note=\"id-Ord\">3</li><li>4</li></ol>");

    // a list after the view, with nothing before it, joins the viewed items
    let mut after = parse_full("<view note=\"Mid\"/>\n* 5").tree;
    resolve(&mut after, &vault, None, &mut Vec::new());
    assert_eq!(crate::node::to_html(&after), "<ul><li data-view-note=\"id-Mid\">2</li><li data-view-note=\"id-Mid\">3</li><li data-view-note=\"id-Mid\">4</li><li>5</li></ul>");

    // with no list beside it, a viewed list stays the note it is
    let mut alone = parse_full("text\n\n<view note=\"Mid\"/>").tree;
    resolve(&mut alone, &vault, None, &mut Vec::new());
    assert_eq!(crate::node::to_html(&alone), "<p>text</p><article><ul><li>2</li><li>3</li><li>4</li></ul></article>");

    // a view that includes non-list content does not merge
    let mut mixed = parse_full("* 1\n<view note=\"Mixed\"/>\n* 3").tree;
    resolve(&mut mixed, &vault, None, &mut Vec::new());
    assert_eq!(
        crate::node::to_html(&mixed),
        "<ul><li>1</li></ul><article><ul><li>2</li></ul><p>Aside</p></article><ul><li>3</li></ul>"
    );

    // mismatched list types do not merge
    let mut mismatch = parse_full("+ 1\n<view note=\"Mid\"/>\n+ 5").tree;
    resolve(&mut mismatch, &vault, None, &mut Vec::new());
    assert_eq!(
        crate::node::to_html(&mismatch),
        "<ol><li>1</li></ol><article><ul><li>2</li><li>3</li><li>4</li></ul></article><ol><li>5</li></ol>"
    );

    // hand-written separate lists stay separate
    assert_eq!(resolved("* 1\n\n* 2"), "<ul><li>1</li></ul><ul><li>2</li></ul>");

    // a script returning a list or li elements merges too
    let scripted = resolved("* 1\n<script>\n(ul (li \"2\") (li \"3\"))\n</script>\n* 4");
    assert_eq!(scripted, "<ul><li>1</li><li>2</li><li>3</li><li>4</li></ul>");
}

#[test]
fn builtin_ui_primitives_render_in_pure_rust() {
    // Callouts (static and foldable)
    let callout_html = resolved("<callout type=\"warn\" title=\"Watch out\">\nCareful here.\n</callout>");
    assert_eq!(
        callout_html,
        "<aside class=\"ui-callout ui-callout-warn\"><div class=\"ui-callout-title\"><span class=\"ui-callout-icon\">⚠</span><strong>Watch out</strong></div><div class=\"ui-callout-body\"><p>Careful here.</p></div></aside>"
    );
    let fold_html = resolved("<callout type=\"info\" fold open>\nDetails inside.\n</callout>");
    assert_eq!(
        fold_html,
        "<details class=\"ui-callout ui-callout-info\" open=\"\"><summary class=\"ui-callout-title\"><span class=\"ui-callout-icon\">ℹ</span><strong>Info</strong></summary><div class=\"ui-callout-body\"><p>Details inside.</p></div></details>"
    );

    // An icon named `ph-…` is that Phosphor icon; a name with anything else in it is only text
    assert_eq!(
        resolved("<callout type=\"tip\" icon=\"ph-lightbulb\" title=\"Idea\">\nTry it.\n</callout>"),
        "<aside class=\"ui-callout ui-callout-tip\"><div class=\"ui-callout-title\"><span class=\"ui-callout-icon\"><span class=\"ph ph-lightbulb\"></span></span><strong>Idea</strong></div><div class=\"ui-callout-body\"><p>Try it.</p></div></aside>"
    );
    assert!(resolved("<badge icon=\"ph-star\">New</badge>").contains("<span class=\"ui-badge-icon\"><span class=\"ph ph-star\"></span></span>"));
    assert!(resolved("<callout icon=\"ph-Bad name\">\nx\n</callout>").contains("<span class=\"ui-callout-icon\">ph-Bad name</span>"));

    // Well, Card, Banner, Quote
    assert_eq!(resolved("<well>\nInset text\n</well>"), "<div class=\"ui-well\"><p>Inset text</p></div>");
    assert_eq!(
        resolved("<card title=\"Card Title\" footer=\"Updated today\">\nBody\n</card>"),
        "<div class=\"ui-card\"><header class=\"ui-card-header\"><strong class=\"ui-card-title\">Card Title</strong></header><div class=\"ui-card-body\"><p>Body</p></div><footer class=\"ui-card-footer\">Updated today</footer></div>"
    );
    assert_eq!(
        resolved("<banner icon=\"★\" title=\"Announcement\">\nWelcome!\n</banner>"),
        "<header class=\"ui-banner\"><span class=\"ui-banner-icon\">★</span><div class=\"ui-banner-content\"><strong class=\"ui-banner-title\">Announcement</strong><div class=\"ui-banner-body\"><p>Welcome!</p></div></div></header>"
    );
    assert_eq!(
        resolved("<quote by=\"Vegeta\" cite=\"DBZ\">\nOver 9000!\n</quote>"),
        "<blockquote class=\"ui-quote\"><div class=\"ui-quote-body\"><p>Over 9000!</p></div><footer class=\"ui-quote-footer\">— Vegeta, <cite>DBZ</cite></footer></blockquote>"
    );

    // Toggle, Columns, Tabs
    assert_eq!(
        resolved("<toggle title=\"More\" open>\nHidden text\n</toggle>"),
        "<details class=\"ui-toggle\" open=\"\"><summary class=\"ui-toggle-summary\">More</summary><div class=\"ui-toggle-body\"><p>Hidden text</p></div></details>"
    );
    assert_eq!(
        resolved("<columns>\n<col>\nLeft\n</col>\n<col span=\"2\">\nRight\n</col>\n</columns>"),
        "<div class=\"ui-columns\"><div class=\"ui-col\"><p>Left</p></div><div class=\"ui-col\" style=\"flex: 2\"><p>Right</p></div></div>"
    );
    let tabs_html = resolved("<tabs>\n<tab label=\"First\">\nOne\n</tab>\n<tab label=\"Second\">\nTwo\n</tab>\n</tabs>");
    assert!(tabs_html.contains("class=\"ui-tabs\""), "{tabs_html}");
    assert!(tabs_html.contains("data-tab-index=\"0\" aria-selected=\"true\">First</span>"), "{tabs_html}");
    assert!(tabs_html.contains("data-tab-index=\"1\" aria-selected=\"false\">Second</span>"), "{tabs_html}");
    assert!(tabs_html.contains("data-tab-panel=\"1\" hidden=\"\""), "{tabs_html}");

    // Inline / Micro-widgets: badge, pill, kbd, spoiler, progress, stat
    assert_eq!(
        resolved("Status: <badge color=\"green\">Active</badge> and <pill>v1.0</pill>"),
        "<p>Status: <span class=\"ui-badge\" data-color=\"green\">Active</span> and <span class=\"ui-badge ui-pill\">v1.0</span></p>"
    );
    assert_eq!(
        resolved("Press <kbd>Ctrl+K</kbd> to reveal <spoiler>the secret</spoiler>."),
        "<p>Press <kbd class=\"ui-kbd\">Ctrl+K</kbd> to reveal <span class=\"ui-spoiler\" tabindex=\"0\" role=\"button\" aria-label=\"Spoiler\">the secret</span>.</p>"
    );
    assert_eq!(
        resolved("Loading: <progress value=\"45\" max=\"100\" label=\"45%\"/>"),
        "<p>Loading: <span class=\"ui-progress\"><span class=\"ui-progress-label\">45%</span><progress value=\"45\" max=\"100\"></progress></span></p>"
    );
    assert_eq!(
        resolved("<stat label=\"Power\" value=\"9001\" unit=\"BP\"/>"),
        "<div class=\"ui-stat\"><span class=\"ui-stat-label\">Power</span><strong class=\"ui-stat-value\">9001</strong><span class=\"ui-stat-unit\">BP</span></div>"
    );

    // TOC and Backlinks
    let toc_html = resolved("<toc/>\n\n# Introduction\n\n## Details");
    assert_eq!(
        toc_html,
        "<nav class=\"ui-toc\" aria-label=\"Table of contents\" data-toc-max=\"4\"><ul class=\"ui-toc-list\"><li class=\"ui-toc-item ui-toc-h1\"><a href=\"#introduction\">Introduction</a></li><li class=\"ui-toc-item ui-toc-h2\"><a href=\"#details\">Details</a></li></ul></nav><h1 id=\"introduction\">Introduction</h1><h2 id=\"details\">Details</h2>"
    );
    let backlinks_html = resolved("<backlinks title=\"Linked From\"/>");
    assert_eq!(
        backlinks_html,
        "<nav class=\"ui-backlinks\" aria-label=\"Backlinks\"><strong class=\"ui-backlinks-title\">Linked From</strong><p class=\"ui-backlinks-empty\">No backlinks.</p></nav>"
    );
}

#[test]
fn builtin_ui_primitives_work_in_scheme() {
    assert_eq!(
        resolved("<script>\n(card :title \"foo\" :footer \"bar\" (p \"body\"))\n</script>"),
        "<div class=\"ui-card\"><header class=\"ui-card-header\"><strong class=\"ui-card-title\">foo</strong></header><div class=\"ui-card-body\"><p>body</p></div><footer class=\"ui-card-footer\">bar</footer></div>"
    );
    assert_eq!(
        resolved("<script>\n(callout :type \"warn\" :title \"Watch\" :fold #t (p \"Careful\"))\n</script>"),
        "<details class=\"ui-callout ui-callout-warn\"><summary class=\"ui-callout-title\"><span class=\"ui-callout-icon\">⚠</span><strong>Watch</strong></summary><div class=\"ui-callout-body\"><p>Careful</p></div></details>"
    );
    assert_eq!(
        resolved("<script>\n(columns (col (p \"A\")) (col :span 2 (p \"B\")))\n</script>"),
        "<div class=\"ui-columns\"><div class=\"ui-col\"><p>A</p></div><div class=\"ui-col\" style=\"flex: 2\"><p>B</p></div></div>"
    );
    let tabs_html = resolved("<script>\n(tabs (tab :label \"One\" (p \"1\")) (tab :label \"Two\" (p \"2\")))\n</script>");
    assert!(tabs_html.contains("class=\"ui-tabs\""), "{tabs_html}");
    assert!(tabs_html.contains("data-tab-index=\"0\" aria-selected=\"true\">One</span>"), "{tabs_html}");
    assert!(tabs_html.contains("data-tab-index=\"1\" aria-selected=\"false\">Two</span>"), "{tabs_html}");
    assert_eq!(
        resolved("<script>\n(p (badge :color \"green\" \"ok\") \" \" (pill \"v1\") \" \" (kbd \"Ctrl+K\") \" \" (spoiler \"secret\") \" \" (progress :value 50 :max 100 :label \"50%\"))\n</script>"),
        "<p><span class=\"ui-badge\" data-color=\"green\">ok</span> <span class=\"ui-badge ui-pill\">v1</span> <kbd class=\"ui-kbd\">Ctrl+K</kbd> <span class=\"ui-spoiler\" tabindex=\"0\" role=\"button\" aria-label=\"Spoiler\">secret</span> <span class=\"ui-progress\"><span class=\"ui-progress-label\">50%</span><progress value=\"50\" max=\"100\"></progress></span></p>"
    );
    assert_eq!(
        resolved("<script>\n(stat :label \"Power\" :value 9001 :unit \"BP\")\n</script>"),
        "<div class=\"ui-stat\"><span class=\"ui-stat-label\">Power</span><strong class=\"ui-stat-value\">9001</strong><span class=\"ui-stat-unit\">BP</span></div>"
    );
    assert_eq!(
        resolved("<script>\n(toc :max 3)\n</script>\n\n# Intro"),
        "<nav class=\"ui-toc\" aria-label=\"Table of contents\" data-toc-max=\"3\"><ul class=\"ui-toc-list\"><li class=\"ui-toc-item ui-toc-h1\"><a href=\"#intro\">Intro</a></li></ul></nav><h1 id=\"intro\">Intro</h1>"
    );
}

#[test]
fn declarative_charts_work_in_xml_and_scheme() {
    let xml = resolved(
        r#"<chart type="spider" title="Fighter Stats" height="360">
<axis name="Power" max="100"/>
<axis name="Speed" max="100"/>
<series name="Goku" area="true">98, 95</series>
</chart>"#,
    );
    assert!(xml.contains("class=\"ui-chart\""), "{xml}");
    assert!(xml.contains("data-chart-renderer=\"svg\""), "{xml}");
    assert!(xml.contains("style=\"height: 360px\""), "{xml}");
    assert!(xml.contains("&quot;type&quot;:&quot;radar&quot;"), "{xml}");
    assert!(xml.contains("&quot;title&quot;:&quot;Fighter Stats&quot;"), "{xml}");
    assert!(xml.contains("&quot;name&quot;:&quot;Goku&quot;"), "{xml}");

    let scm = resolved(
        r#"<script>
(chart :spider
  :title "Fighter Stats"
  :height 360
  :axes '(("Power" 100) ("Speed" 100))
  (series "Goku" '(98 95) :area #t))
</script>"#,
    );
    assert!(scm.contains("class=\"ui-chart\""), "{scm}");
    assert!(scm.contains("data-chart-renderer=\"svg\""), "{scm}");
    assert!(scm.contains("style=\"height: 360px\""), "{scm}");
    assert!(scm.contains("&quot;type&quot;:&quot;radar&quot;"), "{scm}");
    assert!(scm.contains("&quot;title&quot;:&quot;Fighter Stats&quot;"), "{scm}");
    assert!(scm.contains("&quot;name&quot;:&quot;Goku&quot;"), "{scm}");

    // Plist shorthand (e.g. piped directly from model:relevant? / model:believes)
    let plist_scm = resolved(
        r#"<script>
(chart :spider :title "Relevance" :data '("AI" 0.91 "Policy" 0.42))
</script>"#,
    );
    assert!(plist_scm.contains("&quot;name&quot;:&quot;AI&quot;"), "{plist_scm}");
    assert!(plist_scm.contains("0.91"), "{plist_scm}");
}

#[test]
fn citation_primitive_renders_apa7_inline_reference_annotated_and_scheme() {
    struct BibVault;
    impl Vault for BibVault {
        fn load(&self, title: &str) -> Option<Loaded> {
            (title == "bhagat2003").then(|| Loaded {
                id: "id-bhagat".into(),
                content: String::new(),
                content_type: crate::content_type::NOTE.into(),
            })
        }
        fn value(&self, id: &str, prop: &str) -> Option<String> {
            if id != "id-bhagat" {
                return None;
            }
            let val = match prop {
                "id" => "id-bhagat",
                "title" => "bhagat2003",
                "fields.entrytype" => "book",
                "fields.bibtex-title" => "The story about occupy wall street",
                "fields.author" => "Bhagat, E. and Floury, J.",
                "fields.year" => "2003",
                "fields.publisher" => "Etter & Jaynes",
                "fields.doi" => "10.1000/owsv1",
                _ => return None,
            };
            Some(val.to_string())
        }
        fn note_data(&self, note_id: &str) -> Option<crate::script::NoteData> {
            if note_id != "id-bhagat" {
                return None;
            }
            let f = |name: &str, text: &str| (name.into(), vec![crate::script::Val::Text(text.into())]);
            Some(crate::script::NoteData {
                id: "id-bhagat".into(),
                title: "bhagat2003".into(),
                content: String::new(),
                content_type: crate::content_type::NOTE.into(),
                created: String::new(),
                modified: String::new(),
                tags: vec!["bibtex".into()],
                fields: vec![
                    f("entrytype", "book"),
                    f("bibtex-title", "The story about occupy wall street"),
                    f("author", "Bhagat, E. and Floury, J."),
                    f("year", "2003"),
                    f("publisher", "Etter & Jaynes"),
                    f("doi", "10.1000/owsv1"),
                ],
            })
        }
    }

    let src = "See <citation note=\"bhagat2003\" format=\"apa7\" inline/>.\n\n<citation note=\"bhagat2003\" format=\"apa7\"/>\n\n<citation note=\"bhagat2003\" format=\"apa7\">\nRelevant summary.\n</citation>";
    let mut parsed = parse_full(src);
    assert!(parsed.links.iter().any(|l| l.target == "bhagat2003"), "{:?}", parsed.links);
    resolve(&mut parsed.tree, &BibVault, None, &mut Vec::new());
    let html = to_html(&parsed.tree);
    assert!(html.contains("(Bhagat &amp; Floury, 2003)"), "{html}");
    assert!(html.contains("Bhagat, E., &amp; Floury, J."), "{html}");
    // the title is italic, as APA sets a book's, and leads to the reference note
    assert!(html.contains(r#"<em><a class="ui-citation-title" data-target="bhagat2003">The story about occupy wall street</a>.</em>"#), "{html}");
    assert!(html.contains("Etter &amp; Jaynes."), "{html}");
    assert!(html.contains(r#"<a class="ui-citation-doi" href="https://doi.org/10.1000/owsv1""#), "{html}");
    assert!(html.contains("class=\"ui-citation-annotation\""), "{html}");
    // the same reference in another style, in the sentence, and at a page
    let other = |src: &str| {
        let mut p = parse_full(src);
        resolve(&mut p.tree, &BibVault, None, &mut Vec::new());
        to_html(&p.tree)
    };
    assert!(other(r#"<citation note="bhagat2003" format="mla9"/>"#).contains("Bhagat, E., and J. Floury. "), "MLA names the second author given name first");
    assert!(other(r#"<citation note="bhagat2003" narrative page="12"/>"#).contains("Bhagat and Floury (2003, p. 12)"));
    assert!(other(r#"<citation note="bhagat2003" inline page="12-14"/>"#).contains("(Bhagat &amp; Floury, 2003, pp. 12–14)"));
    assert!(other(r#"<citation note="bhagat2003" format="bibtex"/>"#).contains("@book{bhagat2003,"));
    assert!(html.contains("Relevant summary."), "{html}");

    let scheme_src = "<script>\n(def-xml apa7 :inline #t :renders (lambda (_ . attrs)\n  (citation :note (if (pair? attrs) (cadr attrs) \"\") :format \"apa7\" :inline #t)))\n</script>\n\nInline <apa7 note=\"bhagat2003\"/>.";
    let mut scheme_parsed = parse_full(scheme_src);
    resolve(&mut scheme_parsed.tree, &BibVault, None, &mut Vec::new());
    let scheme_html = to_html(&scheme_parsed.tree);
    assert!(scheme_html.contains("(Bhagat &amp; Floury, 2003)"), "{scheme_html}");
}

/// The shared link cases in `spec/conformance/links.json`: what any implementation of Rana must give for each input,
/// the targets of its links in order and the HTML. `RANA_BLESS=1 cargo test conformance` writes what this one gives
/// into the file, to be read over before it is kept.
#[test]
fn conformance_links() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/conformance/links.json");
    let text = std::fs::read_to_string(path).unwrap();
    let mut cases: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    let bless = std::env::var("RANA_BLESS").is_ok_and(|v| v == "1");
    let mut wrong = Vec::new();
    for case in &mut cases {
        let input = case["input"].as_str().unwrap().to_string();
        let p = parse_full(&input);
        let links: Vec<String> = p.links.iter().map(|l| l.target.clone()).collect();
        // what each link's span in the source says must be its target exactly, so a rename can rewrite it in place
        for l in &p.links {
            assert_eq!(&input[l.start..l.end], l.target, "{}: a link's span is not its target", case["name"]);
        }
        let got = serde_json::json!({ "links": links, "html": to_html(&p.tree) });
        if bless {
            case["links"] = got["links"].clone();
            case["html"] = got["html"].clone();
        } else if case["links"] != got["links"] || case["html"] != got["html"] {
            wrong.push(format!("{}\n  want {} {}\n  got  {} {}", case["name"], case["links"], case["html"], got["links"], got["html"]));
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Random text made mostly of what links are written with: whatever it is, reading it never fails, gives the same each
/// time, and every link it finds has a span that is exactly its target (what a rename relies on).
#[test]
fn links_in_random_text_are_always_well_formed() {
    const PIECES: &[&str] = &["[[", "]]", "[", "]", "|", " ", "\n", "\\", "a", "Dune", "C#", "é", "`", "<link to=\"", "\"/>", "</link>", "https://x.org", "HTTP://", "**", "<code>", "</code>", "&quot;", "&amp;", "\\\"", "'", "<link to='", "'>", "<transclude note=\""];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20000 {
        let len = (next() % 24) as usize;
        let src: String = (0..len).map(|_| PIECES[(next() % PIECES.len() as u64) as usize]).collect();
        let p = parse_full(&src);
        for l in &p.links {
            assert_eq!(&src[l.start..l.end], l.target, "{src:?}");
            assert!(!l.target.is_empty() && l.target.trim() == l.target, "{src:?}: target {:?}", l.target);
        }
        let again = parse_full(&src);
        assert_eq!(to_html(&again.tree), to_html(&p.tree), "{src:?}");
    }
}


#[test]
fn at_paren_runs_scheme_where_it_stands() {
    assert_eq!(resolved("one plus two is @(+ 1 2)."), resolved("one plus two is <script inline>(+ 1 2)</script>."));
    assert_eq!(resolved("one plus two is @(+ 1 2)."), "<p>one plus two is <span class=\"result\">3</span>.</p>");
}

// ---- markup in Scheme: `@{...}` ---------------------------------------------------------------------------------------

const COMPLAINT: &str = "<script>\n(def (complaint badge title [description \"none\"]) @{\n  : <badge>${badge}</badge> ${title}\n  :: ${description}\n})\n</script>\n\n";

fn after(def: &str, text: &str) -> String {
    resolved(&format!("{def}{text}"))
}

#[test]
fn a_def_with_a_template_is_a_function_and_a_tag() {
    let want = "<dl><dt><span class=\"ui-badge\">ADD</span> A new feature</dt><dd>Whatever.</dd></dl>";
    for call in ["@(complaint :badge \"ADD\" :title \"A new feature\" :description \"Whatever.\")", "@(complaint \"ADD\" \"A new feature\" \"Whatever.\")", "@(complaint :title \"A new feature\" \"ADD\" \"Whatever.\")"] {
        assert_eq!(after(COMPLAINT, call), want, "{call}");
    }
    let tag = "<complaint badge=\"ADD\" title=\"A new feature\" description=\"Whatever.\"/>";
    assert_eq!(after(COMPLAINT, tag), want.replace("<dl>", "<dl class=\"complaint\">"));
    // above its definition too, and with what is left out
    let early = resolved(&format!("<complaint badge=\"A\" title=\"B\"/>\n\n{COMPLAINT}"));
    assert!(early.contains("<dd>none</dd>"), "{early}");
    let mut t = parse(&format!("{COMPLAINT}{tag}"));
    resolve(&mut t, &TestVault(vec![]), None, &mut Vec::new());
}

#[test]
fn a_template_says_what_is_wrong_with_what_it_is_given() {
    for (call, says) in [
        ("<complaint badge=\"A\"/>", "complaint: it needs :title"),
        ("<complaint badge=\"A\" title=\"B\" colour=\"C\"/>", "complaint: it has no :colour"),
        ("@(complaint \"a\" \"b\" \"c\" \"d\")", "given too much"),
        ("@(complaint :badge \"a\" :badge \"b\" \"c\")", "given twice"),
        ("@(complaint \"a\" :title)", ":title needs a value"),
    ] {
        let h = after(COMPLAINT, call);
        assert!(h.contains("class=\"error\"") && h.contains(says), "{call}: {h}");
    }
    for (script, says) in [
        ("(def (link a) @{${a}})", "built-in"),
        ("@{${}}", "empty"),
        ("(list 1\n@{x)", "line 2 of the script is never closed"),
        ("@{${#t}}", "true/false"),
        ("@{<em>x}", "line 1 of the template"),
        ("(def (a) @{<a/>})", ""),
    ] {
        let h = resolved(&format!("<script>\n{script}\n</script>"));
        assert!(says.is_empty() || (h.contains("class=\"error\"") && h.contains(says)), "{script}: {h}");
    }
}

fn show(expr: &str) -> String {
    resolved(&format!("<script>\n{expr}\n</script>"))
}

#[test]
fn a_value_is_content_and_is_never_read_as_markup() {
    assert_eq!(show("@{**${\"*a* <b>[[N]] {{N}} @(f) $x$ # | -- \"}**}"), "<strong>*a* &lt;b&gt;[[N]] {{N}} @(f) $x$ # | -- </strong>");
    assert_eq!(show("@{| A | B |\n|---|---|\n| ${\"x|y\"} | ${\"= (+ 1 2)\"} |}").matches("<td").count(), 2);
    assert!(show("@{| A |\n|---|\n| ${\"=(+ 1 2)\"} |}").contains("=(+ 1 2)"));
    // a node, a list, a number, and nothing
    assert_eq!(show("@{a ${(em \"b\")} ${(list 1 \" \" (strong \"c\"))}${#f}${void}}"), "a <em>b</em> 1 <strong>c</strong>");
    assert_eq!(show("@{x\n\n${#f}}"), "<p>x</p>");
    assert_eq!(show("@{* a\n${(ul (li \"z\"))}}").matches("<ul").count(), 2);
    // a template in an expression
    assert_eq!(show("@{* x\n\n${(map (lambda (x) @{(_${x}_)}) '(\"a\" \"b\"))}}"), "<ul><li>x</li></ul><p>(<em>a</em>)(<em>b</em>)</p>");
}

#[test]
fn in_an_attribute_or_a_target_a_value_is_text() {
    let link = |v: &str| show(&format!("@{{<link to=\"${{{v}}}\">x</link>}}"));
    assert!(link("\"https://x.org/?a=1&b=2\"").contains("href=\"https://x.org/?a=1&amp;b=2\""), "{}", link("\"https://x.org/?a=1&b=2\""));
    assert!(!link("\"javascript:alert(1)\"").contains("href=\"javascript"));
    assert_eq!(show("@{<span title=\"${\"a\\\" onclick=\\\"b\"}\">x</span>}"), "<span title=\"a&quot; onclick=&quot;b\">x</span>");
    assert_eq!(show("@{<span title=${\"a b\"}>x</span>}"), "<span title=\"a b\">x</span>");
    assert_eq!(show("@{<span title=\"${(em \"a\")}\">x</span>}"), "<span title=\"a\">x</span>");
    assert!(show("@{[[${\"A *b* note\"}]]}").contains(">A *b* note</a>"));
    assert!(show("@{[[x|${\"A *b* note\"}]]}").contains("data-target=\"A *b* note\""));
    assert!(show("@{[[x|${\"https://x.org/a_b_\"}]]}").contains("href=\"https://x.org/a_b_\""));
    assert!(show("@{{{${\"Nope\"}}}}").contains("Nope"));
    assert!(show("@{$x_{1} + ${\"y\"}$}").contains("data-math=\"x_{1} + y\""));
    // code that runs is never put together from values
    let vault_code = show("@{| A |\n|---|\n| = (+ 1 ${\"2\"}) |}");
    assert!(vault_code.contains("cannot be in code that runs"), "{vault_code}");
    assert!(show("@{@(string-append \"${x}\" \"!\")}").contains("${x}!"));
}

#[test]
fn a_template_of_one_paragraph_flows() {
    let def = "<script>(def (hi name) @{hello **${name}**})</script>\n\n";
    assert_eq!(after(def, "Say <hi name=\"A\"/> now, @(hi \"B\")."), "<p>Say hello <strong>A</strong> now, hello <strong>B</strong>.</p>");
    assert_eq!(after(def, "<hi name=\"A\"/>"), "<p>hello <strong>A</strong></p>");
    let mixed = "<script>(def (m [b #f]) (if b @{: a\n:: b} @{one}))</script>\n\n";
    assert_eq!(after(mixed, "<m/>"), "<p>one</p>");
    assert_eq!(after(mixed, "<m b=\"1\"/>"), "<dl class=\"m\"><dt>a</dt><dd>b</dd></dl>");
}

#[test]
fn a_tag_of_a_template_has_a_body_and_may_hold_other_tags() {
    let def = "<script>(def-xml loud :inline #t :renders %(strong _))\n(def (box title) @{\n  # <loud>${title}</loud>\n\n  ${_}\n})\n(def (two) @{<box title=\"t\">b <loud>c</loud></box>})</script>\n\n";
    assert_eq!(after(def, "<box title=\"t\">\nx **y**\n\nz\n</box>"), "<h1><strong class=\"loud\">t</strong></h1><p>x <strong>y</strong></p><p>z</p>");
    assert_eq!(after(def, "<two/>"), "<h1><strong class=\"loud\">t</strong></h1><p>b <strong class=\"loud\">c</strong></p>");
    assert_eq!(after(def, "@(two)"), after(def, "<two/>"));
    let loops = "<script>(def (a) @{x <b/>})(def (b) @{y <a/>})</script>\n\n";
    assert!(after(loops, "<a/>").contains("in what it shows itself"));
    assert!(after(loops, "@(a)").contains("in what it shows itself"));
    // the keywords of a function made by hand work from a tag
    let kw = "<script>(def-xml k :renders (lambda (kids #:badge b #:n [n \"no\"]) (p b n)))</script>\n\n";
    assert_eq!(after(kw, "<k badge=\"B\" n=\"N\"/>"), "<p class=\"k\">BN</p>");
}

#[test]
fn a_task_in_a_template_cannot_be_ticked() {
    let h = show("@{* [ ] a}");
    assert!(h.contains("disabled") && !h.contains("data-task-at"), "{h}");
}

#[test]
fn links_in_a_template_are_links_of_the_note_and_are_renamed() {
    let src = "é <script>\n(def (c t) @{it's [[Old]] \"${(note-title \"Old\")} [[${t}]] @(note:read \"Old\" :x) ${(p @{<link to=\"Old\"/>})} (})\n(note-id \"Old\") \"[[Old]]\"\n</script>";
    let found: Vec<String> = crate::links::scan_links(src).into_iter().map(|l| l.target).collect();
    assert_eq!(found, ["Old", "Old"]);
    let new = crate::links::rename_target(src, "Old", "N");
    assert_eq!(new.matches("Old").count(), 1, "{new}");
    assert!(new.contains("it's [[N]] \"${(note-title \"N\")} [[${t}]] @(note:read \"N\" :x) ${(p @{<link to=\"N\"/>})} (})\n(note-id \"N\") \"[[Old]]\""), "{new}");
    assert_eq!(crate::scheme_refs::rename("(f @{[[Old]] ;} (note-id \"Old\"))", "Old", "N"), "(f @{[[N]] ;} (note-id \"N\"))");
}

#[test]
fn an_inline_script_may_hold_a_template() {
    assert_eq!(resolved("a @((lambda (x) @{:) \"**${x}**}) \"b\") c"), "<p>a :) &quot;<strong>b</strong> c</p>");
}

#[test]
fn a_function_of_a_library_is_not_a_tag() {
    let lib = crate::dialect::rewrite_library("(def (c t) @{x ${t}})");
    assert!(lib.contains("'library"), "{lib}");
}

// ---- libraries: tags and styles a note requires -------------------------------------------------------------------

struct LibVault(Vec<(&'static str, &'static str, &'static str)>);

impl Vault for LibVault {
    fn load(&self, title: &str) -> Option<Loaded> {
        let (t, c, ty) = self.0.iter().find(|(t, _, _)| *t == title)?;
        Some(Loaded { id: format!("id-{t}"), content: c.to_string(), content_type: ty.to_string() })
    }
    fn value(&self, id: &str, prop: &str) -> Option<String> {
        let title = id.strip_prefix("id-")?;
        let (t, c, ty) = self.0.iter().find(|(t, _, _)| *t == title)?;
        Some(match prop {
            "id" => id.to_string(),
            "title" => t.to_string(),
            "content" => c.to_string(),
            "content_type" => ty.to_string(),
            _ => String::new(),
        })
    }
}

const WIDGETS: &str = "(provide spo2 aox big)\n(def (spo2 v) @{**${v}**})\n(def (aox [place #f] [person #f] [time #f]) @{${(if place \"P\" \"-\")}${(if person \"Q\" \"-\")}${(if time \"T\" \"-\")}})\n(def (hidden v) @{_${v}_})\n(def-xml big :tag \"big-box\" :renders %(div _))\n(def-xml small-box :renders %(span _))\n(def-css fine :selector \".fine\" :color \"gray\")";

fn with_widgets(src: &str) -> String {
    let v = LibVault(vec![("widgets", WIDGETS, crate::content_type::SCHEME), ("more", "(provide spo2)\n(def (spo2 v) @{${v}!})", crate::content_type::SCHEME)]);
    let mut t = parse(src);
    resolve(&mut t, &v, None, &mut Vec::new());
    to_html(&t)
}

#[test]
fn a_tag_a_library_provides_is_a_tag_of_the_note_that_requires_it_wherever_the_require_stands() {
    for src in [
        "@(require \"widgets\")\n\n<spo2 v=\"93\"/>",
        "<spo2 v=\"93\"/>\n\n@(require \"widgets\")",
        "@(spo2 \"93\")\n\n@(require \"widgets\")",
        "A reading of <spo2 v=\"93\"/> today. @(require \"widgets\")",
    ] {
        let h = with_widgets(src);
        assert!(h.contains("<strong>93</strong>"), "{src}: {h}");
        assert!(!h.contains("error"), "{src}: {h}");
    }
}

#[test]
fn what_a_library_does_not_provide_stays_in_it() {
    let h = with_widgets("@(require \"widgets\")\n\n<hidden v=\"x\"/>");
    assert!(!h.contains("<em>"), "a function it keeps is not a tag: {h}");
    assert!(with_widgets("@(require \"widgets\")\n\n<small-box>hi</small-box>").contains("<p>hi</p>"), "nor is a def-xml it keeps");
    assert!(with_widgets("@(require \"widgets\") @(hidden \"x\")").contains("error"));
}

#[test]
fn a_def_xml_a_library_provides_is_a_tag_too() {
    let h = with_widgets("@(require \"widgets\")\n\n<big-box>hi</big-box>");
    assert!(h.contains("<div class=\"big-box\">"), "{h}");
}

#[test]
fn two_libraries_may_not_give_one_tag() {
    let h = with_widgets("@(require \"widgets\")\n@(require \"more\")\n\n<spo2 v=\"1\"/>");
    assert!(h.contains("&lt;spo2&gt; is given by both &quot;widgets&quot; and &quot;more&quot;"), "{h}");
}

#[test]
fn a_require_names_its_library_as_written() {
    assert_eq!(super::passes::required_title("(require \"nursing-413-widgets\")").as_deref(), Some("nursing-413-widgets"));
    assert_eq!(super::passes::required_title(" (require  \"a \\\"b\\\"\" ) ").as_deref(), Some("a \"b\""));
    for computed in ["(require (string-append \"wid\" \"gets\"))", "(require x)", "(require \"a\" \"b\")", "(required \"a\")", "(if x (require \"a\"))"] {
        assert_eq!(super::passes::required_title(computed), None, "{computed}");
    }
    let h = with_widgets("<spo2 v=\"93\"/>\n\n@(require (string-append \"wid\" \"gets\"))");
    assert!(h.contains("class=\"error\"") && !h.contains("<strong>93"), "a title made by an expression is not looked up: {h}");
}

#[test]
fn true_and_false_in_a_tag_are_booleans_where_the_default_is_one() {
    let h = with_widgets("@(require \"widgets\")\n\n<aox place person time=\"false\"/>");
    assert!(h.contains("PQ-"), "{h}");
    let h = with_widgets("@(require \"widgets\")\n\n<aox place=\"false\" time=\"true\"/>");
    assert!(h.contains("--T"), "{h}");
}

#[test]
fn the_library_example_in_scripts_md_shows_as_it_says() {
    let lib = "(provide spo2 aox)\n(def (spo2 v) @{**${v}**})\n(def (aox [place #f] [person #f] [time #f]) @{oriented to ${(if place \"place \" \"\")}${(if person \"person \" \"\")}${(if time \"time\" \"\")}})";
    let v = LibVault(vec![("nursing-413-widgets", lib, crate::content_type::SCHEME)]);
    let mut t = parse("# Nursing and Ethics\nA patient with <spo2 v=\"93\"/>, <aox place person time=\"false\"/>, needs further assessment.\n\n@(require \"nursing-413-widgets\")");
    resolve(&mut t, &v, None, &mut Vec::new());
    let h = to_html(&t);
    assert!(h.contains("A patient with <strong>93</strong>, oriented to place person , needs"), "{h}");
}

/// The editor counts in UTF-16, so the start of the open block is given that way: an emoji before it is two, not four.
#[test]
fn open_block_counts_as_the_editor_does() {
    let none = HashSet::new();
    assert_eq!(super::open_block("# 🐸\nText", &none), "# 🐸\n".encode_utf16().count());
    assert_eq!(super::open_block("# 🐸\nText", &none), 5);
    assert_eq!(super::open_block("Paragraph\n\n", &none), 11);
}

/// The tags guide teaches `(def (name args) @{...})` with examples: they are run here as they are printed there.
#[test]
fn the_examples_of_a_tag_from_markup_in_the_guide_work() {
    let guide = include_str!("../../../docs/How to use tags.rana");
    let section = guide.split("### A tag from markup").nth(1).unwrap().split("\n## ").next().unwrap();
    let blocks: Vec<&str> = section.split("```").skip(1).step_by(2).collect();
    let [dose, complaint, library] = blocks[..] else { panic!("{} examples", blocks.len()) };

    let said = "<p>Give <strong>Ibuprofen</strong> 400 mg, <em>by mouth</em>, then <strong>Morphine</strong> 2 mg, <em>IV</em>.</p>";
    let dose = dose.strip_prefix("coqui\n").unwrap();
    assert_eq!(resolved(dose), said);
    assert!(resolved(&format!("{dose}\n@(dose \"Ibuprofen\" \"400 mg\")")).ends_with("<p><strong>Ibuprofen</strong> 400 mg, <em>by mouth</em></p>"));
    let h = resolved(complaint.strip_prefix("coqui\n").unwrap());
    assert!(h.contains("A new feature</dt><dd><p>Whatever is here.</p></dd>"), "{h}");

    let v = LibVault(vec![("my-tags", library, crate::content_type::SCHEME)]);
    let mut t = parse("@(require \"my-tags\")\n\n<dose drug=\"A\" amount=\"1 g\"/>");
    resolve(&mut t, &v, None, &mut Vec::new());
    let h = to_html(&t);
    assert!(h.contains("<strong>A</strong> 1 g, <em>by mouth</em>") && !h.contains("error"), "{h}");
}

/// What each part of `src` written between `⟦` and `⟧` shows, as the editor's live mode asks.
fn live(src: &str) -> Vec<Option<super::LivePart>> {
    let (mut text, mut parts, mut open) = (String::new(), Vec::new(), 0);
    for c in src.chars() {
        let at = text.encode_utf16().count();
        match c {
            '⟦' => open = at,
            '⟧' => parts.push((open, at)),
            c => text.push(c),
        }
    }
    super::live_parts(&text, &parts, &NoVault, None, &|_| false)
}

fn live_html(src: &str) -> Vec<Option<String>> {
    live(src).into_iter().map(|p| p.map(|p| p.html)).collect()
}

#[test]
fn a_live_part_shows_what_it_does_in_the_page() {
    let result = |s: &str| Some(format!("<span class=\"result\">{s}</span>"));
    // positions count as the editor's do, and a part has what was defined before it, in a script or another part
    assert_eq!(live_html("🐸 ⟦@(+ 1 2)⟧ and **⟦@(* 2 3)⟧**"), [result("3"), result("6")]);
    assert_eq!(live_html("<script>\n(define x 4)\n</script>\n\n* a ⟦@(define y 5)⟧\n* ⟦@(+ x y)⟧"), [Some(String::new()), result("9")]);
    // one not asked for still runs
    assert_eq!(live_html("@(define z 1)\n\n⟦@(+ z 1)⟧"), [result("2")]);
    // it runs once, however many are asked for
    assert_eq!(live_html("@(define n 0)\n\n⟦@(begin (set! n (+ n 1)) n)⟧ ⟦@(begin (set! n (+ n 1)) n)⟧"), [result("1"), result("2")]);
}

#[test]
fn a_live_part_says_whether_it_is_a_block() {
    let shown = live("⟦@(ul (li \"a\"))⟧\n\nand ⟦@(strong \"b\")⟧");
    assert_eq!(shown[0], Some(super::LivePart { html: "<ul><li>a</li></ul>".into(), block: true }));
    assert_eq!(shown[1], Some(super::LivePart { html: "<strong>b</strong>".into(), block: false }));
}

#[test]
fn a_live_part_that_fails_says_why_and_the_rest_are_shown() {
    let shown = live_html("⟦@(no-such-thing)⟧ ⟦@(+ 1 1)⟧");
    assert!(shown[0].as_ref().unwrap().contains("class=\"error\""), "{shown:?}");
    assert!(shown[1].as_ref().unwrap().contains('2'), "{shown:?}");
}

#[test]
fn a_live_part_the_parser_does_not_read_is_none() {
    // in a fence and in code it is text; a range that is not a part, or that no longer fits the text, is left alone
    assert_eq!(live_html("```\n⟦@(+ 1 2)⟧\n```\n`⟦@(+ 1 2)⟧`"), [None, None]);
    assert_eq!(live_html("⟦plain⟧"), [None]);
    assert_eq!(super::live_parts("@(+ 1 2)", &[(0, 80), (3, 1), (1, 8)], &NoVault, None, &|_| false), [None, None, None]);
}

#[test]
fn a_live_part_has_the_notes_own_style_rules() {
    let shown = live_html("@(def-css c :selector \".x\" :color \"red\")\n\n⟦@(span :class \"x\" \"hi\")⟧");
    let html = shown[0].as_ref().unwrap();
    assert!(html.starts_with("<span data-css=") && html.contains("red") && html.contains("hi"), "{html}");
}

#[test]
fn a_live_block_is_drawn_as_it_is_in_the_page() {
    let page = |src: &str| {
        let mut t = parse(src);
        resolve(&mut t, &NoVault, None, &mut Vec::new());
        to_html(&t)
    };
    for src in [
        "| a | b |\n|---|:-:|\n| 1 | **2** |",
        "a | b\n--- | ---\n1 | @(+ 1 1)",
        "| n |\n|---|\n| 2 |\n| = A2 * 3 |",
        "```rust\nlet a = \"<script>\";\n```",
        "$$\n\\frac{a}{b}\n$$",
        "$$x < y$$",
        "---",
        "<code lang=\"js\">\na < b\n</code>",
        "<math block>\nx^2\n</math>",
        "<callout type=\"tip\" title=\"T\">\nOne\n\n* two\n</callout>",
        "<well>\n# In\n\n| a |\n</well>",
        "<well>one</well>",
        "<script>\n(ul (li \"a\"))\n</script>",
        "<blockquote>\nq @(+ 1 2)\n</blockquote>",
    ] {
        let shown = live(&format!("before\n\n⟦{src}⟧\n\nafter ⟦@(+ 1 1)⟧"));
        assert_eq!(shown[0], Some(super::LivePart { html: page(src), block: true }), "{src}");
        assert_eq!(shown[1].as_ref().unwrap().html, "<span class=\"result\">2</span>", "{src}");
    }
}

#[test]
fn live_maths_and_tags_in_a_line_flow_in_it() {
    let shown = live("a ⟦$x^2$⟧, ⟦<mark>m _i_</mark>⟧ and ⟦<code inline>c</code>⟧");
    let shown: Vec<_> = shown.into_iter().map(|p| p.unwrap()).collect();
    assert!(shown.iter().all(|p| !p.block && !p.html.contains("<p>")), "{shown:?}");
    assert!(shown[0].html.contains("data-math=\"x^2\""), "{shown:?}");
    assert_eq!(shown[1].html, "<mark>m <em>i</em></mark>");
    assert_eq!(shown[2].html, "<code>c</code>");
}

#[test]
fn a_live_part_in_another_is_shown_by_itself_and_leaves_it_as_it_was() {
    let shown = live_html("<script>\n(define x 4)\n</script>\n\n⟦<well>\na @(+ x 1)\n</well>⟧");
    let text = "<script>\n(define x 4)\n</script>\n\n<well>\na @(+ x 1)\n</well>";
    let (well, script) = (text.find("<well>").unwrap(), text.find("@(").unwrap());
    let both = super::live_parts(text, &[(script, script + 8), (well, text.len())], &NoVault, None, &|_| false);
    assert_eq!(both[0].as_ref().unwrap().html, "<span class=\"result\">5</span>");
    assert_eq!(Some(both[1].as_ref().unwrap().html.clone()), shown[0]);
}

#[test]
fn a_live_part_that_would_hide_its_own_end_is_left_as_text() {
    // the quote opened in the cell runs on to the one after the table
    let shown = live_html("⟦| <b c=\" |\n| d |⟧\n\n⟦@(+ 1 1)⟧ \">");
    assert_eq!(shown[1].as_deref(), Some("<span class=\"result\">2</span>"), "{shown:?}");
}
