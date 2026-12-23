-- Shows that were joined because TMDB says they are the same one. A scan would
-- otherwise split them again, because their files have different names.
CREATE TABLE joined_shows (
  name_key TEXT PRIMARY KEY,
  title_id INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE
);
