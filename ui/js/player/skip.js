// Skipping the intro and the credits, and when the next episode is offered.
//
// `decide` holds every rule and touches nothing on screen, so it can be tested
// on its own. `createSkip` is the button and the "Undo" message.

import { button, h } from '../dom.js';

/** Without known credits, the next episode is offered this close to the end. */
export const CARD_WINDOW_SECS = 15;
/** Shorter files get no card, like they get no intro or credits. */
const MIN_CARD_DURATION = 60;
/** The next episode's picture is fetched this long before the card. */
const PRELOAD_SECS = 20;
/**
 * Right after a switch, a position from the previous file may still arrive. One
 * near the end is only trusted once playback has been seen earlier in the
 * file, or after this long.
 */
const SETTLE_MS = 3000;
/** Two reports this close together, going forward, are real playback. */
const STEADY_SECS = 2;
/** A seek may land a moment before the time it asked for. */
const LANDING_SECS = 0.5;
/** How long old positions may keep arriving after a skip was asked for. */
const JUMP_MS = 1500;
/** The button stays this long even while the controls are hidden. */
const FRESH_MS = 8000;
const UNDO_MS = 6000;

/** What is remembered about the file being played. */
export function newMemory() {
  return {
    openedAt: 0,
    /** The last reported position. */
    last: null,
    /** The last position that two reports in a row agreed on. */
    steady: null,
    /** Playback has been seen before the end of the file. */
    armed: false,
    /** Segments that may no longer be skipped by themselves. */
    used: { intro: false, credits: false },
    /** `{ kind, to, until }` while a skip is on its way. */
    jump: null,
    /** The user chose to watch on: no card and no autoplay for this file. */
    dismissed: false,
  };
}

/** The user (or we) asked to jump past `kind`. */
export function noteSkip(memory, kind, to, now) {
  memory.used[kind] = true;
  memory.jump = { kind, to, until: now + JUMP_MS };
}

/** "Undo" goes back into the segment, which must not skip it again. */
export function noteUndo(memory) {
  memory.jump = null;
}

/** Marking by hand moves segments under the viewer, so nothing jumps by itself. */
export function noteMarking(memory) {
  memory.used.intro = true;
  memory.used.credits = true;
}

const inside = (span, position) =>
  Boolean(span) && position >= span.start && position < span.end - LANDING_SECS;

/** Where the card comes in, or null when this file never gets one. */
function cardStart(segments, duration) {
  const { credits, scene_after: scene } = segments;
  if (credits && !scene) return credits.start;
  const late = duration - CARD_WINDOW_SECS;
  // After a scene: never on top of the "Skip Credits" button.
  return credits ? Math.max(late, credits.end - LANDING_SECS) : late;
}

/** Notes where playback has been. Returns whether this report is steady. */
function sample(memory, { position, duration, segments }) {
  const steady =
    memory.last !== null && position >= memory.last && position - memory.last <= STEADY_SECS;
  memory.last = position;
  const spans = { intro: segments.intro, credits: segments.credits };
  // Going back past something already reached is the user's choice.
  if (memory.steady !== null && position < memory.steady - STEADY_SECS) {
    for (const [kind, span] of Object.entries(spans)) {
      if (span && memory.steady >= span.start) memory.used[kind] = true;
    }
    memory.steady = position;
  }
  if (!steady) return false;
  memory.steady = position;
  for (const [kind, span] of Object.entries(spans)) {
    if (span && position >= span.end - LANDING_SECS) memory.used[kind] = true;
  }
  const endZone = Math.min(duration - CARD_WINDOW_SECS, segments.credits?.start ?? Infinity);
  if (position < endZone) memory.armed = true;
  return true;
}

/**
 * What to show and do at `position`.
 *
 * Input: `{ position, duration, segments, prefs, hasNext, paused, ended, now }`.
 * `fresh` is true for a new position report; only those are remembered and only
 * they may skip by themselves. Returns:
 *   skip     null or `{ kind: 'intro'|'credits', to }`
 *   card     null or `{ left, total, afterScene }`
 *   auto     null, `{ type: 'skip', kind, from, to }` or `{ type: 'next' }`
 *   preload  whether the next episode's picture is worth fetching
 */
