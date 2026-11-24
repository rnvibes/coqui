// Colour for code that is read: each language parses, and the text is never changed by it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { tagHighlighter, tags as t } from '@lezer/highlight';
import { languageOf, parserOf, pieces } from '../lang/code.js';

const seen = tagHighlighter([
  { tag: t.keyword, class: 'keyword' }, { tag: t.string, class: 'string' }, { tag: t.comment, class: 'comment' },
  { tag: t.number, class: 'number' }, { tag: t.propertyName, class: 'prop' }, { tag: t.tagName, class: 'tag' },
  { tag: t.inserted, class: 'inserted' }, { tag: t.atom, class: 'atom' },
]);

const SAMPLES = {
  scheme: ['(define (f x)\n  ; a comment\n  "s")', 'comment', '; a comment'],
  rust: ['fn main() {\n    let s = "a < b & c";\n}\n', 'keyword', 'fn'],
  js: ['const a = `x`;\n\n// end', 'keyword', 'const'],
  ts: ['interface A { b: string }', 'keyword', 'interface'],
  tsx: ['const a: A = <b>hi</b>;', 'keyword', 'const'],
  css: ['a { color: red; }', 'prop', 'color'],
  html: ['<p class="x">hi</p>', 'tag', 'p'],
  json: ['{"a": [1, true]}', 'number', '1'],
  python: ['def f():\n    return "x"  # c', 'keyword', 'def'],
  go: ['func main() {}', 'keyword', 'func'],
  c: ['int main(void) { return 0; }', 'keyword', 'return'],
  java: ['class A { int b = 1; }', 'keyword', 'class'],
  yaml: ['a: "b" # c', 'comment', '# c'],
  bash: ['if true; then echo "hi"; fi\n# done', 'string', '"hi"'],
  toml: ['[a]\nb = "c" # d', 'string', '"c"'],
  ini: ['[a]\nb=c', null],
  xml: ['<a b="c"/>', 'tag', 'a'],
  sql: ["SELECT a FROM b WHERE c = 'd';", 'keyword', 'SELECT'],
  sqlite: ['PRAGMA x; SELECT 1;', 'keyword', 'SELECT'],
  swift: ['func f() -> Int { return 1 }', 'keyword', 'func'],
  ruby: ['def f\n  "x"\nend', 'keyword', 'def'],
  lua: ['local a = 1', 'keyword', 'local'],
  haskell: ['f :: Int\nf = 1 -- c', 'comment', '-- c'],
  ocaml: ['let a = 1', 'keyword', 'let'],
  clojure: ['(def a "b")', 'string', '"b"'],
  kotlin: ['fun f() {}', 'keyword', 'fun'],
  csharp: ['class A { }', 'keyword', 'class'],
  scala: ['def f = 1', 'keyword', 'def'],
  diff: ['+a\n-b', 'inserted', '+a'],
  dockerfile: ['FROM a\nRUN b', 'keyword', 'FROM'],
  rana: ['# Hi\n\n<b>x</b>\n', null],
};

for (const [name, [text, kind, word]] of Object.entries(SAMPLES)) {
  test(`code: ${name} is coloured, and its text stays as it was`, async () => {
    const got = pieces(text, await parserOf(languageOf(`language-${name}`)), seen);
    assert.equal(got.map(([s]) => s).join(''), text);
    if (kind) assert.ok(got.some(([s, c]) => s.trim() === word && c.includes(kind)), JSON.stringify(got));
  });
}

test('code: a language is found by its class, in any case and among others; an unknown one is not', () => {
  assert.ok(languageOf('raw language-Rust x'));
  assert.equal(languageOf('language-klingon'), null);
  assert.equal(languageOf('my-language-rust'), null);
  assert.equal(languageOf('language-__proto__'), null);
  assert.equal(languageOf(''), null);
});

test('code: the comments of a CodeMirror mode have the colour of comments', async () => {
  const got = pieces('ls # c', await parserOf(languageOf('language-bash')));
  assert.ok(got.some(([s, c]) => s === '# c' && c), JSON.stringify(got));
});
