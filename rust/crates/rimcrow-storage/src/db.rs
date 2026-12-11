//! 主資料庫連線與 DAO 操作封裝。

use crate::StorageError;
use crate::migrations::apply_main_migrations;
use rimcrow_core::{
    GameProfile, ModAsset, ModAssetState, ModGroup, ModInterlock, ModUserMeta, RemoteSource,
    RemoteTimelineEntry, SubscribedCollection,
};
use rusqlite::{Connection, OptionalExtension, params};
use std::fs;
use std::path::Path;

/// 主資料庫（`rimcrow_v2.db`）。
pub struct MainDatabase {
    conn: Connection,
}

impl MainDatabase {
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        apply_main_migrations(&conn)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        apply_main_migrations(&conn)?;
        Ok(Self { conn })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn upsert_profile(&self, p: &GameProfile) -> Result<(), StorageError> {
        upsert_profile_on_conn(&self.conn, p)
    }

    pub fn list_profiles(&self) -> Result<Vec<GameProfile>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, description, game_version, game_install_path, user_data_path,
                    run_commands_json, prefer_steam_launch, use_workshop_mods, use_self_mods,
                    is_steam, inactive_order_json, temp_order_json, last_played_time, created_time
             FROM profiles ORDER BY created_time ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let run_json: String = row.get(6)?;
            let inactive_json: String = row.get(11)?;
            let temp_json: String = row.get(12)?;
            Ok(GameProfile {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                game_version: row.get(3)?,
                game_install_path: row.get(4)?,
                user_data_path: row.get(5)?,
                run_commands: serde_json::from_str(&run_json).unwrap_or_default(),
                prefer_steam_launch: row.get::<_, i32>(7)? != 0,
                use_workshop_mods: row.get::<_, i32>(8)? != 0,
                use_self_mods: row.get::<_, i32>(9)? != 0,
                is_steam: row.get::<_, i32>(10)? != 0,
                inactive_mods_order: serde_json::from_str(&inactive_json).unwrap_or_default(),
                temp_mods_order: serde_json::from_str(&temp_json).unwrap_or_default(),
                last_played_time: row.get(13)?,
                created_time: row.get(14)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_mod_asset(&self, m: &ModAsset) -> Result<(), StorageError> {
        upsert_mod_asset_on_conn(&self.conn, m)
    }

    /// 使用 FTS5 搜尋 Mod 資產，回傳依相關度排序的 `path_hash` 清單。
    pub fn search_mod_assets_fts(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<String>, StorageError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT path_hash FROM mod_assets_fts WHERE mod_assets_fts MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![trimmed, limit as i64], |row| row.get(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 依 ID 刪除指定遊戲環境 Profile。
    pub fn delete_profile(&self, id: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn get_mod_asset(&self, path_hash: &str) -> Result<Option<ModAsset>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT path_hash, package_id, package_id_raw, workshop_id, name, authors_json,
                    version, description, descriptions_json, path, url, source, store, state,
                    icon_path, preview_path, gallery_paths_json, supported_versions_json,
                    supported_languages_json, file_stats_json, mod_type, dependencies_json,
                    load_after_json, load_before_json, incompatible_json, save_breaking,
                    mod_update_time, file_create_time, file_modify_time, last_active_time,
                    last_moved_time, last_seen_at, last_scanned_at, file_size, shadow_paths_json,
                    disabled
             FROM mod_assets WHERE path_hash = ?1",
        )?;
        let item = stmt
            .query_row([path_hash], |row| {
                let authors_s: String = row.get(5)?;
                let descs_s: String = row.get(8)?;
                let state_s: String = row.get(13)?;
                let gallery_s: String = row.get(16)?;
                let vers_s: String = row.get(17)?;
                let langs_s: String = row.get(18)?;
                let stats_s: String = row.get(19)?;
                let deps_s: String = row.get(21)?;
                let after_s: String = row.get(22)?;
                let before_s: String = row.get(23)?;
                let inc_s: String = row.get(24)?;
                let save_b: Option<i32> = row.get(25)?;
                let shadow_s: String = row.get(34)?;
                Ok(ModAsset {
                    path_hash: row.get(0)?,
                    package_id: row.get(1)?,
                    package_id_raw: row.get(2)?,
                    workshop_id: row.get(3)?,
                    name: row.get(4)?,
                    authors: serde_json::from_str(&authors_s).unwrap_or_default(),
                    version: row.get(6)?,
                    description: row.get(7)?,
                    descriptions_by_version: serde_json::from_str(&descs_s).unwrap_or_default(),
                    path: row.get(9)?,
                    url: row.get(10)?,
                    source: row.get(11)?,
                    store: row.get(12)?,
                    state: ModAssetState::from_str_lossy(&state_s),
                    icon_path: row.get(14)?,
                    preview_path: row.get(15)?,
                    gallery_paths: serde_json::from_str(&gallery_s).unwrap_or_default(),
                    supported_versions: serde_json::from_str(&vers_s).unwrap_or_default(),
                    supported_languages: serde_json::from_str(&langs_s).unwrap_or_default(),
                    file_stats: serde_json::from_str(&stats_s).unwrap_or_default(),
                    mod_type: row.get(20)?,
                    dependencies_mods: serde_json::from_str(&deps_s).unwrap_or_default(),
                    load_after_mods: serde_json::from_str(&after_s).unwrap_or_default(),
                    load_before_mods: serde_json::from_str(&before_s).unwrap_or_default(),
                    incompatible_mods: serde_json::from_str(&inc_s).unwrap_or_default(),
                    save_breaking: save_b.map(|v| v != 0),
                    mod_update_time: row.get(26)?,
                    file_create_time: row.get(27)?,
                    file_modify_time: row.get(28)?,
                    last_active_time: row.get(29)?,
                    last_moved_time: row.get(30)?,
                    last_seen_at: row.get(31)?,
                    last_scanned_at: row.get(32)?,
                    file_size: row.get(33)?,
                    shadow_paths: serde_json::from_str(&shadow_s).unwrap_or_default(),
                    disabled: row.get::<_, i32>(35)? != 0,
                })
            })
            .optional()?;
        Ok(item)
    }

    pub fn upsert_interlock(&self, interlock: &ModInterlock) -> Result<(), StorageError> {
        upsert_interlock_on_conn(&self.conn, interlock)
    }

    pub fn upsert_user_meta(&self, meta: &ModUserMeta) -> Result<(), StorageError> {
        upsert_user_meta_on_conn(&self.conn, meta)
    }

    /// 列出全部 Mod 使用者中繼資料（排序器取 `user_mod_type`／`interlock_id` 用）。
    pub fn list_user_meta(&self) -> Result<Vec<ModUserMeta>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT mod_id, alias_name, notes, tags_json, sign_color,
                    user_mod_type, interlock_id, ignored_issues_json
             FROM mod_user_meta",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                ModUserMeta {
                    mod_id: row.get(0)?,
                    alias_name: row.get(1)?,
                    notes: row.get(2)?,
                    tags: Vec::new(),
                    sign_color: row.get(4)?,
                    user_mod_type: row.get(5)?,
                    interlock_id: row.get(6)?,
                    ignored_issues: Vec::new(),
                },
                row.get::<_, String>(3)?,
                row.get::<_, String>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (mut meta, tags_json, ignored_json) = item?;
            meta.tags = serde_json::from_str(&tags_json)?;
            meta.ignored_issues = serde_json::from_str(&ignored_json)?;
            out.push(meta);
        }
        Ok(out)
    }

