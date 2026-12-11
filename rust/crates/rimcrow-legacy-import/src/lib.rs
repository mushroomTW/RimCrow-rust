//! 舊版 RimCrow (`peewee` SQLite + `config.json`) 單向唯讀匯入器。

use rimcrow_core::{
    GameProfile, ModAsset, ModAssetState, ModGroup, ModInterlock, ModRelationEntry, ModUserMeta,
    RemoteSource, RemoteTimelineEntry, SubscribedCollection,
};
use rimcrow_storage::db::{
    append_remote_timeline_on_conn, set_system_info_on_conn, upsert_collection_on_conn,
    upsert_group_on_conn, upsert_interlock_on_conn, upsert_mod_asset_on_conn,
    upsert_profile_on_conn, upsert_remote_source_on_conn, upsert_user_meta_on_conn,
};
use rimcrow_storage::{AppSettings, MainDatabase, StorageError, WorkshopCacheDb};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum LegacyImportError {
    #[error("儲存層錯誤: {0}")]
    Storage(#[from] StorageError),

    #[error("舊版 SQLite 讀取錯誤: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("檔案 I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 解析錯誤: {0}")]
    Json(#[from] serde_json::Error),
}

/// 單向匯入結果摘要報告。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ImportReport {
    pub profiles_imported: usize,
    pub mod_assets_imported: usize,
    pub interlocks_imported: usize,
    pub user_meta_imported: usize,
    pub groups_imported: usize,
    pub remote_sources_imported: usize,
    pub remote_timeline_imported: usize,
    pub collections_imported: usize,
    pub system_info_imported: usize,
    pub workshop_manifest_imported: usize,
    pub settings_imported: bool,
    pub warnings: Vec<String>,
}

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |r| r.get::<_, i32>(0),
    )
    .unwrap_or(0)
        != 0
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
        [table, column],
        |r| r.get::<_, i32>(0),
    )
    .unwrap_or(0)
        != 0
}

