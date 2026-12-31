// The parts of the markup a grammar cannot say with patterns: what depends on the start of the
// line, on text far ahead (a format needs its closer; a raw body ends at its closing tag), or on the
// character before. Each reads the same rules as the Rust parser (`markup/`), in less detail.

import { ExternalTokenizer } from '@lezer/lr';
import { sexprLength } from './sexpr.js';
import {
  RuleMark, HeadingMark, QuoteMark, ListMark, TaskMark, TermMark, DefinitionMark, TableBar,
  Comment, TagOpen, ScriptOpen, CodeOpen, MathOpen, CloseTag, CloseScript, CloseCode, CloseMath,
  ScriptBody, CodeBody, MathBody,
  Strong, Emphasis, Underline, Strike, Subscript, Superscript, InlineCode, InlineScript, Transclusion, Escape,
} from './markup-parser.terms.js';

const code = (c) => c.charCodeAt(0);
const NL = 10, CR = 13, TAB = 9, SPACE = 32;
const [AT, LPAREN, RPAREN, SEMI, BANG, DASH, COLON] = ['@', '(', ')', ';', '!', '-', ':'].map(code);
const [HASH, STAR, PLUS, GT, LT, SLASH, PIPE, LBRACKET, RBRACKET, BACKSLASH, BACKTICK, UNDERSCORE, TILDE, QUOTE1, QUOTE2] =
  ['#', '*', '+', '>', '<', '/', '|', '[', ']', '\\', '`', '_', '~', "'", '"'].map(code);
const [COMMA, CARET] = [',', '^'].map(code);

const isSpace = (c) => c === SPACE || c === TAB || c === NL || c === CR;
const isLetter = (c) => (c >= 65 && c <= 90) || (c >= 97 && c <= 122);
const isNameChar = (c) => isLetter(c) || (c >= 48 && c <= 57) || c === 45;
const isPunct = (c) => (c >= 33 && c <= 47) || (c >= 58 && c <= 64) || (c >= 91 && c <= 96) || (c >= 123 && c <= 126);
const ESCAPABLE = new Set('\\*_~`<>#|-.+[&@:{}'.split('').map(code));
/** What a format may open straight after, besides whitespace, as the Rust parser reads it. */
const OPENS_AFTER = new Set('([{"\'“‘—–'.split('').map(code));

/** Whether every character from the start of the line to here passes `ok`. */
function onlyBefore(input, ok) {
  for (let i = -1; ; i--) {
    const c = input.peek(i);
    if (c < 0 || c === NL) return true;
    if (!ok(c)) return false;
  }
}

/** The first character of the line, ignoring spaces, is a pipe. */
function lineStartsWithPipe(input) {
  let back = 0;
  while (true) {
    const c = input.peek(-back - 1);
    if (c < 0 || c === NL) break;
    back++;
  }
  for (let i = -back; i <= 0; i++) {
    const c = input.peek(i);
    if (c === SPACE || c === TAB) continue;
    return c === PIPE;
  }
  return false;
}

