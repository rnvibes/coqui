// The themes the app ships: a palette and three fonts each. Generated from the old theme stylesheets; the rules they
// shared are ui/theme-base.css. Settings copies a theme's colors and fonts into the settings note when it is picked,
// so what is applied is always what the settings note holds (see settings.js).

export const THEMES = [
  {
    "id": "folio",
    "label": "Folio",
    "scheme": "light",
    "colors": {
      "bg-surface": "#f3f3f3",
      "bg-hatch": "#e7e7e7",
      "text-main": "#1c1c1c",
      "text-muted": "#555555",
      "border-strong": "#1c1c1c",
      "border-subtle": "#cdcdcd",
      "border-faint": "#e0e0e0",
      "accent": "#b02f2b",
      "on-accent": "#f3f3f3",
      "on-status": "#f3f3f3",
      "status-info": "#3a3a3a",
      "status-info-ink": "#3a3a3a",
      "status-warn": "#8c2420",
      "status-warn-ink": "#8c2420",
      "status-tip": "#4a4a4a",
      "status-tip-ink": "#4a4a4a",
      "status-danger": "#b02f2b",
      "status-danger-ink": "#b02f2b",
      "status-note": "#555555",
      "status-note-ink": "#555555",
      "syn-heading": "#1c1c1c",
      "syn-keyword": "#b02f2b",
      "syn-string": "#505050",
      "syn-number": "#383838",
      "syn-tag": "#383838",
      "syn-attr": "#5e5e5e",
      "syn-prop": "#5e5e5e",
      "syn-accent": "#8c2420",
      "syn-comment": "#686868",
      "syn-punct": "#6e6e6e"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(28 28 28 / 0.16)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(28 28 28 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(28 28 28 / 0.22)",
      "--current-bg": "color-mix(in srgb, var(--text-main) 7%, var(--bg-surface))",
      "--current-border": "color-mix(in srgb, var(--accent) 38%, var(--bg-surface))",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%",
      "--measure": "min(46rem, 68ch)"
    },
    "fonts": {
      "system": {
        "family": "system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Charter, \"Iowan Old Style\", \"Palatino Linotype\", Georgia, serif",
        "size": "17px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"SF Mono\", \"JetBrains Mono\", Menlo, Consolas, ui-monospace, monospace",
        "size": "14px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "folio-night",
    "label": "Folio Night",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#1b1b1b",
      "bg-hatch": "#262626",
      "text-main": "#e4e4e4",
      "text-muted": "#a0a0a0",
      "border-strong": "#e4e4e4",
      "border-subtle": "#404040",
      "border-faint": "#2e2e2e",
      "aurora-1": "#d9553a",
      "aurora-2": "#e8903f",
      "aurora-3": "#a8332e",
      "accent": "#e8645e",
      "on-accent": "#1b1b1b",
      "on-status": "#1b1b1b",
      "status-info": "#c4c4c4",
      "status-info-ink": "#c4c4c4",
      "status-warn": "#d9807a",
      "status-warn-ink": "#d9807a",
      "status-tip": "#b4b4b4",
      "status-tip-ink": "#b4b4b4",
      "status-danger": "#ef6f68",
      "status-danger-ink": "#ef6f68",
      "status-note": "#a0a0a0",
      "status-note-ink": "#a0a0a0",
      "syn-heading": "#e4e4e4",
      "syn-keyword": "#e8645e",
      "syn-string": "#bcbcbc",
      "syn-number": "#d0d0d0",
      "syn-tag": "#d0d0d0",
      "syn-attr": "#a8a8a8",
      "syn-prop": "#a8a8a8",
      "syn-accent": "#d9807a",
      "syn-comment": "#8f8f8f",
      "syn-punct": "#8a8a8a"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(10 10 10 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--current-bg": "color-mix(in srgb, var(--text-main) 9%, var(--bg-surface))",
      "--current-border": "color-mix(in srgb, var(--accent) 45%, var(--bg-surface))",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%",
      "--measure": "min(46rem, 68ch)"
    },
    "fonts": {
      "system": {
        "family": "system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Charter, \"Iowan Old Style\", \"Palatino Linotype\", Georgia, serif",
        "size": "17px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"SF Mono\", \"JetBrains Mono\", Menlo, Consolas, ui-monospace, monospace",
        "size": "14px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "coqui-default",
    "label": "Coqui Default",
    "scheme": "light",
    "colors": {
      "bg-surface": "#fbfaf7",
      "bg-hatch": "#f0eee8",
      "text-main": "#1b1a17",
      "text-muted": "#6a675f",
      "border-strong": "#1b1a17",
      "border-subtle": "#c9c5ba",
      "border-faint": "#e3e0d7",
      "accent": "#2f4bd8",
      "on-accent": "#ffffff",
      "on-status": "#fbfaf7",
      "status-info": "#1f5fbf",
      "status-info-ink": "#1f5fbf",
      "status-warn": "#a35a00",
      "status-warn-ink": "#a35a00",
      "status-tip": "#1b7a43",
      "status-tip-ink": "#1b7a43",
      "status-danger": "#b00020",
      "status-danger-ink": "#b00020",
      "status-note": "#6a675f",
      "status-note-ink": "#6a675f",
      "syn-heading": "#1d5fa8",
      "syn-keyword": "#1d5fa8",
      "syn-string": "#a3441f",
      "syn-number": "#1d7a5a",
      "syn-tag": "#1d7a5a",
      "syn-attr": "#7b4fb3",
      "syn-prop": "#7b4fb3",
      "syn-accent": "#b4541a",
      "syn-comment": "#6a737d",
      "syn-punct": "#8a8f98"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.18)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(0 0 0 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(0 0 0 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "coqui-dark",
    "label": "Coqui Dark",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#17171a",
      "bg-hatch": "#1f1f23",
      "text-main": "#ececea",
      "text-muted": "#9c9a92",
      "border-strong": "#ececea",
      "border-subtle": "#3a3a40",
      "border-faint": "#2a2a2f",
      "accent": "#7b93ff",
      "on-accent": "#111111",
      "on-status": "#111111",
      "status-info": "#6aa6ff",
      "status-info-ink": "#6aa6ff",
      "status-warn": "#f0a24a",
      "status-warn-ink": "#f0a24a",
      "status-tip": "#5fcf8a",
      "status-tip-ink": "#5fcf8a",
      "status-danger": "#ff6b7d",
      "status-danger-ink": "#ff6b7d",
      "status-note": "#9c9a92",
      "status-note-ink": "#9c9a92",
      "syn-heading": "#7bb0ff",
      "syn-keyword": "#7bb0ff",
      "syn-string": "#e8a07a",
      "syn-number": "#5fcf8a",
      "syn-tag": "#5fcf8a",
      "syn-attr": "#b99bf0",
      "syn-prop": "#b99bf0",
      "syn-accent": "#f0a24a",
      "syn-comment": "#8b919c",
      "syn-punct": "#7d8190"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "tomorrow-day",
    "label": "Tomorrow Day",
    "scheme": "light",
    "colors": {
      "bg-surface": "#ffffff",
      "bg-hatch": "#efefef",
      "text-main": "#4d4d4c",
      "text-muted": "#6f716d",
      "border-strong": "#4d4d4c",
      "border-subtle": "#d6d6d6",
      "border-faint": "#e6e6e6",
      "accent": "#4271ae",
      "on-accent": "#ffffff",
      "on-status": "#ffffff",
      "status-info": "#4271ae",
      "status-info-ink": "#375e92",
      "status-warn": "#f5871f",
      "status-warn-ink": "#b05a0a",
      "status-tip": "#718c00",
      "status-tip-ink": "#576d00",
      "status-danger": "#c82829",
      "status-danger-ink": "#b02223",
      "status-note": "#8e908c",
      "status-note-ink": "#6f716d",
      "syn-heading": "#4271ae",
      "syn-keyword": "#8959a8",
      "syn-string": "#5c7400",
      "syn-number": "#c8700f",
      "syn-tag": "#c82829",
      "syn-attr": "#c8700f",
      "syn-prop": "#2f8087",
      "syn-accent": "#c8700f",
      "syn-comment": "#8e908c",
      "syn-punct": "#8e908c"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.16)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(0 0 0 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(0 0 0 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "tomorrow-night",
    "label": "Tomorrow Night",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#1d1f21",
      "bg-hatch": "#282a2e",
      "text-main": "#c5c8c6",
      "text-muted": "#969896",
      "border-strong": "#c5c8c6",
      "border-subtle": "#373b41",
      "border-faint": "#2c2f33",
      "accent": "#81a2be",
      "on-accent": "#1d1f21",
      "on-status": "#1d1f21",
      "status-info": "#81a2be",
      "status-info-ink": "#81a2be",
      "status-warn": "#de935f",
      "status-warn-ink": "#de935f",
      "status-tip": "#b5bd68",
      "status-tip-ink": "#b5bd68",
      "status-danger": "#cc6666",
      "status-danger-ink": "#cc6666",
      "status-note": "#969896",
      "status-note-ink": "#969896",
      "syn-heading": "#81a2be",
      "syn-keyword": "#b294bb",
      "syn-string": "#b5bd68",
      "syn-number": "#de935f",
      "syn-tag": "#cc6666",
      "syn-attr": "#de935f",
      "syn-prop": "#8abeb7",
      "syn-accent": "#de935f",
      "syn-comment": "#969896",
      "syn-punct": "#969896"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "gruvbox-light",
    "label": "Gruvbox Light",
    "scheme": "light",
    "colors": {
      "bg-surface": "#fbf1c7",
      "bg-hatch": "#ebdbb2",
      "text-main": "#3c3836",
      "text-muted": "#665c54",
      "border-strong": "#3c3836",
      "border-subtle": "#d5c4a1",
      "border-faint": "#ebdbb2",
      "accent": "#076678",
      "on-accent": "#fbf1c7",
      "on-status": "#fbf1c7",
      "status-info": "#076678",
      "status-info-ink": "#076678",
      "status-warn": "#b57614",
      "status-warn-ink": "#9d650f",
      "status-tip": "#79740e",
      "status-tip-ink": "#64600b",
      "status-danger": "#9d0006",
      "status-danger-ink": "#9d0006",
      "status-note": "#7c6f64",
      "status-note-ink": "#665c54",
      "syn-heading": "#076678",
      "syn-keyword": "#9d0006",
      "syn-string": "#79740e",
      "syn-number": "#8f3f71",
      "syn-tag": "#af3a03",
      "syn-attr": "#b57614",
      "syn-prop": "#427b58",
      "syn-accent": "#af3a03",
      "syn-comment": "#928374",
      "syn-punct": "#7c6f64"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(60 56 54 / 0.16)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(60 56 54 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(60 56 54 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "gruvbox-dark",
    "label": "Gruvbox Dark",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#282828",
      "bg-hatch": "#3c3836",
      "text-main": "#ebdbb2",
      "text-muted": "#a89984",
      "border-strong": "#ebdbb2",
      "border-subtle": "#504945",
      "border-faint": "#3c3836",
      "accent": "#83a598",
      "on-accent": "#282828",
      "on-status": "#282828",
      "status-info": "#83a598",
      "status-info-ink": "#83a598",
      "status-warn": "#fabd2f",
      "status-warn-ink": "#fabd2f",
      "status-tip": "#b8bb26",
      "status-tip-ink": "#b8bb26",
      "status-danger": "#fb4934",
      "status-danger-ink": "#fb4934",
      "status-note": "#a89984",
      "status-note-ink": "#a89984",
      "syn-heading": "#83a598",
      "syn-keyword": "#fb4934",
      "syn-string": "#b8bb26",
      "syn-number": "#d3869b",
      "syn-tag": "#fe8019",
      "syn-attr": "#fabd2f",
      "syn-prop": "#8ec07c",
      "syn-accent": "#fe8019",
      "syn-comment": "#928374",
      "syn-punct": "#a89984"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "solarized-light",
    "label": "Solarized Light",
    "scheme": "light",
    "colors": {
      "bg-surface": "#fdf6e3",
      "bg-hatch": "#eee8d5",
      "text-main": "#586e75",
      "text-muted": "#657b83",
      "border-strong": "#586e75",
      "border-subtle": "#d9d2be",
      "border-faint": "#eee8d5",
      "accent": "#268bd2",
      "on-accent": "#fdf6e3",
      "on-status": "#fdf6e3",
      "status-info": "#268bd2",
      "status-info-ink": "#1e6fa8",
      "status-warn": "#b58900",
      "status-warn-ink": "#8a6800",
      "status-tip": "#859900",
      "status-tip-ink": "#647300",
      "status-danger": "#dc322f",
      "status-danger-ink": "#b82522",
      "status-note": "#93a1a1",
      "status-note-ink": "#657b83",
      "syn-heading": "#268bd2",
      "syn-keyword": "#859900",
      "syn-string": "#2aa198",
      "syn-number": "#d33682",
      "syn-tag": "#dc322f",
      "syn-attr": "#b58900",
      "syn-prop": "#2aa198",
      "syn-accent": "#cb4b16",
      "syn-comment": "#93a1a1",
      "syn-punct": "#839496"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 43 54 / 0.14)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(0 43 54 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(0 43 54 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "solarized-dark",
    "label": "Solarized Dark",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#002b36",
      "bg-hatch": "#073642",
      "text-main": "#93a1a1",
      "text-muted": "#657b83",
      "border-strong": "#93a1a1",
      "border-subtle": "#094554",
      "border-faint": "#073642",
      "accent": "#268bd2",
      "on-accent": "#fdf6e3",
      "on-status": "#002b36",
      "status-info": "#268bd2",
      "status-info-ink": "#268bd2",
      "status-warn": "#b58900",
      "status-warn-ink": "#b58900",
      "status-tip": "#859900",
      "status-tip-ink": "#859900",
      "status-danger": "#dc322f",
      "status-danger-ink": "#dc322f",
      "status-note": "#657b83",
      "status-note-ink": "#839496",
      "syn-heading": "#268bd2",
      "syn-keyword": "#859900",
      "syn-string": "#2aa198",
      "syn-number": "#d33682",
      "syn-tag": "#dc322f",
      "syn-attr": "#b58900",
      "syn-prop": "#2aa198",
      "syn-accent": "#cb4b16",
      "syn-comment": "#586e75",
      "syn-punct": "#657b83"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "nord",
    "label": "Nord",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#2e3440",
      "bg-hatch": "#3b4252",
      "text-main": "#e5e9f0",
      "text-muted": "#9aa5b8",
      "border-strong": "#d8dee9",
      "border-subtle": "#434c5e",
      "border-faint": "#3b4252",
      "accent": "#88c0d0",
      "on-accent": "#2e3440",
      "on-status": "#2e3440",
      "status-info": "#88c0d0",
      "status-info-ink": "#88c0d0",
      "status-warn": "#ebcb8b",
      "status-warn-ink": "#ebcb8b",
      "status-tip": "#a3be8c",
      "status-tip-ink": "#a3be8c",
      "status-danger": "#bf616a",
      "status-danger-ink": "#bf616a",
      "status-note": "#81a1c1",
      "status-note-ink": "#81a1c1",
      "syn-heading": "#88c0d0",
      "syn-keyword": "#81a1c1",
      "syn-string": "#a3be8c",
      "syn-number": "#b48ead",
      "syn-tag": "#bf616a",
      "syn-attr": "#ebcb8b",
      "syn-prop": "#8fbcbb",
      "syn-accent": "#d08770",
      "syn-comment": "#616e88",
      "syn-punct": "#9aa5b8"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "dracula",
    "label": "Dracula",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#282a36",
      "bg-hatch": "#343746",
      "text-main": "#f8f8f2",
      "text-muted": "#9ea8c9",
      "border-strong": "#f8f8f2",
      "border-subtle": "#44475a",
      "border-faint": "#343746",
      "accent": "#bd93f9",
      "on-accent": "#282a36",
      "on-status": "#282a36",
      "status-info": "#8be9fd",
      "status-info-ink": "#8be9fd",
      "status-warn": "#ffb86c",
      "status-warn-ink": "#ffb86c",
      "status-tip": "#50fa7b",
      "status-tip-ink": "#50fa7b",
      "status-danger": "#ff5555",
      "status-danger-ink": "#ff5555",
      "status-note": "#bd93f9",
      "status-note-ink": "#bd93f9",
      "syn-heading": "#bd93f9",
      "syn-keyword": "#ff79c6",
      "syn-string": "#f1fa8c",
      "syn-number": "#bd93f9",
      "syn-tag": "#ff79c6",
      "syn-attr": "#50fa7b",
      "syn-prop": "#8be9fd",
      "syn-accent": "#ffb86c",
      "syn-comment": "#6272a4",
      "syn-punct": "#9ea8c9"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.55)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "tokyo-night",
    "label": "Tokyo Night",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#1a1b26",
      "bg-hatch": "#24283b",
      "text-main": "#c0caf5",
      "text-muted": "#787c99",
      "border-strong": "#c0caf5",
      "border-subtle": "#3b4261",
      "border-faint": "#292e42",
      "accent": "#7aa2f7",
      "on-accent": "#1a1b26",
      "on-status": "#1a1b26",
      "status-info": "#7aa2f7",
      "status-info-ink": "#7aa2f7",
      "status-warn": "#e0af68",
      "status-warn-ink": "#e0af68",
      "status-tip": "#9ece6a",
      "status-tip-ink": "#9ece6a",
      "status-danger": "#f7768e",
      "status-danger-ink": "#f7768e",
      "status-note": "#bb9af7",
      "status-note-ink": "#bb9af7",
      "syn-heading": "#7aa2f7",
      "syn-keyword": "#bb9af7",
      "syn-string": "#9ece6a",
      "syn-number": "#ff9e64",
      "syn-tag": "#f7768e",
      "syn-attr": "#e0af68",
      "syn-prop": "#7dcfff",
      "syn-accent": "#ff9e64",
      "syn-comment": "#565f89",
      "syn-punct": "#787c99"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.55)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "catppuccin-latte",
    "label": "Catppuccin Latte",
    "scheme": "light",
    "colors": {
      "bg-surface": "#eff1f5",
      "bg-hatch": "#e6e9ef",
      "text-main": "#4c4f69",
      "text-muted": "#6c6f85",
      "border-strong": "#4c4f69",
      "border-subtle": "#ccd0da",
      "border-faint": "#dce0e8",
      "accent": "#8839ef",
      "on-accent": "#eff1f5",
      "on-status": "#eff1f5",
      "status-info": "#1e66f5",
      "status-info-ink": "#1752c7",
      "status-warn": "#df8e1d",
      "status-warn-ink": "#a8680e",
      "status-tip": "#40a02b",
      "status-tip-ink": "#317c20",
      "status-danger": "#d20f39",
      "status-danger-ink": "#b00c2f",
      "status-note": "#8839ef",
      "status-note-ink": "#6e29c9",
      "syn-heading": "#1e66f5",
      "syn-keyword": "#8839ef",
      "syn-string": "#40a02b",
      "syn-number": "#fe640b",
      "syn-tag": "#d20f39",
      "syn-attr": "#df8e1d",
      "syn-prop": "#179299",
      "syn-accent": "#fe640b",
      "syn-comment": "#8c8fa1",
      "syn-punct": "#7c7f93"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(76 79 105 / 0.14)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(76 79 105 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(76 79 105 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "catppuccin-mocha",
    "label": "Catppuccin Mocha",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#1e1e2e",
      "bg-hatch": "#313244",
      "text-main": "#cdd6f4",
      "text-muted": "#a6adc8",
      "border-strong": "#cdd6f4",
      "border-subtle": "#45475a",
      "border-faint": "#313244",
      "accent": "#cba6f7",
      "on-accent": "#1e1e2e",
      "on-status": "#1e1e2e",
      "status-info": "#89b4fa",
      "status-info-ink": "#89b4fa",
      "status-warn": "#f9e2af",
      "status-warn-ink": "#f9e2af",
      "status-tip": "#a6e3a1",
      "status-tip-ink": "#a6e3a1",
      "status-danger": "#f38ba8",
      "status-danger-ink": "#f38ba8",
      "status-note": "#cba6f7",
      "status-note-ink": "#cba6f7",
      "syn-heading": "#89b4fa",
      "syn-keyword": "#cba6f7",
      "syn-string": "#a6e3a1",
      "syn-number": "#fab387",
      "syn-tag": "#f38ba8",
      "syn-attr": "#f9e2af",
      "syn-prop": "#94e2d5",
      "syn-accent": "#fab387",
      "syn-comment": "#6c7086",
      "syn-punct": "#9399b2"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.55)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "one-dark",
    "label": "One Dark",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#282c34",
      "bg-hatch": "#31353f",
      "text-main": "#abb2bf",
      "text-muted": "#7f848e",
      "border-strong": "#abb2bf",
      "border-subtle": "#3e4451",
      "border-faint": "#31353f",
      "accent": "#61afef",
      "on-accent": "#282c34",
      "on-status": "#282c34",
      "status-info": "#61afef",
      "status-info-ink": "#61afef",
      "status-warn": "#e5c07b",
      "status-warn-ink": "#e5c07b",
      "status-tip": "#98c379",
      "status-tip-ink": "#98c379",
      "status-danger": "#e06c75",
      "status-danger-ink": "#e06c75",
      "status-note": "#c678dd",
      "status-note-ink": "#c678dd",
      "syn-heading": "#61afef",
      "syn-keyword": "#c678dd",
      "syn-string": "#98c379",
      "syn-number": "#d19a66",
      "syn-tag": "#e06c75",
      "syn-attr": "#e5c07b",
      "syn-prop": "#56b6c2",
      "syn-accent": "#d19a66",
      "syn-comment": "#5c6370",
      "syn-punct": "#7f848e"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "everforest-light",
    "label": "Everforest Light",
    "scheme": "light",
    "colors": {
      "bg-surface": "#fdf6e3",
      "bg-hatch": "#f4f0d9",
      "text-main": "#5c6a72",
      "text-muted": "#829181",
      "border-strong": "#5c6a72",
      "border-subtle": "#e0dcc7",
      "border-faint": "#efebd4",
      "accent": "#8da101",
      "on-accent": "#fdf6e3",
      "on-status": "#fdf6e3",
      "status-info": "#3a94c5",
      "status-info-ink": "#2c7399",
      "status-warn": "#dfa000",
      "status-warn-ink": "#a67700",
      "status-tip": "#8da101",
      "status-tip-ink": "#6b7a00",
      "status-danger": "#f85552",
      "status-danger-ink": "#c93532",
      "status-note": "#df69ba",
      "status-note-ink": "#b0458e",
      "syn-heading": "#3a94c5",
      "syn-keyword": "#c93532",
      "syn-string": "#6b7a00",
      "syn-number": "#b0458e",
      "syn-tag": "#c75a26",
      "syn-attr": "#a67700",
      "syn-prop": "#2a8c62",
      "syn-accent": "#c75a26",
      "syn-comment": "#939f91",
      "syn-punct": "#829181"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(92 106 114 / 0.14)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(92 106 114 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(92 106 114 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "everforest-dark",
    "label": "Everforest Dark",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#2d353b",
      "bg-hatch": "#343f44",
      "text-main": "#d3c6aa",
      "text-muted": "#9da9a0",
      "border-strong": "#d3c6aa",
      "border-subtle": "#475258",
      "border-faint": "#3d484d",
      "accent": "#a7c080",
      "on-accent": "#2d353b",
      "on-status": "#2d353b",
      "status-info": "#7fbbb3",
      "status-info-ink": "#7fbbb3",
      "status-warn": "#dbbc7f",
      "status-warn-ink": "#dbbc7f",
      "status-tip": "#a7c080",
      "status-tip-ink": "#a7c080",
      "status-danger": "#e67e80",
      "status-danger-ink": "#e67e80",
      "status-note": "#d699b6",
      "status-note-ink": "#d699b6",
      "syn-heading": "#7fbbb3",
      "syn-keyword": "#e67e80",
      "syn-string": "#a7c080",
      "syn-number": "#d699b6",
      "syn-tag": "#e69875",
      "syn-attr": "#dbbc7f",
      "syn-prop": "#83c092",
      "syn-accent": "#e69875",
      "syn-comment": "#859289",
      "syn-punct": "#9da9a0"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.5)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "kanagawa",
    "label": "Kanagawa",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#1f1f28",
      "bg-hatch": "#2a2a37",
      "text-main": "#dcd7ba",
      "text-muted": "#9cabca",
      "border-strong": "#dcd7ba",
      "border-subtle": "#363646",
      "border-faint": "#2a2a37",
      "accent": "#7e9cd8",
      "on-accent": "#1f1f28",
      "on-status": "#1f1f28",
      "status-info": "#7e9cd8",
      "status-info-ink": "#7e9cd8",
      "status-warn": "#e6c384",
      "status-warn-ink": "#e6c384",
      "status-tip": "#98bb6c",
      "status-tip-ink": "#98bb6c",
      "status-danger": "#e46876",
      "status-danger-ink": "#e46876",
      "status-note": "#957fb8",
      "status-note-ink": "#957fb8",
      "syn-heading": "#7e9cd8",
      "syn-keyword": "#957fb8",
      "syn-string": "#98bb6c",
      "syn-number": "#d27e99",
      "syn-tag": "#e46876",
      "syn-attr": "#e6c384",
      "syn-prop": "#7aa89f",
      "syn-accent": "#ffa066",
      "syn-comment": "#727169",
      "syn-punct": "#9cabca"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.55)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "rose-pine",
    "label": "Rosé Pine",
    "scheme": "dark",
    "colors": {
      "bg-surface": "#191724",
      "bg-hatch": "#26233a",
      "text-main": "#e0def4",
      "text-muted": "#908caa",
      "border-strong": "#e0def4",
      "border-subtle": "#403d52",
      "border-faint": "#26233a",
      "accent": "#c4a7e7",
      "on-accent": "#191724",
      "on-status": "#191724",
      "status-info": "#9ccfd8",
      "status-info-ink": "#9ccfd8",
      "status-warn": "#f6c177",
      "status-warn-ink": "#f6c177",
      "status-tip": "#ebbcba",
      "status-tip-ink": "#ebbcba",
      "status-danger": "#eb6f92",
      "status-danger-ink": "#eb6f92",
      "status-note": "#c4a7e7",
      "status-note-ink": "#c4a7e7",
      "syn-heading": "#9ccfd8",
      "syn-keyword": "#c4a7e7",
      "syn-string": "#f6c177",
      "syn-number": "#ebbcba",
      "syn-tag": "#eb6f92",
      "syn-attr": "#c4a7e7",
      "syn-prop": "#9ccfd8",
      "syn-accent": "#ebbcba",
      "syn-comment": "#6e6a86",
      "syn-punct": "#908caa"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(0 0 0 / 0.55)",
      "--edge-shadow": "inset -8px 0 10px -9px color-mix(in srgb, var(--accent) 55%, transparent)",
      "--lift-shadow": "0 0 12px -3px color-mix(in srgb, var(--accent) 32%, transparent)",
      "--aurora-1": "var(--accent)",
      "--aurora-2": "var(--status-info-ink)",
      "--aurora-3": "var(--status-warn-ink)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "14%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  },
  {
    "id": "rose-pine-dawn",
    "label": "Rosé Pine Dawn",
    "scheme": "light",
    "colors": {
      "bg-surface": "#faf4ed",
      "bg-hatch": "#f2e9e1",
      "text-main": "#575279",
      "text-muted": "#797593",
      "border-strong": "#575279",
      "border-subtle": "#dfdad9",
      "border-faint": "#f2e9e1",
      "accent": "#907aa9",
      "on-accent": "#faf4ed",
      "on-status": "#faf4ed",
      "status-info": "#56949f",
      "status-info-ink": "#3f737d",
      "status-warn": "#ea9d34",
      "status-warn-ink": "#b57318",
      "status-tip": "#286983",
      "status-tip-ink": "#20556b",
      "status-danger": "#b4637a",
      "status-danger-ink": "#964a60",
      "status-note": "#907aa9",
      "status-note-ink": "#735c8c",
      "syn-heading": "#286983",
      "syn-keyword": "#907aa9",
      "syn-string": "#b57318",
      "syn-number": "#b4637a",
      "syn-tag": "#b4637a",
      "syn-attr": "#907aa9",
      "syn-prop": "#56949f",
      "syn-accent": "#d7827e",
      "syn-comment": "#9893a5",
      "syn-punct": "#797593"
    },
    "vars": {
      "--shadow-popup": "0 4px 16px rgb(87 82 121 / 0.14)",
      "--edge-shadow": "inset -7px 0 8px -8px rgb(87 82 121 / 0.16)",
      "--lift-shadow": "0 0 10px -3px rgb(87 82 121 / 0.22)",
      "--radius": "8px",
      "--radius-small": "5px",
      "--gap": "0.75rem",
      "--tint": "9%"
    },
    "fonts": {
      "system": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "13px",
        "lineHeight": "1.3"
      },
      "baseline": {
        "family": "Inter, system-ui, -apple-system, \"Segoe UI\", sans-serif",
        "size": "15px",
        "lineHeight": "1.55"
      },
      "mono": {
        "family": "\"JetBrains Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace",
        "size": "13px",
        "lineHeight": "1.5"
      }
    }
  }
];
