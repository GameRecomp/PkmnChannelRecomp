// SPDX-License-Identifier: MIT
// What this browser keeps of the game between two visits, in the page's own storage: the player's disc image (keep.js
// copies it there), and the code translated from it, for each machine. The memory card and the settings are in another
// folder (game.js): they stay when this one is removed.
const FOLDER = 'pkmnchannel-disc';
const NOTE = 'disc.json';

async function open(create = false) {
  const root = await navigator.storage.getDirectory();
  return root.getDirectoryHandle(FOLDER, { create });
}

async function read(folder, name) {
  return (await folder.getFileHandle(name)).getFile();
}

/* A worker's: a page may not write so. */
export async function write(folder, name, parts) {
  const access = await (await folder.getFileHandle(name, { create: true })).createSyncAccessHandle();
  try {
    access.truncate(0);
    let at = 0;
    for await (const part of parts) {
      const n = access.write(part, { at });
      if (n !== part.length) throw new Error('there is no room for it');
      at += n;
    }
    access.flush();
  } finally {
    access.close();
  }
}

/* ---- the image: the file itself under a name of its own, and then a note that says it is whole ---- */
async function noted(folder) {
  const note = JSON.parse(await (await read(folder, NOTE)).text());
  const disc = await read(folder, note.file);
  return disc.size === note.size ? { note, disc } : null;
}

/* Copies that were not finished, or were replaced. */
async function tidy(folder, but) {
  for await (const name of folder.keys()) {
    if (name.startsWith('disc-') && name !== but) await folder.removeEntry(name).catch(() => {});
  }
}

/* The image from an earlier visit, as a file of the player's; null: there is none. */
export async function keptDisc() {
  try {
    const folder = await open();
    const found = await noted(folder).catch(() => null);
    await tidy(folder, found?.note.file);
    const { note, disc } = found;
    return new File([disc], note.name, { lastModified: note.changed });
  } catch {
    return null;
  }
}

const same = (note, file) => note.name === file.name && note.size === file.size && note.changed === file.lastModified;

/* Copy an image there, instead of the one before. */
export async function keepDisc(file, tell) {
  const folder = await open(true);
  const before = await noted(folder).catch(() => null);
  if (before && same(before.note, file)) return;
  /* (Not over the old one: somebody may be reading that. What is no longer noted goes, as far as it is not in use.) */
  await tidy(folder, before?.note.file);
  const room = await navigator.storage.estimate?.().catch(() => null);
  if (room && room.quota - room.usage < file.size) throw new Error('there is no room for it');
  const name = `disc-${Date.now()}`;
  async function* parts() {
    const PART = 8 << 20;
    for (let at = 0; at < file.size; at += PART) {
      yield new Uint8Array(await file.slice(at, at + PART).arrayBuffer());
      tell(Math.min(1, (at + PART) / file.size));
    }
  }
  try {
    await write(folder, name, parts());
    const note = { file: name, name: file.name, size: file.size, changed: file.lastModified };
    await write(folder, NOTE, [new TextEncoder().encode(JSON.stringify(note))]);
  } catch (e) {
    await folder.removeEntry(name).catch(() => {});
    throw e;
  }
  if (before) await folder.removeEntry(before.note.file).catch(() => {});
}

/* The image and the code go. */
export async function forget() {
  const root = await navigator.storage.getDirectory();
  await root.removeEntry(FOLDER, { recursive: true });
}

/* ---- the code: it says itself whether it is still the right one (`is_current` in web/src/lib.rs) ---- */
const codeOf = (machine) => `code-${machine}.blob`;

export async function codeFor(machine, program, { is_current, translate }) {
  const folder = await open(true).catch(() => null);
  if (folder) {
    try {
      const code = new Uint8Array(await (await read(folder, codeOf(machine))).arrayBuffer());
      if (is_current(code, program, machine)) return code;
    } catch { /* There is none yet. */ }
  }
  const code = translate(program, machine);
  if (folder) await write(folder, codeOf(machine), [code]).catch((e) => console.log(`the code is not kept: ${e}`));
  return code;
}
