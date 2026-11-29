# Coqui Guerilla Sync

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Open*: needs an answer.

## Principles

### Sync and Give are two acts (Decided)

Possession is the permission: handing someone vault data is the agreement, and nothing else records it. There are no
accounts, follows or contact lists. One bundle format serves two acts:

- **Sync** goes to the user's own devices. It carries everything: full history, sync receipts, device keys.
- **Give** goes to someone else, who owns the copy from then on. It carries the present state only. History is
  compacted away, no device keys or receipts go with it, and locked notes stay locked: the recipient reads one only if
  they know its password.

The layers stay as they are. The vault passphrase opens the vault; a locked note's own password opens that note.

A gift cannot be taken back, so the moment of giving says so.

**Why.** A full history would hand over what a note said before it was locked, and when and where every device synced.
Once given, a copy can be attacked offline for as long as the recipient likes, so a Give carries no more than the present.