/** Marks at the start of a line: `#`, `>`, `*` and `+` chains, the task box, `:` and `::`, and the bars of a table. */
export const blockMarks = new ExternalTokenizer(
  (input, stack) => {
    const c = input.next;
    if (c === DASH && stack.canShift(RuleMark) && onlyBefore(input, (p) => p === SPACE || p === TAB) && input.peek(1) === DASH && input.peek(2) === DASH && (input.peek(3) < 0 || input.peek(3) === NL || input.peek(3) === CR)) {
      // a line of exactly three dashes is a rule, not a dash and a hyphen
      input.acceptToken(RuleMark, 3);
    } else if (c === HASH && stack.canShift(HeadingMark) && onlyBefore(input, () => false)) {
      let n = 1;
      while (input.peek(n) === HASH) n++;
      if (n <= 6 && input.peek(n) === SPACE) input.acceptToken(HeadingMark, n);
    } else if ((c === STAR || c === PLUS) && stack.canShift(ListMark) && onlyBefore(input, () => false)) {
      let n = 1;
      while (input.peek(n) === STAR || input.peek(n) === PLUS) n++;
      if (input.peek(n) === SPACE) input.acceptToken(ListMark, n);
    } else if (c === COLON && stack.canShift(TermMark) && onlyBefore(input, (p) => p === SPACE || p === TAB)) {
      const n = input.peek(1) === COLON ? 2 : 1;
      const after = input.peek(n);
      if (after === SPACE || after === TAB) input.acceptToken(n === 1 ? TermMark : DefinitionMark, n);
    } else if (c === GT && stack.canShift(QuoteMark) && onlyBefore(input, (p) => p === SPACE || p === GT)) {
      input.acceptToken(QuoteMark, 1);
    } else if (c === LBRACKET && stack.canShift(TaskMark)) {
      const mid = input.peek(1);
      const after = input.peek(3);
      if ((mid === SPACE || mid === 120 || mid === 88) && input.peek(2) === RBRACKET && (after < 0 || isSpace(after))) {
        input.acceptToken(TaskMark, 3);
      }
    } else if (c === PIPE && stack.canShift(TableBar) && lineStartsWithPipe(input)) {
      input.acceptToken(TableBar, 1);
    }
  },
  { contextual: true },
);

const RAW = [
  ['script', ScriptOpen, CloseScript],
  ['code', CodeOpen, CloseCode],
  ['math', MathOpen, CloseMath],
];

/** Whether the name `name` is written at offset `at`, and ends there. */
function nameAt(input, at, name) {
  for (let i = 0; i < name.length; i++) {
    if ((input.peek(at + i) | 32) !== name.charCodeAt(i)) return false;
  }
  return !isNameChar(input.peek(at + name.length));
}

/** Whether a tag that starts here is closed by a `>` (quotes in an attribute value may hold one). */
function tagCloses(input, from) {
  let quote = 0;
  for (let n = from; n < from + 4000; n++) {
    const c = input.peek(n);
    if (c < 0) return false;
    if (quote) {
      if (c === quote) quote = 0;
    } else if (c === QUOTE1 || c === QUOTE2) quote = c;
    else if (c === GT) return true;
  }
  return false;
}

/** The length of a comment, `<!--` to `-->`, that starts here; 0 when it is never closed. */
function commentLength(input) {
  if (input.peek(1) !== BANG || input.peek(2) !== DASH || input.peek(3) !== DASH) return 0;
  for (let n = 4; input.peek(n) >= 0; n++) {
    if (input.peek(n) === DASH && input.peek(n + 1) === DASH && input.peek(n + 2) === GT) return n + 3;
  }
  return 0;
}

/** A comment; `<name`, and `</name>`. The three raw tags have tokens of their own, which the grammar gives a body. */
export const tags = new ExternalTokenizer(
  (input, stack) => {
    if (input.next !== LT) return;
    const comment = stack.canShift(Comment) ? commentLength(input) : 0;
    if (comment) return input.acceptToken(Comment, comment);
    const closing = input.peek(1) === SLASH;
    const start = closing ? 2 : 1;
    if (!isLetter(input.peek(start))) return;
    let n = start;
    while (isNameChar(input.peek(n))) n++;
    if (closing) {
      let m = n;
      while (input.peek(m) === SPACE || input.peek(m) === TAB) m++;
      if (input.peek(m) !== GT) return;
      for (const [name, , close] of RAW) {
        if (nameAt(input, start, name) && stack.canShift(close)) return input.acceptToken(close, m + 1);
      }
      if (stack.canShift(CloseTag)) input.acceptToken(CloseTag, m + 1);
      return;
    }
    if (!tagCloses(input, n)) return;
    for (const [name, open] of RAW) {
      if (nameAt(input, start, name) && stack.canShift(open)) return input.acceptToken(open, n);
    }
    if (stack.canShift(TagOpen)) input.acceptToken(TagOpen, n);
  },
  { contextual: true },
);

