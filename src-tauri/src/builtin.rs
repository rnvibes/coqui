//! Notes that ship with the app. Each is seeded into a vault as an ordinary
//! note with a fixed id, only when it is missing: the user's edits are never
//! overwritten, and renaming it does not bring the original back.

use rusqlite::{Connection, OptionalExtension};
use tauri::State;

use crate::note::{write_note, FieldIn, NoteIn};

pub struct Builtin {
    pub id: &'static str,
    pub title: &'static str,
    pub content: &'static str,
    /// A MIME type from `content_type::ALL`.
    pub content_type: &'static str,
    /// Fields the note starts with, as (name, text).
    pub fields: &'static [(&'static str, &'static str)],
    /// Tags the note starts with.
    pub tags: &'static [&'static str],
}

/// The tag that marks a note as a font setting.
pub const FONT_SETTING_TAG: &str = "font-setting";

/// The icon a shipped note (title `@:/...`) shows in the sidebar unless it names its own: `at` is the fallback for a note of
/// no particular kind, a template and a style sheet have their own.
pub const SYSTEM_ICON: &str = "icon:at";
pub const TEMPLATE_ICON: &str = "icon:file-dashed";
pub const CSS_ICON: &str = "icon:palette";

/// The default `coqui:system-icon` of a shipped note, by its type.
pub fn default_system_icon(content_type: &str) -> &'static str {
    if crate::content_type::is_template(content_type) {
        TEMPLATE_ICON
    } else if content_type == crate::content_type::CSS {
        CSS_ICON
    } else {
        SYSTEM_ICON
    }
}
/// The field that sets a system note's icon. Only a note with a `builtin:` id is read for it (see `list_notes_in`), so
/// the `icon` field stays an ordinary one, and a user's note cannot pass itself off as a system note.
pub const SYSTEM_ICON_FIELD: &str = "coqui:system-icon";

