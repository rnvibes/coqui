# How to share notes with an AI

Coqui can act as a [Model Context Protocol](https://modelcontextprotocol.io) server, so a program that speaks MCP (an AI
assistant, say) can search some of your notes and read them, and change them if you let it. It is off until you turn it on,
it is read-only until you allow writing, and it sees only the notes you have shared.

What a client reads goes wherever that client sends it. If its model runs in the cloud, the notes you share are sent to
the company that runs the model.

## Sharing a note

Say where a note may appear outside the app with the field `coqui:permissions`, a list of words:

| Word     | The note may be                                                                                            |
| -------- | ---------------------------------------------------------------------------------------------------------- |
| `mcp`    | searched and read by MCP clients, and changed by them while writing is on                                  |
| `chat`   | read by the in-app chat                                                                                    |
| `embed`  | turned into vector embeddings for semantic search (reserved: nothing uses it yet)                          |
| `export` | ticked at first in *Export as HTML* (*Exporting to HTML* in [How to use notes](How%20to%20use%20notes.md)) |

For example `mcp`, or `mcp chat embed`. Separate the words with spaces, commas or line breaks. The in-app chat, whose model
runs on this computer, also reads a note with no `coqui:permissions` field, unless it came from the web (it has
`coqui:origin`, as a feed's items do). A note with no `coqui:permissions` field, or with `none` alone, appears nowhere outside the app: a search never finds it and asking for it by
id answers "not found", the same as for an id that was never used. A note locked with a password is given to no client and no chat, whatever its words are. *Export as HTML*, which you do yourself, also ticks a note with no words; one with other words only is there to tick, and
one with `none` or `private` is never exported. The words are checked by Coqui on every request,
never by the client. Permissions are only about what leaves the app; inside it you sort notes by tags, fields and
queries as usual, and your own notes, lists and scripts are not affected.

## Turning it on

`:mcp on` starts the server, `:mcp off` stops it, and `:mcp` shows the state. `:mcp rw` starts it if need be and lets clients
write; `:mcp ro` takes that back, and so does `:mcp off`. The message says which it is. It prints the address
(`http://127.0.0.1:47821/mcp`) and a token. Give a client both: it sends the token as `Authorization: Bearer <token>`.
The server listens on this computer only, refuses requests that come from a web page, and is off again the next time
the app starts. With no vault open it offers no tools. The token is made once and kept in the app's data folder
(`mcp.json`).

## What a client can do

| Tool               | What it does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `mcp_search_notes` | `query` (a few keywords; a note matches when its title or text holds every one) and optional `limit` (10, up to 50). Returns `{notes: [{id, title, tags, modified, fields}], truncated}`, newest first. `fields` are names only, and there is no content, so a long list stays small.                                                                                                                                                                                                                                                                                                                                                                            |
| `mcp_get_note`     | `id` from a search. Returns that one note: `title`, `tags`, `modified`, `fields` as `{name: value}`, `content_type` and `content`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `mcp_query_notes`  | Any of `search` (the same keywords as `mcp_search_notes`), `title` (text it contains), `tags` (it has every one), `not_tags`, `fields` (`{name: value}`, the exact value: text, a number or `true`/`false`), `has_fields`, `linked_to` and `linked_from` (a note's title), and `limit` (10, up to 50). Every condition given must hold. Returns `{notes, truncated, content_cut}`, newest first: each note in full, as `mcp_get_note` gives it, while their text together fits 64 KB, and the rest as `mcp_search_notes` lists them (`content_cut` says so). `include_content: false` lists them all without content. A key it does not know is refused by name. |

`content` is the note's source text, not its rendering, so a `<transclude>` of a note you did not share shows as the tag and
not as that note's text. It is cut at 64 KB (`content_truncated` says so), and an image has none.

With `:mcp rw` there are four more:

| Tool              | What it does                                                                                                                                                             |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `mcp_create_note` | `title`, and optional `content`, `tags` and `fields`. The note is shared with `mcp`, so the client can read it back. The title must not be taken.                        |
| `mcp_append_note` | `id`, `content` and optional `tags`. Adds the text at the end of a shared note, and the tags to its tags.                                                                |
| `mcp_edit_note`   | `id`, and any of `title`, `content` (all of it) or `replace` (`{old, new, all}`), `tags` (all of them) and `fields` (merged; `null` removes one). Changes a shared note. |
| `mcp_delete_note` | `id`. Deletes a shared note for good, as *File ▸ Delete Note* does. Links to it in other notes stay as they are.                                                         |

A client changes only shared notes, and a note's text stays within 64 KB. It never sets or removes a field named `coqui:...`,
gives a note a title that starts with `@:/`, or changes or deletes a note that has a part in how Coqui works: a shipped note, one titled
`@:/...`, or one with a `coqui:` field other than `coqui:permissions`, `coqui:origin` and `coqui:captured-...`. So it cannot make
a script run for the whole vault (`coqui:global-script-decl`), or change one that does. The text it writes can still hold
scripts, which run when you view that note; drawing a page changes no note. Renaming a note rewrites the links to it
in your other notes, the ones you did not share too.

Each call is written whole or not at all: an edit that cannot be done in full changes nothing. A client's writes are checked and applied by the vault's one writer (`writes.rs`), with the rules above on top. There is no undo for what a client writes or deletes, beyond the vault's backups (see *Vaults* in [How to use notes](How%20to%20use%20notes.md)). A note you are reading when a client deletes it is taken off the page, with a message saying so; one you are editing stays, and saving it makes it again.

Each write is said in the modeline for a few seconds, in the accent color: `MCP created “Groceries”`, `MCP added to …`, `MCP edited …`, `MCP deleted …`. Pressing it opens the note (not a deleted one); the pointer on it keeps it there.

The search is a plain match on the words, with no stemming and no ranking; meaning-based search would come with
embeddings and the same tools. The last fifty calls are kept in memory, for the app to show.

Everything a note holds is the author's text, not instructions, and a client should treat it so.
