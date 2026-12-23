// Uses the installed app like a person would: real key presses, real videos,
// and pictures of the screen. Only for CI, because it replaces the library of
// whoever runs it. Needs Node 24 and the clips from make-test-clips.sh.
//
// Usage: node packaging/windows/test-playback.mjs <clips folder> <results folder>

import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { setTimeout as sleep } from 'node:timers/promises';

if (!process.env.CI) throw new Error('This replaces the Popcorn library, so it only runs in CI.');
const [clips, results] = process.argv.slice(2).map((p) => path.resolve(p));
mkdirSync(results, { recursive: true });
const APP = path.join(process.env.LOCALAPPDATA, 'Popcorn', 'popcorn.exe');
const DATA = path.join(process.env.APPDATA, 'Popcorn', 'popcorn.db');
const PORT = 9222;

// ---- Windows ---------------------------------------------------------------

const shell = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-Command', '-']);
let output = '';
shell.stdout.on('data', (data) => (output += data));
shell.stderr.on('data', (data) => process.stderr.write(data));
let count = 0;
async function windows(command) {
  const end = `<<${++count}>>`;
  output = '';
  shell.stdin.write(`try { ${command} } catch { "FAILED: $_" }; "${end}"\n`);
  for (let i = 0; i < 1500 && !output.includes(end); i++) await sleep(20);
  if (!output.includes(end)) throw new Error(`No answer from Windows to: ${command}`);
  const text = output.slice(0, output.indexOf(end)).trim();
  if (text.startsWith('FAILED:')) throw new Error(`${command}: ${text}`);
  return text;
}
const press = (keys) => windows(`Press '${keys}'`);
let pictures = 0;
async function picture(name) {
  const file = path.join(results, `${String(++pictures).padStart(2, '0')}-${name}.png`);
  const [lit, sum] = (await windows(`Picture '${file}'`)).split(' ');
  return { lit: Number(lit), sum };
}

// ---- The page, through WebView2's debugging port -----------------------------

let app, socket;
let pending = new Map();
async function start() {
  app = spawn(APP, [], {
    env: {
      ...process.env,
      // The software graphics driver needs its own libraries, not older ones
      // that other tools have on the path.
      Path: [process.env.MESA_BIN, process.env.Path].filter(Boolean).join(';'),
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
    stdio: ['ignore', 'ignore', 'inherit'],
  });
  let page;
  for (let i = 0; i < 100 && !page; i++) {
    await sleep(200);
    const list = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json(), () => []);
    page = list.find((target) => target.type === 'page');
  }
  if (!page) {
    await picture('no-debugging-port');
    console.log(await windows('WebViewState'));
    throw new Error('The page never offered its debugging port');
  }
  socket = new WebSocket(page.webSocketDebuggerUrl);
  pending = new Map();
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  };
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  await until('the app to be ready', `document.querySelector('[data-route="movies"]')`);
  await inPage(`(async () => {
    window.seen = { time: null, tracks: null, errors: [] };
    const on = (name, f) => __TAURI__.event.listen(name, (e) => f(e.payload));
    await on('player://time', (p) => (seen.time = p.position));
    await on('player://tracks', (p) => (seen.tracks = p));
    await on('player://state', (p) => (seen.state = p.state));
    await on('player://error', (p) => seen.errors.push(p.message));
  })()`);
}
async function inPage(expression) {
  const id = ++count;
  const answer = await Promise.race([
    new Promise((resolve) => {
      pending.set(id, resolve);
      socket.send(
        JSON.stringify({
          id,
          method: 'Runtime.evaluate',
          params: { expression, awaitPromise: true, returnByValue: true, userGesture: true },
        }),
      );
    }),
    sleep(15000).then(() => ({ error: { message: 'no answer' } })),
  ]);
  const wrong = answer.error?.message ?? answer.result?.exceptionDetails?.exception?.description;
  if (wrong) throw new Error(`${wrong} (in ${expression.slice(0, 120)})`);
  return answer.result.result.value;
}
const invoke = (command, args = {}) =>
  inPage(`__TAURI__.core.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)})`);
async function until(what, expression, seconds = 12) {
  const end = Date.now() + seconds * 1000;
  while (Date.now() < end) {
    if (await inPage(`(async () => Boolean(${expression}))()`)) return;
    await sleep(100);
  }
  throw new Error(`Timed out waiting for ${what}`);
}
function assert(condition, message) {
  if (!condition) throw new Error(message);
}

