# Rana (draft)

Rana is the name of Coqui's markup language. This is what the parser in `src-tauri/src/markup/` does today. Prose is small; everything else is a tag. The guide note "How to write a note" (`examples/how-to-write.rana`) teaches this to a writer.

## Content types

Every note has a content type, a MIME type chosen in the editor's **Type** dropdown:

| Type | Name | Reads the text as |
|---|---|---|
| `text/vnd.coqui` | Rana (default) | This markup. Links in it are edges, and renames rewrite them |
| `text/markdown` | Markdown | CommonMark with tables, strikethrough and task lists, shown and nothing more. See below |
| `text/plain` | Plain text | Nothing: shown exactly as typed, with no edges and no rewriting |

`text/vnd.coqui` is the vendor form (as TiddlyWiki uses `text/vnd.tiddlywiki`), since a subtype like `text/note` is not registered. A type the app does not know is shown as typed. `type` is a built-in property name, so it can't be a field. Transcluding a plain-text note shows it as typed.

**Markdown** (`markdown.rs`, the `pulldown-cmark` parser) is read into the same node tree and so goes through the same allowlisted writer. It takes part in nothing:

- no edges and no backlinks, no rename rewriting, no dependency rows
- no scripts, `<input>`, `<view>`, `<transclude>`, tags or `def-xml`: `<script>`, `<link>` and any other HTML are shown as text
- links pass only as `http`, `https` and `mailto`, images only as `http` and `https`; any other destination (a note title, a relative path, `javascript:`) leaves just its text. `[[Title]]` and `$x$` stay as typed
- task boxes are drawn disabled: ticking one edits nothing
- tables, `~~strikethrough~~`, fenced code with a language, nested lists and hard breaks work (an ordered list keeps a start number other than 1), and there are no footnotes, no smart punctuation and no math
- included in a note with `<transclude>`, or shown by `<view>`, a Markdown note is shown as typed. Its fields are markup, as in every note

TiddlyWiki syntax, if it comes, will be the same: a type that is shown and nothing more.

## Principles

- **Tags carry meaning, not looks.** A tag with a registered view renders as that view. A tag without one is stripped and its body kept, so a missing view never breaks a note.
- **Prose never contains code.** Computation lives in script blocks and built-in tags, never in prose syntax.
- **Nothing stops the page.** Mistakes are listed with line numbers above the note, the rest still renders, and saving is never blocked.
- **No raw HTML.** The parser makes nodes; one writer turns nodes into HTML with tag, attribute, style and URL allowlists.
- **Inline styles are allowed, within a list.** `:style` accepts standard CSS properties for text, boxes, flex, grid and tables. Refused: vendor prefixes, custom properties, `!important`, comments, `@`, anything that positions an element outside the flow or over the app (`position`, `z-index`, `float`, `transform`), anything that loads or injects (`url()`, `content`, `cursor`, `filter`, `mask`), and any function other than colours, `calc`-style arithmetic and gradients. A refused declaration is dropped; the rest stay.
- **No whitespace significance** for structure (lists nest by marks, not indentation).

## Blocks

A block starts at the start of a line. A blank line separates paragraphs. A paragraph ends at a blank line or at the start of another block.

| Block | Syntax |
|---|---|
| Paragraph | Lines joined with `\n` (rendered as a space) |
| Heading | `#` to `######`, then a space |
| Quote | Lines starting `>` (one optional space after). A bare `>` separates paragraphs. A line without `>` ends the quote. Blocks nest inside |
| Rule | A line of exactly three dashes, `---` (`^---$`): a horizontal rule, the same as `<hr />`. It ends a paragraph, list, quote or table without a blank line. `--`, `----`, and `---` with anything else on the line are text. A table's separator row is not a rule: it needs a `|` |
| Table | (a body cell starting with `=` is a formula: see Table formulas) Rows of cells between `\|`. Outer pipes optional. A row of `---` cells under the first row makes it the header; colons align (`:---` left, `:---:` centre, `---:` right). A pipe in a cell is `\|` or inside backticks. A table starts at a line beginning `\|`, or at a line with a pipe followed by a separator row |
| List | See below |
| Block tag | See Tags |

### Lists

A list line is a chain of `*` (bullet) and `+` (numbered), then a space: `+* a bullet inside a numbered item`.

- The chain length is the depth; its last character is the item's type.
- `[ ]`, `[x]` or `[X]` after the marks makes a task. Rendered as a checkbox in the item, with `data-task="open|done"` on the item. In the page a box can be clicked: the `[ ]` of that item in the note's text becomes `[x]`, or back, and the note is saved like any edit (a new revision, a new `modified`). The box carries where its `[` is in the note (`data-task-at`) and which note it belongs to (`data-task-note`). The backend checks that the position is where the parser now finds a task marker, so a page that is out of date changes nothing, and says so. A box in an included or viewed note changes that note. A box in a field, in script output, or in a note not yet saved is shown and cannot be ticked. Only task items count: a `[ ]` elsewhere in prose is text.
- A line without marks continues the item above. A blank line ends the list. A heading, quote, table or block tag line also ends it.
- A type change at one level starts a new list.
- An item may be one level deeper than the one before it, at most. A deeper jump is an error and is clamped.
- A chain whose leading marks differ from the items above it is an error.
- Numbering starts at 1. Items hold inline text only (no blocks) for now.

## Inline

| Element | Syntax |
|---|---|
| Bold | `**text**` |
| Italic | `_text_` |
| Underline | `__text__` |
| Strikethrough | `~text~` |
| Code | `` `text` `` (verbatim; ends at the next backtick) |
| Em-dash | `--` becomes `—` |
| Ellipsis | `...` becomes `…` |
| Link | `[[Title]]` or `[[Label\|Title]]`: the same as `<link to="Title">Label</link>`. One line, no brackets inside, at most one `\|` (a title cannot hold one). A `\|` in it is not a table cell edge. `\[[` is plain text |
| Transclusion | `{{Note::field\|name=value, other=value}}`: what the field of the note shows, as `<view>` does; without `::field`, its content. `{{::field}}` is `{{*self*::field}}`, the note it is in. What is after the bar is given to the note, whose scripts read it with `(param :name)`. One line. A value is the text to the next `,` or the closing `}}`, trimmed; one that holds `,` `\|` or `}}` goes in quotes. The note is a link for renames and backlinks. `\{{` is plain text |
| Arrows | `->` becomes `→` and `<-` becomes `←` (not in code, math or script bodies; `-->` is a dash and then `>`) |
| Character reference | `&darr;`, `&#8595;` and `&#x2193;` become `↓`. Only the names in `markup/entities.rs` are known (arrows, maths, logic, fractions, Greek, bullets, `&lt; &gt; &amp; &quot; &apos;`); another `&name;` stays as typed. Not in code, math or script bodies. `\&` is a plain `&`. What it stands for is text, never markup |

A single `*` is never a format; it is a list marker at a line start and text elsewhere.

**Flanking.** A delimiter opens when it is at the start of the text (or of a tag body), follows whitespace, or comes straight after another delimiter that opens (so `**_x_**` is italic inside bold), and is followed by a non-space. It closes when it follows a non-space and is followed by whitespace, punctuation or the end. So `user_profile_id`, `2 * 3` and `x < y` stay text. A closer takes the nearest opener of its own kind. A delimiter that never pairs is text.

**Containment.** A format cannot cross a tag boundary: delimiters pair only inside one scope (a paragraph, heading, cell, list item or tag body). A format left open in a tag body, or left open in a paragraph that contains a tag after it, is an error.

**Escapes.** A backslash before any of `\ * _ ~ ` < > # | - . + { }` makes that character literal. A backslash before anything else is a backslash.

## Tags

```
<name attr="value" other='v' bare=v flag>body</name>
<name attr="value"/>
```

