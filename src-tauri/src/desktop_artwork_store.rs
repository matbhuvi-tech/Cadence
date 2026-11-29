//! Bounded persistent desktop artwork storage. Callers enforce the playback
//! policy before starting any operation; this module does not start workers.
use rusqlite::{params, Connection, OptionalExtension};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Copy)]
pub struct CacheLimits {
    pub entries: usize,
    pub bytes: usize,
    pub image_bytes: usize,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub database_id: Option<String>,
    pub offset: u64,
}
#[derive(Debug)]
pub struct ArtworkChange {
    pub kind: String,
    pub id: String,
}
#[derive(Debug)]
pub struct Entry {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub etag: Option<String>,
    pub stale: bool,
}
#[derive(Debug)]
pub struct Lookup {
    pub entry: Option<Entry>,
    pub generation: u64,
}

#[derive(Default)]
struct Recency {
    next: u64,
    by_key: HashMap<(String, String), u64>,
    ordered: BTreeMap<u64, (String, String)>,
}
impl Recency {
    fn touch(&mut self, key: (String, String)) {
        if let Some(old) = self.by_key.remove(&key) {
            self.ordered.remove(&old);
        }
        self.next += 1;
        self.by_key.insert(key.clone(), self.next);
        self.ordered.insert(self.next, key);
    }
    fn remove(&mut self, key: &(String, String)) {
        if let Some(old) = self.by_key.remove(key) {
            self.ordered.remove(&old);
        }
    }
}
pub struct DesktopArtworkStore {
    conn: Connection,
    limits: CacheLimits,
    recency: RefCell<Recency>,
}

fn validate_key(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > 256 {
        return Err("invalid cache key".into());
    }
    Ok(())
}
fn sql_error(error: rusqlite::Error) -> String {
    error.to_string()
}