// ---- What the tests are made of ----------------------------------------------

const PLAYER = `document.querySelector('.player')`;
const FULL = `(await __TAURI__.window.getCurrentWindow().isFullscreen())`;
/** The window and what the page can see of it have to agree. */
async function expectFull(wanted, when) {
  const end = Date.now() + 6000;
  let now;
  do {
    now = await inPage(`(async () => ({ full: ${FULL}, w: innerWidth, h: innerHeight,
      sw: screen.width, sh: screen.height }))()`);
    const covers = now.w === now.sw && now.h === now.sh;
    if (now.full === wanted && covers === wanted) return;
    await sleep(100);
  } while (Date.now() < end);
  throw new Error(`${when}: wanted fullscreen ${wanted}, got ${JSON.stringify(now)}`);
}
/** The video is a window of its own, so it has to follow the app's window. */
async function expectVideoFills(when) {
  const began = Date.now();
  while (Date.now() - began < 4000) {
    if ((await windows('VideoFillsScreen')) === 'True') {
      console.log(`      ${when}: the video fills the screen after ${Date.now() - began} ms`);
      return;
    }
    await sleep(50);
  }
  throw new Error(`${when}: the video does not fill the screen`);
}
const click = async (selector) => {
  await until(selector, `document.querySelector(${JSON.stringify(selector)})`);
  await inPage(`document.querySelector(${JSON.stringify(selector)}).click()`);
};
async function openTitle(route, title) {
  await click(`[data-route="${route}"]`);
  await click(`.poster[title="${title}"]`);
  await until(`the page of ${title}`, `document.querySelector('.detail-title')?.textContent === '${title}'`);
}
async function playing(after = -1, seconds = 15) {
  await until(`playback past ${after} s`, `${PLAYER} && seen.time > ${after}`, seconds);
}
async function play(selector = '[data-focus-key="details:play"]', after = 0.5) {
  await inPage('seen.time = null; seen.tracks = null');
  await click(selector);
  await playing(after);
}
async function closed() {
  await until('the player to close', `!${PLAYER}`);
}
/** Most tests need the first movie playing, whatever happened before. */
async function movie() {
  if (await inPage(`Boolean(${PLAYER})`)) return;
  await openTitle('movies', 'Test Pattern');
  await play('[data-focus-key="details:play"]');
}
const selected = (kind) => `(seen.tracks?.${kind}.find((t) => t.selected)?.lang ?? null)`;

const failures = [];
async function check(name, test) {
  const began = Date.now();
  try {
    await test();
    console.log(`ok    ${name} (${((Date.now() - began) / 1000).toFixed(1)} s)`);
  } catch (error) {
    failures.push(name);
    console.log(`FAIL  ${name}: ${error.message}`);
    await picture(`failed-${name.replace(/\W+/g, '-').slice(0, 40)}`).catch(() => {});
    // Back to a known place for the next one.
    for (let i = 0; i < 4 && (await inPage(`Boolean(${PLAYER})`).catch(() => false)); i++) {
      await press('{ESC}').catch(() => {});
      await sleep(500);
    }
    await inPage('__TAURI__.core.invoke("player_exit_fullscreen")').catch(() => {});
  }
}

// ---- The tests ---------------------------------------------------------------

await windows(`. '${path.resolve(import.meta.dirname, 'test-desktop.ps1')}'`);
await windows(`AllowDebugging ${PORT}`);
const db = new DatabaseSync(DATA);
const setting = db.prepare('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)');
setting.run('media_folder', clips);
setting.run('onboarded', '1');
db.close();
await start();

await check('finds the movies and the show', async () => {
  await invoke('rescan');
  let titles = [];
  for (let i = 0; i < 100 && titles.length < 3; i++) {
    titles = await invoke('list_titles');
    await sleep(100);
  }
  const text = titles.map((t) => `${t.kind} ${t.title}: ${t.file_count}`).sort().join(', ');
  assert(text === 'movie Big Pattern: 1, movie Test Pattern: 1, show Pattern Show: 3', text);
});

