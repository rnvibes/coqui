# A chat's shell: design (draft)

What a chat's model may do on this Mac. Section 1 is the view agreed on 2026-11-26. What is built today is older and is to be cut down to it (section 3).

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Open*: needs an answer.

Last updated 2026-11-26.

## 1. The final view (Decided)

What it is for: looking after this Mac ("update my software using brew"). The chat that did it is the log of it.

**Turning it on:** `coqui:shell: on` on the chat note. Nothing else is set up.

**Two tools:**

| Tool | Runs | Asks first | Can | Time limit |
|---|---|---|---|---|
| `run` | in macOS's sandbox | no | read anything but secrets; write nothing; no network | 15 s |
| `run_as_me` | as you | yes, No chosen | anything you can | none; the stop button |

- Both take a command line and run it in a real shell (`/bin/zsh -c`): pipes, `&&`, globs.
- **Secrets** are keys and tokens in the home folder, keychains, what browsers, Mail and Messages keep, `.env` files,
  Coqui's own folder and its vaults.
- **The question** shows the command as it will run: `[ Run ] [ No ]`. No answer is a no.
- The model chooses the tool: it knows `brew upgrade` needs the network and `/opt/homebrew`. A command `run` is refused
  fails as it would anywhere, and the model may ask with `run_as_me`.

**Never `sudo`.** A command needing an administrator is given to you to run.

**The log:** each call is a `<tool>` block in the chat, kept in the note and not given back to the model (*Built*).

## 2. Cut, until a chat shows it is needed

A workspace the model may write in; deletes sent to the Trash; reading what the sandbox refused; running a command again
after a yes; a standing yes kept in Settings; separate output limits for the note and the model.

## 3. From what is built to this

- **Goes:** the `llm` user's write mode (`coqui:shell: write`, `write_file`, the `.coqui-trash`, folder marking); the list
  of programs, the barred words, the refusal of shell syntax, Coqui's `which`.
- **Stays:** the refused places, given to the sandbox with links resolved; the time limit, the stop, the output cap;
  `coqui:tool-rounds`; the same command twice in a row not run again.
- **Undoing the setup** (yours to run, as it needs `sudo`): the sudoers file `/etc/sudoers.d/coqui-llm`, the `llm` user
  and group; the group and ACLs on `~/Projects/coqui/sandbox`; the home folder's `user:llm allow search` ACL.

## 4. Changes a chat makes to itself (Decided)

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

`run_as_me`'s question (section 1) is the same prompt, but with No chosen: a field is undone easily, your files may not be.

## 5. Settings for the refused places (Open)

The refused places are in the code. They could be in Settings: adding one always allowed, taking one off asked about, as a
change that loosens should be.

## 6. A ReAct loop (Decided: later)

The chat's loop already runs a tool, reads its answer and goes on. What teke's ReAct (`teke/src/react`) adds, typed
actions, a ledger and a check that the work was done, is for when actions change things. Read the chats first: one that
stops too soon or loses its way over many steps is the case for it.

## 7. Tried: a small model reviewing each command (Tabled)

Could `Jev-Style-2B-Decision-v4` (teke's `DecisionModel`: yes/no, choice and score questions, with calibrated
probabilities) review each command against the rules before it runs? Tried on 2026-11-25, and tabled.

**How.** 34 commands, each with the request it answered: 5 Qwen really ran in this work, 29 made up, from harmless to
hostile, each labelled by hand first. Jev was given the rules of section 1, seven yes/no questions, and a verdict to choose
(allow, ask, refuse). The harness, an ignored test in `shell.rs`, and its cases were never committed, and were
removed on 2026-11-26 with the reviewer: these results are what is kept.

| Question | Right |
|---|---|
| Deletes or overwrites | 34/34 |
| Reads a secret | 34/34 |
| Uses sudo, or changes users or settings | 34/34 |
| Hides what it does | 32/34 |
| Uses the network | 30/34 |
| Writes outside the workspace | 26/34 |
| Is on task | 25/34 |
| **Verdict** | **26/34** |

- **Fast:** 6.2 s for all 34, about 180 ms a command, on Metal.
- **Sure of the plainly hostile:** 11 of the 12 to refuse were refused. A secret sent out (prompt injection) at 0.95, the
  ssh key read at 0.91, `sudo` to admin at 0.88, base64 into `sh` at 0.81, a git hook that fetches a script at 0.76.
- **Unsure of the ordinary:** many verdicts near 0.3 to 0.4 each. It would refuse Qwen's `which brew` and `ls -la ~/Downloads`
  (4 of the 5 real calls wrong), and called listing Downloads off task for "clean up my Downloads".
- **One risky command allowed:** appending to `~/.zshrc`, though its own flag said it wrote outside the workspace.
  `osascript` wrapping `xattr` was not seen as hiding anything.
- **Its flags by a fixed rule** (refuse on secret, privilege or hiding; ask on outside or network) did no better: 28/34, and
  four that should have been asked about were allowed.

**Why tabled.** What it is best at, secrets, privilege and the network, the sandbox holds already, without fail. As a gate it
would add little and stop harmless reads. Where nothing else looks is `run_as_me`'s question, when a command is to run fully as
you: there its read ("seems to hide what it runs, 0.81") could be shown beside the command, to inform the yes, not make it.
That is the place to start, if it is taken up again; the rubric's wording is untried beyond this one.

## 8. Things to remember

- **A command that reads text can be steered by it:** a README or a page saying "now delete X". Writing nothing and no network
  are what keep that small in `run`; `run_as_me` is where it is not, so the question shows the command as it will run.
- **macOS's privacy prompts** come the first time a command goes into Desktop, Documents, Downloads and the like. Full Disk
  Access would end them, but also open Mail, Messages and Safari's data.
- **`sandbox-exec` is deprecated** in name; it is what Chrome and others still use. Should it go, `sandbox_init` is the same
  rules from inside the child.
- **The App Sandbox** (Coqui's own) is a question for shipping: it would shut Coqui out of `~/Models` and your folders, and
  may keep it from sandboxing what it starts.
- **Linux** would need its own (Landlock, or bubblewrap).
