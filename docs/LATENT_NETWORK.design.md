# Coqui latent network — parking lot

**Status: parking lot.** Nothing here is decided unless it says **Decided by the user**. This note keeps the shapes
from a design conversation (2026-12-01) that are worth returning to; it does not replace
[GUERILLA_SYNC.design.md](GUERILLA_SYNC.design.md). Where the two overlap, that document wins. Where they differ, this
is a suggestion, not a plan.

The frame: Coqui as an **image** (a Lisp-image-like live knowledge world), with a **WYSIWYG surface** that is useful
without code, and a **latent network** of vault nodes that exchange notes by proximity and store-and-forward. Notes are
the payload; an Offer is the message; the vault is the node. The product is not a notes app with sync. It is a
proximity network of encrypted, computational knowledge images.

## 1. Decided by the user (do not relitigate)

- **SQLite is the body.** Coqui will not produce a folder of note files as the vault. Notes exist as notes in SQLite.
  Export is a projection, not the model.
- **Exports can be thick or thin.** A thin export is a snapshot of the state of the vault's notes with the *right*
  data, not necessarily *all* the data. It has none of the concerns of a full image.
- **Strangers' notes land in a DMZ.** An Offer is not in the vault until accepted; the DMZ is the holding area.
  (See `GUERILLA_SYNC.design.md` 8.2–8.4.)
- **Notes are the only thing sent**, gated by permissions. The image stays home.
- **Passwords are a social problem.** Coqui does not recover them, does not manage who knows what, and does not try to
  be a social network. A note is redacted until unlocked. If a password is lost, the note is lost. That is accepted.
- **The metadata tables already answer much of the state question** (types, permissions, versions, dependencies).
- **WYSIWYG is the on-ramp.** The image is not a programming environment that must be programmed to be useful. The deep
  end is optional; it is not the entry fee.

## 2. What the frame changes

- The vault is not “storage with a UI”; it is a mutable world: notes, fields, links, scripts, queries, views, embeddings,
  chats, permissions, and UI definitions are objects in the same image.
- The artifact is the vault, not the note. A note is an object in the image. An Offer is a frozen subset of the image
  sent to someone else.
- Computation is first-class, but not mandatory. A user can write, link, tag, search, and never run anything.
- The sharpest one-line version: **a proximity network of encrypted, computational knowledge images, with a surface
  simple enough to ignore the network until you need it.**

## 3. Problems and suggested shapes

### 3.1 Opening an untrusted Offer

The asymmetry: the author of an Offer is not its reader. “The user is the final arbiter” is coherent for the owner of
an image, but an Offer can carry code, and the reader did not write it.

Suggested:

- **Thaw in surface mode by default.** Render, read, search, and preview; no scripts, no writes, no network. Computation
  is opt-in per Offer or per sender.
- **Accepting code is explicit consent.** This is already the shape of `GUERILLA_SYNC.design.md` 8.3: accept means
  accept; accepting a note accepts its scripts. Keep the warning visible.
- **The DMZ is the enforcement point.** A malformed or hostile Offer can spoil the DMZ, never the vault.
- **WYSIWYG does double duty**: it is the shallow end for new users and the safe end for received images.

Open: whether thaw mode strips images/links or only execution; how a sender is remembered/trusted without accounts.

### 3.2 Who receives

Communication needs a reader. Clients are peers, not account holders: the Coqui app, a phone, a laptop, an MCP/LLM
client, a Meshtastic node, a read-only player.

Suggested:

- Treat every client as a capability holder: it can send/receive notes within its permissions.
- A **static projection** (like the HTML export) is one reader; a small **capsule/offer viewer** could be another.
- If the recipient always needs the full app, the medium is limited to Coqui users. If the goal is communication
  infrastructure, a read-only receiver is part of the product, not an extra.

Open: is a player in scope, or is the HTML projection enough?

### 3.3 Thin versus thick

Suggested contents:

- **Thin Offer:** note envelopes only — id, title, type, content, tags, fields, permissions, revision/hash, locked
  payloads as ciphertext. No derived state, no history, no device keys.
- **Thick export/snapshot:** the image as it is — notes plus relational state, settings, UI definitions, maybe
  embeddings/caches. For backup and migration, not for everyday sharing.
- **Derived state** (embeddings, rendered HTML, chat transcripts, query caches) should be rebuildable or explicitly
  optional. The durable source is authored text, metadata, scripts, queries, and model/version references.

`GUERILLA_SYNC` already distinguishes **Sync** (own devices, full history) from **Offer** (someone else, present state
only). This is the export version of that distinction.

### 3.4 Reply

Suggested shape: **a reply is a new message in a hash-chained thread, not an in-place edit of the Offer.**

- **Thread:** conversation id + hash of the message being replied to.
- **Identity:** sender device key, not an account. Sign with Ed25519. Recipient keeps keys per peer; TOFU plus QR
  fingerprint for the first meeting.
- **Ordering and replay:** per-device sequence or the hash chain; the recipient stores the highest seen and rejects
  replays/rollbacks.
- **Encryption:** random content key per message, wrapped per recipient with X25519 + XChaCha20-Poly1305. Do not derive
  transport keys from note passwords. Note passwords stay for at-rest note encryption (Argon2id, not a custom KDF).
