-- What the user chose in the player. Everything goes with the title or file.

-- Audio and subtitle choices, kept per movie or show.
CREATE TABLE title_tracks (
  title_id    INTEGER PRIMARY KEY REFERENCES titles(id) ON DELETE CASCADE,
  audio_lang  TEXT,
  audio_title TEXT,
  sub_mode    TEXT CHECK (sub_mode IN ('off','track')),  -- NULL: never chosen
  sub_lang    TEXT,
  sub_title   TEXT,
  sub_forced  INTEGER NOT NULL DEFAULT 0,
  audio_rev   INTEGER NOT NULL DEFAULT 0,  -- counts audio choices, 0: none yet
  sub_rev     INTEGER NOT NULL DEFAULT 0   -- the same for subtitles
);

-- Sync corrections, the exact tracks picked and a loaded subtitle file, which
-- only fit one file.
CREATE TABLE file_playback (
  file_id     INTEGER PRIMARY KEY REFERENCES files(id) ON DELETE CASCADE,
  sub_delay   REAL NOT NULL DEFAULT 0,
  audio_delay REAL NOT NULL DEFAULT 0,
  sub_path    TEXT,
  audio_pick  TEXT,                        -- JSON, see player/choices.rs
  sub_pick    TEXT
);

-- Intro and credits marked by hand, shared by a season's episodes.
CREATE TABLE season_markers (
  title_id     INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
  season       INTEGER NOT NULL,
  intro_start  REAL,
  intro_end    REAL,
  credits_left REAL,                              -- seconds before the end
  PRIMARY KEY (title_id, season)
);
