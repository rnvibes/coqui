# How to use tags

Everything in a note beyond prose and a few marks is a **tag**. This page covers the tag syntax,
every built-in tag, making your own tags, and styling. For the basics of writing see
[How to use notes](How%20to%20use%20notes.md); for scripts, which can define tags, see [How to use scripts](How%20to%20use%20scripts.md).

## Writing a tag

```
<name attribute="value" other='value' bare=value flag>body</name>
<name attribute="value"/>
```

- A tag opens only when `<` is followed straight away by a letter. So `x < y` and `a <= 10` are plain text, and so is a `<` with no closing `>`.
- A name is letters, digits and hyphens. An attribute value is in double quotes, single quotes, or bare. A name on its own is a **flag**.
- A closing tag has the same name and may have spaces before the `>`. Tags of the same name nest.
- A tag with no body ends with a slash: `<image path="…"/>`.
- A tag that is never closed is listed as an error above the note, and the note still shows.
- To show a tag as text, put a backslash before the `<`, or use backticks.

### Block or inline

A tag stands on its own lines (**block**) unless it flows inside a sentence (**inline**).
Add the flag `inline` or `block` to a tag to choose the other way:

```coqui
Written <em>inline</em>, in a sentence.

<em block>On its own line.</em>
```

`link`, `image`, `input`, `view`, `math` and the formatting tags (below) flow by default;
`script` is a block (add `inline` to flow). A
block tag at the start of a line is a block; in the middle of a line it splits the
paragraph.

### Spaces and line breaks

By default one line break after the opening tag and one before the closing tag are dropped.
Add the flag `whitespace` to keep every space and line break in the body:

```coqui
<poetry whitespace>
    Two roads diverged in a yellow wood,
    And sorry I could not travel both
</poetry>
```

### Tags with no meaning yet

A tag Coqui does not know, and that the note has not defined (see below), is not an error: the
tag and its attributes are dropped and its body is shown. So a note stays readable if a tag
goes missing.

## Built-in tags

| Tag                                                                                                                                                                 | Attributes                                      | Shows                                                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `link`                                                                                                                                                              | `to`                                            | a link to a note or a web address                                                                                                                                                                                                                                                                                                                                                                      |
| `image`                                                                                                                                                             | `src`, `path` or `note`, `alt`                  | an image: from the web, a file on disk, or a note                                                                                                                                                                                                                                                                                                                                                      |
| `audio`                                                                                                                                                             | `path`                                          | an audio player                                                                                                                                                                                                                                                                                                                                                                                        |
| `video`                                                                                                                                                             | `path`                                          | a video player                                                                                                                                                                                                                                                                                                                                                                                         |
| `code`                                                                                                                                                              | `lang`, `highlight`, `inline`                   | code, exactly as typed, coloured if `lang` is a language that is known                                                                                                                                                                                                                                                                                                                                 |
| `math`                                                                                                                                                              | `block`                                         | a formula, typeset                                                                                                                                                                                                                                                                                                                                                                                     |
| `script`                                                                                                                                                            |                                                 | runs a program: see [How to use scripts](How%20to%20use%20scripts.md)                                                                                                                                                                                                                                                                                                                                  |
| `hr`                                                                                                                                                                | `class`, `style`                                | a horizontal rule: `<hr />`, or a line of `---`                                                                                                                                                                                                                                                                                                                                                        |
| `interstitial-log`                                                                                                                                                  | none                                            | the log of the note's `hh:mm` fields, as a table with a box to log the next entry: `<interstitial-log/>`, `<interstitial-log sort="descending"/>` for the latest first, `<interstitial-log disabled/>` for the entries without the box, `<interstitial-log date="2026-11-13"/>` to switch itself off on any other day, and `disabled="false"` to keep the box regardless (see the journal in NOTES.md) |
| `view`                                                                                                                                                              | `note`, `field`, `format`, `digits`             | another note's page or a field's value, read-only                                                                                                                                                                                                                                                                                                                                                      |
| `input`                                                                                                                                                             | `bind`, `type`, …                               | a control for a field of a note                                                                                                                                                                                                                                                                                                                                                                        |
| `citation`                                                                                                                                                          | `note`, `format`, `inline`, `narrative`, `page` | a reference, cited in APA 7, MLA 9, Chicago or BibTeX                                                                                                                                                                                                                                                                                                                                                  |
| `view`                                                                                                                                                              | `note`, `field`, `format`                       | a value, read-only                                                                                                                                                                                                                                                                                                                                                                                     |
| `em` `strong` `small` `mark` `sub` `sup` `del` `ins`                                                                                                                | `class`, `style`, `title`                       | text styling                                                                                                                                                                                                                                                                                                                                                                                           |
| `h1` to `h6` `p` `span` `br` `pre` `div` `section` `article` `aside` `header` `footer` `main` `blockquote` `figure` `figcaption` `details` `summary` `ul` `ol` `li` | `class`, `style`, `title`                       | HTML's formatting tags: `<h1>hi</h1>` is the same as `(h1 "hi")` in a script                                                                                                                                                                                                                                                                                                                           |