/** The verbatim body of `script`, `code` and `math`: up to the first closing tag of its own name. */
export const rawBodies = new ExternalTokenizer(
  (input, stack) => {
    const body = [ScriptBody, CodeBody, MathBody];
    RAW.forEach(([name], i) => {
      if (!stack.canShift(body[i])) return;
      let n = 0;
      while (input.peek(n) >= 0 && !(input.peek(n) === LT && input.peek(n + 1) === SLASH && nameAt(input, n + 2, name))) n++;
      if (n > 0) input.acceptToken(body[i], n);
    });
  },
  { contextual: true },
);

/** Whether `delim` (one character, or the same one twice) is written at offset `n`. */
const at = (input, n, delim) => delim.every((d, i) => input.peek(n + i) === d);

/**
 * A format from its opener to its closer, as one token, when there is a closer: the opener follows
 * whitespace (or starts the text, or the body of a tag) and is followed by a non-space; the closer
 * follows a non-space and is followed by whitespace, punctuation or the end. A format never crosses
 * a blank line. Backticks and escapes inside it are skipped over.
 */
function format(input, term, delim) {
  const len = delim.length;
  const before = input.peek(-1);
  // a `>` that ends a tag opens a body; a `>` that ends an arrow (`->`) does not; an opening bracket or quote may come before
  if (!(before < 0 || isSpace(before) || OPENS_AFTER.has(before) || (before === GT && input.peek(-2) !== 45))) return false;
  const after = input.peek(len);
  if (after < 0 || isSpace(after) || after === delim[0]) return false;
  for (let n = len; n < 20000; n++) {
    const c = input.peek(n);
    if (c < 0) return false;
    if (c === NL) {
      let m = n + 1;
      while (input.peek(m) === SPACE || input.peek(m) === TAB) m++;
      if (input.peek(m) === NL || input.peek(m) < 0) return false;
    } else if (c === BACKSLASH) n++;
    else if (c === BACKTICK) {
      let m = n + 1;
      while (input.peek(m) >= 0 && input.peek(m) !== BACKTICK) m++;
      if (input.peek(m) === BACKTICK) n = m;
    } else if (at(input, n, delim)) {
      const prev = input.peek(n - 1);
      const next = input.peek(n + len);
      // a single-character closer is not half of a longer run (`__` does not close a `_`)
      if (!isSpace(prev) && prev !== delim[0] && !(len === 1 && next === delim[0]) && (next < 0 || isSpace(next) || isPunct(next))) {
        input.acceptToken(term, n + len);
        return true;
      }
    }
  }
  return false;
}

const [LBRACE, RBRACE, EQUALS] = ['{', '}', '='].map(code);
const isQuote = (c) => c === QUOTE2 || c === 0x201c || c === 0x201d;

/**
 * The length of the `{{Note::field|name=value}}` that starts here; 0 when it is text. It holds one line, and braces only in
 * a value in quotes.
 */
