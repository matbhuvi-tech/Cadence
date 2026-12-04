use std::collections::HashMap;
use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbProvenanceCacheEntry {
    pub hash_key: String,
    pub album_id: String,
    pub album_title: String,
    pub input_params_json: String,
    pub response_json: String,
    pub model_version: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbStorageMount {
    pub id: String,
    pub name: String,
    pub mount_path: String,
    pub r#type: String,
    pub file_system: String,
    pub total_bytes: i64,
    pub used_bytes: i64,
    pub is_read_only_locked: bool,
    pub status: String,
    pub health_score: String,
    pub smart_ok: bool,
    pub temp_celsius: f64,
    pub last_seen_timestamp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbWatchedFolder {
    pub id: String,
    pub mount_id: String,
    pub folder_path: String,
    pub display_name: String,
    pub scan_mode: String,
    pub ignore_patterns: Option<String>,
    pub is_enabled: bool,
    pub last_scanned_timestamp: Option<String>,
    #[serde(default)]
    pub track_count: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRelease {
    pub id: String,
    pub title: String,
    pub folder_path: String,
    pub folder_name: String,
    pub artist_credit: String,
    pub composer_name: Option<String>,
    pub release_year: Option<i32>,
    pub genre_tags: Option<String>,
    pub front_cover_url: Option<String>,
    pub backdrop_url: Option<String>,
    pub target_folder_path: Option<String>,
    #[serde(default)]
    pub is_compilation: bool,
    pub physical_combo_title: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub master_album_id: Option<String>,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub scan_cover_hash: Option<String>,
    #[serde(default)]
    pub scan_cover_source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbMasterAlbum {
    pub id: String,
    pub canonical_title: String,
    pub canonical_artist: String,
    pub default_release_id: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumVersionSummary {
    pub release_id: String,
    pub title: String,
    pub release_year: Option<i32>,
    pub format_summary: String,
    pub max_sample_rate: Option<u32>,
    pub max_bit_depth: Option<u8>,
    pub avg_dr_score: Option<f64>,
    pub track_count: i64,
    pub is_default: bool,
    pub is_online: bool,
    pub folder_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbTrack {
    pub id: String,
    pub release_id: String,
    pub mount_id: String,
    pub folder_path: String,
    pub folder_name: String,
    pub file_path: String,
    pub file_name: String,
    pub file_size: i64,
    pub mtime: i64,
    pub title: String,
    pub artist_credit: String,
    pub album_title: String,
    pub release_year: Option<i32>,
    pub track_number: Option<i32>,
    #[serde(default)]
    pub disc_number: Option<u32>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub duration_secs: f64,
    pub format: String,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u16>,
    pub dr_score: Option<i32>,
    pub has_embedded_art: bool,
    pub sidecar_status: String,
    pub sidecar_edits_json: Option<String>,
    pub is_online: bool,
    pub work_title: Option<String>,
    pub movement_number: Option<String>,
    pub movement_title: Option<String>,
    #[serde(default)]
    pub is_compilation: bool,
    pub album_artist: Option<String>,
    pub original_album: Option<String>,
    pub original_year: Option<i32>,
    pub acoustid_fingerprint: Option<String>,
    pub musicbrainz_recording_id: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbSkippedFile {
    pub id: String,
    pub file_path: String,
    pub file_name: String,
    pub category: String,
    pub diagnostic_error: String,
    pub timestamp: String,
    pub is_ignored: bool,
    #[serde(default)]
    pub mtime: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMtimeCheck {
    pub file_path: String,
    pub mtime: i64,
    pub file_size: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageAccessibilityReport {
    pub mount_id: String,
    pub name: String,
    pub mount_path: String,
    pub is_accessible: bool,
    pub status: String,
    pub tracks_count: i64,
    pub releases_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbArtworkCacheState {
    pub id: String,
    pub entity_type: String,
    pub source_path: String,
    pub cache_path: Option<String>,
    pub status: String, // "cached", "not_found", "failed"
    pub source_mtime: i64,
    pub file_size: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbCanonicalArtist {
    pub id: String,
    pub name: String,
    pub sort_name: Option<String>,
    pub mbid: Option<String>,
    pub apple_artist_id: Option<String>,
    pub portrait_url: Option<String>,
    pub portrait_status: String,
    pub portrait_checked_at: Option<i64>,
    pub bio_summary: Option<String>,
    pub era_active: Option<String>,
    pub primary_role: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateArtistEditorialPayload {
    pub bio_summary: Option<String>,
    pub era_active: Option<String>,
    pub primary_role: Option<String>,
    pub mbid: Option<String>,
    pub apple_artist_id: Option<String>,
    pub portrait_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbArtistSummary {
    pub id: String,
    pub name: String,
    pub sort_name: Option<String>,
    pub portrait_url: Option<String>,
    pub portrait_status: String,
    pub primary_role: String,
    pub albums_count: i64,
    pub tracks_count: i64,
    pub roles: Vec<String>,
    pub era_active: Option<String>,
    pub bio_summary: Option<String>,
    pub mbid: Option<String>,
    pub apple_artist_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbArtistCreditItem {
    pub track_id: String,
    pub track_title: String,
    pub track_number: Option<i32>,
    pub release_id: String,
    pub release_title: String,
    pub release_year: Option<i32>,
    pub role: String,
    pub format: String,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub dr_score: Option<i32>,
    pub duration_secs: f64,
    pub full_artist_credit: String,
    pub co_artists: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbArtistDetail {
    pub artist: DbCanonicalArtist,
    pub albums_count: i64,
    pub tracks_count: i64,
    pub roles: Vec<String>,
    pub discography: Vec<DbRelease>,
    pub appearing_tracks: Vec<DbArtistCreditItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbCatalogSearchResults {
    pub albums: Vec<DbRelease>,
    pub tracks: Vec<DbTrack>,
    pub artists: Vec<DbArtistSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbPlaylist {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub cover_art_url: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub tags: Option<String>,
    pub listening_notes: Option<String>,
    #[serde(default)]
    pub tracks_count: i64,
    #[serde(default)]
    pub total_duration_secs: f64,
    #[serde(default)]
    pub format_breakdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbPlaylistWithTracks {
    #[serde(flatten)]
    pub playlist: DbPlaylist,
    pub tracks: Vec<DbTrack>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbCommitQueueBatch {
    pub id: String,
    pub description: Option<String>,
    pub total_tracks: i64,
    pub destination: String,
    pub force_override: bool,
    pub status: String,
    pub created_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbCommitQueueItem {
    pub id: String,
    pub batch_id: String,
    pub track_id: String,
    pub file_path: String,
    pub mount_id: String,
    pub payload_json: String,
    pub backup_json: String,
    pub expected_crc: Option<String>,
    pub status: String,
    pub retry_count: i64,
    pub error_message: Option<String>,
    pub written_bytes: i64,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewCommitItem {
    pub id: String,
    pub track_id: String,
    pub file_path: String,
    pub mount_id: String,
    pub payload_json: String,
    pub backup_json: String,
    pub expected_crc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitQueueSummary {
    pub total_batches: i64,
    pub active_batch_id: Option<String>,
    pub active_batch_description: Option<String>,
    pub pending_items: i64,
    pub inflight_items: i64,
    pub completed_items: i64,
    pub failed_items: i64,
    pub total_written_bytes: i64,
    pub is_paused: bool,
    pub is_empty: bool,
}


pub fn check_directory_accessible_sync(path_str: &str) -> bool {
    let norm = path_str.replace('/', "\\");
    if norm.starts_with(r"\\") {
        let parts: Vec<&str> = norm
            .trim_start_matches('\\')
            .split('\\')
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(host) = parts.first() {
            use std::net::{TcpStream, ToSocketAddrs};
            use std::time::Duration;
            let addr = format!("{}:445", host);
            let is_host_up = addr
                .to_socket_addrs()
                .ok()
                .and_then(|mut iter| iter.next())
                .map(|sock_addr| TcpStream::connect_timeout(&sock_addr, Duration::from_millis(2000)).is_ok())
                .unwrap_or(false);
            if !is_host_up {
                return false;
            }
        }
    }

    let p = std::path::Path::new(path_str);
    if !p.exists() || !p.is_dir() {
        return false;
    }
    std::fs::read_dir(p).is_ok()
}

#[cfg(feature = "desktop")]
pub async fn is_directory_accessible(path_str: &str) -> bool {
    let p = path_str.to_string();
    let task = tokio::task::spawn_blocking(move || check_directory_accessible_sync(&p));

    match tokio::time::timeout(std::time::Duration::from_millis(4000), task).await {
        Ok(Ok(res)) => res,
        _ => false,
    }
}

pub struct DbOperations;

impl DbOperations {
    // Storage Mounts
    pub fn get_storage_mounts(conn: &Connection) -> Result<Vec<DbStorageMount>> {
        let mut stmt = conn.prepare(
            "SELECT id, name, mount_path, mount_type, file_system, total_bytes, used_bytes,
                    is_readonly_locked, status, health_score, smart_ok, temp_celsius, last_seen_timestamp
             FROM storage_mounts ORDER BY name ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(DbStorageMount {
                id: row.get(0)?,
                name: row.get(1)?,
                mount_path: row.get(2)?,
                r#type: row.get(3)?,
                file_system: row.get(4)?,
                total_bytes: row.get(5)?,
                used_bytes: row.get(6)?,
                is_read_only_locked: row.get::<_, i32>(7)? != 0,
                status: row.get(8)?,
                health_score: row.get(9)?,
                smart_ok: row.get::<_, i32>(10)? != 0,
                temp_celsius: row.get(11)?,
                last_seen_timestamp: row.get(12)?,
            })
        })?;

        let mut mounts = Vec::new();
        for r in rows {
            mounts.push(r?);
        }
        Ok(mounts)
    }

    pub fn upsert_storage_mount(conn: &Connection, mount: &DbStorageMount) -> Result<()> {
        conn.execute(
            "INSERT INTO storage_mounts (
                id, name, mount_path, mount_type, file_system, total_bytes, used_bytes,
                is_readonly_locked, status, health_score, smart_ok, temp_celsius, last_seen_timestamp
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
            ON CONFLICT(id) DO UPDATE SET
                name=excluded.name,
                mount_path=excluded.mount_path,
                mount_type=excluded.mount_type,
                file_system=excluded.file_system,
                total_bytes=excluded.total_bytes,
                used_bytes=excluded.used_bytes,
                is_readonly_locked=excluded.is_readonly_locked,
                status=excluded.status,
                health_score=excluded.health_score,
                smart_ok=excluded.smart_ok,
                temp_celsius=excluded.temp_celsius,
                last_seen_timestamp=excluded.last_seen_timestamp",
            params![
                mount.id,
                mount.name,
                mount.mount_path,
                mount.r#type,
                mount.file_system,
                mount.total_bytes,
                mount.used_bytes,
                if mount.is_read_only_locked { 1 } else { 0 },
                mount.status,
                mount.health_score,
                if mount.smart_ok { 1 } else { 0 },
                mount.temp_celsius,
                mount.last_seen_timestamp,
            ],
        )?;
        Ok(())
    }

    pub fn set_mount_status(conn: &Connection, mount_id: &str, status: &str) -> Result<()> {
        let is_online = status == "online" || status == "scanning";
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE storage_mounts SET status = ?1, last_seen_timestamp = ?2 WHERE id = ?3",
            params![status, now, mount_id],
        )?;

        // Update all tracks for this mount
        conn.execute(
            "UPDATE tracks SET is_online = ?1 WHERE mount_id = ?2",
            params![if is_online { 1 } else { 0 }, mount_id],
        )?;

        Ok(())
    }

    pub fn toggle_mount_lock(conn: &Connection, mount_id: &str) -> Result<bool> {
        let mut stmt = conn.prepare("SELECT is_readonly_locked FROM storage_mounts WHERE id = ?1")?;
        let current_lock: i32 = stmt.query_row(params![mount_id], |r| r.get(0))?;
        let new_lock = if current_lock == 0 { 1 } else { 0 };

        conn.execute(
            "UPDATE storage_mounts SET is_readonly_locked = ?1 WHERE id = ?2",
            params![new_lock, mount_id],
        )?;

        Ok(new_lock != 0)
    }

    pub fn delete_storage_mount(conn: &Connection, mount_id: &str) -> Result<()> {
        conn.execute("DELETE FROM tracks WHERE mount_id = ?1", params![mount_id])?;
        conn.execute("DELETE FROM watched_folders WHERE mount_id = ?1", params![mount_id])?;
        conn.execute("DELETE FROM storage_mounts WHERE id = ?1", params![mount_id])?;
        let _ = conn.execute(
            "DELETE FROM releases WHERE id NOT IN (SELECT DISTINCT release_id FROM tracks)",
            [],
        );
        Ok(())
    }

    pub fn ensure_mount_for_path(
        conn: &Connection,
        path: &str,
        preferred_mount_id: Option<&str>,
    ) -> Result<String> {
        // 1. If preferred_mount_id is provided, check if it actually exists in storage_mounts
        if let Some(pref_id) = preferred_mount_id {
            if !pref_id.is_empty() {
                let exists: bool = conn
                    .query_row(
                        "SELECT 1 FROM storage_mounts WHERE id = ?1 LIMIT 1",
                        params![pref_id],
                        |_| Ok(true),
                    )
                    .unwrap_or(false);
                if exists {
                    return Ok(pref_id.to_string());
                }
            }
        }

        // 2. Fetch existing storage mounts and check if any covers this path
        let existing_mounts = Self::get_storage_mounts(conn).unwrap_or_default();
        let norm_path = path.replace('/', "\\").to_lowercase();
        let trimmed_norm_path = norm_path.trim_end_matches('\\');

        for m in &existing_mounts {
            let m_norm = m.mount_path.replace('/', "\\").to_lowercase();
            let m_trimmed = m_norm.trim_end_matches('\\');

            if !m_trimmed.is_empty() {
                if trimmed_norm_path == m_trimmed
                    || trimmed_norm_path.starts_with(&format!("{}\\", m_trimmed))
                    || (m_trimmed.ends_with(':') && trimmed_norm_path.starts_with(m_trimmed))
                {
                    return Ok(m.id.clone());
                }
            }
        }

        // 3. Derive canonical mount details from path
        let raw_path = path.replace('/', "\\");
        let (mount_id, mount_name, mount_path, mount_type, file_system) = {
            let is_win_drive = if raw_path.len() >= 2 {
                let bytes = raw_path.as_bytes();
                bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
            } else {
                false
            };

            if is_win_drive {
                let drive_char = raw_path.chars().next().unwrap().to_ascii_uppercase();
                let clean_id = format!("mount-{}_", drive_char.to_ascii_lowercase());
                let name = format!("Drive {}: (Local Audio Disk)", drive_char);
                let m_path = format!("{}:\\", drive_char);
                (clean_id, name, m_path, "local_disk".to_string(), "NTFS".to_string())
            } else if raw_path.starts_with("\\\\") {
                let parts: Vec<&str> = raw_path
                    .trim_start_matches('\\')
                    .split('\\')
                    .filter(|s| !s.is_empty())
                    .collect();
                let share_root = if parts.len() >= 2 {
                    format!("\\\\{}\\{}", parts[0], parts[1])
                } else if !parts.is_empty() {
                    format!("\\\\{}", parts[0])
                } else {
                    "\\\\network-share".to_string()
                };
                let clean_id = format!(
                    "mount-{}",
                    share_root.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "_")
                );
                let name = format!("Network Storage ({})", share_root);
                (clean_id, name, share_root, "nas_array".to_string(), "ZFS".to_string())
            } else if path.starts_with('/') {
                let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
                let root_str = if parts.len() >= 2 && parts[0] == "Volumes" {
                    format!("/Volumes/{}", parts[1])
                } else if !parts.is_empty() {
                    format!("/{}", parts[0])
                } else {
                    "/".to_string()
                };
                let clean_id = format!(
                    "mount-{}",
                    root_str.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "_")
                );
                let name = format!("Storage Volume ({})", root_str);
                (clean_id, name, root_str, "local_disk".to_string(), "APFS".to_string())
            } else {
                (
                    "mount-local".to_string(),
                    "Local Storage".to_string(),
                    raw_path.clone(),
                    "local_disk".to_string(),
                    "NTFS".to_string(),
                )
            }
        };

        // 4. Upsert this new storage mount into database
        let new_mount = DbStorageMount {
            id: mount_id.clone(),
            name: mount_name,
            mount_path,
            r#type: mount_type,
            file_system,
            total_bytes: 1_000_000_000_000,
            used_bytes: 450_000_000_000,
            is_read_only_locked: false,
            status: "online".to_string(),
            health_score: "healthy".to_string(),
            smart_ok: true,
            temp_celsius: 34.0,
            last_seen_timestamp: Utc::now().to_rfc3339(),
        };

        Self::upsert_storage_mount(conn, &new_mount)?;
        Ok(mount_id)
    }

    // Watched Folders
    pub fn get_watched_folders(conn: &Connection) -> Result<Vec<DbWatchedFolder>> {
        let mut stmt = conn.prepare(
            "SELECT wf.id, wf.mount_id, wf.folder_path, wf.display_name, wf.scan_mode, wf.ignore_patterns, wf.is_enabled, wf.last_scanned_timestamp,
             (SELECT COUNT(*) FROM tracks t WHERE t.file_path LIKE wf.folder_path || '%') AS track_count
             FROM watched_folders wf ORDER BY wf.folder_path ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(DbWatchedFolder {
                id: row.get(0)?,
                mount_id: row.get(1)?,
                folder_path: row.get(2)?,
                display_name: row.get(3)?,
                scan_mode: row.get(4)?,
                ignore_patterns: row.get(5)?,
                is_enabled: row.get::<_, i32>(6)? != 0,
                last_scanned_timestamp: row.get(7)?,
                track_count: row.get(8).ok(),
            })
        })?;

        let mut folders = Vec::new();
        for r in rows {
            folders.push(r?);
        }
        Ok(folders)
    }

    pub fn upsert_watched_folder(conn: &Connection, folder: &DbWatchedFolder) -> Result<()> {
        let valid_mount_id = Self::ensure_mount_for_path(conn, &folder.folder_path, Some(&folder.mount_id))?;

        let existing_id: Option<String> = conn
            .query_row(
                "SELECT id FROM watched_folders WHERE folder_path = ?1 LIMIT 1",
                params![folder.folder_path],
                |r| r.get(0),
            )
            .ok();
        let target_id = existing_id.unwrap_or_else(|| folder.id.clone());

        conn.execute(
            "INSERT INTO watched_folders (
                id, mount_id, folder_path, display_name, scan_mode, ignore_patterns, is_enabled, last_scanned_timestamp
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                mount_id=excluded.mount_id,
                folder_path=excluded.folder_path,
                display_name=excluded.display_name,
                scan_mode=excluded.scan_mode,
                ignore_patterns=excluded.ignore_patterns,
                is_enabled=excluded.is_enabled,
                last_scanned_timestamp=excluded.last_scanned_timestamp",
            params![
                target_id,
                valid_mount_id,
                folder.folder_path,
                folder.display_name,
                folder.scan_mode,
                folder.ignore_patterns,
                if folder.is_enabled { 1 } else { 0 },
                folder.last_scanned_timestamp,
            ],
        )?;
        Ok(())
    }

    pub fn delete_watched_folder(conn: &Connection, folder_id: &str) -> Result<()> {
        conn.execute("DELETE FROM watched_folders WHERE id = ?1", params![folder_id])?;
        Ok(())
    }

    // Releases
    const RELEASE_EFFECTIVE_SELECT: &'static str = "
        r.id,
        COALESCE(NULLIF(TRIM(ov_album.value_text), ''), r.title),
        r.folder_path,
        r.folder_name,
        COALESCE(NULLIF(TRIM(ov_album_artist.value_text), ''), r.artist_credit),
        COALESCE(NULLIF(TRIM(ov_comp.value_text), ''), r.composer_name),
        COALESCE(CAST(NULLIF(TRIM(ov_rel_year.value_text), '') AS INTEGER), r.release_year),
        COALESCE(NULLIF(TRIM(ov_genre.value_text), ''), r.genre_tags),
        r.front_cover_url,
        r.backdrop_url,
        r.target_folder_path,
        r.is_compilation,
        r.physical_combo_title,
        r.created_at,
        r.master_album_id,
        r.is_favorite,
        r.scan_cover_hash,
        r.scan_cover_source";

    const RELEASE_OVERLAY_JOINS: &'static str = "
        LEFT JOIN metadata_overlays ov_album
            ON ov_album.entity_type = 'release' AND ov_album.entity_id = r.id AND ov_album.field_name = 'album'
        LEFT JOIN metadata_overlays ov_album_artist
            ON ov_album_artist.entity_type = 'release' AND ov_album_artist.entity_id = r.id AND ov_album_artist.field_name = 'album_artist'
        LEFT JOIN metadata_overlays ov_rel_year
            ON ov_rel_year.entity_type = 'release' AND ov_rel_year.entity_id = r.id AND ov_rel_year.field_name = 'year'
        LEFT JOIN metadata_overlays ov_comp
            ON ov_comp.entity_type = 'release' AND ov_comp.entity_id = r.id AND ov_comp.field_name = 'composer'
        LEFT JOIN metadata_overlays ov_genre
            ON ov_genre.entity_type = 'release' AND ov_genre.entity_id = r.id AND ov_genre.field_name = 'genre'";

    const TRACK_EFFECTIVE_SELECT: &'static str = "
        t.id,
        t.release_id,
        t.mount_id,
        t.folder_path,
        t.folder_name,
        t.file_path,
        t.file_name,
        t.file_size,
        t.mtime,
        COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title),
        COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), t.artist_credit),
        COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title),
        COALESCE(
            CAST(NULLIF(TRIM(ov_trk_year.value_text), '') AS INTEGER),
            CAST(NULLIF(TRIM(ov_rel_year.value_text), '') AS INTEGER),
            t.release_year,
            r.release_year
        ),
        t.track_number,
        COALESCE(NULLIF(TRIM(ov_genre.value_text), ''), t.genre),
        COALESCE(NULLIF(TRIM(ov_comp.value_text), ''), t.composer),
        t.duration_secs,
        t.format,
        t.sample_rate,
        t.bit_depth,
        t.channels,
        t.dr_score,
        t.has_embedded_art,
        t.sidecar_status,
        t.sidecar_edits_json,
        t.is_online,
        t.work_title,
        t.movement_number,
        t.movement_title,
        t.is_compilation,
        COALESCE(
            NULLIF(TRIM(ov_album_artist.value_text), ''),
            NULLIF(TRIM(t.album_artist), ''),
            NULLIF(TRIM(r.artist_credit), '')
        ),
        t.original_album,
        t.original_year,
        t.acoustid_fingerprint,
        t.musicbrainz_recording_id,
        t.created_at,
        t.disc_number";

    const TRACK_OVERLAY_JOINS: &'static str = "
        LEFT JOIN releases r ON r.id = t.release_id
        LEFT JOIN metadata_overlays ov_album
            ON ov_album.entity_type = 'release' AND ov_album.entity_id = t.release_id AND ov_album.field_name = 'album'
        LEFT JOIN metadata_overlays ov_album_artist
            ON ov_album_artist.entity_type = 'release' AND ov_album_artist.entity_id = t.release_id AND ov_album_artist.field_name = 'album_artist'
        LEFT JOIN metadata_overlays ov_rel_year
            ON ov_rel_year.entity_type = 'release' AND ov_rel_year.entity_id = t.release_id AND ov_rel_year.field_name = 'year'
        LEFT JOIN metadata_overlays ov_comp
            ON ov_comp.entity_type = 'release' AND ov_comp.entity_id = t.release_id AND ov_comp.field_name = 'composer'
        LEFT JOIN metadata_overlays ov_genre
            ON ov_genre.entity_type = 'release' AND ov_genre.entity_id = t.release_id AND ov_genre.field_name = 'genre'
        LEFT JOIN metadata_overlays ov_trk_title
            ON ov_trk_title.entity_type = 'track' AND ov_trk_title.entity_id = t.id AND ov_trk_title.field_name = 'track_title'
        LEFT JOIN metadata_overlays ov_trk_artist
            ON ov_trk_artist.entity_type = 'track' AND ov_trk_artist.entity_id = t.id AND ov_trk_artist.field_name = 'track_artist'
        LEFT JOIN metadata_overlays ov_trk_year
            ON ov_trk_year.entity_type = 'track' AND ov_trk_year.entity_id = t.id AND ov_trk_year.field_name = 'year'";

    fn map_db_release_row(row: &rusqlite::Row<'_>) -> Result<DbRelease> {
        Ok(DbRelease {
            id: row.get(0)?,
            title: row.get(1)?,
            folder_path: row.get(2)?,
            folder_name: row.get(3)?,
            artist_credit: row.get(4)?,
            composer_name: row.get(5)?,
            release_year: row.get(6)?,
            genre_tags: row.get(7)?,
            front_cover_url: row.get(8)?,
            backdrop_url: row.get(9)?,
            target_folder_path: row.get(10)?,
            is_compilation: row.get::<_, i32>(11).unwrap_or(0) != 0,
            physical_combo_title: row.get(12)?,
            created_at: row.get(13)?,
            master_album_id: row.get(14)?,
            is_favorite: row.get::<_, i32>(15).unwrap_or(0) != 0,
            scan_cover_hash: row.get(16).ok().flatten(),
            scan_cover_source: row.get(17).ok().flatten(),
        })
    }

    fn map_db_track_row(row: &rusqlite::Row<'_>) -> Result<DbTrack> {
        Ok(DbTrack {
            id: row.get(0)?,
            release_id: row.get(1)?,
            mount_id: row.get(2)?,
            folder_path: row.get(3)?,
            folder_name: row.get(4)?,
            file_path: row.get(5)?,
            file_name: row.get(6)?,
            file_size: row.get(7)?,
            mtime: row.get(8)?,
            title: row.get(9)?,
            artist_credit: row.get(10)?,
            album_title: row.get(11)?,
            release_year: row.get(12)?,
            track_number: row.get(13)?,
            disc_number: row.get(36)?,
            genre: row.get(14)?,
            composer: row.get(15)?,
            duration_secs: row.get(16)?,
            format: row.get(17)?,
            sample_rate: row.get(18)?,
            bit_depth: row.get(19)?,
            channels: row.get(20)?,
            dr_score: row.get(21)?,
            has_embedded_art: row.get::<_, i32>(22)? != 0,
            sidecar_status: row.get(23)?,
            sidecar_edits_json: row.get(24)?,
            is_online: row.get::<_, i32>(25)? != 0,
            work_title: row.get(26)?,
            movement_number: row.get(27)?,
            movement_title: row.get(28)?,
            is_compilation: row.get::<_, i32>(29).unwrap_or(0) != 0,
            album_artist: row.get(30)?,
            original_album: row.get(31)?,
            original_year: row.get(32)?,
            acoustid_fingerprint: row.get(33)?,
            musicbrainz_recording_id: row.get(34)?,
            created_at: row.get(35)?,
        })
    }

    pub fn get_releases(conn: &Connection, only_online: Option<bool>) -> Result<Vec<DbRelease>> {
        Self::get_releases_page(conn, only_online, i64::MAX, 0)
    }

    pub fn get_releases_page(conn: &Connection, only_online: Option<bool>, limit: i64, offset: i64) -> Result<Vec<DbRelease>> {
        let where_clause = if only_online.unwrap_or(false) {
            "WHERE EXISTS (SELECT 1 FROM tracks t WHERE t.release_id = r.id AND t.is_online = 1)"
        } else {
            ""
        };
        let sql = format!(
            "SELECT DISTINCT {}
             FROM releases r
             {}
             {}
             ORDER BY COALESCE(NULLIF(TRIM(ov_album.value_text), ''), r.title) ASC, r.id ASC LIMIT ?1 OFFSET ?2",
            Self::RELEASE_EFFECTIVE_SELECT,
            Self::RELEASE_OVERLAY_JOINS,
            where_clause
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit, offset], Self::map_db_release_row)?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn upsert_releases_batch(conn: &mut Connection, releases: &[DbRelease]) -> Result<()> {
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO releases (
                    id, title, folder_path, folder_name, artist_credit, composer_name,
                    release_year, genre_tags, front_cover_url, backdrop_url, target_folder_path,
                    is_compilation, physical_combo_title, created_at, master_album_id,
                    scan_cover_hash, scan_cover_source
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                ON CONFLICT(id) DO UPDATE SET
                    title=excluded.title,
                    folder_path=excluded.folder_path,
                    folder_name=excluded.folder_name,
                    artist_credit=excluded.artist_credit,
                    composer_name=COALESCE(excluded.composer_name, releases.composer_name),
                    release_year=COALESCE(excluded.release_year, releases.release_year),
                    genre_tags=COALESCE(excluded.genre_tags, releases.genre_tags),
                    front_cover_url=COALESCE(excluded.front_cover_url, releases.front_cover_url),
                    backdrop_url=COALESCE(excluded.backdrop_url, releases.backdrop_url),
                    target_folder_path=COALESCE(excluded.target_folder_path, releases.target_folder_path),
                    is_compilation=excluded.is_compilation,
                    physical_combo_title=COALESCE(excluded.physical_combo_title, releases.physical_combo_title),
                    master_album_id=COALESCE(excluded.master_album_id, releases.master_album_id),
                    scan_cover_hash=COALESCE(excluded.scan_cover_hash, releases.scan_cover_hash),
                    scan_cover_source=COALESCE(excluded.scan_cover_source, releases.scan_cover_source)",
            )?;

            for rel in releases {
                stmt.execute(params![
                    rel.id,
                    rel.title,
                    rel.folder_path,
                    rel.folder_name,
                    rel.artist_credit,
                    rel.composer_name,
                    rel.release_year,
                    rel.genre_tags,
                    rel.front_cover_url,
                    rel.backdrop_url,
                    rel.target_folder_path,
                    if rel.is_compilation { 1 } else { 0 },
                    rel.physical_combo_title,
                    rel.created_at,
                    rel.master_album_id,
                    rel.scan_cover_hash,
                    rel.scan_cover_source,
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    // Master Albums & Versions
    pub fn get_master_albums(conn: &Connection) -> Result<Vec<DbMasterAlbum>> {
        let mut stmt = conn.prepare(
            "SELECT id, canonical_title, canonical_artist, default_release_id, created_at
             FROM master_albums
             ORDER BY canonical_title ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(DbMasterAlbum {
                id: row.get(0)?,
                canonical_title: row.get(1)?,
                canonical_artist: row.get(2)?,
                default_release_id: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_album_versions(conn: &Connection, master_album_id: &str) -> Result<Vec<AlbumVersionSummary>> {
        let mut stmt = conn.prepare(
            "SELECT 
                r.id,
                r.title,
                r.release_year,
                r.folder_path,
                (COALESCE(m.default_release_id, '') = r.id) AS is_default,
                COALESCE(MAX(t.is_online), 0) AS is_online,
                COUNT(t.id) AS track_count,
                MAX(t.sample_rate) AS max_sample_rate,
                MAX(t.bit_depth) AS max_bit_depth,
                AVG(CASE WHEN t.dr_score IS NOT NULL AND t.dr_score > 0 THEN t.dr_score ELSE NULL END) AS avg_dr_score,
                GROUP_CONCAT(DISTINCT t.format) AS formats,
                MAX(CASE WHEN upper(t.format) IN ('DSF', 'DFF', 'DSDIFF') THEN 1 ELSE 0 END) AS has_dsd
             FROM releases r
             LEFT JOIN master_albums m ON m.id = r.master_album_id
             LEFT JOIN tracks t ON t.release_id = r.id
             WHERE r.master_album_id = ?1
             GROUP BY r.id
             ORDER BY (COALESCE(m.default_release_id, '') = r.id) DESC, r.release_year ASC, r.title ASC",
        )?;

        let rows = stmt.query_map(params![master_album_id], |row| {
            let release_id: String = row.get(0)?;
            let title: String = row.get(1)?;
            let release_year: Option<i32> = row.get(2)?;
            let folder_path: String = row.get(3)?;
            let is_default: bool = row.get::<_, i32>(4)? != 0;
            let is_online: bool = row.get::<_, i32>(5)? != 0;
            let track_count: i64 = row.get(6)?;
            let max_sample_rate: Option<u32> = row.get(7)?;
            let max_bit_depth: Option<u8> = row.get(8)?;
            let avg_dr_score: Option<f64> = row.get(9)?;
            let formats_str: Option<String> = row.get(10)?;
            let has_dsd: bool = row.get::<_, i32>(11)? != 0;

            let format_summary = if has_dsd {
                match max_sample_rate {
                    Some(2_822_400) => "DSD64 (2.8MHz)".to_string(),
                    Some(5_644_800) => "DSD128 (5.6MHz)".to_string(),
                    Some(11_289_600) => "DSD256 (11.2MHz)".to_string(),
                    Some(22_579_200) => "DSD512 (22.6MHz)".to_string(),
                    Some(r) => format!("DSD ({:.1}MHz)", r as f64 / 1_000_000.0),
                    None => "DSD".to_string(),
                }
            } else {
                let fmt = formats_str.as_deref().unwrap_or("FLAC");
                match (max_sample_rate, max_bit_depth) {
                    (Some(rate), Some(bits)) => {
                        let khz = if rate % 1000 == 0 {
                            format!("{}kHz", rate / 1000)
                        } else {
                            format!("{:.1}kHz", rate as f64 / 1000.0)
                        };
                        format!("{} {}/{}bit", fmt, khz, bits)
                    }
                    (Some(rate), None) => {
                        let khz = if rate % 1000 == 0 {
                            format!("{}kHz", rate / 1000)
                        } else {
                            format!("{:.1}kHz", rate as f64 / 1000.0)
                        };
                        format!("{} {}", fmt, khz)
                    }
                    _ => fmt.to_string(),
                }
            };

            Ok(AlbumVersionSummary {
                release_id,
                title,
                release_year,
                format_summary,
                max_sample_rate,
                max_bit_depth,
                avg_dr_score,
                track_count,
                is_default,
                is_online,
                folder_path,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn set_default_release_version(
        conn: &mut Connection,
        master_album_id: &str,
        release_id: &str,
    ) -> Result<()> {
        conn.execute(
            "UPDATE master_albums SET default_release_id = ?1 WHERE id = ?2",
            params![release_id, master_album_id],
        )?;
        Ok(())
    }

    pub fn group_releases_into_master(
        conn: &mut Connection,
        master_album_id: Option<String>,
        canonical_title: &str,
        canonical_artist: &str,
        release_ids: &[String],
        default_release_id: Option<String>,
    ) -> Result<String> {
        let master_id = master_album_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let now = chrono::Utc::now().timestamp();
        let default_rel = default_release_id.or_else(|| release_ids.first().cloned());

        let tx = conn.transaction()?;
        {
            tx.execute(
                "INSERT INTO master_albums (id, canonical_title, canonical_artist, default_release_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(id) DO UPDATE SET
                     canonical_title = excluded.canonical_title,
                     canonical_artist = excluded.canonical_artist,
                     default_release_id = COALESCE(excluded.default_release_id, master_albums.default_release_id)",
                params![master_id, canonical_title, canonical_artist, default_rel, now],
            )?;

            for rel_id in release_ids {
                tx.execute(
                    "UPDATE releases SET master_album_id = ?1 WHERE id = ?2",
                    params![master_id, rel_id],
                )?;
            }
        }
        tx.commit()?;
        Ok(master_id)
    }

    pub fn ungroup_release_from_master(conn: &mut Connection, release_id: &str) -> Result<()> {
        let tx = conn.transaction()?;
        {
            let master_id: Option<String> = tx
                .query_row(
                    "SELECT master_album_id FROM releases WHERE id = ?1",
                    params![release_id],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();

            tx.execute(
                "UPDATE releases SET master_album_id = NULL WHERE id = ?1",
                params![release_id],
            )?;

            if let Some(mid) = master_id {
                let remaining: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM releases WHERE master_album_id = ?1",
                    params![mid],
                    |row| row.get(0),
                )?;
                if remaining == 0 {
                    tx.execute("DELETE FROM master_albums WHERE id = ?1", params![mid])?;
                } else {
                    let default_rel: Option<String> = tx
                        .query_row(
                            "SELECT default_release_id FROM master_albums WHERE id = ?1",
                            params![mid],
                            |row| row.get(0),
                        )
                        .optional()?
                        .flatten();
                    if default_rel.as_deref() == Some(release_id) {
                        let next_default: Option<String> = tx
                            .query_row(
                                "SELECT id FROM releases WHERE master_album_id = ?1 LIMIT 1",
                                params![mid],
                                |row| row.get(0),
                            )
                            .optional()?;
                        tx.execute(
                            "UPDATE master_albums SET default_release_id = ?1 WHERE id = ?2",
                            params![next_default, mid],
                        )?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    // Tracks
    pub fn get_tracks(
        conn: &Connection,
        limit: Option<i64>,
        offset: Option<i64>,
        only_online: Option<bool>,
    ) -> Result<Vec<DbTrack>> {
        let where_clause = if only_online.unwrap_or(false) {
            "WHERE t.is_online = 1"
        } else {
            ""
        };

        let pagination_clause = match (limit, offset) {
            (Some(l), Some(o)) => format!("LIMIT {} OFFSET {}", l, o),
            (Some(l), None) => format!("LIMIT {}", l),
            _ => "".to_string(),
        };

        let sql = format!(
            "SELECT {}
             FROM tracks t
             {}
             {}
             ORDER BY COALESCE(NULLIF(TRIM(ov_album.value_text), ''), t.album_title) ASC,
                      t.track_number ASC {}",
            Self::TRACK_EFFECTIVE_SELECT,
            Self::TRACK_OVERLAY_JOINS,
            where_clause,
            pagination_clause
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], Self::map_db_track_row)?;

        let mut tracks = Vec::new();
        for r in rows {
            tracks.push(r?);
        }
        Ok(tracks)
    }

    pub fn get_offline_counts(conn: &Connection) -> Result<(i64, i64)> {
        let mut stmt_trk = conn.prepare("SELECT COUNT(*) FROM tracks WHERE is_online = 0")?;
        let offline_tracks: i64 = stmt_trk.query_row([], |r| r.get(0))?;

        let mut stmt_rel = conn.prepare(
            "SELECT COUNT(*) FROM releases WHERE id NOT IN (SELECT DISTINCT release_id FROM tracks WHERE is_online = 1)"
        )?;
        let offline_releases: i64 = stmt_rel.query_row([], |r| r.get(0))?;

        Ok((offline_tracks, offline_releases))
    }

    pub fn upsert_tracks_batch(conn: &mut Connection, tracks: &[DbTrack]) -> Result<()> {
        // Pre-resolve and ensure all referenced mounts exist in storage_mounts
        let mut resolved_mounts: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for t in tracks {
            if !resolved_mounts.contains_key(&t.mount_id) {
                let valid_id = Self::ensure_mount_for_path(conn, &t.folder_path, Some(&t.mount_id))
                    .unwrap_or_else(|_| t.mount_id.clone());
                resolved_mounts.insert(t.mount_id.clone(), valid_id);
            }
        }

        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO tracks (
                    id, release_id, mount_id, folder_path, folder_name, file_path, file_name,
                    file_size, mtime, title, artist_credit, album_title, release_year, track_number,
                    genre, composer, duration_secs, format, sample_rate, bit_depth, channels,
                    dr_score, has_embedded_art, sidecar_status, sidecar_edits_json, is_online,
                    work_title, movement_number, movement_title,
                    is_compilation, album_artist, original_album, original_year,
                    acoustid_fingerprint, musicbrainz_recording_id, created_at, disc_number
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                          ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30,
                          ?31, ?32, ?33, ?34, ?35, ?36, ?37)
                ON CONFLICT(file_path) DO UPDATE SET
                    release_id=excluded.release_id,
                    mount_id=excluded.mount_id,
                    folder_path=excluded.folder_path,
                    folder_name=excluded.folder_name,
                    file_size=excluded.file_size,
                    mtime=excluded.mtime,
                    title=excluded.title,
                    artist_credit=excluded.artist_credit,
                    album_title=excluded.album_title,
                    release_year=excluded.release_year,
                    track_number=excluded.track_number,
                    disc_number=COALESCE(excluded.disc_number, tracks.disc_number),
                    genre=excluded.genre,
                    composer=excluded.composer,
                    duration_secs=excluded.duration_secs,
                    format=excluded.format,
                    sample_rate=excluded.sample_rate,
                    bit_depth=excluded.bit_depth,
                    channels=excluded.channels,
                    dr_score=excluded.dr_score,
                    has_embedded_art=excluded.has_embedded_art,
                    sidecar_status=excluded.sidecar_status,
                    sidecar_edits_json=excluded.sidecar_edits_json,
                    is_online=excluded.is_online,
                    work_title=excluded.work_title,
                    movement_number=excluded.movement_number,
                    movement_title=excluded.movement_title,
                    is_compilation=excluded.is_compilation,
                    album_artist=COALESCE(excluded.album_artist, tracks.album_artist),
                    original_album=COALESCE(excluded.original_album, tracks.original_album),
                    original_year=COALESCE(excluded.original_year, tracks.original_year),
                    acoustid_fingerprint=COALESCE(excluded.acoustid_fingerprint, tracks.acoustid_fingerprint),
                    musicbrainz_recording_id=COALESCE(excluded.musicbrainz_recording_id, tracks.musicbrainz_recording_id)",
            )?;

            for t in tracks {
                let mount_id = resolved_mounts.get(&t.mount_id).unwrap_or(&t.mount_id);
                stmt.execute(params![
                    t.id,
                    t.release_id,
                    mount_id,
                    t.folder_path,
                    t.folder_name,
                    t.file_path,
                    t.file_name,
                    t.file_size,
                    t.mtime,
                    t.title,
                    t.artist_credit,
                    t.album_title,
                    t.release_year,
                    t.track_number,
                    t.genre,
                    t.composer,
                    t.duration_secs,
                    t.format,
                    t.sample_rate,
                    t.bit_depth,
                    t.channels,
                    t.dr_score,
                    if t.has_embedded_art { 1 } else { 0 },
                    t.sidecar_status,
                    t.sidecar_edits_json,
                    if t.is_online { 1 } else { 0 },
                    t.work_title,
                    t.movement_number,
                    t.movement_title,
                    if t.is_compilation { 1 } else { 0 },
                    t.album_artist,
                    t.original_album,
                    t.original_year,
                    t.acoustid_fingerprint,
                    t.musicbrainz_recording_id,
                    t.created_at,
                    t.disc_number,
                ])?;
                super::curate_identity::sync_track(&tx, &t.id, Some(&t.file_path))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_unfingerprinted_tracks(conn: &Connection, limit: usize) -> Result<Vec<(String, String)>> {
        let mut stmt = conn.prepare(
            "SELECT id, file_path FROM tracks 
             WHERE (acoustid_fingerprint IS NULL OR acoustid_fingerprint = '')
               AND is_online = 1
               AND UPPER(COALESCE(format, '')) NOT IN ('DSF', 'DFF', 'DSDIFF')
               AND LOWER(file_path) NOT LIKE '%.dsf'
               AND LOWER(file_path) NOT LIKE '%.dff'
               AND LOWER(file_path) NOT LIKE '%.dsdiff'
             LIMIT ?1"
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        let mut res = Vec::new();
        for r in rows {
            if let Ok(item) = r {
                res.push(item);
            }
        }
        Ok(res)
    }

    pub fn update_track_fingerprint(conn: &Connection, track_id: &str, fingerprint: &str) -> Result<()> {
        conn.execute(
            "UPDATE tracks SET acoustid_fingerprint = ?1 WHERE id = ?2",
            params![fingerprint, track_id],
        )?;
        Ok(())
    }

    pub fn update_track_provenance(
        conn: &Connection,
        track_id: &str,
        mbid: Option<&str>,
        original_album: Option<&str>,
        original_year: Option<i32>,
    ) -> Result<()> {
        conn.execute(
            "UPDATE tracks SET 
                musicbrainz_recording_id = COALESCE(?1, musicbrainz_recording_id),
                original_album = COALESCE(?2, original_album),
                original_year = COALESCE(?3, original_year)
             WHERE id = ?4",
            params![mbid, original_album, original_year, track_id],
        )?;
        Ok(())
    }

    pub fn get_cached_acoustid(
        conn: &Connection,
        fingerprint: &str,
    ) -> Result<Option<(Option<String>, Option<String>, Option<i32>, Option<f64>)>> {
        let mut stmt = conn.prepare(
            "SELECT mbid, canonical_title, canonical_year, score FROM acoustid_cache WHERE fingerprint = ?1"
        )?;
        let mut rows = stmt.query(params![fingerprint])?;
        if let Some(row) = rows.next()? {
            Ok(Some((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        } else {
            Ok(None)
        }
    }

    pub fn cache_acoustid_result(
        conn: &Connection,
        fingerprint: &str,
        duration: i32,
        mbid: Option<&str>,
        canonical_title: Option<&str>,
        canonical_year: Option<i32>,
        score: Option<f64>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "INSERT OR REPLACE INTO acoustid_cache (fingerprint, duration, mbid, canonical_title, canonical_year, score, resolved_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![fingerprint, duration, mbid, canonical_title, canonical_year, score, now],
        )?;
        Ok(())
    }

    pub fn get_provenance_cache(
        conn: &Connection,
        hash_key: &str,
    ) -> Result<Option<DbProvenanceCacheEntry>> {
        let mut stmt = conn.prepare(
            "SELECT hash_key, album_id, album_title, input_params_json, response_json, model_version, created_at
             FROM compilation_provenance_cache WHERE hash_key = ?1",
        )?;
        let mut rows = stmt.query(rusqlite::params![hash_key])?;
        if let Some(row) = rows.next()? {
            Ok(Some(DbProvenanceCacheEntry {
                hash_key: row.get(0)?,
                album_id: row.get(1)?,
                album_title: row.get(2)?,
                input_params_json: row.get(3)?,
                response_json: row.get(4)?,
                model_version: row.get(5)?,
                created_at: row.get(6)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn set_provenance_cache(
        conn: &Connection,
        hash_key: &str,
        album_id: &str,
        album_title: &str,
        input_params_json: &str,
        response_json: &str,
        model_version: &str,
    ) -> Result<()> {
        let now = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "INSERT OR REPLACE INTO compilation_provenance_cache
             (hash_key, album_id, album_title, input_params_json, response_json, model_version, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![hash_key, album_id, album_title, input_params_json, response_json, model_version, now],
        )?;

        // Enforce 1000-entry LRU cap
        let _ = conn.execute(
            "DELETE FROM compilation_provenance_cache
             WHERE hash_key NOT IN (
                 SELECT hash_key FROM compilation_provenance_cache
                 ORDER BY created_at DESC LIMIT 1000
             )",
            [],
        );

        Ok(())
    }

    pub fn get_file_mtimes(conn: &Connection, folder_path: &str) -> Result<Vec<FileMtimeCheck>> {
        let pattern = format!("{}%", folder_path);
        let mut stmt = conn.prepare(
            "SELECT file_path, mtime, file_size FROM tracks
             WHERE file_path LIKE ?1
               AND NOT (
                   UPPER(COALESCE(format, '')) IN ('DSF', 'DFF', 'DSDIFF')
                   AND artist_credit = 'Unknown Artist'
                   AND release_year IS NULL
                   AND COALESCE(album_artist, '') = ''
                   AND COALESCE(composer, '') = ''
                   AND has_embedded_art = 0
               )",
        )?;

        let rows = stmt.query_map(params![pattern], |row| {
            Ok(FileMtimeCheck {
                file_path: row.get(0)?,
                mtime: row.get(1)?,
                file_size: row.get(2)?,
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn prune_empty_releases_in_folder(conn: &Connection, root_folder: &str) -> Result<usize> {
        let trimmed = root_folder.trim_end_matches(['\\', '/']);
        let win_sub = format!("{}\\%", trimmed);
        let unix_sub = format!("{}/%", trimmed);
        conn.execute(
            "DELETE FROM releases
             WHERE (folder_path = ?1 OR folder_path = ?2 OR folder_path LIKE ?3 OR folder_path LIKE ?4)
               AND id NOT IN (
                   SELECT DISTINCT release_id FROM tracks
                   WHERE release_id IS NOT NULL AND release_id != ''
               )",
            params![root_folder, trimmed, win_sub, unix_sub],
        )
    }

    // Skipped / Quarantine Files
    pub fn get_skipped_files(conn: &Connection) -> Result<Vec<DbSkippedFile>> {
        let mut stmt = conn.prepare(
            "SELECT id, file_path, file_name, category, diagnostic_error, timestamp, is_ignored, mtime
             FROM skipped_files WHERE is_ignored = 0 ORDER BY timestamp DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(DbSkippedFile {
                id: row.get(0)?,
                file_path: row.get(1)?,
                file_name: row.get(2)?,
                category: row.get(3)?,
                diagnostic_error: row.get(4)?,
                timestamp: row.get(5)?,
                is_ignored: row.get::<_, i32>(6)? != 0,
                mtime: row.get::<_, Option<i64>>(7)?.unwrap_or(0),
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_ignored_skipped_files(conn: &Connection) -> Result<std::collections::HashMap<String, i64>> {
        let mut stmt = conn.prepare(
            "SELECT file_path, mtime FROM skipped_files WHERE is_ignored = 1"
        )?;
        let rows = stmt.query_map([], |row| {
            let path: String = row.get(0)?;
            let mtime: i64 = row.get::<_, Option<i64>>(1)?.unwrap_or(0);
            Ok((path, mtime))
        })?;
        let mut map = std::collections::HashMap::new();
        for r in rows {
            let (p, m) = r?;
            map.insert(p, m);
        }
        Ok(map)
    }

    pub fn add_skipped_file(conn: &Connection, file: &DbSkippedFile) -> Result<()> {
        conn.execute(
            "INSERT INTO skipped_files (id, file_path, file_name, category, diagnostic_error, timestamp, is_ignored, mtime)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(file_path) DO UPDATE SET
                diagnostic_error=excluded.diagnostic_error,
                timestamp=excluded.timestamp,
                category=excluded.category,
                mtime=excluded.mtime,
                is_ignored=0",
            params![
                file.id,
                file.file_path,
                file.file_name,
                file.category,
                file.diagnostic_error,
                file.timestamp,
                if file.is_ignored { 1 } else { 0 },
                file.mtime,
            ],
        )?;
        Ok(())
    }

    pub fn ignore_skipped_file(conn: &Connection, id: &str) -> Result<()> {
        conn.execute("UPDATE skipped_files SET is_ignored = 1 WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn ignore_all_skipped_files(conn: &Connection) -> Result<()> {
        conn.execute("UPDATE skipped_files SET is_ignored = 1 WHERE is_ignored = 0", [])?;
        Ok(())
    }

    pub fn delete_skipped_file(conn: &Connection, id: &str) -> Result<()> {
        conn.execute("DELETE FROM skipped_files WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn remove_skipped_file_by_path(conn: &Connection, file_path: &str) -> Result<()> {
        conn.execute("DELETE FROM skipped_files WHERE file_path = ?1", params![file_path])?;
        Ok(())
    }

    // Diagnostics / Counts
    pub fn get_library_counts(conn: &Connection) -> Result<(i64, i64, i64, i64)> {
        let total_tracks: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0))?;
        let total_releases: i64 = conn.query_row("SELECT COUNT(*) FROM releases", [], |r| r.get(0))?;
        let total_mounts: i64 = conn.query_row("SELECT COUNT(*) FROM storage_mounts", [], |r| r.get(0))?;
        let total_skipped: i64 = conn.query_row("SELECT COUNT(*) FROM skipped_files WHERE is_ignored = 0", [], |r| r.get(0))?;
        Ok((total_tracks, total_releases, total_mounts, total_skipped))
    }

    // --- Artwork Cache State Maintenance ---
    pub fn upsert_artwork_cache_state(conn: &Connection, state: &DbArtworkCacheState) -> Result<()> {
        conn.execute(
            "INSERT INTO artwork_cache_state (
                id, entity_type, source_path, cache_path, status, source_mtime, file_size, width, height, checked_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                cache_path = excluded.cache_path,
                status = excluded.status,
                source_mtime = excluded.source_mtime,
                file_size = excluded.file_size,
                width = excluded.width,
                height = excluded.height,
                checked_at = excluded.checked_at",
            params![
                state.id,
                state.entity_type,
                state.source_path,
                state.cache_path,
                state.status,
                state.source_mtime,
                state.file_size,
                state.width,
                state.height,
                state.checked_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_artwork_cache_state(conn: &Connection, id: &str) -> Result<Option<DbArtworkCacheState>> {
        let mut stmt = conn.prepare(
            "SELECT id, entity_type, source_path, cache_path, status, source_mtime, file_size, width, height, checked_at
             FROM artwork_cache_state WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(DbArtworkCacheState {
                id: row.get(0)?,
                entity_type: row.get(1)?,
                source_path: row.get(2)?,
                cache_path: row.get(3)?,
                status: row.get(4)?,
                source_mtime: row.get(5)?,
                file_size: row.get(6)?,
                width: row.get(7)?,
                height: row.get(8)?,
                checked_at: row.get(9)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn get_pending_artwork_releases(conn: &Connection, limit: usize) -> Result<Vec<(String, String, Option<String>)>> {
        let sql = format!(
            "SELECT r.id, r.folder_path,
                    (SELECT t.file_path FROM tracks t WHERE t.release_id = r.id AND t.is_online = 1 LIMIT 1)
             FROM releases r
             WHERE r.id NOT IN (SELECT id FROM artwork_cache_state WHERE status IN ('cached', 'not_found', 'failed'))
             LIMIT {}",
            limit
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?;
        let mut res = Vec::new();
        for r in rows {
            if let Ok(item) = r {
                res.push(item);
            }
        }
        Ok(res)
    }

    pub fn get_pending_artwork_tracks(conn: &Connection, limit: usize) -> Result<Vec<(String, String, String, i64)>> {
        let sql = format!(
            "SELECT t.id, t.release_id, t.file_path, t.mtime
             FROM tracks t
             WHERE t.is_online = 1
               AND t.has_embedded_art = 1
               AND t.id NOT IN (SELECT id FROM artwork_cache_state WHERE status IN ('cached', 'not_found', 'failed'))
               AND (t.release_id IS NULL OR t.release_id = '' OR t.release_id NOT IN (SELECT id FROM artwork_cache_state WHERE status = 'cached'))
             LIMIT {}",
            limit
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        let mut res = Vec::new();
        for r in rows {
            if let Ok(item) = r {
                res.push(item);
            }
        }
        Ok(res)
    }

    pub fn get_artwork_cache_stats(conn: &Connection) -> Result<(i64, i64, i64, i64, i64)> {
        let total_releases: i64 = conn.query_row("SELECT COUNT(*) FROM releases", [], |r| r.get(0)).unwrap_or(0);
        // Only count loose singles that do not belong to any album release
        let standalone_singles: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tracks WHERE is_online = 1 AND (release_id IS NULL OR release_id = '' OR release_id NOT IN (SELECT id FROM releases))",
            [],
            |r| r.get(0),
        ).unwrap_or(0);
        let total_target = total_releases + standalone_singles;

        let mut stmt = conn.prepare(
            "SELECT 
                COALESCE(SUM(CASE WHEN status = 'cached' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'not_found' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'failed' THEN 1 ELSE 0 END), 0)
             FROM artwork_cache_state
             WHERE entity_type = 'release' OR id IN (
                 SELECT id FROM tracks WHERE is_online = 1 AND (release_id IS NULL OR release_id = '' OR release_id NOT IN (SELECT id FROM releases))
             )",
        )?;
        let (cached, not_found, failed): (i64, i64, i64) = stmt.query_row([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let completed = cached + not_found + failed;
        let pending = if total_target > completed { total_target - completed } else { 0 };

        Ok((cached, not_found, failed, total_target, pending))
    }

    pub fn update_release_front_cover_url(conn: &Connection, release_id: &str, cover_url: &str) -> Result<()> {
        conn.execute(
            "UPDATE releases SET front_cover_url = ?1 WHERE id = ?2 AND (front_cover_url IS NULL OR front_cover_url = '')",
            params![cover_url, release_id],
        )?;
        Ok(())
    }

    pub fn set_release_favorite(conn: &Connection, release_id: &str, is_favorite: bool) -> Result<()> {
        conn.execute(
            "UPDATE releases SET is_favorite = ?1 WHERE id = ?2",
            params![if is_favorite { 1 } else { 0 }, release_id],
        )?;
        Ok(())
    }

    // --- Relational Artist Methods ---

    pub fn normalize_artist_alias(name: &str) -> String {
        name.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    }

    pub fn is_compound_exception(name: &str) -> bool {
        let norm = Self::normalize_artist_alias(name);
        if norm.is_empty() {
            return false;
        }

        const EXCEPTIONS: &[&str] = &[
            "simon & garfunkel", "simon and garfunkel",
            "shankar-ehsaan-loy", "shankar ehsaan loy", "shankar, ehsaan & loy",
            "salim-sulaiman", "salim sulaiman", "salim & sulaiman",
            "vishal-shekhar", "vishal shekhar", "vishal & shekhar",
            "earth, wind & fire", "earth wind & fire", "earth wind and fire",
            "crosby, stills, nash & young", "crosby, stills & nash",
            "emerson, lake & palmer", "blood, sweat & tears",
            "kalyanji-anandji", "kalyanji anandji",
            "laxmikant-pyarelal", "laxmikant pyarelal",
            "nadeem-shravan", "nadeem shravan",
            "jatin-lalit", "jatin lalit",
            "anand-milind", "anand milind",
            "sajid-wajid", "sajid wajid",
            "sachin-jigar", "sachin jigar",
            "ajay-atul", "ajay atul",
            "brooks & dunn", "hall & oates", "daryl hall & john oates",
            "sly & the family stone", "kc & the sunshine band",
            "katrina and the waves", "huey lewis and the news",
            "joan jett & the blackhearts", "tom petty and the heartbreakers",
            "bob marley & the wailers", "iron & wine",
            "florence + the machine", "florence and the machine",
            "mumford & sons", "of monsters and men",
            "king gizzard & the lizard wizard"
        ];

        for ex in EXCEPTIONS {
            if norm == Self::normalize_artist_alias(ex) {
                return true;
            }
        }
        false
    }

    pub fn split_multi_artist_credits(raw_artist: &str, composer: Option<&str>) -> Vec<(String, String, String, i32)> {
        let mut credits = Vec::new();
        let mut order = 0;

        let trimmed_artist = raw_artist.trim();
        if !crate::core_runtime::enrichment::matcher::is_missing_track_artist(trimmed_artist) {
            if Self::is_compound_exception(trimmed_artist) {
                credits.push((trimmed_artist.to_string(), "Primary".to_string(), String::new(), order));
                order += 1;
            } else {
                let lower = trimmed_artist.to_lowercase();
                let feat_pos = lower.find(" feat. ")
                    .or_else(|| lower.find(" feat "))
                    .or_else(|| lower.find(" ft. "))
                    .or_else(|| lower.find(" ft "))
                    .or_else(|| lower.find(" featuring "))
                    .or_else(|| lower.find(" with "));

                let (main_str, feat_str) = match feat_pos {
                    Some(pos) => {
                        let main = &trimmed_artist[..pos];
                        let after_delim = &trimmed_artist[pos..];
                        let delim_len = if after_delim.to_lowercase().starts_with(" featuring ") {
                            11
                        } else if after_delim.to_lowercase().starts_with(" feat. ") {
                            7
                        } else if after_delim.to_lowercase().starts_with(" feat ") {
                            6
                        } else if after_delim.to_lowercase().starts_with(" with ") {
                            6
                        } else if after_delim.to_lowercase().starts_with(" ft. ") {
                            5
                        } else if after_delim.to_lowercase().starts_with(" ft ") {
                            4
                        } else {
                            4
                        };
                        let feat = if after_delim.len() > delim_len { &after_delim[delim_len..] } else { "" };
                        (main, Some(feat))
                    }
                    None => (trimmed_artist, None),
                };

                let split_tokens = |s: &str| -> Vec<String> {
                    let mut tokens = Vec::new();
                    let cleaned = s.replace(';', ",")
                                   .replace('/', ",")
                                   .replace('•', ",")
                                   .replace('|', ",")
                                   .replace('\\', ",");
                    for chunk in cleaned.split(',') {
                        let sub_cleaned = chunk.replace(" & ", ", ").replace(" and ", ", ");
                        for tok in sub_cleaned.split(',') {
                            let t = tok.trim();
                            if !crate::core_runtime::enrichment::matcher::is_missing_track_artist(t) {
                                tokens.push(t.to_string());
                            }
                        }
                    }
                    tokens
                };

                for tok in split_tokens(main_str) {
                    if !credits.iter().any(|(name, role, _, _)| name.eq_ignore_ascii_case(&tok) && role == "Primary") {
                        credits.push((tok, "Primary".to_string(), ", ".to_string(), order));
                        order += 1;
                    }
                }

                if let Some(feat) = feat_str {
                    for tok in split_tokens(feat) {
                        if !credits.iter().any(|(name, _, _, _)| name.eq_ignore_ascii_case(&tok)) {
                            credits.push((tok, "Featured".to_string(), " feat. ".to_string(), order));
                            order += 1;
                        }
                    }
                }
            }
        }

        if let Some(comp_str) = composer {
            let comp_trimmed = comp_str.trim();
            if !crate::core_runtime::enrichment::matcher::is_missing_track_artist(comp_trimmed)
                && !comp_trimmed.eq_ignore_ascii_case("unknown composer")
            {
                if Self::is_compound_exception(comp_trimmed) {
                    if !credits.iter().any(|(name, role, _, _)| name.eq_ignore_ascii_case(comp_trimmed) && role == "Composer") {
                        credits.push((comp_trimmed.to_string(), "Composer".to_string(), String::new(), order));
                        let _ = order;
                    }
                } else {
                    let comp_cleaned = comp_trimmed.replace(';', ",")
                                                   .replace('/', ",")
                                                   .replace(" & ", ", ")
                                                   .replace(" and ", ", ");
                    for chunk in comp_cleaned.split(',') {
                        let t = chunk.trim();
                        if !crate::core_runtime::enrichment::matcher::is_missing_track_artist(t)
                            && !t.eq_ignore_ascii_case("unknown composer")
                        {
                            if !credits.iter().any(|(name, role, _, _)| name.eq_ignore_ascii_case(t) && role == "Composer") {
                                credits.push((t.to_string(), "Composer".to_string(), String::new(), order));
                                order += 1;
                            }
                        }
                    }
                }
            }
        }

        credits
    }

    pub fn upsert_canonical_artist_entity(conn: &Connection, name: &str, role: &str) -> Result<String> {
        let alias_norm = Self::normalize_artist_alias(name);
        if alias_norm.is_empty() {
            return Ok(String::new());
        }

        // Check alias mapping first
        let existing_id: Option<String> = conn.query_row(
            "SELECT canonical_artist_id FROM artist_aliases WHERE alias_norm = ?1 LIMIT 1",
            params![alias_norm],
            |r| r.get(0),
        ).ok();

        if let Some(id) = existing_id {
            return Ok(id);
        }

        // Check if canonical_artists already has exact name
        let existing_by_name: Option<String> = conn.query_row(
            "SELECT id FROM canonical_artists WHERE name = ?1 LIMIT 1",
            params![name],
            |r| r.get(0),
        ).ok();

        let artist_id = if let Some(id) = existing_by_name {
            id
        } else {
            let new_id = format!("art-{}", uuid::Uuid::new_v4().simple());
            let now = Utc::now().to_rfc3339();
            conn.execute(
                "INSERT INTO canonical_artists (id, name, sort_name, primary_role, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(name) DO UPDATE SET primary_role = excluded.primary_role",
                params![new_id, name, name, role, now],
            )?;
            new_id
        };

        // Link alias
        let _ = conn.execute(
            "INSERT OR IGNORE INTO artist_aliases (alias_norm, canonical_artist_id) VALUES (?1, ?2)",
            params![alias_norm, artist_id],
        );

        Ok(artist_id)
    }

    pub fn upsert_track_artist_credits(
        conn: &mut Connection,
        track_id: &str,
        credits: &[(String, String, String, i32)],
    ) -> Result<()> {
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM track_artist_credits WHERE track_id = ?1",
            params![track_id],
        )?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR IGNORE INTO track_artist_credits
                    (track_id, canonical_artist_id, role, join_phrase, credit_order, origin, provider, locked, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'file_tag', NULL, 0, CURRENT_TIMESTAMP)",
            )?;

            for (artist_name, role, join_phrase, order) in credits {
                let artist_id = Self::upsert_canonical_artist_entity(&tx, artist_name, role)?;
                if !artist_id.is_empty() {
                    stmt.execute(params![track_id, artist_id, role, join_phrase, order])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn get_canonical_artists(conn: &Connection) -> Result<Vec<DbArtistSummary>> {
        let mut stmt = conn.prepare(
            "SELECT 
                ca.id, ca.name, ca.sort_name, ca.portrait_url, ca.primary_role, ca.era_active,
                COUNT(DISTINCT t.release_id) AS albums_count,
                COUNT(DISTINCT tac.track_id) AS tracks_count,
                COALESCE(GROUP_CONCAT(DISTINCT tac.role), ca.primary_role) AS all_roles,
                ca.portrait_status, ca.bio_summary, ca.mbid, ca.apple_artist_id
             FROM canonical_artists ca
             JOIN track_artist_credits tac ON tac.canonical_artist_id = ca.id
             JOIN tracks t ON t.id = tac.track_id
             GROUP BY ca.id
             HAVING tracks_count > 0
             ORDER BY albums_count DESC, tracks_count DESC, ca.name ASC"
        )?;

        let rows = stmt.query_map([], |row| {
            let roles_str: String = row.get(8).unwrap_or_default();
            let roles: Vec<String> = roles_str.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();

            Ok(DbArtistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                sort_name: row.get(2)?,
                portrait_url: row.get(3)?,
                primary_role: row.get(4)?,
                era_active: row.get(5)?,
                albums_count: row.get(6)?,
                tracks_count: row.get(7)?,
                roles,
                portrait_status: row.get(9).unwrap_or_else(|_| "pending".to_string()),
                bio_summary: row.get(10).ok(),
                mbid: row.get(11).ok(),
                apple_artist_id: row.get(12).ok(),
            })
        })?;

        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        Ok(list)
    }

    pub fn get_canonical_artist_detail(conn: &Connection, artist_id: &str) -> Result<Option<DbArtistDetail>> {
        let artist_res: Option<DbCanonicalArtist> = conn.query_row(
            "SELECT id, name, sort_name, mbid, apple_artist_id, portrait_url, portrait_status, portrait_checked_at, bio_summary, era_active, primary_role, created_at
             FROM canonical_artists WHERE id = ?1 LIMIT 1",
            params![artist_id],
            |row| {
                Ok(DbCanonicalArtist {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    sort_name: row.get(2)?,
                    mbid: row.get(3)?,
                    apple_artist_id: row.get(4)?,
                    portrait_url: row.get(5)?,
                    portrait_status: row.get(6).unwrap_or_else(|_| "pending".to_string()),
                    portrait_checked_at: row.get(7).ok(),
                    bio_summary: row.get(8)?,
                    era_active: row.get(9)?,
                    primary_role: row.get(10)?,
                    created_at: row.get(11)?,
                })
            },
        ).ok();

        let artist = match artist_res {
            Some(a) => a,
            None => return Ok(None),
        };

        // Discography releases where this artist contributed
        let mut rel_stmt = conn.prepare(
            "SELECT DISTINCT r.id, r.title, r.folder_path, r.folder_name, r.artist_credit, r.composer_name,
                             r.release_year, r.genre_tags, r.front_cover_url, r.backdrop_url, r.target_folder_path,
                             r.is_compilation, r.physical_combo_title, r.created_at, r.master_album_id, r.is_favorite,
                             r.scan_cover_hash, r.scan_cover_source
             FROM releases r
             JOIN tracks t ON t.release_id = r.id
             JOIN track_artist_credits tac ON tac.track_id = t.id
             WHERE tac.canonical_artist_id = ?1
             ORDER BY r.release_year DESC, r.title ASC"
        )?;

        let rel_rows = rel_stmt.query_map(params![artist_id], |row| {
            Ok(DbRelease {
                id: row.get(0)?,
                title: row.get(1)?,
                folder_path: row.get(2)?,
                folder_name: row.get(3)?,
                artist_credit: row.get(4)?,
                composer_name: row.get(5)?,
                release_year: row.get(6)?,
                genre_tags: row.get(7)?,
                front_cover_url: row.get(8)?,
                backdrop_url: row.get(9)?,
                target_folder_path: row.get(10)?,
                is_compilation: row.get::<_, i32>(11).unwrap_or(0) != 0,
                physical_combo_title: row.get(12)?,
                created_at: row.get(13)?,
                master_album_id: row.get(14)?,
                is_favorite: row.get::<_, i32>(15).unwrap_or(0) != 0,
                scan_cover_hash: row.get(16).ok().flatten(),
                scan_cover_source: row.get(17).ok().flatten(),
            })
        })?;

        let mut discography = Vec::new();
        for r in rel_rows {
            discography.push(r?);
        }

        // Appearing tracks
        let mut trk_stmt = conn.prepare(
            "SELECT t.id, t.title, t.track_number, t.release_id, r.title, r.release_year, tac.role,
                    t.format, t.sample_rate, t.bit_depth, t.dr_score, t.duration_secs, t.artist_credit
             FROM tracks t
             JOIN releases r ON r.id = t.release_id
             JOIN track_artist_credits tac ON tac.track_id = t.id
             WHERE tac.canonical_artist_id = ?1
             ORDER BY r.release_year DESC, t.track_number ASC, t.title ASC"
        )?;

        let trk_rows = trk_stmt.query_map(params![artist_id], |row| {
            let full_credit: String = row.get(12)?;
            let co_artists: Vec<String> = full_credit.split(&[',', ';', '&', '/'][..])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(&artist.name))
                .collect();

            Ok(DbArtistCreditItem {
                track_id: row.get(0)?,
                track_title: row.get(1)?,
                track_number: row.get(2)?,
                release_id: row.get(3)?,
                release_title: row.get(4)?,
                release_year: row.get(5)?,
                role: row.get(6)?,
                format: row.get(7)?,
                sample_rate: row.get(8)?,
                bit_depth: row.get(9)?,
                dr_score: row.get(10)?,
                duration_secs: row.get(11)?,
                full_artist_credit: full_credit,
                co_artists,
            })
        })?;

        let mut appearing_tracks = Vec::new();
        for t in trk_rows {
            appearing_tracks.push(t?);
        }

        let mut roles_stmt = conn.prepare(
            "SELECT DISTINCT role FROM track_artist_credits WHERE canonical_artist_id = ?1"
        )?;
        let roles: Vec<String> = roles_stmt.query_map(params![artist_id], |r| r.get(0))?
            .filter_map(|r| r.ok())
            .collect();

        let albums_count = discography.len() as i64;
        let tracks_count = appearing_tracks.len() as i64;

        Ok(Some(DbArtistDetail {
            artist,
            albums_count,
            tracks_count,
            roles,
            discography,
            appearing_tracks,
        }))
    }

    pub fn set_artist_portrait(
        conn: &Connection,
        artist_id: &str,
        portrait_url: &str,
        status: &str,
    ) -> Result<()> {
        let now_sec = Utc::now().timestamp();
        conn.execute(
            "UPDATE canonical_artists 
             SET portrait_url = ?1, portrait_status = ?2, portrait_checked_at = ?3 
             WHERE id = ?4",
            params![portrait_url, status, now_sec, artist_id],
        )?;
        Ok(())
    }

    pub fn mark_artist_portrait_not_found(conn: &Connection, artist_id: &str) -> Result<()> {
        let now_sec = Utc::now().timestamp();
        conn.execute(
            "UPDATE canonical_artists SET portrait_status = 'not_found', portrait_checked_at = ?1 WHERE id = ?2",
            params![now_sec, artist_id],
        )?;
        Ok(())
    }

    pub fn update_artist_editorial(
        conn: &Connection,
        artist_id: &str,
        payload: &UpdateArtistEditorialPayload,
    ) -> Result<()> {
        let now_sec = Utc::now().timestamp();
        conn.execute(
            "UPDATE canonical_artists 
             SET bio_summary = COALESCE(?1, bio_summary),
                 era_active = COALESCE(?2, era_active),
                 primary_role = COALESCE(?3, primary_role),
                 mbid = COALESCE(?4, mbid),
                 apple_artist_id = COALESCE(?5, apple_artist_id),
                 portrait_url = COALESCE(?6, portrait_url),
                 portrait_status = CASE WHEN ?6 IS NOT NULL THEN 'enriched' ELSE portrait_status END,
                 portrait_checked_at = CASE WHEN ?6 IS NOT NULL THEN ?7 ELSE portrait_checked_at END
             WHERE id = ?8",
            params![
                payload.bio_summary,
                payload.era_active,
                payload.primary_role,
                payload.mbid,
                payload.apple_artist_id,
                payload.portrait_url,
                now_sec,
                artist_id,
            ],
        )?;
        Ok(())
    }

    pub fn get_pending_portrait_artists(conn: &Connection, limit: usize) -> Result<Vec<(String, String)>> {
        let mut stmt = conn.prepare(
            "SELECT id, name FROM canonical_artists 
             WHERE portrait_status = 'pending' AND (portrait_url IS NULL OR portrait_url = '')
             LIMIT ?1"
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut list = Vec::new();
        for r in rows {
            if let Ok(item) = r {
                list.push(item);
            }
        }
        Ok(list)
    }

    pub fn get_artist_portrait_stats(conn: &Connection) -> Result<(usize, usize, usize, Vec<String>)> {
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM canonical_artists",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let completed: i64 = conn.query_row(
            "SELECT COUNT(*) FROM canonical_artists WHERE (portrait_url IS NOT NULL AND portrait_url != '') OR portrait_status = 'not_found'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let pending: i64 = conn.query_row(
            "SELECT COUNT(*) FROM canonical_artists WHERE portrait_status = 'pending' AND (portrait_url IS NULL OR portrait_url = '')",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let mut stmt = conn.prepare(
            "SELECT name FROM canonical_artists 
             WHERE portrait_status = 'pending' AND (portrait_url IS NULL OR portrait_url = '')
             ORDER BY name ASC
             LIMIT 5"
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        let mut next_names = Vec::new();
        for r in rows {
            if let Ok(name) = r {
                next_names.push(name);
            }
        }

        Ok((total as usize, completed as usize, pending as usize, next_names))
    }

    pub fn backfill_artist_credits_from_tracks(conn: &mut Connection) -> Result<usize> {
        let count_tracks: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |r| r.get(0)).unwrap_or(0);
        if count_tracks == 0 {
            return Ok(0);
        }

        let track_items: Vec<(String, String, Option<String>)> = {
            let mut stmt = conn.prepare("SELECT id, artist_credit, composer FROM tracks")?;
            let items: Vec<(String, String, Option<String>)> = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?.filter_map(|r| r.ok()).collect();
            items
        };

        let tx = conn.transaction()?;
        let mut inserted_credits = 0;
        {
            let mut credit_stmt = tx.prepare(
                "INSERT OR REPLACE INTO track_artist_credits (track_id, canonical_artist_id, role, join_phrase, credit_order)
                 VALUES (?1, ?2, ?3, ?4, ?5)"
            )?;

            for (track_id, artist_credit, composer) in &track_items {
                let credits = Self::split_multi_artist_credits(artist_credit, composer.as_deref());
                for (artist_name, role, join_phrase, order) in credits {
                    let artist_id = Self::upsert_canonical_artist_entity(&tx, &artist_name, &role)?;
                    if !artist_id.is_empty() {
                        let _ = credit_stmt.execute(params![track_id, artist_id, role, join_phrase, order]);
                        inserted_credits += 1;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(inserted_credits)
    }

    /// Deterministically recomputes release container artist credits across all releases:
    /// 1. Explicit container tag (ALBUMARTIST / ALBUM ARTIST) if present on >= 50% of tracks.
    /// 2. Composer promotion if soundtrack / Indian film music convention or diverse performers.
    /// 3. Track artist majority consensus (>= 70% share same artist).
    /// 4. Fallback to "Various Artists" for heterogeneous releases.
    pub fn recompute_release_artist_credits(conn: &mut Connection) -> Result<usize> {
        let releases: Vec<(String, String, Option<String>, Option<String>, i64)> = {
            let mut stmt = conn.prepare("SELECT id, artist_credit, composer_name, genre_tags, is_compilation FROM releases")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?.filter_map(|r| r.ok()).collect();
            rows
        };

        let mut track_stmt = conn.prepare(
            "SELECT artist_credit, album_artist, composer, genre FROM tracks WHERE release_id = ?1"
        )?;

        let mut updates: Vec<(String, String, Option<String>, i64)> = Vec::new();

        for (rel_id, current_artist, composer_name, genre_tags, current_is_comp) in releases {
            let tracks: Vec<(String, Option<String>, Option<String>, Option<String>)> = track_stmt
                .query_map([&rel_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })?
                .filter_map(|r| r.ok())
                .collect();

            if tracks.is_empty() {
                continue;
            }

            let total_tracks = tracks.len();
            let mut album_artist_counts: HashMap<String, usize> = HashMap::new();
            let mut track_artist_counts: HashMap<String, usize> = HashMap::new();
            let mut first_composer: Option<String> = composer_name.clone();
            let mut has_soundtrack_cue = false;

            if let Some(ref gt) = genre_tags {
                let gt_lower = gt.to_lowercase();
                if gt_lower.contains("soundtrack") || gt_lower.contains("film") || gt_lower.contains("ost") || gt_lower.contains("score") {
                    has_soundtrack_cue = true;
                }
            }

            for (artist_credit, album_artist, composer, genre) in &tracks {
                let a_trimmed = artist_credit.trim();
                if !a_trimmed.is_empty() && !a_trimmed.eq_ignore_ascii_case("unknown artist") {
                    *track_artist_counts.entry(a_trimmed.to_string()).or_insert(0) += 1;
                }

                if let Some(ref aa) = album_artist {
                    let aa_trimmed = aa.trim();
                    if !aa_trimmed.is_empty() && !aa_trimmed.eq_ignore_ascii_case("unknown artist") {
                        *album_artist_counts.entry(aa_trimmed.to_string()).or_insert(0) += 1;
                    }
                }

                if first_composer.is_none() {
                    if let Some(ref c) = composer {
                        let c_trimmed = c.trim();
                        if !c_trimmed.is_empty() && !c_trimmed.eq_ignore_ascii_case("unknown artist") {
                            first_composer = Some(c_trimmed.to_string());
                        }
                    }
                }

                if let Some(ref g) = genre {
                    let g_lower = g.to_lowercase();
                    if g_lower.contains("soundtrack") || g_lower.contains("film") || g_lower.contains("ost") || g_lower.contains("score") {
                        has_soundtrack_cue = true;
                    }
                }
            }

            let distinct_artists_count = track_artist_counts.len();
            let mut resolved_artist: Option<String> = None;
            let mut resolved_is_comp = current_is_comp;

            // 1. Explicit Album Artist Tag (if >= 50% of tracks agree)
            if !album_artist_counts.is_empty() {
                let mut sorted_aa: Vec<_> = album_artist_counts.into_iter().collect();
                sorted_aa.sort_by(|a, b| b.1.cmp(&a.1));
                if sorted_aa[0].1 >= (total_tracks / 2).max(1) {
                    resolved_artist = Some(sorted_aa[0].0.clone());
                }
            }

            // 2. Composer Promotion (Soundtrack or Multi-Singer Indian Soundtrack)
            if resolved_artist.is_none() {
                if let Some(ref comp) = first_composer {
                    if distinct_artists_count > 1 || has_soundtrack_cue || (distinct_artists_count == 1 && !track_artist_counts.contains_key(comp)) {
                        resolved_artist = Some(comp.clone());
                    }
                }
            }

            // 3. Track Artist Majority Consensus (>= 70%)
            if resolved_artist.is_none() && !track_artist_counts.is_empty() {
                let mut sorted_ta: Vec<_> = track_artist_counts.into_iter().collect();
                sorted_ta.sort_by(|a, b| b.1.cmp(&a.1));
                if (sorted_ta[0].1 as f64) >= ((total_tracks as f64) * 0.70) {
                    resolved_artist = Some(sorted_ta[0].0.clone());
                } else if distinct_artists_count > 1 {
                    resolved_artist = Some("Various Artists".to_string());
                    resolved_is_comp = 1;
                }
            }

            if let Some(new_artist) = resolved_artist {
                if new_artist != current_artist || resolved_is_comp != current_is_comp {
                    updates.push((rel_id, new_artist, first_composer, resolved_is_comp));
                }
            }
        }

        drop(track_stmt);

        let tx = conn.transaction()?;
        let mut updated_count = 0;
        {
            let mut update_stmt = tx.prepare(
                "UPDATE releases SET artist_credit = ?1, composer_name = COALESCE(?2, composer_name), is_compilation = ?3 WHERE id = ?4"
            )?;

            for (rel_id, new_artist, composer, is_comp) in updates {
                update_stmt.execute(rusqlite::params![new_artist, composer, is_comp, rel_id])?;
                updated_count += 1;
            }
        }
        tx.commit()?;

        Ok(updated_count)
    }

    pub fn search_catalog(
        conn: &Connection,
        query: &str,
        limit: usize,
    ) -> Result<DbCatalogSearchResults> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(DbCatalogSearchResults {
                albums: Vec::new(),
                tracks: Vec::new(),
                artists: Vec::new(),
            });
        }

        let like_pat = format!("%{}%", q);
        let lim = limit.min(25) as i64;

        // 1. Search Releases
        let mut albums = Vec::new();
        {
            let sql = format!(
                "SELECT {}
                 FROM releases r
                 {}
                 WHERE COALESCE(NULLIF(TRIM(ov_album.value_text), ''), r.title) LIKE ?1
                    OR COALESCE(NULLIF(TRIM(ov_album_artist.value_text), ''), r.artist_credit) LIKE ?1
                    OR COALESCE(NULLIF(TRIM(ov_comp.value_text), ''), r.composer_name) LIKE ?1
                    OR r.folder_name LIKE ?1
                 LIMIT ?2",
                Self::RELEASE_EFFECTIVE_SELECT,
                Self::RELEASE_OVERLAY_JOINS
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![like_pat, lim], Self::map_db_release_row)?;
            for r in rows.flatten() {
                albums.push(r);
            }
        }

        // 2. Search Tracks
        let mut tracks = Vec::new();
        {
            let sql = format!(
                "SELECT {}
                 FROM tracks t
                 {}
                 WHERE COALESCE(NULLIF(TRIM(ov_trk_title.value_text), ''), t.title) LIKE ?1
                    OR COALESCE(NULLIF(TRIM(ov_trk_artist.value_text), ''), t.artist_credit) LIKE ?1
                    OR COALESCE(NULLIF(TRIM(ov_comp.value_text), ''), t.composer) LIKE ?1
                    OR t.work_title LIKE ?1
                    OR t.movement_title LIKE ?1
                 LIMIT ?2",
                Self::TRACK_EFFECTIVE_SELECT,
                Self::TRACK_OVERLAY_JOINS
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params![like_pat, lim], Self::map_db_track_row)?;
            for t in rows.flatten() {
                tracks.push(t);
            }
        }

        // 3. Search Canonical Artists
        let mut artists = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT a.id, a.name, a.sort_name, a.portrait_url, a.portrait_status, a.primary_role,
                        a.era_active,
                        COUNT(DISTINCT t.release_id) as albums_count,
                        COUNT(DISTINCT tac.track_id) as tracks_count,
                        a.bio_summary, a.mbid, a.apple_artist_id
                 FROM canonical_artists a
                 LEFT JOIN track_artist_credits tac ON tac.canonical_artist_id = a.id
                 LEFT JOIN tracks t ON t.id = tac.track_id
                 WHERE a.name LIKE ?1 OR a.sort_name LIKE ?1
                 GROUP BY a.id
                 ORDER BY tracks_count DESC
                 LIMIT ?2"
            )?;
            let rows = stmt.query_map(params![like_pat, lim], |row| {
                Ok(DbArtistSummary {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    sort_name: row.get(2)?,
                    portrait_url: row.get(3)?,
                    portrait_status: row.get(4)?,
                    primary_role: row.get(5)?,
                    era_active: row.get(6)?,
                    albums_count: row.get(7)?,
                    tracks_count: row.get(8)?,
                    roles: vec![row.get(5)?],
                    bio_summary: row.get(9).ok(),
                    mbid: row.get(10).ok(),
                    apple_artist_id: row.get(11).ok(),
                })
            })?;
            for a in rows.flatten() {
                artists.push(a);
            }
        }

        Ok(DbCatalogSearchResults {
            albums,
            tracks,
            artists,
        })
    }

    // ==========================================
    // Playlists & Curated Archival Stacks
    // ==========================================

    pub fn get_playlists(conn: &Connection) -> Result<Vec<DbPlaylist>> {
        let mut stmt = conn.prepare(
            "SELECT p.id, p.title, p.description, p.cover_art_url, p.created_at, p.updated_at,
                    p.tags, p.listening_notes,
                    COUNT(pt.track_id) as tracks_count,
                    COALESCE(SUM(t.duration_secs), 0.0) as total_duration_secs,
                    COALESCE(GROUP_CONCAT(DISTINCT t.format), '') as format_breakdown
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             LEFT JOIN tracks t ON t.id = pt.track_id
             GROUP BY p.id
             ORDER BY p.updated_at DESC"
        )?;

        let rows = stmt.query_map([], |row| {
            Ok(DbPlaylist {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                cover_art_url: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                tags: row.get(6)?,
                listening_notes: row.get(7)?,
                tracks_count: row.get(8)?,
                total_duration_secs: row.get(9)?,
                format_breakdown: row.get(10)?,
            })
        })?;

        let mut list = Vec::new();
        for pl in rows.flatten() {
            list.push(pl);
        }
        Ok(list)
    }

    pub fn get_playlist_details(conn: &Connection, playlist_id: &str) -> Result<Option<DbPlaylistWithTracks>> {
        let mut stmt_p = conn.prepare(
            "SELECT p.id, p.title, p.description, p.cover_art_url, p.created_at, p.updated_at,
                    p.tags, p.listening_notes,
                    COUNT(pt.track_id) as tracks_count,
                    COALESCE(SUM(t.duration_secs), 0.0) as total_duration_secs,
                    COALESCE(GROUP_CONCAT(DISTINCT t.format), '') as format_breakdown
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
             LEFT JOIN tracks t ON t.id = pt.track_id
             WHERE p.id = ?1
             GROUP BY p.id"
        )?;

        let playlist = stmt_p.query_row(params![playlist_id], |row| {
            Ok(DbPlaylist {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                cover_art_url: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                tags: row.get(6)?,
                listening_notes: row.get(7)?,
                tracks_count: row.get(8)?,
                total_duration_secs: row.get(9)?,
                format_breakdown: row.get(10)?,
            })
        });

        let playlist = match playlist {
            Ok(p) => p,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e),
        };

        // Fetch tracks ordered by pt.position ASC
        let sql_t = format!(
            "SELECT {}
             FROM playlist_tracks pt
             JOIN tracks t ON t.id = pt.track_id
             {}
             WHERE pt.playlist_id = ?1
             ORDER BY pt.position ASC",
            Self::TRACK_EFFECTIVE_SELECT,
            Self::TRACK_OVERLAY_JOINS
        );
        let mut stmt_t = conn.prepare(&sql_t)?;

        let track_rows = stmt_t.query_map(params![playlist_id], Self::map_db_track_row)?;

        let mut tracks = Vec::new();
        for t in track_rows.flatten() {
            tracks.push(t);
        }

        Ok(Some(DbPlaylistWithTracks { playlist, tracks }))
    }

    pub fn create_playlist(
        conn: &mut Connection,
        id: &str,
        title: &str,
        description: Option<&str>,
        cover_art_url: Option<&str>,
        tags: Option<&str>,
        listening_notes: Option<&str>,
        track_ids: &[String],
    ) -> Result<DbPlaylist> {
        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;

        tx.execute(
            "INSERT INTO playlists (id, title, description, cover_art_url, created_at, updated_at, tags, listening_notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
            params![id, title, description, cover_art_url, now, tags, listening_notes],
        )?;

        let mut stmt_ins = tx.prepare(
            "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at)
             VALUES (?1, ?2, ?3, ?4)"
        )?;

        for (pos, tid) in track_ids.iter().enumerate() {
            stmt_ins.execute(params![id, tid, pos as i64, now])?;
        }
        drop(stmt_ins);

        tx.commit()?;

        Ok(DbPlaylist {
            id: id.to_string(),
            title: title.to_string(),
            description: description.map(|s| s.to_string()),
            cover_art_url: cover_art_url.map(|s| s.to_string()),
            created_at: now.clone(),
            updated_at: now,
            tags: tags.map(|s| s.to_string()),
            listening_notes: listening_notes.map(|s| s.to_string()),
            tracks_count: track_ids.len() as i64,
            total_duration_secs: 0.0,
            format_breakdown: String::new(),
        })
    }

    pub fn update_playlist(
        conn: &Connection,
        id: &str,
        title: &str,
        description: Option<&str>,
        cover_art_url: Option<&str>,
        tags: Option<&str>,
        listening_notes: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE playlists SET title = ?1, description = ?2, cover_art_url = ?3,
                    tags = ?4, listening_notes = ?5, updated_at = ?6
             WHERE id = ?7",
            params![title, description, cover_art_url, tags, listening_notes, now, id],
        )?;
        Ok(())
    }

    pub fn delete_playlist(conn: &Connection, id: &str) -> Result<()> {
        conn.execute("DELETE FROM playlists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn add_tracks_to_playlist(
        conn: &mut Connection,
        playlist_id: &str,
        track_ids: &[String],
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;

        let max_pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), -1) FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
            |r| r.get(0),
        ).unwrap_or(-1);

        let mut stmt = tx.prepare(
            "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at)
             VALUES (?1, ?2, ?3, ?4)"
        )?;

        for (idx, tid) in track_ids.iter().enumerate() {
            let pos = max_pos + 1 + (idx as i64);
            stmt.execute(params![playlist_id, tid, pos, now])?;
        }
        drop(stmt);

        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn remove_track_from_playlist(
        conn: &mut Connection,
        playlist_id: &str,
        position: i64,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;

        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
            params![playlist_id, position],
        )?;

        // Re-index remaining tracks atomically
        let mut stmt_sel = tx.prepare(
            "SELECT id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position ASC"
        )?;
        let row_ids: Vec<i64> = stmt_sel.query_map(params![playlist_id], |r| r.get(0))?
            .flatten()
            .collect();
        drop(stmt_sel);

        let mut stmt_upd = tx.prepare(
            "UPDATE playlist_tracks SET position = ?1 WHERE id = ?2"
        )?;
        for (new_pos, row_id) in row_ids.iter().enumerate() {
            stmt_upd.execute(params![new_pos as i64, row_id])?;
        }
        drop(stmt_upd);

        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn reorder_playlist_tracks(
        conn: &mut Connection,
        playlist_id: &str,
        track_ids: &[String],
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = conn.transaction()?;

        // Atomic delete and re-insert inside explicit transaction avoids UNIQUE collision
        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
        )?;

        let mut stmt = tx.prepare(
            "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at)
             VALUES (?1, ?2, ?3, ?4)"
        )?;

        for (pos, tid) in track_ids.iter().enumerate() {
            stmt.execute(params![playlist_id, tid, pos as i64, now])?;
        }
        drop(stmt);

        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn insert_split_release(conn: &Connection, release_id: &str) -> Result<()> {
        let now = Utc::now().timestamp();
        conn.execute(
            "INSERT OR REPLACE INTO user_split_releases (release_id, created_at) VALUES (?1, ?2)",
            params![release_id, now],
        )?;
        Ok(())
    }

    pub fn delete_split_release(conn: &Connection, release_id: &str) -> Result<()> {
        conn.execute(
            "DELETE FROM user_split_releases WHERE release_id = ?1",
            params![release_id],
        )?;
        Ok(())
    }

    pub fn get_all_split_releases(conn: &Connection) -> Result<Vec<String>> {
        let mut stmt = conn.prepare("SELECT release_id FROM user_split_releases ORDER BY created_at ASC")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        Ok(ids)
    }

    // Commit Queue Operations
    pub fn insert_commit_batch_and_items(
        conn: &mut Connection,
        batch: &DbCommitQueueBatch,
        items: &[NewCommitItem],
    ) -> Result<()> {
        Self::insert_commit_with_curate_drafts(conn, batch, items, &[], false).map(|_| ())
    }

    pub(crate) fn record_curate_draft_revision(conn: &Connection, album_id: &str, revision: &str) -> Result<i64> {
        conn.execute(
            "INSERT INTO curation_draft_revisions (album_id, revision) VALUES (?1, ?2)
             ON CONFLICT(album_id, revision) DO NOTHING",
            params![album_id, revision],
        )?;
        conn.query_row(
            "SELECT sequence FROM curation_draft_revisions WHERE album_id = ?1 AND revision = ?2",
            params![album_id, revision], |row| row.get(0),
        )
    }

    pub fn insert_commit_with_curate_drafts(
        conn: &mut Connection,
        batch: &DbCommitQueueBatch,
        items: &[NewCommitItem],
        drafts: &[(String, serde_json::Value)],
        preserve_existing_intents: bool,
    ) -> Result<bool> {
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if preserve_existing_intents {
            for item in items {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM commit_queue_items
                     WHERE track_id = ?1 AND status IN ('in_flight', 'failed')
                       AND rowid = (SELECT i.rowid FROM commit_queue_items i
                           JOIN commit_queue_batches b ON b.id = i.batch_id
                           WHERE i.track_id = ?1 AND i.status <> 'cancelled'
                           ORDER BY b.rowid DESC, i.rowid DESC LIMIT 1))",
                    [&item.track_id],
                    |row| row.get(0),
                )?;
                if exists {
                    return Ok(false);
                }
            }
        }
        for (album_id, draft) in drafts {
            let saved_revision: Option<String> = tx.query_row(
                "SELECT CASE WHEN json_valid(draft_json) THEN json_extract(draft_json, '$.revision') END
                 FROM curation_drafts WHERE album_id = ?1",
                [album_id], |row| row.get(0),
            ).optional()?.flatten();
            if let Some(saved) = saved_revision {
                let Some(incoming) = draft["revision"].as_str() else { return Ok(false) };
                let current = Self::record_curate_draft_revision(&tx, album_id, &saved)?;
                let next = Self::record_curate_draft_revision(&tx, album_id, incoming)?;
                if next < current {
                    return Ok(false);
                }
            }
            tx.execute(
                "INSERT INTO curation_drafts (album_id, draft_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(album_id) DO UPDATE SET draft_json = excluded.draft_json, updated_at = excluded.updated_at",
                params![album_id, draft.to_string(), batch.created_at],
            )?;
        }

        tx.execute(
            "INSERT INTO commit_queue_batches (id, description, total_tracks, destination, force_override, status, created_at, completed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                batch.id,
                batch.description,
                batch.total_tracks,
                batch.destination,
                if batch.force_override { 1 } else { 0 },
                batch.status,
                batch.created_at,
                batch.completed_at,
            ],
        )?;

        let mut stmt = tx.prepare(
            "INSERT INTO commit_queue_items (
                id, batch_id, track_id, file_path, mount_id, payload_json, backup_json, expected_crc,
                status, retry_count, error_message, written_bytes, started_at, completed_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'pending', 0, NULL, 0, NULL, NULL)
             ON CONFLICT(track_id) WHERE status = 'pending' DO UPDATE SET
                payload_json = excluded.payload_json,
                batch_id = excluded.batch_id,
                file_path = excluded.file_path,
                mount_id = excluded.mount_id,
                expected_crc = excluded.expected_crc,
                artwork_result_id = NULL",
        )?;

        let parsed_items: Vec<_> = items.iter().map(|item| {
            serde_json::from_str::<serde_json::Value>(&item.payload_json).ok()
        }).collect();
        let revisioned_ids: Vec<_> = items.iter().zip(&parsed_items)
            .filter(|(_, payload)| payload.as_ref().is_some_and(|value|
                value["curate"].as_bool() == Some(true) && value["curateDraftRevision"].is_string()))
            .map(|(item, _)| item.track_id.clone()).collect();
        let lineage_by_track: HashMap<_, _> = super::curate_identity::snapshot(&tx, &revisioned_ids, true)?
            .into_iter().filter_map(|track| Some((track["localTrackId"].as_str()?.to_owned(), track)))
            .collect();
        for (item, mut payload) in items.iter().zip(parsed_items) {
            let mut frozen_payload = None;
            if let Some(payload) = payload.as_mut().filter(|value| value["curate"].as_bool() == Some(true)) {
                if let Some(revision) = payload["curateDraftRevision"].as_str() {
                    let (album_id, _) = drafts.iter()
                        .find(|(_, draft)| draft["revision"].as_str() == Some(revision)
                            && draft["tracks"].as_array().is_some_and(|tracks| tracks.iter()
                                .any(|track| track["trackId"].as_str() == Some(&item.track_id))))
                        .ok_or_else(|| rusqlite::Error::InvalidParameterName("Curate draft revision is missing".into()))?;
                    let target_exists: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM tracks
                         WHERE id = ?1 AND file_path = ?2 AND mount_id = ?3 AND release_id = ?4)",
                        params![item.track_id, item.file_path, item.mount_id, album_id],
                        |row| row.get(0),
                    )?;
                    if !target_exists {
                        return Err(rusqlite::Error::InvalidParameterName("Curate track target changed".into()));
                    }
                    let lineage = lineage_by_track.get(&item.track_id).ok_or_else(||
                        rusqlite::Error::InvalidParameterName("Curate track lineage is unresolved".into()))?;
                    let duplicate: bool = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM commit_queue_items WHERE track_id = ?1 AND status <> 'cancelled'
                         AND CASE WHEN json_valid(payload_json) THEN json_extract(payload_json, '$.curateDraftRevision') END = ?2)",
                        params![item.track_id, revision], |row| row.get(0),
                    )?;
                    if duplicate {
                        return Ok(false);
                    }
                    let sequence = Self::record_curate_draft_revision(&tx, album_id, revision)?;
                    payload["curateDraftSequence"] = serde_json::json!(sequence);
                    payload["curateAlbumId"] = serde_json::json!(album_id);
                    payload["curateLineage"] = lineage.clone();
                    frozen_payload = Some(payload.to_string());

                }
            }
            // A superseded confirmation remains in history with its original payload.
            let pending_id: Option<String> = tx.query_row(
                "SELECT id FROM commit_queue_items WHERE track_id = ?1 AND status = 'pending'
                 AND (?2 OR CASE WHEN json_valid(payload_json)
                    THEN json_extract(payload_json, '$.curateDraftRevision') IS NOT NULL END)",
                params![item.track_id, frozen_payload.is_some()], |row| row.get(0),
            ).optional()?;
            if let Some(id) = pending_id {
                Self::update_commit_item_status(&tx, &id, "cancelled", Some("Superseded by a newer confirmation"), 0)?;
            }
            stmt.execute(params![
                item.id,
                batch.id,
                item.track_id,
                item.file_path,
                item.mount_id,
                frozen_payload.as_deref().unwrap_or(&item.payload_json),
                item.backup_json,
                item.expected_crc,
            ])?;
        }
        drop(stmt);

        let mut count_stmt = tx.prepare("SELECT COUNT(*) FROM commit_queue_items WHERE batch_id = ?1")?;
        let actual_count: i64 = count_stmt.query_row(params![batch.id], |r| r.get(0))?;
        drop(count_stmt);

        tx.execute(
            "UPDATE commit_queue_batches SET total_tracks = ?1 WHERE id = ?2",
            params![actual_count, batch.id],
        )?;

        tx.commit()?;
        Ok(true)
    }

    pub fn claim_next_commit_item(
        conn: &Connection,
        excluded_mounts: &[String],
    ) -> Result<Option<(DbCommitQueueItem, CommitQueueSummary)>> {
        let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
        let Some(item) = Self::fetch_next_pending_commit_item(&tx, excluded_mounts)? else {
            return Ok(None);
        };
        if let Ok(payload) = serde_json::from_str::<serde_json::Value>(&item.payload_json) {
            if let Some(lineage) = payload.get("curateLineage") {
                let target_exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1 AND file_path = ?2 AND mount_id = ?3)",
                    params![item.track_id, item.file_path, item.mount_id], |row| row.get(0),
                )?;
                let current = super::curate_identity::snapshot(&tx, std::slice::from_ref(&item.track_id), false)?;
                if !target_exists || !current.first().is_some_and(|track|
                    track["editionId"] == lineage["editionId"] && track["discId"] == lineage["discId"]) {
                    Self::update_commit_item_status(&tx, &item.id, "failed", Some("Track identity changed after confirmation. Review the album again."), 0)?;
                    tx.commit()?;
                    return Ok(None);
                }
            }
        }
        let summary = Self::mark_commit_item_in_flight_and_get_summary(&tx, &item.id)?;
        tx.commit()?;
        Ok(Some((item, summary)))
    }

    pub fn fetch_next_pending_commit_item(
        conn: &Connection,
        excluded_mounts: &[String],
    ) -> Result<Option<DbCommitQueueItem>> {
        let query = if excluded_mounts.is_empty() {
            "SELECT id, batch_id, track_id, file_path, mount_id, payload_json, backup_json,
                    expected_crc, status, retry_count, error_message, written_bytes, started_at, completed_at
             FROM commit_queue_items
             WHERE status = 'pending' AND NOT EXISTS (
                 SELECT 1 FROM commit_queue_items active
                 WHERE active.track_id = commit_queue_items.track_id AND active.status = 'in_flight'
             )
             ORDER BY rowid ASC
             LIMIT 1".to_string()
        } else {
            let placeholders = excluded_mounts.iter().map(|_| "?").collect::<Vec<_>>().join(",");
            format!(
                "SELECT id, batch_id, track_id, file_path, mount_id, payload_json, backup_json,
                        expected_crc, status, retry_count, error_message, written_bytes, started_at, completed_at
                 FROM commit_queue_items
                 WHERE status = 'pending' AND mount_id NOT IN ({}) AND NOT EXISTS (
                     SELECT 1 FROM commit_queue_items active
                     WHERE active.track_id = commit_queue_items.track_id AND active.status = 'in_flight'
                 )
                 ORDER BY rowid ASC
                 LIMIT 1",
                placeholders
            )
        };

        let mut stmt = conn.prepare(&query)?;
        let mut rows = if excluded_mounts.is_empty() {
            stmt.query([])?
        } else {
            let params_vec: Vec<&dyn rusqlite::ToSql> = excluded_mounts.iter().map(|m| m as &dyn rusqlite::ToSql).collect();
            stmt.query(&params_vec[..])?
        };

        if let Some(row) = rows.next()? {
            Ok(Some(DbCommitQueueItem {
                id: row.get(0)?,
                batch_id: row.get(1)?,
                track_id: row.get(2)?,
                file_path: row.get(3)?,
                mount_id: row.get(4)?,
                payload_json: row.get(5)?,
                backup_json: row.get(6)?,
                expected_crc: row.get(7)?,
                status: row.get(8)?,
                retry_count: row.get(9)?,
                error_message: row.get(10)?,
                written_bytes: row.get(11)?,
                started_at: row.get(12)?,
                completed_at: row.get(13)?,
            }))
        } else {
            Ok(None)
        }
    }

    pub fn update_commit_item_status(
        conn: &Connection,
        item_id: &str,
        status: &str,
        error_message: Option<&str>,
        written_bytes: i64,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let started_at = if status == "in_flight" { Some(now.clone()) } else { None };
        let completed_at = if status == "completed" || status == "failed" || status == "cancelled" {
            Some(now.clone())
        } else {
            None
        };

        if let Some(ref st) = started_at {
            conn.execute(
                "UPDATE commit_queue_items
                 SET status = ?1, started_at = ?2, error_message = ?3, written_bytes = ?4
                 WHERE id = ?5",
                params![status, st, error_message, written_bytes, item_id],
            )?;
        } else if let Some(ref ct) = completed_at {
            conn.execute(
                "UPDATE commit_queue_items
                 SET status = ?1, completed_at = ?2, error_message = ?3, written_bytes = ?4
                 WHERE id = ?5",
                params![status, ct, error_message, written_bytes, item_id],
            )?;

            let batch_id: Option<String> = conn
                .query_row(
                    "SELECT batch_id FROM commit_queue_items WHERE id = ?1",
                    params![item_id],
                    |r| r.get(0),
                )
                .ok();

            if let Some(bid) = batch_id {
                let pending_or_inflight: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM commit_queue_items WHERE batch_id = ?1 AND status IN ('pending', 'in_flight')",
                    params![bid],
                    |r| r.get(0),
                )?;
                if pending_or_inflight == 0 {
                    let final_status: String = conn.query_row(
                        "SELECT CASE
                            WHEN EXISTS (SELECT 1 FROM commit_queue_items WHERE batch_id = ?1 AND status = 'failed') THEN 'failed'
                            WHEN EXISTS (SELECT 1 FROM commit_queue_items WHERE batch_id = ?1 AND status = 'completed') THEN 'completed'
                            ELSE 'cancelled'
                         END",
                        [&bid],
                        |r| r.get(0),
                    )?;
                    conn.execute(
                        "UPDATE commit_queue_batches SET status = ?1, completed_at = ?2 WHERE id = ?3",
                        params![final_status, now, bid],
                    )?;
                }
            }
        } else {
            conn.execute(
                "UPDATE commit_queue_items
                 SET status = ?1, error_message = ?2, written_bytes = ?3
                 WHERE id = ?4",
                params![status, error_message, written_bytes, item_id],
            )?;
        }

        Ok(())
    }

    pub fn requeue_inflight_commit_items_sweep(conn: &Connection) -> Result<Vec<DbCommitQueueItem>> {
        let mut stmt = conn.prepare(
            "SELECT id, batch_id, track_id, file_path, mount_id, payload_json, backup_json,
                    expected_crc, status, retry_count, error_message, written_bytes, started_at, completed_at
             FROM commit_queue_items
             WHERE status = 'in_flight'",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(DbCommitQueueItem {
                id: row.get(0)?,
                batch_id: row.get(1)?,
                track_id: row.get(2)?,
                file_path: row.get(3)?,
                mount_id: row.get(4)?,
                payload_json: row.get(5)?,
                backup_json: row.get(6)?,
                expected_crc: row.get(7)?,
                status: row.get(8)?,
                retry_count: row.get(9)?,
                error_message: row.get(10)?,
                written_bytes: row.get(11)?,
                started_at: row.get(12)?,
                completed_at: row.get(13)?,
            })
        })?;

        let mut inflight_items = Vec::new();
        for item in rows {
            inflight_items.push(item?);
        }
        drop(stmt);

        if !inflight_items.is_empty() {
            let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
            for item in &inflight_items {
                let newer_pending: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM commit_queue_items WHERE track_id = ?1 AND status = 'pending')",
                    [&item.track_id],
                    |row| row.get(0),
                )?;
                if newer_pending {
                    Self::update_commit_item_status(
                        &tx, &item.id, "cancelled", Some("Superseded during startup recovery"), 0,
                    )?;
                }
            }
            tx.execute(
                "UPDATE commit_queue_items
                 SET status = 'pending', retry_count = retry_count + 1, error_message = 'Reset during startup recovery'
                 WHERE status = 'in_flight'",
                [],
            )?;
            tx.commit()?;
        }

        Ok(inflight_items)
    }

    pub fn cancel_batch_pending_items(conn: &Connection, batch_id: &str) -> Result<usize> {
        let now = Utc::now().to_rfc3339();
        let count = conn.execute(
            "UPDATE commit_queue_items
             SET status = 'cancelled', completed_at = ?1
             WHERE batch_id = ?2 AND status = 'pending'",
            params![now, batch_id],
        )?;

        let remaining: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_items WHERE batch_id = ?1 AND status IN ('pending', 'in_flight')",
            params![batch_id],
            |r| r.get(0),
        )?;

        if remaining == 0 {
            conn.execute(
                "UPDATE commit_queue_batches SET status = 'cancelled', completed_at = ?1 WHERE id = ?2",
                params![now, batch_id],
            )?;
        }

        Ok(count)
    }

    pub fn fetch_completed_items_for_undo(conn: &Connection, batch_id: &str) -> Result<Vec<DbCommitQueueItem>> {
        let mut stmt = conn.prepare(
            "SELECT id, batch_id, track_id, file_path, mount_id, payload_json, backup_json,
                    expected_crc, status, retry_count, error_message, written_bytes, started_at, completed_at
             FROM commit_queue_items
             WHERE batch_id = ?1 AND status = 'completed'
             ORDER BY completed_at DESC",
        )?;
        let rows = stmt.query_map(params![batch_id], |row| {
            Ok(DbCommitQueueItem {
                id: row.get(0)?,
                batch_id: row.get(1)?,
                track_id: row.get(2)?,
                file_path: row.get(3)?,
                mount_id: row.get(4)?,
                payload_json: row.get(5)?,
                backup_json: row.get(6)?,
                expected_crc: row.get(7)?,
                status: row.get(8)?,
                retry_count: row.get(9)?,
                error_message: row.get(10)?,
                written_bytes: row.get(11)?,
                started_at: row.get(12)?,
                completed_at: row.get(13)?,
            })
        })?;

        let mut items = Vec::new();
        for item in rows {
            items.push(item?);
        }
        Ok(items)
    }

    pub fn get_commit_queue_summary(conn: &Connection) -> Result<CommitQueueSummary> {
        let pending_items: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_items WHERE status = 'pending'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let inflight_items: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_items WHERE status = 'in_flight'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let completed_items: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_items WHERE status = 'completed'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let failed_items: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_items WHERE status = 'failed'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let total_written_bytes: i64 = conn.query_row(
            "SELECT COALESCE(SUM(written_bytes), 0) FROM commit_queue_items WHERE status = 'completed'",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let total_batches: i64 = conn.query_row(
            "SELECT COUNT(*) FROM commit_queue_batches",
            [],
            |r| r.get(0),
        ).unwrap_or(0);

        let active_batch: Option<(String, Option<String>)> = conn.query_row(
            "SELECT b.id, b.description
             FROM commit_queue_batches b
             WHERE b.status IN ('pending', 'in_flight')
                OR EXISTS (SELECT 1 FROM commit_queue_items i WHERE i.batch_id = b.id AND i.status IN ('pending', 'in_flight'))
             ORDER BY b.created_at ASC
             LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).ok();

        let (active_batch_id, active_batch_description) = match active_batch {
            Some((id, desc)) => (Some(id), desc),
            None => (None, None),
        };

        let is_empty = pending_items == 0 && inflight_items == 0;

        Ok(CommitQueueSummary {
            total_batches,
            active_batch_id,
            active_batch_description,
            pending_items,
            inflight_items,
            completed_items,
            failed_items,
            total_written_bytes,
            is_paused: false,
            is_empty,
        })
    }

    /// Returns item counts for the currently active commit batch, or the most
    /// recently created batch when the queue is idle. UI progress is per-batch;
    /// lifetime queue totals make each new commit appear to continue the last.
    pub fn get_commit_batch_progress(
        conn: &Connection,
        preferred_batch_id: Option<&str>,
    ) -> Result<(i64, i64, i64, i64)> {
        let batch_id = match preferred_batch_id {
            Some(id) => Some(id.to_string()),
            None => conn
                .query_row(
                    "SELECT id FROM commit_queue_batches ORDER BY created_at DESC, rowid DESC LIMIT 1",
                    [],
                    |row| row.get::<_, String>(0),
                )
                .ok(),
        };

        let Some(batch_id) = batch_id else {
            return Ok((0, 0, 0, 0));
        };

        let count_status = |status: &str| -> Result<i64> {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM commit_queue_items WHERE batch_id = ?1 AND status = ?2",
                rusqlite::params![batch_id, status],
                |row| row.get(0),
            )?)
        };

        Ok((
            count_status("pending")?,
            count_status("in_flight")?,
            count_status("completed")?,
            count_status("failed")?,
        ))
    }

    pub fn set_batch_override(conn: &Connection, batch_id: &str, allow: bool) -> Result<()> {
        conn.execute(
            "UPDATE commit_queue_batches SET force_override = ?1 WHERE id = ?2",
            params![if allow { 1 } else { 0 }, batch_id],
        )?;
        Ok(())
    }

    pub fn is_batch_override_allowed(conn: &Connection, batch_id: &str) -> Result<bool> {
        let override_val: i32 = conn.query_row(
            "SELECT force_override FROM commit_queue_batches WHERE id = ?1",
            params![batch_id],
            |r| r.get(0),
        )?;
        Ok(override_val != 0)
    }

    pub fn get_queued_track_ids(conn: &Connection) -> Result<Vec<String>> {
        let mut stmt = conn.prepare(
            "SELECT DISTINCT track_id FROM commit_queue_items WHERE status IN ('pending', 'in_flight')",
        )?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        let mut ids = Vec::new();
        for id in rows {
            ids.push(id?);
        }
        Ok(ids)
    }

    /// Atomically updates a commit item to 'completed' and returns the updated queue summary
    /// in a single SQLite connection lock acquisition.
    pub fn complete_commit_item_and_get_summary(
        conn: &Connection,
        item_id: &str,
        written_bytes: i64,
    ) -> Result<CommitQueueSummary> {
        Self::update_commit_item_status(conn, item_id, "completed", None, written_bytes)?;
        Self::get_commit_queue_summary(conn)
    }

    /// Atomically updates a commit item to 'failed' and returns the updated queue summary
    /// in a single SQLite connection lock acquisition.
    pub fn fail_commit_item_and_get_summary(
        conn: &Connection,
        item_id: &str,
        error_msg: &str,
    ) -> Result<CommitQueueSummary> {
        Self::update_commit_item_status(conn, item_id, "failed", Some(error_msg), 0)?;
        Self::get_commit_queue_summary(conn)
    }

    /// Atomically updates a commit item to 'in_flight' and returns the updated queue summary
    /// in a single SQLite connection lock acquisition.
    pub fn mark_commit_item_in_flight_and_get_summary(
        conn: &Connection,
        item_id: &str,
    ) -> Result<CommitQueueSummary> {
        Self::update_commit_item_status(conn, item_id, "in_flight", None, 0)?;
        Self::get_commit_queue_summary(conn)
    }

}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::schema::initialize_schema;

    #[test]
    fn curate_batch_replaces_pending_intent_and_updates_staging_atomically() {
        let mut conn = Connection::open_in_memory().unwrap();
        initialize_schema(&conn).unwrap();
        conn.execute(
            "INSERT INTO curation_drafts VALUES ('existing', '{\"version\":1,\"staged\":true}', 'before')",
            [],
        ).unwrap();
        let mut batch = DbCommitQueueBatch {
            id: "first".into(), description: Some("Tier 1".into()), total_tracks: 1,
            destination: "embedded".into(), force_override: false, status: "pending".into(),
            created_at: "2026-01-01".into(), completed_at: None,
        };
        let mut item = NewCommitItem {
            id: "first-item".into(), track_id: "track".into(), file_path: "track.wav".into(),
            mount_id: "disk".into(), payload_json: r#"{"curate":true,"genre":"Confirmed"}"#.into(),
            backup_json: "{}".into(), expected_crc: None,
        };
        let new_draft = serde_json::json!({"version": 1, "staged": false});
        assert!(DbOperations::insert_commit_with_curate_drafts(
            &mut conn, &batch, std::slice::from_ref(&item),
            &[("existing".into(), new_draft.clone()), ("new".into(), new_draft.clone())],
            true,
        ).unwrap());
        let staged: bool = conn.query_row(
            "SELECT json_extract(draft_json, '$.staged') FROM curation_drafts WHERE album_id = 'existing'",
            [], |row| row.get(0),
        ).unwrap();
        assert!(!staged);
        batch.id = "conflicting".into();
        item.id = "second-item".into();
        item.payload_json = r#"{"curate":true,"genre":"Updated"}"#.into();
        assert!(DbOperations::insert_commit_with_curate_drafts(
            &mut conn, &batch, &[item], &[("unconfirmed".into(), new_draft)], true,
        ).unwrap());
        let draft_count: i64 = conn.query_row("SELECT COUNT(*) FROM curation_drafts", [], |r| r.get(0)).unwrap();
        assert_eq!(draft_count, 3);
        let queued = DbOperations::fetch_next_pending_commit_item(&conn, &[]).unwrap().unwrap();
        assert_eq!(queued.id, "first-item");
        assert!(queued.payload_json.contains("Updated"));
    }

    #[test]
    fn test_commit_queue_operations_and_coalescence() {
        let mut conn = Connection::open_in_memory().unwrap();
        initialize_schema(&conn).unwrap();

        // 1. Enqueue initial batch
        let batch = DbCommitQueueBatch {
            id: "batch-1".to_string(),
            description: Some("First Batch".to_string()),
            total_tracks: 2,
            destination: "embedded".to_string(),
            force_override: false,
            status: "pending".to_string(),
            created_at: Utc::now().to_rfc3339(),
            completed_at: None,
        };

        let items = vec![
            NewCommitItem {
                id: "item-1".to_string(),
                track_id: "trk-100".to_string(),
                file_path: "C:\\Music\\Song1.flac".to_string(),
                mount_id: "mount-1".to_string(),
                payload_json: r#"{"title":"Song 1 New"}"#.to_string(),
                backup_json: r#"{"title":"Song 1 Original"}"#.to_string(),
                expected_crc: Some("CRC123".to_string()),
            },
            NewCommitItem {
                id: "item-2".to_string(),
                track_id: "trk-200".to_string(),
                file_path: "C:\\Music\\Song2.flac".to_string(),
                mount_id: "mount-2".to_string(),
                payload_json: r#"{"title":"Song 2 New"}"#.to_string(),
                backup_json: r#"{"title":"Song 2 Original"}"#.to_string(),
                expected_crc: None,
            },
        ];

        DbOperations::insert_commit_batch_and_items(&mut conn, &batch, &items).unwrap();

        let summary = DbOperations::get_commit_queue_summary(&conn).unwrap();
        assert_eq!(summary.pending_items, 2);
        assert_eq!(summary.inflight_items, 0);

        // 2. Re-edit trk-100 before write: should coalesce in-place and PRESERVE original backup_json!
        let batch2 = DbCommitQueueBatch {
            id: "batch-2".to_string(),
            description: Some("Re-edit Batch".to_string()),
            total_tracks: 1,
            destination: "embedded".to_string(),
            force_override: false,
            status: "pending".to_string(),
            created_at: Utc::now().to_rfc3339(),
            completed_at: None,
        };

        let reedit_items = vec![
            NewCommitItem {
                id: "item-3".to_string(),
                track_id: "trk-100".to_string(),
                file_path: "C:\\Music\\Song1.flac".to_string(),
                mount_id: "mount-1".to_string(),
                payload_json: r#"{"title":"Song 1 Re-Edited"}"#.to_string(),
                backup_json: r#"{"title":"Song 1 Overwrite Attempt"}"#.to_string(),
                expected_crc: Some("CRC456".to_string()),
            },
        ];

        DbOperations::insert_commit_batch_and_items(&mut conn, &batch2, &reedit_items).unwrap();

        // Count pending: still 2 items (not 3!)
        let summary2 = DbOperations::get_commit_queue_summary(&conn).unwrap();
        assert_eq!(summary2.pending_items, 2);

        // Fetch trk-100: payload is updated to re-edited, but backup_json is preserved as Song 1 Original!
        let fetched = DbOperations::fetch_next_pending_commit_item(&conn, &[]).unwrap().unwrap();
        assert_eq!(fetched.track_id, "trk-100");
        assert_eq!(fetched.payload_json, r#"{"title":"Song 1 Re-Edited"}"#);
        assert_eq!(fetched.backup_json, r#"{"title":"Song 1 Original"}"#);

        // 3. Mark in_flight
        let (claimed, _) = DbOperations::claim_next_commit_item(&conn, &[]).unwrap().unwrap();
        assert_eq!(claimed.id, fetched.id);
        let summary3 = DbOperations::get_commit_queue_summary(&conn).unwrap();
        assert_eq!(summary3.pending_items, 1);
        assert_eq!(summary3.inflight_items, 1);

        // 4. Test mount exclusion
        let next_without_mount2 = DbOperations::fetch_next_pending_commit_item(&conn, &["mount-2".to_string()]).unwrap();
        assert!(next_without_mount2.is_none());

        let next_with_mount2 = DbOperations::fetch_next_pending_commit_item(&conn, &[]).unwrap().unwrap();
        assert_eq!(next_with_mount2.track_id, "trk-200");

        // 5. Test startup crash sweep
        let swept = DbOperations::requeue_inflight_commit_items_sweep(&conn).unwrap();
        assert_eq!(swept.len(), 1);
        assert_eq!(swept[0].id, fetched.id);

        let summary_after_sweep = DbOperations::get_commit_queue_summary(&conn).unwrap();
        assert_eq!(summary_after_sweep.pending_items, 2);
        assert_eq!(summary_after_sweep.inflight_items, 0);

        // 6. Test complete and undo
        DbOperations::update_commit_item_status(&conn, &fetched.id, "completed", None, 1024).unwrap();
        let undo_items = DbOperations::fetch_completed_items_for_undo(&conn, &fetched.batch_id).unwrap();
        assert_eq!(undo_items.len(), 1);
        assert_eq!(undo_items[0].backup_json, r#"{"title":"Song 1 Original"}"#);

        // Recovery preserves the newer confirmation if a crash interrupted an older write.
        let (interrupted, _) = DbOperations::claim_next_commit_item(&conn, &[]).unwrap().unwrap();
        let newer_batch = DbCommitQueueBatch { id: "batch-3".to_string(), ..batch };
        DbOperations::insert_commit_batch_and_items(&mut conn, &newer_batch, &[NewCommitItem {
            id: "item-4".to_string(),
            track_id: interrupted.track_id.clone(),
            file_path: interrupted.file_path.clone(),
            mount_id: interrupted.mount_id.clone(),
            payload_json: r#"{"title":"Newest intent"}"#.to_string(),
            backup_json: interrupted.backup_json.clone(),
            expected_crc: None,
        }]).unwrap();
        DbOperations::requeue_inflight_commit_items_sweep(&conn).unwrap();
        let (next, _) = DbOperations::claim_next_commit_item(&conn, &[]).unwrap().unwrap();
        assert_eq!(next.payload_json, r#"{"title":"Newest intent"}"#);
    }

    #[test]
    fn dsd_fingerprint_exclusion_mtime_backfill_and_orphan_prune() {
        let mut conn = Connection::open_in_memory().unwrap();
        initialize_schema(&conn).unwrap();

        let root = r"\\192.168.1.6\rajafans\Master\Tamil\A.R.Rahman";
        let rel_i_untagged = DbRelease {
            id: "rel-old-i".into(),
            title: "I".into(),
            folder_path: format!(r"{}\I", root),
            folder_name: "I".into(),
            artist_credit: "Unknown Artist".into(),
            composer_name: None,
            release_year: None,
            genre_tags: None,
            front_cover_url: None,
            backdrop_url: None,
            target_folder_path: None,
            is_compilation: false,
            physical_combo_title: None,
            created_at: "2026-01-01".into(),
            master_album_id: None,
            is_favorite: false,
            scan_cover_hash: None,
            scan_cover_source: None,
        };
        let rel_i_tagged = DbRelease {
            id: "rel-new-i".into(),
            title: "I (Sony)".into(),
            folder_path: format!(r"{}\I", root),
            folder_name: "I".into(),
            artist_credit: "A. R. Rahman".into(),
            composer_name: Some("A. R. Rahman".into()),
            release_year: Some(2014),
            genre_tags: None,
            front_cover_url: None,
            backdrop_url: None,
            target_folder_path: None,
            is_compilation: false,
            physical_combo_title: None,
            created_at: "2026-01-01".into(),
            master_album_id: None,
            is_favorite: false,
            scan_cover_hash: None,
            scan_cover_source: None,
        };
        let rel_external_empty = DbRelease {
            id: "rel-ext-empty".into(),
            title: "Other Folder".into(),
            folder_path: r"D:\Music\Other".into(),
            folder_name: "Other".into(),
            artist_credit: "Someone".into(),
            composer_name: None,
            release_year: Some(2020),
            genre_tags: None,
            front_cover_url: None,
            backdrop_url: None,
            target_folder_path: None,
            is_compilation: false,
            physical_combo_title: None,
            created_at: "2026-01-01".into(),
            master_album_id: None,
            is_favorite: false,
            scan_cover_hash: None,
            scan_cover_source: None,
        };
        DbOperations::upsert_releases_batch(&mut conn, &[rel_i_untagged, rel_i_tagged, rel_external_empty]).unwrap();

        let untagged_dsf = DbTrack {
            id: "trk-dsf-untagged".into(),
            release_id: "rel-new-i".into(),
            mount_id: "mount-local".into(),
            folder_path: format!(r"{}\I", root),
            folder_name: "I".into(),
            file_path: format!(r"{}\I\05.dsf", root),
            file_name: "05.dsf".into(),
            file_size: 1000,
            mtime: 10,
            title: "05".into(),
            artist_credit: "Unknown Artist".into(),
            album_title: "I".into(),
            release_year: None,
            track_number: None,
            disc_number: None,
            genre: None,
            composer: None,
            duration_secs: 200.0,
            format: "DSF".into(),
            sample_rate: Some(11_289_600),
            bit_depth: Some(1),
            channels: Some(2),
            dr_score: None,
            has_embedded_art: false,
            sidecar_status: "in_sync".into(),
            sidecar_edits_json: None,
            is_online: true,
            work_title: None,
            movement_number: None,
            movement_title: None,
            is_compilation: false,
            album_artist: None,
            original_album: None,
            original_year: None,
            acoustid_fingerprint: None,
            musicbrainz_recording_id: None,
            created_at: "2026-01-01".into(),
        };
        let tagged_dff = DbTrack {
            id: "trk-dff-tagged".into(),
            file_path: format!(r"{}\I\06.dff", root),
            file_name: "06.dff".into(),
            format: "DFF".into(),
            artist_credit: "A. R. Rahman".into(),
            release_year: Some(2014),
            ..untagged_dsf.clone()
        };
        let online_flac = DbTrack {
            id: "trk-flac".into(),
            file_path: format!(r"{}\I\07.flac", root),
            file_name: "07.flac".into(),
            format: "FLAC".into(),
            sample_rate: Some(44100),
            bit_depth: Some(16),
            ..tagged_dff.clone()
        };
        DbOperations::upsert_tracks_batch(&mut conn, &[untagged_dsf, tagged_dff, online_flac]).unwrap();

        // 1. Fingerprinting queue skips .dsf and .dff, selecting only .flac.
        let pending_fp = DbOperations::get_unfingerprinted_tracks(&conn, 10).unwrap();
        assert_eq!(pending_fp.len(), 1);
        assert_eq!(pending_fp[0].0, "trk-flac");

        // 2. Quick-rescan mtimes omit untagged DSD row so it gets re-probed automatically, while keeping tagged DSD + FLAC.
        let mtimes = DbOperations::get_file_mtimes(&conn, root).unwrap();
        let mtime_paths: Vec<&str> = mtimes.iter().map(|m| m.file_path.as_str()).collect();
        assert!(!mtime_paths.iter().any(|p| p.ends_with("05.dsf")));
        assert!(mtime_paths.iter().any(|p| p.ends_with("06.dff")));
        assert!(mtime_paths.iter().any(|p| p.ends_with("07.flac")));

        // 3. Pruning empty releases cleans orphaned rel-old-i under scanned root without touching external release.
        let pruned = DbOperations::prune_empty_releases_in_folder(&conn, root).unwrap();
        assert_eq!(pruned, 1);
        let remaining_ids: Vec<String> = conn
            .prepare("SELECT id FROM releases ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .filter_map(|r| r.ok())
            .collect();
        assert_eq!(remaining_ids, vec!["rel-ext-empty".to_string(), "rel-new-i".to_string()]);
    }

    #[test]
    fn split_multi_artist_credits_rejects_missing_artist_placeholders() {
        for placeholder in [
            "Unknown",
            "VA",
            "V.A.",
            "V/A",
            "Various",
            "Various Artists",
            "Untagged",
            "Track 01",
            "???",
            "0000",
        ] {
            assert!(
                DbOperations::split_multi_artist_credits(placeholder, None).is_empty(),
                "expected no credits for {placeholder:?}"
            );
        }

        let mixed = DbOperations::split_multi_artist_credits(
            "A. R. Rahman, VA, Untagged feat. S. P. Balasubrahmanyam, V.A.",
            Some("N/A"),
        );
        let names: Vec<(&str, &str)> = mixed
            .iter()
            .map(|(n, r, _, _)| (n.as_str(), r.as_str()))
            .collect();
        assert_eq!(
            names,
            vec![
                ("A. R. Rahman", "Primary"),
                ("S. P. Balasubrahmanyam", "Featured"),
            ]
        );
    }

    #[test]
    fn desktop_sqlite_queries_apply_metadata_overlays_without_album_artist_fallback() {
        let mut conn = Connection::open_in_memory().unwrap();
        initialize_schema(&conn).unwrap();

        let mount = DbStorageMount {
            id: "m1".into(),
            name: "Local".into(),
            mount_path: "/music".into(),
            r#type: "local".into(),
            file_system: "ext4".into(),
            total_bytes: 1_000,
            used_bytes: 100,
            is_read_only_locked: false,
            status: "online".into(),
            health_score: "healthy".into(),
            smart_ok: true,
            temp_celsius: 35.0,
            last_seen_timestamp: "2026-01-01T00:00:00Z".into(),
        };
        DbOperations::upsert_storage_mount(&conn, &mount).unwrap();

        let release = DbRelease {
            id: "rel-1".into(),
            title: "Raw Album".into(),
            folder_path: "/music/Raw".into(),
            folder_name: "Raw".into(),
            artist_credit: "Raw Album Artist".into(),
            composer_name: Some("Raw Composer".into()),
            release_year: Some(1990),
            genre_tags: Some("Soundtrack".into()),
            front_cover_url: None,
            backdrop_url: None,
            target_folder_path: None,
            is_compilation: false,
            physical_combo_title: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            master_album_id: None,
            is_favorite: false,
            scan_cover_hash: None,
            scan_cover_source: None,
        };
        DbOperations::upsert_releases_batch(&mut conn, &[release]).unwrap();

        let trk_overlaid = DbTrack {
            id: "trk-1".into(),
            release_id: "rel-1".into(),
            mount_id: "m1".into(),
            folder_path: "/music/Raw".into(),
            folder_name: "Raw".into(),
            file_path: "/music/Raw/01.flac".into(),
            file_name: "01.flac".into(),
            file_size: 100,
            mtime: 1,
            title: "Track 01".into(),
            artist_credit: "Unknown Artist".into(),
            album_title: "Raw Album".into(),
            release_year: Some(1990),
            track_number: Some(1),
            disc_number: Some(1),
            genre: Some("Soundtrack".into()),
            composer: Some("Raw Composer".into()),
            duration_secs: 200.0,
            format: "FLAC".into(),
            sample_rate: Some(44100),
            bit_depth: Some(16),
            channels: Some(2),
            dr_score: None,
            has_embedded_art: false,
            sidecar_status: "in_sync".into(),
            sidecar_edits_json: None,
            is_online: true,
            work_title: None,
            movement_number: None,
            movement_title: None,
            is_compilation: false,
            album_artist: Some("Raw Album Artist".into()),
            original_album: None,
            original_year: None,
            acoustid_fingerprint: None,
            musicbrainz_recording_id: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let trk_missing_artist = DbTrack {
            id: "trk-2".into(),
            file_path: "/music/Raw/02.flac".into(),
            file_name: "02.flac".into(),
            title: "Track 02".into(),
            artist_credit: "Unknown Artist".into(),
            track_number: Some(2),
            ..trk_overlaid.clone()
        };
        DbOperations::upsert_tracks_batch(&mut conn, &[trk_overlaid, trk_missing_artist]).unwrap();

        // Apply release and track overlays (trk-2 intentionally has NO track_artist overlay).
        conn.execute_batch(
            "
            INSERT INTO metadata_overlays(entity_type, entity_id, field_name, value_text, origin, locked)
            VALUES
                ('release', 'rel-1', 'album', 'Roja (1992)', 'auto', 0),
                ('release', 'rel-1', 'album_artist', 'A. R. Rahman', 'auto', 0),
                ('release', 'rel-1', 'year', '1992', 'auto', 0),
                ('release', 'rel-1', 'composer', 'A. R. Rahman', 'auto', 0),
                ('release', 'rel-1', 'genre', 'Film Score', 'auto', 0),
                ('track', 'trk-1', 'track_title', 'Chinna Chinna Aasai', 'user', 1),
                ('track', 'trk-1', 'track_artist', 'Minmini', 'user', 1),
                ('track', 'trk-1', 'year', '1993', 'user', 1);
            ",
        )
        .unwrap();

        let tracks = DbOperations::get_tracks(&conn, None, None, Some(true)).unwrap();
        assert_eq!(tracks.len(), 2);
        let t1 = tracks.iter().find(|t| t.id == "trk-1").unwrap();
        assert_eq!(t1.title, "Chinna Chinna Aasai");
        assert_eq!(t1.artist_credit, "Minmini");
        assert_eq!(t1.album_title, "Roja (1992)");
        assert_eq!(t1.album_artist.as_deref(), Some("A. R. Rahman"));
        assert_eq!(t1.composer.as_deref(), Some("A. R. Rahman"));
        assert_eq!(t1.genre.as_deref(), Some("Film Score"));
        assert_eq!(t1.release_year, Some(1993));

        // trk-2 keeps raw "Unknown Artist" and NEVER falls back to album_artist ("A. R. Rahman").
        let t2 = tracks.iter().find(|t| t.id == "trk-2").unwrap();
        assert_eq!(t2.artist_credit, "Unknown Artist");
        assert_eq!(t2.album_title, "Roja (1992)");
        assert_eq!(t2.release_year, Some(1992));

        let releases = DbOperations::get_releases_page(&conn, Some(true), 10, 0).unwrap();
        assert_eq!(releases.len(), 1);
        assert_eq!(releases[0].title, "Roja (1992)");
        assert_eq!(releases[0].artist_credit, "A. R. Rahman");
        assert_eq!(releases[0].composer_name.as_deref(), Some("A. R. Rahman"));
        assert_eq!(releases[0].genre_tags.as_deref(), Some("Film Score"));
        assert_eq!(releases[0].release_year, Some(1992));

        let search = DbOperations::search_catalog(&conn, "Minmini", 10).unwrap();
        assert_eq!(search.tracks.len(), 1);
        assert_eq!(search.tracks[0].id, "trk-1");
        assert_eq!(search.tracks[0].title, "Chinna Chinna Aasai");

        let search_alb = DbOperations::search_catalog(&conn, "Roja", 10).unwrap();
        assert_eq!(search_alb.albums.len(), 1);
        assert_eq!(search_alb.albums[0].title, "Roja (1992)");

        DbOperations::create_playlist(
            &mut conn,
            "pl-1",
            "OST Picks",
            None,
            None,
            None,
            None,
            &["trk-1".into(), "trk-2".into()],
        )
        .unwrap();
        let pl = DbOperations::get_playlist_details(&conn, "pl-1").unwrap().unwrap();
        assert_eq!(pl.tracks.len(), 2);

        // Verify upsert_track_artist_credits deletes stale credits on re-upsert
        DbOperations::upsert_track_artist_credits(
            &mut conn,
            "trk-1",
            &[("Wrong Artist".into(), "Primary".into(), String::new(), 0)],
        )
        .unwrap();
        DbOperations::upsert_track_artist_credits(
            &mut conn,
            "trk-1",
            &[("Minmini".into(), "Primary".into(), String::new(), 0)],
        )
        .unwrap();
        let credit_names: Vec<String> = conn
            .prepare(
                "SELECT ca.name FROM track_artist_credits tac JOIN canonical_artists ca ON ca.id=tac.canonical_artist_id WHERE tac.track_id='trk-1'",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(credit_names, vec!["Minmini"]);
        assert_eq!(pl.tracks[0].title, "Chinna Chinna Aasai");
        assert_eq!(pl.tracks[0].artist_credit, "Minmini");
        assert_eq!(pl.tracks[1].artist_credit, "Unknown Artist");
    }
}