- A tag opens only when `<` is followed by an ASCII letter. `x < y` and `<= 10` are text. A `<` with no closing `>` is text.
- Names are letters, digits and `-`. Attribute values are quoted or bare; a name alone is a flag. Values are strings.
- Same-name tags nest. A close tag may have spaces before `>`.
- `inline`, `block` and `whitespace` are reserved: as a tag name they are an error. As attributes they are flags.

**Layout.** A tag is a block by default: a paragraph break before and after. With the `inline` flag it flows in the paragraph, and with `block` it stands apart. `link`, `image`, `input`, `view`, `em`, `strong`, `small`, `mark`, `sub`, `sup`, `del`, `ins`, `span` and `br` are inline by default. A block tag at the start of a line is a block; mid-line it splits the paragraph.

**Whitespace.** By default one newline after the opening tag and one before the closing tag are dropped. With the `whitespace` flag the body is kept verbatim, including every space and newline, and is not split into blocks (marks still apply).

**Raw bodies.** The bodies of `code`, `script` and `math` are verbatim: no prose, no inner tags. They end at the first closing tag of their own name.

**Void tags.** `image`, `audio`, `video`, `input`, `view`, `hr`, `br`, and `interstitial-log` have no body. Write `<tag .../>`; an immediately following `</tag>` is accepted.

**Fallback.** An unregistered block tag renders its body as blocks. An unregistered inline tag renders its body inline. The name and attributes are dropped.

## Built-in tags

| Tag | Attributes | Renders |
|---|---|---|
| `link` | `to` (note title or `http`, `https`, `mailto` address) | A link. The body is the label (default: the target). A note target is a link when the note exists. When it does not, the link is italic with a tooltip, and clicking it starts that note as a draft |
| `image` | `src`, `path` or `note`, `alt`, `width`, `height`, `title` | An image. `src` passes only `http`, `https`, `mailto` and relative URLs. `path` is a file on disk (absolute, or starting `~/`), shown as it is when the page is drawn; a file that cannot be read is an error where the tag stands. `note` is the exact title of an image kept in the vault (see Images in the vault); it is an edge like a link's, and a rename rewrites it. Give one of the three. `width` and `height` are CSS: a bare number is pixels (`300`), and anything else is a CSS length as `style` takes it (`50%`, `20rem`, `40vh`, `auto`, `calc(100% - 2rem)`); they are drawn as the image's `style`, and a value `style` would refuse is an error where the tag stands |
| `audio` | `path`, `title`, `loop` (flag), `muted` (flag) | A player for an audio file on disk |
| `video` | `path`, `width`, `height`, `title`, `loop` (flag), `muted` (flag) | A player for a video file on disk. `width` and `height` are CSS, as for `image` |
| `callout` | `type`, `title`, `icon`, `fold` (flag), `open` (flag) | A boxed note in the page. `type` is `note` (the default), `info`, `tip`, `warn` or `danger` (`success`, `warning` and `error` are the same as `tip`, `warn` and `danger`), and it sets the color and the default icon. `icon` takes the place of that icon: `ph-NAME` is the [Phosphor](https://phosphoricons.com) icon of that name, in its regular weight (`icon="ph-lightbulb"`), and anything else is shown as written (`icon="🔥"`). `fold` makes it fold away under its title, closed unless `open` is given. `banner` and `badge` take `icon` the same way |
| `code` | `lang`, `highlight` (flag), `inline` (flag) | `<pre><code>`, or `<code>` when inline. `lang` becomes `language-x`, and a language that is known is coloured when the page is drawn (`highlight` is read, and not needed) |
| `math` | `block` (flag) | TeX, set by KaTeX when the page is drawn. The body is verbatim, like `code`. Inline in the paragraph, or a display equation with `block`. Until KaTeX has run, or if it cannot, the TeX shows as text |
| `script` | `inline` (flag) | Runs the body as Scheme (Steel, sandboxed: no files or processes, 2 second limit). The source is never shown. The last value is shown as a block: nodes as they are, with no wrapper, and text in `<pre class="result">`. With `inline` it flows in the paragraph: nodes as they are, text in `<span class="result">`. A script that gives nothing shows nothing. An error shows in place (a `div`, or a `span` when inline) and the page goes on. A result that holds blocks (a list, a table) cannot sit in a paragraph, so the paragraph is split where it is |
| `input` | `bind`, `type`, `min`, `max`, `step`, `options`, `rows` | A control bound to a property of the note in scope. See Inputs below |
| `view` | `note`, `field`, `format`, `digits` | A note's content or a field/property of a note, read-only. Block by default without `field`, inline with `field`. See Views below |
| `hr` | `class`, `style`, `title`, ... | A horizontal rule between blocks: `<hr />`, or a line of `---`. It has no body |
| `interstitial-log` | none | `sort="ascending"` (the default) or `sort="descending"` orders the entries by their time and by nothing else; any other value, or none, is an error and the log is ascending. `date="YYYY-MM-DD"` is the day it is for (anything else is an error and is ignored), and `disabled` takes away the box row (a bare `disabled` is `disabled="true"`; any value but `true` and `false` is an error and counts as true). With `disabled` said, it decides; without it, a `date` that is not today by the local clock disables the log by itself (checked when the page is drawn, so a page left open past midnight keeps its box until it is drawn again); with neither, the box is shown. A disabled log shows its entries only, and nothing at all when it has none. The note's log: its fields named like a time of day (`HH:MM`, two digits each, hours 00-23) as a table of the time (read without the leading zero) and the field's text read as markup, in the order of the names, and as the first row of the table a text box (`input[data-log-note]`) beside a clock cell (`td.interstitial-now`) that the window fills in with the current time and keeps up to date (the colon blinks; `prefers-reduced-motion` stops it). Read only with a note in scope; elsewhere it is nothing |
| `em` | `class`, `style`, `title`, ... | `<em>`, from the body read as inline text. Flows in the paragraph |
| `strong` | `class`, `style`, `title`, ... | `<strong>`, the same |
| `small` | `class`, `style`, `title`, ... | `<small>`, the same |
| `mark` | `class`, `style`, `title`, ... | `<mark>`, the same |
| `sub` | `class`, `style`, `title`, ... | `<sub>`, the same |
| `sup` | `class`, `style`, `title`, ... | `<sup>`, the same |
| `del` | `class`, `style`, `title`, ... | `<del>`, the same |
| `ins` | `class`, `style`, `title`, ... | `<ins>`, the same |
| `h1` | `class`, `style`, `title`, ... | `<h1>`, from the body read as inline text. A block |
| `h2` | `class`, `style`, `title`, ... | `<h2>`, from the body read as inline text. A block |
| `h3` | `class`, `style`, `title`, ... | `<h3>`, from the body read as inline text. A block |
| `h4` | `class`, `style`, `title`, ... | `<h4>`, from the body read as inline text. A block |
| `h5` | `class`, `style`, `title`, ... | `<h5>`, from the body read as inline text. A block |
| `h6` | `class`, `style`, `title`, ... | `<h6>`, from the body read as inline text. A block |
| `p` | `class`, `style`, `title`, ... | `<p>`, from the body read as inline text. A block |
| `summary` | `class`, `style`, `title`, ... | `<summary>`, from the body read as inline text. A block |
| `figcaption` | `class`, `style`, `title`, ... | `<figcaption>`, from the body read as inline text. A block |
| `span` | `class`, `style`, `title`, ... | `<span>`, from the body read as inline text. Flows in the paragraph |
| `div` | `class`, `style`, `title`, ... | `<div>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<div>hi</div>` is `(div "hi")`. A `<p>` written in the body stays one |
| `section` | `class`, `style`, `title`, ... | `<section>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<section>hi</section>` is `(section "hi")`. A `<p>` written in the body stays one |
| `article` | `class`, `style`, `title`, ... | `<article>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<article>hi</article>` is `(article "hi")`. A `<p>` written in the body stays one |
| `aside` | `class`, `style`, `title`, ... | `<aside>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<aside>hi</aside>` is `(aside "hi")`. A `<p>` written in the body stays one |
| `header` | `class`, `style`, `title`, ... | `<header>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<header>hi</header>` is `(header "hi")`. A `<p>` written in the body stays one |
| `footer` | `class`, `style`, `title`, ... | `<footer>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<footer>hi</footer>` is `(footer "hi")`. A `<p>` written in the body stays one |
| `main` | `class`, `style`, `title`, ... | `<main>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<main>hi</main>` is `(main "hi")`. A `<p>` written in the body stays one |
| `blockquote` | `class`, `style`, `title`, ... | `<blockquote>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<blockquote>hi</blockquote>` is `(blockquote "hi")`. A `<p>` written in the body stays one |
| `figure` | `class`, `style`, `title`, ... | `<figure>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<figure>hi</figure>` is `(figure "hi")`. A `<p>` written in the body stays one |
| `details` | `class`, `style`, `title`, ... | `<details>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<details>hi</details>` is `(details "hi")`. A `<p>` written in the body stays one |
| `ul` | `class`, `style`, `title`, ... | `<ul>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<ul>hi</ul>` is `(ul "hi")`. A `<p>` written in the body stays one |
| `ol` | `class`, `style`, `title`, ... | `<ol>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<ol>hi</ol>` is `(ol "hi")`. A `<p>` written in the body stays one |
| `li` | `class`, `style`, `title`, ... | `<li>`, from the body read as blocks. Loose text at the start of the body is not wrapped in a paragraph, so `<li>hi</li>` is `(li "hi")`. A `<p>` written in the body stays one |
| `dl` | `class`, `style`, `title`, ... | `<dl>`, from the body read as blocks. Also written `: term` and `:: definition` |
| `dt` | `class`, `style`, `title`, ... | `<dt>`, from the body read as inline text |
| `dd` | `class`, `style`, `title`, ... | `<dd>`, from the body read as blocks |
| `pre` | `class`, `style`, `title`, ... | `<pre>`, the body verbatim (one newline after the open tag and one before the close are dropped) |
| `br` | `class`, `style`, `title`, ... | `<br>`. No body: `<br/>`. Flows in the paragraph |

## Inputs

`<input bind="NAME" note="Title" type="CONTROL"/>` is inline and has no body. `note` is the exact title of the note to bind to, and defaults to the note in scope: the one being shown, or inside a `transclude` the included note. Naming a note is a reference like a link: it is an edge, and a rename rewrites it.

`bind` names a property or a field. Properties are checked first and any other name is a field, so `bind="dose"` is the field `dose`. That is why the property names cannot be field names.

| `bind` | Holds | Writable |
|---|---|---|
| `title` | text | yes |
| `content` | text (a textarea by default) | yes |
| any other name | whatever that field holds; the name may contain dots | yes |
| `created`, `modified`, `id` | text | no (shown read-only) |

`tags`, `size` and `type` are properties too, but an input cannot be bound to them.

**Controls by kind.** The field's inferred type fixes its kind, and `type` picks a control within it. Every HTML input type that can hold a value is available under its HTML name, plus `textarea`, `dropdown`, `radio` (a group, from `options`), `slider` (same as `range`), `switch` and `datetime` (same as `datetime-local`):

| Kind | `type` | Default |
|---|---|---|
| number | `number`, `slider`/`range` (needs `min`, `max`; `step` default 1), `dropdown`, `radio` | `number` |
| true or false | `checkbox`, `switch` | `checkbox` |
| date or time | `date`, `time`, `datetime`/`datetime-local` | by what the value holds |
| text | `text`, `textarea`, `search`, `email`, `url`, `tel`, `password`, `color`, `month`, `week`, `dropdown`, `radio` | `text` |

`dropdown` and `radio` need `options="a, b, c"`. `month` and `week` hold their browser text (`2026-11`, `2026-W45`), so they are text. Not available, with an error saying why: `file` (no file storage yet), `hidden` (nothing to bind), and `button`, `submit`, `reset`, `image` (nothing here submits a form).

**What the browser checks.** `placeholder`, `pattern`, `minlength`, `maxlength` and `required` are passed to the control, and `min`, `max` and `step` too (numeric for numbers and sliders, as the browser reads them for dates). The page lets the browser validate first: an invalid value is reported by the browser and not saved.

- A control from another kind is an error beside the control, which falls back to the default.
- A field that does not exist yet takes its kind from the control chosen.
- A change in the rendered page saves that one property (`set_bound`), bumping the note's revision and `modified`, then the page redraws. A field that holds a kind of value refuses a value of another kind; an empty value is always allowed. Saving a title renames through links like any rename.
- A `note` title that names no note shows an italic "no note titled ... yet" in place of the control. With no note in scope at all the control is shown disabled. A note not yet saved is created by its first bound change.
- Only these control types reach the page: text, number, range, checkbox, date, time, datetime-local. Event handlers are never kept.

## Time fields and relations (data, not markup)

A time field is stored as a half-open span in UTC: a bare date is the whole local day, a minute is one minute, a second is one second. Spans are compared with Allen's 13 relations (`temporal.rs`, brought over from teke's `teke-time`), available in SQL as