### link

The short form is `[[Title]]`, or `[[Label|Title]]`. It makes the same link as the tag below, and is read the same way for renames and backlinks.

`<link to="Title"/>` links to the note with that exact title. The body is the label; with
none, the target is shown. `to` can be a web address (`http`, `https`) or `mailto:`.
A link to a note that does not exist shows in italics and starts that note when clicked.

```coqui
<link to="How to write a note">the guide</link>
<link to="https://example.org">a website</link>
```

### image

`<image path="~/Pictures/diagram.png" alt="A diagram"/>` is a file on your computer. `title` works too, and so do
`width` and `height`, which are CSS: `width="300"` is 300 pixels, and `width="50%"`, `height="12rem"`, `height="40vh"`,
`width="auto"` or `width="calc(100% - 2rem)"` are what they say. Give one and the other follows the picture's shape;
give both and it is drawn at that size. They work the same on `<image note="…"/>`. Nothing is shown from the web, so there is no `src`: a picture from a website is saved, and kept
in the vault as a note.

`<image note="diagram.png"/>` shows an image kept in the vault as a note, by its title. It is a link to that note, so
renaming the note renames it here too. To make one from a file, point at the image in View: a button appears
in its upper right corner (only for `path`, and only in a note's own text). Pressing it keeps a copy of the image in
the vault as a note named after the file and tagged with its extension (`png`, `gif`, `bmp`...), with a field
`coqui:captured-path` recording where it came from (its `created` time is when), and fields for what the image says of
itself: `width`, `height`, `colorscale` and, for a photograph, its EXIF as fields, such as `Make`,
`DateTimeOriginal`, and where it was taken (`GPSLatitude`, `GPSLongitude`, in decimal degrees).
The tag changes to `note=`.

An image note's fields say how it is shown: `caption` is the `alt` text (the note's title when it has none) and the tooltip shown when you hover the image, and
`description` is the `aria-label` for screen readers. Both are read as plain text. An `alt="…"` on the tag itself
wins over the caption. Images over 10 MB are refused.
Give `path` or `src`, not both. The note keeps the path as written, so if the file moves or the
note is opened on another computer, the image shows an error instead.

### audio and video

`<audio path="~/Music/take1.mp3"/>` and `<video path="~/Movies/clip.mp4" width="480"/>` show a
player for a file on your computer. `loop` and `muted` are flags: `<video path="..." loop muted/>`.
In the editor, typing a `path` that starts with `/` or `~/` lists the files and folders that fit; Tab (or
Enter) takes the highlighted one, and a folder is followed by `/` and its own list.
Only `path` works; there is no `src`.

### code

The body is shown exactly as typed; nothing in it is a mark or a tag, and it ends at the first
`</code>`. `lang="scheme"` names the language, and `inline` puts it in a sentence.

A fence does the same on lines of its own: three or more backticks and the language, the code, and a line of as many backticks. It makes the same block as `<code lang="scheme">`, and a longer fence can hold a shorter one.

````coqui
```scheme
(define (square x) (* x x))
```
````

```coqui
<code lang="scheme">
(define (square x) (* x x))
</code>
```

### math

TeX, typeset in the page. The body is exactly as typed, so `_`, `*` and `\` mean what TeX
means by them. Inline by default; `block` makes a display equation on its own line.

```coqui
The area is <math>A = \pi r^2</math>, and the sum:

