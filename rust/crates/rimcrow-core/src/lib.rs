//! RimCrow 核心領域模型與無狀態基礎工具。

pub mod error_contract;
pub mod i18n;
pub mod models;
pub mod package_tokens;
pub mod path_utils;
mod py_path;
pub mod py_text;
pub mod redaction;
pub mod text_decode;
pub mod versioning;

pub use error_contract::{AppError, ErrorEnvelope};
pub use models::*;
