// The seek bar: a slider that shows the position and chapters, and lets the
// user scrub. Its tooltip holds the preview picture, chapter name and time.

import { formatTime, h } from '../dom.js';

/** Going back within this long of a chapter's start goes to the one before. */
const RESTART_SECS = 3;

/** The index of the chapter that `seconds` is in, or -1 before the first. */
export function chapterAt(chapters, seconds) {
  let index = -1;
  while (index + 1 < chapters.length && chapters[index + 1].time <= seconds) index += 1;
  return index;
}

/** The chapter to jump to for "previous" (-1) or "next" (1), or null. */
export function stepChapter(chapters, position, step) {
  if (step > 0) return chapters.find((c) => c.time > position + 0.5) ?? null;
  const index = chapterAt(chapters, position);
  if (index < 0) return null;
  if (position - chapters[index].time > RESTART_SECS) return chapters[index];
  return chapters[index - 1] ?? chapters[index];
}

export const chapterName = (chapters, index) => chapters[index]?.title || `Chapter ${index + 1}`;

/**
 * `duration()` is the length of the file in seconds, 0 while unknown.
 * `chapters()` is the file's chapter list. `enabled()` says whether a scrub
 * may start. `onScrub()` means the previewed position changed and the clock
 * must be repainted; `onSeek(seconds)` that the user let go there.
 */
export function createSeekBar({ duration, chapters, enabled, onScrub, onSeek }) {
  /** The position under the pointer while dragging, or null. */
  let scrubbing = null;
  /** Where along the bar the tooltip belongs, from 0 to 1. */
  let tipRatio = 0;
  /** What the chapter marks were drawn for. */
  let drawn = { list: null, length: 0 };

  const fill = h('span', { class: 'seek-played' });
  const thumb = h('span', { class: 'seek-thumb' });
  const marks = h('span', { class: 'seek-marks', 'aria-hidden': 'true' });
  const tipName = h('span', { class: 'seek-tip-name', hidden: true });
  const tipTime = h('span', { class: 'seek-tip-time' });
  let tipPreview = null;
  const tooltip = h('span', { class: 'seek-tip', hidden: true }, tipName, tipTime);
  const el = h(
    'div',
    {
      class: 'seek',
      role: 'slider',
      tabIndex: 0,
      'aria-label': 'Seek',
      'aria-valuemin': '0',
    },
    h('span', { class: 'seek-track' }, fill),
    marks,
    thumb,
    tooltip,
  );

  /**
   * Adds the picture, `{ el, show(seconds), hide() }`. It comes after the bar
   * exists, because it asks the bar to reposition the tooltip.
   */
  function attachPreview(preview) {
    tipPreview = preview;
    tooltip.prepend(preview.el);
  }

  /** Draws the marks only when the chapters or the length have changed. */
  function drawMarks(length) {
    const list = chapters();
    if (drawn.list === list && drawn.length === length) return;
    drawn = { list, length };
    marks.replaceChildren(
      ...(length > 0
        ? list
            .filter((c) => c.time > 0 && c.time < length)
            .map((c) => {
              const mark = h('i');
              mark.style.left = `${(c.time / length) * 100}%`;
              return mark;
            })
        : []),
    );
  }

  function paint(position) {
    const length = duration() > 0 ? duration() : 0;
    drawMarks(length);
    const ratio = length > 0 ? Math.min(1, Math.max(0, position / length)) : 0;
    fill.style.transform = `scaleX(${ratio})`;
    thumb.style.left = `${ratio * 100}%`;
    el.setAttribute('aria-valuemax', String(Math.floor(length)));
    el.setAttribute('aria-valuenow', String(Math.floor(position)));
    const index = chapterAt(chapters(), position);
    const where = index < 0 ? '' : `, ${chapterName(chapters(), index)}`;
    el.setAttribute(
      'aria-valuetext',
      `${formatTime(position)} of ${formatTime(length)}${where}`,
    );
  }

  /** Keeps the tooltip over its time and inside the bar. */
  function reposition() {
    if (tooltip.hidden) return;
    const width = el.clientWidth;
    const half = tooltip.offsetWidth / 2;
    tooltip.style.left = `${Math.min(width - half, Math.max(half, tipRatio * width))}px`;
  }

  function timeAt(event) {
    const box = el.getBoundingClientRect();
    const ratio = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
    return { ratio, seconds: ratio * duration() };
  }
  /** Shows the tooltip under the pointer and returns the time there. */
  function hover(event) {
    if (!(duration() > 0)) return null;
    const { ratio, seconds } = timeAt(event);
    tipRatio = ratio;
    tooltip.hidden = false;
    tipTime.textContent = formatTime(seconds);
    const list = chapters();
    const index = chapterAt(list, seconds);
    tipName.hidden = index < 0 || !list[index].title;
    tipName.textContent = tipName.hidden ? '' : list[index].title;
    tipPreview?.show(seconds);
    reposition();
    return seconds;
  }
  function hideTip() {
    tooltip.hidden = true;
    tipPreview?.hide();
  }

  const listeners = new AbortController();
  const on = (type, handler) => el.addEventListener(type, handler, { signal: listeners.signal });
  on('pointerdown', (event) => {
    const seconds = hover(event);
    if (event.button !== 0 || seconds === null || !enabled()) return;
    event.preventDefault();
    el.setPointerCapture(event.pointerId);
    scrubbing = seconds;
    onScrub();
  });
  on('pointermove', (event) => {
    const seconds = hover(event);
    if (scrubbing === null || seconds === null) return;
    scrubbing = seconds;
    onScrub();
  });
  on('pointerup', () => {
    if (scrubbing === null) return;
    const target = scrubbing;
    scrubbing = null;
    onSeek(target);
  });
  on('pointercancel', () => {
    scrubbing = null;
    hideTip();
    onScrub();
  });
  on('pointerleave', () => {
    if (scrubbing === null) hideTip();
  });
  on('lostpointercapture', () => {
    if (!el.matches(':hover')) hideTip();
  });

  /** Ends any scrub, for a new file. */
  function reset() {
    scrubbing = null;
    hideTip();
  }

  return {
    el,
    paint,
    reset,
    reposition,
    attachPreview,
    scrubPosition: () => scrubbing,
    destroy: () => {
      listeners.abort();
      reset();
      marks.replaceChildren();
      drawn = { list: null, length: 0 };
    },
  };
}
