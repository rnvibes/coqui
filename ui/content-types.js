// The content types a note can have, as the editor offers them. Each is a MIME
// type; `text/vnd.coqui` is Rana, this app's own markup (the vendor form, like
// TiddlyWiki's `text/vnd.tiddlywiki`). Keep in step with `content_type.rs`.

export const NOTE_TYPE = 'text/vnd.coqui';
export const CONTENT_TYPES = [
  [NOTE_TYPE, 'Rana'],
  ['text/markdown', 'Markdown'],
  ['text/plain', 'Plain text'],
];

/** Notes whose text is markup, so the formatting toolbar applies. */
export function isMarkupType(type) {
  return type === NOTE_TYPE;
}
