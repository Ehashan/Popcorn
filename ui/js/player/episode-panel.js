// The list of a show's episodes, down the right side of the player. Its data is
// loaded when it opens and dropped when it closes.

import { api, errorMessage, listen } from '../api.js';
import {
  episodeCode,
  formatRuntime,
  h,
  icon,
  iconButton,
  progressBar,
  progressRatio,
  resumeAt,
} from '../dom.js';
import { episodeStill, episodeTitle, seasonName } from '../components/episode-item.js';

/**
 * `session` is the player's own: `item`, `position` and `duration` are read.
 * `onPlay(fileId, startAt)` plays another episode, `onOpenChange(open)` follows
 * every opening and closing. Giving the focus back is the opener's job.
 */
export function createEpisodePanel({ session, onPlay, onOpenChange }) {
  let open = false;
  /** The show while open: `get_title`'s result. */
  let show = null;
  /** The season on screen. Only its episodes are in the page. */
  let season = null;
  /** The file that was playing at the last `reset`. */
  let playing = null;
  /** What the current row needs to follow playback, or null if not shown. */
  let live = null;
  /** Ends the `library://updated` subscription. */
  let unlisten = null;
  /** Changes on open and close, so that late replies can be told apart. */
  let visit = 0;
  /** Only the newest load may paint. */
  let loads = 0;

  const heading = h('h2', { class: 'ep-panel-title', text: 'Episodes' });
  const showName = h('p', { class: 'ep-panel-show' });
  const closeButton = iconButton('close', 'Close episodes', {
    dataset: { focusKey: 'episodes:close' },
    onClick: () => close(),
  });
  const seasons = h('div', { class: 'ep-panel-seasons', role: 'group', 'aria-label': 'Season' });
  const note = h('p', { class: 'ep-panel-note', role: 'status' });
  const list = h('ul', { class: 'ep-panel-list', 'aria-label': 'Episodes' });
  const el = h(
    'aside',
    { class: 'ep-panel', 'aria-label': 'Episodes', hidden: true },
    h(
      'div',
      { class: 'ep-panel-head' },
      h('div', { class: 'ep-panel-heading' }, heading, showName),
      closeButton,
    ),
    seasons,
    note,
    list,
  );

  const seasonOf = (number) => show?.seasons.find((s) => s.number === number);
  const currentRow = () => list.querySelector('[aria-current="true"]');
  const focusByKey = (key) => el.querySelector(`[data-focus-key="${key}"]`);

  function say(text) {
    note.textContent = text;
    note.hidden = !text;
  }

  function lengthText(seconds) {
    return seconds > 0 ? formatRuntime(Math.max(1, Math.round(seconds / 60))) : '';
  }

  function row(episode) {
    const current = episode.file_id === session.item?.file_id;
    const name = episodeTitle(episode);
    const still = episodeStill(show.title, episode);
    const length = h('span', { class: 'ep-facts', text: lengthText(episode.duration) });
    const label = [
      `Play ${episodeCode(episode.season, episode.episode)}, ${name}`,
      episode.watched && 'watched',
      current && 'now playing',
    ]
      .filter(Boolean)
      .join(', ');
    const button = h(
      'button',
      {
        type: 'button',
        class: 'ep-panel-row',
        title: episode.filename,
        'aria-label': label,
        'aria-current': current ? 'true' : null,
        dataset: { focusKey: `episodes:file-${episode.file_id}` },
        onClick: () => {
          if (episode.file_id === session.item?.file_id) close();
          else onPlay(episode.file_id, resumeAt(episode.position, episode.duration));
        },
      },
      still,
      h(
        'span',
        { class: 'ep-text' },
        h('span', { class: 'ep-name', text: `${episode.episode}. ${name}` }),
        h(
          'span',
          { class: 'ep-panel-meta' },
          current && h('span', { class: 'ep-panel-now', text: 'Now playing' }),
          length,
          episode.watched &&
            h('span', { class: 'ep-panel-watched', title: 'Watched' }, icon('check')),
        ),
      ),
    );
    if (current) {
      // Playback is ahead of what is stored, so this bar follows the player.
      still.querySelector(':scope > .progress')?.remove();
      const bar = progressBar(0);
      still.append(bar);
      live = {
        fileId: episode.file_id,
        bar,
        fill: bar.firstElementChild,
        length,
        stored: episode,
        shown: '',
      };
      paintLive();
    }
    return h('li', {}, button);
  }

  function paintLive() {
    if (!live || live.fileId !== session.item?.file_id) return;
    const known = session.duration > 0;
    const duration = known ? session.duration : live.stored.duration;
    const position = known ? session.position : live.stored.position;
    const ratio = Math.min(1, Math.max(0, progressRatio(position, duration)));
    const scale = `scaleX(${ratio.toFixed(3)})`;
    if (live.fill.style.transform !== scale) live.fill.style.transform = scale;
    live.bar.hidden = !(ratio > 0);
    const text = lengthText(duration);
    if (text !== live.shown) {
      live.shown = text;
      live.length.textContent = text;
    }
  }

  function paintTabs() {
    for (const tab of seasons.children) {
      tab.setAttribute('aria-pressed', String(Number(tab.dataset.season) === season));
    }
  }

  function renderList() {
    live = null;
    list.replaceChildren(...(seasonOf(season)?.episodes ?? []).map(row));
  }

  function selectSeason(number) {
    if (number === season) return;
    season = number;
    paintTabs();
    renderList();
    const current = currentRow();
    list.scrollTop = 0;
    current?.scrollIntoView({ block: 'center' });
  }

  /** Redraws everything, keeping the scroll position and the focus. */
  function render() {
    if (!seasonOf(season)) {
      const wanted = session.item?.season;
      season = seasonOf(wanted) ? wanted : (show.seasons[0]?.number ?? null);
    }
    const focused = el.contains(document.activeElement)
      ? document.activeElement.dataset.focusKey
      : null;
    const scroll = list.scrollTop;
    const across = seasons.scrollLeft;
    showName.textContent = show.title;
    seasons.replaceChildren(
      ...show.seasons.map((s) =>
        h('button', {
          type: 'button',
          class: 'chip',
          text: seasonName(s),
          dataset: { season: String(s.number), focusKey: `episodes:season-${s.number}` },
          onClick: () => selectSeason(s.number),
        }),
      ),
    );
    seasons.hidden = show.seasons.length < 2;
    paintTabs();
    renderList();
    say(show.seasons.length ? '' : 'No episodes on disk.');
    list.scrollTop = scroll;
    seasons.scrollLeft = across;
    if (focused) {
      (focusByKey(focused) ?? currentRow() ?? closeButton).focus({ preventScroll: true });
    }
  }

  /** Brings the playing episode into view, and to the keyboard. */
  function reveal(takeFocus) {
    const current = currentRow();
    current?.scrollIntoView({ block: 'center' });
    if (takeFocus) (current ?? list.querySelector('button'))?.focus({ preventScroll: true });
  }

  /** `first` also moves to the playing episode once it is on screen. */
  async function load(first) {
    const titleId = session.item?.title_id;
    if (titleId == null) return;
    const asked = ++loads;
    const during = visit;
    const stale = () => asked !== loads || during !== visit;
    let result;
    try {
      result = await api.getTitle(titleId);
    } catch (error) {
      // A failed refresh keeps the list that is already there.
      if (!stale() && !show) say(`Could not load the episodes. ${errorMessage(error)}`);
      return;
    }
    if (stale()) return;
    const wasEmpty = show === null;
    // Moved on from the close button only if the user has not gone elsewhere.
    const waiting = document.activeElement === closeButton;
    show = result;
    render();
    if (first || wasEmpty) reveal(waiting);
  }

  async function subscribe() {
    const during = visit;
    let stop;
    try {
      stop = await listen('library://updated', () => {
        if (during === visit) load(false);
      });
    } catch {
      return;
    }
    // Closed again before the subscription was in place.
    if (during !== visit) stop();
    else unlisten = stop;
  }

  function drop() {
    visit += 1;
    unlisten?.();
    unlisten = null;
    show = null;
    season = null;
    live = null;
    seasons.replaceChildren();
    list.replaceChildren();
    showName.textContent = '';
    say('');
  }

  function openPanel() {
    // Only shows have episodes.
    if (open || session.item?.season == null) return;
    open = true;
    visit += 1;
    playing = session.item.file_id;
    season = session.item.season;
    seasons.hidden = true;
    say('Loading…');
    el.hidden = false;
    onOpenChange?.(true);
    closeButton.focus({ preventScroll: true });
    subscribe();
    load(true);
  }

  /** Returns whether the panel was open. */
  function close() {
    if (!open) return false;
    open = false;
    el.hidden = true;
    drop();
    onOpenChange?.(false);
    return true;
  }

  /** For a new file, or one that is loading: the panel stays open. */
  function reset() {
    if (!open) return;
    const { item } = session;
    if (!item) return;
    if (item.season == null) {
      close();
      return;
    }
    if (item.file_id === playing) return;
    playing = item.file_id;
    if (show && show.id !== item.title_id) {
      show = null;
      list.replaceChildren();
      say('Loading…');
    }
    season = item.season;
    if (show) {
      render();
      reveal(false);
    }
    // The episode just left has new progress, perhaps a watched tick.
    load(false);
  }

  /** Up and down move through the list; left and right through the seasons. */
  function handleKey(event) {
    if (!open) return false;
    const { key } = event;
    const focused = document.activeElement;
    if (seasons.contains(focused) && (key === 'ArrowLeft' || key === 'ArrowRight')) {
      event.preventDefault();
      const tabs = [...seasons.children];
      const step = key === 'ArrowRight' ? 1 : -1;
      const next = tabs[(tabs.indexOf(focused) + step + tabs.length) % tabs.length];
      next.focus();
      next.scrollIntoView({ block: 'nearest', inline: 'nearest' });
      selectSeason(Number(next.dataset.season));
      return true;
    }
    if (key !== 'ArrowUp' && key !== 'ArrowDown') return false;
    event.preventDefault();
    const rows = [...list.querySelectorAll('button')];
    const index = rows.indexOf(focused);
    const step = key === 'ArrowDown' ? 1 : -1;
    const next =
      index === -1
        ? (currentRow() ?? rows[0])
        : rows[Math.min(rows.length - 1, Math.max(0, index + step))];
    next?.focus({ preventScroll: true });
    next?.scrollIntoView({ block: 'nearest' });
    return true;
  }

  return {
    el,
    toggle: () => {
      if (open) close();
      else openPanel();
    },
    close,
    isOpen: () => open,
    update: () => {
      if (open) paintLive();
    },
    reset,
    handleKey,
    destroy: () => {
      // The player is going away, so nobody is told.
      open = false;
      drop();
      el.remove();
    },
  };
}