```
allen(a_start, a_end, b_start, b_end)
```

which gives `before`, `meets`, `overlaps`, `starts`, `during`, `finishes`, `equal`, `after`, `met_by`, `overlapped_by`, `started_by`, `contains` or `finished_by`, and NULL when either span is missing, empty or not a time. Example: the notes whose `when` field falls in a window is one query over `note_field.value_time_start` and `value_time_end`.

Not wired yet: recurrence (`TimePoint` with every-N-days, yearly and Easter rules, and occurrences for a window). It is in `temporal.rs` waiting for a field type and for queries and scripts to use it.

## Views

`<view note="Title" field="NAME" [inline|block]/>` is the one tag for showing another note's content or a field's value, read-only. `note` is the exact title of the note and defaults to the one in scope. `field` is a property (`title`, `content`, `created`, `modified`, `id`, and two no input can be bound to: `type`, shown by its name, and `tags`) or a field name, with properties first as for inputs, and defaults to `content`. At least one of `note` and `field` must be given; `<view/>` is an error.

- Text that is markup is read as markup: a field always is, and so is the content of a note of type Note. The result is resolved with the viewed note as the scope, so inputs, scripts, tags, styles, and inclusions in it belong to that note. Titles and times are shown as text.
- **Layout.** Without `field`, a view is a block by default and shows the note's whole page. With `field`, it flows inline in the paragraph by default. The `inline` and `block` flags override either way.
**Format.** `format="..."` says how the value is shown. The value's kind (as inferred for a field; `created` and `modified` are times, the rest of the properties are text) decides which formats it may have, as for inputs:

| Kind | `format` | Default | Shows |
|---|---|---|---|
| text | `markup`, `plain`, `code` | `markup`; `plain` for `title` and `id` | read as markup; exactly as typed (every space and line break kept); monospace as typed |
| number | `plain`, `fixed`, `percent` | `plain` | as stored; rounded to `digits` places (default 2); times 100 with `%` (`digits` default 0) |
| true or false | `plain`, `yesno`, `check` | `plain` | as stored; `yes` or `no`; ☑ or ☐ |
| date or time | `iso`, `date`, `time`, `datetime`, `relative` | `iso` | as stored; the local date, `HH:MM` (`HH:MM:SS` when given to the second), or both; "3 days ago", "in 2 hours", "just now" |

`digits` is a whole number from 0 to 20. A format that does not exist, or a bad `digits`, is an error at its line. A format from the wrong kind shows an error beside the value, which is shown in its default format. Time formats read the first instant of the value's span and use the local time zone.

- A missing target note or a view that includes its own note (directly or through a chain) renders as a placeholder card in place (title = the case, body = the message). A missing or empty field shows nothing. Nesting past 8 shows an error in its place. Naming a note is a reference like a link: an edge, rewritten on rename.

## Note indexes

