# Coqui Sidebar Trees (`@:/ui/sidebar/notes`)

Coqui lets you organize the **Notes** tab in the left sidebar into custom, nested groups using a Scheme-based specification note.

## Setup

1. Create (or edit) a note with the exact title:
   ```text
   @:/ui/sidebar/notes
   ```
2. Set its **Content Type** to `System` (`vnd.note-system`).
3. Write your sidebar specification in the note body and save (`Cmd+S` / `Ctrl+S`).

If `@:/ui/sidebar/notes` does not exist or is blank, Coqui defaults to `(:all)` (a flat list of all notes).

---

## Top-Level Structure

The sidebar body is evaluated as Scheme and returns a list of top-level entries.

### `(:all ...)`

Includes the built-in **All** group followed by any custom groups inside it:

```scheme
(:all
  (@notes :tag "note")
  (@reading :tag "reading"))
```

If you omit `:all` and write a list of groups directly, only your custom groups are shown.

You can also place `(define ...)` bindings above `(:all ...)` and reference them inside your groups:

```scheme
(define active-tag "project")

(:all
  (@projects :tag active-tag))
```

---

## Group Forms

### 1. Query shorthand: `(@name ...)`

`(@name ...)` creates a sidebar group named `name` and runs a note query to populate it:

```scheme
(@annotations :tag "annotation" :has :bibtex-title)
```

Supported query filters:
- `:tag "tag-name"` — notes with the given tag
- `:has :field-name` — notes that have the given field
- `:starts-with "prefix"` — notes whose title starts with `"prefix"`
- `:ends-with "suffix"` — notes whose title ends with `"suffix"`
- `:notes '("Title A" "Title B")` — explicit list of note titles (missing titles are ignored)
- `:sort :title` — sort matched notes by title

You can also pass a boolean query expression:

```scheme
(@combo '(or (:tag "saiyans") (:ends-with ".png")) :sort :title)
```

Or combine clauses with `q:and`, `q:or`, and `q:not`:

```scheme
(@general-nursing
  (q:and '(:tag "nursing") (q:not '(:tag "cardiology")))
  :sort :title)
```

### 2. Explicit Scheme group: `(:name ...)`

`(:name ...)` lets you pass any Scheme expression that evaluates to a list of notes (for example via `select-notes` or `(@ ...)`):

```scheme
(:saiyans :icon "fire" (select-notes :tag "saiyans"))
```

### 3. Icons: `:icon "name"`

Both `(@name ...)` and `(:name ...)` accept `:icon "phosphor-icon-name"` to show an icon next to the group label:

```scheme
(@pinned :icon "star" :notes '("Inbox" "Today"))
```

---

## Nested Subgroups

You can nest child groups inside any parent group. An empty group can use `nil` when it only serves as a folder or placeholder:

```scheme
(:all
  (@nursing :tag "nursing"
    (@cardiology :tag "cardiology")
    (@neurology nil))
  (@system :starts-with "@:/")
  (@images :ends-with ".png"))
```

---

## Complete Example

```scheme
(define draft-tag "draft")

(:all
  (@pinned :icon "star" :notes '("Home" "Scratchpad"))
  (@research :icon "book-open" :tag "research"
    (@citations :tag "annotation" :has :bibtex-title)
    (@drafts :tag draft-tag :sort :title))
  (@media :icon "image" '(or (:ends-with ".png") (:ends-with ".jpg")))
  (@config :icon "gear" :starts-with "@:/"))
```

If an expression in `@:/ui/sidebar/notes` fails to parse or evaluate, Coqui reports the error instead of silently dropping your sidebar config.