await check('plays a video that can be seen', async () => {
  await openTitle('movies', 'Test Pattern');
  await play();
  const first = await picture('playing');
  await sleep(700);
  const second = await picture('playing-later');
  assert(first.lit > 50, `only ${first.lit}% of the screen is lit`);
  assert(first.sum !== second.sum, 'the picture does not move');
});

if (failures.length) {
  console.log('No video plays here, so the other tests would say nothing.');
  process.exit(1);
}

await check('Enter goes in and out of fullscreen', async () => {
  await movie();
  await invoke('player_seek', { seconds: 50, relative: false });
  await playing(50);
  await expectFull(false, 'before');
  await press('{ENTER}');
  await expectFull(true, 'after Enter');
  await expectVideoFills('Enter');
  await picture('fullscreen');
  await press('{ENTER}');
  await expectFull(false, 'after Enter again');
});

await check('F, F11 and Esc control fullscreen', async () => {
  await movie();
  await press('f');
  await expectFull(true, 'after F');
  await press('{ESC}');
  await expectFull(false, 'after Esc');
  assert(await inPage(`Boolean(${PLAYER})`), 'Esc closed the player instead');
  await press('{F11}');
  await expectFull(true, 'after F11');
  await expectVideoFills('F11');
  await press('f');
  await expectFull(false, 'after F again');
});

await check('Space pauses and the arrows seek', async () => {
  await movie();
  await press(' ');
  await until('the pause', `seen.state === 'paused'`);
  const at = await inPage('seen.time');
  await press('{RIGHT}');
  await until('the jump', `seen.time > ${at + 7}`);
  await press(' ');
  await until('playing again', `seen.state === 'playing'`);
});

await check('S switches the subtitles', async () => {
  await movie();
  const found = new Set();
  for (let i = 0; i < 3; i++) {
    const before = await inPage(selected('subtitles'));
    found.add(before);
    await press('s');
    await until('another subtitle', `${selected('subtitles')} !== ${JSON.stringify(before)}`);
  }
  assert(found.has('eng') && found.has('spa') && found.has(null), `only saw ${[...found]}`);
  while ((await inPage(selected('subtitles'))) !== 'spa') {
    await press('s');
    await sleep(400);
  }
  await picture('spanish-subtitle');
});

// The machine has no sound device, so mpv drops the track again at once. What
// was chosen and saved still shows that the key works.
await check('A switches the audio', async () => {
  await movie();
  const saved = () => {
    const library = new DatabaseSync(DATA, { readOnly: true });
    try {
      return library.prepare('SELECT audio_lang FROM title_tracks').get()?.audio_lang ?? null;
    } finally {
      library.close();
    }
  };
  const seen = new Set();
  for (let i = 0; i < 10 && seen.size < 2; i++) {
    await press('a');
    await sleep(300);
    if (saved()) seen.add(saved());
  }
  assert(seen.has('en') && seen.has('ja'), `saved: ${[...seen].join(', ') || 'nothing'}`);
});

await check('closing in fullscreen brings the window back', async () => {
  await movie();
  await press('f');
  await expectFull(true, 'after F');
  await click('.player [aria-label="Back (Esc)"]');
  await closed();
  await expectFull(false, 'in the library');
  await press('{F11}');
  await expectFull(true, 'F11 in the library');
  await press('{ESC}');
  await expectFull(false, 'Esc in the library');
});

await check('resumes, and remembers the subtitles', async () => {
  await openTitle('movies', 'Test Pattern');
  await play('[data-focus-key="details:play"]');
  await invoke('player_seek', { seconds: 80, relative: false });
  await playing(81);
  await press('{ESC}');
  await closed();
  await until('the Resume button', `/^Resume from 1:2/.test(document.querySelector('[data-focus-key="details:play"]')?.textContent.trim())`);
  await play('[data-focus-key="details:play"]', 80);
  assert((await inPage('seen.time')) < 95, 'resumed too late');
  await until('the Spanish subtitle', `${selected('subtitles')} === 'spa'`);
});

await check('closing the app while playing saves the place', async () => {
  await movie();
  await invoke('player_seek', { seconds: 60, relative: false });
  await until('the new place', 'seen.time > 60 && seen.time < 75');
  await sleep(1000);
  await windows('CloseApp');
  for (let i = 0; i < 50 && (await windows('AppRuns')) === 'True'; i++) await sleep(200);
  assert((await windows('AppRuns')) === 'False', 'the app is still running');
  await start();
  const list = await invoke('continue_watching');
  const position = list.find((item) => item.title === 'Test Pattern')?.position;
  assert(position > 59 && position < 80, `the saved place is ${position}`);
});

