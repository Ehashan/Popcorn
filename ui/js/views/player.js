// The player: HTML controls drawn over the native mpv view. It is an overlay,
// so the screen underneath keeps its scroll position while a video plays.
// This file runs the session; the parts on screen are in `../player/`.

import { api, appWindow, listen } from '../api.js';
import { APP_CONTROLS_FULLSCREEN, isBackShortcut } from '../platform.js';
import { state } from '../state.js';
import { toast, toastError } from '../components/toast.js';
import { buildUi } from '../player/controls.js';
import { trackLabel } from '../player/labels.js';
import { formatDelay } from '../player/menus.js';
import { chapterAt, chapterName, stepChapter } from '../player/seek-bar.js';
import { decide, inCredits, newMemory, noteMarking, noteSkip, noteUndo } from '../player/skip.js';
import { DEFAULT_SUBTITLE_STYLE } from '../components/subtitle-style.js';

const VOLUME_STEP = 5;
const SYNC_STEP = 0.1;
const SYNC_LIMIT = 60;
/** A held style button sends at most this often. */
const STYLE_DELAY_MS = 150;
const SYNC_NAMES = { sub: 'Subtitle delay', audio: 'Audio delay' };
const MARKED = {
  intro_start: 'Intro start marked',
  intro_end: 'Intro end marked',
  credits_start: 'Credits start marked',
  clear: 'Marks cleared',
};
/** Only used if Rust sends none; `player_open` always carries the saved ones. */
const DEFAULT_PREFS = {
  audio_language: null,
  subtitle_language: null,
  subtitle_style: DEFAULT_SUBTITLE_STYLE,
  skip_intro: 'button',
  skip_credits: 'button',
  autoplay_next: true,
  seek_previews: true,
};

let session = null;
let onClosed = () => {};
/** Resolves once the window is back to how it was before the last video. */
let windowRestored = Promise.resolve();
/** Survives from one video to the next; Rust reports the real values. */
const sound = { volume: 100, muted: false };

export const playerActive = () => session !== null;

const run = (promise) => promise.catch(toastError);

/**
 * Sends one value at a time and only ever the newest, so that quick repeats
 * cannot arrive out of order. `delay` holds back a value that is still
 * changing. `send` handles its own errors.
 */
function latest(send, delay = 0) {
  let value;
  let waiting = false;
  let timer = null;
  let running = null;
  async function drain() {
    while (waiting) {
      waiting = false;
      await send(value);
    }
  }
  function flush() {
    clearTimeout(timer);
    timer = null;
    if (!running && waiting) {
      running = drain().finally(() => {
        running = null;
        if (waiting && timer === null) flush();
      });
    }
    return running ?? Promise.resolve();
  }
  return {
    push(next) {
      value = next;
      waiting = true;
      // A running timer is left alone, so that a held key still shows changes.
      if (!delay) flush();
      else if (timer === null) timer = setTimeout(flush, delay);
    },
    flush,
    waiting: () => waiting,
    busy: () => waiting || running !== null,
  };
}

/** Sends whatever is still held back. Resolves at once if there is nothing. */
function flushSenders(s) {
  const busy = Object.values(s.senders).filter((sender) => sender.busy());
  return busy.length ? Promise.all(busy.map((sender) => sender.flush())) : null;
}

/** The file whose events are wanted: the one loading, or else the one playing. */
const wantedFile = (s) => (s.loading ? s.loadingId : s.item?.file_id);

export function initPlayer(options) {
  onClosed = options.onClosed;
  const route = (event, handler) =>
    listen(event, (payload) => {
      if (session) handler(session, payload);
    });
  return Promise.all([
    route('player://state', (s, payload) => {
      s.status = payload.state;
      sound.volume = payload.volume;
      sound.muted = payload.muted;
      if (payload.state === 'playing') s.ended = false;
      s.ui.status();
    }),
    route('player://time', (s, payload) => {
      if (s.loading) return;
      s.position = payload.position;
      s.duration = payload.duration ?? 0;
      s.ui.time();
      evaluate(s, true);
      s.ui.panel.update();
    }),
    route('player://tracks', (s, payload) => {
      s.tracks = payload;
      s.ui.tracks();
    }),
    // These two may arrive before `player_open` has answered.
    route('player://chapters', (s, payload) => {
      if (payload.file_id !== wantedFile(s)) return;
      s.chapters = payload.chapters ?? [];
      s.ui.chapters();
    }),
    route('player://segments', (s, payload) => {
      if (payload.file_id !== wantedFile(s)) return;
      const { intro, credits, scene_after } = payload;
      s.segments = { intro, credits, scene_after };
      s.ui.segments();
      evaluate(s, false);
    }),
    route('player://ended', (s, payload) => {
      if (s.loading || payload.file_id !== s.item?.file_id) return;
      s.ended = true;
      if (s.item.next && s.prefs.autoplay_next && !s.memory.dismissed) {
        playNext(s, true);
        return;
      }
      s.ui.wake();
      evaluate(s, false);
    }),
    route('player://error', (s, payload) => toast(payload.message, { error: true })),
    // Media keys and Control Center; Rust handles play, pause and seeking.
    route('player://remote', (s, payload) => {
      if (payload.action === 'next') playNext(s);
    }),
    route('player://closed', (s, payload) => {
      // Closed from the native side; ignore reports about an earlier file.
      if (!s.loading && payload.file_id === s.item?.file_id) teardown(s);
    }),
  ]);
}

