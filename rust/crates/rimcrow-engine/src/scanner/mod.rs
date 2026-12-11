//! Mod 掃描、XML/DLC 解析與相容性分析模組。

pub mod analyzer;
pub mod content_analyzer;
pub mod dlc_parser;
pub mod mod_scanner;
pub mod xml_parser;

pub use analyzer::{IssueSeverity, ModIssue, analyze_load_order};
pub use dlc_parser::scan_official_dlcs;
pub use mod_scanner::{ScanSource, scan_mods_parallel};
pub use xml_parser::{LoadFolderEntry, ParsedModMetadata, parse_load_folders_xml, parse_mod_xml};
