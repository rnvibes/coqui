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
        openCreateEventModal(dayStr, cal, noteId, ctx);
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

async function openCreateEventModal(dayStr, cal, noteId, ctx) {
  const { call, setMessage, dialogEl, refreshSidebar } = ctx;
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
  const heading = el('h3', `New Event — ${dayStr}`);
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
  const fieldsHost = el('div', '', { className: 'cal-create-fields' });

  const paintModalFields = () => {
    fieldsHost.replaceChildren();
    fields.forEach((f, idx) => {
      const row = el('div', '', { className: 'cal-create-field-row' });
      const nameLbl = el('span', `${f.name}:`, { className: 'cal-create-field-name' });
      const valIn = el('input', '', { type: 'text', value: f.text, autocomplete: 'off' });
      valIn.addEventListener('input', () => {
        f.text = valIn.value;
      });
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
    const addBtn = el('button', '+ ADD', { type: 'button' });
    const doAdd = () => {
      const n = newName.value.trim();
      if (!n) return;
      const existing = fields.find((x) => x.name === n);
      if (existing) existing.text = newVal.value;
      else fields.push({ name: n, text: newVal.value });
      paintModalFields();
    };
    addBtn.addEventListener('click', doAdd);
    newVal.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        doAdd();
      }
    });
    addRow.append(newName, newVal, addBtn);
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
      const mode = cal.getAttribute('data-cal-mode') || 'month';
      const date = cal.getAttribute('data-cal-date') || dayStr;
      void paginateCalendar(cal, noteId, mode, date, ctx);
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
