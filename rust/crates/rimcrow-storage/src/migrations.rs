//! 主資料庫 SQLite Schema Migration（WAL + 外鍵 + FTS5）。

use crate::StorageError;
use rusqlite::Connection;

const SCHEMA_V1: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version     INTEGER PRIMARY KEY,
    applied_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS profiles (
    id                  TEXT PRIMARY KEY,
    name                TEXT NOT NULL,
    description         TEXT,
    game_version        TEXT,
    game_install_path   TEXT NOT NULL,
    user_data_path      TEXT NOT NULL,
    run_commands_json   TEXT NOT NULL DEFAULT '[]',
    prefer_steam_launch INTEGER NOT NULL DEFAULT 0,
    use_workshop_mods   INTEGER NOT NULL DEFAULT 0,
    use_self_mods       INTEGER NOT NULL DEFAULT 0,
    is_steam            INTEGER NOT NULL DEFAULT 0,
    inactive_order_json TEXT NOT NULL DEFAULT '[]',
    temp_order_json     TEXT NOT NULL DEFAULT '[]',
    last_played_time    INTEGER NOT NULL DEFAULT 0,
    created_time        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS mod_assets (
    path_hash           TEXT PRIMARY KEY,
    package_id          TEXT NOT NULL COLLATE NOCASE,
    package_id_raw      TEXT,
    workshop_id         TEXT,
    name                TEXT NOT NULL,
    authors_json        TEXT NOT NULL DEFAULT '[]',
    version             TEXT,
    description         TEXT,
    descriptions_json   TEXT NOT NULL DEFAULT '{}',
    path                TEXT NOT NULL,
    url                 TEXT,
    source              TEXT NOT NULL DEFAULT 'local',
    store               TEXT NOT NULL DEFAULT 'local',
    state               TEXT NOT NULL DEFAULT 'present',
    icon_path           TEXT,
    preview_path        TEXT,
    gallery_paths_json  TEXT NOT NULL DEFAULT '[]',
    supported_versions_json TEXT NOT NULL DEFAULT '[]',
    supported_languages_json TEXT NOT NULL DEFAULT '[]',
    file_stats_json     TEXT NOT NULL DEFAULT '{}',
    mod_type            TEXT NOT NULL DEFAULT 'XML',
    dependencies_json   TEXT NOT NULL DEFAULT '[]',
    load_after_json     TEXT NOT NULL DEFAULT '[]',
    load_before_json    TEXT NOT NULL DEFAULT '[]',
    incompatible_json   TEXT NOT NULL DEFAULT '[]',
    save_breaking       INTEGER,
    mod_update_time     INTEGER NOT NULL DEFAULT 0,
    file_create_time    INTEGER NOT NULL DEFAULT 0,
    file_modify_time    INTEGER NOT NULL DEFAULT 0,
    last_active_time    INTEGER NOT NULL DEFAULT 0,
    last_moved_time     INTEGER NOT NULL DEFAULT 0,
    last_seen_at        INTEGER NOT NULL DEFAULT 0,
    last_scanned_at     INTEGER NOT NULL DEFAULT 0,
    file_size           INTEGER NOT NULL DEFAULT 0,
    shadow_paths_json   TEXT NOT NULL DEFAULT '[]',
    disabled            INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_mod_assets_package_id ON mod_assets(package_id);
CREATE INDEX IF NOT EXISTS idx_mod_assets_state ON mod_assets(state);

CREATE VIRTUAL TABLE IF NOT EXISTS mod_assets_fts USING fts5(
    path_hash UNINDEXED,
    package_id,
    name,
    authors_json,
    description,
    content='mod_assets',
    content_rowid='rowid'
);

CREATE TRIGGER IF NOT EXISTS trg_mod_assets_ai AFTER INSERT ON mod_assets BEGIN
    INSERT INTO mod_assets_fts(rowid, path_hash, package_id, name, authors_json, description)
    VALUES (new.rowid, new.path_hash, new.package_id, new.name, new.authors_json, COALESCE(new.description, ''));
END;

CREATE TRIGGER IF NOT EXISTS trg_mod_assets_ad AFTER DELETE ON mod_assets BEGIN
    INSERT INTO mod_assets_fts(mod_assets_fts, rowid, path_hash, package_id, name, authors_json, description)
    VALUES ('delete', old.rowid, old.path_hash, old.package_id, old.name, old.authors_json, COALESCE(old.description, ''));
END;

CREATE TRIGGER IF NOT EXISTS trg_mod_assets_au AFTER UPDATE ON mod_assets BEGIN
    INSERT INTO mod_assets_fts(mod_assets_fts, rowid, path_hash, package_id, name, authors_json, description)
    VALUES ('delete', old.rowid, old.path_hash, old.package_id, old.name, old.authors_json, COALESCE(old.description, ''));
    INSERT INTO mod_assets_fts(rowid, path_hash, package_id, name, authors_json, description)
    VALUES (new.rowid, new.path_hash, new.package_id, new.name, new.authors_json, COALESCE(new.description, ''));
END;

CREATE TABLE IF NOT EXISTS mod_interlocks (
    id          TEXT PRIMARY KEY,
    chain_json  TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS mod_user_meta (
    mod_id              TEXT PRIMARY KEY COLLATE NOCASE,
    alias_name          TEXT,
    notes               TEXT,
    tags_json           TEXT NOT NULL DEFAULT '[]',
    sign_color          TEXT,
    user_mod_type       TEXT,
    interlock_id        TEXT REFERENCES mod_interlocks(id) ON DELETE SET NULL,
    ignored_issues_json TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS mod_groups (
    group_id    TEXT PRIMARY KEY,
    name        TEXT NOT NULL DEFAULT 'New Group',
    color       TEXT NOT NULL DEFAULT '#ffffff',
    sort_index  INTEGER NOT NULL DEFAULT 0,
    is_expanded INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS group_members (
    group_id    TEXT NOT NULL REFERENCES mod_groups(group_id) ON DELETE CASCADE,
    mod_id      TEXT NOT NULL COLLATE NOCASE,
    sort_index  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (group_id, mod_id)
);

CREATE TABLE IF NOT EXISTS remote_sources (
    repo_url          TEXT PRIMARY KEY,
    provider          TEXT NOT NULL DEFAULT 'github',
    host              TEXT NOT NULL DEFAULT 'github.com',
    owner             TEXT NOT NULL,
    repo_name         TEXT NOT NULL,
    install_type      TEXT NOT NULL DEFAULT 'source',
    target_branch     TEXT NOT NULL DEFAULT '',
    installed_version TEXT,
    local_folder      TEXT,
    install_options_json TEXT NOT NULL DEFAULT '{}',
    installed_info_json  TEXT NOT NULL DEFAULT '{}',
    online_info_json     TEXT NOT NULL DEFAULT '{}',
    last_sync_time    INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS remote_timeline (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    repo_url  TEXT NOT NULL,
    time      INTEGER NOT NULL,
    action    TEXT NOT NULL,
    message   TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_remote_timeline_repo ON remote_timeline(repo_url);

CREATE TABLE IF NOT EXISTS subscribed_collections (
    id             TEXT PRIMARY KEY,
    title          TEXT,
    description    TEXT,
    preview_url    TEXT,
    total          INTEGER NOT NULL DEFAULT 0,
    time_updated   INTEGER NOT NULL DEFAULT 0,
    created_time   INTEGER NOT NULL DEFAULT 0,
    last_sync_time INTEGER NOT NULL DEFAULT 0,
    children_json  TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE IF NOT EXISTS system_info (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
"#;

/// 套用 SQLite PRAGMA 與冪等 Schema Migration。
pub fn apply_main_migrations(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;",
    )?;
    conn.execute_batch(SCHEMA_V1)?;
    let has_v1: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 1)",
            [],
            |row| row.get(0),
        )
        .unwrap_or(false);
    if !has_v1 {
        conn.execute(
            "INSERT INTO schema_migrations(version, applied_at) VALUES (1, strftime('%s', 'now'))",
            [],
        )?;
    }
    Ok(())
}
