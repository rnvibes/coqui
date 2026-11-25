# coqui-export

Takes every note out of a Coqui vault, with its file and its passphrase and nothing else. It shares no code with Coqui, so
what breaks the app does not break this. The vault is only read.

```
cargo build --release --manifest-path export/Cargo.toml
export/target/release/coqui-export notes.vault.db out
```

It asks for the passphrase (or reads the first line of what is piped in) and makes the folder `out`, which must not exist.
**What it writes is not encrypted.**

| In `out` | Is |
|---|---|
| `notes/` | each note's text, or its image, as a file named by its title |
| `index.json` | each note's title, type, times, tags, fields and file |
| `vault.json` | every row of every table: all there is in the vault, deleted notes not included |

If the vault has a `-wal` file beside it, keep the two together: what was saved last may be only there. SQLite may leave empty
`-wal` and `-shm` files beside a vault that was read. From a damaged vault it takes what can be read, says what could not be,
and exits with 1. A vault damaged at its very start cannot be opened: use a backup of it.

## How a vault is encrypted

An SQLCipher 4 database: 4096-byte pages, AES-256, HMAC-SHA512 over each page, the key from the passphrase by
PBKDF2-HMAC-SHA512 with 256000 rounds. Any SQLCipher 4 opens it with `PRAGMA key` and those settings. They are not in the file;
Coqui (`CIPHER` in `src-tauri/src/db.rs`) and this (`CIPHERS`) both say them.

## The fixtures

`fixtures/` has a vault with the tables of the first commit and one with those of the last app before vaults said their
format. Both Coqui and this are tested to open them. Never change one: add one for each new format. Their passphrase is in
the tests.