export function decide(memory, input, fresh = false) {
  const result = { skip: null, card: null, auto: null, preload: false };
  const { position, duration, segments, prefs, hasNext, paused, ended, now } = input;
  if (!(duration > 0) || !Number.isFinite(position)) return result;
  /** Where playback was before this report. */
  const before = memory.steady;
  const steady = fresh && sample(memory, input);
  // The end of a file is reported for one file only, so it is always trusted.
  const settled = ended || memory.armed || now - memory.openedAt >= SETTLE_MS;
  const { intro, credits, scene_after: scene } = segments;

  const { jump } = memory;
  if (jump && (now >= jump.until || position >= jump.to - LANDING_SECS)) memory.jump = null;
  const jumping = (kind) => memory.jump?.kind === kind;

  /** A segment's button, or the jump that happens by itself. */
  function offer(kind, span, mode) {
    if (mode === 'off' || ended || jumping(kind)) return;
    if (mode === 'auto' && !memory.used[kind]) {
      if (steady && !paused) {
        result.auto = { type: 'skip', kind, from: position, to: span.end };
        noteSkip(memory, kind, span.end, now);
      }
      return;
    }
    result.skip = { kind, to: span.end };
  }

  if (inside(intro, position)) offer('intro', intro, prefs.skip_intro);
  if (inside(credits, position) && settled) {
    if (scene) {
      offer('credits', credits, prefs.skip_credits);
    } else if (!hasNext) {
      // Jumping to the end by itself would only cut the film off.
      if (prefs.skip_credits === 'button') offer('credits', credits, 'button');
    }
  }

  if (!hasNext || duration < MIN_CARD_DURATION) return result;
  const start = cardStart(segments, duration);
  result.preload = position >= start - PRELOAD_SECS;
  if (memory.dismissed || !settled || position < start) return result;
  if (scene && inside(credits, position)) return result;
  result.card = {
    left: Math.max(0, duration - position),
    total: Math.max(1, duration - start),
    afterScene: Boolean(scene),
  };
  // With nothing after the credits, skipping them means the next episode. Only
  // playing into them does that: after resuming or jumping into the credits,
  // the card waits like any other.
  const playedIn =
    credits !== null &&
    credits !== undefined &&
    before !== null &&
    before < credits.start &&
    position - before <= STEADY_SECS;
  if (
    prefs.skip_credits === 'auto' &&
    prefs.autoplay_next &&
    playedIn &&
    !scene &&
    !memory.used.credits &&
    steady &&
    !paused &&
    !ended
  ) {
    memory.used.credits = true;
    result.auto = { type: 'next' };
    result.card = null;
  }
  return result;
}

/** Whether leaving now counts the episode as finished. */
export const inCredits = (segments, position) =>
  Boolean(segments.credits) && position >= segments.credits.start;

const LABELS = { intro: 'Skip Intro', credits: 'Skip Credits' };

/**
 * `onSkip(skip)` follows the button, `onUndo(from)` the "Undo" button.
 * `refocus()` takes the focus when a focused button goes away.
 */
export function createSkip({ onSkip, onUndo, refocus }) {
  /** The segment being offered, or null. */
  let current = null;
  /** Newly offered: shown even while the controls are hidden. */
  let fresh = false;
  let idle = false;
  let freshTimer;
  let undoTimer;
  /** Where "Undo" goes back to. */
  let undoFrom = null;

  const action = button(LABELS.intro, {
    icon: 'next',
    class: 'skip-btn',
    title: 'Skip (Enter)',
    onClick: () => take(),
  });
  const actionText = action.querySelector('span');
  const undoText = h('span', { role: 'status' });
  const undo = button('Undo', {
    variant: 'btn-sm',
    onClick: () => {
      const from = undoFrom;
      hideUndo();
      if (from !== null) onUndo(from);
    },
  });
  const undoBox = h('div', { class: 'skip-undo', hidden: true }, undoText, undo);
  action.hidden = true;
  const el = h('div', { class: 'skip-layer' }, action, undoBox);

  const visible = () => !action.hidden;

  function paint() {
    const show = current !== null && (fresh || !idle);
    if (!show && document.activeElement === action) refocus();
    action.hidden = !show;
  }

  /** `skip` is what `decide` returned. */
  function update(skip) {
    if (skip?.kind !== current?.kind) {
      clearTimeout(freshTimer);
      fresh = Boolean(skip);
      if (skip) {
        actionText.textContent = LABELS[skip.kind];
        freshTimer = setTimeout(() => {
          fresh = false;
          paint();
        }, FRESH_MS);
      }
    }
    current = skip;
    paint();
  }

  function take() {
    if (!current) return;
    const skip = current;
    update(null);
    onSkip(skip);
  }

  function hideUndo() {
    clearTimeout(undoTimer);
    if (undoBox.contains(document.activeElement)) refocus();
    undoBox.hidden = true;
    undoFrom = null;
  }

  function showUndo(kind, from) {
    hideUndo();
    undoFrom = from;
    undoText.textContent = `Skipped ${kind}`;
    undoBox.hidden = false;
    undoTimer = setTimeout(hideUndo, UNDO_MS);
  }

  function reset() {
    update(null);
    hideUndo();
  }

  return {
    el,
    /** The parts the pointer can rest on. */
    parts: [action, undoBox],
    update,
    take,
    showUndo,
    visible,
    setIdle: (value) => {
      idle = value;
      paint();
    },
    reset,
    destroy: () => {
      clearTimeout(freshTimer);
      clearTimeout(undoTimer);
      current = null;
      undoFrom = null;
    },
  };
}
