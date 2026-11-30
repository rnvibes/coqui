# Coqui Guerilla Sync

Sync everywhere, quietly: with no server, no account and no social graph, over whatever channel is at hand, and with
encryption and permissions intact.

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Leaning*: preferred, not agreed. *Open*: needs an
answer. *Possible*: worth keeping in mind.

Last updated 2026-11-30.

## 1. Principles

### 1.1 Sync and Offer are two acts (Decided)

Possession is the permission: handing someone vault data is the agreement, and nothing else records it. There are no
accounts, follows or contact lists. One bundle format serves two acts:

- **Sync** goes to the user's own devices. It carries everything: full history, sync receipts, device keys.
- **Offer** goes to someone else, who owns the copy once they Accept it. It carries the present state only. History is
  compacted away, no device keys or receipts go with it, and locked notes stay locked: the recipient reads one only if
  they know its password.

The layers stay as they are. The vault passphrase opens the vault; a locked note's own password opens that note.

An offer cannot be taken back, so the moment of offering says so.

**Why.** A full history would hand over what a note said before it was locked, and when and where every device synced.
Once offered, a copy can be attacked offline for as long as the recipient likes, so an Offer carries no more than the present.

### 1.2 Anonymous identity (Decided)

Device keys are random and published nowhere. Nothing names the user.

### 1.3 An audit trail of every sync (Decided)

When a phone and a laptop meet, the user can see that they did, and what changed.

## 2. What we take from Beaker and Scuttlebutt (Decided)

Beaker (Hypercore) was archived in December 2022. Scuttlebutt is not dead, but it stalled: a key shared by two devices
forks its feed, nothing can be deleted, and partial replication came late. Its successor in Manyverse is PZP.

