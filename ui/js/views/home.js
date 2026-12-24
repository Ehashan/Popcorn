import { api } from '../api.js';
import { button, h, syncChildren } from '../dom.js';
import { hero } from '../components/hero.js';
import { isNew, posterCard, rememberLibraryStart } from '../components/poster-card.js';
import { row } from '../components/row.js';
import { wideCard } from '../components/wide-card.js';

const ROW_LIMIT = 30;
const GENRE_ROWS = 4;
const GENRE_MINIMUM = 4;
const FEATURED = 5;
const FEATURE_POOL = 12;

const newestFirst = (a, b) => b.added_at - a.added_at;

/** A few of the newest titles, preferring ones with a backdrop. The same ones
 * stay until they leave the library. */
function pickFeatured(titles, ui) {
  const kept = (ui.featured ?? []).map((id) => titles.find((t) => t.id === id)).filter(Boolean);
  if (kept.length && kept.length === ui.featured.length) return kept;
  const recent = [...titles].sort(newestFirst);
  const withArt = recent.filter((t) => t.backdrop_path).slice(0, FEATURE_POOL);
  const pool = withArt.length ? withArt : recent.slice(0, FEATURE_POOL);
  const chosen = [...pool].sort(() => Math.random() - 0.5).slice(0, FEATURED);
  ui.featured = chosen.map((t) => t.id);
  return chosen;
}

function genreRows(titles) {
  const genres = new Map();
  for (const title of titles) {
    for (const genre of title.genres) {
      if (!genres.has(genre)) genres.set(genre, []);
      genres.get(genre).push(title);
    }
  }
  return [...genres]
    .filter(([, list]) => list.length >= GENRE_MINIMUM)
    .sort((a, b) => b[1].length - a[1].length || a[0].localeCompare(b[0]))
    .slice(0, GENRE_ROWS)
    .map(([genre, list]) => {
      const key = `genre-${genre.replace(/\W+/g, '-')}`;
      const best = [...list].sort((a, b) => (b.rating ?? 0) - (a.rating ?? 0) || newestFirst(a, b));
      return { key, title: genre, titles: best };
    });
}

function emptyLibrary(ctx) {
  return h(
    'div',
    { class: 'page' },
    h(
      'div',
      { class: 'empty empty-large' },
      h('h1', { text: 'Your library is empty' }),
      h('p', {
        text: 'Add movies or episodes to your media folder and they will appear here.',
      }),
      button('Open Settings', {
        variant: 'btn-play',
        dataset: { focusKey: 'empty:settings' },
        onClick: () => ctx.navigate('settings'),
      }),
    ),
  );
}

export default {
  async load(params, ui) {
    const [titles, continuing] = await Promise.all([api.listTitles(), api.continueWatching()]);
    const featured = await Promise.all(
      pickFeatured(titles, ui).map(async (title) => ({
        title,
        // Only needed for the Play button, which is optional.
        details: await api.getTitle(title.id).catch(() => null),
      })),
    );
    return { titles, continuing, featured };
  },
  build(data, ctx) {
    // Everything is kept and reused, because while a new library is looked up
    // this screen is updated every few seconds.
    const cards = new Map();
    const rows = new Map();
    const rowList = h('div', { class: 'rows' });
    const el = h('div', {});
    let carousel = null;
    let featuredNow = null;

    /** The card made before, unless what it shows has changed. */
    function reuse(key, shows, build) {
      const sig = JSON.stringify(shows);
      let card = cards.get(key);
      if (card?.sig !== sig) {
        card = { sig, el: build() };
        cards.set(key, card);
      }
      return card.el;
    }
    const poster = (key) => (title) =>
      reuse(`${key}:${title.id}`, [title, isNew(title)], () => posterCard(title, ctx, key));

    function rowFor({ key, title, items, onSeeAll }) {
      const known = rows.get(key);
      if (known) {
        known.set(items);
        return known.el;
      }
      const made = row({ title, key, items, onSeeAll });
      rows.set(key, made);
      return made.el;
    }

    function rowsOf({ titles, continuing }) {
      const recent = [...titles].sort(newestFirst);
      const of = (kind) => recent.filter((t) => t.kind === kind);
      const seeAll = (route) => () => ctx.navigate(route);
      const posterRows = [
        { key: 'recent', title: 'Recently added', titles: recent },
        { key: 'movies', title: 'Movies', titles: of('movie'), onSeeAll: seeAll('movies') },
        { key: 'shows', title: 'TV shows', titles: of('show'), onSeeAll: seeAll('shows') },
        ...genreRows(titles),
      ];
      return [
        {
          key: 'continue',
          title: 'Continue watching',
          items: continuing.map((item) =>
            reuse(`continue:${item.file_id}`, item, () => wideCard(item, ctx, 'continue')),
          ),
        },
        ...posterRows.map(({ titles: list, ...rest }) => ({
          ...rest,
          items: list.slice(0, ROW_LIMIT).map(poster(rest.key)),
        })),
      ].filter(({ items }) => items.length > 0);
    }

    function showHero(featured) {
      const next = JSON.stringify(featured);
      if (next === featuredNow) return;
      const still = carousel !== null;
      featuredNow = next;
      carousel?.destroy();
      carousel = hero(featured, ctx, { still });
    }

    function render(next) {
      if (!next.titles.length) {
        carousel?.destroy();
        carousel = null;
        featuredNow = null;
        syncChildren(el, [emptyLibrary(ctx)]);
        return;
      }
      rememberLibraryStart(next.titles);
      showHero(next.featured);
      syncChildren(rowList, rowsOf(next).map(rowFor));
      syncChildren(el, [carousel.el, rowList]);
    }

    render(data);
    return {
      el,
      heroStep: (by) => carousel?.step(by),
      update(next) {
        const key = el.contains(document.activeElement) && document.activeElement.dataset.focusKey;
        render(next);
        if (key && !el.contains(document.activeElement)) {
          el.querySelector(`[data-focus-key="${CSS.escape(key)}"]`)?.focus({ preventScroll: true });
        }
      },
      destroy: () => carousel?.destroy(),
    };
  },
};
