//! Mod 內容分析：判定 Mod 類型、支援語言與檔案統計（對應原版 `backend/scanner/analyzer.py` 的
//! `ModAnalyzer.analyze`）。
//!
//! 全量遞迴掃描 Mod 目錄，但排除舊版本資料夾；有 `LoadFolders.xml` 時改依其最大版本節點決定要掃描的路徑。

use quick_xml::Reader;
use quick_xml::events::Event;
use rimcrow_core::i18n::{normalize_language_code, normalize_language_codes};
use rimcrow_core::text_decode::decode_text_bytes;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

/// 原版 `BASE_IGNORED_PATHS`（依字面大小寫比對，與原版相同）。
const BASE_IGNORED_PATHS: [&str; 7] = [
    "Backups", "Cache", "Logs", "Temp", "Source", ".git", ".vscode",
];

/// 分析結果。
#[derive(Debug, Clone, PartialEq)]
pub struct ModContentAnalysis {
    /// `Assembly`／`Mixed`／`LanguagePack`／`Texture`／`Audio`／`XML`／`Unknown`。
    pub mod_type: String,
    /// 已正規化並排序的語言碼。
    pub supported_languages: Vec<String>,
    /// `{code_dll, game_xml, patch_xml, lang_xml, image, audio}`，鍵順序與原版相同。
    pub file_stats: Value,
    pub has_tip: bool,
}

#[derive(Default)]
struct Stats {
    code_dll: u64,
    game_xml: u64,
    patch_xml: u64,
    lang_xml: u64,
    image: u64,
    audio: u64,
    has_assemblies: bool,
    has_defs: bool,
    has_tip: bool,
    languages: BTreeSet<String>,
}