| Verdict | Technique |
|---|---|
| Keep | An identity is a key. One feed per device, joined into one identity, from the start (SSB's lesson). Store and forward through any carrier. Offline first, with no consensus |
| Adapt | The signed, hash-chained log: it becomes history, audit trail, undo and sync at once. Sparse fetching, mostly for images. Publishing a slice of the vault as static HTML and Atom (later) |
| Replaced | Replication through friends of friends gives way to proximity: pair by NFC tap or QR code, then carry over Bluetooth or Wi-Fi |
| Open | Peer discovery through a DHT: the user's own reading first. It is where anonymity is most likely to leak (it announces presence and an address) |
| Reject | Content that can never be deleted. Public by default |

## 3. Coqui today

| Piece | What there is |
|---|---|
| Note ids | Random UUIDv4: two devices never make the same one |
| History | None. The old `event_batch` and `event_log` tables are dropped when a vault opens. Backups and the REPL's log are all there is |
| `revision` | An integer per note, used for compare-and-set (`unchanged_since`). It cannot order edits made on two devices |
| Images | In the vault, by content hash (`notes.data`, `data_hash`) |
| Encryption | The vault: SQLCipher, PBKDF2-HMAC-SHA512, 256,000 rounds. A locked note: PBKDF2-SHA256, 600,000 rounds, AES-256-GCM, versioned format |
| The network | `net.rs` is the one door: HTTPS on port 443, public addresses only |
| Upgrades | A vault from a newer Coqui is not opened (`refuse_newer`) |
| Writes | Checked at the write paths: MCP refuses `coqui:` fields and `@:/` titles, `writes.rs` refuses reserved fields |

## 4. Prerequisites (Decided)

From [SCRIPTS.design.md](SCRIPTS.design.md), built before sync:

1. **The writer as a real queue with epochs** (§3.2; today "a mutex plus convention"). An incoming sync is one command,
   one transaction, one epoch, checked by the same rules as any other write.
2. **Versioned state** (§3.6). It becomes the log.
3. **One epoch for a whole view** (§3.3), so that every note on screen, and every note it includes, rebuilds against the
   same state after a sync.

## 5. The log and the audit trail (Leaning)

- Each device writes its own signed, hash-chained log. A vault identity is a set of device keys.
- **Two layers.** The receipt layer is kept forever and stays small: which device, which transport, when, how many
  changes, which notes. The content layer is diffs, and is compacted once every known device has passed a checkpoint.
- A device key lives outside the vault (the keychain, or the app data folder), so copying a vault file or restoring a
  backup makes a new device, never a clone that forks the log.
- Undo is an inverse operation added to the log. Hybrid logical clocks and a version vector replace `revision`.
- A Sync river, or any activity view, is a script reading the log (`(sync-log ...)`), not a note per update.

## 6. Transports (Leaning)

The bundle is the same everywhere. Each transport says how much it can carry:

- **Thin pipes** (LoRa through Meshtastic or Reticulum, SMS, NFC) carry heads ("I am at seq N, here is my hash") and
  at most a tiny edit, encrypted and in chunks.
- **Fat pipes** (Wi-Fi, Bluetooth, cellular data, a USB stick, a shared folder, email) carry content.
- Which devices talk, and when, is visible on every pipe. The design says so.
- Every transport but files is a door of its own, apart from `net.rs`, which refuses private addresses by design.

| Offering (2026) | Status | What it would do |
|---|---|---|
| iroh 1.0 | Stable since June 2026 | LAN and internet transport, NAT traversal. Its relays see metadata unless self-hosted |
| Wi-Fi Aware (iOS 26, Android) | Shipping, iPhone 12 and later | Proximity transport with no router. macOS support unconfirmed |
| Reticulum and LXMF | Mature in Python; young Rust ports | One stack for every thin pipe, store and forward built in |
| Willow and Meadowcap | Not released | Deletion by prefix and capabilities. Watch |
| Keyhive and Beelay | Pre-alpha | End-to-end encrypted sync, built around groups. Watch |
| Loro, Automerge | Not checked | Could replace a home-made text merge |

## 7. Merging (Open)

Each with the leaning:

1. **Device keys** live outside the vault.
2. **A restored backup** starts a new device feed; the old one is never rewound.
3. **Two notes with one title**, made offline: both are kept, one with a suffix, and flagged. Links by id later.
4. **A rename** travels as one operation, and each device rewrites its links itself.
5. **Text** merges character by character, as a CRDT (Decided; see 7.1). A three-way merge is kept only for an Offer that
   comes back.
6. **Volatile values** (a click counter) are last writer wins, with no history and no receipt.
7. **What a newer Coqui wrote** is held, not applied, until this Coqui is updated.
8. **Sync has its own door**, with its own audited rules.
9. **A locked note** travels as ciphertext. A conflict keeps both, to be merged once the note is open.

### 7.1 Decided

- **Text is a CRDT, character by character.** Leaning: an event log in the manner of Eg-walker (Gentle and Kleppmann,
  2024), with Loro or a library like it for text. The note's text stays plain text in SQLite, which search, scripts and
  the editor read; the merge structure exists only while concurrent edits are merged. A merge can leave a markup error,
  which shows above the page as any error does; nothing is lost.
- **Tags** are an add-wins set; **fields** and **titles** are last-writer-wins registers. **A rename** is one operation,
  and each device rewrites its own links.
- **Rules that span the vault are not CRDTs.** Unique titles and links are put right after a merge.
- **A deleted note stays deleted.** Deleting leaves a tombstone: the note's id, the device and the time. It is never
  compacted away. Anything for that id that arrives later, by any Sync, is skipped, and the skip is logged. A delete
  wins over an edit made at the same time elsewhere. Bringing a note back is an operation of its own, which lifts its
  tombstone.
- **Merges are logged, silently.** No message, no toast: what a sync did goes into the vault's log (section 7.2).

### 7.2 The vault's log (Decided)

- **A note per session:** from opening a vault to closing it, or quitting the app. Every sync in that session, and what
  it changed (a receipt per sync, the notes it touched, what it skipped), is written there as it happens.
- **Never two.** Before making a session's note, the app looks for one: if the vault already keeps a log, its notes are
  used, and none is made beside it. A window reopened, or an app restarted after a crash, finds the session's note
  rather than starting another. (Nothing in the app keeps such a log today; whether a vault already holds a note meant
  as one is checked when this is built.)
- **Titled `@:/log/YYYY/MM/DD-HH:MM`** (Decided), for when the session began, in local time: `@:/log/2026/11/30-09:31`.
  Two sessions begun in one minute add the seconds (`-09:31:07`). As the journal's notes are `@:/journal/...`, it is one
  of the app's own notes, out of the Notes list unless those are shown, and out of reach of an MCP client. Tagged `Log`,
  written by the app alone. Sorted by title, the sessions are in order of time.

## 8. Offer and Accept

### 8.1 What an Offer holds

- **A set of notes** (Decided): one note, a selection, a tag, a query, or the whole vault. Offering the whole vault is
  still an Offer, not a Sync: no history, no device keys, no log.
- **A private note is never offered** (Decided). `coqui:permissions` of `none` or `private` means private everywhere, as
  it already does for HTML export. A locked note can be offered, and stays locked.
- **It is made whole before it leaves** (Leaning). What its notes need comes with them, and the user is shown what was
  added: every library they `require` (the titles are written out, so the list is exact), every note they
  `transclude`, every image they show. Links are not followed: a link to a note that was not offered arrives as a
  promise, as a link to a missing note is.
- **The file** is a vault of its own, with a passphrase chosen for it and told to the recipient some other way. It
  holds the notes as they are now, and a manifest: when it was made, its fingerprint, and for each note the id it had and
  a fingerprint of its text, by which a note that comes back is known. Nothing names the user or a device.

### 8.2 Offers wait in a queue (Decided)

- An Offer that arrives (a file opened, dropped, or carried in by a transport) joins a queue of offers. It is not a note,
  and it is not in the user's vault: nothing in it is searched, queried, read by a script, shared with a model or
  given to MCP until it is accepted.
- **Accept the whole Offer**, in one act, or **select** the notes to accept from it.
- **Selecting** lists the Offer's notes and previews each one, with no script run. A locked note has no preview, and
  cannot be unlocked until it is accepted.
- What a selected note needs comes with it (Leaning), so nothing accepted arrives half-working.
- **The queue is kept in a DMZ** (Leaning): a temporary vault of the app's own, `.<vault-name>-dmz.db`, managed by
  Coqui alone. It holds everything between arriving and being accepted: the queue of offers, their previews, the Sync
  bundles still being checked (signatures, hash chains, the hostile parsing), and an Offer being made before it is
  written out. Coqui can change the DMZ as it likes; the user's vault changes only through the writer, when something is
  accepted or merged. A malformed Offer can spoil the DMZ, never the vault.

### 8.4 The Sync panel (Decided)

- **A section of the sidebar's rail, named Sync**, with an icon that reads as syncing: a refresh, such as Phosphor's
  `arrows-clockwise`.
- **Its panel lists the offers like an inbox:** one row per Offer, newest first, from whatever sources they came by.
  A row says where it came from (a file, a shared folder, a device nearby, a radio), when it arrived, how many notes it
  holds, how many of those are locked, and whether it brings code. It names no sender, since there is none to name.
- **Opening a row** shows the Offer: accept it whole, or select notes from it (section 8.2). An Offer accepted or
  dropped leaves the list.

### 8.3 What Accept does (Decided)

- **Accept means accept.** An accepted note runs as the user's own, scripts and all, and so does code accepted with it.
  Accepting is the consent; nothing asks again.
- **Each note becomes the user's own:** a new id, its `coqui:` fields stripped, `coqui:origin` stamped with the Offer's
  fingerprint and the time, as a feed's items are marked. Tags and other fields come as they are. A locked note comes
  as ciphertext, still under the password it was offered with.
- **A title already taken is suffixed**, never asked about. Notes accepted together that link to each other keep their
  links, renamed alike.
- **A note that comes back** (its fingerprint is one of the user's own notes) is merged three ways, against the version
  that was offered.
- **A note the user deleted** comes back only as a new note; its tombstone still keeps the old one from returning by
  Sync.
- Accepting is an ordinary write: it reaches the user's own devices by Sync, and the session's log records it.
- Declining is doing nothing. The Offer can be dropped from the queue; the user's vault is untouched.

## 9. Containment: received notes are code

- **Every incoming change goes through the writer** (Decided).
- **Nothing offered runs until it is accepted** (Decided). An Offer waits in the queue, outside the vault, and its
  previews run no script (section 8.2). Accepting is the consent (section 8.3).
- **Code lives in Scheme notes.** A note's prose uses it with `@(require "Title")`, so an Offer can say which code it
  brings.
  - A library's provided tags (a `def` with a template, `def-xml`) and styles (`def-css`) are the requiring note's
    (Built).
  - `@(require "Title")` stands anywhere in the note, with its title written out, and runs before the rest of the
    page (Built).
  - A library that fails to load is an error where its require stands, and nothing else breaks (Built).
  - `<script>` goes, once definitions have this home (Decided).

## 10. Locked notes

- A locked note's title shows as `[●●●●●●]` in the Notes list and in search results, the same six bullets whatever
  the title, and its title while its row is pointed at (Built). It is against eyes over a shoulder: the title itself is
  plain to anyone who opens the vault.
- Argon2id in place of PBKDF2 for both layers, since an offered copy can be guessed at offline (Possible).

## 11. A sphinx (Possible)

A note guarded by a chat that asks a riddle.

- The sphinx never holds the answer or the key: a model can be talked out of what it knows.
- **Soft sphinx.** A pause, a spoiler guard or a game. It says it is not a lock.
- **Hard sphinx.** The answer is the key: the note is locked, and its key is wrapped once for each accepted answer, as
  normalized text, through Argon2id. The sphinx asks and hints; the check is an unlock. It works with no model at all,
  and it is only as strong as the answer is hard to guess.

## 12. Open questions

1. The merge leanings of section 7.
2. The DMZ (8.2): what key encrypts it (one derived from the vault's, so opening the vault opens it), where it lives
   (beside the vault file, or in the app's data folder), how long it lasts (until it is empty, or until the vault
   closes), and what a scratch vault, which has no file, does. When an Offer's passphrase is asked for (when it joins
   the queue, or when it is opened). Whether the Sync panel also shows
   the state of the user's own devices, or only offers.
3. The DHT.
4. How much metadata a dead-drop folder, or a thin pipe, may show.
5. Whether `on-sync` hooks exist. A script that arrived by sync must not be able to run on arrival.