export function openPlayer(fileId, startAt = null) {
  if (session) return;
  document.querySelector('dialog[open]')?.close();
  const s = {
    item: null,
    embedded: null,
    loading: false,
    loadingId: null,
    status: 'buffering',
    prefs: DEFAULT_PREFS,
    returnFocus: document.activeElement,
    windowBefore: readWindow(),
  };
  s.senders = {
    sub: syncSender(s, 'sub'),
    audio: syncSender(s, 'audio'),
    style: latest((prefs) => savePrefs(s, prefs), STYLE_DELAY_MS),
  };
  resetFile(s);
  session = s;
  state.playing = true;
  s.ui = buildUi(s, { sound, actions: uiActions(s) });
  document.body.append(s.ui.el);
  document.documentElement.classList.add('player-open');
  setBackgroundInert(true);
  s.ui.el.focus({ preventScroll: true });
  load(s, fileId, startAt);
}

/** How the window was before the video, or null where the system manages it. */
async function readWindow() {
  if (!APP_CONTROLS_FULLSCREEN) return null;
  await windowRestored;
  try {
    const [fullscreen, maximized] = await Promise.all([
      appWindow.isFullscreen(),
      appWindow.isMaximized(),
    ]);
    return { fullscreen, maximized };
  } catch {
    return null;
  }
}

/** A maximized window keeps its title bar and the taskbar; a video should not. */
async function fillScreen(s) {
  const before = await s.windowBefore;
  if (!before?.maximized || before.fullscreen || session !== s) return;
  if (!(await appWindow.isFullscreen()) && session === s) await api.playerToggleFullscreen();
}

/** Leaves full screen with the video, unless the app was in it before. */
async function restoreWindow(s) {
  // A video in its own window never changed this one.
  if (!s.embedded) return;
  const before = await s.windowBefore;
  if (before && !before.fullscreen) await api.playerExitFullscreen();
}

/** What the overlay can ask of the session. */
function uiActions(s) {
  return {
    close: closePlayer,
    togglePause: () => togglePause(s),
    seekBy: (seconds) => seekBy(s, seconds),
    seekTo: (seconds) => run(api.playerSeek(seconds, false)),
    setVolume: (volume) => setVolume(s, volume),
    toggleMute,
    toggleFullscreen,
    selectTrack: (kind, track) => selectTrack(s, kind, track),
    loadSubtitle: () => loadSubtitle(s),
    playNext: () => playNext(s),
    playFromCard: () => playNext(s, true),
    playEpisode: (fileId, startAt) => playEpisode(s, fileId, startAt),
    dismissCard: () => {
      s.memory.dismissed = true;
      evaluate(s, false);
    },
    skip: (segment) => {
      noteSkip(s.memory, segment.kind, segment.to, performance.now());
      run(api.playerSeek(segment.to, false));
    },
    undoSkip: (from) => {
      noteUndo(s.memory);
      run(api.playerSeek(from, false));
    },
    stepSync: (kind, direction) => stepSync(s, kind, direction),
    resetSync: (kind) => setSync(s, kind, 0),
    setStyle: (style) => {
      s.prefs = { ...s.prefs, subtitle_style: style };
      s.senders.style.push(s.prefs);
    },
    pickChapter: (chapter) => goToChapter(s, chapter),
    mark: (mark) => setMarker(s, mark),
    requestPreview: (fileId, seconds) => api.playerThumbnail(fileId, seconds),
    // Only cosmetic, so a failure is not worth a message.
    liftSubtitles: (fraction) => api.playerSetSubtitleLift(fraction).catch(() => {}),
  };
}

