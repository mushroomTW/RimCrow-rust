//! RimCrow 系統與外部整合服務（全文搜尋、遊戲監控、貼圖優化、匯出、維護、網路、Steam、平台操作）。

pub mod archive;
pub mod export;
pub mod game;
pub mod git_install;
pub mod maintenance;
pub mod mirror_catalog;
pub mod mod_links;
pub mod multiplayer_compat;
pub mod network;
pub mod platform_ops;
pub mod steam;
pub mod steamcmd;
pub mod text_search;
pub mod texture_opt;

use thiserror::Error;

/// 服務層統一錯誤型別。
#[derive(Debug, Error)]
pub enum ServiceError {
    #[error("I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("HTTP 請求錯誤: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON 錯誤: {0}")]
    Json(#[from] serde_json::Error),

    #[error("平台操作錯誤: {0}")]
    Platform(#[from] rimcrow_platform::PlatformError),

    #[error("文件匯出錯誤: {0}")]
    Export(String),

    #[error("服務操作錯誤: {0}")]
    Other(String),
}