pub const BUILTINS: &[Builtin] = &[
    Builtin {
        id: "builtin:how-to-write",
        title: "How to write a note",
        content: include_str!("../../examples/how-to-write.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[],
    },
    Builtin {
        id: "builtin:how-to-write-scheme",
        title: "How to write scheme",
        content: include_str!("../../examples/how-to-write-scheme.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[],
    },
    Builtin {
        id: "builtin:settings",
        title: "@:/settings",
        content: include_str!("../../examples/settings.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[("coqui:system", "setting"), ("label", "Settings"), ("ui.theme", "@:/ui/styles/tomorrow-day"), ("ui.sidebar-icon-size", "24")],
        tags: &[],
    },
    // The Notes tab of the sidebar: groups for what most note apps offer. Without this note the tab is a flat list.
    // What a new chat starts as. `New chat` clones it (see template.rs), so editing it sets the model and the
    // parameters every later chat begins with. The values are the shipped ones, as in `llm::open_chat_in`.
    Builtin {
        id: "builtin:template-chat",
        title: "@:/template/chat",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[
            ("coqui:system", "template"),
            ("label", "Chat Template"),
            ("coqui:creates", crate::content_type::LLM),
            ("coqui:title", "(string-append \"Chat \" (format :time \"%Y-%m-%d-%H:%M\" now))"),
            ("icon", "icon:chat-dots"),
            // every field a chat reads, as `llm::CHAT_FIELDS` (a test holds them the same); a blank one is the model's own
            (crate::llm::FIELD_MODEL, ""),
            (crate::llm::FIELD_SYSTEM_PROMPT, crate::llm::DEFAULT_SYSTEM_PROMPT),
            (crate::llm::FIELD_THINKING, "on"),
            (crate::llm::FIELD_SHELL, "off"),
            (crate::llm::FIELD_TOOL_ROUNDS, "8"),
            (crate::llm::FIELD_REASONING_EFFORT, ""),
            (crate::llm::FIELD_THINKING_BUDGET, ""),
            (crate::llm::FIELD_SAVE_THOUGHTS, ""),
            (crate::llm::FIELD_MMPROJ, ""),
            (crate::llm::FIELD_CONTEXT_WINDOW, ""),
            (crate::llm::FIELD_MAX_TOKENS, ""),
            ("temperature", ""),
            ("top-p", ""),
            ("top-k", ""),
            ("min-p", ""),
            ("repeat-penalty", ""),
            ("frequency-penalty", ""),
            ("presence-penalty", ""),
            ("typical-p", ""),
            ("seed", ""),
        ],
        tags: &[crate::template::TEMPLATE_TAG, "llm"],
    },
    // What a new REPL starts as (see repl_note.rs). `prompt` is what is printed before an input: text, or Scheme if it
    // starts with `(`. `prelude` is Scheme that runs before every input; a definition that works at the prompt is added to
    // it. Any other field you add is a variable of that name in every input.
    Builtin {
        id: "builtin:template-repl",
        title: "@:/template/repl",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[
            ("coqui:system", "template"),
            ("label", "REPL Template"),
            ("coqui:creates", crate::content_type::REPL),
            ("coqui:title", "(string-append \"REPL \" (format :time \"%Y-%m-%d-%H:%M\" now))"),
            ("icon", "icon:terminal"),
            ("prompt", "rana> "),
            ("prelude", "; Scheme that runs before every input. A definition typed at the prompt is added here."),
        ],
        tags: &[crate::template::TEMPLATE_TAG],
    },
    // The notes the app makes for you, each a template you can edit: what a new one starts as. `{name}` is filled in by
    // the app when it makes the note (see template.rs); a `{word}` it does not know is left as written.
    // An annotation: a quote from a file, tagged with the reference it came from (or the file's name).
    Builtin {
        id: "builtin:template-annotation",
        title: "@:/template/annotation",
        content: "{quote}",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Annotation Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:book-open-text"), ("coqui:captured-path", "{path}")],
        tags: &[crate::template::TEMPLATE_TAG, "annotation", "{reference}"],
    },
    // A reference: the bibliographic entry of a file, filled in from the file's metadata. Notes tagged `bibtex` are
    // references; annotations name them by title. The entry's BibTeX fields (`author`, `year`, `bibtex-title`, ...) are
    // added to whatever this says, so it holds only how a reference starts: its body, its tags, fields of your own.
    Builtin {
        id: "builtin:template-reference",
        title: "@:/template/reference",
        content: "{table}",
        content_type: crate::content_type::TEMPLATE,
        fields: &[
            ("coqui:system", "template"),
            ("label", "Reference Template"),
            ("coqui:creates", crate::content_type::NOTE),
            ("coqui:captured-path", "{path}"),
            ("entrytype", "{entrytype}"),
        ],
        tags: &[crate::template::TEMPLATE_TAG, "bibtex"],
    },
    // A day of the journal. Its title is made by `:journal` (`YYYY/MM/DD`).
    Builtin {
        id: "builtin:template-journal",
        title: "@:/template/journal",
        content: "# {heading}\n\n<interstitial-log date=\"{date}\"/>\n",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Journal Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:notebook")],
        tags: &[crate::template::TEMPLATE_TAG, "Journal"],
    },
    // An event on the calendar: the day it was made on goes in `scheduled`.
    Builtin {
        id: "builtin:template-event",
        title: "@:/template/event",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Event Template"), ("coqui:creates", crate::content_type::NOTE), ("scheduled", "{date}"), ("every", ""), ("until", "")],
        tags: &[crate::template::TEMPLATE_TAG],
    },
    // A feed to read: its address goes in `url`, and the bar under the note fetches it (see feed.rs). The items it brings
    // are notes of their own, tagged `feed-item`.
    Builtin {
        id: "builtin:template-feed",
        title: "@:/template/feed",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Feed Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:rss"), ("url", "")],
        tags: &[crate::template::TEMPLATE_TAG, "feed"],
    },
    // One font setting. Empty fields mean "use the theme's font" (`--font-sans`, or `--font-monospace-default` for the
    // fixed-width one). The page finds these by the `font-setting` tag and reads the role from the `role` field.
    Builtin {
        id: "builtin:font-system",
        title: "@:/ui/fonts/system",
        content: include_str!("../../examples/font-system.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[("coqui:system", "font"), ("role", "system"), ("label", "System Font"), ("coqui:system-icon", "icon:text-aa")],
        tags: &[FONT_SETTING_TAG],
    },
    // One font setting. Empty fields mean "use the theme's font" (`--font-sans`, or `--font-monospace-default` for the
    // fixed-width one). The page finds these by the `font-setting` tag and reads the role from the `role` field.
    Builtin {
        id: "builtin:font-baseline",
        title: "@:/ui/fonts/baseline",
        content: include_str!("../../examples/font-baseline.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[("coqui:system", "font"), ("role", "baseline"), ("label", "Baseline Font"), ("coqui:system-icon", "icon:text-aa")],
        tags: &[FONT_SETTING_TAG],
    },
    // One font setting. Empty fields mean "use the theme's font" (`--font-sans`, or `--font-monospace-default` for the
    // fixed-width one). The page finds these by the `font-setting` tag and reads the role from the `role` field.
    Builtin {
        id: "builtin:font-mono",
        title: "@:/ui/fonts/mono",
        content: include_str!("../../examples/font-mono.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[("coqui:system", "font"), ("role", "mono"), ("label", "Fixed Width Font"), ("coqui:system-icon", "icon:text-aa")],
        tags: &[FONT_SETTING_TAG],
    },
    // Folio and Folio Night: the default pair, set for reading (a serif body, soft ink, every text color at 4.5:1 or more).
    Builtin {
        id: "builtin:theme-folio",
        title: "@:/ui/styles/folio",
        content: include_str!("../../examples/folio.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Folio")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-folio-night",
        title: "@:/ui/styles/folio-night",
        content: include_str!("../../examples/folio-night.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Folio Night")],
        tags: &[],
    },
    // The default theme, light: a `text/css` note marked `coqui:theme`. The page uses it when no other theme is chosen
    // (`DEFAULT_THEME` in ui/settings.js is this title).
    Builtin {
        id: "builtin:theme-default",
        title: "@:/ui/styles/coqui-default",
        content: include_str!("../../examples/coqui-default.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Coqui Default")],
        tags: &[],
    },
    // The dark counterpart: the same widgets and type, dark tokens. Chosen in Settings -> Theme.
    Builtin {
        id: "builtin:theme-dark",
        title: "@:/ui/styles/coqui-dark",
        content: include_str!("../../examples/coqui-dark.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Coqui Dark")],
        tags: &[],
    },
    // Tomorrow, after Chris Kempson's palette: the same widgets and type with its colors, in a day and a night note.
    Builtin {
        id: "builtin:theme-tomorrow-day",
        title: "@:/ui/styles/tomorrow-day",
        content: include_str!("../../examples/tomorrow-day.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Tomorrow Day")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-tomorrow-night",
        title: "@:/ui/styles/tomorrow-night",
        content: include_str!("../../examples/tomorrow-night.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Tomorrow Night")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-gruvbox-dark",
        title: "@:/ui/styles/gruvbox-dark",
        content: include_str!("../../examples/gruvbox-dark.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Gruvbox Dark")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-gruvbox-light",
        title: "@:/ui/styles/gruvbox-light",
        content: include_str!("../../examples/gruvbox-light.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Gruvbox Light")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-solarized-dark",
        title: "@:/ui/styles/solarized-dark",
        content: include_str!("../../examples/solarized-dark.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Solarized Dark")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-solarized-light",
        title: "@:/ui/styles/solarized-light",
        content: include_str!("../../examples/solarized-light.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Solarized Light")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-nord",
        title: "@:/ui/styles/nord",
        content: include_str!("../../examples/nord.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Nord")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-dracula",
        title: "@:/ui/styles/dracula",
        content: include_str!("../../examples/dracula.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Dracula")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-tokyo-night",
        title: "@:/ui/styles/tokyo-night",
        content: include_str!("../../examples/tokyo-night.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Tokyo Night")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-catppuccin-mocha",
        title: "@:/ui/styles/catppuccin-mocha",
        content: include_str!("../../examples/catppuccin-mocha.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Catppuccin Mocha")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-catppuccin-latte",
        title: "@:/ui/styles/catppuccin-latte",
        content: include_str!("../../examples/catppuccin-latte.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Catppuccin Latte")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-one-dark",
        title: "@:/ui/styles/one-dark",
        content: include_str!("../../examples/one-dark.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "One Dark")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-everforest-dark",
        title: "@:/ui/styles/everforest-dark",
        content: include_str!("../../examples/everforest-dark.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Everforest Dark")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-everforest-light",
        title: "@:/ui/styles/everforest-light",
        content: include_str!("../../examples/everforest-light.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Everforest Light")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-kanagawa",
        title: "@:/ui/styles/kanagawa",
        content: include_str!("../../examples/kanagawa.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Kanagawa")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-rose-pine",
        title: "@:/ui/styles/rose-pine",
        content: include_str!("../../examples/rose-pine.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Rosé Pine")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-rose-pine-dawn",
        title: "@:/ui/styles/rose-pine-dawn",
        content: include_str!("../../examples/rose-pine-dawn.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Rosé Pine Dawn")],
        tags: &[],
    },
    // A hand-written theme in a different spirit: flat black and white, two signal colors, hard shadows. It does not
    // share the other themes' body, so it is not part of that test.
    Builtin {
        id: "builtin:theme-raw-telemetry",
        title: "@:/ui/styles/raw-telemetry",
        content: include_str!("../../examples/brutalist.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Raw Telemetry")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-brutalist-concrete",
        title: "@:/ui/styles/brutalist-concrete",
        content: include_str!("../../examples/brutalist-concrete.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Concrete Slab")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-brutalist-swiss",
        title: "@:/ui/styles/brutalist-swiss",
        content: include_str!("../../examples/brutalist-swiss.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Swiss Grid")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-brutalist-bunker",
        title: "@:/ui/styles/brutalist-bunker",
        content: include_str!("../../examples/brutalist-bunker.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Phosphor Bunker")],
        tags: &[],
    },
    Builtin {
        id: "builtin:theme-brutalist-hazard",
        title: "@:/ui/styles/brutalist-hazard",
        content: include_str!("../../examples/brutalist-hazard.css"),
        content_type: crate::content_type::CSS,
        fields: &[("coqui:system", "theme"), ("coqui:theme", "true"), ("label", "Hazard Terminal")],
        tags: &[],
    },
    // What `@(note ...)` previews as while it is typed (see thumbnail.rs): the note's text, or the field it names.
    Builtin {
        id: "builtin:thumbnail-note",
        title: "@:/thumbnail/note",
        content: r#"(lambda (title . rest)
  (let* ([named (member #:field rest)]
         [field (if named (cadr named) 'content)]
         [value (note-field title field)])
    (cond [value value]
          [(note-field title) (error! (string-append title " has no field " (if (symbol? field) (symbol->string field) field)))]
          [else (error! (string-append "there is no note titled " title))])))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "note"), ("show", "hover"), ("locations", "chat editor"), ("label", "Note Thumbnail")],
        tags: &[],
    },
    // What `@(note-field ...)` previews as: the value it reads.
    Builtin {
        id: "builtin:thumbnail-note-field",
        title: "@:/thumbnail/note-field",
        content: r#"(lambda (title . field)
  (let ([value (apply note-field title field)])
    (cond [value value]
          [(note-field title) (error! (string-append title " has no such field"))]
          [else (error! (string-append "there is no note titled " title))])))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "note-field"), ("show", "hover"), ("locations", "chat editor"), ("label", "Note Field Thumbnail")],
        tags: &[],
    },
    // What `@(image ...)` previews as: the image, drawn after the call.
    Builtin {
        id: "builtin:thumbnail-image",
        title: "@:/thumbnail/image",
        content: "image\n",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "image"), ("show", "inline"), ("locations", "chat editor"), ("label", "Image Thumbnail")],
        tags: &[],
    },
    // Thumbnails for `@(chromium:...)` calls: read cached connection/page state without triggering live CDP traffic on keystroke.
    Builtin {
        id: "builtin:thumbnail-chromium-read-site",
        title: "@:/thumbnail/chromium:read-site",
        content: r#"(lambda rest
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))]
         [url (cadr (member #:url st))])
    (if conn
        (string-append "Read site as Rana: " (if title title "") (if url (string-append " (" url ")") ""))
        "Chromium CDP not connected (will auto-connect if a debuggable browser is running)")))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "chromium:read-site"), ("show", "hover"), ("locations", "chat editor"), ("label", "Chromium Read Site Thumbnail")],
        tags: &[],
    },
    Builtin {
        id: "builtin:thumbnail-chromium-links",
        title: "@:/thumbnail/chromium:links",
        content: r#"(lambda rest
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))])
    (if conn
        (string-append "Links on: " (if title title "active tab"))
        "Chromium CDP not connected")))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "chromium:links"), ("show", "hover"), ("locations", "chat editor"), ("label", "Chromium Links Thumbnail")],
        tags: &[],
    },
    Builtin {
        id: "builtin:thumbnail-chromium-select-element",
        title: "@:/thumbnail/chromium:select-element",
        content: r#"(lambda (selector . rest)
  (let* ([st (__chromium-status)]
         [conn (cadr (member #:connected st))]
         [title (cadr (member #:title st))])
    (if conn
        (string-append "outerHTML of `" selector "` on " (if title title "active tab"))
        (string-append "outerHTML of `" selector "` (Chromium not connected)"))))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "chromium:select-element"), ("show", "hover"), ("locations", "chat editor"), ("label", "Chromium Select Element Thumbnail")],
        tags: &[],
    },
    Builtin {
        id: "builtin:thumbnail-chromium-image-list",
        title: "@:/thumbnail/chromium:image-list",
        content: r#"(lambda ()
  (let* ([imgs (__chromium-cached-images)]
         [names (map (lambda (i) (cadr (member #:name i))) imgs)])
    (if (null? names)
        "List images on the active browser tab"
        (string-append "Cached images: " (string-join names ", ")))))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "chromium:image-list"), ("show", "hover"), ("locations", "chat editor"), ("label", "Chromium Image List Thumbnail")],
        tags: &[],
    },
    Builtin {
        id: "builtin:thumbnail-chromium-select-image",
        title: "@:/thumbnail/chromium:select-image",
        content: r#"(lambda (name)
  (if (note-get name)
      (image name)
      (string-append "Import browser image `" name "` into vault")))
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "thumbnail"), ("coqui:system", "thumbnail"), ("name", "chromium:select-image"), ("show", "inline"), ("locations", "chat editor"), ("label", "Chromium Select Image Thumbnail")],
        tags: &[],
    },
    // The sidebar, as components (see component/ and docs/UI.design.md). The rail: an icon for each panel beside it, in its `order`.
    Builtin {
        id: "builtin:component-rail",
        title: "@:/component/sidebar/rail",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "rail"), ("locations", "sidebar.collapsed"), ("label", "Sidebar Rail"), ("order", "notes chats library files calendar repl chromium")],
        tags: &[],
    },
    // The Notes panel: the lists under it, in its `order`, with the notes none of them lists first.
    Builtin {
        id: "builtin:component-notes",
        title: "@:/component/sidebar/notes",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-sections"), ("locations", "sidebar.notes"), ("label", "Notes"), ("icon", "notebook"), ("order", "pinned journal calendars media system"), ("exclude-types", "repl chat"), ("exclude-tags", "annotation bibtex")],
        tags: &[],
    },
    // The Files panel.
    Builtin {
        id: "builtin:component-files",
        title: "@:/component/sidebar/files",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "files"), ("locations", "sidebar.files"), ("label", "Files"), ("icon", "folder")],
        tags: &[],
    },
    // The Calendar: a panel in the sidebar (tabs over lists of months, weeks and days) and a view in the main page, one for
    // each. They are all drawn around the date in focus, which the page keeps (see component/calendar.rs).
    Builtin {
        id: "builtin:component-calendar",
        title: "@:/component/sidebar/calendar",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-tabs"), ("locations", "sidebar.calendar"), ("label", "Calendar"), ("icon", "calendar"), ("order", "month week day")],
        tags: &[],
    },
    // The Browser (Chromium CDP) panel.
    Builtin {
        id: "builtin:component-chromium",
        title: "@:/component/sidebar/chromium",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "chromium-panel"), ("locations", "sidebar.chromium"), ("label", "Browser"), ("icon", "globe")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-month",
        title: "@:/component/sidebar/calendar-month",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-list"), ("locations", "sidebar.calendar.month"), ("label", "Month"), ("unit", "month")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-week",
        title: "@:/component/sidebar/calendar-week",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-list"), ("locations", "sidebar.calendar.week"), ("label", "Week"), ("unit", "week")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-day",
        title: "@:/component/sidebar/calendar-day",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-list"), ("locations", "sidebar.calendar.day"), ("label", "Day"), ("unit", "day")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-view-month",
        title: "@:/component/main/calendar-month",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-view"), ("locations", "main.calendar.month"), ("label", "Month View"), ("unit", "month")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-view-week",
        title: "@:/component/main/calendar-week",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-view"), ("locations", "main.calendar.week"), ("label", "Week View"), ("unit", "week")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendar-view-day",
        title: "@:/component/main/calendar-day",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "calendar-view"), ("locations", "main.calendar.day"), ("label", "Day View"), ("unit", "day")],
        tags: &[],
    },
    // A list in the Notes panel: what its query finds.
    Builtin {
        id: "builtin:component-pinned",
        title: "@:/component/sidebar/pinned",
        content: r#"(note-query :tag "pinned")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.pinned"), ("label", "Pinned"), ("icon", "star")],
        tags: &[],
    },
    // The Chats panel, a top-level place of its own.
    Builtin {
        id: "builtin:component-chats-panel",
        title: "@:/component/sidebar/chats-panel",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "chats-panel"), ("locations", "sidebar.chats"), ("label", "Chats"), ("icon", "chat-dots")],
        tags: &[],
    },
    // At the foot of the Chats panel: what new chats are set to. `template` is the note its controls are bound to.
    Builtin {
        id: "builtin:component-chat-settings",
        title: "@:/component/sidebar/chat-settings",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "chat-settings"), ("locations", "sidebar.chats.settings"), ("label", "Chat Settings"), ("icon", "cube"), ("template", crate::llm::CHAT_TEMPLATE)],
        tags: &[],
    },
    // The REPL sidebar panel.
    Builtin {
        id: "builtin:component-repl",
        title: "@:/component/sidebar/repl",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "repl-panel"), ("locations", "sidebar.repl"), ("label", "REPL"), ("icon", "terminal")],
        tags: &[],
    },
    // The Library panel: references, and the annotations made on each.
    Builtin {
        id: "builtin:component-library",
        title: "@:/component/sidebar/library",
        content: "",
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "library-panel"), ("locations", "sidebar.library"), ("label", "Library"), ("icon", "books")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-journal",
        title: "@:/component/sidebar/journal",
        content: r#"(note-query :tag "Journal")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.journal"), ("label", "Journal"), ("icon", "notebook")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-calendars",
        title: "@:/component/sidebar/calendars",
        content: r#"(note-query :type "calendar")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.calendars"), ("label", "Calendars"), ("icon", "calendar")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-media",
        title: "@:/component/sidebar/media",
        content: r#"(note-query :type "image")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.media"), ("label", "Media"), ("icon", "image")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-system",
        title: "@:/component/sidebar/system",
        content: r#"(note-query :system "setting")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system"), ("label", "System"), ("icon", "gear"), ("open", "false"), ("order", "templates themes fonts components thumbnails")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-templates",
        title: "@:/component/sidebar/templates",
        content: r#"(note-query :system "template")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system.templates"), ("label", "Templates"), ("icon", "copy"), ("open", "false")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-themes",
        title: "@:/component/sidebar/themes",
        content: r#"(note-query :system "theme")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system.themes"), ("label", "Themes"), ("icon", "palette"), ("open", "false")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-fonts",
        title: "@:/component/sidebar/fonts",
        content: r#"(note-query :system "font")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system.fonts"), ("label", "Fonts"), ("icon", "text-aa"), ("open", "false")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-components",
        title: "@:/component/sidebar/components",
        content: r#"(note-query :system "component")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system.components"), ("label", "Components"), ("icon", "puzzle-piece"), ("open", "false")],
        tags: &[],
    },
    Builtin {
        id: "builtin:component-thumbnails",
        title: "@:/component/sidebar/thumbnails",
        content: r#"(note-query :system "thumbnail")
"#,
        content_type: crate::content_type::SCHEME,
        fields: &[("coqui:kind", "component"), ("coqui:system", "component"), ("component", "note-list"), ("locations", "sidebar.notes.system.thumbnails"), ("label", "Thumbnails"), ("icon", "sparkle"), ("open", "false")],
        tags: &[],
    },
];