/// 版本資料夾名稱（如 `1.6`、`v1.5`）轉成可比較的鍵；原版的 `^[vV]?(\d+\.\d+)$`。
/// 數字只接受 ASCII（原版的 `\d` 也接受其他十進位數字，Mod 資料夾實務上不會出現）。
fn parse_version_key(raw: &str) -> Option<(u128, u128)> {
    let raw = raw.trim();
    let body = raw.strip_prefix(['v', 'V']).unwrap_or(raw);
    let (major, minor) = body.split_once('.')?;
    let ascii_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !ascii_digits(major) || !ascii_digits(minor) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// 列出目錄下的子資料夾名稱（保留系統列舉順序）。
fn list_dir_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// 原版 `_get_ignored_version_paths`：沒有 LoadFolders 時，除最大版本外的版本資料夾全部忽略。
/// 同一版本鍵出現多次時只記住最後一個（與原版 dict 覆寫相同）。
fn ignored_version_paths(mod_path: &Path) -> Vec<PathBuf> {
    let mut version_map: HashMap<(u128, u128), PathBuf> = HashMap::new();
    for name in list_dir_names(mod_path) {
        if let Some(key) = parse_version_key(&name) {
            version_map.insert(key, mod_path.join(&name));
        }
    }
    let Some(max_ver) = version_map.keys().max().copied() else {
        return Vec::new();
    };
    version_map
        .into_iter()
        .filter(|(ver, _)| *ver != max_ver)
        .map(|(_, path)| path)
        .collect()
}

/// 原版 `_normalize_loadfolders_path`。
fn normalize_loadfolders_path(raw: &str) -> String {
    let mut path = raw.trim().replace('\\', "/");
    if matches!(path.as_str(), "" | "." | "./" | "/") {
        return String::new();
    }
    while path.contains("//") {
        path = path.replace("//", "/");
    }
    let path = path.trim_start_matches('/').trim_end_matches('/');
    if path == "." {
        String::new()
    } else {
        path.to_string()
    }
}

struct LoadFolderEntry {
    path: String,
    condition_count: usize,
    positive_conditions: usize,
}

/// 讀出 `LoadFolders.xml` 根節點下各版本節點的 `<li>`；XML 解析失敗時回傳 `None`
/// （原版捕捉 `ParseError` 後視為沒有 LoadFolders）。
fn read_loadfolders(path: &Path) -> Option<Vec<(String, Vec<LoadFolderEntry>)>> {
    let bytes = fs::read(path).ok()?;
    let (text, _) = decode_text_bytes(&bytes);
    let mut reader = Reader::from_str(&text);
    let mut depth = 0usize;
    let mut versions: Vec<(String, Vec<LoadFolderEntry>)> = Vec::new();
    // 目前所在的 `<li>`：（路徑文字、條件數、正向條件數、是否已遇到子元素）。
    let mut current_li: Option<(String, usize, usize, bool)> = None;
    let mut saw_root = false;
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) => {
                depth += 1;
                if depth == 1 {
                    saw_root = true;
                } else if depth == 2 {
                    let name = local_name(e.name().as_ref());
                    versions.push((name, Vec::new()));
                } else if depth == 3 && e.name().as_ref() == "li" {
                    let (count, positive) = li_conditions(&e);
                    current_li = Some((String::new(), count, positive, false));
                } else if depth == 4
                    && let Some(li) = current_li.as_mut()
                {
                    li.3 = true;
                }
            }
            Event::Empty(e) => {
                if depth == 0 {
                    saw_root = true;
                } else if depth == 1 {
                    let name = local_name(e.name().as_ref());
                    versions.push((name, Vec::new()));
                } else if depth == 2 && e.name().as_ref() == "li" {
                    let (count, positive) = li_conditions(&e);
                    if let Some(last) = versions.last_mut() {
                        last.1.push(LoadFolderEntry {
                            path: String::new(),
                            condition_count: count,
                            positive_conditions: positive,
                        });
                    }
                } else if depth == 3
                    && let Some(li) = current_li.as_mut()
                {
                    li.3 = true;
                }
            }
            Event::Text(t) => {
                if depth == 3
                    && let Some(li) = current_li.as_mut()
                    && !li.3
                {
                    li.0.push_str(t.as_ref());
                }
            }
            Event::GeneralRef(r) => {
                if depth == 3
                    && let Some(li) = current_li.as_mut()
                    && !li.3
                {
                    let resolved = match r.as_ref() {
                        "lt" => "<".to_string(),
                        "gt" => ">".to_string(),
                        "amp" => "&".to_string(),
                        "apos" => "'".to_string(),
                        "quot" => "\"".to_string(),
                        // 未定義的實體在原版 ElementTree 會拋 ParseError，整份 LoadFolders 視為無效。
                        other => char_ref(other)?.to_string(),
                    };
                    li.0.push_str(&resolved);
                }
            }
            Event::CData(c) => {
                if depth == 3
                    && let Some(li) = current_li.as_mut()
                    && !li.3
                {
                    li.0.push_str(c.as_ref());
                }
            }
            Event::End(_) => {
                if depth == 3
                    && let Some((text, count, positive, _)) = current_li.take()
                    && let Some(last) = versions.last_mut()
                {
                    last.1.push(LoadFolderEntry {
                        path: normalize_loadfolders_path(&text),
                        condition_count: count,
                        positive_conditions: positive,
                    });
                }
                depth = depth.checked_sub(1)?;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_root || depth != 0 {
        return None;
    }
    Some(versions)
}

/// ElementTree 的標籤：去掉命名空間前綴後的本地名稱。
fn local_name(tag: &str) -> String {
    tag.rsplit(':').next().unwrap_or(tag).to_string()
}

/// 字元參照（`#65`、`#x41`）；其他名稱回傳 `None`。
fn char_ref(name: &str) -> Option<char> {
    let num = name.strip_prefix('#')?;
    let code = match num.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
        None => num.parse().ok()?,
    };
    char::from_u32(code)
}

/// `<li>` 上以 `if` 開頭（不分大小寫）的屬性數，以及其中不含 `notactive` 的正向條件數。
fn li_conditions(e: &quick_xml::events::BytesStart<'_>) -> (usize, usize) {
    let names: Vec<String> = e
        .attributes()
        .flatten()
        .map(|a| a.key.as_ref().to_lowercase())
        .filter(|n| n.starts_with("if"))
        .collect();
    let positive = names.iter().filter(|n| !n.contains("notactive")).count();
    (names.len(), positive)
}

