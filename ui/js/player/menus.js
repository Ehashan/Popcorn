// The pop-up menu above the controls. One box shows one view at a time.

import { formatTime, h, icon } from '../dom.js';
import { chapterAt, chapterName } from './seek-bar.js';
import { trackLabel } from './labels.js';

/** `checked` is null for an action rather than a choice. `key` keeps focus. */
export function menuItem(label, checked, onClick, key, { iconName, detail } = {}) {
  return h(
    'button',
    {
      type: 'button',
      class: 'menu-item',
      role: checked === null ? 'menuitem' : 'menuitemradio',
      'aria-checked': checked === null ? null : String(checked),
      dataset: { menuKey: key },
      onClick,
    },
    icon(iconName ?? (checked === null ? 'plus' : 'check')),
    h('span', { class: 'menu-label', text: label }),
    detail && h('span', { class: 'menu-detail', text: detail }),
  );
}

/** A correction as it is read: "+0.3 s". */
export function formatDelay(seconds) {
  const tenths = Math.round(seconds * 10);
  const sign = tenths > 0 ? '+' : tenths < 0 ? '−' : '';
  return `${sign}${(Math.abs(tenths) / 10).toFixed(1)} s`;
}

/**
 * The menu host. `views` maps a name to `(menu) => ({ title, items, empty })`,
 * where `items` are elements, `empty` is the text for none, and `menu` has
 * `show(name, focusKey)` (switch to another view in the same box) and
 * `close()`. `onOpen` is called when the box opens.
 */
