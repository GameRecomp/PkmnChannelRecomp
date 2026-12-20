// SPDX-License-Identifier: MIT
// The converter page: the player's disc image and its translated code are put with the program for
// their system (templates/, made by CI) into one archive. The image is not copied for that: the
// browser takes it from the player's file when the archive is saved. Nothing leaves the machine.
import { text, translatePage } from './i18n.js';
import { playHere } from './player.js';
import { keptDisc, forget } from './kept.js';

const $ = (id) => document.getElementById(id);
const NAME = 'PkmnChannelRecomp';

/* What each program is: the processors whose code it wants (rc_lift::Target), where its files go, and how (worker.js).
   Where no program may make code, the program alone is of no use. */
const PROGRAMS = {
  windows: { machines: ['x86_64-windows'] },
  'windows-arm64': { machines: ['arm64'] },
  linux: { machines: ['x86_64-sysv'], how: 'appimage', end: 'AppImage' },
  'linux-arm64': { machines: ['arm64'], how: 'appimage', end: 'AppImage' },
  macos: { machines: ['arm64-apple', 'x86_64-sysv'], folder: 'PkmnChannel.app/Contents/Resources' },
  android: { machines: ['arm64', 'x86_64-sysv'], folder: 'assets', how: 'app', end: 'apk' },
  ios: { machines: ['arm64-apple'], folder: 'Payload/PkmnChannel.app', how: 'room', end: 'ipa', never: true },
  switch: { machines: ['arm64'], how: 'nro', end: 'nro', never: true },
};
const fileOf = (b) => `${NAME}-${b}.${PROGRAMS[b].end || 'zip'}`;

let platforms = {};
let file = null;
let good = false;
let busy = false;

/* ---- the worker: one task at a time ---- */
let worker = null;
function job(task, hear = () => {}) {
  worker ||= new Worker(new URL('./worker.js', import.meta.url), { type: 'module' });
  return new Promise((resolve, reject) => {
    worker.onerror = (e) => {
      worker = null;
      reject(new Error(e.message || text('no_worker')));
    };
    worker.onmessage = ({ data }) => {
      if (data.failed !== undefined) reject(new Error(data.failed));
      else if (data.done) resolve(data.done);
      else hear(data);
    };
    worker.postMessage(task);
  });
}

function showError(message) {
  $('error').hidden = !message;
  $('error').textContent = message || '';
}

/* ---- step 1: the system ---- */
function build() {
  const system = document.querySelector('input[name=system]:checked')?.value;
  if (!system) return null;
  return system + (document.querySelector(`.arch[data-system=${system}]`)?.value || '');
}

function guess() {
  const p = `${navigator.userAgentData?.platform || ''} ${navigator.platform} ${navigator.userAgent}`;
  if (/android/i.test(p)) return 'android';
  if (/iphone|ipad/i.test(p)) return 'ios';
  if (/mac/i.test(p)) return 'macos';
  if (/linux|x11/i.test(p)) return 'linux';
  return 'windows';
}

/* ---- step 2: the disc ---- */
function fileState(message, kind) {
  $('file-state').textContent = message;
  $('file-state').className = `state ${kind}`;
}

async function look(chosen, fromHere = false) {
  if (busy || !chosen) return;
  busy = true;
  good = false;
  file = chosen;
  $('result').hidden = true;
  $('file-name').textContent = file.name;
  fileState(text('looking'), '');
  keptState('');
  update();
  try {
    await job({ do: 'look', file });
    good = true;
    fileState(text('good'), 'good');
    if (fromHere) keptState(text('kept'), true);
    else keep(file);
  } catch (e) {
    /* (A word, and what there is to say more: web/src/lib.rs.) */
    const [, word, more] = /^(\w+) ?(.*)$/s.exec(e.message) || [];
    const known = ['packed', 'other', 'version', 'changed', 'unreadable'].includes(word);
    fileState(known ? text(`bad_${word}`, more) : e.message, 'bad');
  }
  busy = false;
  update();
}

/* A good image is copied to where the next visit finds it (kept.js), while the player goes on. */
function keptState(message, there = false) {
  $('kept').hidden = !message;
  $('kept-state').textContent = message;
  $('forget').hidden = !there;
}

let keeper = null;
function keep(chosen) {
  keeper?.terminate();
  if (!navigator.storage?.getDirectory) return;
  /* (That the browser does not throw it away when room gets scarce.) */
  navigator.storage.persist?.().catch(() => {});
  keeper = new Worker(new URL('./keep.js', import.meta.url), { type: 'module' });
  const over = (message, there) => {
    keeper?.terminate();
    keeper = null;
    keptState(message, there);
  };
  keeper.onerror = () => over('');
  keeper.onmessage = ({ data }) => {
    if (data.kept) over(text('kept'), true);
    else if (data.failed) over(text('not_kept', data.failed));
    else keptState(text('keeping', `${Math.floor(data.part * 100)} %`));
  };
  keeper.postMessage({ file: chosen });
}

async function forgetDisc() {
  if (busy) return;
  await forget().catch((e) => showError(`${e?.message || e}`));
  /* (The file may have been the one that is gone.) */
  [file, good] = [null, false];
  $('file-name').textContent = '';
  $('result').hidden = true;
  fileState('', '');
  keptState('');
  update();
}

