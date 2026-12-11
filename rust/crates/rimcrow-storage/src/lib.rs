//! RimCrow 原生 Rust 資料儲存層（SQLite WAL + FTS5 + `settings.toml`）。

pub mod db;
pub mod external_data;
pub mod migrations;
pub mod paths;
pub mod settings;
pub mod workshop_cache;

use thiserror::Error;

pub use db::MainDatabase;
pub use paths::AppPaths;
pub use settings::AppSettings;
pub use workshop_cache::WorkshopCacheDb;

/// 儲存層統一錯誤型別。
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite 資料庫錯誤: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("檔案 I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("TOML 設定解析錯誤: {0}")]
    TomlDe(#[from] toml::de::Error),

    #[error("TOML 設定序列化錯誤: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("JSON 序列化錯誤: {0}")]
    Json(#[from] serde_json::Error),

    #[error("無法定位作業系統標準資料目錄")]
    NoStandardDirs,
}
