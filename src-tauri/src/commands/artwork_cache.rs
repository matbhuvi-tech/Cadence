use std::path::Path;
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::desktop_artwork_store::{ArtworkChange, CacheLimits, Cursor, DesktopArtworkStore};

pub const DEFAULT_CACHE_LIMITS: CacheLimits = CacheLimits {
    entries: 4096,
    bytes: 256 * 1024 * 1024,
    image_bytes: 8 * 1024 * 1024,
};

#[derive(Default)]
pub struct DesktopArtworkStoreState {
    inner: Arc<Mutex<Option<DesktopArtworkStore>>>,
}

impl DesktopArtworkStoreState {
    pub fn initialize_in(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let store =
            DesktopArtworkStore::open(&dir.join("desktop_artwork_cache.db"), DEFAULT_CACHE_LIMITS)?;
        *self.inner.lock() = Some(store);
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopArtworkCursorDto {
    pub database_id: Option<String>,
    pub offset: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopArtworkChangeDto {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopArtworkEntryDto {
    pub base64: String,
    pub content_type: String,
    pub etag: Option<String>,
    pub stale: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopArtworkLookupDto {
    pub entry: Option<DesktopArtworkEntryDto>,
    pub generation: u64,
}

#[tauri::command]
pub async fn desktop_artwork_get(
    state: State<'_, DesktopArtworkStoreState>,
    engine_id: String,
    item: String,
) -> Result<DesktopArtworkLookupDto, String> {
    let shared = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let guard = shared.lock();
        let store = guard
            .as_ref()
            .ok_or_else(|| "artwork_cache_unavailable".to_string())?;
        let lookup = store.get(&engine_id, &item)?;
        Ok(DesktopArtworkLookupDto {
            entry: lookup.entry.map(|entry| DesktopArtworkEntryDto {
                base64: BASE64_STANDARD.encode(&entry.bytes),
                content_type: entry.content_type,
                etag: entry.etag,
                stale: entry.stale,
            }),
            generation: lookup.generation,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn desktop_artwork_put(
    state: State<'_, DesktopArtworkStoreState>,
    engine_id: String,
    item: String,
    base64: String,
    content_type: String,
    etag: Option<String>,
    expected_generation: u64,
) -> Result<bool, String> {
    let shared = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let bytes = BASE64_STANDARD
            .decode(base64.as_bytes())
            .map_err(|_| "invalid_payload".to_string())?;
        let mut guard = shared.lock();
        let store = guard
            .as_mut()
            .ok_or_else(|| "artwork_cache_unavailable".to_string())?;
        store.put(
            &engine_id,
            &item,
            &bytes,
            &content_type,
            etag.as_deref(),
            expected_generation,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn desktop_artwork_mark_fresh(
    state: State<'_, DesktopArtworkStoreState>,
    engine_id: String,
    item: String,
    etag: String,
    expected_generation: u64,
) -> Result<bool, String> {
    let shared = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let mut guard = shared.lock();
        let store = guard
            .as_mut()
            .ok_or_else(|| "artwork_cache_unavailable".to_string())?;
        store.mark_fresh(&engine_id, &item, &etag, expected_generation)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn desktop_artwork_read_cursor(
    state: State<'_, DesktopArtworkStoreState>,
    engine_id: String,
) -> Result<DesktopArtworkCursorDto, String> {
    let shared = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let guard = shared.lock();
        let store = guard
            .as_ref()
            .ok_or_else(|| "artwork_cache_unavailable".to_string())?;
        let cursor = store.cursor(&engine_id)?;
        Ok(DesktopArtworkCursorDto {
            database_id: cursor.database_id,
            offset: cursor.offset,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn desktop_artwork_apply_page(
    state: State<'_, DesktopArtworkStoreState>,
    engine_id: String,
    expected_cursor: DesktopArtworkCursorDto,
    database_id: String,
    offset: u64,
    changes: Vec<DesktopArtworkChangeDto>,
    invalidate_all: bool,
) -> Result<(), String> {
    let shared = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let expected = Cursor {
            database_id: expected_cursor.database_id,
            offset: expected_cursor.offset,
        };
        let mapped_changes: Vec<ArtworkChange> = changes
            .into_iter()
            .map(|c| ArtworkChange {
                kind: c.kind,
                id: c.id,
            })
            .collect();
        let mut guard = shared.lock();
        let store = guard
            .as_mut()
            .ok_or_else(|| "artwork_cache_unavailable".to_string())?;
        store.apply_page(
            &engine_id,
            &expected,
            &database_id,
            offset,
            &mapped_changes,
            invalidate_all,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_initializes_isolated_store_and_persists_across_restart() {
        let dir = std::env::temp_dir().join(format!(
            "cadence-artwork-cmd-test-{}",
            uuid::Uuid::new_v4()
        ));
        let state = DesktopArtworkStoreState::default();
        state.initialize_in(&dir).unwrap();
        assert!(dir.join("desktop_artwork_cache.db").exists());

        {
            let mut guard = state.inner.lock();
            let store = guard.as_mut().unwrap();
            assert!(store
                .put("eng-1", "rel-1", b"cover-bytes", "image/jpeg", Some("e1"), 0)
                .unwrap());
        }

        // Reopen into a fresh DesktopArtworkStoreState (simulating desktop restart)
        let restarted = DesktopArtworkStoreState::default();
        restarted.initialize_in(&dir).unwrap();
        {
            let guard = restarted.inner.lock();
            let store = guard.as_ref().unwrap();
            let lookup = store.get("eng-1", "rel-1").unwrap();
            let entry = lookup.entry.unwrap();
            assert_eq!(entry.bytes, b"cover-bytes");
            assert_eq!(entry.etag.as_deref(), Some("e1"));
            assert!(!entry.stale);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
