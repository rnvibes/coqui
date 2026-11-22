import { el } from './dom.js';
import { tagsEditor } from './tags.js';
import { EditorView, basicSetup } from 'codemirror';
import { languageFor } from './lang/language.js';

const calendarState = new Map();

export function getCalendarState(noteId) {
  return noteId ? calendarState.get(noteId) || null : null;
}

export function setCalendarState(noteId, state) {
  if (!noteId) return;
  if (!state) calendarState.delete(noteId);
  else calendarState.set(noteId, { mode: state.mode, date: state.date });
}

export function clearCalendarState() {
  calendarState.clear();
}

/**
 * Wire interactive pagination (Prev / Today / Next, Month / Week / Day mode switcher,
 * and day drill-down) on `.ui-calendar` elements inside `root` without mutating note source.
 */
export function wireCalendars(root, { getNote, call, decorate, setMessage, dialogEl, refreshSidebar }) {
  for (const cal of root.querySelectorAll('.ui-calendar')) {
    bindCalendarElement(cal, { getNote, call, decorate, setMessage, dialogEl, refreshSidebar });
  }
}

function bindCalendarElement(cal, ctx) {
  if (cal.dataset.wired) return;
  cal.dataset.wired = '1';

  const { getNote, call, decorate, setMessage } = ctx;
  const noteId = cal.getAttribute('data-cal-note') || '';
  const currentNote = getNote ? getNote() : null;
  const savedState = getCalendarState(noteId);

  // If the user already paginated this calendar note, restore that window after a full repaint
  if (
    savedState &&
    (savedState.mode !== cal.getAttribute('data-cal-mode') ||
      savedState.date !== cal.getAttribute('data-cal-date'))
  ) {
    void paginateCalendar(cal, noteId, savedState.mode, savedState.date, ctx);
    return;
  }

  // If this is an unsaved calendar note in memory with fields not yet in the DB, render with its live fields
  if (
    currentNote &&
    !currentNote.everSaved &&
    currentNote.id === noteId &&
    currentNote.content_type === 'vnd.note-calendar' &&
    currentNote.fields?.length > 0 &&
    !cal.dataset.hydratedFields
  ) {
    cal.dataset.hydratedFields = '1';
    const mode = cal.getAttribute('data-cal-mode') || 'month';
    const date = cal.getAttribute('data-cal-date') || '';
    void paginateCalendar(cal, noteId, mode, date, ctx, true);
    return;
  }

  const handleAction = (target) => {
    const navBtn = target.closest?.('[data-cal-nav]');
    if (navBtn && cal.contains(navBtn)) {
      const targetDate = navBtn.getAttribute('data-cal-target');
      const mode = cal.getAttribute('data-cal-mode') || 'month';
      if (targetDate) {
        setCalendarState(noteId, { mode, date: targetDate });
        void paginateCalendar(cal, noteId, mode, targetDate, ctx);
      }
      return true;
    }

    const modeBtn = target.closest?.('[data-cal-mode-set]');
    if (modeBtn && cal.contains(modeBtn)) {
      const newMode = modeBtn.getAttribute('data-cal-mode-set');
      const date = cal.getAttribute('data-cal-date') || '';
      if (newMode) {
        setCalendarState(noteId, { mode: newMode, date });
        void paginateCalendar(cal, noteId, newMode, date, ctx);
      }
      return true;
    }

    const drillBtn = target.closest?.('[data-cal-drill]');
    if (drillBtn && cal.contains(drillBtn)) {
      const drillDate = drillBtn.getAttribute('data-cal-drill');
      if (drillDate) {
        setCalendarState(noteId, { mode: 'day', date: drillDate });
        void paginateCalendar(cal, noteId, 'day', drillDate, ctx);
      }
      return true;
    }

    const dayCell = target.closest?.('[data-cal-day]');
    if (
      dayCell &&
      cal.contains(dayCell) &&
      !target.closest?.('.ui-cal-event, a, input, button, [role="button"]')
    ) {
      const dayStr = dayCell.getAttribute('data-cal-day');
      if (dayStr) {
        openCreateEventModal(dayStr, {
          ...ctx,
          // the calendar is drawn again, at the window it is in now, with the new event in it
          onCreated: () => paginateCalendar(cal, noteId, cal.getAttribute('data-cal-mode') || 'month', cal.getAttribute('data-cal-date') || dayStr, ctx),
        });
        return true;
      }
    }

    return false;
  };

  cal.addEventListener('click', (e) => {
    if (handleAction(e.target)) {
      e.preventDefault();
    }
  });

  cal.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    if (handleAction(e.target)) {
      e.preventDefault();
    }
  });
}

