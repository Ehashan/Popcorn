// The subtitle style controls, used in the player's menu and in Settings.
// Only buttons, so that the menu's arrow keys reach every control. A control at
// its limit is marked aria-disabled rather than disabled: a disabled button
// cannot take focus, which would stop the arrow keys there.

import { h } from '../dom.js';

/** Mirrors `SubtitleStyle::default` and its ranges in Rust. */
export const DEFAULT_SUBTITLE_STYLE = Object.freeze({
  size: 100,
  color: 'white',
  background: 'none',
  position: 100,
  restyle_ass: false,
});
const SIZE = { min: 50, max: 200, step: 10 };
/** 100 is the usual place; lower numbers are higher up. */
const POSITION = { min: 50, max: 100, step: 5 };

const COLORS = [
  ['white', 'White'],
  ['yellow', 'Yellow'],
  ['cyan', 'Cyan'],
  ['green', 'Green'],
];
const BACKGROUNDS = [
  ['none', 'None'],
  ['shadow', 'Shadow'],
  ['box', 'Box'],
];

const within = (value, { min, max }) => Math.min(max, Math.max(min, value));
const keys = (name) => ({ menuKey: `style-${name}`, focusKey: `substyle:${name}` });

const row = (label, controls) =>
  h(
    'div',
    { class: 'substyle-row', role: 'group', 'aria-label': label },
    h('span', { class: 'substyle-label', 'aria-hidden': 'true', text: label }),
    h('div', { class: 'substyle-controls' }, controls),
  );

/** `onChange` gets the whole new style each time a control changes it. */
export function subtitleStyleControls({ style, onChange }) {
  let current = { ...DEFAULT_SUBTITLE_STYLE, ...style };
  const painters = [];

  function change(patch) {
    const next = { ...current, ...patch };
    if (Object.keys(next).every((name) => next[name] === current[name])) return;
    current = next;
    paint();
    onChange({ ...current });
  }

  const button = (name, props, ...children) =>
    h('button', { type: 'button', dataset: keys(name), ...props }, children);

  /** A value between two buttons. */
  function stepper(name, field, range, text, down, up) {
    const value = h('output', { class: 'substyle-value', 'aria-live': 'polite' });
    const step = ({ symbol, label, by, suffix }) => {
      const el = button(`${name}-${suffix}`, {
        class: 'substyle-step',
        text: symbol,
        title: label,
        'aria-label': label,
        onClick: () => change({ [field]: within(current[field] + by, range) }),
      });
      painters.push(() => {
        const stuck = within(current[field] + by, range) === current[field];
        el.setAttribute('aria-disabled', String(stuck));
      });
      return el;
    };
    painters.push(() => {
      value.textContent = text(current[field]);
    });
    return [step(down), value, step(up)];
  }

  function choices(field, list, swatch) {
    return list.map(([id, label]) => {
      const el = button(
        `${field}-${id}`,
        {
          class: swatch ? 'substyle-choice substyle-swatch' : 'substyle-choice',
          title: label,
          'aria-label': label,
          onClick: () => change({ [field]: id }),
        },
        swatch ? h('span', { class: `sub-color-${id}`, 'aria-hidden': 'true' }) : label,
      );
      painters.push(() => el.setAttribute('aria-pressed', String(current[field] === id)));
      return el;
    });
  }

  // aria-pressed, not aria-checked: the menu focuses the first checked item
  // when it opens, which must not be this switch at the bottom.
  const restyle = button('restyle', {
    class: 'switch substyle-switch',
    'aria-label': 'Also restyle styled (ASS) subtitles',
    onClick: () => change({ restyle_ass: !current.restyle_ass }),
  });
  painters.push(() => restyle.setAttribute('aria-pressed', String(current.restyle_ass)));

  const el = h(
    'div',
    { class: 'substyle' },
    row(
      'Size',
      stepper(
        'size',
        'size',
        SIZE,
        (size) => `${size}%`,
        { symbol: '−', label: 'Smaller subtitles', by: -SIZE.step, suffix: 'down' },
        { symbol: '+', label: 'Larger subtitles', by: SIZE.step, suffix: 'up' },
      ),
    ),
    row('Color', choices('color', COLORS, true)),
    row('Background', choices('background', BACKGROUNDS, false)),
    row(
      'Position',
      stepper(
        'position',
        'position',
        POSITION,
        (position) => (position >= POSITION.max ? 'Default' : `${POSITION.max - position}% up`),
        { symbol: '↓', label: 'Move subtitles down', by: POSITION.step, suffix: 'down' },
        { symbol: '↑', label: 'Move subtitles up', by: -POSITION.step, suffix: 'up' },
      ),
    ),
    h(
      'div',
      { class: 'substyle-row' },
      h('span', {
        class: 'substyle-label substyle-long',
        'aria-hidden': 'true',
        text: 'Also restyle styled (ASS) subtitles',
      }),
      h('div', { class: 'substyle-controls' }, restyle),
    ),
    h(
      'div',
      { class: 'substyle-row substyle-end' },
      button('reset', {
        class: 'substyle-choice substyle-reset',
        text: 'Reset style',
        onClick: () => change({ ...DEFAULT_SUBTITLE_STYLE }),
      }),
    ),
  );

  function paint() {
    for (const painter of painters) painter();
  }
  paint();

  return {
    el,
    /** Shows another style without reporting a change. */
    set(next) {
      current = { ...DEFAULT_SUBTITLE_STYLE, ...next };
      paint();
    },
  };
}
