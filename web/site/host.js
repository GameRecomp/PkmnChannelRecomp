// SPDX-License-Identifier: MIT
// What the program (web/src, app) wants of the page, in both of its workers: window.js has the canvas, game.js the game.
import { write } from './kept.js';

export const say = (message) => postMessage(message);

/* What it keeps: the memory card, the settings. Read once, written behind its back. */
const kept = new Map();
let folder = null;
let writing = Promise.resolve();

export async function openFolder() {
  try {
    folder = await (await navigator.storage.getDirectory()).getDirectoryHandle('pkmnchannel', { create: true });
    /* (The code was here once.) */
    await folder.removeEntry('code-wasm32.blob').catch(() => {});
    for await (const [name, handle] of folder.entries()) {
      if (handle.kind === 'file') kept.set(name, new Uint8Array(await (await handle.getFile()).arrayBuffer()));
    }
  } catch (e) {
    folder = null;
    say({ log: `nothing is kept: ${e}` });
  }
}

/* Once all is written. */
export const written = () => writing;

const host = {
  title: (title) => say({ title }),
  fullscreen: (fullscreen) => say({ fullscreen }),
  pointer: (pointer) => say({ pointer }),
  shape: (rgba, width, height, x, y) => {
    say({ shape: width ? { rgba: new Uint8ClampedArray(rgba), width, height, x, y } : null });
  },
  rumble: (rumble) => say({ rumble }),
  sound: (sound) => say({ sound }),
  say: (log) => say({ log }),
  languages: () => navigator.languages.join(','),
  load: (name) => kept.get(name),
  keep: (name, data) => {
    if (!folder) return false;
    const copy = data.slice();
    kept.set(name, copy);
    writing = writing.then(() => write(folder, name, [copy])).catch((e) => say({ log: `${name} is not kept: ${e}` }));
    return true;
  },
};

/* `more`: what only this worker has. */
export function hostWith(more) {
  globalThis.rcHost = { ...host, ...more };
}

/* What a worker does goes wrong for good. */
export const failed = (e) => say({ failed: `${e?.message || e}` });

/* Calls `turn` with each of the display's pictures. A browser has none for a page nobody sees: there it goes on by the clock. */
let hidden = false;
export const hide = (on) => { hidden = on; };
export function nextPicture(turn) {
  if (hidden || !globalThis.requestAnimationFrame) setTimeout(turn, 8);
  else requestAnimationFrame(turn);
}

/* How many turns there were and how long they took (for trials). */
let stats = { turns: 0, worked: 0 };
export function worked(since) {
  stats.turns += 1;
  stats.worked += performance.now() - since;
}
export function tellStats(of) {
  say({ stats: { ...stats, of } });
  stats = { turns: 0, worked: 0 };
}