/// The `app_data` key (namespace `builtin`) that records the user deleted this built-in note.
pub fn deleted_key(id: &str) -> String {
    format!("deleted:{id}")
}

/// Add any built-in note the vault does not have. A note that already has the
/// id is left alone, and so is a vault where another note holds the title. One the
/// user deleted is not brought back: deleting it left a mark in `app_data`.
pub fn seed(conn: &Connection) -> Result<(), String> {
    for b in BUILTINS {
        let have_id: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE id = ?1", [b.id], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if have_id.is_some() {
            continue;
        }
        if crate::app_data::get(conn, crate::app_data::BUILTIN, &deleted_key(b.id))?.is_some() {
            continue;
        }
        let title_taken: Option<String> = conn
            .query_row("SELECT id FROM notes WHERE title = ?1", [b.title], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        if title_taken.is_some() {
            continue;
        }
        let mut note = as_note(b);
        if b.tags.contains(&FONT_SETTING_TAG) {
            for f in legacy_font_fields(conn, b.fields.iter().find(|(n, _)| *n == "role").map_or("", |(_, r)| r))? {
                // what an older vault already chose beats the shipped default
                note.fields.retain(|g| g.name != f.name);
                note.fields.push(f);
            }
        }
        write_note(conn, &note)?;
    }
    Ok(())
}

