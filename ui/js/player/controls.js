// The overlay drawn over the video: it puts the parts together and decides
// when the controls show.

import { subtitleStyleControls } from '../components/subtitle-style.js';
import { button, episodeCode, formatTime, h, icon, iconButton } from '../dom.js';
import { createEpisodePanel } from './episode-panel.js';
import { chapterView, createMenus, markerView, styleView, trackViews } from './menus.js';
import { createNextCard } from './next-card.js';
import { createPreviews } from './previews.js';
import { chapterAt, createSeekBar } from './seek-bar.js';
import { createSkip } from './skip.js';

const IDLE_MS = 3000;

/**
 * Builds the overlay for session `s`. `sound` is the live `{ volume, muted }`.
 * `actions` is everything the overlay can ask for; see `views/player.js`.
 */
export function buildUi(s, { sound, actions }) {
  let idleTimer;
  let flashTimer;
  /** The part the pointer rests on, if any. */
  let hovered = null;
  let pointer = '';
  /** What mpv was last told, as a share of the height; null forces a send. */
  let lift = null;
  let shownStatus = '';
  /** Built when the style view is first opened. */
  let styleControls = null;
  /** The chapter last painted, to keep an open chapter list current. */
  let shownChapter = -1;
  const listeners = new AbortController();
  const listen = (target, type, handler) =>
    target.addEventListener(type, handler, { signal: listeners.signal });

  const title = h('span', { class: 'p-title' });
  const subtitle = h('span', { class: 'p-subtitle' });
  const back = iconButton('back', 'Back (Esc)', { onClick: actions.close });

  const seek = createSeekBar({
    duration: () => s.duration,
    chapters: () => s.chapters,
    enabled: () => !s.loading,
    onScrub: () => time(),
    onSeek: (seconds) => {
      s.position = seconds;
      time();
      actions.seekTo(seconds);
    },
  });
  const previews = createPreviews({
    fileId: () => (s.loading ? null : (s.item?.file_id ?? null)),
    duration: () => s.duration,
    enabled: () =>
      s.embedded === true && !s.loading && s.status !== 'buffering' && s.prefs.seek_previews,
    request: actions.requestPreview,
    onPaint: () => seek.reposition(),
  });
  seek.attachPreview(previews);
  const elapsed = h('b');
  const total = h('span');
  const clock = h('span', { class: 'p-time' }, elapsed, ' / ', total);

  const playButton = iconButton('play', 'Play or pause (Space)', {
    class: 'big',
    onClick: actions.togglePause,
  });
  const rewindButton = iconButton('rewind', 'Back 10 seconds', {
    class: 'p-rew',
    onClick: () => actions.seekBy(-10),
  });
  const forwardButton = iconButton('skip', 'Forward 10 seconds', {
    class: 'p-fwd',
    onClick: () => actions.seekBy(10),
  });
  const nextButton = iconButton('next', 'Next episode (N)', { onClick: actions.playNext });
  const muteButton = iconButton('volume', 'Mute (M)', { onClick: actions.toggleMute });
  const volume = h('input', {
    type: 'range',
    min: '0',
    max: '100',
    'aria-label': 'Volume',
    onInput: () => actions.setVolume(Number(volume.value)),
  });
  /** A button that opens one of the menus. The panel and a menu never share the screen. */
  const menuButton = (iconName, label, view, props = {}) => {
    const opener = iconButton(iconName, label, {
      ...props,
      'aria-haspopup': 'menu',
      'aria-expanded': 'false',
      onClick: () => {
        panel.close();
        menus.toggle(view, opener);
      },
    });
    return opener;
  };
  const audioButton = menuButton('audio', 'Audio track (A)', 'audio');
  const subtitleButton = menuButton('subtitles', 'Subtitles (S)', 'subtitles');
  const chaptersButton = menuButton('chapters', 'Chapters', 'chapters', { hidden: true });
  const markersButton = menuButton('flag', 'Intro and credits', 'markers', { hidden: true });
  const episodesButton = iconButton('episodes', 'Episodes (E)', {
    hidden: true,
    'aria-expanded': 'false',
    onClick: () => panel.toggle(),
  });
  const fullscreenButton = iconButton('fullscreen', 'Fullscreen (F)', {
    onClick: actions.toggleFullscreen,
  });
  function currentStyleControls() {
    if (!styleControls) {
      styleControls = subtitleStyleControls({
        style: s.prefs.subtitle_style,
        onChange: actions.setStyle,
      });
    } else {
      styleControls.set(s.prefs.subtitle_style);
    }
    return styleControls;
  }
  const menus = createMenus({
    views: {
      ...trackViews({
        tracks: () => s.tracks,
        onSelect: actions.selectTrack,
        onLoadSubtitle: actions.loadSubtitle,
        sync: {
          value: (kind) => s.sync[`${kind}_delay`],
          step: actions.stepSync,
          reset: actions.resetSync,
        },
      }),
      subtitleStyle: styleView({
        controls: currentStyleControls,
        isPicture: () => s.tracks.subtitles.some((t) => t.selected && t.image),
      }),
      chapters: chapterView({
        chapters: () => s.chapters,
        position: () => s.position,
        onPick: actions.pickChapter,
      }),
      markers: markerView({ segments: () => s.segments, onMark: actions.mark }),
    },
    onOpen: () => wake(),
  });

  const top = h(
    'div',
    { class: 'p-ui p-top', 'data-tauri-drag-region': '' },
    back,
    h('div', {}, title, subtitle),
  );
  const controls = h(
    'div',
    { class: 'p-controls' },
    playButton,
    rewindButton,
    forwardButton,
    h('div', { class: 'vol' }, muteButton, volume),
    clock,
    h('span', { class: 'spacer' }),
    nextButton,
    episodesButton,
    chaptersButton,
    markersButton,
    subtitleButton,
    audioButton,
    fullscreenButton,
  );
  const bottom = h('div', { class: 'p-ui p-bottom' }, seek.el, controls);

  const spinner = h('div', { class: 'p-spinner', role: 'status', 'aria-label': 'Loading' });
  const flashBox = h('div', { class: 'p-flash', role: 'status', hidden: true });
  const pulseBox = h('div', { class: 'p-pulse', 'aria-hidden': 'true' });

  const refocus = () => el.focus({ preventScroll: true });
  /** A part that goes away under the pointer never reports that it left. */
  const release = () => {
    hovered = null;
  };
  /** A part that hid itself, as popups do, holds nothing either. */
  const overControls = () => hovered !== null && !hovered.closest('[hidden]');
  const next = createNextCard({
    session: s,
    onPlay: () => {
      release();
      actions.playFromCard();
    },
    onDismiss: () => {
      release();
      refocus();
      actions.dismissCard();
    },
    refocus,
  });
  const skip = createSkip({
    onSkip: (segment) => {
      release();
      actions.skip(segment);
    },
    onUndo: (from) => {
      release();
      actions.undoSkip(from);
    },
    refocus,
  });
  const panel = createEpisodePanel({
    session: s,
    onPlay: actions.playEpisode,
    onOpenChange: panelChanged,
  });

  function panelChanged(open) {
    episodesButton.setAttribute('aria-expanded', String(open));
    el.classList.toggle('panel-open', open);
    if (open) {
      menus.close();
      wake();
      return;
    }
    release();
    // The focus goes back to the button, unless it has already moved on.
    const focused = document.activeElement;
    if (panel.el.contains(focused) || focused === document.body) {
      const usable = !episodesButton.hidden && !el.classList.contains('idle');
      (usable ? episodesButton : el).focus({ preventScroll: true });
    }
    hideLater();
  }

  const externalTitle = h('p', { class: 'muted' });
  const external = h(
    'div',
    { class: 'player-external', hidden: true },
    h('h2', { text: 'Playing in a separate window' }),
    externalTitle,
    button('Stop', { variant: 'btn-play', onClick: actions.close }),
  );

  const surface = h('div', {
    class: 'player-surface',
    onClick: () => {
      // A click on the video first closes whatever is open.
      const menu = menus.close();
      const side = panel.close();
      if (!menu && !side && s.embedded) actions.togglePause();
    },
    onDblclick: () => {
      if (s.embedded) actions.toggleFullscreen();
    },
  });

  const el = h(
    'div',
    // Controls over video stay dark in either theme.
    { class: 'player theme-dark', tabIndex: -1, role: 'region', 'aria-label': 'Video player' },
    surface,
    // Keeps the window draggable by its top edge.
    h('div', { class: 'player-drag', 'data-tauri-drag-region': '' }),
    external,
    spinner,
    pulseBox,
    flashBox,
    top,
    bottom,
    next.el,
    skip.el,
    panel.el,
    menus.el,
  );

  // The controls stay while they are in use, while loading and at the end.
  // A pause alone does not keep them: like other Mac players, they go once
  // the mouse rests.
  const pinned = () =>
    menus.isOpen() ||
    panel.isOpen() ||
    seek.scrubPosition() !== null ||
    overControls() ||
    s.loading ||
    s.ended;

  /** Keeps subtitles above the controls while they are shown. */
  function liftSubtitles() {
    if (s.embedded !== true || s.loading) return;
    const height = el.clientHeight;
    const shown = !el.classList.contains('idle') && height > 0;
    const covered = shown ? height - seek.el.getBoundingClientRect().top : 0;
    // Rounded, so that small layout changes do not each cost a call.
    const share = Math.round((Math.max(0, covered) / (height || 1)) * 200) / 200;
    if (share === lift) return;
    lift = share;
    actions.liftSubtitles(share);
  }

  function hide() {
    clearTimeout(idleTimer);
    if (pinned()) {
      hideLater();
      return;
    }
    el.classList.add('idle');
    skip.setIdle(true);
    liftSubtitles();
    // A hidden control must not keep the focus.
    if (top.contains(document.activeElement) || bottom.contains(document.activeElement)) {
      el.focus({ preventScroll: true });
    }
  }
  function hideLater() {
    clearTimeout(idleTimer);
    idleTimer = setTimeout(hide, IDLE_MS);
  }
  function wake() {
    el.classList.remove('idle');
    skip.setIdle(false);
    liftSubtitles();
    hideLater();
  }
  listen(window, 'resize', () => {
    lift = null;
    liftSubtitles();
  });
  listen(el, 'pointermove', (event) => {
    // WebKit also reports a move when only the content under the cursor changes.
    const position = `${event.screenX},${event.screenY}`;
    if (position === pointer) return;
    pointer = position;
    wake();
  });
  listen(el, 'pointerdown', wake);
  // Leaving the window hides the controls at once, as in QuickTime.
  listen(el, 'pointerleave', () => {
    release();
    if (seek.scrubPosition() === null) hide();
  });
  listen(el, 'focusin', (event) => {
    if (event.target !== el) wake();
  });
  // Only the controls themselves count, not the shaded space around them, or
  // a mouse resting low on the video would keep them forever.
  for (const part of [back, seek.el, controls, menus.el, next.el, ...skip.parts, panel.el]) {
    listen(part, 'pointerenter', () => {
      hovered = part;
    });
    listen(part, 'pointerleave', () => {
      release();
    });
  }

  function time() {
    const position = seek.scrubPosition() ?? s.position;
    seek.paint(position);
    elapsed.textContent = formatTime(position);
    total.textContent = formatTime(s.duration);
    const chapter = chapterAt(s.chapters, s.position);
    if (chapter !== shownChapter) {
      shownChapter = chapter;
      if (menus.view() === 'chapters') menus.render();
    }
  }

  /** The chapter list arrived, or went with its file. */
  function chapters() {
    chaptersButton.hidden = !s.chapters.length;
    if (!s.chapters.length && menus.view() === 'chapters') menus.close();
    else if (menus.view() === 'chapters') menus.render();
    time();
  }

  function segments() {
    if (menus.view() === 'markers') menus.render();
  }

  /** Forgets what was drawn for the file being left. */
  function resetFile() {
    next.reset();
    skip.reset();
    previews.reset();
    shownChapter = -1;
  }

  let shownPlayIcon = '';
  let shownVolumeIcon = '';
  function status() {
    const playIcon = s.status === 'paused' || s.ended ? 'play' : 'pause';
    if (playIcon !== shownPlayIcon) {
      shownPlayIcon = playIcon;
      playButton.replaceChildren(icon(playIcon));
    }
    const volumeIcon = sound.muted || sound.volume === 0 ? 'muted' : 'volume';
    if (volumeIcon !== shownVolumeIcon) {
      shownVolumeIcon = volumeIcon;
      muteButton.replaceChildren(icon(volumeIcon));
    }
    muteButton.setAttribute('aria-label', sound.muted ? 'Unmute (M)' : 'Mute (M)');
    muteButton.setAttribute('aria-pressed', String(sound.muted));
    volume.value = String(sound.volume);
    volume.style.setProperty('--level', `${sound.volume}%`);
    spinner.hidden = !(s.loading || (s.status === 'buffering' && s.embedded && !s.ended));
    // Pausing shows the controls; they hide again once the mouse rests.
    const shown = s.ended ? 'ended' : s.status;
    if (shown !== shownStatus) {
      shownStatus = shown;
      if (shown === 'paused' || shown === 'ended') wake();
    }
  }

  /** Redraws everything for a new file, or while one is loading. */
  function reset() {
    menus.close();
    seek.reset();
    const { item } = s;
    title.textContent = item?.title ?? '';
    const episode =
      item?.season == null
        ? []
        : [episodeCode(item.season, item.episode), item.episode_name].filter(Boolean);
    subtitle.textContent = episode.join(' · ');
    externalTitle.textContent = [item?.title, ...episode].filter(Boolean).join(' · ');
    nextButton.hidden = !item?.next;
    const episodic = item?.season != null;
    episodesButton.hidden = !episodic;
    markersButton.hidden = !episodic;
    const separate = s.embedded === false;
    el.classList.toggle('external', separate);
    el.classList.toggle('opening', s.embedded === null);
    external.hidden = !separate;
    bottom.hidden = separate;
    // A new file has a new mpv core, with the default margin.
    lift = null;
    liftSubtitles();
    chapters();
    status();
    panel.reset();
  }

  function flash(text) {
    if (s.embedded === false) return;
    flashBox.textContent = text;
    flashBox.hidden = false;
    clearTimeout(flashTimer);
    flashTimer = setTimeout(() => {
      flashBox.hidden = true;
    }, 1200);
  }

  function pulse(name) {
    pulseBox.replaceChildren(icon(name));
    pulseBox.classList.remove('show');
    void pulseBox.offsetWidth;
    pulseBox.classList.add('show');
  }

  return {
    el,
    next,
    skip,
    panel,
    reset,
    resetFile,
    time,
    status,
    chapters,
    segments,
    tracks: menus.render,
    toggleEpisodes: () => {
      if (episodesButton.hidden || s.embedded !== true) return;
      wake();
      panel.toggle();
    },
    wake,
    flash,
    pulse,
    closeMenu: menus.close,
    menuKey: menus.handleKey,
    destroy: () => {
      clearTimeout(idleTimer);
      clearTimeout(flashTimer);
      listeners.abort();
      seek.destroy();
      previews.destroy();
      menus.destroy();
      next.destroy();
      skip.destroy();
      panel.destroy();
      styleControls = null;
      el.remove();
    },
  };
}