`<note-index .../>` is the notes a query finds, as a list of links (`<a data-target>`, as `[[Title]]` is). It is how a table of contents (a note tagged `TOC`, shown in the sidebar) fills a branch by itself. It is Coqui's, not the parser's: the parser keeps it as a custom tag, and the resolve pass (`markup/note_index.rs`) draws it. What it finds is said by attributes, and all of them must hold; at least one of `tags`, `untagged`, `type`, `field` and `prefix` is needed.

| Attribute | Finds |
|---|---|
| `tags="[[Safe Energy]] Microwaves"` | notes with every tag (with the `any` flag, with one of them). Tags are separated by spaces; `[[...]]` holds one with spaces in it, as TiddlyWiki writes a list of titles. A title cannot hold `[` or `]`, so nothing needs escaping |
| `untagged` | notes with no tags |
| `type="markdown"` | notes of this type, by the name the editor gives it or its MIME type; `image` is every image |
| `field="status" value="reading"` | notes whose field holds this value; `field` alone, notes that have the field |
| `prefix="@:/"` | notes whose title starts with this (case as written) |
| `sort="title\|created\|modified"`, `desc`, `limit="50"` | the order (title by default) and how many (at most 1000, the default) |

With `delimiter="/"`, titles under the `prefix` are a tree, as a path is: each part between delimiters is a branch named by that part, and a note is listed by its last part. A note whose title is a branch's own path (`Recipes` or `Recipes/`, beside `Recipes/Soup`) is the link the branch is named by, not a leaf beside it. `depth="1"` stops after that many levels of branches, and a note deeper than that is listed by the rest of its path (`styles/day`). `depth` without `delimiter` is an error.

```
* Recipes
** [[Favourites]]
** <note-index tags="recipe"/>
* Journal <note-index tags="Journal" sort="created" desc/>
* System <note-index prefix="@:/" delimiter="/"/>
```

- On a line of its own in a list (`** <note-index .../>`), the notes found are items of that list, beside what is written there. After an item's text, they are the items of a list under it.
- An attribute it does not know, a bad value or a `[[` not closed is an error in its place. `matches` (a regular expression) is not there yet.
- It runs as one query, so a page that has one is drawn again when a note it could list changes.

## Images in the vault

A note can be an image. Its type is the image's own (`image/png`, `image/jpeg`, ...), its bytes are kept in the row's `data` column (a BLOB, with `data_hash`, the SHA-256 of the bytes), and its text is empty. It is not a type one chooses: a text note cannot be made an image by saving, an image note cannot become text or another type, and saving one keeps its text empty and its bytes as they are. Shown by `<image note="Title"/>`, its `caption` field is the image's `alt` text (its title when it has no caption, and an `alt` written on the tag wins over both) and the tooltip shown on hover (a `title` on the tag wins) and its `description` field is the `aria-label`, both as plain text. Its title, tags and fields can be edited: in Edit there is no text or type to change, and the picture is shown above the fields. Its page is the picture, served by the `media` scheme at `/note/<id>`, from the open vault, with range requests; only a note whose type is an image is served.

**Bringing an image in.** An `<image path="...">` written in a note's own text, and shown in View, has a button in its upper right corner (shown on hover, the Phosphor `box-arrow-down` icon). Pressing it, in one command (`import_image`, given the note and where the tag is):

1. checks that the parser still finds an image of a file at that position (a note that changed since it was shown is refused, as for a task box);
2. reads the file, refusing one that is not an image, cannot be read, or is over 10 MB (`MAX_IMAGE_BYTES`), with its size in the message;
3. finds a note that already keeps exactly those bytes (by hash, then by comparing them) and uses it, or makes a note: titled with the file name (` (2)`, ` (3)` until no note has the title), tagged with the file's extension in lower case (`png`, `gif`, `bmp`, `jpg`), with the field `coqui:captured-path` holding the path the file was read from (the one field with the `coqui:` prefix: it is about this app and the file system, where the rest is about the image itself, so it has no prefix). Its `created` time is when it was imported, so the two say what was brought in and when. The image says what it is in fields, from its own bytes (`image_meta.rs`): `width` and `height` (numbers), `colorscale` (the colour model and depth where the header says: PNG, JPEG, GIF and BMP, such as `RGBA 8-bit` or `indexed, 256 colors`), and, for a photograph, one field for each EXIF entry that is text or a number, named as EXIF names it (`Make`, `Model`, `ExposureTime`, ...), up to 60. Location is `GPSLatitude` and `GPSLongitude` in signed decimal degrees (south and west are negative) and `GPSAltitude` in metres, so they can be compared; EXIF times are written as ISO times. Maker notes and entries with no name are left out. An image with no such header or EXIF has just the fields it has;
4. rewrites the tag in the note it is written in, from `path="..."` to `note="Title"`, as a save of that note.

The file on disk is not touched, and the image is not resized or recoded. An image in an included note is changed in that note, not in the note that includes it. An image of a file in a field, one made by a script, and one shown in the Files tab viewer have no such button (the viewer has its own, in the corner of the stage, which keeps the whole file: an image, or a Markdown file as a text note).

A Markdown file chosen in the Files tab is shown read-only in the viewer, by the same reader as a `text/markdown` note,
in pieces of about 200 KB of source cut at top-level blocks, the next added as the page is scrolled to its end. Link
definitions (`[x]: url`) anywhere in the file serve every piece. An image address that is a path (relative to the file's
folder, or absolute) to an image file is shown from there, and a missing one is a `span.image-missing` placeholder
reading "image not found"; other schemes (`data:`, `file:`) are not shown, as in a note.

## Links

A link is part of Rana, not of Coqui: any program that reads Rana reads links the same way. What a link's target
names (a note, a file, a page) is for the program to say; how a link is written and what it means is said here. The
cases in `spec/conformance/links.json` are part of this section: each is an input with the targets of its links, in
order, and the HTML it gives. Any implementation must give the same (Coqui's is checked by the test
`conformance_links`).

**Forms.** Three ways to write one link, all the same link:

- `[[Target]]`: the target, shown as itself.
- `[[Label|Target]]`: the label, which is inline markup, links to the target.
- `<link to="Target">Label</link>`, or `<link to="Target"/>` to show the target.

A label that is empty or only spaces shows the target.

**Targets.**

- Spaces at the start and end of a target are not part of it; spaces inside it are.
- A target is matched exactly, case and all: `[[dune]]` and `[[Dune]]` name different things.
- A target cannot hold `|`, `[`, `]`, `"` or a line break. Every other character may be in one.
- A target that starts with `http://`, `https://` or `mailto:`, in any case, is a web address. Any other target names
  a document, and the program reading the Rana says which.

**What is not a link.** Each of these is text, as typed, and is never an error:

- empty brackets, a second `|`, a bracket inside, a line break inside, or no closing `]]`;
- `\[[`: a backslash before the brackets;
- anything in code (backticks or `<code>`), in maths, or in a script.

**The link itself.** Reading a link gives its target and the span of the target in the source: the bytes that are
exactly the target, so a rename rewrites them and nothing else. A link to a document is drawn as
`<a data-target="Target">`, and a web address as `<a href="...">`.

**Resolving.** The program reading the Rana answers one question per target: is there such a document? A link to
one that is not there is still a link, drawn as missing; it is never an error, and it settles by itself once there is
one.

**`#` is an ordinary character** in a target, so titles such as `C#` and `Issue #42` can be linked to. Rana has no
links to a place in a document (a heading) for now. If they are wanted later, two ways were weighed, and either can
be added without breaking a link written today, since a target with no place in it keeps its meaning:

- a separator that titles are then not allowed to hold (for instance `[[Recipes > Soup]]`, with `>` forbidden in
  titles);
- `#` as the separator, with `\#` for a `#` that is part of the title (`[[C\#]]`, `[[C\##Generics]]`). This keeps `#`
  in titles at a cost: a backslash in a target becomes `\\`, a link's text is no longer exactly its target (renames,
  link checks and the conformance cases must undo the escapes), and `<link to>` needs the same rule.

