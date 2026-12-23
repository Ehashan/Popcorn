//! Making one title out of two.

use rusqlite::{params, Transaction};

use crate::error::AppResult;

/// Moves everything that belongs to one title to another, and removes it. What
/// the other one already has wins. Watch progress belongs to the files, so it
/// moves with them.
pub fn absorb(tx: &Transaction<'_>, from: i64, into: i64) -> AppResult<()> {
    let ids = params![from, into];
    tx.execute("UPDATE files SET title_id = ?2 WHERE title_id = ?1", ids)?;
    // A row that the other title has too stays behind, and goes with the title.
    for table in ["title_tracks", "season_markers"] {
        tx.execute(
            &format!("UPDATE OR IGNORE {table} SET title_id = ?2 WHERE title_id = ?1"),
            ids,
        )?;
    }
    tx.execute(
        "UPDATE OR IGNORE episode_meta SET title_id = ?2
         WHERE title_id = ?1 AND (SELECT tmdb_id FROM titles WHERE id = ?1)
                               = (SELECT tmdb_id FROM titles WHERE id = ?2)",
        ids,
    )?;
    tx.execute(
        "UPDATE joined_shows SET title_id = ?2 WHERE title_id = ?1",
        ids,
    )?;
    tx.execute("DELETE FROM titles WHERE id = ?1", [from])?;
    Ok(())
}

/// Joins shows that are matched to the same TMDB entry. They stay apart if both
/// have the same episode: then one of the matches may well be wrong. Returns
/// how many were joined.
pub fn join_same_shows(tx: &Transaction<'_>) -> AppResult<usize> {
    // The one to keep comes first: the user's own match, then the larger show.
    let shows = {
        let mut statement = tx.prepare(
            "SELECT t.tmdb_id, t.id, t.name_key FROM titles t
             JOIN files f ON f.title_id = t.id AND f.missing = 0
             WHERE t.kind = 'show' AND t.metadata_json IS NOT NULL
               AND t.tmdb_id IN (SELECT tmdb_id FROM titles WHERE kind = 'show'
                                 GROUP BY tmdb_id HAVING COUNT(*) > 1)
             GROUP BY t.id
             ORDER BY t.tmdb_id, t.match_locked DESC, COUNT(f.id) DESC, t.id",
        )?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<Result<Vec<(i64, i64, String)>, _>>()?
    };

    let mut joined = 0;
    let mut keep: Option<(i64, i64)> = None;
    for (tmdb_id, id, name_key) in shows {
        let Some((_, into)) = keep.filter(|(same, _)| *same == tmdb_id) else {
            keep = Some((tmdb_id, id));
            continue;
        };
        let overlap: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM files a JOIN files b
               ON a.season = b.season AND a.episode = b.episode
             WHERE a.title_id = ?1 AND b.title_id = ?2 AND a.missing = 0 AND b.missing = 0)",
            params![id, into],
            |row| row.get(0),
        )?;
        if overlap {
            continue;
        }
        absorb(tx, id, into)?;
        tx.execute(
            "INSERT OR REPLACE INTO joined_shows (name_key, title_id) VALUES (?1, ?2)",
            params![name_key, into],
        )?;
        joined += 1;
    }
    Ok(joined)
}
