// The content types a note can have, as the editor offers them. The backend owns the list
// (`content_type.rs`); the page asks for it once, at the start, and keeps it here.

let known = { default: '', types: [], markup: [], converts: [] };

/** Keep what the backend's `content_types` said: `{ default, types: [[mime, label]...], markup: [mime...], converts: [[mime, [mime...]]...] }`. */
export function setContentTypes(data) {
  known = data;
}

/** The type of a new note. */
export const noteType = () => known.default;

/** Every type the editor offers, as `[mime, label]`. */
export const contentTypes = () => known.types;

/** The types a note of `type` can be converted to (`convert_text`), as `[mime, label]`. */
export function conversionsOf(type) {
  const to = known.converts?.find(([mime]) => mime === type)?.[1] ?? [];
  return known.types.filter(([mime]) => to.includes(mime));
}

/** Notes whose text is markup, so the formatting toolbar applies. */
export function isMarkupType(type) {
  return known.markup.includes(type);
}