/// The font settings an older vault kept on `@:/settings` (`font.system`, `font.system.size`, and so on), as the fields
/// of that role's font-setting note. They are copied when the note is first seeded, so nothing already chosen is lost.
fn legacy_font_fields(conn: &Connection, role: &str) -> Result<Vec<FieldIn>, String> {
    let Some(id): Option<String> = conn
        .query_row("SELECT id FROM notes WHERE title = '@:/settings'", [], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?
    else {
        return Ok(vec![]);
    };
    let Some(settings) = crate::note::load_note(conn, &id)? else { return Ok(vec![]) };
    let key = format!("font.{role}");
    let mut out = vec![];
    for (suffix, name) in [("", "font.family"), (".size", "font.size"), (".line-height", "font.line-height"), (".weight", "font.weight"), (".smoothing", "font.smoothing")] {
        // the smoothing was one setting, for the fixed-width font only
        let from = if suffix == ".smoothing" { if role == "mono" { "font.mono.smoothing".to_string() } else { continue } } else { format!("{key}{suffix}") };
        if let Some(f) = settings.fields.iter().find(|f| f.name == from && !f.text.trim().is_empty()) {
            out.push(FieldIn { name: name.into(), text: f.text.clone() });
        }
    }
    Ok(out)
}

/// The font-setting notes (those with the `font-setting` tag), for the page to apply.
pub fn font_settings_in(conn: &Connection) -> Result<Vec<crate::note::NoteOut>, String> {
    let ids: Vec<String> = conn
        .prepare("SELECT note_id FROM note_tag WHERE tag = ?1 ORDER BY note_id")
        .map_err(|e| e.to_string())?
        .query_map([FONT_SETTING_TAG], |r| r.get(0))
        .map_err(|e| e.to_string())?
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let mut out = vec![];
    for id in ids {
        if let Some(n) = crate::note::load_note(conn, &id)? {
            out.push(n);
        }
    }
    Ok(out)
}

#[tauri::command(async)]
pub fn list_font_settings(state: State<'_, crate::vault::AppState>) -> Result<Vec<crate::note::NoteOut>, String> {
    let guard = crate::vault::hold(&state.session);
    let s = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    font_settings_in(&s.conn)
}

fn as_note(b: &Builtin) -> NoteIn {
    NoteIn {
        id: b.id.into(),
        title: b.title.into(),
        content: b.content.into(),
        tags: b.tags.iter().map(|t| (*t).to_string()).collect(),
        fields: b
            .fields
            .iter()
            .map(|(name, text)| FieldIn { name: (*name).into(), text: (*text).into() })
            // a shipped note (its title starts `@:/`) carries the icon of its kind unless it names its own
            .chain((b.title.starts_with("@:/") && !b.fields.iter().any(|(n, _)| *n == SYSTEM_ICON_FIELD)).then(|| FieldIn { name: SYSTEM_ICON_FIELD.into(), text: default_system_icon(b.content_type).into() }))
            .collect(),
        content_type: b.content_type.into(),
    }
}

/// What `restore` did: the ids it wrote, and the titles it left alone because another note holds them.
#[derive(serde::Serialize, Default, Debug, PartialEq)]
pub struct Restored {
    pub restored: Vec<(String, String)>,
    pub skipped: Vec<String>,
}

/// Put one built-in back as shipped: a deleted one comes back, an edited one is replaced, and the mark that stops a
/// deleted note being re-seeded is cleared. A built-in whose title another note holds is skipped, and named.
fn restore_one_builtin(conn: &Connection, b: &Builtin, out: &mut Restored) -> Result<(), String> {
    let other: Option<String> = conn
        .query_row("SELECT id FROM notes WHERE title = ?1 AND id != ?2", rusqlite::params![b.title, b.id], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    if other.is_some() {
        out.skipped.push(b.title.into());
        return Ok(());
    }
    crate::app_data::delete(conn, crate::app_data::BUILTIN, &deleted_key(b.id))?;
    write_note(conn, &as_note(b))?;
    out.restored.push((b.id.into(), b.title.into()));
    Ok(())
}

/// Put every built-in note back as the app ships it: a deleted one comes back, an edited one is replaced. The mark that
/// stops a deleted note being re-seeded is cleared. A built-in whose title another note holds is skipped, and named.
pub fn restore(conn: &Connection) -> Result<Restored, String> {
    let mut out = Restored::default();
    for b in BUILTINS {
        restore_one_builtin(conn, b, &mut out)?;
    }
    Ok(out)
}

/// What a person calls a built-in: its title, the last part of its title (`settings` for `@:/settings`, `folio-night`),
/// its label (`Folio Night`) and its id, in any case.
fn names_of(b: &Builtin) -> Vec<String> {
    let mut names = vec![b.title.to_lowercase(), b.id.to_lowercase(), b.id.trim_start_matches("builtin:").to_lowercase()];
    if let Some(last) = b.title.rsplit('/').next() {
        names.push(last.to_lowercase());
    }
    if let Some((_, label)) = b.fields.iter().find(|(n, _)| *n == "label") {
        names.push(label.to_lowercase());
    }
    names
}

/// Put back the one built-in that `name` names (see `names_of`; a part of a name will do when it picks out only one).
/// More than one match is an error that lists them; so is none.
pub fn restore_named(conn: &Connection, name: &str) -> Result<Restored, String> {
    let q = name.trim().to_lowercase();
    if q.is_empty() {
        return Err("restore which note? Give its title, its short name (settings, folio-night) or its label".into());
    }
    let exact: Vec<&Builtin> = BUILTINS.iter().filter(|b| names_of(b).contains(&q)).collect();
    let found = if exact.is_empty() { BUILTINS.iter().filter(|b| names_of(b).iter().any(|n| n.contains(&q))).collect() } else { exact };
    match found.as_slice() {
        [] => Err(format!("no initial note is called \"{name}\"")),
        [b] => {
            let mut out = Restored::default();
            restore_one_builtin(conn, b, &mut out)?;
            Ok(out)
        }
        many => Err(format!("\"{name}\" could be any of: {}", many.iter().map(|b| b.title).collect::<Vec<_>>().join(", "))),
    }
}

#[tauri::command]
pub async fn restore_initial_notes(state: State<'_, crate::vault::AppState>) -> Result<Restored, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let s = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        restore(&s.conn)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn restore_initial_note(state: State<'_, crate::vault::AppState>, name: String) -> Result<Restored, String> {
    let session = state.session.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let guard = crate::vault::hold(&session);
        let s = guard.as_ref().ok_or_else(crate::note::no_vault)?;
        restore_named(&s.conn, &name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::note::{find_note_id, load_note, SYSTEM_FIELD};

    #[test]
    fn restore_named_puts_back_one_note_by_title_short_name_or_label() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let settings = load_note(&conn, "builtin:settings").unwrap().unwrap();
        let edit = |content: &str| {
            write_note(&conn, &NoteIn { id: settings.id.clone(), title: settings.title.clone(), content: content.into(), tags: settings.tags.clone(), fields: vec![], content_type: settings.content_type.clone() }).unwrap();
        };
        for name in ["@:/settings", "settings", "Settings", "builtin:settings"] {
            edit("edited");
            let r = restore_named(&conn, name).unwrap();
            assert_eq!(r.restored.len(), 1, "{name}");
            assert_ne!(load_note(&conn, "builtin:settings").unwrap().unwrap().content, "edited", "{name}");
        }
        // a label, and a short name, pick one theme; a part shared by several is refused with the list
        assert_eq!(restore_named(&conn, "Folio Night").unwrap().restored[0].0, "builtin:theme-folio-night");
        assert_eq!(restore_named(&conn, "folio-night").unwrap().restored.len(), 1);
        assert!(restore_named(&conn, "brutalist").unwrap_err().contains("could be any of"));
        assert!(restore_named(&conn, "no such note").unwrap_err().contains("no initial note"));
        assert!(restore_named(&conn, "  ").is_err());
    }

    fn guide() -> &'static Builtin {
        &BUILTINS[0]
    }

    #[test]
    fn a_new_vault_gets_the_guide_and_can_open_it_by_title() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let id = find_note_id(&conn, "How to write a note").unwrap();
        assert_eq!(id, guide().id);
        assert_eq!(load_note(&conn, &id).unwrap().unwrap().content, guide().content);
        // a unique prefix works too
        assert_eq!(crate::note::find_note_for_open(&conn, "How to write a").unwrap(), guide().id);
    }

    #[test]
    fn the_default_theme_is_a_css_note_marked_as_a_theme() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let theme = BUILTINS.iter().find(|b| b.id == "builtin:theme-default").unwrap();
        let note = load_note(&conn, theme.id).unwrap().unwrap();
        assert_eq!(note.content_type, crate::content_type::CSS);
        assert!(note.fields.iter().any(|f| f.name == "coqui:theme" && f.text == "true"));
        assert!(note.content.contains(".ui-callout"));
        assert!(!note.content.contains("prefers-color-scheme"), "light and dark are separate notes");
    }

    #[test]
    fn the_shipped_themes_share_everything_but_their_tokens_and_type() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let tail = |c: &str| c[c.find("/* 3. Chrome").unwrap()..].to_string();
        let themes: Vec<_> = BUILTINS.iter().filter(|b| b.id.starts_with("builtin:theme-") && b.id != "builtin:theme-raw-telemetry" && !b.id.starts_with("builtin:theme-brutalist-")).collect();
        assert_eq!(themes.len(), 21);
        let base = tail(load_note(&conn, "builtin:theme-default").unwrap().unwrap().content.as_str());
        for b in themes {
            let n = load_note(&conn, b.id).unwrap().unwrap();
            assert_eq!(n.content_type, crate::content_type::CSS, "{}", b.title);
            assert!(n.fields.iter().any(|f| f.name == "coqui:theme" && f.text == "true"), "{}", b.title);
            assert!(!n.content.contains("prefers-color-scheme"), "{}: light and dark are separate notes", b.title);
            assert_eq!(tail(&n.content), base, "{} drifted from the shared sections", b.title);
            for token in ["--status-info-ink", "--on-status", "--syn-heading", "--accent", "--on-accent"] {
                assert!(n.content.contains(token), "{} lacks {token}", b.title);
            }
        }
        let scheme = |id: &str| load_note(&conn, id).unwrap().unwrap().content.contains("color-scheme: dark;");
        assert!(!scheme("builtin:theme-default") && scheme("builtin:theme-dark"));
        assert!(!scheme("builtin:theme-tomorrow-day") && scheme("builtin:theme-tomorrow-night"));
    }

    #[test]
    fn restoring_brings_back_deleted_and_edited_builtins_and_clears_the_mark() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let theme = BUILTINS.iter().find(|b| b.id == "builtin:theme-default").unwrap();
        crate::note::remove_note(&conn, theme.id).unwrap();
        write_note(&conn, &NoteIn { content: "my own version".into(), ..as_note(guide()) }).unwrap();
        seed(&conn).unwrap();
        assert!(load_note(&conn, theme.id).unwrap().is_none(), "a delete sticks until a restore");

        let r = restore(&conn).unwrap();
        assert_eq!(r.restored.len(), BUILTINS.len());
        assert!(r.skipped.is_empty());
        assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, guide().content);
        let back = load_note(&conn, theme.id).unwrap().unwrap();
        assert_eq!(back.content_type, crate::content_type::CSS);
        assert!(back.fields.iter().any(|f| f.name == "coqui:theme"));
        // the mark is gone, so a later delete works the same way again
        let marks: i64 = crate::app_data::list(&conn, crate::app_data::BUILTIN).unwrap().len() as i64;
        assert_eq!(marks, 0);
    }

    #[test]
    fn restoring_leaves_a_note_that_holds_a_builtins_title_and_names_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn { id: "mine".into(), title: "How to write a note".into(), content: "x".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        let r = restore(&conn).unwrap();
        assert_eq!(r.skipped, vec!["How to write a note".to_string()]);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "x");
    }

    #[test]
    fn the_font_settings_are_three_tagged_notes_found_by_role() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let notes = font_settings_in(&conn).unwrap();
        let mut roles: Vec<String> = notes.iter().map(|n| n.fields.iter().find(|f| f.name == "role").unwrap().text.clone()).collect();
        roles.sort();
        assert_eq!(roles, ["baseline", "mono", "system"]);
        assert!(notes.iter().all(|n| n.tags == [FONT_SETTING_TAG]));
        let size = |role: &str| notes.iter().find(|n| n.fields.iter().any(|f| f.name == "role" && f.text == role)).and_then(|n| n.fields.iter().find(|f| f.name == "font.size")).map(|f| f.text.clone());
        assert_eq!((size("system"), size("baseline"), size("mono")), (None, None, None), "the shipped fonts leave size to the theme");
    }

    #[test]
    fn a_vault_with_old_font_settings_keeps_them_in_the_new_notes() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn {
                id: "old-settings".into(),
                title: "@:/settings".into(),
                content: "".into(),
                tags: vec![],
                fields: [("font.baseline", "Georgia, serif"), ("font.baseline.size", "17"), ("font.mono.smoothing", "antialiased"), ("font.system.weight", "")]
                    .iter()
                    .map(|(n, t)| FieldIn { name: (*n).into(), text: (*t).into() })
                    .collect(),
                content_type: crate::content_type::NOTE.into(),
            },
        )
        .unwrap();
        seed(&conn).unwrap();
        let field = |role: &str, name: &str| {
            font_settings_in(&conn).unwrap().into_iter().find(|n| n.fields.iter().any(|f| f.name == "role" && f.text == role)).and_then(|n| n.fields.into_iter().find(|f| f.name == name)).map(|f| f.text)
        };
        assert_eq!(field("baseline", "font.family").as_deref(), Some("Georgia, serif"));
        assert_eq!(field("baseline", "font.size").as_deref(), Some("17"));
        assert_eq!(field("mono", "font.smoothing").as_deref(), Some("antialiased"));
        assert_eq!(field("system", "font.weight"), None, "an empty old value is not copied");
        assert_eq!(field("system", "font.size"), None, "what the old vault did not choose is left to the theme");
        assert_eq!(field("baseline", "font.smoothing"), None, "smoothing was for the fixed-width font only");
    }

    #[test]
    fn system_notes_have_the_at_icon_and_settings_is_labelled() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let field = |id: &str, name: &str| load_note(&conn, id).unwrap().unwrap().fields.into_iter().find(|f| f.name == name).map(|f| f.text);
        for b in BUILTINS {
            let want = if b.tags.contains(&FONT_SETTING_TAG) { Some("icon:text-aa".to_string()) } else if b.title.starts_with("@:/") { Some(default_system_icon(b.content_type).to_string()) } else { None };
            assert_eq!(field(b.id, SYSTEM_ICON_FIELD), want, "{}", b.title);
            // `icon` is an ordinary field: a shipped note has one only to hand it to the notes made from it (the annotation template)
            let own = b.fields.iter().find(|(n, _)| *n == "icon").map(|(_, t)| t.to_string());
            assert_eq!(field(b.id, "icon"), own, "{}", b.title);
        }
        assert_eq!(field("builtin:settings", "label").as_deref(), Some("Settings"));
        assert_eq!(field("builtin:settings", "ui.theme").as_deref(), Some("@:/ui/styles/tomorrow-day"));
    }

    #[test]
    fn raw_telemetry_is_a_seeded_theme_note() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let n = load_note(&conn, "builtin:theme-raw-telemetry").unwrap().unwrap();
        assert_eq!(n.content_type, crate::content_type::CSS);
        assert!(n.fields.iter().any(|f| f.name == "coqui:theme" && f.text == "true"));
        assert!(n.content.contains("--current-bg") && n.content.contains(".ui-callout"));
    }

    #[test]
    fn a_deleted_guide_is_not_brought_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        crate::note::remove_note(&conn, guide().id).unwrap();
        seed(&conn).unwrap();
        assert!(load_note(&conn, guide().id).unwrap().is_none());
    }

    #[test]
    fn the_guides_own_links_resolve_to_itself() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let (resolved, dangling): (i64, i64) = conn
            .query_row(
                "SELECT count(dst_id), count(*) - count(dst_id) FROM note_edge WHERE src_id = ?1",
                [guide().id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        // four links name the guide itself (two as tags, two in double brackets) and one names a note that does not exist;
        // the URL is not an edge, and the examples inside code tags are not links
        assert_eq!((resolved, dangling), (4, 1));
    }

    #[test]
    fn seeding_again_changes_nothing_and_keeps_the_users_edits() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(
            &conn,
            &NoteIn { id: guide().id.into(), title: "How to write a note".into(), content: "my own version".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, "my own version");
    }

    #[test]
    fn a_renamed_guide_is_not_brought_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(
            &conn,
            &NoteIn { id: guide().id.into(), title: "Note cheat sheet".into(), content: guide().content.into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert!(find_note_id(&conn, "How to write a note").is_err());
    }

    #[test]
    fn a_note_that_already_has_the_title_is_left_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(
            &conn,
            &NoteIn { id: "mine".into(), title: "How to write a note".into(), content: "mine".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() },
        )
        .unwrap();
        seed(&conn).unwrap();
        let n: i64 = conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(n, BUILTINS.len() as i64);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "mine");
    }

    #[test]
    fn the_guide_parses_cleanly_and_shows_its_examples_as_typed() {
        let p = crate::markup::parse_full(guide().content);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        let html = crate::node::to_html(&p.tree);
        // examples inside code tags and backticks are text, never live tags
        assert!(html.contains("&lt;view note=&quot;Dose table&quot;/&gt;"));
        assert!(html.contains("<code>&lt;link to=&quot;No such note yet&quot;/&gt;</code>"));
        assert!(!html.contains("<view"));
        // the live examples are real links
        assert!(html.contains("<a data-target=\"How to write a note\">this guide</a>"));
        assert!(html.contains("<a href=\"https://example.com\">a website</a>"));
        assert!(html.contains("<th>You type</th>"));
        assert!(html.contains("<blockquote>"));
        assert!(html.contains("<ol><li>one</li><li>two<ul><li>a bullet inside two</li>"));
        assert!(html.contains("<li data-task=\"done\"><label><input type=\"checkbox\" data-task-at=\"") && html.contains("checked=\"\"") && html.contains("> open the guide</label></li>"));
        assert!(html.contains("user_profile_id, 2 * 3 = 6 and x &lt; y stay exactly as typed"));
    }

    #[test]
    fn only_the_app_sets_coqui_system() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let kind = |id: &str| load_note(&conn, id).unwrap().unwrap().fields.iter().find(|f| f.name == SYSTEM_FIELD).map(|f| f.text.clone());
        assert_eq!(kind("builtin:settings").as_deref(), Some("setting"));
        assert_eq!(kind("builtin:component-notes").as_deref(), Some("component"));
        assert_eq!(kind("builtin:font-mono").as_deref(), Some("font"));
        assert_eq!(kind("builtin:template-chat").as_deref(), Some("template"));
        assert_eq!(kind("builtin:thumbnail-note").as_deref(), Some("thumbnail"));
        // a user's save that carries it is refused, and the note is not stored
        let mine = NoteIn { id: "mine".into(), title: "Mine".into(), content: "x".into(), tags: vec![], fields: vec![FieldIn { name: SYSTEM_FIELD.into(), text: "theme".into() }], content_type: crate::content_type::NOTE.into() };
        assert!(write_note(&conn, &mine).unwrap_err().contains("coqui:system"));
        assert!(load_note(&conn, "mine").unwrap().is_none());
        // forced into the database anyway, it is not shown and not found
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES ('forced', 'Forced', 'x', 'text/vnd.coqui', '2026-01-01', '2026-01-01')", []).unwrap();
        conn.execute("INSERT INTO note_field (note_id, name, value_type, value_text) VALUES ('forced', 'coqui:system', 'text', 'theme')", []).unwrap();
        assert_eq!(kind("forced"), None);
        let found: i64 = conn.query_row("SELECT count(*) FROM notes n WHERE n.id = 'forced' AND (n.id LIKE 'builtin:%' AND EXISTS (SELECT 1 FROM note_field f WHERE f.note_id = n.id AND f.name = 'coqui:system'))", [], |r| r.get(0)).unwrap();
        assert_eq!(found, 0);
        // a copy of a system note is an ordinary note
        let copy = crate::note::clone_note(&conn, "builtin:settings", "My settings").unwrap();
        assert_eq!(kind(&copy), None);
    }

    #[test]
    fn the_shipped_templates_make_the_journal_and_reference_notes_and_a_damaged_one_falls_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let date: jiff::civil::Date = "2026-11-18".parse().unwrap();
        // a day of the journal: the template's tags and text, `:journal`'s own title
        let day = crate::journal::open_in(&conn, Some("2026-11-18"), date).unwrap();
        assert_eq!((day.note.title.as_str(), day.saved, day.note.tags.clone()), ("2026/11/18", false, vec!["Journal".to_string()]));
        assert_eq!(day.note.content, crate::journal::prefab_content(date), "the shipped template makes what the built-in prefab did");
        // your own journal template changes the next day's note
        let t = load_note(&conn, "builtin:template-journal").unwrap().unwrap();
        let edit = |content: &str| NoteIn { id: t.id.clone(), title: t.title.clone(), content: content.into(), content_type: t.content_type.clone(), tags: t.tags.clone(), fields: t.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect() };
        write_note(&conn, &edit("# {heading}\n\n## Plan\n\n<interstitial-log date=\"{date}\"/>\n")).unwrap();
        assert!(crate::journal::open_in(&conn, Some("2026-11-19"), date).unwrap().note.content.starts_with("# November 19 2026\n\n## Plan"));
        // a template without the log is damaged: the built-in prefab is used
        write_note(&conn, &edit("nothing here")).unwrap();
        assert_eq!(crate::journal::open_in(&conn, Some("2026-11-20"), date).unwrap().note.content, crate::journal::prefab_content("2026-11-20".parse().unwrap()));

        // a reference: bibtex tag, the entry's own fields by their BibTeX names, the table
        let mut found = crate::citation::Citation { entry_type: "book".into(), ..Default::default() };
        found.set("title", "The Mountain Is You");
        found.set("author", "Wiest, Brianna");
        found.set("year", "2020");
        let title = crate::citation::create_reference(&conn, "/a/b.pdf", &found).unwrap();
        assert_eq!(title, "wiest2020");
        let r = load_note(&conn, &crate::note::find_note_id(&conn, &title).unwrap()).unwrap().unwrap();
        assert_eq!(r.tags, ["bibtex"]);
        let mut names: Vec<&str> = r.fields.iter().map(|f| f.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["author", "bibtex-title", "coqui:captured-path", "entrytype", "year"], "no field stands for what is missing");
        assert!(r.content.contains("| year | <view field=\"year\"/> |"), "{}", r.content);
        // your reference template can add a tag
        let rt = load_note(&conn, "builtin:template-reference").unwrap().unwrap();
        write_note(&conn, &NoteIn { id: rt.id.clone(), title: rt.title.clone(), content: rt.content.clone(), content_type: rt.content_type.clone(), tags: vec!["template".into(), "bibtex".into(), "to-read".into()], fields: rt.fields.iter().map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect() }).unwrap();
        let mut other = found.clone();
        other.set("title", "Other");
        let t2 = crate::citation::create_reference(&conn, "/c/d.pdf", &other).unwrap();
        assert_eq!(t2, "wiest2020a");
        assert_eq!(load_note(&conn, &crate::note::find_note_id(&conn, &t2).unwrap()).unwrap().unwrap().tags, ["bibtex", "to-read"]);
    }

    #[test]
    fn shipped_notes_have_a_title_case_label_and_an_icon_for_their_kind() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        for b in BUILTINS.iter().filter(|b| b.title.starts_with("@:/")) {
            let n = load_note(&conn, b.id).unwrap().unwrap();
            let label = n.fields.iter().find(|f| f.name == "label").map(|f| f.text.as_str()).unwrap_or("");
            assert!(!label.is_empty() && label.split(' ').all(|w| w.chars().next().is_some_and(|c| c.is_uppercase())), "{}: label \"{label}\" is not Title Case", b.title);
        }
        let icon = |id: &str| load_note(&conn, id).unwrap().unwrap().fields.into_iter().find(|f| f.name == SYSTEM_ICON_FIELD).map(|f| f.text);
        assert_eq!(icon("builtin:template-journal").as_deref(), Some("icon:file-dashed"));
        assert_eq!(icon("builtin:template-chat").as_deref(), Some("icon:file-dashed"));
        assert_eq!(icon("builtin:theme-dark").as_deref(), Some("icon:palette"));
        assert_eq!(icon("builtin:settings").as_deref(), Some("icon:at"));
        assert_eq!(icon("builtin:font-mono").as_deref(), Some("icon:text-aa"));
        // an annotation made from its template shows an open book; the template's own icon is the dashed file
        let a = crate::template::prefab_in(&conn, "@:/template/annotation", "x", &Default::default()).unwrap();
        assert!(a.fields.iter().any(|f| f.name == "icon" && f.text == "icon:book-open-text"));
        let icon_of = |template: &str| crate::template::prefab_in(&conn, template, "x", &Default::default()).unwrap().fields.into_iter().find(|f| f.name == "icon").map(|f| f.text);
        assert_eq!(icon_of("@:/template/journal").as_deref(), Some("icon:notebook"));
        assert_eq!(icon_of("@:/template/chat").as_deref(), Some("icon:chat-dots"));
        assert!(!a.fields.iter().any(|f| f.name == "label"), "a template's label is the template's, not the note's");
    }

    #[test]
    fn no_shipped_template_shows_an_error_when_it_is_viewed() {
        for b in BUILTINS.iter().filter(|b| crate::content_type::is_template(b.content_type)) {
            let html = crate::note::render_page(None, b.content, b.content_type, None);
            assert!(!html.contains("class=\"error\""), "{}: {html}", b.title);
        }
    }
}
