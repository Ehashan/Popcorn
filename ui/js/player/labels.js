// How audio and subtitle tracks are named on screen.

const LANGUAGES = (() => {
  try {
    return new Intl.DisplayNames(['en'], { type: 'language' });
  } catch {
    return null;
  }
})();

export function languageName(code) {
  if (!code) return null;
  try {
    return LANGUAGES?.of(code) ?? code;
  } catch {
    return code;
  }
}

export function trackLabel(track) {
  const parts = [languageName(track.lang), track.title].filter(Boolean);
  return parts.length ? parts.join(' · ') : `Track ${track.id}`;
}
