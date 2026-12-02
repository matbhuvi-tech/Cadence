-- Catalogue tables from v0.1.0-rc.1 src-tauri/src/db/schema.rs.
CREATE TABLE IF NOT EXISTS storage_mounts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    mount_path TEXT NOT NULL UNIQUE,
    mount_type TEXT NOT NULL,
    file_system TEXT NOT NULL,
    total_bytes INTEGER NOT NULL DEFAULT 0,
    used_bytes INTEGER NOT NULL DEFAULT 0,
    is_readonly_locked INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'online',
    health_score TEXT NOT NULL DEFAULT 'healthy',
    smart_ok INTEGER NOT NULL DEFAULT 1,
    temp_celsius REAL NOT NULL DEFAULT 35.0,
    last_seen_timestamp TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS watched_folders (
    id TEXT PRIMARY KEY,
    mount_id TEXT NOT NULL,
    folder_path TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    scan_mode TEXT NOT NULL DEFAULT 'realtime',
    ignore_patterns TEXT,
    is_enabled INTEGER NOT NULL DEFAULT 1,
    last_scanned_timestamp TEXT,
    FOREIGN KEY(mount_id) REFERENCES storage_mounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS master_albums (
    id TEXT PRIMARY KEY,
    canonical_title TEXT NOT NULL,
    canonical_artist TEXT NOT NULL,
    default_release_id TEXT REFERENCES releases(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS releases (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    folder_path TEXT NOT NULL,
    folder_name TEXT NOT NULL,
    artist_credit TEXT NOT NULL,
    composer_name TEXT,
    release_year INTEGER,
    genre_tags TEXT,
    front_cover_url TEXT,
    backdrop_url TEXT,
    target_folder_path TEXT,
    is_compilation INTEGER NOT NULL DEFAULT 0,
    physical_combo_title TEXT,
    master_album_id TEXT REFERENCES master_albums(id) ON DELETE SET NULL,
    is_favorite INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tracks (
    id TEXT PRIMARY KEY,
    release_id TEXT NOT NULL,
    mount_id TEXT NOT NULL,
    folder_path TEXT NOT NULL,
    folder_name TEXT NOT NULL,
    file_path TEXT NOT NULL UNIQUE,
    file_name TEXT NOT NULL,
    file_size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    title TEXT NOT NULL,
    artist_credit TEXT NOT NULL,
    album_title TEXT NOT NULL,
    release_year INTEGER,
    track_number INTEGER,
    genre TEXT,
    composer TEXT,
    duration_secs REAL NOT NULL DEFAULT 0.0,
    format TEXT NOT NULL,
    sample_rate INTEGER,
    bit_depth INTEGER,
    channels INTEGER,
    dr_score INTEGER,
    has_embedded_art INTEGER NOT NULL DEFAULT 0,
    sidecar_status TEXT NOT NULL DEFAULT 'in_sync',
    sidecar_edits_json TEXT,
    is_online INTEGER NOT NULL DEFAULT 1,
    work_title TEXT,
    movement_number TEXT,
    movement_title TEXT,
    is_compilation INTEGER NOT NULL DEFAULT 0,
    album_artist TEXT,
    original_album TEXT,
    original_year INTEGER,
    acoustid_fingerprint TEXT,
    musicbrainz_recording_id TEXT,
    created_at TEXT NOT NULL,
    FOREIGN KEY(release_id) REFERENCES releases(id) ON DELETE CASCADE,
    FOREIGN KEY(mount_id) REFERENCES storage_mounts(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS playlists (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT,
    cover_art_url TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    tags TEXT,
    listening_notes TEXT
);

CREATE TABLE IF NOT EXISTS playlist_tracks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at TEXT NOT NULL
);
