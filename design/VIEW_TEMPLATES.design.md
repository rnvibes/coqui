# View templates (proposal)

A view template draws a note's page through another note, chosen by what the note is (its tags, its type, its
fields), so many notes of one kind share one layout and none of them repeats it. It is what TiddlyWiki does with its
view-template cascade, written the Coqui way. Nothing here is built yet. Written 2026-12-12.

## Today

| Want                                       | How it is done now                                                          |
|--------------------------------------------|-----------------------------------------------------------------------------|
| a note that new notes start as             | a note of type Template (`coqui:creates`, `{name}` inputs): built           |
| one note shown inside another              | `<transclude note="…"/>`, `{{Note}}`, `{{Note::field}}`: built              |
| a layout given a note to show              | `{{Card\|who=Vegeta}}`, and `Card` reads `(param :who)`: built, by hand     |
| a layout shared as a tag                   | `def` / `def-xml` in a Scheme library, `@(require …)` per note: built       |
| every note with tag `recipe` laid out alike | not possible: each note has to ask for it                                   |

What is missing is the last row: a note picking up its layout from what it is, with no line in it that asks.

## What it is not

- **Not the interface.** The interface is the app's own and is not configured with notes ([UI](UI.design.md), decided
  28 November 2026). A view template changes what the page area shows for a note. The note's header, its footer, the
  toolbar, the sidebar and Settings stay in code.
- **Not a Template.** A Template is what a note *starts as*, copied once. A view template is how a note is *shown*,
  read every time, and copies nothing into the note.
- **Not TiddlyWiki's whole family of cascades.** There is one: the page. No editor template, tag-pill template or
  story template.

## Behaviour

### A view template is a `def` tag applied to the whole note

A tag made with `def` already takes its attributes as parameters and its body as `${_}`. A view template is the same
thing, given the shown note: its fields are the parameters, and its rendered text is `_`.

```
; the note "recipe-view", type Scheme
(def (recipe-view servings time) @{
  : Serves ${servings}, ready in ${time}
  ${_}
  Source: {{*host*::source}}
})
```

A recipe note holds only its own fields and its prose. Shown, it is drawn as `<recipe-view servings="4" time="20 min">`
around its own page.

- A field the template names and the note lacks is `#f`, as an attribute not given is today.
- `_` is the note's page, already drawn: its scripts have run, as its own, before the template runs.
- The template runs as itself: its own engine copy, its own `def-css` rules (which reach `_` only as an included note's
  would), the same limits (2 seconds, 50,000 nodes), and drawing never acts.

### `*self*` and `*host*` (leaning)

Text means what it says wherever it is drawn. `*self*`, `{{::field}}` and `<view field="…"/>` are the note the text
is written in, as today: inside a template's text, that is the template. The note being drawn is `*host*`, a second
name beside `*self*`, and it needs no new syntax, since the short form already takes a note before the `::`:

| Written in a template      | Means                                   |
|----------------------------|-----------------------------------------|
| `${servings}`              | the shown note's field, as a parameter  |
| `{{*host*::servings}}`     | the shown note's field, not a parameter |
| `(field 'servings *host*)`  | the same, in Scheme                     |
| `{{::servings}}`           | the template's own field                |

- **Why.** Read alone, a note says what each line means. If `{{::servings}}` followed the shown note, the same line
  would mean the template's field when the template is opened and the recipe's when it draws one, which nobody learns
  until it bites. It also keeps transclusion as it is: an included note runs as itself.
- **Mostly parameters.** A template gets the shown note's fields as parameters, as a `def` tag gets its attributes, so
  `*host*` is for a field it did not name.
- **With nothing hosting**, `*host*` is `*self*`: opened on its own, a template shows its own fields, the example it
  is, as a Template does. In a note's own text, shown as itself, the two are the same note.
- **Transclusion too.** In a transcluded note, `*host*` is the note that includes it (wishlist item 18), one level up,
  not the page at the top.

### Choosing the template

A rule is a query, written as data, not a function:

```
'(:tag "recipe")
'(:type "chat")
'(:field "status" "open")
```

Rust matches the rules against the note being shown, in the same query language as `note-query`, saved views and the
sidebar (wishlist item 16). Scheme runs only for the template that wins, never to decide which one.

The order is:

1. **The note says.** A field `coqui:view` naming a template uses that one. `coqui:view: none` is the note drawn as
   itself.
2. **One rule matches.** That template.
3. **None match.** The note drawn as itself, as today.
4. **More than one matches, and the note says nothing.** The note is drawn as itself, with a notice above it naming
   each template that matched and how to choose (`coqui:view`). Nothing is chosen silently, as with "one tag, one
   library" today, where two libraries giving one tag is an error naming both.

