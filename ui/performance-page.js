// Settings ▸ Vault ▸ Performance, and `:performance`: how this vault has grown and how long things take in it, from what
// src-tauri/src/perf.rs keeps outside the vault. Counts, sizes and times only: nothing a note says is kept or shown.
//
// Two layers. The overview is what is felt and decided on: the vault's figures, how it grew, and how the commands felt
// grow with it. Details, folded, are for finding why: render in its parts, opening the vault, every other command, and
// the slowest SQL.

import { el } from './dom.js';
import { renderCharts } from './charts.js';

/** What is felt, in the order it is shown. `show note` is timed by the page, from asking for a note to having it drawn. */
const FELT = [
  ['show note', 'Show note'],
  ['search', 'Search'],
  ['save', 'Save'],
  ['open note', 'Open by title'],
  ['notes panel', 'Notes list'],
];
/** Render in its parts, the order they run in. `draw` is the page's own: putting the HTML in and drawing charts, math, code. */
const RENDER_PARTS = [
  ['render: globals', 'Global scripts'],
  ['render: parse', 'Parse'],
  ['render: scripts', 'Scripts and includes'],
  ['render: links', 'Links'],
  ['render: html', 'HTML'],
  ['draw', 'Drawing'],
];
/** Timed only on opening, so their times are cold. */
const OPENING = [
  ['open vault', 'Open vault'],
  ['open locked note', 'Open locked note'],
];
const OTHER_LABELS = { 'get note': 'Load note', 'list notes': 'All notes', render: 'Render (backend)' };
const ALL_LABELS = Object.fromEntries([...FELT, ...RENDER_PARTS, ...OPENING, ...Object.entries(OTHER_LABELS)]);
const label = (name) => ALL_LABELS[name] ?? name;

const BUILD_KEY = 'coqui.performance-build';
const DETAILS_KEY = 'coqui.performance-details';

export function bytes(n) {
  if (n == null) return '—';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let v = n;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u += 1;
  }
  return `${v >= 100 || u === 0 ? Math.round(v) : v.toFixed(1)} ${units[u]}`;
}

export function ms(us) {
  if (us == null || Number.isNaN(us)) return '—';
  const m = us / 1000;
  if (m < 1) return `${m.toFixed(2)} ms`;
  if (m < 100) return `${m.toFixed(1)} ms`;
  if (m < 10000) return `${Math.round(m)} ms`;
  return `${(m / 1000).toFixed(1)} s`;
}

