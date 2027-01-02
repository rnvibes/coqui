// How a title is written around the Notes tree's mark, kept one way: `Earth 2736/Nazghul` (tight) or
// `Earth 2736 / Nazghul` (spaced), as the setting says, while the tree splits titles at `/` or `-`. A title is cleaned
// when it is saved, and every title at once when the mark or the setting is picked (after asking: see note.js).

/** The marks whose titles are cleaned. `:` and `\` are left as they are: `10:30`, `C:\`. */
export const CLEANED_DELIMITERS = ['/', '-'];
export const TITLE_SPACINGS = ['tight', 'spaced'];
export const DEFAULT_TITLE_SPACING = 'tight';

/**
 * `title` with the space around each `delimiter` made one way. A `-` with no space on either side is part of a word
 * (`well-known`, `2026-12-11`), not a mark, and is left. A title is left whole when cleaning would make an empty part
 * (`/a`, `a//b`, `https://`), and so is one of the app's own (`@:/ui/...`), which the app finds by its exact title.
 */
export function cleanTitle(title, delimiter, spacing = DEFAULT_TITLE_SPACING) {
  if (!CLEANED_DELIMITERS.includes(delimiter) || title.startsWith('@:')) return title;
  const raw = delimiter === '-' ? title.split(/\s+-\s*|\s*-\s+/) : title.split('/');
  if (raw.length < 2) return title;
  const parts = raw.map((p) => p.trim());
  if (parts.some((p) => !p)) return title;
  return parts.join(spacing === 'spaced' ? ` ${delimiter} ` : delimiter);
}

/** What the title of a note under `title` starts with, in a tree split at `delimiter`: `A/B/C` gives `A/B/C/`. */
export function titleUnder(title, delimiter, spacing = DEFAULT_TITLE_SPACING) {
  const spaced = spacing === 'spaced' && CLEANED_DELIMITERS.includes(delimiter);
  return `${cleanTitle(title.trim(), delimiter, spacing)}${spaced ? ` ${delimiter} ` : delimiter}`;
}

/** Whether `title` is under `parent` in a tree split at `delimiter`, however it is spaced: `A/B` and `A / B` are under `A`. */
export function isUnder(title, parent, delimiter) {
  if (!delimiter || !title.startsWith(parent)) return false;
  const rest = title.slice(parent.length).trimStart();
  return rest.startsWith(delimiter) && rest.length > delimiter.length;
}

/** The last part of a title that is a path, as the tree shows it: `C` of `A/B/C`. Null when it is not one. */
export function lastPart(title, delimiter) {
  const parts = delimiter ? title.split(delimiter) : [];
  return parts.length > 1 ? parts.at(-1).trim() || null : null;
}

/** Whether a listed note's title is one to clean: a note of the user's that can be renamed. */
export function cleanable(n) {
  return !n.locked && !n.media && !n.system && !String(n.id).startsWith('builtin:') && !!n.title;
}

/**
 * The renames that make every title in `notes` clean: `[{ id, from, to }]`. A note whose clean title another note
 * already has, or one cleaned earlier in the list will have, is in `taken` instead, and left.
 */
export function titleCleanups(notes, delimiter, spacing = DEFAULT_TITLE_SPACING) {
  const titles = new Set(notes.map((n) => n.title));
  const renames = [];
  const taken = [];
  for (const n of notes) {
    if (!cleanable(n)) continue;
    const to = cleanTitle(n.title, delimiter, spacing);
    if (to === n.title) continue;
    if (titles.has(to)) {
      taken.push(n.title);
      continue;
    }
    titles.add(to);
    renames.push({ id: n.id, from: n.title, to });
  }
  return { renames, taken };
}