export function createMenus({ views, onOpen }) {
  /** `{ name, view, opener }` while open. `name` is the opener's own view. */
  let open = null;
  const el = h('div', { class: 'menu', role: 'menu', hidden: true });

  const byKey = (key) => el.querySelector(`[data-menu-key="${key}"]`);

  function render() {
    if (!open) return;
    const focused = el.contains(document.activeElement)
      ? document.activeElement.dataset.menuKey
      : null;
    const scroll = el.scrollTop;
    const { title, items, empty } = views[open.view]({ show, close });
    el.dataset.view = open.view;
    el.setAttribute('aria-label', title);
    el.replaceChildren(
      h('p', { class: 'menu-title', text: title }),
      ...(items.length ? items : [h('p', { class: 'muted menu-title', text: empty })]),
    );
    el.scrollTop = scroll;
    if (focused) byKey(focused)?.focus({ preventScroll: true });
  }
  function focusCurrent() {
    (el.querySelector('[aria-checked="true"]') ?? el.querySelector('button'))?.focus();
  }
  function show(view, focusKey) {
    if (!open) return;
    open.view = view;
    el.scrollTop = 0;
    render();
    const wanted = focusKey && byKey(focusKey);
    if (wanted) wanted.focus();
    else focusCurrent();
  }
  /** Opens the view of this name, or closes it if its opener is used again. */
  function toggle(name, opener) {
    const reopen = open?.name !== name;
    close();
    if (!reopen) return;
    open = { name, view: name, opener };
    opener.setAttribute('aria-expanded', 'true');
    el.hidden = false;
    el.scrollTop = 0;
    render();
    focusCurrent();
    onOpen();
  }
  /** Returns whether a menu was open. */
  function close() {
    if (!open) return false;
    const { opener } = open;
    const hadFocus = el.contains(document.activeElement);
    open = null;
    el.hidden = true;
    opener.setAttribute('aria-expanded', 'false');
    if (hadFocus) opener.focus({ preventScroll: true });
    return true;
  }
  /** Up and down move through an open menu instead of changing the volume. */
  function handleKey(event) {
    if (!open || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return false;
    event.preventDefault();
    const items = [...el.querySelectorAll('button')];
    const index = items.indexOf(document.activeElement);
    const step = event.key === 'ArrowDown' ? 1 : -1;
    items[(index + step + items.length) % items.length]?.focus();
    return true;
  }

  return {
    el,
    toggle,
    close,
    render,
    handleKey,
    isOpen: () => open !== null,
    /** The view on screen, or null. */
    view: () => open?.view ?? null,
    destroy: () => {
      open = null;
      el.replaceChildren();
    },
  };
}

/** "Subtitle delay: − 0.0 s + Reset". */
function syncRow(kind, label, { value, step, reset }) {
  const button = (key, text, name, onClick, off = false) =>
    h('button', {
      type: 'button',
      class: `menu-step${key === 'reset' ? ' menu-reset' : ''}`,
      role: 'menuitem',
      title: name,
      'aria-label': name,
      // Not `disabled`, which would drop the focus.
      'aria-disabled': off ? 'true' : null,
      dataset: { menuKey: `sync-${key}` },
      text,
      onClick,
    });
  const seconds = value(kind);
  const lower = label.toLowerCase();
  return h(
    'div',
    { class: 'menu-sync', role: 'group', 'aria-label': label },
    h('span', { class: 'menu-sync-label', text: label }),
    button('minus', '−', `Decrease ${lower} (${kind === 'sub' ? 'Z' : 'Shift+Z'})`, () =>
      step(kind, -1),
    ),
    h('output', { class: 'menu-sync-value', text: formatDelay(seconds) }),
    button('plus', '+', `Increase ${lower} (${kind === 'sub' ? 'X' : 'Shift+X'})`, () =>
      step(kind, 1),
    ),
    button(
      'reset',
      'Reset',
      `Reset ${lower}`,
      () => reset(kind),
      Math.round(seconds * 10) === 0,
    ),
  );
}

/**
 * The audio and subtitle views. `tracks()` returns the current lists,
 * `onSelect(kind, track)` gets null for "subtitles off". `sync` is
 * `{ value(kind), step(kind, direction), reset(kind) }` with the kinds
 * "sub" and "audio".
 */
export function trackViews({ tracks, onSelect, onLoadSubtitle, sync }) {
  const choices = (kind, menu) =>
    tracks()[kind].map((track) =>
      menuItem(
        trackLabel(track),
        track.selected,
        () => {
          onSelect(kind, track);
          menu.close();
        },
        `track-${track.id}`,
      ),
    );
  return {
    audio: (menu) => {
      const items = choices('audio', menu);
      if (items.length) items.push(h('hr'), syncRow('audio', 'Audio delay', sync));
      return { title: 'Audio', items, empty: 'No tracks' };
    },
    subtitles: (menu) => {
      const selected = tracks().subtitles.some((t) => t.selected);
      const off = menuItem(
        'Off',
        !selected,
        () => {
          onSelect('subtitles', null);
          menu.close();
        },
        'off',
      );
      const style = menuItem('Subtitle style…', null, () => menu.show('subtitleStyle'), 'style', {
        iconName: 'forward',
      });
      const load = menuItem(
        'Load subtitle file…',
        null,
        () => {
          menu.close();
          onLoadSubtitle();
        },
        'load',
      );
      return {
        title: 'Subtitles',
        items: [
          off,
          ...choices('subtitles', menu),
          h('hr'),
          selected && syncRow('sub', 'Subtitle delay', sync),
          style,
          load,
        ].filter(Boolean),
      };
    },
  };
}

/**
 * The subtitle style sub-view. `controls()` returns `{ el }` showing the
 * current style; `isPicture()` says whether the subtitle on screen is one.
 */
export function styleView({ controls, isPicture }) {
  return (menu) => ({
    title: 'Subtitle style',
    items: [
      menuItem('Back to subtitles', null, () => menu.show('subtitles', 'style'), 'back', {
        iconName: 'back',
      }),
      isPicture() &&
        h('p', {
          class: 'menu-note',
          text: 'This subtitle track is made of pictures, so its color and background cannot be changed.',
        }),
      controls().el,
    ].filter(Boolean),
  });
}

/** `chapters()` and `position()` describe what is playing. */
export function chapterView({ chapters, position, onPick }) {
  return (menu) => {
    const list = chapters();
    // A seek may land a moment early, so the chapter just picked is current.
    const current = chapterAt(list, position() + 0.5);
    return {
      title: 'Chapters',
      empty: 'No chapters',
      items: list.map((chapter, index) =>
        menuItem(
          chapterName(list, index),
          index === current,
          () => {
            onPick(chapter);
            menu.close();
          },
          `chapter-${index}`,
          { detail: formatTime(chapter.time) },
        ),
      ),
    };
  };
}

/** Marking the intro and credits of a season by hand. */
export function markerView({ segments, onMark }) {
  return (menu) => {
    const { intro, credits } = segments();
    const found = [
      intro
        ? `Intro: ${formatTime(intro.start)} to ${formatTime(intro.end)}`
        : 'Intro: not known',
      credits ? `Credits: from ${formatTime(credits.start)}` : 'Credits: not known',
    ];
    const item = (label, mark, iconName) =>
      menuItem(
        label,
        null,
        () => {
          menu.close();
          onMark(mark);
        },
        `mark-${mark}`,
        { iconName },
      );
    return {
      title: 'Intro and credits',
      items: [
        h(
          'p',
          { class: 'menu-note' },
          found.map((text) => h('span', { text })),
        ),
        item('Intro starts here', 'intro_start', 'flag'),
        item('Intro ends here', 'intro_end', 'flag'),
        item('Credits start here', 'credits_start', 'flag'),
        h('hr'),
        item('Clear my marks', 'clear', 'close'),
        h('p', { class: 'menu-note', text: 'Marks apply to every episode of this season.' }),
      ],
    };
  };
}
