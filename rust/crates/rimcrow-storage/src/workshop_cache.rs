//! 獨立可重建之外置工坊快取庫（`workshop_cache.db`）。

use crate::StorageError;
use rusqlite::{Connection, params};
use std::fs;
use std::path::Path;

const WORKSHOP_CACHE_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS workshop_manifest (
    workshop_id       TEXT PRIMARY KEY,
    package_id        TEXT COLLATE NOCASE,
    name              TEXT,
    author            TEXT,
    game_versions_json TEXT NOT NULL DEFAULT '[]',
    dependencies_json  TEXT NOT NULL DEFAULT '{}'
);

CREATE INDEX IF NOT EXISTS idx_ws_manifest_pkg ON workshop_manifest(package_id);

CREATE TABLE IF NOT EXISTS workshop_online_cache (
    workshop_id                 TEXT PRIMARY KEY,
    title                       TEXT,
    short_description           TEXT,
    description                 TEXT,
    author_steam_id             TEXT,
    preview_url                 TEXT,
    screenshots_json            TEXT NOT NULL DEFAULT '[]',
    tags_json                   TEXT NOT NULL DEFAULT '[]',
    kv_tags_json                TEXT NOT NULL DEFAULT '[]',
    children_json               TEXT NOT NULL DEFAULT '[]',
    revision_change_number      INTEGER NOT NULL DEFAULT 0,
    file_size                   INTEGER NOT NULL DEFAULT 0,
    stats_json                  TEXT NOT NULL DEFAULT '{}',
    item_type                   TEXT NOT NULL DEFAULT 'mod',
    consumer_app_id             INTEGER NOT NULL DEFAULT 0,
    status_json                 TEXT NOT NULL DEFAULT '{}',
    maybe_inappropriate_sex     INTEGER NOT NULL DEFAULT 0,
    maybe_inappropriate_violence INTEGER NOT NULL DEFAULT 0,
    translations_json           TEXT NOT NULL DEFAULT '{}',
    playtime_stats_json         TEXT,
    time_created                INTEGER NOT NULL DEFAULT 0,
    time_updated                INTEGER NOT NULL DEFAULT 0,
    summary_last_sync_time      INTEGER NOT NULL DEFAULT 0,
    detail_last_sync_time       INTEGER NOT NULL DEFAULT 0,
    last_sync_time              INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS workshop_author_cache (
    steam_id       TEXT PRIMARY KEY,
    personaname    TEXT,
    profile_url    TEXT,
    avatar         TEXT,
    country_code   TEXT,
    time_created   INTEGER NOT NULL DEFAULT 0,
    last_sync_time INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS mod_replacements (
    id                INTEGER PRIMARY KEY AUTOINCREMENT,
    old_workshop_id   TEXT,
    old_package_id    TEXT COLLATE NOCASE,
    old_name          TEXT,
    old_author        TEXT,
    new_workshop_id   TEXT,
    new_package_id    TEXT,
    new_name          TEXT,
    old_versions_json TEXT NOT NULL DEFAULT '[]',
    new_versions_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS ext_dataset_state (
    dataset_name          TEXT PRIMARY KEY,
    source_path           TEXT,
    file_size             INTEGER NOT NULL DEFAULT 0,
    file_mtime            INTEGER NOT NULL DEFAULT 0,
    source_version        TEXT,
    import_schema_version INTEGER NOT NULL DEFAULT 1,
    row_count             INTEGER NOT NULL DEFAULT 0,
    last_import_time      INTEGER NOT NULL DEFAULT 0
);
"#;

/// 外置工坊快取庫。
pub struct WorkshopCacheDb {
    conn: Connection,
}

impl WorkshopCacheDb {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        conn.execute_batch(WORKSHOP_CACHE_SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(WORKSHOP_CACHE_SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn upsert_manifest(
        &self,
        workshop_id: &str,
        package_id: Option<&str>,
        name: Option<&str>,
        author: Option<&str>,
        game_versions_json: &str,
        dependencies_json: &str,
    ) -> Result<(), StorageError> {
        self.conn.execute(
            "INSERT INTO workshop_manifest (
                workshop_id, package_id, name, author, game_versions_json, dependencies_json
            ) VALUES (?1,?2,?3,?4,?5,?6)
            ON CONFLICT(workshop_id) DO UPDATE SET
                package_id=excluded.package_id,
                name=excluded.name,
                author=excluded.author,
                game_versions_json=excluded.game_versions_json,
                dependencies_json=excluded.dependencies_json",
            params![
                workshop_id,
                package_id,
                name,
                author,
                game_versions_json,
                dependencies_json
            ],
        )?;
        Ok(())
    }
}
