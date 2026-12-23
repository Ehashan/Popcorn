// The "next episode" card. When it shows is decided in `skip.js`; the ring
// follows the real time left, so pausing, buffering and seeking need nothing.

import { fileUrl } from '../api.js';
import { artwork, button, episodeCode, formatRuntime, formatTime, h, icon, svg } from '../dom.js';

const RADIUS = 17;
const LENGTH = 2 * Math.PI * RADIUS;

const pictureOf = (next) => next.still_path ?? next.backdrop_path ?? null;

const countdown = (left) => {
  const seconds = Math.max(1, Math.ceil(left));
  return seconds < 60 ? `${seconds} s` : formatTime(seconds);
};

/**
 * `session` is the live player session, read for `item`. `onPlay` starts the
 * next episode, `onDismiss` follows "Watch credits". `refocus()` takes the
 * focus when the card goes away with it.
 */
export function createNextCard({ session, onPlay, onDismiss, refocus }) {
  /** The picture being fetched ahead of time, kept so it is not dropped. */
  let preloaded = null;

  const status = h('small', { class: 'next-status' });
  const name = h('b');
  const length = h('small');
  const art = h('div', { class: 'next-art' });
  const progress = svg('circle', { class: 'next-ring-left', cx: 20, cy: 20, r: RADIUS });
  progress.style.strokeDasharray = String(LENGTH);
  const ring = h(
    'span',
    { class: 'next-ring', 'aria-hidden': 'true' },
    svg(
      'svg',
      { viewBox: '0 0 40 40' },
      svg('circle', { class: 'next-ring-track', cx: 20, cy: 20, r: RADIUS }),
      progress,
    ),
    icon('play'),
  );
  const watch = button('Watch credits', { variant: 'btn-sm', onClick: () => onDismiss() });
  const el = h(
    'div',
    { class: 'next-card', role: 'group', 'aria-label': 'Next episode', hidden: true },
    h('div', { class: 'next-picture' }, art, ring),
    h('div', { class: 'next-text' }, status, name, length),
    h(
      'div',
      { class: 'next-buttons' },
      button('Play now', { icon: 'play', variant: 'btn-play btn-sm', onClick: () => onPlay() }),
      watch,
    ),
  );

  function fill() {
    const { next, title } = session.item;
    const code = episodeCode(next.season, next.episode);
    const key = String(next.file_id);
    if (art.dataset.file === key) return;
    art.dataset.file = key;
    name.textContent = [code, next.episode_name].filter(Boolean).join('  ');
    length.textContent =
      next.duration > 0 ? formatRuntime(Math.max(1, Math.round(next.duration / 60))) : '';
    length.hidden = !length.textContent;
    art.replaceChildren(
      artwork(pictureOf(next), '', { caption: false, wide: true, seed: `${title} ${code}` }),
    );
  }

  function hide() {
    if (el.hidden) return;
    if (el.contains(document.activeElement)) refocus();
    el.hidden = true;
  }

  /** `card` is what `decide` returned; `autoplay` and `ended` shape the text. */
  function update(card, { autoplay, ended }) {
    if (!card || !session.item?.next) {
      hide();
      return;
    }
    fill();
    const counting = autoplay && !ended;
    const text = counting ? `Next episode in ${countdown(card.left)}` : 'Up next';
    if (status.textContent !== text) status.textContent = text;
    ring.classList.toggle('still', !counting);
    const gone = counting ? 1 - Math.min(1, card.left / card.total) : 0;
    progress.style.strokeDashoffset = String(LENGTH * gone);
    watch.lastChild.textContent = card.afterScene || ended ? 'Keep watching' : 'Watch credits';
    el.hidden = false;
  }

  /** Fetches the picture early so the card does not appear without it. */
  function preload(next) {
    const url = fileUrl(pictureOf(next));
    if (!url || preloaded?.url === url) return;
    const image = new Image();
    image.src = url;
    preloaded = { url, image };
  }

  /** Forgets everything that belongs to the file being played. */
  function reset() {
    hide();
    delete art.dataset.file;
    art.replaceChildren();
    preloaded = null;
  }

  return {
    el,
    update,
    preload,
    reset,
    destroy: reset,
  };
}