A template is never drawn through a template, so a template note is always shown as itself.

### Seeing it

- **The footer says it.** A note shown through a template says which one in its footer, as a link to the template.
- **One way to see the note bare.** A control in the footer (and a command, `:bare`?) shows the note without its
  template for as long as it is open. Nothing is stored.
- **The editor is the note's own text.** Source mode never shows the template. WYSIWYG mode draws the template's
  parts around the text as a transclusion is drawn, not editable, and only the note's own text is edited.

### Mistakes

| What happened                          | What you see                                                       |
|----------------------------------------|--------------------------------------------------------------------|
| the template fails or runs too long    | the error where the template would be, and the note's own page under it |
| `coqui:view` names a note that is not there | a notice naming it, and the note drawn as itself              |
| two rules match                        | a notice naming both, and the note drawn as itself                 |
| a rule is not a query                  | an error on the template note, which applies nowhere until fixed   |

A mistake in a template never stops a note from being read or written.

### Who sees what

- A template reads the shown note as the page's audience may: a locked note stays locked, and MCP or a chat that may
  not read a note does not see it through a template.
- `content`, as MCP and the chat get it, is the note's source text, not the template's page. A view template changes
  only what is drawn.
- Export draws a note as if no unexported note existed (How to use notes, *What is in it*), so a template that was not
  exported does not apply there. Whether export should offer to take a note's template along is open.

## Build

- **Matching** (`src-tauri/src/note/render.rs`, before `resolve`): read the rules once per vault generation, as global
  scripts are read (`ConnVault::global_scripts`), and match the shown note with `query.rs`. The result is the template
  id or nothing.
- **Drawing**: build the note's page as today, then draw the template as a `def` tag call whose attributes are the
  note's fields and whose body is that page. The page cache (`pages.rs`) keeps the template's page by template, note
  and the note's text.
- **`*host*`** (`script.rs`, beside `*self*`; the `*self*` case of the `{{Note::field}}` reader): the note drawing this
  text, or `*self*` when none is. Wishlist item 18 wrote it `(host)`; a name beside `*self*` fits the short form. The
  same binding serves transclusion.
- **Dependencies** (`deps.rs`): a page drawn through a template has read the template note, and the template's own
  reads count as the page's, so saving the template redraws every note it shows, within `MAX_REFRESHES`.
- **Footer** (`ui/note-footer.js`): the template's name and the bare toggle.

## Stages

1. `*host*` and `${_}`-as-page for transclusion alone. Useful already: `{{recipe-view}}` written by hand in a note.
2. `coqui:view` on the note: a template chosen by the note, no rules yet.
3. Rules, the conflict notice, the footer and the bare toggle.
4. WYSIWYG drawing the template around the text it edits.

## To check before building

- `GlobalScripts` already holds `tags` and `styles` from `coqui:global-script-decl` notes, while How to use tags says
  rules shared by every note do not exist yet. Which is current decides whether option A below is one step or two.
- Global scripts are evaluated with `NoVault` so they cannot bake in vault data (CONCERNS.md). Rules are data and need
  no vault, so they fit that, but the template's page must be built per audience, not shared across audiences in the
  cache.
- The cost of matching every rule on every page drawn, with a vault of thousands of notes and tens of rules. Tag and
  type rules are one indexed lookup; field rules may not be.
- What a calendar, a chat, a REPL or a PDF reference shown through a template should do. Probably: only notes of type
  Note (`text/vnd.coqui`) take a view template at all.

## Decisions to make

1. **Where a rule lives.**
   - A. In a global script declaration: `(def-view recipe-view :when '(:tag "recipe"))`. Every rule is in one place,
     and the same opening gives vault-wide `def-css`.
   - B. On the template note itself, as a field: `coqui:shows: (:tag "recipe")`, the way `coqui:creates` says what a
     Template makes. The template is one note, and reading it says what it is for. (Leaning.)
2. **What `{{::field}}` means inside a template.** Leaning: the template's own field, as everywhere, with the shown
   note as `*host*` (see *`*self*` and `*host*`*). The other way, `::` following the shown note, is what a template
   author wants more often, at the cost of one line meaning two things depending on who draws it.
3. **Several matches.** The notice proposed above, or an order the user sets (TiddlyWiki's way), or the most specific
   rule wins (a field rule over a tag rule over a type rule).
4. **Should a Template and a view template be one note?** A recipe Template that makes recipes could also show them,
   so a kind of note is defined once. It joins two ideas the docs keep apart.
