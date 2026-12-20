// SPDX-License-Identifier: MIT
// The game in the page: the canvas over everything, and two workers: window.js draws on it and gets what the player does,
// game.js is the game. Between them and the page are the player's keys, mouse, fingers and gamepad, the sound, and what the program asks for.
import { KEYS, modifiers } from './keys.js';
import { text } from './i18n.js';

const $ = (id) => document.getElementById(id);
/* Pixels of the canvas for one of the page's units. */
const dense = () => window.devicePixelRatio || 1;
/* What the workers said (for trials). */
window.logged = [];

export function playHere(file, { language, speed }, over) {
  const front = new Worker(new URL('./window.js', import.meta.url), { type: 'module' });
  const game = new Worker(new URL('./game.js', import.meta.url), { type: 'module' });
  const workers = [front, game];
  const canvas = document.createElement('canvas');
  const stage = $('stage');
  stage.replaceChildren(canvas);
  stage.hidden = false;
  document.body.classList.add('plays');
  const gone = new AbortController();
  const on = (what, name, then, more = {}) => what.addEventListener(name, then, { signal: gone.signal, ...more });
  const send = (...event) => front.postMessage({ event });
  const note = (message, bad = false) => {
    $('note').textContent = message;
    $('note').classList.toggle('bad', bad);
    $('note').hidden = !message;
  };

  /* ---- the sound ---- */
  let audio = null;
  const wake = () => { if (audio && audio.state !== 'running') audio.resume().catch(() => {}); };
  async function sound(rate) {
    await audio?.close();
    audio = null;
    if (!rate) return;
    const made = new AudioContext({ sampleRate: rate });
    audio = made;
    await made.audioWorklet.addModule(new URL('./sound.js', import.meta.url));
    const node = new AudioWorkletNode(made, 'game-sound', { outputChannelCount: [2], numberOfInputs: 0 });
    node.connect(made.destination);
    const { port1, port2 } = new MessageChannel();
    node.port.postMessage(port1, [port1]);
    game.postMessage({ port: port2 }, [port2]);
    /* (A browser lets sound begin only after the player did something.) */
    wake();
  }

  /* ---- what the program asks for; a browser wants the player to touch something for some of it ---- */
  let later = null;
  const pointer = { shown: true, shape: 'default' };
  const point = () => { canvas.style.cursor = pointer.shown ? pointer.shape : 'none'; };
  const picture = ({ rgba, width, height, x, y }) => {
    const c = document.createElement('canvas');
    [c.width, c.height] = [width, height];
    c.getContext('2d').putImageData(new ImageData(rgba, width, height), 0, 0);
    return `url(${c.toDataURL()}) ${x} ${y}, default`;
  };
  const fullscreen = (wanted) => {
    later = null;
    const is = !!document.fullscreenElement;
    if (wanted && !is) document.documentElement.requestFullscreen?.().catch(() => { later = () => fullscreen(true); });
    if (!wanted && is) document.exitFullscreen?.();
  };
  let pads = [];
  const asks = {
    log: (line) => { console.log(line); window.logged.push(line); },
    title: () => {},
    fullscreen,
    pointer: (shown) => { pointer.shown = shown; point(); },
    shape: (s) => { pointer.shape = s ? picture(s) : 'default'; point(); },
    rumble: (rumble) => {
      for (const p of pads) {
        const strong = { duration: 400, strongMagnitude: 0.75, weakMagnitude: 0.75 };
        if (rumble) p.vibrationActuator?.playEffect?.('dual-rumble', strong).catch(() => {});
        else p.vibrationActuator?.reset?.().catch(() => {});
      }
    },
    sound: (rate) => sound(rate).catch((e) => asks.log(`no sound: ${e}`)),
    part: (part) => note(`${text('translating')} ${Math.floor(part * 100)} %`),
    starts: () => note(text('starting')),
    plays: () => { note(''); window.plays = true; size(); },
    stats: (s) => { window.stats = { ...window.stats, [s.of]: s }; },
    /* (The window is there: the game may begin.) */
    shows: (what) => begin(what),
    failed: (message) => { window.logged.push(`failed: ${message}`); end(message); },
    /* (The game ends when the window has told it so, and all is written then.) */
    closed: () => {},
    over: () => end(),
  };
  for (const worker of workers) {
    worker.onmessage = ({ data }) => Object.entries(data).forEach(([name, what]) => asks[name]?.(what));
    worker.onerror = (e) => asks.failed(e.message || text('no_worker'));
  }
  window.askStats = () => workers.forEach((w) => w.postMessage({ stats: true }));

  function end(message) {
    if (gone.signal.aborted) return;
    workers.forEach((w) => w.terminate());
    gone.abort();
    sound(0);
    if (document.fullscreenElement) document.exitFullscreen?.();
    stage.hidden = true;
    note('');
    document.body.classList.remove('plays');
    window.plays = false;
    over(message);
  }

  /* ---- what the player does ---- */
  const size = () => send(0, Math.round(stage.clientWidth * dense()), Math.round(stage.clientHeight * dense()), dense());
  const at = (e) => {
    const r = canvas.getBoundingClientRect();
    return [(e.clientX - r.left) * dense(), (e.clientY - r.top) * dense()];
  };
  new ResizeObserver(size).observe(stage, { signal: gone.signal });
  /* The first finger is the mouse; the program counts the others. */
  const fingers = [];
  const press = (e, down) => {
    e.preventDefault();
    wake();
    if (e.pointerType === 'mouse') {
      send(4, ...at(e), e.button, down ? 1 : 0);
    } else if (down) {
      fingers.push(e.pointerId);
      send(6, 1);
      if (fingers.length === 1) {
        send(3, ...at(e));
        send(4, ...at(e), 0, 1);
      }
    } else {
      const i = fingers.indexOf(e.pointerId);
      if (i < 0) return;
      if (i === 0) send(4, ...at(e), 0, 0);
      fingers.splice(i, 1);
      send(6, 0);
    }
    if (!down) later?.();
  };
  on(canvas, 'pointerdown', (e) => { canvas.setPointerCapture(e.pointerId); press(e, true); });
  on(canvas, 'pointerup', (e) => press(e, false));
  on(canvas, 'pointercancel', (e) => press(e, false));
  on(canvas, 'pointermove', (e) => {
    if (e.pointerType === 'mouse' || fingers[0] === e.pointerId) send(3, ...at(e));
  });
  on(canvas, 'pointerleave', (e) => { if (e.pointerType === 'mouse') send(5); });
  on(canvas, 'contextmenu', (e) => e.preventDefault());
  const key = (down) => (e) => {
    const place = KEYS[e.code];
    /* (What is the browser's stays the browser's.) */
    if (!place || ((e.ctrlKey || e.metaKey) && !e.altKey)) return;
    e.preventDefault();
    wake();
    if (down && !e.repeat && (e.code === 'F11' || (e.code === 'Enter' && e.altKey))) {
      send(9);
      return;
    }
    send(2, place, down ? 1 : 0, e.repeat ? 1 : 0, modifiers(e));
    if (!down) later?.();
  };
  on(window, 'keydown', key(true));
  on(window, 'keyup', key(false));
  on(window, 'focus', () => send(1, 1));
  on(window, 'blur', () => send(1, 0));
  on(document, 'visibilitychange', () => workers.forEach((w) => w.postMessage({ hidden: document.hidden })));
  on(window, 'beforeunload', (e) => { if (window.plays) e.preventDefault(); });
  /* A browser has to be asked for what gamepads do. */
  const before = { buttons: [], axes: [] };
  const ask = () => {
    if (gone.signal.aborted) return;
    pads = [...(navigator.getGamepads?.() || [])].filter((p) => p?.mapping === 'standard');
    const pressed = (i) => (pads.some((p) => p.buttons[i]?.pressed) ? 1 : 0);
    const far = (of) => pads.map(of).reduce((a, b) => (Math.abs(b) > Math.abs(a) ? b : a), 0);
    for (let i = 0; i < 16; i += 1) {
      const now = pressed(i);
      if (now !== (before.buttons[i] || 0)) send(7, i, now);
      before.buttons[i] = now;
    }
    for (let i = 0; i < 6; i += 1) {
      const now = far((p) => (i < 4 ? p.axes[i] : p.buttons[i + 2]?.value) || 0);
      if (Math.abs(now - (before.axes[i] || 0)) > 0.004) {
        send(8, i, now);
        before.axes[i] = now;
      }
    }
    requestAnimationFrame(ask);
  };
  ask();

  note(text('starting'));
  navigator.storage?.persist?.();
  [canvas.width, canvas.height] = [stage.clientWidth * dense(), stage.clientHeight * dense()].map(Math.round);
  const given = canvas.transferControlToOffscreen();
  const { port1, port2 } = new MessageChannel();
  let module = null;
  const begin = (what) => game.postMessage({ start: { module, port: port2, file, speed, ...what } }, [port2]);
  /* (Both have the same program: it is made ready once.) */
  const program = new URL('./pkmnchannel_web_bg.wasm', import.meta.url);
  fetch(program).then((r) => r.arrayBuffer()).then((b) => WebAssembly.compile(b)).then((m) => {
    module = m;
    front.postMessage({ start: { module, port: port1, canvas: given, language } }, [port1, given]);
  }).catch((e) => asks.failed(`${e?.message || e}`));
}