const remember = (key, value) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    // kept for this page only
  }
};
const recall = (key, fallback) => {
  try {
    return localStorage.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
};

/** The last snapshot of each day, oldest first. */
export function byDay(snapshots) {
  const days = new Map();
  for (const s of snapshots) days.set(s.at.slice(0, 10), s);
  return [...days.entries()].map(([day, s]) => ({ day, ...s }));
}

/** The p95 of `name` over the days from `from` to `to` (YYYY-MM-DD, both kept), weighted by how often it ran each day. */
export function windowP95(daily, name, from, to) {
  const rows = daily.filter((d) => d.name === name && d.day >= from && d.day <= to);
  const count = rows.reduce((n, d) => n + d.count, 0);
  if (!count) return null;
  return rows.reduce((sum, d) => sum + d.p95_us * d.count, 0) / count;
}

const dayOffset = (days) => {
  const d = new Date();
  d.setDate(d.getDate() - days);
  return d.toLocaleDateString('en-CA'); // YYYY-MM-DD, in the local day as perf.rs keeps it
};

const roundMs = (us) => Math.round(us) / 1000;

function chart(spec, height = 240) {
  const c = el('div', '', { className: 'ui-chart perf-chart' });
  c.style.minHeight = `${height}px`;
  // a legend of many keeps to one line, scrolled, so that on a narrow page it does not wrap over the axis
  const full = (spec.series?.length ?? 0) > 3 ? { ...spec, rawOption: { ...spec.rawOption, legend: { type: 'scroll' } } } : spec;
  c.setAttribute('data-chart', JSON.stringify(full));
  return c;
}

function tile(name, value, note) {
  const t = el('div', '', { className: 'perf-tile' });
  t.append(el('span', name, { className: 'perf-tile-label' }), el('span', value, { className: 'perf-tile-value' }));
  if (note) t.append(el('span', note, { className: 'perf-tile-note' }));
  return t;
}

function table(head, rows, className = '') {
  const t = el('table', '', { className: `perf-table ${className}`.trim() });
  const tr = el('tr');
  for (const h of head) tr.append(el('th', h));
  const thead = el('thead');
  thead.append(tr);
  const tbody = el('tbody');
  for (const r of rows) {
    const row = el('tr');
    for (const cell of r) row.append(cell instanceof Node ? cell : el('td', String(cell)));
    tbody.append(row);
  }
  t.append(thead, tbody);
  // scrolled sideways on a page too narrow for it, not past the page's edge
  const scroller = el('div', '', { className: 'perf-table-scroll' });
  scroller.append(t);
  return scroller;
}

const section = (title, ...children) => {
  const s = el('section', '', { className: 'settings-section perf-section' });
  s.append(el('h3', title), ...children);
  return s;
};
const hint = (text) => el('p', text, { className: 'perf-hint' });

/** Compare a recent p95 with an older one, in words. */
function trend(now, before) {
  if (now == null) return 'not run this week';
  if (before == null) return 'nothing a month ago to compare with';
  const r = now / before;
  if (r > 1.2) return `${Math.round((r - 1) * 100)}% slower than a month ago`;
  if (r < 0.83) return `${Math.round((1 / r - 1) * 100)}% faster than a month ago`;
  return 'about as a month ago';
}

/** A table of commands over the last 30 days: runs, p50 and p95 weighted by runs, and the slowest. */
function commandTable(rows, names) {
  const since = dayOffset(29);
  return table(
    ['Command', 'Runs', 'p50', 'p95', 'Slowest'],
    names.map((name) => {
      const mine = rows.filter((d) => d.name === name && d.day >= since);
      const runs = mine.reduce((n, d) => n + d.count, 0);
      const w = (k) => (runs ? mine.reduce((s, d) => s + d[k] * d.count, 0) / runs : null);
      return [label(name), runs.toLocaleString(), ms(w('p50_us')), ms(w('p95_us')), ms(mine.reduce((m, d) => Math.max(m, d.max_us), 0) || null)];
    }),
  );
}

/** p95 a day for each of `names`, as a line chart. */
function p95Chart(rows, names, title) {
  const x = [...new Set(rows.filter((d) => names.includes(d.name)).map((d) => d.day))].sort();
  return chart({
    type: 'line',
    title,
    subtitle: 'p95, ms',
    x,
    series: names.map((name) => ({ name: label(name), data: x.map((day) => { const d = rows.find((r) => r.name === name && r.day === day); return d ? roundMs(d.p95_us) : null; }) })),
  });
}

/** The overview: figures, growth, and how what is felt scales. */
function overview(report, days, warm) {
  const parts = [];
  const now = report.now ?? days.at(-1);
  const tiles = el('div', '', { className: 'perf-tiles' });
  if (now) {
    tiles.append(
      tile('Notes', now.notes.toLocaleString(), `${now.images.toLocaleString()} images, ${now.locked} locked`),
      tile('Vault file', bytes(now.db_bytes), `search index ${bytes(now.index_bytes)}`),
      tile('Per note', bytes(now.notes ? now.db_bytes / now.notes : null), `text ${bytes(now.notes ? now.text_bytes / now.notes : null)}`),
      tile('Free space', bytes(now.free_bytes), now.db_bytes ? `${Math.round((now.free_bytes / now.db_bytes) * 100)}% of the file, unused pages` : ''),
    );
  }
  const week = [dayOffset(6), dayOffset(0)];
  const monthAgo = [dayOffset(36), dayOffset(30)];
  for (const name of ['show note', 'search', 'save']) {
    const recent = windowP95(warm, name, ...week);
    tiles.append(tile(`${label(name)} p95`, ms(recent), trend(recent, windowP95(warm, name, ...monthAgo))));
  }
  parts.push(tiles);

  if (days.length) {
    const x = days.map((d) => d.day);
    const mb = (n) => Math.round((n / 1048576) * 100) / 100;
    parts.push(
      section(
        'Growth',
        chart({ type: 'line', title: 'Notes', x, series: [{ name: 'Notes', data: days.map((d) => d.notes) }, { name: 'Images', data: days.map((d) => d.images) }] }),
        chart({
          type: 'area',
          title: 'Vault file',
          subtitle: 'MB, by what it holds',
          stacked: true,
          x,
          series: [
            { name: 'Text', data: days.map((d) => mb(d.text_bytes)) },
            { name: 'Images', data: days.map((d) => mb(d.image_bytes)) },
            { name: 'Search index', data: days.map((d) => mb(d.index_bytes ?? 0)) },
            { name: 'Everything else', data: days.map((d) => mb(Math.max(0, d.db_bytes - d.text_bytes - d.image_bytes - (d.index_bytes ?? 0) - d.free_bytes))) },
            { name: 'Free', data: days.map((d) => mb(d.free_bytes)) },
          ],
        }),
      ),
    );
  }

  const felt = FELT.map(([n]) => n).filter((n) => warm.some((d) => d.name === n));
  if (felt.length) {
    // a dot a day, at that day's count of notes (the last known one, on a day with no snapshot)
    const notesOn = (day) => {
      let n = null;
      for (const d of days) if (d.day <= day) n = d.notes;
      return n;
    };
    parts.push(
      section(
        'Scaling',
        hint('Each dot is a day: how long the slowest 5% of each took (p95), against how many notes the vault had that day. A line that bends up is what to look into.'),
        chart({
          type: 'scatter',
          xLabel: 'Notes',
          yLabel: 'p95 ms',
          series: felt.map((name) => ({ name: label(name), data: warm.filter((d) => d.name === name && notesOn(d.day) != null).map((d) => [notesOn(d.day), roundMs(d.p95_us)]) })),
        }, 300),
      ),
      section('Over time', p95Chart(warm, felt, 'By day')),
      section('Last 30 days', commandTable(warm, felt)),
    );
  }
  return parts;
}

/** Details: what to look at once something in the overview is slow. */
function details(report, warm, cold) {
  const parts = [];

  // render in its parts: the mean of each a day, stacked, since means add up and p95s do not
  const renderRows = warm.filter((d) => RENDER_PARTS.some(([n]) => n === d.name));
  if (renderRows.length) {
    const x = [...new Set(renderRows.map((d) => d.day))].sort();
    parts.push(
      section(
        'Showing a note, in its parts',
        hint('The mean time of each part a day. Parse to HTML are in Coqui; drawing is the page putting it in and drawing its charts, math and code. Scripts and includes are your notes’ own.'),
        chart({
          type: 'bar',
          stacked: true,
          subtitle: 'mean, ms',
          x,
          series: RENDER_PARTS.map(([name, partLabel]) => ({ name: partLabel, data: x.map((day) => { const d = renderRows.find((r) => r.name === name && r.day === day); return d ? roundMs(d.total_us / d.count) : 0; }) })),
        }),
        commandTable(warm, RENDER_PARTS.map(([n]) => n).filter((n) => renderRows.some((d) => d.name === n))),
      ),
    );
  }

  const opening = OPENING.map(([n]) => n).filter((n) => cold.some((d) => d.name === n) || warm.some((d) => d.name === n));
  if (opening.length) {
    const rows = [...cold, ...warm].filter((d) => opening.includes(d.name));
    parts.push(section('Opening', hint('Mostly deriving the key from the password, which is slow on purpose.'), p95Chart(rows, opening, 'By day'), commandTable(rows, opening)));
  }

  const shown = new Set([...FELT, ...RENDER_PARTS, ...OPENING].map(([n]) => n));
  const others = [...new Set(warm.map((d) => d.name))].filter((n) => !shown.has(n)).sort();
  if (others.length) parts.push(section('Other commands, last 30 days', commandTable(warm, others)));

  if (report.statements.length) {
    parts.push(
      section(
        'Slowest statements, last 30 days',
        hint('The SQL that took longest in all, after the vault had been open a while. Quoted text and numbers are kept as ?.'),
        table(
          ['Statement', 'Runs', 'Total', 'p95', 'Slowest'],
          report.statements.map((s) => {
            const shape = el('td', '', { className: 'perf-shape' });
            shape.append(el('code', s.shape));
            shape.title = s.shape;
            return [shape, s.count.toLocaleString(), ms(s.total_us), ms(s.p95_us), ms(s.max_us)];
          }),
          'perf-statements',
        ),
      ),
    );
  }
  if (!parts.length) parts.push(hint('Nothing here yet.'));
  return parts;
}

/** Draw the report. Overview times are warm: the vault had been open a while. */
export function drawReport(report) {
  const days = byDay(report.snapshots);
  const warm = report.daily.filter((d) => d.warm);
  const cold = report.daily.filter((d) => !d.warm);
  if (!days.length && !report.daily.length) {
    return [el('p', 'Nothing measured yet. Times are kept as you use this vault, and written once a minute.', { className: 'perf-empty' })];
  }
  const more = el('details', '', { className: 'perf-details' });
  more.open = recall(DETAILS_KEY, '') === 'open';
  more.append(el('summary', 'Details'), ...details(report, warm, cold));
  more.addEventListener('toggle', () => {
    remember(DETAILS_KEY, more.open ? 'open' : '');
    if (more.open) requestAnimationFrame(() => renderCharts(more)); // charts folded away had no size to be drawn at
  });
  const first = report.snapshots[0]?.at?.slice(0, 10);
  return [
    ...overview(report, days, warm),
    more,
    hint(`${first ? `Measured since ${first}. ` : ''}This app is a ${report.build} build, version ${report.version}. What is kept is ${bytes(report.store_bytes)}, outside the vault.`),
  ];
}

/** The page: its controls, and the report drawn under them once it is read. */
export function performancePage({ call }) {
  const page = el('div', '', { className: 'perf-page' });
  const body = el('div', '', { className: 'perf-body' });
  const build = el('select');
  for (const [v, text] of [['', 'This build'], ['release', 'Release builds'], ['debug', 'Debug builds'], ['all', 'All builds']]) build.append(el('option', text, { value: v }));
  build.value = recall(BUILD_KEY, '');
  const refresh = el('button', 'Refresh', { type: 'button' });
  const controls = el('div', '', { className: 'perf-controls' });
  const builds = el('label', '', { className: 'perf-control' });
  builds.append(el('span', 'Builds'), build);
  controls.append(builds, refresh);
  page.append(controls, body);

  let ticket = 0;
  const load = async () => {
    const mine = ++ticket;
    body.replaceChildren(hint('Measuring…'));
    try {
      const report = await call('performance_report', { build: build.value || null });
      if (mine !== ticket) return;
      body.replaceChildren(...drawReport(report));
      // charts in folded details have no size yet: they are drawn when unfolded
      requestAnimationFrame(() => {
        for (const part of body.children) if (body.isConnected && !(part.tagName === 'DETAILS' && !part.open)) renderCharts(part);
      });
    } catch (e) {
      if (mine === ticket) body.replaceChildren(el('p', String(e), { className: 'perf-empty' }));
    }
  };
  build.addEventListener('change', () => {
    remember(BUILD_KEY, build.value);
    void load();
  });
  refresh.addEventListener('click', () => void load());
  void load();
  return page;
}
