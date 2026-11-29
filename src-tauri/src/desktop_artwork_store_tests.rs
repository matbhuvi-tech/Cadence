use super::desktop_artwork_store::{ArtworkChange, CacheLimits, DesktopArtworkStore};

fn setup() -> (std::path::PathBuf, DesktopArtworkStore) {
    let dir = std::env::temp_dir().join(format!("cadence-desktop-art-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = DesktopArtworkStore::open(
        &dir.join("cache.db"),
        CacheLimits {
            entries: 2,
            bytes: 8,
            image_bytes: 6,
        },
    )
    .unwrap();
    (dir, store)
}

#[test]
fn persisted_images_and_offsets_survive_reopen_and_are_isolated_by_engine() {
    let (dir, mut store) = setup();
    assert!(store
        .put("engine-a", "release", b"abc", "image/png", Some("etag"), 0)
        .unwrap());
    let cursor = store.cursor("engine-a").unwrap();
    store
        .apply_page(
            "engine-a",
            &cursor,
            "db-a",
            1,
            &[ArtworkChange {
                kind: "release".into(),
                id: "release".into(),
            }],
            false,
        )
        .unwrap();
    drop(store);
    let store = DesktopArtworkStore::open(
        &dir.join("cache.db"),
        CacheLimits {
            entries: 2,
            bytes: 8,
            image_bytes: 6,
        },
    )
    .unwrap();
    let image = store.get("engine-a", "release").unwrap().entry.unwrap();
    assert_eq!(image.bytes, b"abc");
    assert_eq!(image.content_type, "image/png");
    assert!(image.stale);
    assert_eq!(store.cursor("engine-a").unwrap().offset, 1);
    assert!(store.get("engine-b", "release").unwrap().entry.is_none());
}

#[test]
fn invalidation_fences_inflight_results_and_gap_keeps_old_images_visible() {
    let (_dir, mut store) = setup();
    assert!(store.put("e", "r", b"old", "image/jpeg", None, 0).unwrap());
    let before = store.get("e", "r").unwrap();
    let cursor = store.cursor("e").unwrap();
    store.apply_page("e", &cursor, "db", 5, &[], true).unwrap();
    assert!(!store
        .put("e", "r", b"new", "image/jpeg", None, before.generation)
        .unwrap());
    let after = store.get("e", "r").unwrap().entry.unwrap();
    assert_eq!(after.bytes, b"old");
    assert!(after.stale);
}

#[test]
fn storage_bounds_and_cursor_compare_and_swap_are_enforced() {
    let (_dir, mut store) = setup();
    assert!(store
        .put("e", "one", b"111", "image/jpeg", None, 0)
        .unwrap());
    assert!(store
        .put("e", "two", b"222", "image/jpeg", None, 0)
        .unwrap());
    assert!(store
        .put("e", "three", b"333", "image/jpeg", None, 0)
        .unwrap());
    assert!(store.get("e", "one").unwrap().entry.is_none());
    assert!(store
        .put("e", "too-large", b"1234567", "image/jpeg", None, 0)
        .is_err());
    let old = store.cursor("e").unwrap();
    store.apply_page("e", &old, "db", 1, &[], false).unwrap();
    assert!(store.apply_page("e", &old, "db", 2, &[], true).is_err());
    assert_eq!(store.cursor("e").unwrap().offset, 1);
    assert!(!store.get("e", "two").unwrap().entry.unwrap().stale);
}

#[test]
fn read_access_updates_eviction_order_without_writing_to_disk() {
    let (_dir, mut store) = setup();
    assert!(store
        .put("e", "one", b"111", "image/jpeg", None, 0)
        .unwrap());
    assert!(store
        .put("e", "two", b"222", "image/jpeg", None, 0)
        .unwrap());
    store.get("e", "one").unwrap();
    assert!(store
        .put("e", "three", b"333", "image/jpeg", None, 0)
        .unwrap());
    assert!(store.get("e", "one").unwrap().entry.is_some());
    assert!(store.get("e", "two").unwrap().entry.is_none());
}

#[test]
fn conditional_revalidation_marks_matching_art_fresh_without_replacing_bytes() {
    let (_dir, mut store) = setup();
    assert!(store.put("e", "r", b"old", "image/png", Some("etag"), 0).unwrap());
    let cursor = store.cursor("e").unwrap();
    store.apply_page("e", &cursor, "db", 1, &[], true).unwrap();
    let stale = store.get("e", "r").unwrap();
    assert!(stale.entry.as_ref().unwrap().stale);
    assert!(!store.mark_fresh("e", "r", "wrong", stale.generation).unwrap());
    assert!(store.mark_fresh("e", "r", "etag", stale.generation).unwrap());
    let fresh = store.get("e", "r").unwrap().entry.unwrap();
    assert!(!fresh.stale);
    assert_eq!(fresh.bytes, b"old");
    assert_eq!(fresh.content_type, "image/png");
    let cursor = store.cursor("e").unwrap();
    store.apply_page("e", &cursor, "db", 2, &[], true).unwrap();
    assert!(!store.mark_fresh("e", "r", "etag", stale.generation).unwrap());
    assert!(store.get("e", "r").unwrap().entry.unwrap().stale);
}
