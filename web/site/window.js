// SPDX-License-Identifier: MIT
// The worker with the canvas: the program's window. It draws what the game's worker (game.js) orders, and tells that what
// the player does and wants. So the menu and the pointer go on however long the game needs for something.
import init, {
  window_show, window_wish, window_hear, window_hand, window_follow, window_answers, rc_turn, rc_event,
} from './pkmnchannel_web.js';
import { say, openFolder, written, hostWith, failed, hide, nextPicture, worked, tellStats } from './host.js';

let canvas = null;
hostWith({ canvas: () => canvas, sound: () => {} });

let game = null; /* the port to its worker */
let shows = false;
const early = [];

async function start({ module, port, language }) {
  await init({ module_or_path: module });
  await openFolder();
  const number = window_show(language);
  game = port;
  game.onmessage = ({ data }) => {
    try {
      hear(data);
    } catch (e) {
      failed(e);
    }
  };
  shows = true;
  for (const event of early.splice(0)) rc_event(...event);
  say({ shows: { language: number, wish: window_wish() } });
  nextPicture(turn);
}

function hear({ orders, told, hand }) {
  if (orders) game.postMessage({ drawn: window_follow(orders) });
  if (told !== undefined) window_hear(told);
  if (hand !== undefined) window_hand(hand);
}

function turn() {
  const began = performance.now();
  let goes = false;
  try {
    goes = rc_turn();
    const wish = window_wish();
    if (wish !== undefined) game.postMessage({ wish });
    for (const [question, pixels] of window_answers()) {
      game.postMessage({ answer: [question, pixels] }, [pixels.buffer]);
    }
  } catch (e) {
    failed(e);
    return;
  }
  worked(began);
  if (goes) nextPicture(turn);
  else written().then(() => say({ closed: true }));
}

onmessage = ({ data }) => {
  if (data.event) {
    const [kind, a = 0, b = 0, c = 0, d = 0] = data.event;
    if (shows) rc_event(kind, a, b, c, d);
    else early.push([kind, a, b, c, d]);
  } else if ('hidden' in data) {
    hide(data.hidden);
  } else if (data.stats) {
    tellStats('window');
  } else if (data.start) {
    canvas = data.start.canvas;
    start(data.start).catch(failed);
  }
};
