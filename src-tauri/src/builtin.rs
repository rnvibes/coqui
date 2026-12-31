//! Notes that ship with the app. A new vault gets the guides (three that teach the markup, and the ones in `docs/`, tagged
//! `Help`): ordinary notes with fixed ids, seeded only when
//! missing, so the user's edits are never overwritten and renaming one does not bring the original back.
//!
//! The app also keeps two notes for itself, never listed and never searched: the settings (`builtin:settings`, written by
//! the Settings panel) and what new chats start as (`builtin:template-chat`, set at the foot of the Chats panel). They are
//! where those settings are stored, not something to edit as notes.
//!
//! The notes the app makes (a REPL, a day of the journal, an event, a feed, a reference, an annotation) start from
//! `PREFABS`, which are in code and are never notes. Older vaults hold notes the app used to ship to configure itself
//! (themes, fonts, panels, thumbnails, templates): `retire` removes those that were never edited.

use rusqlite::{Connection, OptionalExtension};

use crate::note::{write_note, FieldIn, NoteIn, NoteOut};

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

/// The icon a shipped note (title `@:/...`) shows in a list unless it names its own: `at` is the fallback for a note of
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

/// The note the settings are kept on (see ui/settings.js).
pub const SETTINGS_ID: &str = "builtin:settings";
pub const SETTINGS_TITLE: &str = "@:/settings";
/// The note new chats are cloned from: what they start as.
pub const CHAT_DEFAULTS_ID: &str = "builtin:template-chat";

