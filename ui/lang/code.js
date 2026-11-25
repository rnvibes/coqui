// Colour for code that is read, not edited: a drawn page's `<code class="language-x">`, from any kind of note. The
// colours are the editor's (`coquiHighlight`), and a language's parser is loaded the first time a page needs it.

import { highlightCode } from '@lezer/highlight';
import { StreamLanguage } from '@codemirror/language';
import { StyleModule } from 'style-mod';
import { coquiHighlight, coquiMarkup, scheme } from './language.js';

/** Longer code than this stays plain: it is parsed in one go, on the page's own thread. */
export const MAX_CODE = 200_000;

const lezer = (load, config) => () => load().then((m) => (config ? m.parser.configure(config) : m.parser));
const javascript = (dialect) => lezer(() => import('@lezer/javascript'), { dialect });
/** A CodeMirror mode: colours, with no tree behind them. */
const mode = (load, name) => () => load().then((m) => StreamLanguage.define(m[name]).parser);
const clike = (name) => mode(() => import('@codemirror/legacy-modes/mode/clike'), name);

const LANGUAGES = [
  ['scheme scm steel racket rkt lisp', () => scheme],
  ['rana coqui', () => coquiMarkup.parser],
  ['rust rs', lezer(() => import('@lezer/rust'))],
  ['javascript js mjs cjs jsx', javascript('jsx')],
  ['typescript ts mts cts', javascript('ts')],
  ['tsx', javascript('jsx ts')],
  ['css', lezer(() => import('@lezer/css'))],
  ['html htm xhtml', lezer(() => import('@lezer/html'))],
  ['json jsonc json5', lezer(() => import('@lezer/json'))],
  ['python py python3', lezer(() => import('@lezer/python'))],
  ['go golang', lezer(() => import('@lezer/go'))],
  ['cpp c++ cc cxx hpp h c', lezer(() => import('@lezer/cpp'))],
  ['java', lezer(() => import('@lezer/java'))],
  ['yaml yml', lezer(() => import('@lezer/yaml'))],
  ['kotlin kt', clike('kotlin')],
  ['csharp cs c#', clike('csharp')],
  ['scala', clike('scala')],
  ['bash sh shell zsh console', mode(() => import('@codemirror/legacy-modes/mode/shell'), 'shell')],
  ['toml', mode(() => import('@codemirror/legacy-modes/mode/toml'), 'toml')],
  ['ini properties conf', mode(() => import('@codemirror/legacy-modes/mode/properties'), 'properties')],
  ['xml svg', mode(() => import('@codemirror/legacy-modes/mode/xml'), 'xml')],
  ['sql', mode(() => import('@codemirror/legacy-modes/mode/sql'), 'standardSQL')],
  ['sqlite', mode(() => import('@codemirror/legacy-modes/mode/sql'), 'sqlite')],
  ['swift', mode(() => import('@codemirror/legacy-modes/mode/swift'), 'swift')],
  ['ruby rb', mode(() => import('@codemirror/legacy-modes/mode/ruby'), 'ruby')],
  ['lua', mode(() => import('@codemirror/legacy-modes/mode/lua'), 'lua')],
  ['haskell hs', mode(() => import('@codemirror/legacy-modes/mode/haskell'), 'haskell')],
  ['ocaml ml', mode(() => import('@codemirror/legacy-modes/mode/mllike'), 'oCaml')],
  ['clojure clj', mode(() => import('@codemirror/legacy-modes/mode/clojure'), 'clojure')],
  ['diff patch', mode(() => import('@codemirror/legacy-modes/mode/diff'), 'diff')],
  ['dockerfile docker', mode(() => import('@codemirror/legacy-modes/mode/dockerfile'), 'dockerFile')],
];

const byName = new Map(LANGUAGES.flatMap(([names, load]) => names.split(' ').map((name) => [name, { load, parser: null }])));

/** The language a class list names (`language-rust`), if it is one that is known. */
export function languageOf(className) {
  const name = /(?:^|\s)language-(\S+)/.exec(className)?.[1].toLowerCase();
  return byName.get(name) ?? null;
}

/** The parser of a language, loaded once. */
export async function parserOf(language) {
  language.parser ??= await language.load();
  return language.parser;
}

/** The text in pieces, `[text, classes]`, which joined are the text as it was. */
export function pieces(text, parser, highlighter = coquiHighlight) {
  const out = [];
  highlightCode(
    text,
    parser.parse(text),
    highlighter,
    (part, classes) => out.push([part, classes]),
    () => out.push(['\n', '']),
  );
  return out;
}

function paint(el, parser) {
  StyleModule.mount(document, coquiHighlight.module); // once: it is the editor's own sheet
  el.replaceChildren(
    ...pieces(el.textContent, parser).map(([text, classes]) => {
      if (!classes) return document.createTextNode(text);
      const span = document.createElement('span');
      span.className = classes;
      span.textContent = text;
      return span;
    }),
  );
}

/** Colour the code under `root`. What is in no known language, or is not only text, is left as it is. */
export function highlightBlocks(root) {
  for (const el of root.querySelectorAll('code[class*="language-"]')) {
    const language = languageOf(el.className);
    if (!language || el.childElementCount || el.textContent.length > MAX_CODE) continue;
    if (language.parser) paint(el, language.parser); // already loaded: no flash of plain code
    else
      parserOf(language).then(
        (parser) => !el.childElementCount && paint(el, parser),
        (e) => console.error(`code: ${el.className}`, e), // it stays plain
      );
  }
}

/** As `highlightBlocks`, done when it is: for a page that is kept and not shown. */
export async function paintBlocks(root) {
  for (const el of root.querySelectorAll('code[class*="language-"]')) {
    const language = languageOf(el.className);
    if (!language || el.childElementCount || el.textContent.length > MAX_CODE) continue;
    try {
      paint(el, await parserOf(language));
    } catch (e) {
      console.error(`code: ${el.className}`, e); // it stays plain
    }
  }
}

/** The colours of code, as a style sheet. */
export const codeStyle = () => coquiHighlight.module.getRules();
