// The picture above the seek bar. Rust makes one small frame at a time; this
// decides which to ask for, and keeps a few so that moving back is instant.

/** The pointer has to stay this long before a picture is asked for. */
const REST_MS = 60;
/** At most this many different pictures per file... */
const STEPS = 200;
/** ...and never closer together than this. */
const MIN_STEP_SECS = 5;
/** About 11 MB of 320×180 pictures. */
const CACHE_SIZE = 48;
/** This many failures in a row turn previews off until the next file. */
const MAX_FAILURES = 3;
/** Rust sends fitted pictures of at most 320×180; anything far larger is wrong. */
const MAX_SIDE = 640;
const HEADER_BYTES = 8;

/** The spacing of the positions that get their own picture. */
export const stepFor = (duration) => Math.max(MIN_STEP_SECS, duration / STEPS);

/** The picture index for a time, for a file of this length. */
export function bucketFor(seconds, duration) {
  const step = stepFor(duration);
  // The last position stays short of the very end, where there is no frame.
  const last = Math.max(0, Math.ceil(duration / step) - 1);
  return Math.min(last, Math.max(0, Math.round(seconds / step)));
}

/**
 * Reads `u32 width, u32 height` (little endian) followed by RGBA rows.
 * Returns null for anything that does not add up.
 */
export function readPicture(reply) {
  let bytes = null;
  if (reply instanceof ArrayBuffer) bytes = new Uint8Array(reply);
  else if (ArrayBuffer.isView(reply)) {
    bytes = new Uint8Array(reply.buffer, reply.byteOffset, reply.byteLength);
  }
  if (!bytes || bytes.byteLength < HEADER_BYTES) return null;
  const header = new DataView(bytes.buffer, bytes.byteOffset, HEADER_BYTES);
  const width = header.getUint32(0, true);
  const height = header.getUint32(4, true);
  const fits = (side) => side >= 1 && side <= MAX_SIDE;
  if (!fits(width) || !fits(height)) return null;
  const length = width * height * 4;
  if (bytes.byteLength !== HEADER_BYTES + length) return null;
  const pixels = new Uint8ClampedArray(bytes.buffer, bytes.byteOffset + HEADER_BYTES, length);
  return new ImageData(pixels, width, height);
}

/**
 * `fileId()` and `duration()` describe what is playing, `enabled()` whether a
 * picture may be shown and asked for right now, and `request(fileId, seconds)`
 * resolves to the bytes of one. `onPaint()` follows any change of `el`'s size
 * or visibility.
 */
export function createPreviews({ fileId, duration, enabled, request, onPaint }) {
  const canvas = document.createElement('canvas');
  const el = document.createElement('div');
  el.className = 'seek-preview';
  el.hidden = true;
  el.setAttribute('aria-hidden', 'true');
  el.append(canvas);

  /** Bucket to ImageData, least recently used first. */
  const cache = new Map();
  /** The bucket under the pointer, or null while nothing is hovered. */
  let hovered = null;
  /** The bucket on the canvas. */
  let drawn = null;
  let timer = null;
  let busy = false;
  let failures = 0;
  let off = false;
  let destroyed = false;
  /** Replies from before the last reset belong to another file. */
  let generation = 0;

  function disarm() {
    clearTimeout(timer);
    timer = null;
  }

  function conceal() {
    if (el.hidden) return;
    el.hidden = true;
    onPaint?.();
  }

  function draw(bucket) {
    const picture = cache.get(bucket);
    const resized = canvas.width !== picture.width || canvas.height !== picture.height;
    if (resized) {
      canvas.width = picture.width;
      canvas.height = picture.height;
    }
    if (resized || drawn !== bucket) {
      canvas.getContext('2d')?.putImageData(picture, 0, 0);
      drawn = bucket;
    }
    if (el.hidden || resized) {
      el.hidden = false;
      onPaint?.();
    }
  }

  function use(bucket) {
    const picture = cache.get(bucket);
    cache.delete(bucket);
    cache.set(bucket, picture);
  }

  function keep(bucket, picture) {
    cache.delete(bucket);
    cache.set(bucket, picture);
    while (cache.size > CACHE_SIZE) cache.delete(cache.keys().next().value);
  }

  /** Draws the picture for `bucket`, or until it arrives the closest one. */
  function drawNearest(bucket) {
    if (cache.has(bucket)) {
      use(bucket);
      draw(bucket);
      return;
    }
    let nearest = null;
    for (const other of cache.keys()) {
      if (nearest === null || Math.abs(other - bucket) < Math.abs(nearest - bucket)) {
        nearest = other;
      }
    }
    if (nearest === null) conceal();
    else draw(nearest);
  }

  /** Asks for the hovered picture, unless one is already on its way. */
  async function ask() {
    const bucket = hovered;
    const file = fileId();
    const length = duration();
    if (busy || off || destroyed || bucket === null || cache.has(bucket)) return;
    if (file === null || !(length > 0) || !enabled()) return;
    busy = true;
    const asked = generation;
    let picture = null;
    // An empty reply: the engine was still busy, so nothing was tried.
    let passedOver = false;
    try {
      const reply = await request(file, bucket * stepFor(length));
      passedOver = reply?.byteLength === 0;
      if (!passedOver) picture = readPicture(reply);
    } catch {
      // Counted below; the time tooltip is still there.
    }
    // `reset` has already cleared the state, `busy` included.
    if (destroyed || asked !== generation || fileId() !== file) return;
    busy = false;
    if (picture) {
      failures = 0;
      keep(bucket, picture);
      if (hovered !== null && enabled()) drawNearest(hovered);
    } else if (!passedOver && ++failures >= MAX_FAILURES) {
      off = true;
      cache.clear();
      conceal();
      return;
    }
    // The pointer has moved on meanwhile. A position that just failed is not
    // asked for again until the pointer comes back to it.
    if (hovered !== bucket && timer === null) ask();
  }

  function show(seconds) {
    const length = duration();
    if (destroyed || off || fileId() === null || !(length > 0) || !enabled()) {
      hide();
      return;
    }
    const bucket = bucketFor(seconds, length);
    const moved = bucket !== hovered;
    hovered = bucket;
    drawNearest(bucket);
    if (!moved) return;
    disarm();
    if (cache.has(bucket)) return;
    timer = setTimeout(() => {
      timer = null;
      ask();
    }, REST_MS);
  }

  function hide() {
    disarm();
    hovered = null;
    conceal();
  }

  /** For a new file: forgets every picture and turns previews back on. */
  function reset() {
    generation += 1;
    hide();
    cache.clear();
    drawn = null;
    busy = false;
    failures = 0;
    off = false;
    // Frees the pixels.
    canvas.width = 0;
    canvas.height = 0;
  }

  return {
    el,
    show,
    hide,
    reset,
    destroy: () => {
      reset();
      destroyed = true;
      el.remove();
    },
  };
}