## Links and renames

- A note is named by its exact, case-sensitive title.
- Links and transclusions are found by the parser, which records the span of each `to` / `note` value. Renaming a note rewrites exactly those values, in other notes and in field text.
- Links inside `code`, `script`, backticks and escapes are not links. (A title a script gives a call is followed by a rename, and is no link.)
- A title cannot contain `|`, `[`, `]`, `"` or a line break.
- **Deleting a note** removes its tags, fields, edges and dependency rows. Links to it from other notes stay as written and dangle (`dst_id` becomes null) and settle again when a note takes the title. The pages that looked it up by title or queried for it are rebuilt. A deleted built-in note leaves a mark in `app_data` (namespace `builtin`) so that it is not seeded again. `app_data` is the vault's private store for the app (`app_data.rs`): rows of `(namespace, key, value)` that no note, query, script or MCP client can read or write. See `docs/Hotkeys.rana`.
- **Clicks.** A link to a note opens it (a missing one starts it as a draft). A link to the web (`http`, `https` or `mailto`) opens in the default browser, through the opener plugin with only the open-url permission. The window never follows a link itself, so no link can navigate it away from the app. Any other link in a page does nothing. A middle click does nothing either.
- **Deep rename.** Links in a note's fields are found the same way and are edges like links in its content, so renaming a note rewrites the links in other notes' text and in their fields, and in its own fields. A title that a script, an `@(...)` or a Scheme note gives a call that takes a note is renamed too (`scheme_refs.rs`), and so is the `model` of a chat. Fields are always read as markup, whatever the note's type.

## Errors

Each is a line number and a message, shown above the note:

- a tag never closed
- `inline` or `whitespace` used as a tag name
- `link`, `image` or `transclude` missing its attribute
- a format opened but not closed in the same tag
- a list item more than one level deeper than the one before, or a chain that does not continue its parent
- tags nested more than 40 deep

## Not yet

- Scripts building views and input controls (only tags and `link` so far)
- Reads made by scripts counting as edges, and pages refreshing when what a script read changes
- Scripts writing to notes
- Attribute values other than strings
- Blocks (paragraphs, code) inside a list item; numbered-list start numbers
- Footnotes, horizontal rules, table cell spans

### Scripts

The scripts of a note run in one sandbox, with these names:

| Name | Meaning |
|---|---|
| `*self*` | The note in scope, as a note. Blank when there is none. In a transcluded note, that note |
| `(note "Title")` | The note with that exact title, or `#f` |
| `(note? x)` | Whether `x` is a note |
| `(note-title)`, `note-content`, `note-content-type`, `note-created`, `note-modified`, `note-tags`, `note-id`, `note-fields` | Properties. With no argument, of `*self*`; `(note-title n)` for another note |
| `(field :name)` | A property or field of `*self*`. `(field :name :note n)` for another note. Properties win over fields of the same name. A missing field is `#f` |
| `(def x 3)`, `(def (f x) ...)` | Short for `define` |

A script's value is a page when it is a node, or a list holding nodes, and text otherwise. As text: a string as itself (`Here`, not `"Here"`), anything else as Scheme writes it (`(1 2 3)`, `#true`).

A field keeps its type: a number is a number, a boolean a boolean, a time a `time-span` with `time-span-start` and `time-span-end`, several values a list. Times and properties are text for now.

### Queries

`(note-query *all-notes* :tag "anime" :sort :title)` is the list of notes that match, each a note like `*self*`. The first argument is the collection of notes to look at: `*all-notes*` for every note, or any list of notes, and the query looks only at those, in their order (a `:sort` replaces that order). With no collection it is `*all-notes*`, so `(note-query :tag "anime")` and `(note-query *all-notes* :tag "anime")` are the same. So one `note-query` can follow another: `(note-query (note-query *all-notes* :tag "anime") :field :year 1995)`. `*all-notes*` is only a source for `note-query`; it is not a list, and nothing is loaded until a `note-query` asks. It is sequential, not merged: `(note-query (note-query *all-notes* :limit 5) :tag "x")` filters the five notes the first found. Any list of notes will do as a source, and a query from a list returns up to 1000. One description of the query, `query.rs`, is compiled to one SQL statement; nothing narrows a list in memory by other rules.

| Keyword | Matches |
|---|---|
| `:tag "x"` | has the tag (repeat it to need several) |
| `:title "x"` | the title contains the text, any case |
| `:search "x y"` | every word starts a word in the title, content, a tag or a field, any order, case or accent (the full-text index the sidebar searches) |
| `:field :name value` | the field holds exactly this text, number or true/false, of that type: `:field :year 1995` does not match the text `1995` |
| `:above :name 3`, `:below :name 3` | a number field above or below |
| `:has :name` | has the field |
| `:linked-to "Title"` | links to that note |
| `:linked-from "Title"` | is linked from that note |
| `:sort :title`, `:modified`, `:created` | the order; `:title` by default |
| `:desc #t` | reverse the order |
| `:limit n` | at most n notes: 100 by default (as many as the source has, when there is one), never more than 1000 |

A field name is a keyword (`:year`) or a string. Values are always parameters, never SQL text, and `%` and `_` in `:title` are plain characters, and `:search` reads only the words it is given, never search syntax. Results carry their content, tags and fields, loaded together.

Not yet: a time condition using Allen relations; `or` and `not`.

### Dependencies

A page is built each time it is shown, so what it shows is always current. What needs keeping current is what other things read: the links a page's scripts make, which count as edges (kind `script`, kept apart from written links and never rewritten by a rename) and are seen by backlinks and by `:linked-to` / `:linked-from`.

While a page is built, what its scripts read is recorded in `note_dep`:
- `title`: a note looked up by title with `(note "Title")`, found or not. Transcluded and viewed notes are looked up the same way
- `query`: a query run by `note-query`, as its conditions alone. Each `note-query` in a chain is recorded on its own, since a note that stops matching an earlier select must still refresh the page

Only pages that ran a script have rows. Saving a note (the editor, and a bound input) then:
1. rebuilds that note's own page, replacing its rows and its script edges
2. finds every page that depends on what changed: a title the note had or has now, or a recorded query the note met or meets now (before and after the save, so entering and leaving both count)
3. rebuilds each of those pages, once. When a page's script edges changed, that counts as a change to it, so pages that query links are rebuilt too

At most 100 pages are rebuilt for one save. This runs in the save, after it is committed: a failure is logged and never undoes the save. A vault that predates this has no rows until each page is next saved.

### Defining tags

A note can make its own tags with `def-xml`, and use them in its prose and in its scripts:

```
<script>
(def-xml red-text
  :tag "red"
  :inline #t
  :renders %(span :style "color: red" _))
</script>

Red is <red>the text</red> now.
```