async function paginateCalendar(cal, noteId, mode, date, ctx, keepHydratedFlag = false) {
  const { getNote, call, decorate, setMessage } = ctx;
  const currentNote = getNote ? getNote() : null;
  const fields =
    currentNote && currentNote.id === noteId && Array.isArray(currentNote.fields)
      ? currentNote.fields.map(({ name, text }) => ({ name, text }))
      : null;
  try {
    const html = await call('render_calendar', {
      noteId: noteId || null,
      mode: mode || null,
      date: date || null,
      fields,
    });
    const wrapper = el('div');
    wrapper.innerHTML = html;
    const nextCal = wrapper.querySelector('.ui-calendar');
    if (!nextCal) return;
    if (keepHydratedFlag) nextCal.dataset.hydratedFields = '1';
    cal.replaceWith(nextCal);
    if (decorate) decorate(nextCal);
    bindCalendarElement(nextCal, ctx);
  } catch (e) {
    if (setMessage) setMessage(String(e));
  }
}

const DATE = /^\d{4}-\d\d-\d\d$/;
const DATE_TIME = /^\d{4}-\d\d-\d\dT\d\d:\d\d$/;
/** The fields that are times whatever they hold; any other is one when it holds a date, or when it was added as one. */
const TIME_NAMES = new Set(['scheduled', 'due', 'until', 'ends']);

const two = (n) => String(n).padStart(2, '0');
/** A Date as the reading the controls and the notes use: `2026-03-16T14:00`. */
const reading = (d) => `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}T${two(d.getHours())}:${two(d.getMinutes())}`;

/**
 * The control for a field that is a time: a date with the hour and minute, and a box to make it a date alone, which is the
 * whole day. It keeps `f.text` as the reading `2026-03-16T14:00` or `2026-03-16`, and `f.input` as its input. Every field
 * that is a time has one, whatever it is called; a field that is not, or that holds text that is not a date, gets null and
 * stays text. `onChange(before, after)` hears each change of the text; `emptyIsAllDay` says what an empty one is.
 */
function whenInput(f, onChange, emptyIsAllDay) {
  const isTime = f.kind === 'when' || TIME_NAMES.has(f.name) || DATE.test(f.text) || DATE_TIME.test(f.text);
  if (!isTime || (f.text && !DATE.test(f.text) && !DATE_TIME.test(f.text))) return null;
  // one with nothing in it is the kind of the day it is made on: a date on a day, a date and time on an hour
  let allDay = f.text ? DATE.test(f.text) : emptyIsAllDay;
  const input = el('input', '', { type: allDay ? 'date' : 'datetime-local', value: f.text, autocomplete: 'off' });
  f.input = input;
  input.addEventListener('input', () => {
    const before = f.text;
    f.text = input.value;
    onChange?.(before, f.text);
  });
  const wrap = el('span', '', { className: 'cal-create-when' });
  const box = el('input', '', { type: 'checkbox', checked: allDay });
  box.addEventListener('change', () => {
    allDay = box.checked;
    // the day stays; the hour a day gets is the morning, and the hour is dropped from an all-day one
    f.text = allDay ? f.text.slice(0, 10) : f.text ? `${f.text.slice(0, 10)}T09:00` : '';
    input.type = allDay ? 'date' : 'datetime-local';
    input.value = f.text;
  });
  const label = el('label', ' all day', { className: 'cal-create-allday' });
  label.prepend(box);
  wrap.append(input, label);
  return wrap;
}

/**
 * The form that makes an event on `dayStr`: a date (`2026-03-16`) or a date and the hour it begins (`2026-03-16T14:00`).
 * `onCreated` is told when the note is saved, to draw the calendar again.
 */