<math block>
\sum_{i=1}^{n} i = \frac{n(n+1)}{2}
</math>
```

### input

An input is a control for a property or field of a note. Changing it saves that value, then
redraws the page. It works while you read the note, not while you edit it.

```
<input bind="dose"/>
<input bind="dose" type="slider" min="0" max="10"/>
<input bind="status" type="dropdown" options="open, done, blocked"/>
<input bind="title"/>
<input note="Dose table" bind="dose"/>
```

- `bind` is `title`, `content`, or the name of a field. `created`, `modified` and `id` are shown but cannot be changed.
- `note` names another note; the default is the note you are in. Naming a note is a link: a rename updates it.
- The control follows what the field holds. The default is shown first:

| The field is   | `type`                                                                                                                           |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| a number       | **`number`**, `slider` (or `range`, needs `min` and `max`, `step`), `dropdown`, `radio`                                          |
| true or false  | **`checkbox`**, `switch`                                                                                                         |
| a date or time | **`date`**, `time`, `datetime` (or `datetime-local`), chosen by what it holds                                                    |
| text           | **`text`**, `textarea` (with `rows`), `search`, `email`, `url`, `tel`, `password`, `color`, `month`, `week`, `dropdown`, `radio` |

`dropdown` and `radio` need `options="a, b, c"`. A control that doesn't fit the field's kind
is an error beside it, and the usual control is shown. A field that doesn't exist yet takes
its kind from the control you choose. `placeholder`, `pattern`, `minlength`, `maxlength` and
`required` work as in HTML, and the browser checks them before saving. Not available:
`file`, `hidden` and buttons.

### view

The short form is `{{Note::field}}`:

| Written                                | Shows                                                |
| -------------------------------------- | ---------------------------------------------------- |
| `{{Dose table}}`                       | that note's content                                  |
| `{{Dose table::notes}}`                | a field of it                                        |
| `{{::dose}}`                           | a field of this note; the same as `{{*self*::dose}}` |
| `{{Soup::time\|servings=4, unit=min}}` | a field of it, given parameters                      |

A parameter has a name and a value. The note it is given to reads it in Scheme, `(param :servings)`, as text, or `#f` when it
was not given: `@(or (param :servings) "2")`. Parameters go to that note alone, and not to the notes it shows in turn. A value
ends at the next `,` or at `}}`; put one that holds `,` `|` or `}}` in quotes, `{{Soup|note="hot, not boiling"}}`. Write
`\{{` for the braces themselves; in code and math they are only text. In a chat's
post or system prompt it is the text of the note or the field, for the model to read, unless the model may not read that
note. A title that holds `::` or a brace needs the tag:

`<view field="dose"/>` shows a value without letting you change it. Give `note`, `field`, or
both; with only `note` it shows that note's text. `field` may also be `type` or `tags`, which every note has.

```
Dose: <view field="dose"/> mg
<view note="Dose table"/>
<view note="Dose table" field="notes" block/>
```

`field` is a field name or one of `title`, `content`, `created`, `modified`, `id`. Text that is
markup is read as markup. A view flows in the sentence; add `block` for the whole page.
`format` changes how a value is shown:

| The value is   | `format`                                                | Shows                                                                      |
| -------------- | ------------------------------------------------------- | -------------------------------------------------------------------------- |
| text           | `markup` (default), `plain`, `code`                     | read as markup, exactly as typed, or monospace                             |
| a number       | `plain` (default), `fixed`, `percent`                   | as stored; rounded to `digits` places (2); times 100 with `%` (`digits` 0) |
| true or false  | `plain` (default), `yesno`, `check`                     | as stored; yes or no; ☑ or ☐                                               |
| a date or time | `iso` (default), `date`, `time`, `datetime`, `relative` | as stored; local date, time or both; "3 days ago"                          |

`<view field="dose" format="fixed" digits="1"/>`

### citation

`<citation note="jaynes2003"/>` cites the reference note `jaynes2003` (see the reference template in
[How to use notes](How%20to%20use%20notes.md)): its entry in a reference list, with the title leading back to the note.

```coqui
As <citation note="jaynes2003" narrative/> argues, probability is logic.
The rule holds <citation note="jaynes2003" inline page="98"/>.

<citation note="jaynes2003"/>
<citation note="jaynes2003" format="mla9"/>
```

| Attribute   | Says                                                                                          |
| ----------- | --------------------------------------------------------------------------------------------- |
| `format`    | the style: `apa7` (the default), `mla9`, `chicago` (author-date), `chicago-notes` or `bibtex` |
| `inline`    | the in-text citation: `(Jaynes, 2003)`                                                        |
| `narrative` | the form that runs in a sentence: `Jaynes (2003)`                                             |
| `page`      | where in the work: `98`, `98-99`, or anything else as written (`chap. 3`)                     |

