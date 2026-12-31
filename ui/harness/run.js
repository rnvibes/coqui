// Runs one suite against the page beside it and writes the result into #results.
// `?suite=checks` (default), `?suite=recording` or `?suite=fuzz&seed=N&steps=M`; add `&record=1` to make the recording the expected one.
// A script can read `window.__harness` when `done` is true.

import { runChecks } from './checks.js';
import { runRecording } from './recording.js';
import { runCaptureChecks } from './capture.js';
import { runFuzz } from './fuzz.js';
import { runWysiwygChecks } from './wysiwyg.js';
import { runLiveChecks } from './live.js';
import { runSeamChecks } from './seam.js';
import { runReplChecks } from './repl.js';
import { runTitleTreeChecks } from './title-tree.js';
import { runReplaceChecks } from './replace.js';
import { runLandingChecks } from './landing.js';
import { runQuitChecks } from './quit.js';
import { runEscapeChecks } from './escape.js';
import { runTranscribe } from './transcribe.js';
import { runPanesChecks } from './panes.js';

const params = new URLSearchParams(location.search);
const suite = params.get('suite') || 'checks';
const results = document.getElementById('results');
const ids = (value) => value.replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, '<id>');

// A page that is hidden (the Browser pane behind another window, a tab in the background) has its timers slowed to a
// crawl, and the suites wait on timers: they then fail on timing, or seem never to finish. Say so while it runs, at the
// top of the results, and in `window.__harness.hidden`.
const HIDDEN = 'this page was hidden while it ran, so its timers were slowed: timing checks may fail and a suite may seem never to finish. Show the page and run it again.';
let hidden = false;
const noteHidden = () => {
  if (!document.hidden || hidden) return;
  hidden = true;
  if (!window.__harness?.done) results.textContent = `running… (${HIDDEN})`;
};
document.addEventListener('visibilitychange', noteHidden);
noteHidden();

function show(lines) {
  if (hidden) lines = [[`warning: ${HIDDEN}`, 'fail'], ...lines];
  results.replaceChildren();
  for (const [text, cls] of lines) {
    const line = document.createElement('div');
    line.textContent = text;
    if (cls) line.className = cls;
    results.append(line);
  }
}

const links = 'other suites: ?suite=checks, ?suite=recording, ?suite=fuzz&seed=1&steps=60';

async function main() {
  if (suite === 'panes' || suite === 'transcribe' || suite === 'landing' || suite === 'escape' || suite === 'quit' || suite === 'replace' || suite === 'title-tree' || suite === 'checks' || suite === 'fuzz' || suite === 'capture' || suite === 'wysiwyg' || suite === 'live' || suite === 'seam' || suite === 'repl') {
    const checks = suite === 'panes' ? await runPanesChecks() : suite === 'transcribe' ? await runTranscribe() : suite === 'landing' ? await runLandingChecks() : suite === 'escape' ? await runEscapeChecks() : suite === 'quit' ? await runQuitChecks() : suite === 'replace' ? await runReplaceChecks() : suite === 'title-tree' ? await runTitleTreeChecks() : suite === 'repl' ? await runReplChecks() : suite === 'wysiwyg' ? await runWysiwygChecks() : suite === 'live' ? await runLiveChecks() : suite === 'seam' ? await runSeamChecks() : suite === 'capture' ? await runCaptureChecks() : suite === 'fuzz' ? await runFuzz(Number(params.get('seed') || 1), Number(params.get('steps') || 60)) : await runChecks();
    const failed = checks.filter((c) => !c[1]);
    show([
      [`checks: ${checks.length - failed.length} passed, ${failed.length} failed`, failed.length ? 'fail' : 'pass'],
      ...checks.map(([name, ok, detail]) => [`${ok ? 'PASS' : 'FAIL'}  ${name}${ok ? '' : `\n      ${detail}`}`, ok ? 'pass' : 'fail']),
      ['', ''],
      [links, ''],
    ]);
    window.__harness = { done: true, hidden, suite, failed: failed.length, checks };
    return;
  }

  const recording = JSON.parse(ids(JSON.stringify(await runRecording())));
  if (params.get('record')) {
    await fetch('/__record', { method: 'POST', body: `${JSON.stringify(recording, null, 1)}\n` });
    show([[`recorded ${recording.length} steps into expected.json`, 'pass'], ['', ''], [links, '']]);
    window.__harness = { done: true, hidden, suite, failed: 0, recorded: recording.length };
    return;
  }
  const expected = await (await fetch('./expected.json')).json();
  const lines = [];
  let failed = 0;
  recording.forEach((step, i) => {
    const want = expected[i];
    const diff = want ? Object.keys(step).filter((k) => JSON.stringify(step[k]) !== JSON.stringify(want[k])) : ['(no such step expected)'];
    if (diff.length) failed += 1;
    lines.push([
      diff.length ? `FAIL  ${step.label}\n      differs in: ${diff.join(', ')}\n      was: ${diff.map((k) => JSON.stringify(want?.[k])).join(' | ').slice(0, 200)}\n      now: ${diff.map((k) => JSON.stringify(step[k])).join(' | ').slice(0, 200)}` : `PASS  ${step.label}`,
      diff.length ? 'fail' : 'pass',
    ]);
  });
  if (expected.length !== recording.length) {
    failed += 1;
    lines.push([`FAIL  expected ${expected.length} steps, got ${recording.length}`, 'fail']);
  }
  show([[`recording: ${recording.length - failed} of ${recording.length} steps match, ${failed} differ`, failed ? 'fail' : 'pass'], ...lines, ['', ''], [links, '']]);
  window.__harness = { done: true, hidden, suite, failed };
}

main().catch((e) => {
  show([[`harness error: ${e && e.stack ? e.stack : e}`, 'fail']]);
  window.__harness = { done: true, hidden, suite, failed: 1, error: String(e) };
});