/// 原版 `_get_loadfolders_scan_plan`：回傳（選中的相對路徑〔小寫〕、要忽略的絕對路徑）；
/// 沒有可用的 LoadFolders 時回傳 `None`。
fn loadfolders_scan_plan(mod_path: &Path) -> Option<(HashSet<String>, Vec<PathBuf>)> {
    let lf_path = mod_path.join("LoadFolders.xml");
    if !lf_path.exists() {
        return None;
    }
    let versions = read_loadfolders(&lf_path)?;
    // 同版本鍵後出現者覆寫先出現者，但保留第一次出現的位置（Python dict 語意）。
    let mut order: Vec<(u128, u128)> = Vec::new();
    let mut version_entries: HashMap<(u128, u128), Vec<LoadFolderEntry>> = HashMap::new();
    for (tag, entries) in versions {
        let Some(key) = parse_version_key(&tag) else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        if !version_entries.contains_key(&key) {
            order.push(key);
        }
        version_entries.insert(key, entries);
    }
    let selected_version = order.iter().max().copied()?;
    let selected_entries = &version_entries[&selected_version];

    let mut selected_paths: HashSet<String> = HashSet::new();
    let mut all_managed: BTreeSet<String> = BTreeSet::new();
    let mut conditional: Vec<&LoadFolderEntry> = Vec::new();
    for entry in selected_entries {
        if !entry.path.is_empty() {
            all_managed.insert(entry.path.clone());
            if entry.condition_count == 0 {
                selected_paths.insert(entry.path.clone());
            }
            if entry.condition_count > 0 {
                conditional.push(entry);
            }
        }
    }
    // 取「適用條件最廣」的一條：條件數、正向條件數、路徑深度、小寫路徑依序最小者（同值取先出現者）。
    if let Some(best) = conditional.iter().min_by(|a, b| {
        (
            a.condition_count,
            a.positive_conditions,
            a.path.matches('/').count(),
            a.path.to_lowercase(),
        )
            .cmp(&(
                b.condition_count,
                b.positive_conditions,
                b.path.matches('/').count(),
                b.path.to_lowercase(),
            ))
    }) {
        selected_paths.insert(best.path.clone());
    }
    for entries in version_entries.values() {
        for entry in entries {
            if !entry.path.is_empty() {
                all_managed.insert(entry.path.clone());
            }
        }
    }
    let ignored = all_managed
        .iter()
        .filter(|p| !selected_paths.contains(*p))
        .map(|p| {
            p.split('/')
                .fold(mod_path.to_path_buf(), |acc, part| acc.join(part))
        })
        .collect();
    let lowered = selected_paths.iter().map(|p| p.to_lowercase()).collect();
    Some((lowered, ignored))
}

/// 原版 `_get_unselected_root_version_paths`：LoadFolders 生效時，排除未被選中的根層版本資料夾。
fn unselected_root_version_paths(mod_path: &Path, selected: &HashSet<String>) -> Vec<PathBuf> {
    list_dir_names(mod_path)
        .into_iter()
        .filter(|name| parse_version_key(name).is_some())
        .filter(|name| {
            let rel = name.to_lowercase();
            !selected
                .iter()
                .any(|p| *p == rel || p.starts_with(&format!("{rel}/")))
        })
        .map(|name| mod_path.join(name))
        .collect()
}

/// 原版 `_is_subpath`：路徑字串相同或以 `parent + 分隔符` 開頭（大小寫敏感）。
fn is_subpath(target: &Path, parent: &Path) -> bool {
    let t = target.to_string_lossy();
    let p = parent.to_string_lossy();
    t == p || t.starts_with(&format!("{p}{}", std::path::MAIN_SEPARATOR))
}

/// 原版 `_extract_languages`：取 `Languages` 之後第一層資料夾名稱的第一個空白前片段。
fn extract_language(parts: &[String], languages: &mut BTreeSet<String>) {
    let Some(idx) = parts.iter().position(|p| p.to_lowercase() == "languages") else {
        return;
    };
    let Some(folder) = parts.get(idx + 1) else {
        return;
    };
    let key = folder.split(' ').next().unwrap_or("").trim();
    let code = normalize_language_code(key, "");
    if !code.is_empty() {
        languages.insert(code);
    }
}