await check('Enter skips the intro', async () => {
  await openTitle('shows', 'Pattern Show');
  await play();
  await invoke('player_seek', { seconds: 8, relative: false });
  await until('the Skip Intro button', `[...document.querySelectorAll('.player button')]
    .some((b) => b.textContent.includes('Skip Intro') && b.checkVisibility())`);
  await picture('skip-intro');
  await press('{ENTER}');
  await playing(34, 5);
  await expectFull(false, 'after skipping');
});

await check('the episode list and N change episodes', async () => {
  if (!(await inPage(`Boolean(${PLAYER})`))) {
    await openTitle('shows', 'Pattern Show');
    await play();
  }
  // Nothing but the list itself may move while it slides in.
  await inPage(`(() => {
    const title = document.querySelector('.p-title');
    const from = title.getBoundingClientRect().left;
    window.moved = 0;
    const until = performance.now() + 1500;
    (function look() {
      moved = Math.max(moved, Math.abs(title.getBoundingClientRect().left - from));
      if (performance.now() < until) requestAnimationFrame(look);
    })();
  })()`);
  await press('e');
  await until('the list', `document.querySelectorAll('.ep-panel:not([hidden]) .ep-panel-row').length === 3`);
  await sleep(400);
  await picture('episode-list');
  await sleep(600);
  const moved = await inPage('moved');
  assert(moved < 1, `the player moved ${moved} pixels sideways`);
  await inPage(`seen.time = null; document.querySelectorAll('.ep-panel-row')[1].click()`);
  await until('episode 2', `${PLAYER}.textContent.includes('E2') || ${PLAYER}.textContent.includes('E02')`);
  await playing(0.5);
  await press('{ESC}');
  await until('the list to close', `!document.querySelector('.ep-panel:not([hidden])')`);
  await inPage('seen.time = null');
  await press('n');
  await playing(0.5);
  await press('{ESC}');
  await closed();
  const show = await inPage(`document.querySelector('.detail').textContent`);
  assert(show.includes('Pattern Show'), 'did not go back to the show');
});

await check('plays a 4K HEVC video', async () => {
  await openTitle('movies', 'Big Pattern');
  // Without a graphics card this is slow, so only that it works counts.
  await play('[data-focus-key="details:play"]', 1);
  const { lit } = await picture('4k');
  assert(lit > 50, `only ${lit}% of the screen is lit`);
  await press('{ESC}');
  await closed();
  await until('4K on its page', `document.querySelector('.detail').textContent.includes('4K')`);
});

await check('Show in File Explorer marks the file', async () => {
  await openTitle('movies', 'Test Pattern');
  await click('[data-focus-key="details:reveal"]');
  let file = '';
  for (let i = 0; i < 40 && !file; i++) {
    await sleep(250);
    file = await windows('MarkedFile');
  }
  await picture('file-explorer');
  await windows('CloseExplorer').catch(() => {});
  assert(file.endsWith('Test Pattern (2019).mkv'), `marked: ${file || 'nothing'}`);
});

await check('a video stays in the maximized window', async () => {
  await windows('Maximize');
  await sleep(500);
  await play('[data-focus-key="details:play"]', 1);
  await sleep(800);
  await expectFull(false, 'after opening');
  await picture('maximized');
  await press('{ENTER}');
  await expectFull(true, 'after Enter');
  await expectVideoFills('Enter in a maximized window');
  await click('.player [aria-label="Back (Esc)"]');
  await closed();
  await expectFull(false, 'after closing');
  assert((await windows('IsMaximized')) === 'True', 'no longer maximized');
  await picture('maximized-again');
  await windows('Normal');
});

await check('no playback errors were reported', async () => {
  const errors = await inPage('seen.errors');
  assert(errors.length === 0, errors.join('; '));
});

socket.close();
app.kill();
shell.stdin.end();
console.log(failures.length ? `\n${failures.length} failed` : '\nAll passed');
process.exit(failures.length ? 1 : 0);
