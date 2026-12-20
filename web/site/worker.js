// SPDX-License-Identifier: MIT
// The work of the converter page, beside it so that it stays alive: the module (web/src) reads the
// player's file here, where it may wait for it. Each message is a task and gets one answer.
import init, {
  take, executable, translate, is_current, checksum, checksum_of, is_known, around, around_app, around_appimage, around_nro, filled,
} from './pkmnchannel_web.js';
import { codeFor } from './kept.js';

const ready = init({ module_or_path: new URL('pkmnchannel_web_bg.wasm', import.meta.url) });
const reader = new FileReaderSync();
let file = null;
let program = null;

const tasks = {
  /* Is it the game? */
  look(task) {
    file = task.file;
    program = null;
    program = executable(file.size);
    return {};
  },
  /* What goes around the player's file in the archive, and the translated code. `how`: the code as files beside the image
     (`files`), the same in an app that is signed (`app`) or in an AppImage (`appimage`), the code within the program
     (`room`), or the image too (`nro`). */
  async convert({ template, folder, machines, how }) {
    const codes = [];
    for (const [i, machine] of machines.entries()) {
      stage = i;
      codes.push(await codeFor(machine, program, { is_current, translate }));
    }
    stage = machines.length;
    const sum = checksum(file.size);
    const head = new Uint8Array(reader.readAsArrayBuffer(file.slice(0, 4)));
    const packed = head[0] === 0x01 && head[1] === 0xc0 && head[2] === 0x0b && head[3] === 0xb1;
    let archive = new Uint8Array(template);
    if (how === 'room') archive = filled(archive, codes.pop());
    const names = [`${folder}/game.${packed ? 'gcz' : 'iso'}`, ...codes.map((_, i) => `${folder}/code-${machines[i]}.blob`)];
    const sizes = new Float64Array([file.size, ...codes.map((c) => c.length)]);
    const sums = new Uint32Array([sum, ...codes.map((c) => checksum_of(c))]);
    stage += 1;
    if (how === 'nro') {
      const bare = names[0].slice(folder.length + 1);
      return { pieces: around_nro(archive, bare, file.size, codes[0]), codes: [], known: packed ? null : is_known(sum) };
    }
    if (how === 'appimage') {
      const bare = names.map((n) => n.slice(folder.length + 1));
      return { pieces: around_appimage(archive, bare, file.size, codes), codes: [], known: packed ? null : is_known(sum) };
    }
    const pieces = how === 'app' ? around_app(archive, names, sizes, sums, codes) : around(archive, names, sizes, sums);
    /* (A packed image has another checksum than the disc: nothing is known of it then.) */
    return { pieces, codes, known: packed ? null : is_known(sum) };
  },
};

let stage = 0;
let told = 0;
onmessage = async ({ data }) => {
  try {
    await ready;
    take(
      (at, size) => new Uint8Array(reader.readAsArrayBuffer(file.slice(at, at + size))),
      (done, all) => {
        if (done < all && performance.now() - told < 50) return;
        told = performance.now();
        postMessage({ stage, part: done / all });
      },
    );
    postMessage({ done: await tasks[data.do](data) });
  } catch (e) {
    postMessage({ failed: typeof e === 'string' ? e : `${e?.message || e}` });
  }
};