/** Forgets everything that belongs to the file being played. */
function resetFile(s) {
  // There is no overlay yet when the session is being set up.
  s.ui?.resetFile();
  Object.assign(s, {
    position: 0,
    duration: 0,
    tracks: { audio: [], subtitles: [] },
    chapters: [],
    segments: { intro: null, credits: null, scene_after: false },
    sync: { sub_delay: 0, audio_delay: 0 },
    memory: newMemory(),
    ended: false,
  });
}

/** What of a session belongs to its file, to bring back if a switch fails. */
const FILE_FIELDS = [
  'position',
  'duration',
  'tracks',
  'chapters',
  'segments',
  'sync',
  'memory',
  'ended',
];

/** `finishPrevious` marks the file being left as watched. */
async function load(s, fileId, startAt, finishPrevious = false) {
  // Set before the first await: it stops a second switch from starting.
  s.loading = true;
  s.loadingId = fileId;
  const previous = Object.fromEntries(FILE_FIELDS.map((name) => [name, s[name]]));
  resetFile(s);
  s.ui.reset();
  let result;
  try {
    // What was changed on the old file has to arrive while it is still open.
    const held = flushSenders(s);
    if (held) {
      await held;
      if (session !== s) return;
    }
    result = await api.playerOpen(fileId, startAt, finishPrevious);
  } catch (error) {
    toastError(error);
    if (session !== s) return;
    if (!s.item) {
      closePlayer();
      return;
    }
    Object.assign(s, previous, { loading: false });
    // The next episode would only fail again at the end.
    if (s.item.next?.file_id === fileId) s.memory.dismissed = true;
    s.ui.reset();
    evaluate(s, false);
    return;
  }
  if (session !== s) {
    // Closed while opening. Leave a newer player alone.
    if (!session) run(api.playerClose());
    return;
  }
  const first = !s.item;
  s.loading = false;
  s.item = result.item;
  s.embedded = result.embedded;
  if (result.prefs) s.prefs = result.prefs;
  if (result.sync) s.sync = { ...result.sync };
  s.memory.openedAt = performance.now();
  document.documentElement.classList.toggle('playing', s.embedded);
  s.ui.reset();
  s.ui.wake();
  evaluate(s, false);
  // Only once: whoever leaves full screen does not want it back every episode.
  if (first && s.embedded) run(fillScreen(s));
}

/**
 * Brings the skip button and the next episode card up to date. `fresh` is true
 * for a new position report, the only thing that may skip or switch by itself.
 */
function evaluate(s, fresh) {
  if (s.loading || !s.item) return;
  const { skip, card, auto, preload } = decide(
    s.memory,
    {
      position: s.position,
      duration: s.duration,
      segments: s.segments,
      prefs: s.prefs,
      hasNext: Boolean(s.item.next),
      paused: s.status === 'paused',
      ended: s.ended,
      now: performance.now(),
    },
    fresh,
  );
  s.ui.skip.update(skip);
  if (preload) s.ui.next.preload(s.item.next);
  s.ui.next.update(card, { autoplay: s.prefs.autoplay_next, ended: s.ended });
  if (auto?.type === 'next') playNext(s, true);
  else if (auto?.type === 'skip') {
    run(api.playerSeek(auto.to, false));
    s.ui.skip.showUndo(auto.kind, auto.from);
  }
}

function playNext(s, fromCard = false) {
  if (s.loading || !s.item?.next) return;
  const finished = fromCard || inCredits(s.segments, s.position);
  load(s, s.item.next.file_id, null, finished);
}

function playEpisode(s, fileId, startAt) {
  if (s.loading || fileId === s.item?.file_id) return;
  load(s, fileId, startAt, inCredits(s.segments, s.position));
}

function syncSender(s, kind) {
  const field = `${kind}_delay`;
  const sender = latest(async ({ fileId, seconds }) => {
    const current = () => session === s && !s.loading && s.item?.file_id === fileId;
    try {
      const stored = await api.playerSetSync(fileId, kind, seconds);
      if (current() && !sender.waiting() && typeof stored === 'number') {
        if (stored !== s.sync[field]) {
          s.sync = { ...s.sync, [field]: stored };
          s.ui.tracks();
        }
      }
    } catch (error) {
      // A file that has been left no longer matters.
      if (current()) toastError(error);
    }
  });
  return sender;
}

