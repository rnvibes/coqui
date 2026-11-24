// The native file dialogs, answered without asking.
export async function save() {
  return '/tmp/mock.vault.db';
}

export async function open() {
  return window.__mock?.pick ?? null;
}