The same reference reads in any style, so changing `format` is all it takes to change styles. Text
inside the tag is shown under the entry, as what you made of it. A reference missing a field is cited
without it: APA names an entry with no author by its title, and with no year as `n.d.`.

### Formatting tags

`em`, `strong`, `small`, `mark`, `sub`, `sup`, `del` and `ins` give the element of that name
around their text. They flow in a sentence, nest with each other and with `**marks**`, and
cost nothing to use.

```coqui
H<sub>2</sub>O, x<sup>2</sup>, <mark>marked</mark>, <del>old</del> <ins>new</ins>,
<small>fine print</small>, and <em>emphasis with <strong>strength</strong></em>.
```

They take `class`, `style` and `title`: `<mark style="color: red">text</mark>`. A note cannot
redefine them.

## Making your own tags

There are two ways, both written in a script:

| Write                         | When                                                                                        |
| ----------------------------- | ------------------------------------------------------------------------------------------- |
| `(def (name args) @{markup})` | you can write what the tag shows as markup, with blanks to fill in. See *A tag from markup* |
| `(def-xml name)`              | the tag is a box to style, or a function builds what it shows                               |

`def-xml` defines a tag for **that note**:

```coqui
<script>
(def-xml callout)
</script>

<callout>
Remember this.

It can hold several paragraphs.
</callout>
```

Now `<callout>` shows a box of its own (a `div`). The definition shows nothing, a tag may be
used above its definition, and it belongs to the note: an included note's tags are its own,
and the note that includes it cannot use them.

| Option          | Does                                                                                                                                                                                                                                                               |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `:tag "name"`   | Optional: the tag is the name you gave the definition (`(def-xml callout)` is `<callout>`, `(def-xml callout-tag)` is `<callout-tag>`), and `:tag` says another. Lowercase letters, digits, hyphens. Not a built-in tag, and not `inline`, `block` or `whitespace` |
| `:inline #t`    | the tag flows in a sentence. Without it, it is a block                                                                                                                                                                                                             |
| `:renders f`    | what the tag looks like. Optional: see below                                                                                                                                                                                                                       |
| `:style '(...)` | a style for the tag. See Styling                                                                                                                                                                                                                                   |

**Without `:renders`**, the tag becomes the HTML element of its own name when there is one
(`section`, `blockquote`, `figure`, `details`, …), and otherwise a `div`, or a `span` if it is
`:inline`. Attributes written on the tag go to that element, and one the element does not
have is an error where it is used.

**With `:renders`**, you give a function of the tag's body. `_` stands for the body, already
read as markup, so `**bold**` and nested tags in it work:

```coqui
<script>
(def-xml red-text :tag "red" :inline #t
  :renders %(span :style "color: red" _))
</script>

Plain text and <red>red text with **bold**</red>.
```

To use attributes, take them after the body as keywords:

```
(def-xml sized :tag "sized" :inline #t
  :renders (lambda (kids . attrs) (span :class (cadr attrs) kids)))
```

`<sized size="3">x</sized>` calls it with the body and `:size "3"`.

**Class.** Every element a defined tag makes also gets the tag's name as a class, so
`<callout>` is `<div class="callout">`. That is what styles select.

**Wrappers that add nothing are dropped.** A `span` or `div` with no class, style or other
attribute has no look of its own, so it is left out when the page is written:
`%(span (em _))` gives just the `<em>`. A style rule that selects `span` or `div` by name
will not find these; select by class.

### A tag from markup: `(def (name args) @{...})`

Often it is shorter to write what the tag shows as markup. The name and the attributes go together in parentheses, the
markup goes in `@{...}`, and `${...}` is where a value goes:

```coqui
<script>
(def (dose drug amount [route "by mouth"]) @{**${drug}** ${amount}, _${route}_})
</script>

Give <dose drug="Ibuprofen" amount="400 mg"/>, then <dose drug="Morphine" amount="2 mg" route="IV"/>.
```

- `drug` and `amount` are attributes the tag must have. `[route "by mouth"]` can be left out, and is then `by mouth`.
- The name is **inside** the parentheses, unlike `def-xml` and `def-css`. `(def dose @{...})` makes no tag.
- Markup of one paragraph flows in a sentence, as here. Anything more is a block.

What is between the tag's start and end is `${_}`:

