// What the page needs to know about the operating system: names and keys.
// Everything else that differs between systems is in src-tauri/src/platform/.

export const IS_MAC = /Mac|iPhone|iPad/i.test(navigator.platform);
export const IS_WINDOWS = /Win/i.test(navigator.platform);

/** The class on <html> that styles can use. */
export const OS_CLASS = IS_MAC ? 'os-macos' : IS_WINDOWS ? 'os-windows' : 'os-other';

/** How the main modifier and Shift are written in shortcut lists. */
export const MOD_KEY = IS_MAC ? '⌘' : 'Ctrl';
export const SHIFT_KEY = IS_MAC ? '⇧' : 'Shift';

/** The app that shows files. */
export const FILE_MANAGER = IS_MAC ? 'Finder' : IS_WINDOWS ? 'File Explorer' : 'the file manager';
export const THIS_COMPUTER = IS_MAC ? 'this Mac' : IS_WINDOWS ? 'this PC' : 'this computer';

/**
 * On a Mac the green button and the menu bar control full screen everywhere.
 * Elsewhere a full screen window has no buttons at all, so the app has to
 * offer the way in and out itself.
 */
export const APP_CONTROLS_FULLSCREEN = !IS_MAC;

/** The usual full screen key outside macOS. */
export function isFullscreenShortcut(event) {
  const modified = event.metaKey || event.ctrlKey || event.altKey || event.shiftKey;
  return APP_CONTROLS_FULLSCREEN && event.key === 'F11' && !modified;
}

/** Command-[ on a Mac, Alt-Left elsewhere. */
export function isBackShortcut(event) {
  return IS_MAC ? event.metaKey && event.key === '[' : event.altKey && event.key === 'ArrowLeft';
}
