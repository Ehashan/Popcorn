#!/bin/bash
# Makes a small library of test videos for test-playback.mjs. Needs ffmpeg with
# libx264 and libx265. Nothing in it comes from a real film.
#
# Usage: packaging/windows/make-test-clips.sh <empty output folder>
set -euo pipefail
OUT=$1
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"

# Five seconds of moving colours, repeated without encoding again.
pattern() { # <name> <size> <encoder options...>
  local name=$1 size=$2
  shift 2
  ffmpeg -v error -f lavfi -i "testsrc2=size=$size:rate=24:duration=5" "$@" "$WORK/$name.mkv"
}
pattern small 1280x720 -c:v libx264 -preset ultrafast -crf 36 -pix_fmt yuv420p -g 24 &
small=$!
pattern big 3840x2160 -c:v libx265 -preset ultrafast -pix_fmt yuv420p10le \
  -x265-params "log-level=error:keyint=24:crf=38" &
big=$!
wait "$small"
wait "$big"

for lang in english spanish; do
  for i in 0 1 2 3 4 5 6 7 8 9 10 11; do
    printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,000\nTest subtitle in %s\n\n' \
      $((i + 1)) $((i * 10 / 60)) $((i * 10 % 60)) $((i * 10 / 60)) $((i * 10 % 60 + 9)) "$lang"
  done > "$WORK/$lang.srt"
done
cat > "$WORK/chapters.txt" <<'C'
;FFMETADATA1
[CHAPTER]
TIMEBASE=1/1
START=0
END=5
title=Cold open
[CHAPTER]
TIMEBASE=1/1
START=5
END=35
title=Intro
[CHAPTER]
TIMEBASE=1/1
START=35
END=120
title=Story
C

film() { # <video> <file>
  mkdir -p "$(dirname "$OUT/$2")"
  ffmpeg -v error -stream_loop 23 -i "$WORK/$1.mkv" \
    -f lavfi -i "sine=frequency=330:duration=120" -f lavfi -i "sine=frequency=660:duration=120" \
    -i "$WORK/english.srt" -i "$WORK/spanish.srt" -i "$WORK/chapters.txt" \
    -map 0:v -map 1:a -map 2:a -map 3:s -map 4:s -map_metadata 5 -map_chapters 5 \
    -c:v copy -c:a aac -c:s srt \
    -metadata:s:a:0 language=eng -metadata:s:a:1 language=jpn \
    -metadata:s:s:0 language=eng -metadata:s:s:1 language=spa "$OUT/$2"
}
film small "Movies/Test Pattern (2019)/Test Pattern (2019).mkv"
film big "Movies/Big Pattern (2020)/Big Pattern (2020) 2160p.mkv"
for n in 1 2 3; do
  film small "TV/Pattern Show/Season 01/Pattern Show S01E0$n.mkv"
done
