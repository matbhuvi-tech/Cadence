use super::artwork_changes::{ensure_schema, page, prune};
use rusqlite::Connection;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE releases(id TEXT PRIMARY KEY, front_cover_url TEXT, scan_cover_hash TEXT); CREATE TABLE tracks(id TEXT PRIMARY KEY, release_id TEXT, file_path TEXT, mtime INTEGER, has_embedded_art INTEGER); CREATE TABLE canonical_artists(id TEXT PRIMARY KEY, portrait_url TEXT, portrait_status TEXT); CREATE TABLE engine_artwork(release_id TEXT PRIMARY KEY, etag TEXT, jpeg BLOB); CREATE TABLE artwork_items(entity_kind TEXT, entity_id TEXT, status TEXT, image_hash TEXT, PRIMARY KEY(entity_kind,entity_id));").unwrap();
    ensure_schema(&conn).unwrap();
    conn
}

#[test]
fn changes_are_atomic_and_cover_artwork_and_catalog_mutations() {
    let conn = db();
    let initial = page(&conn, None, 0, 20).unwrap();
    conn.execute_batch("BEGIN; INSERT INTO releases VALUES('r',NULL,NULL); INSERT INTO tracks VALUES('t','r','x',1,1); INSERT INTO canonical_artists VALUES('a',NULL,'pending'); INSERT INTO engine_artwork VALUES('r','one',X'01'); INSERT INTO artwork_items VALUES('artist','a','found','h'); ROLLBACK;").unwrap();
    assert_eq!(
        page(&conn, Some(&initial.database_id), 0, 20)
            .unwrap()
            .high_water,
        0
    );
    conn.execute_batch("INSERT INTO releases VALUES('r',NULL,NULL); INSERT INTO tracks VALUES('t','r','x',1,1); INSERT INTO canonical_artists VALUES('a',NULL,'pending'); INSERT INTO engine_artwork VALUES('r','one',X'01'); INSERT INTO artwork_items VALUES('artist','a','found','h'); DELETE FROM tracks WHERE id='t';").unwrap();
    let changes = page(&conn, Some(&initial.database_id), 0, 20).unwrap();
    assert!(!changes.gap);
    assert!(changes
        .changes
        .iter()
        .any(|c| c.kind == "release" && c.id == "r"));
    assert!(changes
        .changes
        .iter()
        .any(|c| c.kind == "track" && c.id == "t"));
    assert!(changes
        .changes
        .iter()
        .any(|c| c.kind == "artist" && c.id == "a"));
    assert!(changes
        .changes
        .windows(2)
        .all(|w| w[0].offset < w[1].offset));
}

#[test]
fn pages_are_bounded_and_report_pruned_history_and_database_reset() {
    let conn = db();
    let initial = page(&conn, None, 0, 2).unwrap();
    conn.execute_batch("INSERT INTO releases VALUES('one',NULL,NULL); INSERT INTO releases VALUES('two',NULL,NULL); INSERT INTO releases VALUES('three',NULL,NULL);").unwrap();
    let first = page(&conn, Some(&initial.database_id), 0, 2).unwrap();
    assert_eq!(first.changes.len(), 2);
    assert_eq!(first.high_water, 3);
    assert_eq!(
        page(
            &conn,
            Some(&initial.database_id),
            first.changes[1].offset,
            2
        )
        .unwrap()
        .changes
        .len(),
        1
    );
    prune(&conn, 1).unwrap();
    assert!(page(&conn, Some(&initial.database_id), 0, 2).unwrap().gap);
    assert!(page(&conn, Some("different-db"), 3, 2).unwrap().gap);
    assert!(page(&conn, Some(&initial.database_id), 99, 2).unwrap().gap);
    assert!(!page(&conn, Some(&initial.database_id), 2, 2).unwrap().gap);
}

#[test]
fn unchanged_updates_do_not_flood_history_and_replaced_track_is_invalidated() {
    let conn = db();
    conn.execute_batch("CREATE UNIQUE INDEX tracks_path_unique ON tracks(file_path); INSERT INTO tracks VALUES('old','r','same',1,1);").unwrap();
    let first = page(&conn, None, 0, 20).unwrap();
    conn.execute(
        "UPDATE tracks SET mtime=mtime, has_embedded_art=has_embedded_art WHERE id='old'",
        [],
    )
    .unwrap();
    assert_eq!(
        page(&conn, Some(&first.database_id), first.high_water, 20)
            .unwrap()
            .high_water,
        first.high_water
    );
    conn.execute(
        "INSERT OR REPLACE INTO tracks VALUES('new','r','same',2,1)",
        [],
    )
    .unwrap();
    let next = page(&conn, Some(&first.database_id), first.high_water, 20).unwrap();
    assert!(next
        .changes
        .iter()
        .any(|c| c.kind == "track" && c.id == "old"));
    assert!(next
        .changes
        .iter()
        .any(|c| c.kind == "track" && c.id == "new"));
}