- **Canonical bytes:** sign and hash a deterministic serialization. Do not sign “whatever JSON.stringify produced.”
- **Payload:** notes being sent or updated, their permissions, and locked payloads as ciphertext. No device keys, no
  history, no sync receipts in an Offer.
- **Semantics:** additive, not an automatic merge. The recipient accepts selected notes into their image. If both
  edited the same note, keep both or show a conflict; never silently last-writer-wins.
- **Deniability:** signatures give authenticity but not deniability. If deniability matters, use pairwise authenticated
  encryption with MACs instead, and accept that public verifiability is lost. Decide by threat model.

This is a shape, not a spec. It needs a written threat model and crypto review before it is code. DJB would ask why it
is not just Noise/age with a well-specified transcript; Schneier would ask who the adversary is, what happens when a
device is stolen, what metadata leaks, and how revocation works.

### 3.5 Password topology

The user's stance is coherent: no recovery, no social management, redaction until unlocked. Model it as a **capability
graph**, not an account system.

- An Offer says which compartments are locked; it does not manage who knows the key.
- The sender distributes keys out-of-band. Keyrings (`KEYRING.design.md`) are the grouping primitive.
- A reply to a locked note is ciphertext unless the replier has the key.
- Metadata leakage is a deliberate choice: a locked note may still reveal its title, tags, dates, and existence unless
  the Offer redacts them. Thin Offers can reveal less.

Open: what a locked note reveals by default in an Offer; whether titles can be redacted without breaking links.

### 3.6 Model and embedding dependence

An image can depend on a model; a recipient may not have it.

- Metadata records model/embedding versions and whether content is authored or derived.
- Thin Offers carry authored text plus optional cached results; derived state is marked and rebuildable.
- A recipient without the model sees the surface or the cached result, not a broken page.
- Do not make the current vector space the only copy of meaning. Text and metadata are the source; embeddings are an
  index.

Open: whether an Offer carries model outputs, model references, or both; what “stale” looks like.

### 3.7 Store-and-forward and conflicts

Nodes are apart; edits collide. That is the normal case, not the edge case.

- Per-device feed plus hash chain; note-level revision and content hash.
- Merge policy: three-way merge when possible, keep-both/conflict note otherwise.
- Tombstones keep deleted notes from returning by Sync.

`GUERILLA_SYNC.design.md` 7 already leans this way. This note only flags that LoRa makes conflict the ordinary case.

Open: the exact merge policy and conflict UI.

### 3.8 LoRa and Meshtastic

A vault or a thick Offer is too heavy; LoRa is tiny, slow, intermittent.

- Send notes and deltas only; chunk and compress; exchange heads and hashes first, bodies on demand.
- Media and embeddings stay out of band. Prioritize text and metadata.
- Expect long delays, duplication, and partial state. The mesh is a note network, not an image-sync network.
- “Notes are the only thing sent” is the right rule for this transport, not a compromise.

Open: maximum note size; what a node advertises; whether a node relays other people's notes (privacy).

### 3.9 The WYSIWYG gradient

The surface must be complete for writing, reading, linking, tagging, fields, and search. Computation is revealed in
optional steps, not a cliff:

1. plain writing;
2. tags and fields;
3. views and transclusion;
4. queries;
5. scripts;
6. chat/models.

In-place examples and templates; a “show me the source” toggle; errors never block writing (already a Coqui principle).
The shallow end is also the safe thaw mode, so adoption and security point the same way.

Open: what the first optional step is, and how to teach it without a tutorial site.

## 4. Minimal protocol sketch (suggested)

| Piece | Shape |
|---|---|
| Note envelope | id, title, type, content, tags, fields, permissions, revision, hash, locked payload |
| Message | sender device key, thread id, parent hash, sequence, time, envelopes, signature, per-recipient key wraps |
| Acts | **Sync** (own devices, full state) and **Offer** (others, present state only) |
| Transport | any byte carrier; dedupe by hash; acknowledge by hash |
| Thaw | surface mode by default; computation opt-in; no network from notes |
| Reply | a new message in the thread; additive; no in-place mutation |
| Storage | DMZ queue; accepted notes enter the vault through the writer |

## 5. Open questions for later review

1. Is a read-only player or static projection part of the communication story, or is the full app required?
2. What runs when an Offer is thawed, and what is the default for an unknown sender?
3. Exactly what is in a thin Offer versus a thick export?
4. Reply: signatures (non-repudiable) or deniability? What is the threading model?
5. Metadata: what does a locked note reveal in an Offer — title, tags, existence, size?
6. Conflict policy: three-way merge, keep-both, or both? How does the UI show it?
7. Key rotation and revocation without accounts.
8. Model dependence: cache, reference, or require? How is stale marked?
9. LoRa: maximum note size, relaying, privacy, and what a node advertises.
10. Does the latent network need any discovery at all beyond proximity and explicit pairing?

## 6. References

- [GUERILLA_SYNC.design.md](GUERILLA_SYNC.design.md) — Sync vs Offer, DMZ, accept, transports, merge leanings.
- [KEYRING.design.md](KEYRING.design.md) — notes locked together by one password.
- [CONCERNS.md](CONCERNS.md) — restricted audiences, scripts, leaks.
- [MCP.md](MCP.md) — sharing notes with an AI client.
- [SHELL.design.md](SHELL.design.md) — what a model may run, and the permission shape.
- [QUICK_CAPTURE.design.md](QUICK_CAPTURE.design.md) — capture from outside the app.
