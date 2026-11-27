// What a drawn page's tabs and spoilers do when clicked, or chosen with Enter or Space. Each is wired once.

export function wireUiWidgets(root) {
  for (const tabs of root.querySelectorAll('.ui-tabs')) {
    if (tabs.dataset.wired) continue;
    tabs.dataset.wired = '1';
    const activate = (btn) => {
      const idx = btn.getAttribute('data-tab-index');
      if (idx === null) return;
      const bar = btn.parentElement;
      if (bar) {
        for (const b of bar.querySelectorAll('.ui-tab-btn')) {
          const on = b === btn;
          b.classList.toggle('active', on);
          b.setAttribute('aria-selected', on ? 'true' : 'false');
        }
      }
      for (const p of tabs.children) {
        if (p.classList?.contains('ui-tab-panel')) {
          p.hidden = p.getAttribute('data-tab-panel') !== idx;
        }
      }
    };
    tabs.addEventListener('click', (e) => {
      const btn = e.target.closest?.('.ui-tab-btn');
      if (btn && tabs.contains(btn)) activate(btn);
    });
    tabs.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter' && e.key !== ' ') return;
      const btn = e.target.closest?.('.ui-tab-btn');
      if (btn && tabs.contains(btn)) {
        e.preventDefault();
        activate(btn);
      }
    });
  }
  for (const sp of root.querySelectorAll('.ui-spoiler')) {
    if (sp.dataset.wired) continue;
    sp.dataset.wired = '1';
    sp.addEventListener('click', () => sp.classList.toggle('revealed'));
    sp.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' || e.key === ' ') {
        e.preventDefault();
        sp.classList.toggle('revealed');
      }
    });
  }
}

