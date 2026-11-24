// The text of a template, `@{text ${expr}}`, as `rana::markup::template` reads it: to the next `${`, or the next brace,
// with a backslash and what follows it, and an `@(...)`, stepped over.

import { ExternalTokenizer } from '@lezer/lr';
import { TemplateText, TemplateHole } from './scheme-parser.terms.js';
import { sexprLength } from './sexpr.js';

const [AT, LPAREN, LBRACE, RBRACE, DOLLAR, BACKSLASH] = ['@', '(', '{', '}', '$', '\\'].map((c) => c.charCodeAt(0));

export const templateText = new ExternalTokenizer((input, stack) => {
  if (input.next === DOLLAR && input.peek(1) === LBRACE && stack.canShift(TemplateHole)) return input.acceptToken(TemplateHole, 2);
  if (!stack.canShift(TemplateText)) return;
  let n = 0;
  for (; ; n++) {
    const c = input.peek(n);
    if (c < 0 || c === LBRACE || c === RBRACE || (c === DOLLAR && input.peek(n + 1) === LBRACE)) break;
    if (c === BACKSLASH) n++;
    else if (c === AT && input.peek(n + 1) === LPAREN) n += sexprLength(input, n + 1);
  }
  if (n > 0) input.acceptToken(TemplateText, n);
});
