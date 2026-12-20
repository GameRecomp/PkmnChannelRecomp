// SPDX-License-Identifier: MIT
// The worker with the game: the program with the game's translated code as a second module in its memory and its table of
// functions. What is to be drawn goes to the worker with the canvas (window.js).
import init, {
  take, executable, translate, is_current, module_of, functions_of, rc_sound,
  game_start, game_turn, game_follow, game_told, game_hand, game_drawn, game_answer,
} from './pkmnchannel_web.js';
import { codeFor } from './kept.js';
import { say, openFolder, written, hostWith, failed, hide, nextPicture, worked, tellStats } from './host.js';

const VERSION = '@VERSION@';
let canvas = null; /* the port to the worker that has it */
hostWith({
  draw: (view) => {
    const orders = view.slice();
    canvas.postMessage({ orders }, [orders.buffer]);
  },
});

async function start({ module: program_module, port, file, language, speed, wish }) {
  const wasm = await init({ module_or_path: program_module });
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
  canvas = port;
  game_start(file.size, code, program, first, language, speed, wish);
  canvas.onmessage = ({ data }) => {
    try {
      hear(data);
    } catch (e) {
      failed(e);
    }
  };
  say({ plays: true });
  turn();
}

function hear({ drawn, wish, answer }) {
  if (drawn !== undefined) game_drawn(drawn);
  if (wish !== undefined) game_follow(wish);
  if (answer) game_answer(...answer);
}

/* Who is late goes on at once, but after the messages that wait: a timer would come later than that. */
const soon = new MessageChannel();
soon.port1.onmessage = () => turn();

function turn() {
  const began = performance.now();
  let state = 0;
  try {
    state = game_turn();
    const told = game_told();
    const hand = game_hand();
    if (told !== undefined || hand !== undefined) canvas.postMessage({ told, hand });
  } catch (e) {
    failed(e);
    return;
  }
  worked(began);
  if (state === 1) nextPicture(turn);
  else if (state === 2) soon.port2.postMessage(0);
  else written().then(() => say({ over: true }));
}

onmessage = ({ data }) => {
  if (data.port) {
    data.port.onmessage = (m) => {
      const samples = rc_sound(m.data);
      data.port.postMessage(samples, [samples.buffer]);
    };
  } else if ('hidden' in data) {
    hide(data.hidden);
  } else if (data.stats) {
    tellStats('game');
  } else if (data.start) {
    start(data.start).catch(failed);
  }
};
say({ log: `the game's worker, ${VERSION}` });
