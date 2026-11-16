# Coqui UI Styles & Themes (`text/css` + `coqui:theme`)

Coqui supports custom CSS themes stored directly as notes in your vault.

## How it works

1. **Content type (`text/css` / `CSS`):** Tells Coqui the note contains CSS. Plain `text/css` notes render as code when viewed and do **not** affect the app's appearance on their own.
2. **Theme registration (`coqui:theme`):** Adding a field named `coqui:theme` with value `true` marks a `text/css` note as an available UI theme.
3. **Activation (`@:/settings`):** Open the **Settings** tab in the sidebar and choose your theme from the **Theme** dropdown (stored as `ui.theme` on `@:/settings`). Select **Default** to use **Coqui Default**, the light theme note the app seeds into every vault (`@:/ui/styles/coqui-default`, source in [examples/coqui-default.css](examples/coqui-default.css)). **Coqui Dark** ([examples/coqui-dark.css](examples/coqui-dark.css)) is the same theme with dark tokens, a separate note you choose in the same dropdown. **Tomorrow Day** and **Tomorrow Night** ([examples/tomorrow-day.css](examples/tomorrow-day.css), [examples/tomorrow-night.css](examples/tomorrow-night.css)) use Chris Kempson's Tomorrow palette. None of them follows the system light/dark setting. [examples/brutalist.css](examples/brutalist.css) (Raw Telemetry) is a second kind of example: a hand-written theme that restyles the app and every widget in a flat, hard-shadow style; it is seeded as **Raw Telemetry** (`@:/ui/styles/raw-telemetry`).
4. **Live reload:** Whenever you save the currently active theme note, Coqui immediately updates `<style id="coqui-theme">` in the page without restarting.

---

## Creating a theme note

1. Create a new note (e.g. `Warm Paper`).
2. Set its **Content Type** to `CSS` (`text/css`).
3. Add a field:
   - **Name:** `coqui:theme`
   - **Value:** `true`
4. Write your CSS in the note body and save (`Cmd+S` / `Ctrl+S`).
5. Open **Settings** -> **Theme** -> select `Warm Paper` -> **Save**.

---

## Cascade & CSS Variables

Coqui's built-in stylesheet ([ui/layout.css](ui/layout.css)) is organized into CSS cascade layers:

```css
@layer reset, base, themes, components, utilities;
```

Your active theme note is injected unlayered into `<style id="coqui-theme">`, which means your rules naturally take precedence over `@layer` rules in `layout.css` without needing `!important`.

### Built-in semantic tokens (`:root`)

You can override the built-in semantic color variables in `:root` (or `[data-theme="light"]` / `[data-theme="dark"]`) to re-skin the whole app cleanly:

| Variable | Default (`Canvas` / `CanvasText`) | Role |
|---|---|---|
| `--bg-surface` | `Canvas` | App and note background |
| `--text-main` | `CanvasText` | Primary text |
| `--text-muted` | `color-mix(in srgb, var(--text-main) 55%, transparent)` | Secondary labels, hints, muted text |
| `--border-strong` | `var(--text-main)` | Primary pane borders |
| `--border-subtle` | `color-mix(in srgb, var(--text-main) 35%, transparent)` | Input and card borders |
| `--border-faint` | `color-mix(in srgb, var(--text-main) 20%, transparent)` | Dividers and hairlines |
| `--bg-hatch` | `color-mix(in srgb, var(--text-main) 12%, transparent)` | Subtle fills and badges |
| `--shadow-popup` | `0 4px 16px color-mix(...)` | Dialog and popup shadows |
| `--color-danger` | `#b00020` (dark: `#ef4444`) | Errors and destructive actions |
| `--color-danger-bright` | `#b00` (dark: `#ef4444`) | Highlighted error text |

Font variables (`--font-system`, `--font-baseline`, `--font-mono`, and their `-size`, `-line-height`, `-weight`, `-smoothing` variants) come from three **font-setting notes**: `@:/ui/fonts/system`, `/baseline` and `/mono`. Each carries the `font-setting` tag, a `role` field, and the fields `font.family`, `font.size`, `font.line-height`, `font.weight` (and `font.smoothing` on the fixed-width one). **Settings** edits them, and so can you. A field left empty sets nothing, so the theme's `--font-sans` (or `--font-monospace-default` for fixed width) shows through. A theme can set the same variables itself; a font-setting field that is filled in wins over the theme.

---

## The default theme is the example

[examples/coqui-default.css](examples/coqui-default.css) is the default theme and the reference for writing your own. It is
an ordinary note: tokens first (surfaces, ink, four status kinds), then type, chrome, reading styles, the built-in widgets
(`callout`, `banner`, `badge`, `pill`, `kbd`, `stat`, `progress`, `spoiler`, `tabs`, `card`, `well`, `toc`, `backlinks`) Copy it, rename it, add `coqui:theme = true`, and change what you like. If you delete it, no theme is applied until you pick one.

Every shipped theme shares everything below its token block, so a theme is its tokens: surfaces and ink (`--bg-surface`,
`--text-main`, the `--border-*`), `--accent` and `--on-accent` (the mark of "you are here": the mode pill, and the open note in the sidebar, whose fill and edge are `--current-bg` and `--current-border`, derived from the accent unless set), `--on-status`, the four status kinds as an edge color and an `-ink` for text
(`--status-info`, `--status-info-ink`, and so on), and the editor's syntax colors, `--syn-heading`, `--syn-keyword`,
`--syn-string`, `--syn-number`, `--syn-tag`, `--syn-attr`, `--syn-prop`, `--syn-accent`, `--syn-comment` and `--syn-punct`.
Widgets read `--k` (edge and fill) and `--ki` (text) from those, so a theme restyles every callout and badge by changing the
tokens. A theme that sets none of the `--syn-*` tokens keeps the editor's built-in colors, which suit a light page.

## A smaller example

```css
/* Title: Warm Paper
 * Type:  CSS (text/css)
 * Field: coqui:theme = true
 */

:root {
  --bg-surface: #f7f3ea;
  --text-main: #24211c;
  --text-muted: #6e675c;
  --border-strong: #c8bfb0;
  --border-subtle: #dcd4c6;
  --border-faint: #e8e1d5;
  --bg-hatch: #ede7da;
}

aside {
  background: #f1ece1;
}

blockquote {
  border-left: 3px solid var(--border-strong);
  padding-left: 0.9em;
  color: var(--text-muted);
}

code,
pre {
  background: var(--bg-hatch);
  border-radius: 4px;
}

button {
  border-radius: 4px;
}

button:hover {
  background: var(--bg-hatch);
}
```

---

## Tips

- **Keep snippets inert:** Want to store CSS snippets or experiment without showing them in Settings? Leave out `coqui:theme` (or set it to `false`).
- **Target note content vs. app chrome:** Bare element selectors (`aside`, `button`, `blockquote`) apply everywhere. If you want a rule to apply only to rendered note content, scope it under `#note-view` (e.g. `#note-view aside { ... }`).
- **Multiple themes:** You can keep as many `text/css` + `coqui:theme = true` notes in your vault as you like and switch between them in **Settings**.