```coqui
<script>
(def (complaint badge title) @{
  : <badge>${badge}</badge> ${title}
  :: ${_}
})
</script>

<complaint badge="ADD" title="A new feature">Whatever is here.</complaint>
```

It is a function too, so a script can call it: `@(dose "Ibuprofen" "400 mg")` shows what the tag does.

**In more than one note.** Put the `def` in a note of type Scheme, and name it in a `provide`:

```
; the note my-tags, type Scheme
(provide dose)
(def (dose drug amount [route "by mouth"]) @{**${drug}** ${amount}, _${route}_})
```

A note that has `@(require "my-tags")` in it can use `<dose>`.

All the rules are under *Markup in Scheme* in [How to use scripts](How%20to%20use%20scripts.md).

## Styling

### The `style` attribute

Any tag or script-built element may have `style="…"`. Coqui keeps standard CSS properties that
style the element itself:

- **Text:** `color`, `font-family`, `font-size`, `font-style`, `font-weight`, `line-height`, `letter-spacing`, `text-align`, `text-decoration`, `text-shadow`, `text-transform`, `white-space`, `list-style`, and the like.
- **Boxes:** `display`, `width`, `height`, `min-*`, `max-*`, `margin`, `padding`, `border` (and its sides, `border-radius`), `outline`, `box-shadow`, `background`, `background-color`, `opacity`, `overflow`.
- **Layout:** flexbox, grid, columns, tables (`flex`, `gap`, `justify-content`, `align-items`, `grid-template-columns`, `table-layout`, …).
- **Values** may use colours (`#a00`, `rgb()`, `hsl()`), `calc`, `min`, `max`, `clamp` and gradients.

Not kept, and dropped from the style without an error:

- Vendor prefixes (`-webkit-…`), custom properties (`--x`), `!important`, `var()`, comments.
- Anything that loads something: `url()`, `content`, `cursor`, `filter`, `mask`.
- Anything that moves an element out of the page or over the app: `position`, `top`/`left`, `z-index`, `float`, `transform`.

The rest of the declarations in the same style still apply.

### Style rules: `def-css`

`def-css` writes a rule for the note, with a selector written as in CSS:

```coqui
<script>
(def-xml callout :tag "callout")
(def-css callout-css
  :selector ".callout"
  :style '(:padding "1rem"
           :border "1px solid blue"
           :font-family "monospace"))
(def-css small-css :selector "small" :color "gray")
</script>

<callout>
A boxed note, and <small>grey fine print</small> in it.
</callout>
```

- `:selector` is used as written. Allowed: element names (`small`), `.class`, `#id`, `*`, the pseudo-classes `:hover :focus :active :first-child :last-child :only-child :first-of-type :last-of-type :empty :checked :disabled`, a space (descendant), `>` (child), and `,` for a list: `"ul > li.done, td.hot:hover"`.
- Not allowed: attribute selectors, `+` and `~`, `:not()` and other functions, pseudo-elements. An unsupported selector is an error where the script stands.
- The properties go in `:style '(…)`, a quoted list of keywords and values, or directly beside `:selector` (`:color "gray"`). They are checked like the `style` attribute. A property the page does not allow is an error, and no rule is made.
- A rule applies **only inside its own note's page**. A note you include with `transclude` has its own rules, which stay inside it, and your rules do not reach into it when it has rules of its own. An included note with none sits inside yours, so your rules reach it.
- Rules shared by every note do not exist yet.
- Rules need a web view that supports CSS `@scope`, which current macOS does.

### A tag and its style in one go

Give `def-xml` a `:style`, and it writes the rule for its own class:

```coqui
<script>
(def-xml tip :tag "tip" :style '(:color "teal" :font-style "italic"))
</script>

<tip>
Drink water.
</tip>
```

That is the same as a `def-css` with `:selector ".tip"`.

## Mistakes

| What happened                                 | What you see                                          |
| --------------------------------------------- | ----------------------------------------------------- |
| a tag was never closed                        | listed above the note, with its line number           |
| `link`, `image` or `transclude` has no target | an error where it stands, and the rest still shows    |
| `def-xml` for a built-in name                 | "`small` is a built-in tag" where the script stands   |
| a bad `def-css` selector or property          | an error naming it, and no rule                       |
| `input` control doesn't fit the field         | an error beside the control, with the usual one shown |
| a note includes itself                        | an error in that place                                |