/* ---- step 3 ---- */
function update() {
  const b = build();
  const there = b && platforms[b];
  const web = b === 'web';
  const never = !!PROGRAMS[b]?.never;
  for (const id of ['start', 'notes']) $(id).hidden = web;
  for (const id of ['alone', 'note-alone']) $(id).hidden = web || never;
  $('note-never').hidden = !never;
  for (const id of ['play', 'play-note']) $(id).hidden = !web;
  $('start').disabled = busy || !good || !there;
  $('play').disabled = busy || !good || !there;
  for (const id of ['choose', 'forget']) $(id).disabled = busy;
  $('alone').classList.toggle('off', !there);
  if (there && !web) {
    $('alone').href = `templates/${fileOf(b)}`;
    $('alone').download = fileOf(b);
  } else {
    $('alone').removeAttribute('href');
  }
  for (const label of document.querySelectorAll('.systems label')) {
    const input = label.querySelector('input');
    const options = [...label.querySelectorAll('option')];
    for (const o of options) o.disabled = !platforms[input.value + o.value];
    const off = options.length ? options.every((o) => o.disabled) : !platforms[input.value];
    label.classList.toggle('off', off);
    input.disabled = off;
  }
}

const mib = (n) => `${Math.round(n / 2 ** 20)} MiB`;

async function convert() {
  const b = build();
  if (busy || !good || !b || b === 'web') return;
  busy = true;
  showError('');
  $('result').hidden = true;
  $('progress').hidden = false;
  $('progress').scrollIntoView({ block: 'nearest' });
  update();
  const { machines, folder = NAME, how = 'files' } = PROGRAMS[b];
  const list = [...machines.map((m) => text('translated', m)), text('read'), text('packed')];
  $('stages').replaceChildren(...list.map((line) => {
    const li = document.createElement('li');
    li.textContent = line;
    return li;
  }));
  const hear = ({ stage, part }) => {
    [...$('stages').children].forEach((li, i) => {
      li.className = i < stage ? 'done' : i === stage ? 'now' : '';
    });
    $('bar').value = part;
    $('bar-label').textContent = `${Math.floor(part * 100)} %`;
  };
  hear({ stage: 0, part: 0 });
  try {
    const answer = await fetch(`templates/${fileOf(b)}`);
    if (!answer.ok) throw new Error(`${text('no_program')} (${answer.status})`);
    const template = await answer.arrayBuffer();
    const { pieces, codes, known } = await job({ do: 'convert', template, folder, machines, how }, hear);
    const between = [file, ...codes];
    const parts = pieces.flatMap((piece, i) => (i < between.length ? [piece, between[i]] : [piece]));
    const archive = new Blob(parts, { type: how === 'app' ? 'application/vnd.android.package-archive' : 'application/octet-stream' });
    const a = $('download');
    if (a.href) URL.revokeObjectURL(a.href);
    a.href = URL.createObjectURL(archive);
    a.download = fileOf(b);
    a.textContent = `${text('save')} ${a.download} (${mib(archive.size)})`;
    $('result-image').textContent = known === null ? '' : text(known ? 'image_known' : 'image_unknown');
    $('result-image').className = `state ${known ? 'good' : ''}`;
    $('result-after').textContent = text(`after_${b.split('-')[0]}`);
    $('result').hidden = false;
  } catch (e) {
    showError(e.message || `${e}`);
  }
  $('progress').hidden = true;
  $('result').scrollIntoView({ block: 'nearest' });
  busy = false;
  update();
}

/* ---- or the game right here ---- */
function playNow() {
  if (busy || !good) return;
  showError('');
  const asked = new URLSearchParams(location.search);
  playHere(file, { language: asked.get('lang'), speed: asked.has('speed') }, (message) => {
    showError(message ? `${text('stopped')} ${message}` : '');
  });
}

/* ---- the page ---- */
translatePage();
$('choose').onclick = () => $('file').click();
$('file').onchange = () => {
  const [chosen] = $('file').files;
  look(chosen);
  $('file').value = '';
};
$('start').onclick = convert;
$('play').onclick = playNow;
$('forget').onclick = forgetDisc;
$('systems').onchange = () => {
  /* (What was made is for another system.) */
  $('result').hidden = true;
  localStorage.setItem('system', document.querySelector('input[name=system]:checked').value);
  update();
};
document.addEventListener('dragover', (e) => {
  e.preventDefault();
  document.body.classList.add('drop-over');
});
document.addEventListener('dragleave', () => document.body.classList.remove('drop-over'));
document.addEventListener('drop', (e) => {
  e.preventDefault();
  document.body.classList.remove('drop-over');
  look(e.dataTransfer?.files[0]);
});
platforms = await fetch('platforms.json', { cache: 'no-cache' }).then((r) => r.json()).catch(() => ({}));
update();
for (const system of [localStorage.getItem('system'), guess()]) {
  const input = document.querySelector(`input[name=system][value="${CSS.escape(system || '')}"]`);
  if (input && !input.disabled) {
    input.checked = true;
    break;
  }
}
update();
/* (If the player has not chosen another one meanwhile.) */
const before = await keptDisc();
if (!file) look(before, true);
