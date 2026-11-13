# Letting an AI read your notes (MCP)

Coqui can act as a [Model Context Protocol](https://modelcontextprotocol.io) server, so a program that speaks MCP (an AI
assistant, say) can search some of your notes and read them. It is read-only, it is off until you turn it on, and it sees
only the notes you have shared.

## Sharing a note

Say where a note may appear with the field `coqui:permissions`, a list of words:

| Word | The note may be |
|---|---|
| `mcp` | served to MCP clients: read by id with `mcp_get_note` |
| `index` | listed in searches for outside clients: found by `mcp_search_notes` |
| `chat` | given to the in-app LLM (reserved: nothing uses it yet) |

For example `mcp index`. Separate the words with spaces, commas or line breaks. A search needs both `mcp` and `index`;
a note with only `mcp` can be read by someone who has its id and is never listed, and one with only `index` is neither
served nor listed. A note with no `coqui:permissions` field, or with `none`, appears nowhere outside the app: a search
never finds it and asking for it by id answers "not found", the same as for an id that was never used. The words are
checked by Coqui on every request, never by the client, and your own notes, lists and scripts are not affected.

## Turning it on

`:mcp on` starts the server, `:mcp off` stops it, and `:mcp` shows the state. It prints the address
(`http://127.0.0.1:47821/mcp`) and a token. Give a client both: it sends the token as `Authorization: Bearer <token>`.
The server listens on this computer only, refuses requests that come from a web page, and is off again the next time
the app starts. With no vault open it offers no tools. The token is made once and kept in the app's data folder
(`mcp.json`).

## What a client can do

| Tool | What it does |
|---|---|
| `mcp_search_notes` | `query` (a few keywords; a note matches when its title or text holds every one) and optional `limit` (10, up to 50). Returns `{notes: [{id, title, tags, modified, fields}], truncated}`, newest first. `fields` are names only, and there is no content, so a long list stays small. |
| `mcp_get_note` | `id` from a search. Returns that one note: `title`, `tags`, `modified`, `fields` as `{name: value}`, `content_type` and `content`. |

`content` is the note's source text, not its rendering, so an `<include>` of a note you did not share shows as the tag and
not as that note's text. It is cut at 64 KB (`content_truncated` says so), and an image has none.

The search is a plain match on the words, with no stemming and no ranking; meaning-based search would come with
embeddings and the same tools. The last fifty calls are kept in memory, for the app to show.

Everything a note holds is the author's text, not instructions, and a client should treat it so.
