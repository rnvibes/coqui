// The editor's languages: Rana, Coqui's markup, with the Scheme of `<script>` bodies inside it, and bold,
// italic, underline and struck spans read again so that formats nest. The grammars are
// `markup.grammar` and `scheme.grammar`; `pnpm grammar` makes the parsers from them.

import { LRLanguage, LanguageSupport, HighlightStyle, syntaxHighlighting, indentNodeProp, delimitedIndent } from '@codemirror/language';
import { styleTags, tags as t } from '@lezer/highlight';
import { parseMixed } from '@lezer/common';
import { parser as markupParser } from './markup-parser.js';
import { parser as schemeParser } from './scheme-parser.js';

const NOTE_TYPE = 'text/vnd.coqui';

const schemeStyle = styleTags({
  LineComment: t.lineComment,
  BlockComment: t.blockComment,
  String: t.string,
  Number: t.number,
  Boolean: t.bool,
  Character: t.character,
  Keyword: t.propertyName,
  Special: t.keyword,
  Identifier: t.variableName,
  Dot: t.punctuation,
  "' ` , ,@ #;": t.operator,
  '( ) #( %(': t.paren,
  '[ ]': t.squareBracket,
});

const markupStyle = styleTags({
  Heading: t.heading,
  HeadingMark: t.processingInstruction,
  Quote: t.quote,
  QuoteMark: t.processingInstruction,
  ListMark: t.list,
  TaskMark: t.atom,
  TableBar: t.separator,
  Strong: t.strong,
  Emphasis: t.emphasis,
  Underline: t.link,
  Strike: t.strikethrough,
  InlineCode: t.monospace,
  CodeBody: t.monospace,
  MathBody: t.special(t.string),
  Escape: t.escape,
  'Dash Ellipsis Arrow Entity': t.operator,
  WikiLink: t.link,
  'TagOpen ScriptOpen CodeOpen MathOpen CloseTag CloseScript CloseCode CloseMath': t.tagName,
  'TagEnd TagSelfEnd': t.angleBracket,
  AttributeName: t.attributeName,
  AttributeValue: t.attributeValue,
  '=': t.definitionOperator,
});

const scheme = schemeParser.configure({
  props: [
    schemeStyle,
    indentNodeProp.add({
      'List ShortFn Vector': delimitedIndent({ closing: ')', align: false }),
      Brackets: delimitedIndent({ closing: ']', align: false }),
    }),
  ],
});

/** How many characters of delimiter open and close each format. */
const FORMATS = { Strong: 2, Underline: 2, Emphasis: 1, Strike: 1 };

const markupBase = markupParser.configure({ props: [markupStyle] });

// the inside of a format is parsed again, by the same grammar without its block structure
const wrap = parseMixed((node) => {
  if (node.name === 'ScriptBody') return { parser: scheme };
  const delimiter = FORMATS[node.name];
  if (delimiter && node.to - node.from > 2 * delimiter) {
    return { parser: inline, overlay: [{ from: node.from + delimiter, to: node.to - delimiter }] };
  }
  return null;
});

const inline = markupBase.configure({ top: 'Inline', wrap });
const markup = markupBase.configure({ wrap });

// Notes are prose: an apostrophe or a quote is not a pair, so only brackets close themselves
const markupData = { closeBrackets: { brackets: ['(', '['] } };

export const coquiMarkup = LRLanguage.define({ parser: markup, languageData: markupData, name: 'rana' });

/** Colours for the tags above, readable on a light page and a dark one. */
export const coquiHighlight = HighlightStyle.define([
  { tag: t.heading, fontWeight: 'bold', color: '#1d5fa8' },
  { tag: t.processingInstruction, color: '#8a8f98' },
  { tag: t.quote, color: '#6a737d', fontStyle: 'italic' },
  { tag: t.list, color: '#b4541a', fontWeight: 'bold' },
  { tag: t.atom, color: '#b4541a' },
  { tag: t.separator, color: '#8a8f98' },
  { tag: t.strong, fontWeight: 'bold' },
  { tag: t.emphasis, fontStyle: 'italic' },
  { tag: t.link, textDecoration: 'underline' },
  { tag: t.strikethrough, textDecoration: 'line-through' },
  { tag: t.monospace, color: '#a3441f' },
  { tag: t.escape, color: '#8a8f98' },
  { tag: t.operator, color: '#8a8f98' },
  { tag: t.tagName, color: '#1d7a5a' },
  { tag: t.angleBracket, color: '#1d7a5a' },
  { tag: t.attributeName, color: '#7b4fb3' },
  { tag: t.attributeValue, color: '#a3441f' },
  { tag: t.definitionOperator, color: '#8a8f98' },
  { tag: t.special(t.string), color: '#a3441f' },
  { tag: t.keyword, color: '#1d5fa8', fontWeight: 'bold' },
  { tag: t.propertyName, color: '#7b4fb3' },
  { tag: t.variableName, color: 'inherit' },
  { tag: t.string, color: '#a3441f' },
  { tag: t.number, color: '#1d7a5a' },
  { tag: t.bool, color: '#1d7a5a' },
  { tag: t.character, color: '#1d7a5a' },
  { tag: [t.lineComment, t.blockComment], color: '#6a737d', fontStyle: 'italic' },
  { tag: [t.paren, t.squareBracket, t.punctuation], color: '#8a8f98' },
]);

/** The extensions that highlight a note of this content type. Other types are shown as typed. */
export function languageFor(contentType) {
  if (contentType === 'vnd.note-script') return schemeLanguage();
  return contentType === NOTE_TYPE ? [new LanguageSupport(coquiMarkup), syntaxHighlighting(coquiHighlight)] : [];
}

/** Scheme on its own, as the RANA prompt reads what is typed into it. */
export function schemeLanguage() {
  const lang = LRLanguage.define({ parser: scheme, name: 'rana-scheme' });
  return [new LanguageSupport(lang), syntaxHighlighting(coquiHighlight)];
}
