//! 載入順序解析、寫入、分享碼編解碼、備份輪換與語言包歸屬推斷。

pub mod backup;
pub mod import_check;
pub mod language_pack;
pub mod parsers;
pub mod share_code;

pub use backup::{LoadOrderBackupInfo, create_backup_and_rotate, list_backups};
pub use language_pack::{
    LanguagePackOwnership, OwnershipConfidence, infer_language_pack_ownership,
};
pub use parsers::{
    LoadOrderDiff, LoadOrderFormat, ParsedLoadOrderData, diff_load_order, parse_load_order_text,
    parse_mods_config_xml, write_mods_config_xml_atomic,
};
pub use share_code::{build_share_code, parse_share_code};