- `red-text` is the function: `(red-text "some text")` in a script gives the same nodes. The tag is `:tag "red"`, which is what `<red>` in prose looks for. They are separate names when `:tag` is given; without it the tag is `red-text`
- `:renders` is a function of the body: a list of the nodes between the tags, already read as markup (`**bold**` and nested tags included). Constructors take that list as content, so `%(span ... _)` is enough. What it gives must be built with the constructors, so the node writer's allowlist still applies
- Attributes written on the tag come after the body, as keywords: `<sized size="3">` calls the function with the body and `:size "3"`, so it needs `(lambda (kids . attrs) ...)`. A function of the body alone, given attributes, shows an error in place
- A tag name is lowercase letters, digits and hyphens, starting with a letter, and not a built-in tag or `inline`, `block`, `whitespace`
- A defined tag is a block by default, like the built-in ones: its body may hold blank lines and blocks. `:inline #t` makes it flow in the paragraph, for a tag used inside a sentence. The layout of a page is decided before its scripts run, so this is read from the name, the `:tag` and the `:inline` written in each `(def-xml` form in the note's text, not from running it
- The scripts of a note share one engine, made when the first runs and kept until the page is done: a `def` in one script is there in the scripts after it, and so is the function `def-xml` made (`red-text` above). A tag is expanded wherever the note's prose uses it. A script that outruns the limit (2 seconds) is stopped: Steel makes it fail at its next safepoint, the engine is let go, and the note's later scripts say they were stopped; the next page is not affected. A note whose scripts all define nothing runs them on a cheap shared engine
- Definitions belong to the note they are written in, including a note shown through `<transclude>`: its tags are its own, and the note that includes it cannot use them. A tag with no definition in the note is stripped and its body kept, as any unknown tag is
- Tags are expanded after all the note's scripts have run, so a tag may be used above its definition. Inside, innermost first
- A tag shown in a field (`<view field=...>`) is laid out as a block, since fields are read without the note's text; it is still expanded
- The element a defined tag makes gets the tag's name as a class (`<callout>` gives `<div class="callout">`), added to any class the function sets. A function that returns several nodes, or text, has nowhere to put it
- The definition itself shows nothing
- `:style '(:padding "1rem" :color "gray")` is optional: it writes the rule for the class the tag leaves, `.callout` for `:tag "callout"`, so `(def-xml callout :tag "callout" :renders %(div _) :style '(...))` and a separate `(def-css c :selector ".callout" :style '(...))` are the same. It is checked as `def-css` is, and the rule belongs to the note
- `:tag` is optional: without it the tag is the name as written, so `(def-xml callout ...)` is `<callout>` and `(def-xml callout-tag ...)` is `<callout-tag>`; `:tag "callout"` makes it `<callout>` again. The name must then be a tag name (lowercase letters, digits, hyphens). A mistake is an error where the script stands, and the page goes on
- `:renders` is optional. Without it the tag is the HTML element of its own name, if scripts can build one (`section`, `blockquote`, `figure`, ...; the formatting tags `em`, `strong`, `small`, `mark`, `sub`, `sup`, `del` and `ins` are built in, so they cannot be defined), and otherwise a `div`, or a `span` with `:inline #t`. Attributes on the tag go to that element, and one it does not have is an error in place. `(def-xml note-box :tag "section")` is the same as `:renders %(section _)`

### The journal

`journal(date?)` gives the note for a day: the one in the vault titled `@:/journal/YYYY/MM/DD` (`:journal` is today by the local clock, `:journal YYYY-MM-DD` is a day; anything else is an error that says how to write it), or when there is none the prefab (a new id, that title, the tag `Journal`, and `# <Month> <d> <yyyy>`, a blank line and `<interstitial-log date="YYYY-MM-DD"/>`, so that a past day shows its log without the box) with `saved: false`. The window shows an unsaved prefab and does not save it while title, text, tags and fields are as the prefab made them; the first entry saves it.

The window replaces the log’s `input[data-log-note]` with a three-line CodeMirror editor using the note editor’s Rana and Scheme grammars, syntax highlighting and core editing extensions, without a toolbar. Enter submits an entry; Shift+Enter inserts a newline. Under each time the window adds two buttons, which the backend's HTML does not have: live mode, and plain Rana text. In the first row they set the mode of the box; in an entry's row, which carries `data-log-entry` (the field) and `data-log-entry-note`, they open the entry in its place. What is being written is kept when the page is drawn again.

`log_entry(note_id, text)` reads the clock here (never in the page) and adds the text to the field named for the minute: a new field, or after the text already in it, with a blank line between, or a single newline when both the last line there and the new text are list items (so a list goes on). Empty text is refused. `set_log_entry(note_id, field, was, text)` writes an entry again: it is refused when the field's text is no longer `was`, and empty text removes the field. `set_field_task(note_id, field, at, done)` ticks the box at byte `at` of the field's text; the boxes of an entry carry `data-task-note`, `data-task-field` and `data-task-at` (the position in the field's text), and a position that is no box any more is refused. All three save the note with `write_note_refreshing`. The field names are the data: the log shows any field named like a time, so a field added in the field editor is an entry.

### Draft scripts

`<script draft>` is a script whose result is text for the note, to be kept once. Its page is the text the script made, as
note text, in a box (`div.draft`, with a `pre.draft-text`); a script that gives text shows it as it is. When there is text
and the note is known, the box carries `data-draft-at` (where the opening tag is in the source), `data-bake-at` (the
same) and `data-bake-note`, and the window adds the button. `bake_script(note_id, at)` finds the draft at `at` in the
parse (`Parsed.drafts`: the opening tag, where the closing tag ends, whether it is `disabled`), builds the page the way a
reader's is built (the note's earlier scripts have run), takes the text from that draft's box, and saves the note with the
opening tag now `<script draft disabled>` and `\n\n` and the text after the closing tag. A `disabled` script does not run
and shows nothing. The draft must start its line and end its line, so the text goes under it; a position that is no
draft any more, a draft already disabled, and a draft with no text are refused, and nothing changes.

The text of a page is written by `markup/print.rs`, the other direction of the parser. It writes what a note can say
(`h1`-`h6`, `p`, `blockquote`, `ul`/`ol` and nested lists with their task boxes, `dl` as `:` / `::` lines, tables with a head and per-column
alignment, `strong`, `em`, `del`, underline, `code`, `a` as `[[Label|Target]]`, `hr`), escapes the text it writes
(`\* \_ \~ \` \< \|` always, `\[` before `[`, `\&` before an entity, `\-` before `-` or `>`, `\.` for `...`, `\#`
`\>` `\+` at the start of a paragraph line, `\=` at the start of a cell), and then **reads its own text back with the
parser**: the page it makes must equal the page that was given, both put in the parser's form (fragments flattened,
text joined, block edges trimmed, a table as head and body, no task positions). When it does not, nothing is written and
the error says where the two differ. Anything else (`div`, `span` with attributes, `br`, `pre`, a class, a line break
in a cell or a heading, a blank line in a paragraph) is refused by name. The table is lined up by `align_table`.

### Styling a note's tags

```
<script>
(def-css callout-css
  :selector ".callout"
  :style '(:padding "1rem"
           :border "1px solid blue"
           :font-weight 300))
</script>
```

- `:selector` is written as CSS writes it, and is not changed: `"small"` styles every `<small>`, `".callout"` the elements a `callout` tag leaves (or any element given `:class "callout"`), `"ul > li"` the items of a list. Allowed: element names, `.class`, `#id`, `*`, the pseudo-classes `:hover :focus :active :first-child :last-child :only-child :first-of-type :last-of-type :empty :checked :disabled`, a space (descendant), `>` (child), and `,` for a list. Not allowed: attribute selectors, `+` and `~`, functions such as `:not()`, and pseudo-elements; a selector outside this is an error where the script stands. `:style` is a quoted list of CSS properties, each with a value in quotes (or a number). A property may also be written beside `:selector` as `:padding "1rem"`. They are checked against the same list as `:style`; a property or value that list refuses is an error where the script stands, and the rule is not made
- The rules belong to the note they are written in. The page of a note that has rules is wrapped in a marker, and the rules reach only inside it, and stop at the marker of another note nested in it (a `<transclude>` of a note with rules of its own keeps its own). A note included without rules of its own is inside the host's marker, so the host's rules reach it
- Rules are written as a `<style>` the node writer makes itself from the checked rules; a note cannot write CSS text. Rules need a web view with CSS `@scope`
- Rules shared by every note (a note marked `coqui:global-style-decl`) are an idea, not built, like global definitions below

### Highlighting in the editor

