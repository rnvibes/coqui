# A chat's shell: design (draft)

What a chat's model may do on this Mac, now and later. The first part is built; the rest was talked through, so the work can
start from here.

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Open*: needs an answer.

Last updated 2026-11-25.

## 1. The read-only `run` tool (Built)

A chat with `coqui:shell: on` has a `run` tool (`src-tauri/src/shell.rs`); [NOTES.md](NOTES.md) says how to use it.

- **Two gates.** A list of programs, with the words some may not take, is what the model is told and why it hears "not
  allowed". macOS's sandbox (`sandbox-exec`) is what holds: it starts from nothing, takes macOS's own base (`system.sb`,
  without which no program starts), allows reading, refuses the refused places, and allows starting only the listed
  programs. Nothing allows writing or the network.
- **No shell.** The words are given to the program as they are. A shell would make the list mean little: it can run any
  listed program, write with `>`, and loop. What a shell would read as more than words (pipes, redirects, `;`, `&&`, `$`,
  backquotes, an unquoted `*`) is refused with a message saying there is no shell: a model writes `2>/dev/null || echo`
  out of habit, and passed on as words it only gets a muddle back.
- **The rules are made for each command,** in Rust, and passed with `-p`; the refused paths are parameters (`-D`), real
  paths with symlinks resolved, so a strange name cannot break the rules and a link cannot get around them.
- **What a command gets:** the home folder as its folder, no environment but `PATH` (with Homebrew's folders, so `which`
  finds what is there) and `LANG`, nothing on its input, its
  output and errors together. It is killed after 15 seconds or when the turn is stopped; 1 MB of output is kept and 8 KB
  given to the model.
- **Programs are named by full path,** all in the system's sealed volume. Xcode's shims (`strings`, `otool`, `git`) are left
  out: they start `xcrun`, which the sandbox would refuse.
- **The refused places:** keys and tokens in the home folder, keychains, what browsers, Mail and Messages keep, `.env` files,
  Coqui's own folder, and every vault it knows, with SQLite's files beside each. Text a command reads goes into the chat,
  which goes into exports and may be read by MCP clients; and text can steer the model to read more.
- **The turn cap.** `coqui:tool-rounds` (8, `0` for no tools, `none` for no limit) bounds a reply's rounds of tool calls. A
  command the same as the one just before is not run again. Both stop a model that has lost its way, not one that means
  harm: that is the sandbox's work.
- **Read-only, so never asked.** Nothing it can do needs your yes. Writing is section 2.

## 2. Writing in marked folders (Built)

`coqui:shell: write` adds writing programs (`cp`, `mkdir`, `mv`, `rmdir`, `touch`), Coqui's own `trash`, and `write_file`
(`tee`, the text on its input). [NOTES.md](NOTES.md) says how to mark a folder.

- **As another user.** The sandbox cannot tell a folder by its group, only by its path, and runs as you, who may write
  everywhere. So writing runs as `llm`, a service account (uid and gid 350, `/usr/bin/false`, `/var/empty`, no password,
  hidden), whose own permissions are the first wall: it may write where the `llm` group may and nowhere else of yours.
- **One sudoers rule,** `<you> ALL = (llm) NOPASSWD: /usr/bin/sandbox-exec` in `/etc/sudoers.d/coqui-llm`: Coqui may become
  `llm` without a password, only to start `sandbox-exec`, so every command `llm` runs is sandboxed. It goes down, not up:
  `llm` is in no admin group and has no sudo of its own, and a sandboxed process cannot start a setuid program anyway.
- **The marked folder** of a path is found from its nearest folder that exists, links followed: that folder's group must be
  `llm`, and the root is the highest folder above it still of that group. `/`, the home folder, and a folder holding a
  refused place are refused as roots. Every word not a flag is a path; relative paths are refused, as the command runs in
  `/`. Flags whose values would look like paths (`touch -t`, `-r`) are barred.
- **The second wall** is the sandbox: reading as before, writing allowed only in the roots (`W0`, `W1`…, as parameters),
  then refused again in the refused places, and only the one program may start. A path check got wrong still writes
  nothing outside.
- **`trash`, not `rm`.** `/usr/bin/trash` fails as a user with no session (it asks Finder), so Coqui makes `.coqui-trash` in
  the root and moves each path in, as `llm`, named `<seconds>.<nanos>-<name>`.
- **Files `llm` makes** are `llm`'s and 644. An inheritable ACL on the marked folder, giving you every right, is what lets
  you change them; the group alone would not, with a umask of 022.
- **Stopping it.** You may not signal `llm`'s processes, but `sudo` passes on `TERM`; so a command over its time, or a
  stopped turn, gets `TERM` through `sudo` and, half a second on, `sudo` is killed.
- **Still not asked about.** It is your folders, and things there can be lost: `mv` and `cp` replace files without asking.
  Section 5 is where asking comes; until then, mark only folders you would lose.

## 3. Changes a chat makes to itself (Decided)

Today a chat's tools may change its own text and its own plain fields without asking, and the change shows only inside the
tool call's block. That is to change:

| What a tool does | Now | To be |
|---|---|---|
| Changes another note, or a `coqui:` field | asks | asks |
| Changes the chat's own settings: `model`, `context-window`, `max-tokens`, `thinking-budget`, `reasoning-effort`, `system-prompt` | does it | **asks** |
| Changes the chat's other fields, or its text | does it | **says so**: a line in the reply, outside the block, with an undo |

When it asks:

- **Approve is chosen,** so Enter says yes, and Escape no. No answer is a no, as now (two minutes).
- **Enter counts only when the question has the focus,** and keys are let go for half a second after it shows, so an Enter
  meant for the message being typed does not approve what was not read.
- **It says what changes,** `max-tokens`: 2048 → 4096, not the tool's name and arguments; a call that changes three fields
  asks once.

## 4. Settings for the lists (Open)

The programs and the refused places are in the code. They could be in Settings: adding a refused place always allowed,
taking one off asked about, as a change that loosens should be.

## 5. Asking for more (Decided: the shape; Open: the rest)

The partner that asks for more when it needs it, as a harness does:

- **A refused command becomes a question,** through the same prompt as above: "Run `chmod +x build.sh` in ~/Projects/x?
  Once, for this chat, or no."
- **Yes is looser rules for that command,** under the same sandbox: writing in one more folder, one more program, as `llm`
  as in section 2. `sudo` beyond that one rule, and your password, are never part of it.
- **Approve should not be the default here** (Open): a chat's own field is undone easily, your files may not be.
- **What "for this chat" keeps,** and where (Open).

## 6. A ReAct loop (Decided: later)

The chat's loop already runs a tool, reads its answer and goes on. What teke's ReAct (`teke/src/react`) adds, typed
actions, a ledger and a check that the work was done, is for when actions change things: section 2 has begun that, and
section 5 is where it would come. Read
the chats first: one that stops too soon or loses its way over many steps is the case for it.

## 7. Things to remember

- **macOS's privacy prompts** come the first time a command goes into Desktop, Documents, Downloads and the like. Full Disk
  Access would end them, but also open Mail, Messages and Safari's data, which the refused list does not cover.
- **`sandbox-exec` is deprecated** in name; it is what Chrome and others still use. Should it go, `sandbox_init` is the same
  rules from inside the child.
- **The App Sandbox** (Coqui's own) is a question for shipping: it would shut Coqui out of `~/Models` and your folders, and
  may keep it from sandboxing what it starts.
- **Linux** would need its own (Landlock, or bubblewrap).
