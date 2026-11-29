//! Durable, transactionally recorded artwork invalidations.
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub offset: u64,
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub database_id: String,
    pub low_water: u64,
    pub high_water: u64,
    pub gap: bool,
    pub changes: Vec<Change>,
}

/// Install triggers once at engine startup. They run inside the mutating transaction,
/// including for worker connections and cascaded deletes.
pub fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS engine_artwork_change_identity(id INTEGER PRIMARY KEY CHECK(id=1), database_id TEXT NOT NULL);
        INSERT OR IGNORE INTO engine_artwork_change_identity VALUES(1, lower(hex(randomblob(16))));
        CREATE TABLE IF NOT EXISTS engine_artwork_changes(offset INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, entity_id TEXT NOT NULL);")?;
    // Track identifiers can be used as artwork URLs as well as release identifiers.
    for (table, id, kind, fields) in [
        (
            "releases",
            "id",
            "release",
            "id, front_cover_url, scan_cover_hash",
        ),
        (
            "tracks",
            "id",
            "track",
            "id, release_id, file_path, mtime, has_embedded_art",
        ),
        (
            "canonical_artists",
            "id",
            "artist",
            "id, portrait_url, portrait_status",
        ),
        (
            "engine_artwork",
            "release_id",
            "release",
            "release_id, etag, jpeg",
        ),
    ] {
        for (event, reference, suffix) in [("INSERT", "NEW", "insert"), ("DELETE", "OLD", "delete")]
        {
            conn.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS artwork_change_{table}_{suffix} AFTER {event} ON {table} BEGIN INSERT INTO engine_artwork_changes(kind,entity_id) VALUES('{kind}',{reference}.{id}); END;"))?;
        }
        // Record both IDs for a key change; an unchanged key needs one record.
        let changed = fields
            .split(',')
            .map(|field| {
                let field = field.trim();
                format!("OLD.{field} IS NOT NEW.{field}")
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        conn.execute_batch(&format!("DROP TRIGGER IF EXISTS artwork_change_{table}_update; CREATE TRIGGER IF NOT EXISTS artwork_change_{table}_update_v2 AFTER UPDATE OF {fields} ON {table} WHEN {changed} BEGIN INSERT INTO engine_artwork_changes(kind,entity_id) VALUES('{kind}',NEW.{id}); INSERT INTO engine_artwork_changes(kind,entity_id) SELECT '{kind}',OLD.{id} WHERE OLD.{id} IS NOT NEW.{id}; END;"))?;
    }
    for (event, reference, suffix) in [("INSERT", "NEW", "insert"), ("DELETE", "OLD", "delete")] {
        conn.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS artwork_change_items_{suffix} AFTER {event} ON artwork_items BEGIN INSERT INTO engine_artwork_changes(kind,entity_id) VALUES(CASE {reference}.entity_kind WHEN 'album' THEN 'release' ELSE 'artist' END,{reference}.entity_id); END;"))?;
    }
    conn.execute_batch("CREATE TRIGGER IF NOT EXISTS artwork_change_track_replaced BEFORE INSERT ON tracks BEGIN
        INSERT INTO engine_artwork_changes(kind,entity_id) SELECT 'track',id FROM tracks WHERE file_path=NEW.file_path AND id IS NOT NEW.id;
        END;
        DROP TRIGGER IF EXISTS artwork_change_items_update;
        CREATE TRIGGER IF NOT EXISTS artwork_change_items_update_v2 AFTER UPDATE OF entity_kind, entity_id, status, image_hash ON artwork_items
        WHEN OLD.entity_kind IS NOT NEW.entity_kind OR OLD.entity_id IS NOT NEW.entity_id OR OLD.status IS NOT NEW.status OR OLD.image_hash IS NOT NEW.image_hash BEGIN
        INSERT INTO engine_artwork_changes(kind,entity_id) VALUES(CASE NEW.entity_kind WHEN 'album' THEN 'release' ELSE 'artist' END,NEW.entity_id);
        INSERT INTO engine_artwork_changes(kind,entity_id) SELECT CASE OLD.entity_kind WHEN 'album' THEN 'release' ELSE 'artist' END,OLD.entity_id WHERE OLD.entity_kind IS NOT NEW.entity_kind OR OLD.entity_id IS NOT NEW.entity_id;
        END;")?;
    Ok(())
}

/// Return a consistent bounded snapshot. A gap means callers must revalidate
/// existing images instead of trusting offsets from a different or pruned history.
pub fn page(
    conn: &Connection,
    database_id: Option<&str>,
    after: u64,
    limit: usize,
) -> Result<Page> {
    let tx = conn.unchecked_transaction()?;
    let identity: String = tx.query_row(
        "SELECT database_id FROM engine_artwork_change_identity WHERE id=1",
        [],
        |r| r.get(0),
    )?;
    let high: u64 = tx.query_row(
        "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='engine_artwork_changes'),0)",
        [],
        |r| r.get(0),
    )?;
    let low: u64 = tx
        .query_row("SELECT MIN(offset) FROM engine_artwork_changes", [], |r| {
            r.get::<_, Option<u64>>(0)
        })?
        .unwrap_or(high.saturating_add(1));
    let gap = database_id.is_some_and(|id| id != identity)
        || after > high
        || after < low.saturating_sub(1);
    let changes = if gap {
        Vec::new()
    } else {
        let mut stmt = tx.prepare("SELECT offset, kind, entity_id FROM engine_artwork_changes WHERE offset > ?1 ORDER BY offset LIMIT ?2")?;
        let rows = stmt.query_map(params![after, limit.clamp(1, 512) as i64], |r| {
            Ok(Change {
                offset: r.get(0)?,
                kind: r.get(1)?,
                id: r.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>>>()?
    };
    tx.commit()?;
    Ok(Page {
        database_id: identity,
        low_water: low,
        high_water: high,
        gap,
        changes,
    })
}

/// Called only while fully idle. Never reset sqlite_sequence: old offsets must
/// remain distinguishable after history is pruned.
pub fn prune(conn: &Connection, keep: usize) -> Result<()> {
    let cutoff: Option<u64> = conn
        .query_row(
            "SELECT offset FROM engine_artwork_changes ORDER BY offset DESC LIMIT 1 OFFSET ?1",
            [keep.max(1) as i64],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(cutoff) = cutoff {
        conn.execute(
            "DELETE FROM engine_artwork_changes WHERE offset <= ?1",
            [cutoff],
        )?;
    }
    Ok(())
}