/// Every note that is the app's data rather than the user's writing, never listed or searched: the settings, the chat
/// defaults, and each model's note (one with `model-file`). They are changed in Settings, which is a view of them.
pub fn internal_ids(conn: &Connection) -> Result<std::collections::HashSet<String>, String> {
    let mut out: std::collections::HashSet<String> = [SETTINGS_ID, CHAT_DEFAULTS_ID].into_iter().map(str::to_string).collect();
    let mut stmt = conn.prepare("SELECT DISTINCT note_id FROM note_field WHERE name = ?1").map_err(|e| e.to_string())?;
    for id in stmt.query_map([crate::model_note::FIELD_FILE], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())? {
        out.insert(id.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// The notes a new vault starts with.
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
        id: "builtin:common-gotchas",
        title: "Common gotchas",
        content: include_str!("../../examples/common-gotchas.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[],
    },
    // The user's guides, tagged `Help`. Each is written in Rana in `docs/`, and `docs/<title>.md` is made from it by
    // `rana -o md` (`pnpm guides`); a test holds the two the same, and holds each note's title to its file name and its `#`.
    Builtin {
        id: "builtin:how-to-use-notes",
        title: "How to use notes",
        content: include_str!("../../docs/How to use notes.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-use-tags",
        title: "How to use tags",
        content: include_str!("../../docs/How to use tags.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-use-scripts",
        title: "How to use scripts",
        content: include_str!("../../docs/How to use scripts.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:hotkeys",
        title: "Hotkeys",
        content: include_str!("../../docs/Hotkeys.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-use-the-repl",
        title: "How to use the REPL",
        content: include_str!("../../docs/How to use the REPL.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-make-charts",
        title: "How to make charts",
        content: include_str!("../../docs/How to make charts.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-read-feeds",
        title: "How to read feeds",
        content: include_str!("../../docs/How to read feeds.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-to-share-notes-with-an-ai",
        title: "How to share notes with an AI",
        content: include_str!("../../docs/How to share notes with an AI.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
    Builtin {
        id: "builtin:how-wysiwyg-mode-works",
        title: "How WYSIWYG mode works",
        content: include_str!("../../docs/How WYSIWYG mode works.rana"),
        content_type: crate::content_type::NOTE,
        fields: &[],
        tags: &[HELP_TAG],
    },
];

/// The tag on the guides in `docs/`.
pub const HELP_TAG: &str = "Help";

/// The notes the app keeps for itself in every vault (see `internal_ids`), seeded with the guides.
pub const HIDDEN: &[Builtin] = &[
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
];

/// What the notes the app makes start as (see `prefab`).
pub const PREFABS: &[Builtin] = &[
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
    Builtin {
        id: "builtin:template-annotation",
        title: "@:/template/annotation",
        content: "{quote}",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Annotation Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:book-open-text"), ("coqui:captured-path", "{path}")],
        tags: &[crate::template::TEMPLATE_TAG, "annotation", "{reference}"],
    },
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
    Builtin {
        id: "builtin:template-journal",
        title: "@:/template/journal",
        content: "# {heading}\n\n<interstitial-log date=\"{date}\"/>\n",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Journal Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:notebook")],
        tags: &[crate::template::TEMPLATE_TAG, "Journal"],
    },
    Builtin {
        id: "builtin:template-event",
        title: "@:/template/event",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Event Template"), ("coqui:creates", crate::content_type::NOTE), ("scheduled", "{date}"), ("every", ""), ("until", "")],
        tags: &[crate::template::TEMPLATE_TAG],
    },
    Builtin {
        id: "builtin:template-feed",
        title: "@:/template/feed",
        content: "",
        content_type: crate::content_type::TEMPLATE,
        fields: &[("coqui:system", "template"), ("label", "Feed Template"), ("coqui:creates", crate::content_type::NOTE), ("icon", "icon:rss"), ("url", "")],
        tags: &[crate::template::TEMPLATE_TAG, "feed"],
    },
];

/// Every note the app used to ship and no longer does: its id, its title, and the SHA-256 of its text as shipped. See
/// `retire`.
pub const RETIRED: &[(&str, &str, &str)] = &[
    ("builtin:settings", "@:/settings", "be6fd19f5335d96694307bca1ee20d55ba0e84c682e58d16a8e34c08eae43574"),
    ("builtin:template-repl", "@:/template/repl", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:template-annotation", "@:/template/annotation", "c6bb3be4db0049a7b35ca9b3d3609c7225abc503227bc4086e72b6f8076260d7"),
    ("builtin:template-reference", "@:/template/reference", "902e1360fbcf28c4bc3a4f688435954facce452b4e3c621c9845ee058e87683b"),
    ("builtin:template-journal", "@:/template/journal", "924aebd6152715242107c648e84fbc535cb90074cf003e64e32bb945179c6dfe"),
    ("builtin:template-event", "@:/template/event", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:template-feed", "@:/template/feed", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:font-system", "@:/ui/fonts/system", "50c586d8be475614771685d9864a1c18144a3a71cf176dfc44e7d95b129be57e"),
    ("builtin:font-baseline", "@:/ui/fonts/baseline", "f4467b0aee30fe1b539ca768505188cfa90a7a4bb353daa054cc15bca01a11bb"),
    ("builtin:font-mono", "@:/ui/fonts/mono", "f8b267d993367127fe8fd21b3e76032c4540b051f763bcfacebdc31445725b68"),
    ("builtin:theme-folio", "@:/ui/styles/folio", "07a3135bf39077a57283b32a68816f095dd190c46b7466bb93f1607107a1d1d4"),
    ("builtin:theme-folio-night", "@:/ui/styles/folio-night", "492d96eed28c1a2b5c7e1fac76e8dbe49e757886b4c295fb7b4b2a4f465cd1d8"),
    ("builtin:theme-default", "@:/ui/styles/coqui-default", "c5eff5f46d327afb63691a3a6080af433d590a0d9f66a8fdd3febdb732e38e27"),
    ("builtin:theme-dark", "@:/ui/styles/coqui-dark", "58028bb3e5d9666c04896a9ca0b1d2a41f5d756651a6911a0b885905c7af918f"),
    ("builtin:theme-tomorrow-day", "@:/ui/styles/tomorrow-day", "28d19be9a4da6872cdc30ad6160f2ebd88e77c23b2012b89e92aa2651c242670"),
    ("builtin:theme-tomorrow-night", "@:/ui/styles/tomorrow-night", "fab2bcb679fa5251c62afa065afe0d45727c0527de898c371ef98d1c41f406de"),
    ("builtin:theme-gruvbox-dark", "@:/ui/styles/gruvbox-dark", "b1708422b4512797657e3ec305d55de7830c68ced6b3eda32144376b1e163563"),
    ("builtin:theme-gruvbox-light", "@:/ui/styles/gruvbox-light", "e532021b382edfcf5c97064f02d3910765fc140323c813dce0f2b1f2ec8303cd"),
    ("builtin:theme-solarized-dark", "@:/ui/styles/solarized-dark", "30df72b45293669c8e9ac5b4ab6daf54db71ea8971f291b1299e1666a7d442d4"),
    ("builtin:theme-solarized-light", "@:/ui/styles/solarized-light", "ca9e860b5897263996de1e2a33d8f920781e173eff6bb8f69b706bff9471c3c4"),
    ("builtin:theme-nord", "@:/ui/styles/nord", "866db09dee1da1b44c2a2ade85d41d6fea477acf1f554c90b0869140a5ba4df0"),
    ("builtin:theme-dracula", "@:/ui/styles/dracula", "a1e684a1ab0734d998e02ce265d19741f0410065add67a6cee4e7b93a9ab3352"),
    ("builtin:theme-tokyo-night", "@:/ui/styles/tokyo-night", "fbee240a4d12f87437930669b6ae97786d22da2e6797126ecc23e58c4940aa95"),
    ("builtin:theme-catppuccin-mocha", "@:/ui/styles/catppuccin-mocha", "33757348c00135d910e4bda49aac0ad1cc09089b5c53c38802b2ad2906c0d62a"),
    ("builtin:theme-catppuccin-latte", "@:/ui/styles/catppuccin-latte", "45986bae0745ec7713f11dddec8b5dd4236ff3727a5cf41762f02c795c0688d0"),
    ("builtin:theme-one-dark", "@:/ui/styles/one-dark", "e3c4445ab24f3b01bb236dfa98f84117bf0467b7f6f01d7c861e1e475e820b22"),
    ("builtin:theme-everforest-dark", "@:/ui/styles/everforest-dark", "ffb854a09fc8118021f03b3e3d0c39e26516dd99a37be1a47778ac449c230397"),
    ("builtin:theme-everforest-light", "@:/ui/styles/everforest-light", "1b223d15cc3a5f4cbd0befe926ac97308e914f4199ece4a3696534662038a213"),
    ("builtin:theme-kanagawa", "@:/ui/styles/kanagawa", "bdbb0cbe717c19ac14bb0215c206ee030fb7fb8f1973c4d56a98a5c68f684dfd"),
    ("builtin:theme-rose-pine", "@:/ui/styles/rose-pine", "69eca5749935bc0d5c65672c15c603e6571a5d931dd6789f4d4b30415ba455ac"),
    ("builtin:theme-rose-pine-dawn", "@:/ui/styles/rose-pine-dawn", "d0f86a7f0e76a37bda75472018c5e68323ed3ebc8bbc01ccd48b69f277300591"),
    ("builtin:theme-raw-telemetry", "@:/ui/styles/raw-telemetry", "348658c1a567a142b185b131d4c884a4f1e357601015c5c4b79a1019827fd515"),
    ("builtin:theme-brutalist-concrete", "@:/ui/styles/brutalist-concrete", "4a1e4a946ccfe145d8eafa252a617cfb290c044d2e8cddd88bb681d125090219"),
    ("builtin:theme-brutalist-swiss", "@:/ui/styles/brutalist-swiss", "41c64cfea77845a07e789c792208edb7153e8e4d5e5aab3ec7019a0b45bf8412"),
    ("builtin:theme-brutalist-bunker", "@:/ui/styles/brutalist-bunker", "2eb47b6258abae93c5a97cb574bac30486bcc46a87f6f787031f8622d587ec2e"),
    ("builtin:theme-brutalist-hazard", "@:/ui/styles/brutalist-hazard", "5940d013f003d0b3edffe8d96ddbb027f3103a7aedcf870a1bf09715e05e9d8f"),
    ("builtin:thumbnail-note", "@:/thumbnail/note", "328620aabee4f0611df8f95635bb68a0b9ca191e1853b9c1bb38981a00eb652e"),
    ("builtin:thumbnail-note-field", "@:/thumbnail/note-field", "23e7e8841be5d185ab090b9f5a8db04966d042ed59d313faa07e66f01c92f322"),
    ("builtin:thumbnail-image", "@:/thumbnail/image", "254eddf15d9534e3b20c55469077aa2f24f167aa4b897a36381d3e251e4829c2"),
    ("builtin:thumbnail-chromium-read-site", "@:/thumbnail/chromium:read-site", "d2b7cf881e1529392cafb47606f37cf3334ecad3186c68dc5b273f9238175594"),
    ("builtin:thumbnail-chromium-links", "@:/thumbnail/chromium:links", "a6bd2c50df71ad5b310e1e4924cbec5b013a0c56369c8e75f831ef285e9a6078"),
    ("builtin:thumbnail-chromium-select-element", "@:/thumbnail/chromium:select-element", "d69984ad6f144c33c9a1f93c40255554cb2dfb795b97cf9558ef531544ec2a76"),
    ("builtin:thumbnail-chromium-image-list", "@:/thumbnail/chromium:image-list", "8f26ad293a155ff80d2c45f8c380a27f516c763432fe3e87f962d23045d5f1d2"),
    ("builtin:thumbnail-chromium-select-image", "@:/thumbnail/chromium:select-image", "dafd139ba861cc7eb9e83f4ec22d8c454a78fc772aee31a189f72b83103fb752"),
    ("builtin:component-files", "@:/component/sidebar/files", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar", "@:/component/sidebar/calendar", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-chromium", "@:/component/sidebar/chromium", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-month", "@:/component/sidebar/calendar-month", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-week", "@:/component/sidebar/calendar-week", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-day", "@:/component/sidebar/calendar-day", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-view-month", "@:/component/main/calendar-month", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-view-week", "@:/component/main/calendar-week", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-calendar-view-day", "@:/component/main/calendar-day", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-chats-panel", "@:/component/sidebar/chats-panel", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-chat-settings", "@:/component/sidebar/chat-settings", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-repl", "@:/component/sidebar/repl", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-library", "@:/component/sidebar/library", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-rail", "@:/component/sidebar/rail", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-notes", "@:/component/sidebar/notes", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    ("builtin:component-pinned", "@:/component/sidebar/pinned", "bddea9142df13a618f53d06a49e63216879b7408ee8824bf4c6a671c4cc554c1"),
    ("builtin:component-journal", "@:/component/sidebar/journal", "83b1b93172709c238687326cef47017e1d4aa66a01e84fdbda3a07662193f637"),
    ("builtin:component-calendars", "@:/component/sidebar/calendars", "8722aed9d42696aefc37848f93578fddbf1b3dfad70dc9d90d1500aff3497127"),
    ("builtin:component-media", "@:/component/sidebar/media", "e10b7c546dc3317fbb3193a519ab9e88481d2ebc1e161d5105c969e96638144e"),
    ("builtin:component-system", "@:/component/sidebar/system", "996a9fc1782d4368bd05ec30a68aa93a1c8832dc54fd51a462cc3d56a28c598e"),
    ("builtin:component-templates", "@:/component/sidebar/templates", "cfabcea843a59d3bcb1b3dfa19664497b60d3c4e9932a997cfa58891d69a3604"),
    ("builtin:component-themes", "@:/component/sidebar/themes", "d57f16d5778c83c6e848eaf366e8dea8d678564811d75f683dd7e1e747e26548"),
    ("builtin:component-fonts", "@:/component/sidebar/fonts", "c2ae1881c972ad76435946ca2544c68c899ee501b8a78232f3d29485867adf53"),
    ("builtin:component-components", "@:/component/sidebar/components", "a53aec68e33295d7561f1111f19fbb7e0d495d8909ad2f3a64fa4f2b08641d05"),
    ("builtin:component-thumbnails", "@:/component/sidebar/thumbnails", "921a2d3bf1c8e5572866c580ac99a52243de74eff696fb7078b313dd069f9263"),
];

/// The notes the app makes start from these: a clone of one is the new note (see template.rs, which finds them by title
/// before it looks in the vault). They are in code, never in a vault.
pub fn prefab(title: &str) -> Option<NoteOut> {
    PREFABS.iter().find(|b| b.title == title).map(|b| {
        let n = as_note(b);
        NoteOut {
            id: n.id,
            title: n.title,
            content: n.content,
            content_type: n.content_type,
            media: false,
            tags: n.tags,
            fields: n.fields.into_iter().map(|f| crate::note::FieldOut::new(f.name, f.text)).collect(),
            revision: 0,
            lock: None,
            keyring: None,
        }
    })
}

/// The `app_data` key (namespace `builtin`) that records the user deleted this built-in note.
pub fn deleted_key(id: &str) -> String {
    format!("deleted:{id}")
}

/// The `app_data` key (namespace `builtin`) that lists, a title to a line, the retired notes kept because they were edited,
/// until the page has said so.
const KEPT_KEY: &str = "retired-kept";

/// The notes `seed` puts in a vault: the guides, and the chat defaults.
fn seeded() -> impl Iterator<Item = &'static Builtin> {
    BUILTINS.iter().chain(HIDDEN.iter())
}

/// Add any built-in note the vault does not have, then retire what the app no longer ships. A note that already has the
/// id is left alone, and so is a vault where another note holds the title. One the user deleted is not brought back:
/// deleting it left a mark in `app_data`.
pub fn seed(conn: &Connection) -> Result<(), String> {
    for b in seeded() {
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
        write_note(conn, &as_note(b))?;
    }
    retire(conn)?;
    Ok(())
}

/// Whether a retired note is as the app shipped it: never saved since it was seeded, or holding the shipped text.
fn unedited(conn: &Connection, id: &str, sha: &str) -> Result<bool, String> {
    let row: Option<(i64, String)> = conn
        .query_row("SELECT revision, content FROM notes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(|e| e.to_string())?;
    Ok(row.is_some_and(|(revision, content)| revision == 0 || crate::import::sha256_hex(content.as_bytes()) == sha))
}

/// Fields only the app's own notes have, which mean nothing on an ordinary one.
const APP_FIELDS: [&str; 3] = [crate::note::SYSTEM_FIELD, SYSTEM_ICON_FIELD, "coqui:kind"];

/// Make an edited retired note an ordinary one: a new id, its title without `@:/` (made unique), without the fields only
/// the app's notes have. Returns its new title.
fn keep_as_ordinary(conn: &Connection, note: &NoteOut) -> Result<String, String> {
    let base = note.title.trim_start_matches("@:/").to_string();
    let base = if base.trim().is_empty() { note.id.trim_start_matches("builtin:").to_string() } else { base };
    crate::note::remove_note(conn, &note.id)?;
    let title = crate::template::unique_title(conn, &base)?;
    write_note(
        conn,
        &NoteIn {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.clone(),
            content: note.content.clone(),
            content_type: note.content_type.clone(),
            tags: note.tags.clone(),
            fields: note.fields.iter().filter(|f| !APP_FIELDS.contains(&f.name.as_str())).map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect(),
        },
    )?;
    Ok(title)
}

/// The settings note, made if there is none. An older vault may keep it under another id; it is moved to `SETTINGS_ID`.
fn settings_note(conn: &Connection) -> Result<NoteOut, String> {
    if let Some(n) = crate::note::load_note(conn, SETTINGS_ID)? {
        return Ok(n);
    }
    let other: Option<String> = conn
        .query_row("SELECT id FROM notes WHERE title = ?1", [SETTINGS_TITLE], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())?;
    let fields = match other.map(|id| crate::note::load_note(conn, &id)).transpose()?.flatten() {
        Some(old) => {
            crate::note::remove_note(conn, &old.id)?;
            old.fields.into_iter().filter(|f| !APP_FIELDS.contains(&f.name.as_str())).map(|f| FieldIn { name: f.name, text: f.text }).collect()
        }
        None => vec![],
    };
    write_note(conn, &NoteIn { id: SETTINGS_ID.into(), title: SETTINGS_TITLE.into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields })?;
    crate::note::load_note(conn, SETTINGS_ID)?.ok_or_else(|| "the settings note is gone".to_string())
}

/// The settings a font note held, as the settings note's `font.<role>.<setting>` fields: those it does not have yet.
fn font_fields(font: &NoteOut, settings: &NoteOut) -> Vec<FieldIn> {
    let Some(role) = font.fields.iter().find(|f| f.name == "role").map(|f| f.text.trim().to_string()).filter(|r| !r.is_empty()) else { return vec![] };
    let mut out = vec![];
    for prop in ["family", "size", "line-height", "letter-spacing", "weight", "smoothing"] {
        let name = format!("font.{role}.{prop}");
        let Some(value) = font.fields.iter().find(|f| f.name == format!("font.{prop}")).map(|f| f.text.trim()).filter(|t| !t.is_empty()) else { continue };
        if !settings.fields.iter().any(|f| f.name == name) {
            out.push(FieldIn { name, text: value.to_string() });
        }
    }
    out
}

/// Take out of the vault the notes the app no longer ships (`RETIRED`). One as shipped is deleted. One that was edited is
/// kept as an ordinary note (see `keep_as_ordinary`), and its title is listed for the page to tell (see `retired_kept`).
/// The settings note is the app's still: its old page goes, its fields stay. A font note's settings are copied onto it
/// first, so the fonts chosen are kept.
pub fn retire(conn: &Connection) -> Result<Vec<String>, String> {
    let present: Vec<&(&str, &str, &str)> = RETIRED
        .iter()
        .filter(|(id, _, _)| conn.query_row("SELECT 1 FROM notes WHERE id = ?1", [id], |_| Ok(())).optional().ok().flatten().is_some())
        .collect();
    let old_settings = present.iter().any(|(id, _, _)| *id == SETTINGS_ID)
        || conn.query_row("SELECT 1 FROM notes WHERE title = ?1 AND id != ?2", [SETTINGS_TITLE, SETTINGS_ID], |_| Ok(())).optional().map_err(|e| e.to_string())?.is_some();
    let mut kept = vec![];
    if old_settings || present.iter().any(|(id, _, _)| id.starts_with("builtin:font-")) {
        let settings = settings_note(conn)?;
        // the page it was, as shipped or as edited: an edited one is kept beside it as an ordinary note
        if let Some((_, _, sha)) = RETIRED.iter().find(|(id, _, _)| *id == SETTINGS_ID) {
            if !settings.content.is_empty() && !unedited(conn, SETTINGS_ID, sha)? {
                let title = crate::template::unique_title(conn, "settings (old page)")?;
                write_note(conn, &NoteIn { id: uuid::Uuid::new_v4().to_string(), title: title.clone(), content: settings.content.clone(), content_type: settings.content_type.clone(), tags: vec![], fields: vec![] })?;
                kept.push(title);
            }
        }
        let mut fields: Vec<FieldIn> = settings.fields.iter().filter(|f| !APP_FIELDS.contains(&f.name.as_str()) && f.name != "label").map(|f| FieldIn { name: f.name.clone(), text: f.text.clone() }).collect();
        for (id, _, _) in present.iter().filter(|(id, _, _)| id.starts_with("builtin:font-")) {
            if let Some(font) = crate::note::load_note(conn, id)? {
                let more = font_fields(&font, &settings);
                fields.extend(more);
            }
        }
        write_note(conn, &NoteIn { id: SETTINGS_ID.into(), title: SETTINGS_TITLE.into(), content: String::new(), content_type: crate::content_type::NOTE.into(), tags: vec![], fields })?;
    }
    // a delete of a shipped note left a mark, so it would not be seeded again; nothing retired is seeded, so none is needed
    for (id, _, _) in RETIRED {
        crate::app_data::delete(conn, crate::app_data::BUILTIN, &deleted_key(id))?;
    }
    for (id, _, sha) in present {
        if *id == SETTINGS_ID {
            continue;
        }
        let Some(note) = crate::note::load_note(conn, id)? else { continue };
        if unedited(conn, id, sha)? {
            crate::note::remove_note(conn, id)?;
        } else {
            kept.push(keep_as_ordinary(conn, &note)?);
        }
    }
    if !kept.is_empty() {
        let mut all = crate::app_data::get(conn, crate::app_data::BUILTIN, KEPT_KEY)?.unwrap_or_default();
        for t in &kept {
            if !all.is_empty() {
                all.push('\n');
            }
            all.push_str(t);
        }
        crate::app_data::set(conn, crate::app_data::BUILTIN, KEPT_KEY, &all)?;
    }
    Ok(kept)
}

/// The retired notes kept because they were edited, by their new titles, once: asking clears the list.
pub fn take_retired_kept(conn: &Connection) -> Result<Vec<String>, String> {
    let all = crate::app_data::get(conn, crate::app_data::BUILTIN, KEPT_KEY)?.unwrap_or_default();
    crate::app_data::delete(conn, crate::app_data::BUILTIN, KEPT_KEY)?;
    Ok(all.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect())
}

#[tauri::command(async)]
pub fn retired_kept(state: crate::session::VaultState) -> Result<Vec<String>, String> {
    let guard = crate::vault::hold(&state.session);
    let s = guard.as_ref().ok_or_else(crate::note::no_vault)?;
    take_retired_kept(&s.conn)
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
    for b in seeded() {
        restore_one_builtin(conn, b, &mut out)?;
    }
    Ok(out)
}

/// What a person calls a built-in: its title, the last part of its title, its label and its id, in any case.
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
        return Err("restore which note? Give its title, such as How to write a note".into());
    }
    let exact: Vec<&Builtin> = seeded().filter(|b| names_of(b).contains(&q)).collect();
    let found = if exact.is_empty() { seeded().filter(|b| names_of(b).iter().any(|n| n.contains(&q))).collect() } else { exact };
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
pub async fn restore_initial_notes(state: crate::session::VaultState) -> Result<Restored, String> {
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
pub async fn restore_initial_note(state: crate::session::VaultState, name: String) -> Result<Restored, String> {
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
    use crate::note::{find_note_id, load_note};

    fn guide() -> &'static Builtin {
        &BUILTINS[0]
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM notes", [], |r| r.get(0)).unwrap()
    }

    fn put(conn: &Connection, id: &str, title: &str, content: &str, fields: &[(&str, &str)]) {
        // as an older app seeded it: straight into the tables, so a `coqui:system` field is allowed
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES (?1, ?2, ?3, 'text/vnd.coqui', '2026-01-01', '2026-01-01')", rusqlite::params![id, title, content]).unwrap();
        for (i, (n, t)) in fields.iter().enumerate() {
            conn.execute("INSERT INTO note_field (note_id, name, value_type, value_text, ord) VALUES (?1, ?2, 'text', ?3, ?4)", rusqlite::params![id, n, t, i as i64]).unwrap();
        }
    }

    #[test]
    fn a_new_vault_has_the_guides_and_nothing_else_it_lists() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let titles: Vec<String> = conn.prepare("SELECT title FROM notes ORDER BY title").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(
            titles,
            [
                "@:/template/chat",
                "Common gotchas",
                "Hotkeys",
                "How WYSIWYG mode works",
                "How to make charts",
                "How to read feeds",
                "How to share notes with an AI",
                "How to use notes",
                "How to use scripts",
                "How to use tags",
                "How to use the REPL",
                "How to write a note",
                "How to write scheme"
            ]
        );
        let internal = internal_ids(&conn).unwrap();
        assert!(internal.contains(CHAT_DEFAULTS_ID) && internal.contains(SETTINGS_ID) && !internal.contains(guide().id));
        let id = find_note_id(&conn, "How to write a note").unwrap();
        assert_eq!(load_note(&conn, &id).unwrap().unwrap().content, guide().content);
        assert_eq!(crate::note::find_note_for_open(&conn, "How to write a").unwrap(), guide().id);
    }

    #[test]
    fn the_notes_the_app_makes_start_from_prefabs_in_code() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        for b in PREFABS {
            assert!(crate::content_type::is_template(b.content_type), "{}", b.title);
            assert!(load_note(&conn, b.id).unwrap().is_none(), "{} is not a note", b.title);
            assert_eq!(prefab(b.title).unwrap().title, b.title);
            let html = crate::note::render_page(None, b.content, b.content_type, None);
            assert!(!html.contains("class=\"error\""), "{}: {html}", b.title);
        }
        let date: jiff::civil::Date = "2026-11-18".parse().unwrap();
        let day = crate::journal::open_in(&conn, Some("2026-11-18"), date).unwrap();
        assert_eq!((day.note.title.as_str(), day.note.tags.clone()), ("2026/11/18", vec!["Journal".to_string()]));
        assert_eq!(day.note.content, crate::journal::prefab_content(date));
        let a = crate::template::prefab_in(&conn, "@:/template/annotation", "x", &Default::default()).unwrap();
        assert!(a.fields.iter().any(|f| f.name == "icon" && f.text == "icon:book-open-text"));
        assert!(!a.fields.iter().any(|f| f.name == "label"), "a template's label is the template's, not the note's");
        // a note of the user's with a prefab's title is not what the app makes from
        let mut found = crate::citation::Citation { entry_type: "book".into(), ..Default::default() };
        found.set("title", "The Mountain Is You");
        found.set("author", "Wiest, Brianna");
        found.set("year", "2020");
        let title = crate::citation::create_reference(&conn, "/a/b.pdf", &found).unwrap();
        let r = load_note(&conn, &find_note_id(&conn, &title).unwrap()).unwrap().unwrap();
        assert_eq!(r.tags, ["bibtex"]);
        assert!(r.content.contains("| year | <view field=\"year\"/> |"), "{}", r.content);
    }

    #[test]
    fn retiring_deletes_what_was_shipped_and_keeps_what_was_edited_as_an_ordinary_note() {
        let conn = crate::db::open_scratch().unwrap();
        let (theme, sha) = RETIRED.iter().find(|(id, _, _)| *id == "builtin:theme-nord").map(|(id, _, sha)| (*id, *sha)).unwrap();
        let _ = sha;
        // as shipped, by its revision; and edited, by its text
        put(&conn, theme, "@:/ui/styles/nord", "/* nord */", &[("coqui:system", "theme"), ("coqui:theme", "true")]);
        put(&conn, "builtin:theme-dracula", "@:/ui/styles/dracula", "/* mine */", &[("coqui:system", "theme"), ("coqui:theme", "true")]);
        conn.execute("UPDATE notes SET revision = 3 WHERE id = 'builtin:theme-dracula'", []).unwrap();
        put(&conn, "builtin:component-rail", "@:/component/rail", "", &[("coqui:kind", "component")]);
        put(&conn, "builtin:settings", "@:/settings", "<script>old page</script>", &[("coqui:system", "setting"), ("label", "Settings"), ("ui.theme", "@:/ui/styles/nord")]);
        put(&conn, "builtin:font-mono", "@:/ui/fonts/mono", "", &[("coqui:system", "font"), ("role", "mono"), ("font.family", "Menlo, monospace"), ("font.size", "")]);
        crate::app_data::set(&conn, crate::app_data::BUILTIN, &deleted_key("builtin:theme-kanagawa"), "1").unwrap();
        seed(&conn).unwrap();

        for id in [theme, "builtin:theme-dracula", "builtin:component-rail", "builtin:font-mono"] {
            assert!(load_note(&conn, id).unwrap().is_none(), "{id}");
        }
        let kept = take_retired_kept(&conn).unwrap();
        assert_eq!(kept, ["ui/styles/dracula"]);
        assert!(take_retired_kept(&conn).unwrap().is_empty(), "it is told once");
        let mine = load_note(&conn, &find_note_id(&conn, "ui/styles/dracula").unwrap()).unwrap().unwrap();
        assert_eq!(mine.content, "/* mine */");
        assert!(!crate::note::is_builtin_id(&mine.id));
        assert_eq!(mine.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["coqui:theme"]);
        // the settings: the page is gone, the choices stay, and the font chosen is on it now
        let s = load_note(&conn, SETTINGS_ID).unwrap().unwrap();
        assert_eq!(s.content, "");
        let field = |name: &str| s.fields.iter().find(|f| f.name == name).map(|f| f.text.as_str());
        assert_eq!((field("ui.theme"), field("font.mono.family"), field("font.mono.size"), field("label")), (Some("@:/ui/styles/nord"), Some("Menlo, monospace"), None, None));
        assert!(crate::app_data::list(&conn, crate::app_data::BUILTIN).unwrap().is_empty(), "no marks are left");
        // a second open changes nothing
        let n = count(&conn);
        seed(&conn).unwrap();
        assert_eq!(count(&conn), n);
    }

    #[test]
    fn settings_kept_under_another_id_are_moved_to_the_settings_note() {
        let conn = crate::db::open_scratch().unwrap();
        put(&conn, "old-settings", "@:/settings", "", &[("ui.theme", "@:/ui/styles/nord"), ("ui.sidebar-icon-size", "20")]);
        seed(&conn).unwrap();
        assert!(load_note(&conn, "old-settings").unwrap().is_none());
        let s = load_note(&conn, SETTINGS_ID).unwrap().unwrap();
        assert_eq!(s.title, SETTINGS_TITLE);
        assert!(s.fields.iter().any(|f| f.name == "ui.sidebar-icon-size" && f.text == "20"));
    }

    #[test]
    fn every_retired_note_has_a_hash_and_none_is_still_shipped() {
        for (id, title, sha) in RETIRED {
            assert!(id.starts_with("builtin:") && !title.is_empty() && sha.len() == 64, "{id}");
            assert!(!seeded().any(|b| b.id == *id), "{id} is seeded still");
        }
    }

    #[test]
    fn restore_named_puts_back_a_guide_by_title_or_short_name() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(&conn, &NoteIn { content: "edited".into(), ..as_note(guide()) }).unwrap();
        for name in ["How to write a note", "how-to-write", "builtin:how-to-write"] {
            let r = restore_named(&conn, name).unwrap();
            assert_eq!(r.restored.len(), 1, "{name}");
            assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, guide().content);
        }
        assert!(restore_named(&conn, "how to write").unwrap_err().contains("could be any of"));
        assert!(restore_named(&conn, "no such note").unwrap_err().contains("no initial note"));
        assert!(restore_named(&conn, "  ").is_err());
    }

    #[test]
    fn restoring_brings_back_deleted_and_edited_builtins_and_clears_the_mark() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        crate::note::remove_note(&conn, BUILTINS[1].id).unwrap();
        write_note(&conn, &NoteIn { content: "my own version".into(), ..as_note(guide()) }).unwrap();
        seed(&conn).unwrap();
        assert!(load_note(&conn, BUILTINS[1].id).unwrap().is_none(), "a delete sticks until a restore");
        let r = restore(&conn).unwrap();
        assert_eq!(r.restored.len(), seeded().count());
        assert!(r.skipped.is_empty());
        assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, guide().content);
        assert!(load_note(&conn, BUILTINS[1].id).unwrap().is_some());
        assert!(crate::app_data::list(&conn, crate::app_data::BUILTIN).unwrap().is_empty());
    }

    #[test]
    fn restoring_leaves_a_note_that_holds_a_builtins_title_and_names_it() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { id: "mine".into(), title: "How to write a note".into(), content: "x".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() }).unwrap();
        let r = restore(&conn).unwrap();
        assert_eq!(r.skipped, vec!["How to write a note".to_string()]);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "x");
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
            .query_row("SELECT count(dst_id), count(*) - count(dst_id) FROM note_edge WHERE src_id = ?1", [guide().id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        // four links name the guide itself (two as tags, two in double brackets), one names Common gotchas, one names How to
        // use scripts and one names a note that does not exist; the URLs are not edges, and the examples inside code tags are
        // not links
        assert_eq!((resolved, dangling), (6, 1));
    }

    #[test]
    fn common_gotchas_links_only_to_the_guides_and_runs_nothing() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        let gotchas = &BUILTINS[2];
        let mut stmt = conn.prepare("SELECT n.title FROM note_edge e LEFT JOIN notes n ON n.id = e.dst_id WHERE e.src_id = ?1").unwrap();
        let mut to: Vec<Option<String>> = stmt.query_map([gotchas.id], |r| r.get(0)).unwrap().flatten().collect();
        to.sort();
        // every example in it is in backticks, so the only links are to the two guides
        assert_eq!(to, [Some("How to write a note".to_string()), Some("How to write scheme".to_string())]);
        let parsed = crate::markup::parse_full(gotchas.content);
        assert!(parsed.errors.is_empty(), "{:?}", parsed.errors);
        let html = crate::node::to_html(&parsed.tree);
        assert!(!html.contains("<view") && !html.contains("<script"));
    }

    fn help() -> impl Iterator<Item = &'static Builtin> {
        BUILTINS.iter().filter(|b| b.tags.contains(&HELP_TAG))
    }

    #[test]
    fn the_help_guides_are_tagged_parse_cleanly_and_link_only_to_notes_that_exist() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        assert_eq!(help().count(), 9);
        for b in help() {
            let parsed = crate::markup::parse_full(b.content);
            assert!(parsed.errors.is_empty(), "{}: {:?}", b.title, parsed.errors);
            assert_eq!(b.content.lines().next(), Some(format!("# {}", b.title).as_str()), "{}: its `#` is its title", b.title);
            let html = crate::node::to_html(&parsed.tree);
            assert!(!html.contains("<script") && !html.contains("<view"), "{} runs something: its examples belong in code", b.title);
            let note = load_note(&conn, b.id).unwrap().unwrap();
            assert_eq!(note.tags, [HELP_TAG], "{}", b.title);
            let dangling: i64 = conn.query_row("SELECT count(*) FROM note_edge WHERE src_id = ?1 AND dst_id IS NULL", [b.id], |r| r.get(0)).unwrap();
            assert_eq!(dangling, 0, "{} links to a note that is not there", b.title);
        }
    }

    /// `docs/<title>.md` is made from `docs/<title>.rana` by `rana -o md` (`pnpm guides`), so the two are never edited apart.
    #[test]
    fn the_markdown_of_each_help_guide_is_what_rana_makes_of_it() {
        for b in help() {
            let (md, errors) = rana::convert::export(b.content, rana::convert::Format::Markdown, b.title).unwrap();
            assert!(errors.is_empty(), "{}: {errors:?}", b.title);
            let path = format!("{}/../docs/{}.md", env!("CARGO_MANIFEST_DIR"), b.title);
            assert!(std::fs::read_to_string(&path).is_ok_and(|on_disk| on_disk == md), "{path} is not what `rana -o md` makes of its .rana: run `pnpm guides`");
        }
    }

    #[test]
    fn seeding_again_changes_nothing_and_keeps_the_users_edits() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(&conn, &NoteIn { content: "my own version".into(), ..as_note(guide()) }).unwrap();
        seed(&conn).unwrap();
        assert_eq!(count(&conn), seeded().count() as i64);
        assert_eq!(load_note(&conn, guide().id).unwrap().unwrap().content, "my own version");
    }

    #[test]
    fn a_renamed_guide_is_not_brought_back() {
        let conn = crate::db::open_scratch().unwrap();
        seed(&conn).unwrap();
        write_note(&conn, &NoteIn { title: "Note cheat sheet".into(), ..as_note(guide()) }).unwrap();
        seed(&conn).unwrap();
        assert_eq!(count(&conn), seeded().count() as i64);
        assert!(find_note_id(&conn, "How to write a note").is_err());
    }

    #[test]
    fn a_note_that_already_has_the_title_is_left_alone() {
        let conn = crate::db::open_scratch().unwrap();
        write_note(&conn, &NoteIn { id: "mine".into(), title: "How to write a note".into(), content: "mine".into(), tags: vec![], fields: vec![], content_type: crate::content_type::NOTE.into() }).unwrap();
        seed(&conn).unwrap();
        assert_eq!(count(&conn), seeded().count() as i64);
        assert_eq!(load_note(&conn, "mine").unwrap().unwrap().content, "mine");
    }

    #[test]
    fn the_guide_parses_cleanly_and_shows_its_examples_as_typed() {
        let p = crate::markup::parse_full(guide().content);
        assert!(p.errors.is_empty(), "{:?}", p.errors);
        let html = crate::node::to_html(&p.tree);
        assert!(html.contains("&lt;view note=&quot;Dose table&quot;/&gt;"));
        assert!(html.contains("<code>&lt;link to=&quot;No such note yet&quot;/&gt;</code>"));
        assert!(!html.contains("<view"));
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
        let kind = |id: &str| load_note(&conn, id).unwrap().unwrap().fields.iter().find(|f| f.name == crate::note::SYSTEM_FIELD).map(|f| f.text.clone());
        assert_eq!(kind(CHAT_DEFAULTS_ID).as_deref(), Some("template"));
        let mine = NoteIn { id: "mine".into(), title: "Mine".into(), content: "x".into(), tags: vec![], fields: vec![FieldIn { name: crate::note::SYSTEM_FIELD.into(), text: "theme".into() }], content_type: crate::content_type::NOTE.into() };
        assert!(write_note(&conn, &mine).unwrap_err().contains("coqui:system"));
        assert!(load_note(&conn, "mine").unwrap().is_none());
        conn.execute("INSERT INTO notes (id, title, content, content_type, created, modified) VALUES ('forced', 'Forced', 'x', 'text/vnd.coqui', '2026-01-01', '2026-01-01')", []).unwrap();
        conn.execute("INSERT INTO note_field (note_id, name, value_type, value_text) VALUES ('forced', 'coqui:system', 'text', 'theme')", []).unwrap();
        assert_eq!(kind("forced"), None);
        let copy = crate::note::clone_note(&conn, CHAT_DEFAULTS_ID, "My chat").unwrap();
        assert_eq!(kind(&copy), None);
    }
}
