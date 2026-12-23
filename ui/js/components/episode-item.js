// What an episode looks like, on the show's details page and in the player's
// episode panel.

import { artwork, episodeCode, h, icon, progressBar, progressRatio } from '../dom.js';

export const seasonName = (season) =>
  season.name || (season.number === 0 ? 'Specials' : `Season ${season.number}`);

export const episodeTitle = (episode) => episode.name || `Episode ${episode.episode}`;

/** The 16:9 picture with its number and, for a started episode, its progress. */
export function episodeStill(showTitle, episode) {
  const code = episodeCode(episode.season, episode.episode);
  return h(
    'span',
    { class: 'ep-still' },
    // Without a still, each episode still gets artwork of its own.
    artwork(episode.still_path, code, {
      caption: false,
      wide: true,
      seed: `${showTitle} ${code}`,
    }),
    h('span', { class: 'ep-num', text: String(episode.episode) }),
    h('span', { class: 'play-hover' }, icon('play')),
    !episode.watched &&
      episode.position > 0 &&
      progressBar(progressRatio(episode.position, episode.duration)),
  );
}