export async function openCreateEventModal(dayStr, { call, setMessage, dialogEl, refreshSidebar, onCreated }) {
  if (!dialogEl || dialogEl.open) return;
  // what a new event starts as is the note @:/template/event; without it (or if it cannot be read) the built-in start
  let prefab = null;
  try {
    prefab = await call('fill_template', { template: '@:/template/event', vars: { date: dayStr } });
  } catch {
    prefab = null;
  }
  if (dialogEl.open) return;

  const form = el('form', '', { method: 'dialog', className: 'cal-create-form' });
  const heading = el('h3', `New Event — ${dayStr.replace('T', ' ')}`);
  const errEl = el('p', '', { role: 'alert', className: 'cal-create-error' });

  const titleIn = el('input', '', { type: 'text', placeholder: 'Event title (e.g. DR APPOINTMENT)', autocomplete: 'off', required: true });
  const titleRow = el('label', 'Title: ', { className: 'cal-create-row' });
  titleRow.append(titleIn);

  const tags = prefab ? [...(prefab.tags || [])] : [];
  const tagsCtrl = tagsEditor(() => tags, () => {});
  tagsCtrl.paint();

  const editorHost = el('div', '', { className: 'cal-create-editor' });
  const cmView = new EditorView({
    doc: prefab?.content ?? '',
    extensions: [basicSetup, languageFor('text/vnd.coqui'), EditorView.lineWrapping],
    parent: editorHost,
  });
  dialogEl.addEventListener('close', () => cmView.destroy(), { once: true });

  const fields = prefab?.fields?.length
    ? prefab.fields.map((f) => ({ name: f.name, text: f.text }))
    : [
        { name: 'scheduled', text: dayStr },
        { name: 'every', text: '' },
        { name: 'until', text: '' },
      ];
  // when it ends is the one thing an event needs that the template does not ask for. Pressed on an hour, it is an hour long to
  // begin with; on a day, it has no end and is the whole day
  if (!fields.some((f) => f.name === 'ends')) {
    const at = fields.findIndex((f) => f.name === 'scheduled');
    fields.splice(at + 1, 0, { name: 'ends', text: DATE_TIME.test(dayStr) ? reading(new Date(new Date(dayStr).getTime() + 3600000)) : '' });
  }
  // moving when it begins moves when it ends with it, so the length it has is kept
  const followStart = (before, after) => {
    const ends = fields.find((x) => x.name === 'ends');
    if (!ends?.input || ![before, after, ends.text].every((t) => DATE_TIME.test(t))) return;
    ends.text = reading(new Date(new Date(ends.text).getTime() + (new Date(after) - new Date(before))));
    ends.input.value = ends.text;
  };
  const fieldsHost = el('div', '', { className: 'cal-create-fields' });

  const paintModalFields = () => {
    fieldsHost.replaceChildren();
    fields.forEach((f, idx) => {
      const row = el('div', '', { className: 'cal-create-field-row' });
      const nameLbl = el('span', `${f.name}:`, { className: 'cal-create-field-name' });
      const valIn = whenInput(f, f.name === 'scheduled' ? followStart : undefined, !DATE_TIME.test(dayStr)) ?? el('input', '', { type: 'text', value: f.text, autocomplete: 'off', plain: true });
      // a time control keeps its own field; a text one is read as it is typed
      if (valIn.plain) {
        valIn.addEventListener('input', () => {
          f.text = valIn.value;
        });
      }
      const rmBtn = el('button', '×', { type: 'button', title: `Remove ${f.name}` });
      rmBtn.addEventListener('click', () => {
        fields.splice(idx, 1);
        paintModalFields();
      });
      row.append(nameLbl, valIn, rmBtn);
      fieldsHost.append(row);
    });

    const addRow = el('div', '', { className: 'cal-create-field-add' });
    const newName = el('input', '', { type: 'text', placeholder: 'field (e.g. provider)', autocomplete: 'off' });
    const newVal = el('input', '', { type: 'text', placeholder: 'value', autocomplete: 'off' });
    const newKind = el('select', '', { title: 'What kind of value it is' });
    newKind.append(el('option', 'text', { value: 'text' }), el('option', 'date & time', { value: 'when' }));
    newKind.addEventListener('change', () => {
      newVal.type = newKind.value === 'when' ? 'datetime-local' : 'text';
      newVal.value = '';
    });
    const addBtn = el('button', '+ ADD', { type: 'button' });
    const doAdd = () => {
      const n = newName.value.trim();
      if (!n) return;
      const existing = fields.find((x) => x.name === n);
      if (existing) existing.text = newVal.value;
      else fields.push({ name: n, text: newVal.value, kind: newKind.value });
      paintModalFields();
    };
    addBtn.addEventListener('click', doAdd);
    newVal.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        doAdd();
      }
    });
    addRow.append(newName, newKind, newVal, addBtn);
    fieldsHost.append(addRow);
  };
  paintModalFields();

  const actions = el('div', '', { className: 'cal-create-actions' });
  const saveBtn = el('button', 'Create Event', { type: 'submit' });
  const cancelBtn = el('button', 'Cancel', { type: 'button' });
  cancelBtn.addEventListener('click', () => dialogEl.close());
  actions.append(saveBtn, ' ', cancelBtn);

  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const title = titleIn.value.trim();
    if (!title) {
      errEl.textContent = 'Enter a title for the event.';
      return;
    }
    const nonEmptyFields = fields
      .map((f) => ({ name: f.name.trim(), text: f.text.trim() }))
      .filter((f) => f.name && f.text);
    const start = nonEmptyFields.find((f) => f.name === 'scheduled')?.text;
    const end = nonEmptyFields.find((f) => f.name === 'ends')?.text;
    if (start && end && (end < start || (end === start && start.includes('T')))) {
      errEl.textContent = 'It ends before it begins.';
      return;
    }
    const hasTimeField = nonEmptyFields.some((f) => f.name === 'scheduled' || f.name === 'due');
    if (!hasTimeField) {
      errEl.textContent = 'At least one date/time field (scheduled or due) is required.';
      return;
    }
    try {
      await call('save_note', {
        note: {
          id: crypto.randomUUID(),
          title,
          content: cmView.state.doc.toString(),
          content_type: 'text/vnd.coqui',
          tags,
          fields: nonEmptyFields,
        },
      });
      dialogEl.close();
      if (setMessage) setMessage('');
      if (onCreated) void onCreated();
      if (refreshSidebar) void refreshSidebar();
    } catch (ex) {
      errEl.textContent = String(ex);
    }
  });

  form.append(heading, titleRow, tagsCtrl.el, editorHost, fieldsHost, errEl, actions);
  dialogEl.replaceChildren(form);
  dialogEl.showModal();
  titleIn.focus();
}