fn parse_json_or_default<T: serde::de::DeserializeOwned + Default>(raw: Option<String>) -> T {
    raw.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// 以唯讀模式從舊版 `peewee` 主資料庫匯入資料至 `MainDatabase`。
pub fn import_legacy_main_db(
    legacy_db_path: &Path,
    target: &mut MainDatabase,
    report: &mut ImportReport,
) -> Result<(), LegacyImportError> {
    let legacy = Connection::open_with_flags(
        legacy_db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;

    let tx = target.conn_mut().transaction()?;

    // 1. GameProfile (`gameprofile`)
    if table_exists(&legacy, "gameprofile") {
        let mut stmt = legacy.prepare(
            "SELECT id, name, description, game_version, game_install_path, user_data_path,
                    run_commands, prefer_steam_launch, use_workshop_mods, use_self_mods,
                    is_steam, inactive_mods_order, temp_mods_order, last_played_time, created_time
             FROM gameprofile",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(GameProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                game_version: row.get(3)?,
                game_install_path: row.get(4)?,
                user_data_path: row.get(5)?,
                run_commands: parse_json_or_default(row.get(6)?),
                prefer_steam_launch: row.get::<_, i32>(7).unwrap_or(0) != 0,
                use_workshop_mods: row.get::<_, i32>(8).unwrap_or(0) != 0,
                use_self_mods: row.get::<_, i32>(9).unwrap_or(0) != 0,
                is_steam: row.get::<_, i32>(10).unwrap_or(0) != 0,
                inactive_mods_order: parse_json_or_default(row.get(11)?),
                temp_mods_order: parse_json_or_default(row.get(12)?),
                last_played_time: row.get(13).unwrap_or(0),
                created_time: row.get(14).unwrap_or(0),
            })
        })?;
        for r in rows {
            let p = r?;
            upsert_profile_on_conn(&tx, &p)?;
            report.profiles_imported += 1;
        }
    }

    // 2. ModAsset (`modasset`)
    if table_exists(&legacy, "modasset") {
        let mut stmt = legacy.prepare(
            "SELECT path_hash, package_id, package_id_raw, workshop_id, name, author,
                    version, description, descriptions_by_version, path, url, source, store, state,
                    icon_path, preview_path, gallery_paths, supported_versions,
                    supported_languages, file_stats, mod_type, dependencies_mods,
                    load_after_mods, load_before_mods, incompatible_mods, save_breaking,
                    mod_update_time, file_create_time, file_modify_time, last_active_time,
                    last_moved_time, last_seen_at, last_scanned_at, file_size, shadow_paths,
                    disabled
             FROM modasset",
        )?;
        let rows = stmt.query_map([], |row| {
            let state_s: String = row.get(13).unwrap_or_else(|_| "present".into());
            let save_b: Option<i32> = row.get(25).unwrap_or(None);
            Ok(ModAsset {
                path_hash: row.get(0)?,
                package_id: row.get(1)?,
                package_id_raw: row.get(2)?,
                workshop_id: row.get(3)?,
                name: row.get(4)?,
                authors: parse_json_or_default(row.get(5)?),
                version: row.get(6)?,
                description: row.get(7)?,
                descriptions_by_version: parse_json_or_default::<BTreeMap<String, String>>(
                    row.get(8)?,
                ),
                path: row.get(9)?,
                url: row.get(10)?,
                source: row.get(11).unwrap_or_else(|_| "local".into()),
                store: row.get(12).unwrap_or_else(|_| "local".into()),
                state: ModAssetState::from_str_lossy(&state_s),
                icon_path: row.get(14)?,
                preview_path: row.get(15)?,
                gallery_paths: parse_json_or_default(row.get(16)?),
                supported_versions: parse_json_or_default(row.get(17)?),
                supported_languages: parse_json_or_default(row.get(18)?),
                file_stats: parse_json_or_default(row.get(19)?),
                mod_type: row.get(20).unwrap_or_else(|_| "XML".into()),
                dependencies_mods: parse_json_or_default::<Vec<ModRelationEntry>>(row.get(21)?),
                load_after_mods: parse_json_or_default::<Vec<ModRelationEntry>>(row.get(22)?),
                load_before_mods: parse_json_or_default::<Vec<ModRelationEntry>>(row.get(23)?),
                incompatible_mods: parse_json_or_default::<Vec<ModRelationEntry>>(row.get(24)?),
                save_breaking: save_b.map(|v| v != 0),
                mod_update_time: row.get(26).unwrap_or(0),
                file_create_time: row.get(27).unwrap_or(0),
                file_modify_time: row.get(28).unwrap_or(0),
                last_active_time: row.get(29).unwrap_or(0),
                last_moved_time: row.get(30).unwrap_or(0),
                last_seen_at: row.get(31).unwrap_or(0),
                last_scanned_at: row.get(32).unwrap_or(0),
                file_size: row.get(33).unwrap_or(0),
                shadow_paths: parse_json_or_default(row.get(34)?),
                disabled: row.get::<_, i32>(35).unwrap_or(0) != 0,
            })
        })?;
        for r in rows {
            let m = r?;
            upsert_mod_asset_on_conn(&tx, &m)?;
            report.mod_assets_imported += 1;
        }
    }

    // 3. ModInterlock (`modinterlock`)
    if table_exists(&legacy, "modinterlock") {
        let mut stmt = legacy.prepare("SELECT id, chain FROM modinterlock")?;
        let rows = stmt.query_map([], |row| {
            Ok(ModInterlock {
                id: row.get(0)?,
                chain: parse_json_or_default(row.get(1)?),
            })
        })?;
        for r in rows {
            let item = r?;
            upsert_interlock_on_conn(&tx, &item)?;
            report.interlocks_imported += 1;
        }
    }

    // 4. UserModData (`usermoddata`)
    if table_exists(&legacy, "usermoddata") {
        let mut stmt = legacy.prepare(
            "SELECT mod_id, alias_name, notes, tags, sign_color, user_mod_type, interlock_id, ignored_issues
             FROM usermoddata",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ModUserMeta {
                mod_id: row.get(0)?,
                alias_name: row.get(1)?,
                notes: row.get(2)?,
                tags: parse_json_or_default(row.get(3)?),
                sign_color: row.get(4)?,
                user_mod_type: row.get(5)?,
                interlock_id: row.get(6)?,
                ignored_issues: parse_json_or_default(row.get(7)?),
            })
        })?;
        for r in rows {
            let meta = r?;
            upsert_user_meta_on_conn(&tx, &meta)?;
            report.user_meta_imported += 1;
        }
    }

    // 5. GroupData + GroupMod (`groupdata`, `groupmod`)
    if table_exists(&legacy, "groupdata") {
        let mut members_by_group: HashMap<String, Vec<(i32, String)>> = HashMap::new();
        if table_exists(&legacy, "groupmod") {
            // peewee ForeignKeyField 欄位為 `group_id` / `mod_id`；保留舊版 `*_id_id` 相容。
            let (gcol, mcol) = if column_exists(&legacy, "groupmod", "group_id_id") {
                ("group_id_id", "mod_id_id")
            } else {
                ("group_id", "mod_id")
            };
            let mut mstmt = legacy.prepare(&format!(
                "SELECT {gcol}, {mcol}, sort_index FROM groupmod ORDER BY sort_index ASC"
            ))?;
            let mrows = mstmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i32>(2).unwrap_or(0),
                ))
            })?;
            for mr in mrows {
                let (gid, mid, idx) = mr?;
                members_by_group.entry(gid).or_default().push((idx, mid));
            }
        }

        let mut gstmt = legacy
            .prepare("SELECT group_id, name, color, sort_index, is_expanded FROM groupdata")?;
        let grows = gstmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i32>(3).unwrap_or(0),
                row.get::<_, i32>(4).unwrap_or(1) != 0,
            ))
        })?;
        for gr in grows {
            let (gid, name, color, sort_index, is_expanded) = gr?;
            let mut members = members_by_group.remove(&gid).unwrap_or_default();
            members.sort_by_key(|(idx, _)| *idx);
            let group = ModGroup {
                group_id: gid.clone(),
                name,
                color,
                sort_index,
                is_expanded,
                mod_ids: members.into_iter().map(|(_, m)| m).collect(),
            };
            upsert_group_on_conn(&tx, &group)?;
            report.groups_imported += 1;
        }
    }

    // 6. GithubModRecord (`githubmodrecord`) & GithubTimeline (`githubtimeline`)
    if table_exists(&legacy, "githubmodrecord") {
        let mut stmt = legacy.prepare(
            "SELECT repo_url, provider, host, owner, repo_name, install_type, target_branch,
                    installed_version, local_folder, install_options, installed_info,
                    online_info_cache, last_sync_time
             FROM githubmodrecord",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(RemoteSource {
                repo_url: row.get(0)?,
                provider: row.get(1).unwrap_or_else(|_| "github".into()),
                host: row.get(2).unwrap_or_else(|_| "github.com".into()),
                owner: row.get(3)?,
                repo_name: row.get(4)?,
                install_type: row.get(5).unwrap_or_else(|_| "source".into()),
                target_branch: row.get(6).unwrap_or_default(),
                installed_version: row.get(7)?,
                local_folder: row.get(8)?,
                install_options: parse_json_or_default(row.get(9)?),
                installed_info: parse_json_or_default(row.get(10)?),
                online_info_cache: parse_json_or_default(row.get(11)?),
                last_sync_time: row.get(12).unwrap_or(0),
            })
        })?;
        for r in rows {
            let s = r?;
            upsert_remote_source_on_conn(&tx, &s)?;
            report.remote_sources_imported += 1;
        }
    }

    if table_exists(&legacy, "githubtimeline") {
        let mut stmt =
            legacy.prepare("SELECT repo_url, time, action, message FROM githubtimeline")?;
        let rows = stmt.query_map([], |row| {
            Ok(RemoteTimelineEntry {
                repo_url: row.get(0)?,
                time: row.get(1).unwrap_or(0),
                action: row.get(2)?,
                message: row.get(3)?,
            })
        })?;
        for r in rows {
            let e = r?;
            append_remote_timeline_on_conn(&tx, &e)?;
            report.remote_timeline_imported += 1;
        }
    }

    // 7. SubscribedCollection (`subscribedcollection`) & SystemInfo (`systeminfo`)
    if table_exists(&legacy, "subscribedcollection") {
        let mut stmt = legacy.prepare(
            "SELECT id, title, description, preview_url, total, time_updated,
                    created_time, last_sync_time, children
             FROM subscribedcollection",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SubscribedCollection {
                id: row.get(0)?,
                title: row.get(1)?,
                description: row.get(2)?,
                preview_url: row.get(3)?,
                total: row.get(4).unwrap_or(0),
                time_updated: row.get(5).unwrap_or(0),
                created_time: row.get(6).unwrap_or(0),
                last_sync_time: row.get(7).unwrap_or(0),
                children: parse_json_or_default(row.get(8)?),
            })
        })?;
        for r in rows {
            let c = r?;
            upsert_collection_on_conn(&tx, &c)?;
            report.collections_imported += 1;
        }
    }

    if table_exists(&legacy, "systeminfo") {
        let mut stmt = legacy.prepare("SELECT key, value FROM systeminfo")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for r in rows {
            let (k, v) = r?;
            set_system_info_on_conn(&tx, &k, &v)?;
            report.system_info_imported += 1;
        }
    }

    tx.commit()?;
    Ok(())
}

