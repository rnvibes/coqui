// The grammars that colour the editor: what they find in a note, and that a mistake never breaks the rest.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { NodeProp } from '@lezer/common';
import { coquiMarkup } from '../lang/language.js';

/** The names of the nodes in the text, with their text, in order. Text and other characters are left out. */
function nodes(src) {
  const out = [];
  coquiMarkup.parser.parse(src).iterate({
    enter(n) {
      if (n.name !== 'text' && n.name !== 'other') out.push([n.name, src.slice(n.from, n.to)]);
    },
  });
  return out;
}
const names = (src) => nodes(src).map(([n]) => n);
const has = (src, name, text) => nodes(src).some(([n, t]) => n === name && (text === undefined || t === text));

test('block marks colour only at the start of a line', () => {
  assert.ok(has('# Title', 'HeadingMark', '#'));
  assert.ok(!names('a # b').includes('HeadingMark'));
  assert.ok(!names('#nospace').includes('HeadingMark'));
  assert.ok(has('+* [x] done', 'ListMark', '+*') && has('+* [x] done', 'TaskMark', '[x]'));
  assert.ok(!names('2 * 3').includes('ListMark'));
  assert.ok(has('> > nested', 'QuoteMark') && nodes('> > nested').filter(([n]) => n === 'QuoteMark').length === 2);
  assert.ok(!names('x > y').includes('QuoteMark'));
  assert.ok(has('| a | b |', 'TableBar') && !names('a | b').includes('TableBar'));
});

test('formats need flanking and a closer, and nest', () => {
  assert.ok(has('**bold** x', 'Strong', '**bold**'));
  assert.ok(!names('user_profile_id and 2 * 3 and x < y').some((n) => ['Emphasis', 'Strong', 'Tag'].includes(n)));
  assert.ok(!names('**never closed').includes('Strong'));
  assert.ok(!names('**a\n\nb**').includes('Strong'), 'a blank line ends it');
  assert.ok(has('_i_ __u__ ~s~', 'Emphasis') && has('_i_ __u__ ~s~', 'Underline') && has('_i_ __u__ ~s~', 'Strike'));
  // the inside of a format is parsed again, so the italic is found within the bold
  let node = coquiMarkup.parser.parse('**bold _both_**').resolveInner(9, 1);
  const chain = [];
  for (; node; node = node.parent) chain.push(node.name);
  assert.deepEqual(chain.filter((n) => n === 'Strong' || n === 'Emphasis'), ['Emphasis', 'Strong']);
  assert.ok(!names('`**not**`').includes('Strong'), 'backticks are verbatim');
  assert.ok(has('\\*', 'Escape') && has('a -- b ...', 'Dash') && has('a -- b ...', 'Ellipsis'));
  assert.ok(has('go &darr; &#8595; &#x2193; now', 'Entity') && !has('<code>&darr;</code>', 'Entity') && !has('x & y &', 'Entity'), 'character references in prose, not in raw bodies');
  assert.ok(has('a -> b <- c', 'Arrow') && !has('<code>a -> b</code>', 'Arrow'), 'arrows in prose, not in raw bodies');
  assert.ok(has('see [[Dune]] and [[a|Dune]]', 'WikiLink') && !has('[ ] [x] [[a', 'WikiLink') && !has('<code>[[a]]</code>', 'WikiLink'));
  for (const yes of ['{{Note}}', 'a {{Note::field}} b', '{{::path}}', '{{*self*::path}}', '{{N|a=1, b="x }} | y"}}', '{{N|a=“x, y”}}', '| {{N|a=1}} | b |']) assert.ok(has(yes, 'Transclusion'), yes);
  for (const no of ['{{}}', '{{N', '{{N::}}', '`{{N}}`', '<code>{{N}}</code>', '\\{{N}}', '{{{N}}}', '{N}', '@(f "{{N}}")']) assert.ok(!has(no, 'Transclusion'), no);
});

test('tags: names, attributes, flags, raw bodies', () => {
  const n = nodes('<link to="A B" flag>label</link>');
  assert.deepEqual(n.filter(([k]) => ['TagOpen', 'AttributeName', 'AttributeValue', 'CloseTag'].includes(k)).map(([, t]) => t), ['<link', 'to', '"A B"', 'flag', '</link>']);
  assert.ok(!names('x < y and a <= 10').includes('TagOpen'), 'a < that opens nothing is text');
  assert.ok(!names('a <b never closed').includes('TagOpen'), 'a < with no > is text');
  assert.ok(has('<callout>\n\ntext\n\n</callout>', 'TagOpen') && has('<callout>\n\ntext\n\n</callout>', 'CloseTag'));
  assert.ok(has('<callout style="a > b">x</callout>', 'AttributeValue', '"a > b"'));
  // raw bodies are not markup, and a script's is Scheme
  const raw = '<math>x < y **z**</math>';
  assert.ok(has(raw, 'MathBody', 'x < y **z**') && !names(raw).includes('Strong'));
  const script = names('<script>\n(def x :tag "a" 1) <b>no</b>\n</script>');
  assert.ok(script.includes('Program') && script.includes('Special') && script.includes('Keyword') && !script.includes('TagOpen'));
});

test('a mistake never stops what follows', () => {
  const src = '<script>\n(def (f x) \n</script>\n\n# After **ok**';
  assert.ok(has(src, 'HeadingMark') && has(src, 'Strong', '**ok**'));
  const open = '<code>never closed\n\n# still code';
  assert.ok(names(open).includes('CodeBody'));
});

test('Scheme: the dialect', () => {
  const src = '<script>\n; c\n(def-xml callout :tag "callout" :block #t :renders %(div :style "x" _))\n(f #:k \'a [b] 1.5 #\\a)\n</script>';
  const n = names(src);
  for (const want of ['LineComment', 'Special', 'Keyword', 'Boolean', 'ShortFn', 'String', 'Number', 'Character', 'Brackets', 'Quoted']) {
    assert.ok(n.includes(want), want);
  }
  assert.ok(!n.includes('⚠'));
});

test('Scheme: a template is markup, around its expressions', () => {
  // the text of a template is a second parse, mounted in the first
  const all = (text) => {
    const out = [];
    const walk = (tree) => tree.iterate({
      enter(n) {
        out.push([n.name, text.slice(n.from, n.to)]);
        const mounted = n.tree && n.tree.prop(NodeProp.mounted);
        if (mounted) walk(mounted.tree);
      },
    });
    walk(coquiMarkup.parser.parse(text));
    return out;
  };
  const src = '<script>\n(def (c title) @{\n  : <badge>${title}</badge> **b** (" { } ;\n  ${(map %(f _ "}" @{_x_}) xs)} $x_{1}$ \\}\n})\n(g 1)\n</script>\n\n# After';
  const found = all(src);
  const n = found.map(([name]) => name);
  for (const want of ['Template', 'TemplateText', 'TemplateBraces', 'Hole', 'TagOpen', 'TermMark', 'ShortFn', 'Number']) assert.ok(n.includes(want), want);
  assert.ok(!n.includes('⚠'), n.join(' '));
  assert.ok(n.includes('Strong') && n.includes('Emphasis') && has(src, 'HeadingMark'));
  assert.ok(has('a @((f) @{:) "${x}"}) b', 'InlineScript', '@((f) @{:) "${x}"})'));
});