The editor colours a note of type Rana with Lezer grammars in `ui/lang/`: `markup.grammar` for the markup and `scheme.grammar` for the dialect. The Scheme grammar is used inside `<script>` bodies, and the inside of a bold, italic, underline or struck span is read again so formats nest. `markup-tokens.js` holds what patterns cannot say: marks that depend on the start of the line, formats that need a closer, raw bodies that end at their closing tag. It is a second, simpler reading of the markup, only for colour: the Rust parser decides what a note means. After a change to a `.grammar` file, run `pnpm grammar`; the generated `*-parser.js` files are committed. A script's parentheses are coloured by depth, and the editor has a WYSIWYG mode that draws the blocks that are done (docs/How WYSIWYG mode works.rana); where a block ends is asked of the Rust parser (`open_block_with`), never of these grammars.

### Scripts and JavaScript

Nothing in a script can call JavaScript: Steel runs in Rust, and the only host functions it has are the ones listed here (`*self*`, `note`, `field`, `note-query`, `notes->table`, `time-format`, the constructors, `def-xml`, `def-css`, `format`, `time-format`). None reaches the web view. Separately, the node writer refuses a `javascript:` address in an `href` or `src`, so a page a script builds cannot carry one for a reader to click.

### Global definitions (idea, not built)

A note with the field `coqui:global-script-decl` set to `true` would share its definitions: its `def-xml` tags and its `def`s become available to other notes' prose and scripts. Until then every definition stays in its own note.

### Lining up a table

`note::format_note` (the formatter, Alt Alt) rewrites each table of the note's own text (`Parsed.tables`, top-level only: a
table in a quote or list was cut out of the source and has no exact place in it) so that every column is as wide as its
widest cell (display width, wide characters counting two), cells are padded as the column is aligned (`---:` on the left,
`:---:` both sides, otherwise on the right), and the separator row is redrawn with its colons. Cell text, the number of
cells in a row, and so the page, do not change; running it again changes nothing. It does this in the same press that
toggles the symbols of scripts.

### Table formulas

A body cell (not a header cell) whose text starts with `=` holds a Scheme expression, worked out in the resolve pass
(`markup/sheet.rs`) in the note's script engine and shown in the cell as its answer, with the formula as the `title` and the
classes `formula` (and `error` when it failed, the message being the cell's text). The parser marks such cells with
`data-formula` and the table with `data-sheet`; the pass removes both. One closing `=` after the expression is allowed
(`= (fold + 0 B) =`). A cell that begins `\=` is text.

Names: `A1` is a column's letters (one or two) and a row's number, the header being row 1 (a table with no header starts
at row 1); `A1:B3` is a block; a single capital letter, `B`, is every number below the header in that column. Only upper
case names a cell or column, and a name in a string or a comment is left alone. These are rewritten to calls of
`__ref`, `__range` and `__column` on the table, which is given to the expression as data (`__t`), so a formula is a
pure expression: one that defines a name is refused. `COL` takes a header's name (compared by its letters and digits,
lower-cased) and `:begin` / `:end` rows. `SUM`, `AVG`, `MIN`, `MAX`, `COUNT` take numbers and lists of numbers and are
case-insensitive.

Values: a cell's text is a number when it is only digits, a sign, a point, an exponent and commas (`1,234.5`); an empty
cell is 0 as a single cell and nothing in a list; text where a number is needed is an error naming the cell (`A3 is
text, not a number: n/a`). A column (`B`, `COL`) leaves formula cells out; a cell or block that names one uses its answer,
working out first what it needs, and a formula that comes back to itself is `circular reference`. Answers that are
numbers are shown without a `.0` and to ten places at most. An answer that is neither a number nor text is an error.

### Tables from notes

```
(notes->table (note-query :tag "anime")
              :fields '(:title "Title" :created "Created" :studio))
```

The first argument is a list of notes. The result is a `table` with a header row and one row per note.

| Option | |
|---|---|
| `:fields` | Required. A quoted list of keys. A key is a keyword: a property (`:title`, `:content`, `:created`, `:modified`, `:id`, `:tags`, `:content-type`) or the name of a field. A key may be followed by a label in quotes; with none, the label is the key Title-cased (`:doesnt-exist` is `Doesnt Exist`) |
| `:header #f` | Leave the header row out |
| `:empty-message "text"` | Shown, as a paragraph, instead of the table when there are no rows. With none, an empty table is shown |
| `:on-cell f` | `f` is called for each cell with the row number (from 1, in the order shown), the column (a keyword) and the raw value, which is `#f` for a field the note lacks. What it returns is the cell: text, a number, or nodes. The data is not changed. So that handing the value back (`(lambda (row col data) data)`) always works, a returned `#f` is a blank cell, `#t` is `true`, a time field is its start as ISO text, and a list of plain values is joined with commas; a list with a node in it is nodes. To show a field that is `false` you must return the text yourself, since a missing field and a `false` one are both `#f` here |
| `:sort key` | The order the rows start in: `:year`, or `'(:year :desc)`. Numbers compare as numbers, text without regard to case, times by their start. A note without the field comes last, whichever way the rest run. Without it, the rows keep the order they were given |

- A cell shows the value as `<view field="...">` does by default: text as markup, a number and a time as typed, so a time is its ISO text. A note that lacks the field has a blank cell, but one whose field is `false` shows `false`. `:tags` shows the tags joined with commas
- A list of keywords is written with a quote: `'(:title :created)`. Without it Steel reads `(:title :created)` as a call, and says that a keyword is not a function
- The rows are notes, so the query that makes them is what the page depends on. A table of anything else is built with the constructors and `map`

### Formatting values

`(format kind "text" values...)`: the first argument says what is formatted, then the text with its directives, then the values.

`(format :string "%d items, %.2f total, %s" 3 4.5 "ok")` fills in the text as printf does: `%d` a whole number, `%f` a number (6 decimals unless `%.2f` says), `%s` any value (text as itself, anything else as Scheme writes it), `%%` a percent sign. Flags `-` (left), `0` (zero fill), `+` and space (sign), then a width and a precision, so `%05d` gives `-0042` and `%.2s` keeps two characters. Too few or too many values, a value of the wrong kind (`%d` of `2.5`), an unknown directive, a `%` at the end and a width past 1000 are errors where the call is.

`(format :time "%A %-d %B %Y" v)` writes one time, below. `(time-format v "%A %-d %B %Y")` is the same call with the time first, and stays.

### Writing times

`(format :time "%A %-d %B %Y" v)` writes a time as `strftime` does: `%Y %m %d %H %M %S`, `%A` and `%a` (day), `%B` and `%b` (month), `%-d` (no leading zero), `%Z` (zone name), and the rest of jiff's set. It is for `:on-cell`, or anywhere a script shows a time:

```
(notes->table notes :fields '(:title :created)
  :on-cell (lambda (row col v)
             (if (equal? col :created) (format :time "%A %-d %B %Y" v) v)))
```

- `v` is text such as `2026-11-09T14:30:00Z` (what `:created`, `:modified` and `note-created` give), a bare date or a date and time (`2026-11-09`, `2026-11-09T14:30`), or a time field, which is formatted at its start. `(time-format (time-span-end v) ...)` formats its end
- `:zone` goes after the time. It is `"local"` (the default), `"UTC"`, or a name such as `"Europe/Paris"`. Stored times are UTC, and the zone is only how they are written. A bare date or a date and time with no zone is read in the zone asked for
- `#f`, which is what `:on-cell` is given for a field a note lacks, gives blank text
- Anything else that is not a time, an unknown zone, a bad format and an unknown option are errors where the call is

### Building pages

A script builds a page with one function per allowed tag, and `link`:

```
(ul (map (lambda (n) (li (link (note-title n) :to (note-title n)))) notes))
(table (tr (th "Drug") (th "Dose")) (tr (td (field :title)) (td (field :dose))))
(a :href "https://example.org" :class "ext" "a web link")
```