/// 以唯讀模式從舊版 `workshop_cache.db` 匯入快照至 `WorkshopCacheDb`。
pub fn import_legacy_workshop_cache(
    legacy_ext_db_path: &Path,
    target: &WorkshopCacheDb,
    report: &mut ImportReport,
) -> Result<(), LegacyImportError> {
    if !legacy_ext_db_path.exists() {
        return Ok(());
    }
    let legacy = Connection::open_with_flags(
        legacy_ext_db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if table_exists(&legacy, "workshopmanifest") {
        let mut stmt = legacy.prepare(
            "SELECT workshop_id, package_id, name, author, game_versions, dependencies_mods
             FROM workshopmanifest",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?
                    .unwrap_or_else(|| "[]".into()),
                row.get::<_, Option<String>>(5)?
                    .unwrap_or_else(|| "{}".into()),
            ))
        })?;
        for r in rows {
            let (wid, pid, name, author, vers, deps) = r?;
            target.upsert_manifest(
                &wid,
                pid.as_deref(),
                name.as_deref(),
                author.as_deref(),
                &vers,
                &deps,
            )?;
            report.workshop_manifest_imported += 1;
        }
    }
    Ok(())
}

/// 從舊版 `config.json` / `settings.json` 唯讀匯入至 `AppSettings`（敏感金鑰略過並記警告）。
pub fn import_legacy_settings_json(
    legacy_json_path: &Path,
    report: &mut ImportReport,
) -> Result<AppSettings, LegacyImportError> {
    let mut settings = AppSettings::default();
    if !legacy_json_path.exists() {
        return Ok(settings);
    }
    let raw = fs::read_to_string(legacy_json_path)?;
    let val: Value = serde_json::from_str(&raw)?;
    if let Some(obj) = val.as_object() {
        if let Some(lang) = obj.get("language").and_then(Value::as_str) {
            settings.general.language = lang.to_string();
        }
        if let Some(pid) = obj.get("current_profile_id").and_then(Value::as_str) {
            settings.general.active_profile_id = Some(pid.to_string());
        }
        if let Some(steam) = obj.get("steam_path").and_then(Value::as_str) {
            settings.general.steam_root = steam.to_string();
        }
        if let Some(cmd) = obj.get("steamcmd_path").and_then(Value::as_str) {
            settings.general.steamcmd_dir = cmd.to_string();
        }
        if let Some(mods_dir) = obj.get("self_mods_path").and_then(Value::as_str) {
            settings.general.library_mods_dir = mods_dir.to_string();
        }
        if let Some(net) = obj.get("network").and_then(Value::as_object) {
            if let Some(mode) = net.get("proxy_mode").and_then(Value::as_str) {
                settings.network.proxy_mode = mode.to_string();
            }
            if let Some(url) = net.get("proxy_url").and_then(Value::as_str) {
                settings.network.proxy_url = url.to_string();
            }
            if let Some(ai_p) = net.get("use_proxy_on_ai").and_then(Value::as_bool) {
                settings.network.use_proxy_on_ai = ai_p;
            }
        }
        if let Some(ai) = obj.get("ai").and_then(Value::as_object) {
            if let Some(prov) = ai.get("provider").and_then(Value::as_str) {
                settings.ai.provider = prov.to_string();
            }
            if let Some(url) = ai.get("base_url").and_then(Value::as_str) {
                settings.ai.base_url = url.to_string();
            }
            if let Some(model) = ai.get("model").and_then(Value::as_str) {
                settings.ai.model = model.to_string();
            }
            if ai
                .get("api_key")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
            {
                report
                    .warnings
                    .push("舊版設定包含明文 api_key，請於新介面重新存入系統 Keyring".to_string());
            }
        }
        report.settings_imported = true;
    }
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn lossless_readonly_legacy_import() {
        let dir = tempdir().unwrap();
        let legacy_db_path = dir.path().join("legacy_rimcrow.db");
        let legacy_json_path = dir.path().join("config.json");

        // 建立模擬舊版 peewee 資料表與中文 UTF-8 資料
        {
            let conn = Connection::open(&legacy_db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE gameprofile (
                    id TEXT PRIMARY KEY, name TEXT, description TEXT, game_version TEXT,
                    game_install_path TEXT, user_data_path TEXT, run_commands TEXT,
                    prefer_steam_launch INTEGER, use_workshop_mods INTEGER, use_self_mods INTEGER,
                    is_steam INTEGER, inactive_mods_order TEXT, temp_mods_order TEXT,
                    last_played_time INTEGER, created_time INTEGER
                );
                INSERT INTO gameprofile VALUES (
                    'p1', '繁中測試環境', '測試描述', '1.5.4104', 'C:/Games/RimWorld',
                    'C:/Users/Test/RimWorld', '[\"-popupwindow\"]', 1, 1, 0, 1, '[]', '[]', 100, 50
                );
                CREATE TABLE modasset (
                    path_hash TEXT PRIMARY KEY, package_id TEXT, package_id_raw TEXT, workshop_id TEXT,
                    name TEXT, author TEXT, version TEXT, description TEXT, descriptions_by_version TEXT,
                    path TEXT, url TEXT, source TEXT, store TEXT, state TEXT, icon_path TEXT,
                    preview_path TEXT, gallery_paths TEXT, supported_versions TEXT, supported_languages TEXT,
                    file_stats TEXT, mod_type TEXT, dependencies_mods TEXT, load_after_mods TEXT,
                    load_before_mods TEXT, incompatible_mods TEXT, save_breaking INTEGER,
                    mod_update_time INTEGER, file_create_time INTEGER, file_modify_time INTEGER,
                    last_active_time INTEGER, last_moved_time INTEGER, last_seen_at INTEGER,
                    last_scanned_at INTEGER, file_size INTEGER, shadow_paths TEXT, disabled INTEGER
                );
                INSERT INTO modasset VALUES (
                    'h1', 'author.chinesemod', 'Author.ChineseMod', '12345', '中文模組',
                    '[\"作者甲\"]', '1.0', '這是繁體中文說明', '{}', 'C:/Mods/ChineseMod',
                    NULL, 'local', 'local', 'present', NULL, NULL, '[]', '[\"1.5\"]', '[\"zh-TW\"]',
                    '{}', 'XML', '[]', '[]', '[]', '[]', NULL, 0, 0, 0, 0, 0, 0, 0, 2048, '[]', 0
                );
                CREATE TABLE modinterlock (id TEXT PRIMARY KEY, chain TEXT);
                INSERT INTO modinterlock VALUES ('il1', '[\"brrainz.harmony\", \"author.chinesemod\"]');
                CREATE TABLE usermoddata (
                    mod_id TEXT PRIMARY KEY, alias_name TEXT, notes TEXT, tags TEXT,
                    sign_color TEXT, user_mod_type TEXT, interlock_id TEXT, ignored_issues TEXT
                );
                INSERT INTO usermoddata VALUES ('author.chinesemod', '我的最愛模組', '備註', '[\"核心\"]', '#ff0000', NULL, 'il1', '[]');
                CREATE TABLE groupdata (group_id TEXT PRIMARY KEY, name TEXT, color TEXT, sort_index INTEGER, is_expanded INTEGER);
                INSERT INTO groupdata VALUES ('g1', '基礎庫', '#00ff00', 0, 1);
                CREATE TABLE groupmod (group_id_id TEXT, mod_id_id TEXT, sort_index INTEGER);
                INSERT INTO groupmod VALUES ('g1', 'author.chinesemod', 0);",
            )
            .unwrap();
        }
        fs::write(
            &legacy_json_path,
            r#"{"language":"zh-TW","current_profile_id":"p1","ai":{"provider":"openai_compatible","model":"gpt-5"}}"#,
        )
        .unwrap();

        let before_bytes = fs::read(&legacy_db_path).unwrap();

        let mut main_db = MainDatabase::open_in_memory().unwrap();
        let mut report = ImportReport::default();
        import_legacy_main_db(&legacy_db_path, &mut main_db, &mut report).unwrap();
        let settings = import_legacy_settings_json(&legacy_json_path, &mut report).unwrap();

        assert_eq!(report.profiles_imported, 1);
        assert_eq!(report.mod_assets_imported, 1);
        assert_eq!(report.interlocks_imported, 1);
        assert_eq!(report.user_meta_imported, 1);
        assert_eq!(report.groups_imported, 1);
        assert!(report.settings_imported);
        assert_eq!(settings.general.language, "zh-TW");
        assert_eq!(
            main_db.search_mod_assets_fts("中文模組", 5).unwrap(),
            vec!["h1"]
        );

        // 確認原版舊檔位元組完全未被修改
        let after_bytes = fs::read(&legacy_db_path).unwrap();
        assert_eq!(before_bytes, after_bytes);
    }

    #[test]
    fn groupmod_with_current_peewee_columns() {
        let dir = tempdir().unwrap();
        let legacy_db_path = dir.path().join("mod_manager.db");
        Connection::open(&legacy_db_path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE groupdata (group_id TEXT PRIMARY KEY, name TEXT, color TEXT, sort_index INTEGER, is_expanded INTEGER);
                INSERT INTO groupdata VALUES ('g1', '基礎庫', '#00ff00', 0, 1);
                CREATE TABLE groupmod (id INTEGER PRIMARY KEY, group_id TEXT, mod_id TEXT, sort_index INTEGER);
                INSERT INTO groupmod (group_id, mod_id, sort_index) VALUES ('g1', 'b.mod', 1), ('g1', 'a.mod', 0);",
            )
            .unwrap();

        let mut main_db = MainDatabase::open_in_memory().unwrap();
        let mut report = ImportReport::default();
        import_legacy_main_db(&legacy_db_path, &mut main_db, &mut report).unwrap();

        let groups = main_db.list_groups().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].mod_ids, vec!["a.mod", "b.mod"]);
    }
}