function setSync(s, kind, seconds) {
  if (s.loading || !s.item) return;
  const field = `${kind}_delay`;
  const clamped = Math.min(SYNC_LIMIT, Math.max(-SYNC_LIMIT, seconds));
  const value = Math.round(clamped * 10) / 10;
  s.sync = { ...s.sync, [field]: value };
  s.ui.tracks();
  s.ui.flash(`${SYNC_NAMES[kind]} ${formatDelay(value)}`);
  s.senders[kind].push({ fileId: s.item.file_id, seconds: value });
}

function stepSync(s, kind, direction) {
  if (kind === 'sub' && !s.tracks.subtitles.some((t) => t.selected)) {
    s.ui.flash('Subtitles are off');
    return;
  }
  setSync(s, kind, s.sync[`${kind}_delay`] + direction * SYNC_STEP);
}

async function savePrefs(s, prefs) {
  try {
    const stored = await api.playerSetPrefs(prefs);
    // Rust clamps what it stores. A newer change must not be undone by it.
    if (stored && !s.senders.style.waiting()) {
      s.prefs = stored;
      if (session === s) s.ui.tracks();
    }
  } catch (error) {
    toastError(error);
  }
}

function goToChapter(s, chapter) {
  // Shown at once, so that quick presses step on from here.
  s.position = chapter.time;
  s.ui.time();
  run(api.playerSeek(chapter.time, false));
  s.ui.flash(chapterName(s.chapters, chapterAt(s.chapters, chapter.time)));
}

function changeChapter(s, step) {
  if (!s.chapters.length) {
    s.ui.flash('No chapters');
    return;
  }
  const chapter = stepChapter(s.chapters, s.position, step);
  if (chapter) goToChapter(s, chapter);
  else s.ui.flash(step > 0 ? 'No next chapter' : 'No earlier chapter');
}

async function setMarker(s, mark) {
  if (s.loading || s.item?.season == null) return;
  const fileId = s.item.file_id;
  // Said first: the new segments can arrive before the answer does.
  noteMarking(s.memory);
  try {
    await api.playerSetMarker(fileId, mark);
  } catch (error) {
    toastError(error);
    return;
  }
  if (session === s && s.item?.file_id === fileId) s.ui.flash(MARKED[mark]);
}

function setBackgroundInert(inert) {
  for (const id of ['app', 'topbar']) document.getElementById(id).inert = inert;
}

/** Removes the player. `settled` resolves once Rust has saved the progress. */
function teardown(s, settled = Promise.resolve()) {
  if (session !== s) return;
  session = null;
  state.playing = false;
  windowRestored = run(restoreWindow(s));
  s.ui.destroy();
  document.documentElement.classList.remove('playing', 'player-open');
  setBackgroundInert(false);
  if (s.returnFocus?.isConnected) s.returnFocus.focus({ preventScroll: true });
  settled.finally(onClosed);
}

export function closePlayer() {
  const s = session;
  if (!s) return;
  const held = flushSenders(s);
  const closed = held
    ? held.then(() => {
        // A player opened meanwhile replaces this one by itself.
        if (!session) return api.playerClose();
        return null;
      })
    : api.playerClose();
  teardown(s, run(closed));
}

async function escape(s) {
  if (s.ui.closeMenu() || s.ui.panel.close()) return;
  let wasFullscreen = false;
  try {
    wasFullscreen = await api.playerExitFullscreen();
  } catch (error) {
    toastError(error);
  }
  if (!wasFullscreen && session === s) closePlayer();
}

function togglePause(s) {
  if (s.embedded) s.ui.pulse(s.status === 'paused' || s.ended ? 'play' : 'pause');
  run(api.playerTogglePause());
}
const toggleMute = () => run(api.playerToggleMute());
const toggleFullscreen = () => run(api.playerToggleFullscreen());

function seekBy(s, seconds) {
  run(api.playerSeek(seconds, true));
  // The ten second icons say it all; longer jumps are spelled out.
  if (Math.abs(seconds) === 10) s.ui.pulse(seconds > 0 ? 'skip' : 'rewind');
  else s.ui.flash(`${seconds > 0 ? '+' : '−'}${Math.abs(seconds)} s`);
}

function setVolume(s, volume) {
  sound.volume = Math.min(100, Math.max(0, Math.round(volume)));
  s.ui.status();
  run(api.playerSetVolume(sound.volume));
}

function loadSubtitle(s) {
  if (s.loading || !s.item) return;
  run(api.playerAddSubtitle(s.item.file_id));
}

