//! RimCrow AI 多協議閘道、寬鬆 JSON 修復、對話助手與翻譯工作流。

pub mod assistant;
pub mod contracts;
pub mod gateway;
pub mod json_repair;
pub mod model_capabilities;
pub mod tasks;
pub mod translation;

use thiserror::Error;

/// AI 模組統一錯誤型別。
#[derive(Debug, Error)]
pub enum AiError {
    #[error("HTTP 請求錯誤: {0}")]
    Http(#[from] reqwest::Error),

    #[error("JSON 錯誤: {0}")]
    Json(#[from] serde_json::Error),

    #[error("AI 請求或設定錯誤: {0}")]
    Gateway(String),
}
