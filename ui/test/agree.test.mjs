// The editor's grammar and the Rust parser must read the same prose. `corpus.json` is made by the Rust test
// `the_corpus_for_the_editor_grammar_is_what_the_parser_finds`: each input with how many of each format the parser
// finds. Here the Lezer grammar that colours the editor is asked the same question.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { NodeProp } from '@lezer/common';
import { coquiMarkup } from '../lang/language.js';

const corpus = JSON.parse(readFileSync(new URL('./corpus.json', import.meta.url), 'utf8'));
const NAMES = ['Strong', 'Emphasis', 'Underline', 'Strike', 'Subscript', 'Superscript', 'InlineCode', 'InlineScript', 'Comment', 'Term', 'Definition', 'WikiLink', 'Arrow', 'Dash', 'Ellipsis', 'Transclusion'];

const ordered = (counts) => Object.fromEntries(NAMES.map((n) => [n, counts[n]]));

function found(src) {
  const counts = Object.fromEntries(NAMES.map((n) => [n, 0]));
  // the inside of a bold, italic, underline, struck, subscript or superscript span is a second parse, mounted in the first: count in both
  const walk = (tree) =>
    tree.iterate({
      enter(n) {
        if (n.name in counts) counts[n.name]++;
        const mounted = n.tree && n.tree.prop(NodeProp.mounted);
        if (mounted) walk(mounted.tree);
      },
    });
  walk(coquiMarkup.parser.parse(src));
  return counts;
}

// Where the colouring is knowingly simpler than the meaning: a run of three delimiters (`***`, `___`), which the
// parser pairs by length and the grammar does not, and a format inside the label of a `[[...]]` link, which the
// grammar colours as one piece, and a `{{...}}` whose parameters are wrong. Each must still differ, so an entry that is fixed has to be taken off.
const KNOWN = new Set(['***both***', '[[**b**|T]]', '~***.[[L|T]]**', '~**))__a**', '_)___', '{{T|a}}']);

test('the editor grammar finds what the Rust parser finds in the corpus', () => {
  assert.ok(corpus.length > 300);
  const wrong = corpus.filter((row) => !KNOWN.has(row.src) && JSON.stringify(found(row.src)) !== JSON.stringify(ordered(row.found)));
  const show = wrong.slice(0, 15).map((r) => `${JSON.stringify(r.src)}\n   rust:   ${JSON.stringify(Object.fromEntries(Object.entries(r.found).filter(([, v]) => v)))}\n   lezer:  ${JSON.stringify(Object.fromEntries(Object.entries(found(r.src)).filter(([, v]) => v)))}`);
  assert.equal(wrong.length, 0, `${wrong.length} of ${corpus.length} differ:\n${show.join('\n')}`);
});

test('every known difference is still a difference', () => {
  for (const src of KNOWN) {
    const row = corpus.find((r) => r.src === src);
    assert.ok(row, `${JSON.stringify(src)} is no longer in the corpus`);
    assert.notEqual(JSON.stringify(found(src)), JSON.stringify(ordered(row.found)), `${JSON.stringify(src)} agrees now: take it off KNOWN`);
  }
});
