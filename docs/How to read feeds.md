# How to read feeds

Coqui can read RSS and Atom feeds. A feed is a note; what it brings are notes.

1. Make a note from **Feed Template** (or tag any note `feed`) and put the feed's address in its `url` field: `https://example.org/feed.xml`.
2. Open it, and press **Refresh feed** under the note.
3. Each item the vault does not have yet becomes a note tagged `feed-item`, with the fields `feed`, `link`, `published` and `guid`. An item you have already is left as it is, so a tag or a note you put on it stays. A feed is not fetched again within a minute.

```scheme
(notes->table (note-query :tag "feed-item" :sort :created :desc #t :limit 20)
              :fields '(:title "Title" :feed "Feed" :published "When"))
```

The note for the feed also says when it was last fetched (`feed.fetched`) and, if the last try failed, why (`feed.error`).

## News

News lists the latest headlines of the feeds you choose, and saves none of them as notes.

1. Open a feed's note and press **Show in News** under it. Pressing it again takes the feed out.
2. `:news` opens the News note, made the first time. The newest 20 headlines are listed under whatever you write in it. A story two feeds have is listed once.
3. A headline opens in the browser. The bookmark beside the line you point at keeps it: it makes a note of it with its link, source and date, and the headline then opens that note.

Opening News fetches its feeds, each at most once an hour. New headlines never move a line you are reading: they are there the next time you open it. If a feed cannot be fetched its last headlines stay, and its note says why. Only the last set of each feed is kept, in the vault.

A feed is fetched for News only at the address it had when you pressed **Show in News**. If the address changes, by your hand or an AI client's, the feed is out of News until you press it again.

## What keeps it safe

The internet is reached from one place (`net.rs`), by a command the page runs on a note of yours. A script, the REPL, a chat
and an MCP client cannot fetch anything. A feed is fetched when you press **Refresh feed**, or open News with that feed in it, and at no other time.

- **Only `https`**, on port 443, with no user name or password in the address. The certificate is always checked.
- **Only the public internet.** The name is looked up by the app and an address that is this machine, a private network, link-local (cloud metadata is there), multicast or reserved is refused, including an IPv4 address written inside an IPv6 one. The connection is made to the address that was checked, so a name that answers differently the second time gains nothing.
- **Redirects** are followed by hand, at most three, and each is checked as the first request was.
- **Limits**: 5 seconds to resolve, 8 to connect, 10 per read, 20 in all; the answer is read to 2 MB *after* decompression.
- **Nothing about you is sent**: no cookies, no referrer, no credentials, no proxy from the environment.
- **The feed is read as hostile XML.** A DOCTYPE or an entity of its own is an error, the nesting is limited, and a feed that is not well formed imports nothing. At most 100 items are kept from a feed, each cut to 20,000 characters.
- **An item is plain text.** Its type is *plain text*, so nothing in it is a mark, a tag, a link or a script, whatever the feed sent; its HTML is reduced to its text. Control characters and the ones that reorder text are dropped. Only a link that is a web address is kept, as a field.
- **No model sees an item unless you say so.** An item has no `coqui:permissions`, and its `coqui:origin` field says where on the web it came from, so no chat and no MCP client is given it. To let one in, add `chat` or `mcp` to its `coqui:permissions`.

## Not yet

Fetching on a timer; a feed in a character set other than UTF-8; OPML; images and audio in items; `http` feeds; a script that
asks for a refresh.
