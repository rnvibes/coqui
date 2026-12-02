# Keyrings

Notes locked together, by one password: a keyring. A note joins a keyring by being tagged with its name, and leaves by
losing the tag. Unlocking one member unlocks them all; locking one locks them all.

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Leaning*: preferred, not agreed. *Open*: needs an
answer.

Last updated 2026-11-30.

## 1. What it is (Built)

- **A keyring is a note** of the type *Keyring* (`vnd.note-keyring`). Its title is its name, and the tag that joins a note
  to it. It is made with `:keyring NAME`, which asks for its password twice.
- **It holds a key of its own.** A random 256-bit key, made when the keyring is, is kept in the keyring note's `data`,
  wrapped (AES-256-GCM) by a key made from the password (PBKDF2-HMAC-SHA-256, 600,000 rounds, its own salt), as a
  password-locked note's key is made. The password is never kept.
- **Its own text is not secret.** What the keyring note says (what the keyring is for) is an ordinary note's text. Only
  its members are encrypted.
- **A member is a locked note.** It has the type `vnd.note-encrypted` and no text, like any note locked with a password.
  Its block is sealed with the keyring's key, and says which keyring (by id, not by name). So whatever already keeps
  away from locked notes keeps away from members: search, queries, scripts, transclusion, MCP, the chat, and the Notes
  list's `[●●●●●●]`.

## 2. Joining and leaving (Built)

- **Join: add the tag.** Saving a note, from its page, with a keyring's name among its tags encrypts it with that
  keyring's key. A note that was plain is locked; a note locked with a password of its own moves to the keyring's key
  (it must be open to be saved).
- **Only while the keyring is unlocked.** Adding the tag while the keyring is locked is refused: "unlock the keyring X
  first". There is no state in which a note is tagged and waiting to be encrypted.
- **Only from the note's page.** Any other way of writing a note (a script, MCP, an import) that would leave a plain note
  with a keyring's name as a tag is refused, so a tagged note is always a member.
- **One keyring per note.** A note tagged with two keyrings' names is refused.
- **Leave: remove the tag.** The keyring must be unlocked (a locked note cannot be saved), and the page asks first, as
  *Remove Lock* does. The note becomes an ordinary note again.

## 2.1 Images (Built)

- **An image kept in the vault joins a keyring as any note does**: tag it with the keyring's name. Its bytes, caption and
  description are sealed with the keyring's key, and the hash that found the same picture when it was imported is dropped,
  since anyone holding the picture could check for it. Its block says that it is an image, never which.
- **It is served only while its keyring is unlocked**, at an address of its own (`media://…/sealed/<id>`) and never
  kept by the page (`Cache-Control: no-store`): locked, the same address answers with a picture that says *Locked image*.
  An image is never served at its ordinary address (`/note/<id>`) once it is in a keyring, because the page keeps what
  that address gave for good.
- **A note that shows it** (`<image note="…"/>`) shows it from that address, so a page outside the keyring shows it only
  while the keyring is unlocked. Its alt text is its title, since its caption is locked with it.
- **While it is locked, the page shows a box in its place**: the image's name, a badge with the keyring's name when a
  keyring locks it, and a password box with the lock switch. The password there (the keyring's, or the image's own)
  unlocks it, and the page is drawn again with the image. (The *Locked image* picture is what the address gives wherever no page puts the box.)
- A text note that is locked, shown in another page, still says *Locked note*: its text is never shown outside its
  own page, locked or open, so a box to unlock it there would show nothing more.
- **Leaving** makes it its picture again, with its hash, so importing the same picture finds it once more.
- **An image can also be locked with a password of its own** (*Encrypt Note…*), the same way: its bytes sealed, its hash
  dropped, served only while it is open. *Remove Lock…* makes it its picture again.
- What the webview showed of the picture before it joined may stay in this computer's memory until Coqui is closed, as
  text that was open may.

## 3. Unlocking and locking (Built)

- **Unlocking any member, or the keyring note, with the keyring's password unlocks the keyring**: every member is open
  until it is locked again.
- **Locking any member, or the keyring, locks the keyring**: every member is locked. So does ten minutes with nothing
  done, and closing the vault, as for notes locked with a password.
- **Changing the keyring's password** wraps the same key again. No member is touched.
- A member has no password of its own: *Change Password…* and *Remove Lock…* are the keyring's, not the member's.

## 4. What a keyring refuses (Built)

- **Deleting a keyring that has members.** Its members would be locked for ever. Take the tag off them first.
- **Renaming a keyring that has members.** The tag is its name.
- **A name already used as a tag** of notes that are not locked: they would be members that were never encrypted.

## 5. Limits (Built)

- **An export** lists a member as a locked note whose page was not kept: the export's reader opens a note with its own
  password, and a member has none.
- A member's block is version 2 of the locked note's format. A Coqui from before keyrings says the note was locked by a
  newer version, and leaves it as it is.

## 6. With Guerilla Sync (Decided)

- **Sync** carries members as ciphertext, and with a CRDT, a member's edits encrypted; a device merges them once the
  keyring is unlocked there.
- **An Offer** may hold members: they arrive locked, and cannot be unlocked until they are accepted. The keyring note's
  password is told the recipient some other way, as an Offer's passphrase is. Offering the keyring note hands over its
  wrapped key, which is safe without the password.

## Update: membership is a field

A locked member no longer keeps its tags in the open: its tags are sealed, and `coqui:keyring: <keyring id>` says which keyring
locks it. The page shows the keyring's name as a tag while the note is open, so joining and leaving work as above. Members
locked earlier keep the tag until their next unlock and save. A locked note is skipped by queries and scripts.
