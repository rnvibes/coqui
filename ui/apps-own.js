// A note the app ships is the app's to change, not the user's: the guides, and the help to come. It has no editor, and
// the backend refuses a change to it (`is_read_only` in note/mod.rs, which this repeats for the page). A template is the
// exception: it is shipped to be edited.
const TEMPLATE = 'vnd.note-template';

export function isAppsOwn(note) {
  return Boolean(note?.id?.startsWith('builtin:')) && note.content_type !== TEMPLATE;
}

export const APPS_OWN_MESSAGE = 'This note is part of Coqui and cannot be edited. File ▸ Clone makes a copy you can.';
