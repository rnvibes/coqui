# Coqui UI Styles & Themes (`text/css` + `coqui:theme`)

Coqui supports custom CSS themes stored directly as notes in your vault.

## How it works

1. **Content type (`text/css` / `CSS`):** Tells Coqui the note contains CSS. Plain `text/css` notes render as code when viewed and do **not** affect the app's appearance on their own.
2. **Theme registration (`coqui:theme`):** Adding a field named `coqui:theme` with value `true` marks a `text/css` note as an available UI theme.
3. **Activation (`@:/settings`):** Open the **Settings** tab in the sidebar and choose your theme from the **Theme** dropdown (stored as `ui.theme` on `@:/settings`). Select **Default** to revert to the built-in styling.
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

Font variables (`--font-system`, `--font-baseline`, `--font-mono`, and their `-size`, `-line-height`, `-weight`, `-smoothing` variants) are managed by **Settings**, though theme CSS can reference or override them too.

---

## Example Theme Note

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
