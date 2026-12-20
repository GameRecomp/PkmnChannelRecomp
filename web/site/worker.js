// SPDX-License-Identifier: MIT
// The work of the converter page, beside it so that it stays alive: the module (web/src) reads the
// player's file here, where it may wait for it. Each message is a task and gets one answer.
import init, { take, executable, translate, checksum, checksum_of, is_known, around } from './pkmnchannel_web.js';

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
  /* What goes around the player's file in the archive, and the translated code. */
  convert({ template, folder, machines }) {
    const codes = machines.map((machine, i) => {
      stage = i;
      return translate(program, machine);
    });
    stage = machines.length;
    const sum = checksum(file.size);
    const head = new Uint8Array(reader.readAsArrayBuffer(file.slice(0, 4)));
    const packed = head[0] === 0x01 && head[1] === 0xc0 && head[2] === 0x0b && head[3] === 0xb1;
    const names = [`${folder}/game.${packed ? 'gcz' : 'iso'}`, ...machines.map((m) => `${folder}/code-${m}.blob`)];
    const sizes = [file.size, ...codes.map((c) => c.length)];
    const sums = [sum, ...codes.map((c) => checksum_of(c))];
    const pieces = around(new Uint8Array(template), names, new Float64Array(sizes), new Uint32Array(sums));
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
    postMessage({ done: tasks[data.do](data) });
  } catch (e) {
    postMessage({ failed: typeof e === 'string' ? e : `${e?.message || e}` });
  }
};
