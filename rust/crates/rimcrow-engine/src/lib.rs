//! RimCrow 核心引擎：Mod 掃描、XML/DLC 解析、載入順序、分享碼、規則與自動排序。

pub mod load_order;
pub mod rules;
pub mod rules_store;
pub mod scanner;
pub mod sorter;
pub mod workshop_lookup;
pub mod workshop_selection;

use thiserror::Error;

/// 引擎統一錯誤型別。
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 錯誤: {0}")]
    Json(#[from] serde_json::Error),

    #[error("XML 解析錯誤: {0}")]
    Xml(String),

    #[error("無效的分享碼或載入順序格式: {0}")]
    InvalidFormat(String),
}
