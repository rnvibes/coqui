// How long a piece of Scheme is, read from the characters of a tokenizer's input: `sexpr_len` and `template::read` of the
// Rust parser, for the editor's grammars.

const [AT, LPAREN, RPAREN, SEMI, HASH, PIPE, BACKSLASH, QUOTE2, LBRACE, RBRACE, DOLLAR] =
  ['@', '(', ')', ';', '#', '|', '\\', '"', '{', '}', '$'].map((c) => c.charCodeAt(0));
const NL = 10;
const FAR = 20000;

/**
 * The length of the Scheme expression that starts at offset `from` (its `(`), to the `)` that closes it: strings,
 * `;` comments, `#| |#` comments (which nest) and the characters `#\\(` and `#\\)` hold parentheses that do not
 * count, nor does what is in a template. 0 when it is never closed.
 */
export function sexprLength(input, from) {
  let depth = 0;
  for (let n = from; n < from + 20000; n++) {
    const c = input.peek(n);
    if (c < 0) return 0;
    if (c === QUOTE2) {
      for (n++; input.peek(n) >= 0 && input.peek(n) !== QUOTE2; n++) if (input.peek(n) === BACKSLASH) n++;
    } else if (c === SEMI) {
      while (input.peek(n + 1) >= 0 && input.peek(n + 1) !== NL) n++;
    } else if (c === HASH && input.peek(n + 1) === BACKSLASH) n += 2;
    else if (c === HASH && input.peek(n + 1) === PIPE) {
      // a `#| |#` comment, which nests
      let open = 1;
      for (n += 2; open > 0; n++) {
        const d = input.peek(n);
        if (d < 0) return 0;
        if (d === HASH && input.peek(n + 1) === PIPE) open++, n++;
        else if (d === PIPE && input.peek(n + 1) === HASH) open--, n++;
      }
      n--;
    } else if (c === AT && input.peek(n + 1) === LBRACE) {
      n += Math.max(templateLength(input, n) - 1, 0);
    } else if (c === LPAREN) depth++;
    else if (c === RPAREN && --depth === 0) return n + 1 - from;
  }
  return 0;
}

/** The length of the template, `@{text ${expr}}`, that starts at offset `from`. 0 when it is never closed. */
export function templateLength(input, from) {
  let depth = 0;
  for (let n = from + 2; n < from + FAR; n++) {
    const c = input.peek(n);
    if (c < 0) return 0;
    if (c === BACKSLASH) n++;
    else if (c === AT && input.peek(n + 1) === LPAREN) n += sexprLength(input, n + 1);
    else if (c === DOLLAR && input.peek(n + 1) === LBRACE) {
      n = holeEnd(input, n + 2);
      if (n < 0) return 0;
    } else if (c === LBRACE) depth++;
    else if (c === RBRACE && depth-- === 0) return n + 1 - from;
  }
  return 0;
}

/** Where the `}` is that closes the expression at offset `from`, or -1. */
function holeEnd(input, from) {
  let depth = 0;
  for (let n = from; n < from + FAR; n++) {
    const c = input.peek(n);
    if (c < 0) return -1;
    if (c === QUOTE2) {
      for (n++; input.peek(n) >= 0 && input.peek(n) !== QUOTE2; n++) if (input.peek(n) === BACKSLASH) n++;
    } else if (c === SEMI) {
      while (input.peek(n + 1) >= 0 && input.peek(n + 1) !== NL) n++;
    } else if (c === HASH && input.peek(n + 1) === BACKSLASH) n += 2;
    else if (c === HASH && input.peek(n + 1) === PIPE) {
      let open = 1;
      for (n += 2; open > 0; n++) {
        const d = input.peek(n);
        if (d < 0) return -1;
        if (d === HASH && input.peek(n + 1) === PIPE) open++, n++;
        else if (d === PIPE && input.peek(n + 1) === HASH) open--, n++;
      }
      n--;
    } else if (c === AT && input.peek(n + 1) === LBRACE) n += Math.max(templateLength(input, n) - 1, 0);
    else if (c === LBRACE) depth++;
    else if (c === RBRACE && depth-- === 0) return n;
  }
  return -1;
}