function transclusionLength(input) {
  // a run of braces is read two by two
  let run = 0;
  while (input.peek(-run - 1) === LBRACE) run++;
  if (run % 2) return 0;
  let n = 2, head = '';
  for (; ; n++) {
    const c = input.peek(n);
    if (c < 0 || c === NL || c === CR || c === LBRACE) return 0;
    if (c === RBRACE || c === PIPE) break;
    head += String.fromCharCode(c);
  }
  const at = head.indexOf('::');
  const name = (at < 0 ? head : head.slice(0, at)).trim();
  if (/["[\]]/.test(name) || (at < 0 ? !name : !head.slice(at + 2).trim())) return 0;
  if (input.peek(n) === RBRACE) return input.peek(n + 1) === RBRACE ? n + 2 : 0;
  let quoted = false, before = PIPE;
  for (n++; n < 20000; n++) {
    const c = input.peek(n);
    if (c < 0 || c === NL || c === CR) return 0;
    if (isQuote(c) && (quoted || before === EQUALS)) quoted = !quoted;
    else if (!quoted && c === RBRACE) return input.peek(n + 1) === RBRACE ? n + 2 : 0;
    else if (!quoted && c === LBRACE) return 0;
    if (c !== SPACE && c !== TAB) before = c;
  }
  return 0;
}

/**
 * `,,sub,,` and `^^sup^^`, as one token from opener to closer. They sit inside words (`H,,2,,O`, `x^^2^^`), so only
 * the neighbour inside each mark matters: the opener is followed by a non-space and the closer follows one. The mark is
 * only ever doubled, and like the other formats one never crosses a blank line; backticks and escapes inside are skipped.
 */
function pairFormat(input, term, mark) {
  const after = input.peek(2);
  if (after < 0 || isSpace(after)) return false;
  for (let n = 2; n < 20000; n++) {
    const c = input.peek(n);
    if (c < 0) return false;
    if (c === NL) {
      let m = n + 1;
      while (input.peek(m) === SPACE || input.peek(m) === TAB) m++;
      if (input.peek(m) === NL || input.peek(m) < 0) return false;
    } else if (c === BACKSLASH) n++;
    else if (c === BACKTICK) {
      let m = n + 1;
      while (input.peek(m) >= 0 && input.peek(m) !== BACKTICK) m++;
      if (input.peek(m) === BACKTICK) n = m;
    } else if (c === mark && input.peek(n + 1) === mark && n > 2 && !isSpace(input.peek(n - 1))) {
      input.acceptToken(term, n + 2);
      return true;
    }
  }
  return false;
}

/** Escapes, code spans, `@(...)`, `{{...}}`, and the formats. */
export const spans = new ExternalTokenizer(
  (input, stack) => {
    const c = input.next;
    if (c === BACKSLASH) {
      const mark = input.peek(1);
      // `\,,` and `\^^` are the two marks as text; a single `\,` or `\^` is no escape
      if ((mark === COMMA || mark === CARET) && input.peek(2) === mark) {
        if (stack.canShift(Escape)) input.acceptToken(Escape, 3);
      } else if (stack.canShift(Escape) && ESCAPABLE.has(mark)) input.acceptToken(Escape, 2);
    } else if (c === AT && input.peek(1) === LPAREN) {
      const len = stack.canShift(InlineScript) ? sexprLength(input, 1) : 0;
      if (len) input.acceptToken(InlineScript, 1 + len);
    } else if (c === LBRACE && input.peek(1) === LBRACE) {
      const len = stack.canShift(Transclusion) ? transclusionLength(input) : 0;
      if (len) input.acceptToken(Transclusion, len);
    } else if (c === BACKTICK) {
      if (!stack.canShift(InlineCode)) return;
      let n = 1;
      for (; input.peek(n) >= 0 && input.peek(n) !== BACKTICK; n++) {
        if (input.peek(n) !== NL) continue;
        // it ends with its paragraph: a stray backtick is not the start of code further down
        let m = n + 1;
        while (input.peek(m) === SPACE || input.peek(m) === TAB || input.peek(m) === CR) m++;
        if (input.peek(m) === NL || input.peek(m) < 0) return;
      }
      if (input.peek(n) === BACKTICK) input.acceptToken(InlineCode, n + 1);
    } else if (c === STAR && input.peek(1) === STAR) {
      if (stack.canShift(Strong)) format(input, Strong, [STAR, STAR]);
    } else if (c === UNDERSCORE) {
      if (input.peek(1) === UNDERSCORE) {
        if (stack.canShift(Underline)) format(input, Underline, [UNDERSCORE, UNDERSCORE]);
      } else if (stack.canShift(Emphasis)) format(input, Emphasis, [UNDERSCORE]);
    } else if (c === TILDE && stack.canShift(Strike)) format(input, Strike, [TILDE]);
    else if (c === COMMA && input.peek(1) === COMMA && stack.canShift(Subscript)) pairFormat(input, Subscript, COMMA);
    else if (c === CARET && input.peek(1) === CARET && stack.canShift(Superscript)) pairFormat(input, Superscript, CARET);
  },
  { contextual: true },
);