- `h1`-`h6`, `p`, `div`, `span`, `section`, `article`, `ul`, `ol`, `li`, `dl`, `dt`, `dd`, `table`, `thead`, `tbody`, `tr`, `th`, `td`, `a`, `img`, `strong`, `em`, `code`, `pre`, `blockquote`, `sub`, `sup`, `small`, `mark`, `del`, `ins`, `br`, `hr`, `details`, `summary`, `figure`, `figcaption`. Not `input`, `select`, `option`, `textarea`, `label`: controls come from `<input>`
- A keyword and its value is an attribute (`:class "x"`; `#t` makes a bare one such as `:open #t`, `#f` leaves it out). Everything else is content: text, numbers, nodes, or lists of these, so `(ul (map ...))` works
- Each constructor checks its tag and attributes when called: an unknown attribute, an `on...` handler, a `javascript:` address or content in a void tag is an error at that call
- `(link "label" :to "Title")` is a note link, marked found or missing like a written one; an `http`, `https` or `mailto` address makes a web link. The label defaults to the target
- Text is always escaped. A script can make at most 50,000 nodes
- A link a script makes is an edge of its page, kept in step by the dependency table (see Dependencies)

### Script dialect

Keywords are written `:title`; Steel's own `#:title` also works. `%(body)` is a function of one argument, `_`: `(map %(+ _ 1) xs)` is `(map (lambda (_) (+ _ 1)) xs)`. They nest, and each `_` belongs to the nearest `%(`. `%` only starts one at the front of a word and before a round bracket, so `50%(x)`, a lone `%` and `%[` are unchanged. `src-tauri/src/dialect.rs` rewrites the source before Steel reads it, touching only code: strings, comments (`;`, `#| |#`) and character literals such as `#\:` are copied as they are, and a `:` inside a word (`a:b`) is left alone. Lines never move, so an error's line number still points at the script as written.

**Templates.** `@{text ${expr}}` is markup with values in it (`dialect_template.rs` reads it, `markup/literal.rs` makes the nodes). The text is read as markup first, with a mark for each value, and the values are put in as nodes, so a value is never read as markup. Where only text can go (an attribute, a link's target) the value's text is put in before the read, with what would end it hidden; in code that runs (a table formula) it is an error. `(def (name param [param default]) ... @{...} ...)` at the top of a script also defines the tag `<name>`: it is called with its attributes as keywords, its body is `_`, and it is inline when every template in it is one paragraph. A tag's nodes may hold other tags, views and scripts, which are expanded; a tag inside what it shows itself is an error.

**Symbols.** The reader takes each symbol as the word it stands for, whole words only:

| Word | Symbol |
|---|---|
| `lambda` | `λ` |
| `->` | `→` |
| `<=` | `≤` |
| `>=` | `≥` |
| `!=` | `≠` |
| `sqrt` | `√` |

In the editor, **Alt, Alt** (two quick presses, like Esc Esc) changes the text: if any code in the note's scripts still has a plain word from the table, every one becomes its symbol, and when none is left every symbol goes back to its word. So the same chord toggles, and toggling twice gives back exactly what was written. Only the code of `<script>` bodies changes: prose, strings, comments, characters, and scripts shown inside `<code>` or backticks are left alone. `string->symbol` and `lambda-list` are not touched. The table is `SYMBOLS` in `dialect.rs`, used by both the reader and the chord.

Wishlist, not built: more rewrites of the same kind. They read the script as a list structure, so strings and comments are skipped, and `,@` is left alone.

- `(macro (name args...) body)` becomes `(define-syntax name (syntax-rules () ((_ args...) body)))`

## Implementation

`src-tauri/src/markup/`, one job per file:

| File | Job |
|---|---|
| `mod.rs` | Public API (`parse_full`, `parse`), the error and link types, the shared parse state |
| `tag.rs` | Reading an opening tag, its attributes, and where its body ends |
| `views.rs` | The tag registry and each built-in tag's view |
| `block.rs` | Headings, quotes, paragraphs, and handing off to lists, tables and block tags |
| `list.rs`, `table.rs` | Lists, pipe tables |
| `inline.rs` | Formats, escapes, code spans, inline tags, delimiter pairing |
| `passes.rs` | Transclusion expansion and link marking, run on the finished tree |
| `../pages.rs` | The pages of included notes, kept so that a note included many times (or a page shown again) runs the included note's scripts once. Nothing is kept past any change to the vault, or a minute, or a change to the included note's text; what building the page read still counts for the page that includes it. A page with a loop error in it is not kept |
| `tests.rs` | Parser tests, including that every built-in tag is in the guide and this spec |

The pipeline: **source text, parse (a node tree plus links and errors), expand transclusions, mark which links resolve, write HTML.** Only the last step produces HTML, and it is the one place with allowlists (`node.rs`). `note.rs::render_page` runs the passes against the vault.

The writer leaves out an element that adds nothing, so a script or a tag does not have to be careful about wrappers: a `span` with no attributes written (it has no look of its own), a `div` with none that is the only child of its parent, and an `em`, `mark`, `del` or `ins` inside or directly around one of its own kind. `strong`, `small`, `sub` and `sup` compound when nested, so they stay. An element with a class, an id, a kept style or any `data-` or `aria-` attribute is something, and stays. A style rule that selects a bare `span` or `div` by name would therefore find fewer of them: select by class.

To add a built-in tag: add one entry to `REGISTRY` in `views.rs` (layout, raw or void, and its view function), then add an example to the guide and a row to the table above. A test fails until both exist.

## Decided for scripts (not built)

- **Evaluation and transclusion are one recursive walk that carries scope.** Evaluating note A runs its scripts with `self = A`. On a `transclude`, the walk loads B, parses it, evaluates it with `self = B`, and splices the result in. Today's expansion pass becomes this walk.
- **Computed links count as edges.** A link a script produces (such as `(link "x")`) is a backlink target like a written one. So edges come from the evaluated page, not only from the source text.
- **Written and computed edges are kept apart** (`kind` on the edge row). A rename rewrites written links in the source. A computed link has no source text to rewrite, so it is rebuilt the next time the note is evaluated.
- **Computed edges refresh when a change is saved, never while typing.** Once the save commits, the change is propagated: every note that depends on the changed note is re-evaluated and its computed edges rebuilt. While a note is evaluated, the walk records every read it makes at any depth (notes transcluded or loaded, queries run), so a note that reads B, which reads C, also has C in its own record. Saving C therefore finds both notes directly, with no graph to walk. A re-evaluation can change edges but not saved text, so it does not trigger further saves. Built as `note_dep` beside the edge table (see Dependencies).
- **Open:** how a query dependency is recorded, since "everything tagged x" depends on notes that don't exist yet. The simple answer is to re-evaluate every note that ran any query whenever any note is saved, which is correct but costs more as a vault grows.

### Optimizations

Not built. Measured on the dev profile with dependencies optimized; measure again before and after.

- **One cloned engine for a whole refresh.** Saving a note refreshes every page that depends on it (`deps.rs`, up to 100), and each refresh clones its own engine: about 5 ms a page, so about 0.5 s to refresh 100 pages, inside the save (B-019). One engine cloned once for the whole refresh, with each page's scripts run in turn, should cut most of that. Each page would still need its own session, so that definitions stay within a note.
- **Build the engines for different notes in parallel.** A page that includes several notes that define something (`def`, `def-xml`, `def-css`) needs an engine for each, and only one is kept ready, so they are built one after another on demand: about 37 ms a note (5 notes in a chain took 185 ms). The notes a page includes are known from its text before its scripts run, so their engines could be started together. The page cache already makes the second view of each note free; this is for the first.

**HTML's formatting tags.** `h1` to `h6`, `p`, `span`, `div`, `section`, `article`, `aside`, `header`, `footer`, `main`, `blockquote`, `figure`, `figcaption`,
`details`, `summary`, `ul`, `ol`, `li`, `dl`, `dt`, `dd`, `pre`, `br` and `hr` are built in, and each is the element a script builds with `(tag ...)`: `<h1 class="x">hi</h1>` and `(h1 "hi" :class "x")` give the
same page (a test checks this for each). A note cannot define one of them with `def-xml`. Not included: `a` and `img` (use `link` and `image`), the table tags (a table is
written with pipes), and the form controls.
