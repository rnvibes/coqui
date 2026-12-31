# Context menu: design (draft)

An idea to pursue later. Nothing in it is built. It records what was talked through, so the work can start from here.

**Status words.** *Built*: it exists. *Decided*: agreed, not built. *Open*: needs an answer.

Last updated 2026-11-25.

## 1. The idea (Decided)

Select text anywhere in the viewer and right-click it: a menu opens with the actions that always apply, and above them a
few **suggested** ones that fit what the text is. A citation offers to become a reference note; a paragraph of names
offers the people the vault knows; a persuasive passage offers to have the chat model argue the other side.

What the text *is* is decided by the decision model (Jev-Style 2B v4, a scorer that gives a probability for each option
it is given; see `teke/src/decision.rs` and `model:believes` in [How to use scripts](<../docs/How to use scripts.md>)). It is there for the cases rules
cannot settle: a citation broken across PDF lines, a passage that argues without saying so.

## 2. Where it works (Decided)

Any text being **read** in the viewer. Not the editor, which keeps its own menu.

| Where the text is | The document | What is known about it |
|---|---|---|
| A note being read | the drawn note | title, type, tags, fields, backlinks |
| A file on the stage (PDF, Markdown) | the text around the selection | file name, path, type, whether it is imported or annotated |
| A chat | the messages around the selection | the chat's title and model |

A **locked note is never sent**, open or not.

## 3. How a suggestion is made (Decided)

1. **Rules first.** What can be checked is checked: BibTeX that parses, a DOI, a URL, a file path that exists, a note's
   title, a name of a person in the vault. A rule that matches puts its item straight into the suggestions.
2. **Too short for the model.** Under 30 words and under about 200 characters (a setting), the model is not asked:
   the rules are all there is. A few words give it too little to judge, and short selections are mostly what rules catch.
3. **The model.** The state is the document's text near the selection (a fixed window, not the whole document), what is
   known about it, and the selection. Every item is asked as its own yes/no question over that one state, which is read
   once: "Would the user want *Import as reference* for this selection?" Each item has its own probability; one
   question with every item as a choice would make fitting items split the probability between them.
4. **The menu.** Items above a threshold, best first, at most three, in a **Suggested** section above the fixed ones.
   Nothing above it: no section. The fixed items never move and never wait for the model.

Scoring starts when a selection settles, not on right-click, so the suggestions are often ready when the menu opens; if
not, they come in a moment later. A newer selection drops the question still waiting.

**Names** are found by code, not the model, which cannot pull text out of a selection: people in the vault whose names
appear in it. When it is unclear (a bare "Smith"), the model is asked which of them the passage means, with the candidates
as options. How interesting a person is to the vault is counted: their notes, their papers, their backlinks.

## 4. The items (Decided: kept in notes; Open: which)

Each item is a note: a label, an icon, a description of **when it applies** (what the model reads), and its action. A few
ship with the app; you add your own. A description says when, not what: "a bibliographic reference, even broken or
partial: BibTeX, a citation in any style, a DOI" scores far better than "makes a reference note".

The set should be big enough that the model has something to tell apart: items whose texts look alike, where rules
cannot choose. A first set, with the pairs it has to separate:

| Item | Applies when | Easily confused with |
|---|---|---|
| Import as reference | a citation, BibTeX, a DOI, even broken | a passage that *mentions* a paper |
| Find the cited papers | a passage that refers to others' work | a citation itself |
| Look up the people | names of people the passage is about | names in a citation's author list |
| Annotate | a quote worth keeping, with where it is from | any passage |
| Argue the other side | a passage that argues for one view | a passage that reports views |
| Check the claims | factual claims, figures, dates | an argument |
| Summarize | a long passage of explanation | a list or table |
| Make a table | data: rows, figures, a list of like things | prose with numbers in it |
| Run as Scheme | code | a quote of code in prose |
| Define | a term, or a word that is unclear in context | a name |
| Translate | text in another language | quoted foreign words in English text |
| Make a task | something to do, a date, a deadline | a plan described in the past |

Actions that read the selection (look up, import, send to a chat) work anywhere. Actions that change a note in place need
the selection's place in its source, which a drawn note does not always give exactly: they come later.

## 5. What is missing (Open)

- **The menu** (Built, for a note being read: `ui/context-menu.js`, opened in `ui/note.js`). Back and Forward
  (`ui/note-history.js`), New Note, New Tagged Note (tagged with this note's title), Extract (with a selection), Copy (the selection, or the note's text), Copy To
  and Export To (submenus: Markdown, Org, HTML, PNG; `src-tauri/src/note_export.rs`), Delete. Items can open submenus;
  the suggestions would be a group above these. A file on the stage and a chat have no menu of their own yet.
- **The context.** The selection, its window of text and its metadata, for each place in section 2. The stage already
  gathers a selection for annotating (`ui/annotate.js`).
- **A call for the page.** Only scripts reach the model now. The page needs one that runs off the main thread and drops
  a question that is no longer wanted.
- **The items' notes**, and the ones that ship.
- **The actions.** Some exist (annotate, open a note, start a chat); importing a messy citation does not.
- **What a person is** in the vault: a tag, a template, or the authors of reference notes.
- **What an action is**: Scheme in the item's note, given the selection and its context (the leaning), or one of a fixed
  set built into the app.

A first version: the menu, the context, the call, the items' notes, and two or three actions that already work. That shows
whether the suggestions feel right before new actions are built.

## 6. Things to remember

- **Memory.** The decision model is about 2 GB, and sits beside the chat model rather than taking turns with it.
- **Learning.** Keeping which suggestion was chosen, or that none was, shows which thresholds and descriptions to tune.
  Local, with no training.
- **Licence.** Apache-2.0, but some of its training data came from Claude and GPT outputs, whose terms may limit use;
  it matters only if Coqui is shipped with it.
- **Scripts.** A script that asks the model once per element (`chromium:select-elements … :where` with `model:relevant?`)
  reads each element apart. Asking about a batch of elements at once, inside the library, would make such a line fast
  as written.