function selectTrack(s, kind, track) {
  // While another file loads, the list on screen belongs to neither.
  if (s.loading || !s.item) return;
  const list = s.tracks[kind];
  // Shown at once so that cycling quickly steps on; Rust sends the real list.
  list.forEach((t) => {
    t.selected = t.id === track?.id;
  });
  s.ui.tracks();
  const audio = kind === 'audio';
  const fileId = s.item.file_id;
  run(
    audio
      ? api.playerSetAudio(fileId, track.id)
      : api.playerSetSubtitle(fileId, track?.id ?? null),
  );
  s.ui.flash(`${audio ? 'Audio' : 'Subtitles'}: ${track ? trackLabel(track) : 'Off'}`);
}

/** Subtitles cycle through "off" as well; audio does not. */
function cycleTrack(s, kind) {
  const list = s.tracks[kind];
  const choices = kind === 'subtitles' ? [null, ...list] : list;
  if (choices.length < 2) {
    s.ui.flash(kind === 'subtitles' ? 'No subtitles' : 'No other audio tracks');
    return;
  }
  const current = choices.findIndex((t) => (t ? t.selected : !list.some((x) => x.selected)));
  selectTrack(s, kind, choices[(current + 1) % choices.length]);
}

export function playerKey(event) {
  const s = session;
  if (!s) return;
  if (isBackShortcut(event)) {
    event.preventDefault();
    closePlayer();
    return;
  }
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;

  if (key === 'Escape') {
    event.preventDefault();
    if (!event.repeat) escape(s);
    return;
  }
  if (key === 'Tab') {
    s.ui.wake();
    return;
  }
  if (key === 'Enter') {
    // A focused button handles Enter itself.
    const onButton = [event.target, document.activeElement].some((el) => el?.closest?.('button'));
    if (onButton || s.ui.panel.isOpen()) return;
    event.preventDefault();
    if (event.repeat) return;
    if (s.ui.skip.visible()) s.ui.skip.take();
    else if (!s.loading) toggleFullscreen();
    return;
  }
  if (s.ui.menuKey(event) || s.ui.panel.handleKey(event)) return;

  const step = event.shiftKey ? 60 : 10;
  const actions = {
    ' ': () => togglePause(s),
    ArrowLeft: () => seekBy(s, -step),
    ArrowRight: () => seekBy(s, step),
    ArrowUp: () => {
      setVolume(s, sound.volume + VOLUME_STEP);
      s.ui.flash(`Volume ${sound.volume}%`);
    },
    ArrowDown: () => {
      setVolume(s, sound.volume - VOLUME_STEP);
      s.ui.flash(`Volume ${sound.volume}%`);
    },
    m: toggleMute,
    f: toggleFullscreen,
    s: () => cycleTrack(s, 'subtitles'),
    a: () => cycleTrack(s, 'audio'),
    n: () => playNext(s),
    z: () => stepSync(s, event.shiftKey ? 'audio' : 'sub', -1),
    x: () => stepSync(s, event.shiftKey ? 'audio' : 'sub', 1),
    '[': () => changeChapter(s, -1),
    ']': () => changeChapter(s, 1),
    e: () => s.ui.toggleEpisodes(),
  };
  const action = actions[key];
  if (!action) return;
  event.preventDefault();
  // Holding a key may keep seeking, syncing or changing volume, but not
  // toggle things.
  if (event.repeat && !(key.startsWith('Arrow') || key === 'z' || key === 'x')) return;
  if (!s.loading) action();
}

/** The Playback menu. Returns whether the command was one of its items. */
export function playerCommand(id) {
  const s = session;
  if (!s) return false;
  const actions = {
    play_pause: () => togglePause(s),
    skip_back: () => seekBy(s, -10),
    skip_forward: () => seekBy(s, 10),
    next_episode: () => playNext(s),
    volume_up: () => {
      setVolume(s, sound.volume + VOLUME_STEP);
      s.ui.flash(`Volume ${sound.volume}%`);
    },
    volume_down: () => {
      setVolume(s, sound.volume - VOLUME_STEP);
      s.ui.flash(`Volume ${sound.volume}%`);
    },
    mute: toggleMute,
    next_subtitle: () => cycleTrack(s, 'subtitles'),
    next_audio: () => cycleTrack(s, 'audio'),
    load_subtitle: () => loadSubtitle(s),
    prev_chapter: () => changeChapter(s, -1),
    next_chapter: () => changeChapter(s, 1),
    episodes: () => s.ui.toggleEpisodes(),
    close_player: closePlayer,
  };
  const action = actions[id];
  if (!action) return false;
  if (!s.loading || id === 'close_player') action();
  return true;
}