impl DesktopArtworkStore {
    pub fn open(path: &Path, limits: CacheLimits) -> Result<Self, String> {
        if limits.entries == 0
            || limits.bytes == 0
            || limits.image_bytes == 0
            || limits.image_bytes > limits.bytes
        {
            return Err("invalid cache limits".into());
        }
        let conn = Connection::open(path).map_err(sql_error)?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=1000;
            CREATE TABLE IF NOT EXISTS engine_state (engine TEXT PRIMARY KEY, database_id TEXT, offset INTEGER NOT NULL DEFAULT 0, epoch INTEGER NOT NULL DEFAULT 0, generation INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS artwork (engine TEXT NOT NULL, item TEXT NOT NULL, image BLOB NOT NULL, content_type TEXT NOT NULL DEFAULT 'image/jpeg', etag TEXT, epoch INTEGER NOT NULL, dirty INTEGER NOT NULL DEFAULT 0, serial INTEGER NOT NULL, PRIMARY KEY(engine,item));
            CREATE INDEX IF NOT EXISTS artwork_eviction ON artwork(serial);
            CREATE TABLE IF NOT EXISTS cache_totals (id INTEGER PRIMARY KEY CHECK(id=1), entry_count INTEGER NOT NULL, total_bytes INTEGER NOT NULL);
            CREATE TRIGGER IF NOT EXISTS cache_artwork_insert AFTER INSERT ON artwork BEGIN UPDATE cache_totals SET entry_count=entry_count+1,total_bytes=total_bytes+LENGTH(NEW.image) WHERE id=1; END;
            CREATE TRIGGER IF NOT EXISTS cache_artwork_delete AFTER DELETE ON artwork BEGIN UPDATE cache_totals SET entry_count=entry_count-1,total_bytes=total_bytes-LENGTH(OLD.image) WHERE id=1; END;
            CREATE TRIGGER IF NOT EXISTS cache_artwork_update AFTER UPDATE OF image ON artwork BEGIN UPDATE cache_totals SET total_bytes=total_bytes-LENGTH(OLD.image)+LENGTH(NEW.image) WHERE id=1; END;
            CREATE TABLE IF NOT EXISTS cache_serial (id INTEGER PRIMARY KEY CHECK(id=1), value INTEGER NOT NULL);
            INSERT OR IGNORE INTO cache_serial VALUES(1,0);").map_err(sql_error)?;
        let has_totals: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM cache_totals WHERE id=1)",
                [],
                |row| row.get(0),
            )
            .map_err(sql_error)?;
        if !has_totals {
            conn.execute("INSERT INTO cache_totals SELECT 1,COUNT(*),COALESCE(SUM(LENGTH(image)),0) FROM artwork", []).map_err(sql_error)?;
        }
        let has_content_type: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('artwork') WHERE name='content_type')", [], |row| row.get(0)).map_err(sql_error)?;
        if !has_content_type {
            conn.execute(
                "ALTER TABLE artwork ADD COLUMN content_type TEXT NOT NULL DEFAULT 'image/jpeg'",
                [],
            )
            .map_err(sql_error)?;
        }
        let mut recency = Recency::default();
        {
            let mut statement = conn
                .prepare("SELECT engine,item FROM artwork ORDER BY serial")
                .map_err(sql_error)?;
            let rows = statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(sql_error)?;
            for row in rows {
                recency.touch(row.map_err(sql_error)?);
            }
        }
        Ok(Self {
            conn,
            limits,
            recency: RefCell::new(recency),
        })
    }

    pub fn cursor(&self, engine: &str) -> Result<Cursor, String> {
        validate_key(engine)?;
        self.conn
            .query_row(
                "SELECT database_id,offset FROM engine_state WHERE engine=?1",
                [engine],
                |row| {
                    Ok(Cursor {
                        database_id: row.get(0)?,
                        offset: row.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(sql_error)
            .map(|value| {
                value.unwrap_or(Cursor {
                    database_id: None,
                    offset: 0,
                })
            })
    }

    /// A lookup is strictly read-only, including on cache misses.
    pub fn get(&self, engine: &str, item: &str) -> Result<Lookup, String> {
        validate_key(engine)?;
        validate_key(item)?;
        let (epoch, generation): (u64, u64) = self
            .conn
            .query_row(
                "SELECT epoch,generation FROM engine_state WHERE engine=?1",
                [engine],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(sql_error)?
            .unwrap_or((0, 0));
        let entry = self.conn.query_row("SELECT image,content_type,etag,epoch,dirty FROM artwork WHERE engine=?1 AND item=?2", params![engine,item], |r| {
            let stored_epoch: u64 = r.get(3)?; let dirty: bool = r.get(4)?;
            Ok(Entry { bytes: r.get(0)?, content_type: r.get(1)?, etag: r.get(2)?, stale: dirty || stored_epoch != epoch })
        }).optional().map_err(sql_error)?;
        if entry.is_some() {
            self.recency
                .borrow_mut()
                .touch((engine.to_owned(), item.to_owned()));
        }
        Ok(Lookup { entry, generation })
    }

    /// Rejects a response started before a change page was applied.
    pub fn put(
        &mut self,
        engine: &str,
        item: &str,
        image: &[u8],
        content_type: &str,
        etag: Option<&str>,
        expected_generation: u64,
    ) -> Result<bool, String> {
        validate_key(engine)?;
        validate_key(item)?;
        if image.is_empty()
            || image.len() > self.limits.image_bytes
            || etag.is_some_and(|v| v.len() > 1024)
            || !matches!(
                content_type,
                "image/jpeg" | "image/png" | "image/webp" | "image/gif"
            )
        {
            return Err("invalid artwork size, type or etag".into());
        }
        let tx = self.conn.transaction().map_err(sql_error)?;
        tx.execute(
            "INSERT OR IGNORE INTO engine_state(engine) VALUES(?1)",
            [engine],
        )
        .map_err(sql_error)?;
        let (epoch, generation): (u64, u64) = tx
            .query_row(
                "SELECT epoch,generation FROM engine_state WHERE engine=?1",
                [engine],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(sql_error)?;
        if generation != expected_generation {
            return Ok(false);
        }
        tx.execute("UPDATE cache_serial SET value=value+1 WHERE id=1", [])
            .map_err(sql_error)?;
        tx.execute("INSERT INTO artwork(engine,item,image,content_type,etag,epoch,dirty,serial) VALUES(?1,?2,?3,?4,?5,?6,0,(SELECT value FROM cache_serial WHERE id=1)) ON CONFLICT(engine,item) DO UPDATE SET image=excluded.image,content_type=excluded.content_type,etag=excluded.etag,epoch=excluded.epoch,dirty=0,serial=excluded.serial", params![engine,item,image,content_type,etag,epoch]).map_err(sql_error)?;
        let key = (engine.to_owned(), item.to_owned());
        let mut removed = Vec::new();
        let mut candidates = None;
        loop {
            let (count, bytes): (u64, u64) = tx
                .query_row(
                    "SELECT entry_count,total_bytes FROM cache_totals WHERE id=1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(sql_error)?;
            if count <= self.limits.entries as u64 && bytes <= self.limits.bytes as u64 {
                break;
            }
            let candidates = candidates.get_or_insert_with(|| {
                self.recency
                    .borrow()
                    .ordered
                    .values()
                    .filter(|candidate| **candidate != key)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
            });
            let candidate = candidates
                .next()
                .ok_or("artwork eviction state is inconsistent")?;
            tx.execute(
                "DELETE FROM artwork WHERE engine=?1 AND item=?2",
                params![candidate.0, candidate.1],
            )
            .map_err(sql_error)?;
            removed.push(candidate);
        }
        tx.commit().map_err(sql_error)?;
        let mut recency = self.recency.borrow_mut();
        for candidate in removed {
            recency.remove(&candidate);
        }
        recency.touch(key);
        Ok(true)
    }

    /// A 304 only validates the exact image and generation used by the request.
    pub fn mark_fresh(&mut self, engine: &str, item: &str, etag: &str, expected_generation: u64) -> Result<bool, String> {
        validate_key(engine)?;
        validate_key(item)?;
        if etag.is_empty() || etag.len() > 1024 { return Err("invalid artwork etag".into()); }
        let tx = self.conn.transaction().map_err(sql_error)?;
        let updated = tx.execute("UPDATE artwork SET dirty=0,epoch=(SELECT epoch FROM engine_state WHERE engine=?1) WHERE engine=?1 AND item=?2 AND etag=?3 AND EXISTS(SELECT 1 FROM engine_state WHERE engine=?1 AND generation=?4)", params![engine,item,etag,expected_generation]).map_err(sql_error)?;
        tx.commit().map_err(sql_error)?;
        Ok(updated != 0)
    }

    /// Mark cached items stale and advance the cursor in one transaction. A
    /// stale expected cursor prevents overlapping syncs from losing changes.
    pub fn apply_page(
        &mut self,
        engine: &str,
        expected: &Cursor,
        database_id: &str,
        offset: u64,
        changes: &[ArtworkChange],
        invalidate_all: bool,
    ) -> Result<(), String> {
        validate_key(engine)?;
        validate_key(database_id)?;
        if changes.len() > 512
            || offset > i64::MAX as u64
            || (!invalidate_all
                && expected
                    .database_id
                    .as_deref()
                    .is_some_and(|id| id != database_id))
            || (!invalidate_all && offset < expected.offset)
        {
            return Err("invalid artwork change page".into());
        }
        for change in changes {
            validate_key(&change.id)?;
            if !matches!(change.kind.as_str(), "release" | "track" | "artist") {
                return Err("invalid artwork change kind".into());
            }
        }
        let tx = self.conn.transaction().map_err(sql_error)?;
        tx.execute(
            "INSERT OR IGNORE INTO engine_state(engine) VALUES(?1)",
            [engine],
        )
        .map_err(sql_error)?;
        let actual = tx
            .query_row(
                "SELECT database_id,offset FROM engine_state WHERE engine=?1",
                [engine],
                |r| {
                    Ok(Cursor {
                        database_id: r.get(0)?,
                        offset: r.get(1)?,
                    })
                },
            )
            .map_err(sql_error)?;
        if actual != *expected {
            return Err("artwork cursor changed".into());
        }
        if invalidate_all {
            tx.execute(
                "UPDATE engine_state SET epoch=epoch+1 WHERE engine=?1",
                [engine],
            )
            .map_err(sql_error)?;
        } else {
            for change in changes {
                let key = if change.kind == "artist" {
                    format!("artist/{}", change.id)
                } else {
                    change.id.clone()
                };
                tx.execute(
                    "UPDATE artwork SET dirty=1 WHERE engine=?1 AND item=?2",
                    params![engine, key],
                )
                .map_err(sql_error)?;
            }
        }
        tx.execute("UPDATE engine_state SET database_id=?2,offset=?3,generation=generation+1 WHERE engine=?1", params![engine,database_id,offset]).map_err(sql_error)?;
        tx.commit().map_err(sql_error)
    }
}
