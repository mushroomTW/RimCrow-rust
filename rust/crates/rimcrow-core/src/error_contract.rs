//! 統一錯誤契約（對齊 `backend/utils/error_contract.py`）。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// 結構化錯誤回傳封裝。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorEnvelope {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Value>,
}

/// RimCrow 統一應用程式錯誤型別。
#[derive(Debug, Error)]
pub enum AppError {
    #[error("[{code}] {message}")]
    Coded {
        code: String,
        message: String,
        message_key: Option<String>,
        detail: Option<Value>,
    },

    #[error("I/O 錯誤: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON 序列化/反序列化錯誤: {0}")]
    Json(#[from] serde_json::Error),
}

impl AppError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Coded {
            code: code.into(),
            message: message.into(),
            message_key: None,
            detail: None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        if let Self::Coded { message_key, .. } = &mut self {
            *message_key = Some(key.into());
        }
        self
    }

    pub fn to_envelope(&self) -> ErrorEnvelope {
        match self {
            Self::Coded {
                code,
                message,
                message_key,
                detail,
            } => ErrorEnvelope {
                code: code.clone(),
                message: message.clone(),
                message_key: message_key.clone(),
                detail: detail.clone(),
            },
            Self::Io(e) => ErrorEnvelope {
                code: "SYSTEM.IO_ERROR".to_string(),
                message: e.to_string(),
                message_key: None,
                detail: None,
            },
            Self::Json(e) => ErrorEnvelope {
                code: "SYSTEM.JSON_ERROR".to_string(),
                message: e.to_string(),
                message_key: None,
                detail: None,
            },
        }
    }
}
