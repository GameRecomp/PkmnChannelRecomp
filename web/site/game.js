// SPDX-License-Identifier: MIT
// The game's worker: the program (web/src, app) with the game's translated code as a second module in its
// memory and its table of functions. It draws on the canvas the page (player.js) has given it.
import init, {
  take, executable, translate, is_current, module_of, functions_of, play, rc_turn, rc_event, rc_sound,
} from './pkmnchannel_web.js';
import { codeFor, write } from './kept.js';

const VERSION = '@VERSION@';
const say = (message) => postMessage(message);

/* ---- what the program keeps: the memory card, the settings. Read once, written behind its back. ---- */
const kept = new Map();
let folder = null;
let writing = Promise.resolve();

async function openFolder() {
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

function writeFile(name, data) {
  writing = writing.then(() => write(folder, name, [data])).catch((e) => say({ log: `${name} is not kept: ${e}` }));
  return writing;
}

/* ---- what the program wants of the page ---- */
let canvas = null;
globalThis.rcHost = {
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
    writeFile(name, copy);
    return true;
  },
  canvas: () => canvas,
};

/* ---- the game ---- */
async function start({ file, language, speed }) {
  const wasm = await init({ module_or_path: new URL('pkmnchannel_web_bg.wasm', import.meta.url) });
  await openFolder();
  const reader = new FileReaderSync();
  let told = 0;
  take(
    (at, size) => new Uint8Array(reader.readAsArrayBuffer(file.slice(at, at + size))),
    (done, all) => {
      if (done < all && performance.now() - told < 50) return;
      told = performance.now();
      say({ part: done / all });
    },
  );
  const program = executable(file.size);
  let anew = false;
  const code = await codeFor('wasm32', program, {
    is_current,
    translate: (...what) => {
      anew = true;
      return translate(...what);
    },
  });
  say({ log: anew ? 'the code was translated' : 'the code was there' });
  const module = module_of(code, program);
  say({ starts: true });
  const memory = wasm.memory;
  const table = wasm.__indirect_function_table;
  const first = table.length;
  table.grow(functions_of(code, program));
  await WebAssembly.instantiate(module, { program: { memory, table, base: first } });
  play(file.size, code, program, first, language, speed);
  plays = true;
  for (const data of early.splice(0)) onmessage({ data });
  say({ plays: true });
  turn();
}

/* A browser draws nothing for a page nobody sees: the game goes on by the clock then. */
let hidden = false;
const next = () => {
  if (hidden || !globalThis.requestAnimationFrame) setTimeout(turn, 8);
  else requestAnimationFrame(turn);
};
let stats = { turns: 0, worked: 0 };
function turn() {
  const began = performance.now();
  let goes = false;
  try {
    goes = rc_turn();
  } catch (e) {
    say({ failed: `${e?.message || e}` });
    return;
  }
  stats.turns += 1;
  stats.worked += performance.now() - began;
  if (goes) next();
  else writing.then(() => say({ over: true }));
}

/* What comes before the program is there waits for it. */
let plays = false;
const early = [];
onmessage = ({ data }) => {
  if (!plays && !data.start && !('hidden' in data)) {
    early.push(data);
  } else if (data.event) {
    const [kind, a = 0, b = 0, c = 0, d = 0] = data.event;
    rc_event(kind, a, b, c, d);
  } else if (data.port) {
    data.port.onmessage = (m) => {
      const samples = rc_sound(m.data);
      data.port.postMessage(samples, [samples.buffer]);
    };
  } else if ('hidden' in data) {
    hidden = data.hidden;
  } else if (data.stats) {
    say({ stats });
    stats = { turns: 0, worked: 0 };
  } else if (data.start) {
    canvas = data.start.canvas;
    start(data.start).catch((e) => say({ failed: `${e?.message || e}` }));
  }
};
say({ log: `the game's worker, ${VERSION}` });