    /// 列出全部聯鎖群組。
    pub fn list_interlocks(&self) -> Result<Vec<ModInterlock>, StorageError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, chain_json FROM mod_interlocks ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (id, chain_json) = item?;
            out.push(ModInterlock {
                id,
                chain: serde_json::from_str(&chain_json)?,
            });
        }
        Ok(out)
    }

    pub fn upsert_group(&self, group: &ModGroup) -> Result<(), StorageError> {
        upsert_group_on_conn(&self.conn, group)
    }

    /// 列出所有自訂 Mod 分組及其成員 ID。
    pub fn list_groups(&self) -> Result<Vec<ModGroup>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT group_id, name, color, sort_index, is_expanded
             FROM mod_groups ORDER BY sort_index ASC, name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ModGroup {
                group_id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
                sort_index: row.get(3)?,
                is_expanded: row.get::<_, i32>(4)? != 0,
                mod_ids: Vec::new(),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            let mut grp = item?;
            let mut m_stmt = self.conn.prepare(
                "SELECT mod_id FROM group_members WHERE group_id = ?1 ORDER BY sort_index ASC",
            )?;
            let m_rows = m_stmt.query_map([&grp.group_id], |r| r.get::<_, String>(0))?;
            for m in m_rows {
                grp.mod_ids.push(m?);
            }
            out.push(grp);
        }
        Ok(out)
    }

    pub fn upsert_remote_source(&self, src: &RemoteSource) -> Result<(), StorageError> {
        upsert_remote_source_on_conn(&self.conn, src)
    }

    pub fn append_remote_timeline(&self, entry: &RemoteTimelineEntry) -> Result<(), StorageError> {
        append_remote_timeline_on_conn(&self.conn, entry)
    }

    /// 列出所有遠端來源（Git 倉庫 / zip 直連）訂閱紀錄。
    pub fn list_remote_sources(&self) -> Result<Vec<RemoteSource>, StorageError> {
        let mut stmt = self.conn.prepare(
            "SELECT repo_url, provider, host, owner, repo_name, install_type, target_branch,
                    installed_version, local_folder, install_options_json, installed_info_json,
                    online_info_json, last_sync_time
             FROM remote_sources ORDER BY repo_name COLLATE NOCASE ASC, repo_url ASC",
        )?;
        let json = |s: String| serde_json::from_str(&s).unwrap_or(serde_json::Value::Null);
        let rows = stmt.query_map([], |row| {
            Ok(RemoteSource {
                repo_url: row.get(0)?,
                provider: row.get(1)?,
                host: row.get(2)?,
                owner: row.get(3)?,
                repo_name: row.get(4)?,
                install_type: row.get(5)?,
                target_branch: row.get(6)?,
                installed_version: row.get(7)?,
                local_folder: row.get(8)?,
                install_options: json(row.get(9)?),
                installed_info: json(row.get(10)?),
                online_info_cache: json(row.get(11)?),
                last_sync_time: row.get(12)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 刪除遠端來源紀錄與其時間軸（不刪除已安裝的模組檔案）。
    pub fn delete_remote_source(&self, repo_url: &str) -> Result<(), StorageError> {
        self.conn
            .execute("DELETE FROM remote_sources WHERE repo_url = ?1", [repo_url])?;
        self.conn.execute(
            "DELETE FROM remote_timeline WHERE repo_url = ?1",
            [repo_url],
        )?;
        Ok(())
    }

    pub fn upsert_collection(&self, col: &SubscribedCollection) -> Result<(), StorageError> {
        upsert_collection_on_conn(&self.conn, col)
    }

    pub fn set_system_info(&self, key: &str, value: &str) -> Result<(), StorageError> {
        set_system_info_on_conn(&self.conn, key, value)
    }

    pub fn get_system_info(&self, key: &str) -> Result<Option<String>, StorageError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM system_info WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }
}

/// 在既有 SQLite 連線或 Transaction 上執行 Profile Upsert（單一 SQL 來源，供 `MainDatabase` 與匯入器共用）。
pub fn upsert_profile_on_conn(conn: &Connection, p: &GameProfile) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO profiles (
            id, name, description, game_version, game_install_path, user_data_path,
            run_commands_json, prefer_steam_launch, use_workshop_mods, use_self_mods,
            is_steam, inactive_order_json, temp_order_json, last_played_time, created_time
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
        ON CONFLICT(id) DO UPDATE SET
            name=excluded.name,
            description=excluded.description,
            game_version=excluded.game_version,
            game_install_path=excluded.game_install_path,
            user_data_path=excluded.user_data_path,
            run_commands_json=excluded.run_commands_json,
            prefer_steam_launch=excluded.prefer_steam_launch,
            use_workshop_mods=excluded.use_workshop_mods,
            use_self_mods=excluded.use_self_mods,
            is_steam=excluded.is_steam,
            inactive_order_json=excluded.inactive_order_json,
            temp_order_json=excluded.temp_order_json,
            last_played_time=excluded.last_played_time",
        params![
            p.id,
            p.name,
            p.description,
            p.game_version,
            p.game_install_path,
            p.user_data_path,
            serde_json::to_string(&p.run_commands)?,
            p.prefer_steam_launch as i32,
            p.use_workshop_mods as i32,
            p.use_self_mods as i32,
            p.is_steam as i32,
            serde_json::to_string(&p.inactive_mods_order)?,
            serde_json::to_string(&p.temp_mods_order)?,
            p.last_played_time,
            p.created_time,
        ],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上執行 ModAsset Upsert。
pub fn upsert_mod_asset_on_conn(conn: &Connection, m: &ModAsset) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO mod_assets (
            path_hash, package_id, package_id_raw, workshop_id, name, authors_json,
            version, description, descriptions_json, path, url, source, store, state,
            icon_path, preview_path, gallery_paths_json, supported_versions_json,
            supported_languages_json, file_stats_json, mod_type, dependencies_json,
            load_after_json, load_before_json, incompatible_json, save_breaking,
            mod_update_time, file_create_time, file_modify_time, last_active_time,
            last_moved_time, last_seen_at, last_scanned_at, file_size, shadow_paths_json,
            disabled
        ) VALUES (
            ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,
            ?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32,?33,?34,?35,?36
        )
        ON CONFLICT(path_hash) DO UPDATE SET
            package_id=excluded.package_id,
            package_id_raw=excluded.package_id_raw,
            workshop_id=excluded.workshop_id,
            name=excluded.name,
            authors_json=excluded.authors_json,
            version=excluded.version,
            description=excluded.description,
            descriptions_json=excluded.descriptions_json,
            path=excluded.path,
            url=excluded.url,
            source=excluded.source,
            store=excluded.store,
            state=excluded.state,
            icon_path=excluded.icon_path,
            preview_path=excluded.preview_path,
            gallery_paths_json=excluded.gallery_paths_json,
            supported_versions_json=excluded.supported_versions_json,
            supported_languages_json=excluded.supported_languages_json,
            file_stats_json=excluded.file_stats_json,
            mod_type=excluded.mod_type,
            dependencies_json=excluded.dependencies_json,
            load_after_json=excluded.load_after_json,
            load_before_json=excluded.load_before_json,
            incompatible_json=excluded.incompatible_json,
            save_breaking=excluded.save_breaking,
            mod_update_time=excluded.mod_update_time,
            file_create_time=excluded.file_create_time,
            file_modify_time=excluded.file_modify_time,
            last_active_time=excluded.last_active_time,
            last_moved_time=excluded.last_moved_time,
            last_seen_at=excluded.last_seen_at,
            last_scanned_at=excluded.last_scanned_at,
            file_size=excluded.file_size,
            shadow_paths_json=excluded.shadow_paths_json,
            disabled=excluded.disabled",
        params![
            m.path_hash,
            m.package_id,
            m.package_id_raw,
            m.workshop_id,
            m.name,
            serde_json::to_string(&m.authors)?,
            m.version,
            m.description,
            serde_json::to_string(&m.descriptions_by_version)?,
            m.path,
            m.url,
            m.source,
            m.store,
            m.state.as_str(),
            m.icon_path,
            m.preview_path,
            serde_json::to_string(&m.gallery_paths)?,
            serde_json::to_string(&m.supported_versions)?,
            serde_json::to_string(&m.supported_languages)?,
            serde_json::to_string(&m.file_stats)?,
            m.mod_type,
            serde_json::to_string(&m.dependencies_mods)?,
            serde_json::to_string(&m.load_after_mods)?,
            serde_json::to_string(&m.load_before_mods)?,
            serde_json::to_string(&m.incompatible_mods)?,
            m.save_breaking.map(|b| b as i32),
            m.mod_update_time,
            m.file_create_time,
            m.file_modify_time,
            m.last_active_time,
            m.last_moved_time,
            m.last_seen_at,
            m.last_scanned_at,
            m.file_size,
            serde_json::to_string(&m.shadow_paths)?,
            m.disabled as i32,
        ],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上執行 ModInterlock Upsert。
pub fn upsert_interlock_on_conn(
    conn: &Connection,
    interlock: &ModInterlock,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO mod_interlocks (id, chain_json) VALUES (?1, ?2)
         ON CONFLICT(id) DO UPDATE SET chain_json=excluded.chain_json",
        params![interlock.id, serde_json::to_string(&interlock.chain)?],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上執行 ModUserMeta Upsert。
pub fn upsert_user_meta_on_conn(conn: &Connection, meta: &ModUserMeta) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO mod_user_meta (
            mod_id, alias_name, notes, tags_json, sign_color,
            user_mod_type, interlock_id, ignored_issues_json
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
        ON CONFLICT(mod_id) DO UPDATE SET
            alias_name=excluded.alias_name,
            notes=excluded.notes,
            tags_json=excluded.tags_json,
            sign_color=excluded.sign_color,
            user_mod_type=excluded.user_mod_type,
            interlock_id=excluded.interlock_id,
            ignored_issues_json=excluded.ignored_issues_json",
        params![
            meta.mod_id,
            meta.alias_name,
            meta.notes,
            serde_json::to_string(&meta.tags)?,
            meta.sign_color,
            meta.user_mod_type,
            meta.interlock_id,
            serde_json::to_string(&meta.ignored_issues)?,
        ],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上執行 ModGroup 與成員清單 Upsert。
pub fn upsert_group_on_conn(conn: &Connection, group: &ModGroup) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO mod_groups (group_id, name, color, sort_index, is_expanded)
         VALUES (?1,?2,?3,?4,?5)
         ON CONFLICT(group_id) DO UPDATE SET
            name=excluded.name,
            color=excluded.color,
            sort_index=excluded.sort_index,
            is_expanded=excluded.is_expanded",
        params![
            group.group_id,
            group.name,
            group.color,
            group.sort_index,
            group.is_expanded as i32,
        ],
    )?;
    conn.execute(
        "DELETE FROM group_members WHERE group_id = ?1",
        [&group.group_id],
    )?;
    for (idx, mod_id) in group.mod_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO group_members (group_id, mod_id, sort_index) VALUES (?1,?2,?3)",
            params![group.group_id, mod_id, idx as i32],
        )?;
    }
    Ok(())
}

/// 在既有連線或 Transaction 上執行 RemoteSource Upsert。
pub fn upsert_remote_source_on_conn(
    conn: &Connection,
    src: &RemoteSource,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO remote_sources (
            repo_url, provider, host, owner, repo_name, install_type, target_branch,
            installed_version, local_folder, install_options_json, installed_info_json,
            online_info_json, last_sync_time
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
        ON CONFLICT(repo_url) DO UPDATE SET
            provider=excluded.provider,
            host=excluded.host,
            owner=excluded.owner,
            repo_name=excluded.repo_name,
            install_type=excluded.install_type,
            target_branch=excluded.target_branch,
            installed_version=excluded.installed_version,
            local_folder=excluded.local_folder,
            install_options_json=excluded.install_options_json,
            installed_info_json=excluded.installed_info_json,
            online_info_json=excluded.online_info_json,
            last_sync_time=excluded.last_sync_time",
        params![
            src.repo_url,
            src.provider,
            src.host,
            src.owner,
            src.repo_name,
            src.install_type,
            src.target_branch,
            src.installed_version,
            src.local_folder,
            serde_json::to_string(&src.install_options)?,
            serde_json::to_string(&src.installed_info)?,
            serde_json::to_string(&src.online_info_cache)?,
            src.last_sync_time,
        ],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上寫入遠端同步時間軸。
pub fn append_remote_timeline_on_conn(
    conn: &Connection,
    entry: &RemoteTimelineEntry,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO remote_timeline (repo_url, time, action, message) VALUES (?1,?2,?3,?4)",
        params![entry.repo_url, entry.time, entry.action, entry.message],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上執行 SubscribedCollection Upsert。
pub fn upsert_collection_on_conn(
    conn: &Connection,
    col: &SubscribedCollection,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO subscribed_collections (
            id, title, description, preview_url, total, time_updated,
            created_time, last_sync_time, children_json
        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
        ON CONFLICT(id) DO UPDATE SET
            title=excluded.title,
            description=excluded.description,
            preview_url=excluded.preview_url,
            total=excluded.total,
            time_updated=excluded.time_updated,
            last_sync_time=excluded.last_sync_time,
            children_json=excluded.children_json",
        params![
            col.id,
            col.title,
            col.description,
            col.preview_url,
            col.total,
            col.time_updated,
            col.created_time,
            col.last_sync_time,
            serde_json::to_string(&col.children)?,
        ],
    )?;
    Ok(())
}

/// 在既有連線或 Transaction 上更新 `system_info` 鍵值。
pub fn set_system_info_on_conn(
    conn: &Connection,
    key: &str,
    value: &str,
) -> Result<(), StorageError> {
    conn.execute(
        "INSERT INTO system_info (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migrations::apply_main_migrations;
    use serde_json::json;

    #[test]
    fn migrations_idempotent_and_fts_search() {
        let db = MainDatabase::open_in_memory().unwrap();
        // 再次執行 migration 應保持冪等
        apply_main_migrations(db.conn()).unwrap();

        let asset = ModAsset {
            path_hash: "hash-harmony".into(),
            package_id: "brrainz.harmony".into(),
            package_id_raw: Some("Brrainz.Harmony".into()),
            workshop_id: Some("2009463077".into()),
            name: "Harmony".into(),
            authors: vec!["Andreas Pardeike".into()],
            version: Some("2.3.3".into()),
            description: Some("Core patching library for RimWorld".into()),
            descriptions_by_version: Default::default(),
            path: "C:\\Mods\\Harmony".into(),
            url: None,
            source: "workshop".into(),
            store: "workshop".into(),
            state: ModAssetState::Present,
            icon_path: None,
            preview_path: None,
            gallery_paths: vec![],
            supported_versions: vec!["1.5".into(), "1.6".into()],
            supported_languages: vec![],
            file_stats: json!({}),
            mod_type: "CSharp".into(),
            dependencies_mods: vec![],
            load_after_mods: vec![],
            load_before_mods: vec![],
            incompatible_mods: vec![],
            save_breaking: None,
            mod_update_time: 0,
            file_create_time: 0,
            file_modify_time: 0,
            last_active_time: 0,
            last_moved_time: 0,
            last_seen_at: 0,
            last_scanned_at: 0,
            file_size: 1024,
            shadow_paths: vec![],
            disabled: false,
        };
        db.upsert_mod_asset(&asset).unwrap();
        let hits = db.search_mod_assets_fts("Harmony", 10).unwrap();
        assert_eq!(hits, vec!["hash-harmony"]);
        assert_eq!(
            db.get_mod_asset("hash-harmony")
                .unwrap()
                .unwrap()
                .package_id,
            "brrainz.harmony"
        );

        let profile = GameProfile {
            id: "prof-1".into(),
            name: "測試環境".into(),
            description: None,
            game_version: Some("1.5".into()),
            game_install_path: "C:\\RimWorld".into(),
            user_data_path: "C:\\RimWorldUser".into(),
            run_commands: vec![],
            prefer_steam_launch: false,
            use_workshop_mods: true,
            use_self_mods: true,
            is_steam: true,
            inactive_mods_order: vec![],
            temp_mods_order: vec![],
            last_played_time: 0,
            created_time: 100,
        };
        db.upsert_profile(&profile).unwrap();
        assert_eq!(db.list_profiles().unwrap().len(), 1);
        db.delete_profile("prof-1").unwrap();
        assert!(db.list_profiles().unwrap().is_empty());
    }

    #[test]
    fn list_user_meta_and_interlocks_round_trip() {
        let db = MainDatabase::open_in_memory().unwrap();
        let lock = ModInterlock {
            id: "lock-1".into(),
            chain: vec!["a.core".into(), "a.addon".into()],
        };
        db.upsert_interlock(&lock).unwrap();
        let meta = ModUserMeta {
            mod_id: "a.addon".into(),
            alias_name: Some("別名".into()),
            notes: None,
            tags: vec!["標籤".into()],
            sign_color: None,
            user_mod_type: Some("LanguagePack".into()),
            interlock_id: Some("lock-1".into()),
            ignored_issues: vec!["missing_dep".into()],
        };
        db.upsert_user_meta(&meta).unwrap();

        assert_eq!(db.list_user_meta().unwrap(), vec![meta]);
        assert_eq!(db.list_interlocks().unwrap(), vec![lock]);
    }
}