fn walk(dir: &Path, mod_path: &Path, ignored: &[PathBuf], stats: &mut Stats) {
    if ignored.iter().any(|ig| is_subpath(dir, ig)) {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let parts: Vec<String> = match dir.strip_prefix(mod_path) {
        Ok(rel) if rel.as_os_str().is_empty() => vec![".".to_string()],
        Ok(rel) => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect(),
        Err(_) => vec![".".to_string()],
    };
    let has = |name: &str| parts.iter().any(|p| p.to_lowercase() == name);
    let (is_about, is_lang, is_defs, is_patches) =
        (has("about"), has("languages"), has("defs"), has("patches"));
    if is_lang {
        extract_language(&parts, &mut stats.languages);
    }

    let mut subdirs = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            subdirs.push(path);
            continue;
        }
        // 指向資料夾的符號連結算資料夾但不遞迴（原版 os.walk followlinks=False）。
        if ft.is_symlink() && path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
        if name.ends_with("Tips.xml") {
            stats.has_tip = true;
        }
        match ext.as_str() {
            "xml" => {
                if is_about {
                    // About.xml、Manifest.xml 等中繼資料不計。
                } else if is_lang {
                    stats.lang_xml += 1;
                } else if is_patches {
                    stats.patch_xml += 1;
                } else if is_defs {
                    stats.game_xml += 1;
                    stats.has_defs = true;
                }
            }
            "dll" => {
                stats.code_dll += 1;
                stats.has_assemblies = true;
            }
            "png" | "jpg" | "jpeg" | "gif" | "dds" => {
                if !is_about {
                    stats.image += 1;
                }
            }
            "ogg" | "wav" | "mp3" => stats.audio += 1,
            _ => {}
        }
    }
    for sub in subdirs {
        walk(&sub, mod_path, ignored, stats);
    }
}

/// 分析 Mod 目錄（對應原版 `ModAnalyzer.analyze`）。
pub fn analyze_mod_content(mod_path: &Path) -> ModContentAnalysis {
    let mut stats = Stats::default();
    if mod_path.exists() {
        let mut ignored: Vec<PathBuf> = BASE_IGNORED_PATHS
            .iter()
            .map(|n| mod_path.join(n))
            .collect();
        match loadfolders_scan_plan(mod_path) {
            Some((selected, lf_ignored)) => {
                ignored.extend(unselected_root_version_paths(mod_path, &selected));
                ignored.extend(lf_ignored);
            }
            None => ignored.extend(ignored_version_paths(mod_path)),
        }
        walk(mod_path, mod_path, &ignored, &mut stats);
    }
    finalize(stats)
}

/// 原版 `_finalize`：依統計判定類型。
fn finalize(s: Stats) -> ModContentAnalysis {
    let has_game_xml = s.game_xml > 0;
    let has_patch_xml = s.patch_xml > 0;
    let has_lang_xml = s.lang_xml > 0;
    let has_image = s.image > 0;
    let has_audio = s.audio > 0;
    let mod_type = if s.has_assemblies {
        "Assembly"
    } else if has_game_xml && has_image && has_audio {
        "Mixed"
    } else if has_lang_xml
        && ((!has_game_xml && !has_patch_xml) || (s.patch_xml + s.game_xml == 1 && s.has_tip))
    {
        "LanguagePack"
    } else if has_image && !has_game_xml && !has_lang_xml && !has_audio {
        "Texture"
    } else if has_audio && !has_image && !has_lang_xml && s.patch_xml + s.game_xml <= 1 {
        "Audio"
    } else if s.has_defs || has_patch_xml {
        "XML"
    } else {
        "Unknown"
    };
    let languages: Vec<String> = s.languages.into_iter().collect();
    let mut supported_languages = normalize_language_codes(&languages);
    supported_languages.sort();
    ModContentAnalysis {
        mod_type: mod_type.to_string(),
        supported_languages,
        file_stats: json!({
            "code_dll": s.code_dll,
            "game_xml": s.game_xml,
            "patch_xml": s.patch_xml,
            "lang_xml": s.lang_xml,
            "image": s.image,
            "audio": s.audio,
        }),
        has_tip: s.has_tip,
    }
}
