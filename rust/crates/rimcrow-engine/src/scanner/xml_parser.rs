//! RimWorld `About.xml` / `Manifest.xml` / `ModSync.xml` / `LoadFolders.xml` 寬鬆解析器。

use indexmap::IndexMap;
use quick_xml::Reader;
use quick_xml::events::Event;
use regex::Regex;
use rimcrow_core::ModRelationEntry;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::text_decode::decode_text_bytes;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

static AUTHOR_SPLIT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*[,;|&，、+]\s*").expect("valid author split regex"));
static LOAD_FOLDER_VER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[vV]?(\d+\.\d+)$").expect("valid load folder version regex"));

/// 簡易寬鬆 XML DOM 節點（容許未閉合標籤與未跳脫字元）。
#[derive(Debug, Clone, Default)]
struct XmlNode {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<XmlNode>,
}

impl XmlNode {
    fn child(&self, tag: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.tag == tag)
    }

    fn child_text(&self, tag: &str) -> Option<String> {
        self.child(tag)
            .map(|c| c.full_text().trim().to_string())
            .filter(|s| !s.is_empty())
    }

    fn full_text(&self) -> String {
        if self.children.is_empty() {
            self.text.clone()
        } else {
            let mut out = self.text.clone();
            for ch in &self.children {
                out.push_str(&ch.full_text());
            }
            out
        }
    }

    fn li_children(&self) -> impl Iterator<Item = &XmlNode> {
        self.children.iter().filter(|c| c.tag == "li")
    }
}

fn sanitize_bare_ampersands(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            // 檢查是否為合法 XML 實體（&name; / &#123; / &#x1A;）
            let rest = &input[i + 1..];
            let is_entity = rest
                .find(';')
                .filter(|&pos| pos > 0 && pos <= 16)
                .is_some_and(|pos| {
                    let body = &rest[..pos];
                    body.chars().all(|c| c.is_ascii_alphanumeric() || c == '#')
                });
            if is_entity {
                out.push('&');
            } else {
                out.push_str("&amp;");
            }
            i += 1;
        } else {
            let ch = input[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn parse_lenient_xml(raw_bytes: &[u8]) -> Option<XmlNode> {
    let (decoded, _) = decode_text_bytes(raw_bytes);
    let sanitized = sanitize_bare_ampersands(&decoded);
    let mut reader = Reader::from_str(&sanitized);
    reader.config_mut().check_end_names = false;
    reader.config_mut().trim_text(false);

    let mut stack: Vec<XmlNode> = vec![XmlNode {
        tag: "__root__".to_string(),
        ..Default::default()
    }];

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qname = e.name();
                let tag = qname.as_ref();
                let tag_local = tag.rsplit(':').next().unwrap_or(tag).to_string();
                let mut attrs = Vec::new();
                for attr in e.attributes().flatten() {
                    let k = attr.key.as_ref().to_string();
                    let v = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|s| s.into_owned())
                        .unwrap_or_default();
                    attrs.push((k, v));
                }
                stack.push(XmlNode {
                    tag: tag_local,
                    attrs,
                    ..Default::default()
                });
            }
            Ok(Event::Empty(e)) => {
                let qname = e.name();
                let tag = qname.as_ref();
                let tag_local = tag.rsplit(':').next().unwrap_or(tag).to_string();
                let mut attrs = Vec::new();
                for attr in e.attributes().flatten() {
                    let k = attr.key.as_ref().to_string();
                    let v = attr
                        .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|s| s.into_owned())
                        .unwrap_or_default();
                    attrs.push((k, v));
                }
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(XmlNode {
                        tag: tag_local,
                        attrs,
                        ..Default::default()
                    });
                }
            }
            Ok(Event::End(e)) => {
                let qname = e.name();
                let end_tag = qname.as_ref();
                let end_local = end_tag.rsplit(':').next().unwrap_or(end_tag);
                if stack.len() > 1 {
                    if let Some(pos) = stack.iter().rposition(|n| n.tag == end_local)
                        && pos > 0
                    {
                        while stack.len() > pos {
                            if let Some(done) = stack.pop()
                                && let Some(parent) = stack.last_mut()
                            {
                                parent.children.push(done);
                            }
                        }
                    } else if let Some(done) = stack.pop()
                        && let Some(parent) = stack.last_mut()
                    {
                        parent.children.push(done);
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(e.as_ref());
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(e.as_ref());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                let name = e.as_ref();
                let decoded_ent = match name {
                    "amp" => "&".to_string(),
                    "lt" => "<".to_string(),
                    "gt" => ">".to_string(),
                    "quot" => "\"".to_string(),
                    "apos" => "'".to_string(),
                    other => format!("&{other};"),
                };
                if let Some(top) = stack.last_mut() {
                    top.text.push_str(&decoded_ent);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                // 寬鬆恢復：遇到畸形片段仍保留已累積節點
                break;
            }
            _ => {}
        }
    }

    while stack.len() > 1 {
        if let Some(done) = stack.pop()
            && let Some(parent) = stack.last_mut()
        {
            parent.children.push(done);
        }
    }
    stack
        .into_iter()
        .next()
        .and_then(|r| r.children.into_iter().next())
}

/// 解析後的 Mod XML 中繼資料。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ParsedModMetadata {
    pub name: String,
    pub package_id: String,
    pub package_id_raw: Option<String>,
    pub authors: Vec<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub descriptions_by_version: BTreeMap<String, String>,
    pub supported_versions: Vec<String>,
    pub dependencies_mods: Vec<ModRelationEntry>,
    pub load_after_mods: Vec<ModRelationEntry>,
    pub load_before_mods: Vec<ModRelationEntry>,
    pub incompatible_mods: Vec<ModRelationEntry>,
    pub save_breaking: Option<bool>,
    pub icon_path: Option<String>,
    pub url: Option<String>,
    pub disabled: bool,
}

fn normalize_relation_pid(raw: &str) -> String {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed == "core" {
        "ludeon.rimworld".to_string()
    } else {
        normalize_package_id(&trimmed)
    }
}

fn extract_version_from_tag(tag: &str) -> String {
    tag.strip_prefix('v').unwrap_or(tag).to_string()
}

fn normalize_workshop_url(raw: &str) -> String {
    raw.trim().replace(
        "steam://url/CommunityFilePage/",
        "https://steamcommunity.com/sharedfiles/filedetails/?id=",
    )
}

fn merge_relations(
    root: &XmlNode,
    sources: &[(&str, bool, bool)], // (tag_name, is_by_version, is_force)
) -> Vec<ModRelationEntry> {
    let mut map: IndexMap<String, (ModRelationEntry, BTreeSet<String>)> = IndexMap::new();

    for &(tag, by_ver, is_force) in sources {
        let Some(node) = root.child(tag) else {
            continue;
        };
        if by_ver {
            for ver_node in &node.children {
                let ver = extract_version_from_tag(&ver_node.tag);
                for li in ver_node.li_children() {
                    let pid = normalize_relation_pid(&li.full_text());
                    if pid.is_empty() {
                        continue;
                    }
                    let entry = map.entry(pid.clone()).or_insert_with(|| {
                        (
                            ModRelationEntry {
                                package_id: pid,
                                is_force,
                                ..Default::default()
                            },
                            BTreeSet::new(),
                        )
                    });
                    if is_force {
                        entry.0.is_force = true;
                    }
                    entry.1.insert(ver.clone());
                }
            }
        } else {
            for li in node.li_children() {
                let pid = normalize_relation_pid(&li.full_text());
                if pid.is_empty() {
                    continue;
                }
                let entry = map.entry(pid.clone()).or_insert_with(|| {
                    (
                        ModRelationEntry {
                            package_id: pid,
                            is_force,
                            ..Default::default()
                        },
                        BTreeSet::new(),
                    )
                });
                if is_force {
                    entry.0.is_force = true;
                }
                entry.1.insert("all".to_string());
            }
        }
    }

    map.into_values()
        .map(|(mut rel, vers)| {
            rel.version_requirement = if vers.contains("all") {
                vec!["all".to_string()]
            } else {
                vers.into_iter().collect()
            };
            rel
        })
        .collect()
}

fn parse_dependencies(root: &XmlNode) -> Vec<ModRelationEntry> {
    let mut map: IndexMap<String, (ModRelationEntry, BTreeSet<String>)> = IndexMap::new();

    let mut push_dep = |li: &XmlNode, ver: &str| {
        let Some(raw_pid) = li.child_text("packageId") else {
            return;
        };
        let pid = normalize_relation_pid(&raw_pid);
        if pid.is_empty() {
            return;
        }
        let display_name = li.child_text("displayName");
        let workshop_url = li
            .child_text("steamWorkshopUrl")
            .map(|u| normalize_workshop_url(&u));
        let download_url = li.child_text("downloadUrl");

        let entry = map.entry(pid.clone()).or_insert_with(|| {
            (
                ModRelationEntry {
                    package_id: pid,
                    display_name,
                    workshop_url,
                    download_url,
                    is_force: true,
                    ..Default::default()
                },
                BTreeSet::new(),
            )
        });
        entry.1.insert(ver.to_string());
        if let Some(alts) = li.child("alternativePackageIds") {
            for alt_li in alts.li_children() {
                let alt_pid = normalize_relation_pid(&alt_li.full_text());
                if !alt_pid.is_empty() && !entry.0.alternatives.contains(&alt_pid) {
                    entry.0.alternatives.push(alt_pid);
                }
            }
        }
    };

    if let Some(node) = root.child("modDependencies") {
        for li in node.li_children() {
            push_dep(li, "all");
        }
    }
    if let Some(node) = root.child("modDependenciesByVersion") {
        for ver_node in &node.children {
            let ver = extract_version_from_tag(&ver_node.tag);
            for li in ver_node.li_children() {
                push_dep(li, &ver);
            }
        }
    }

    map.into_values()
        .map(|(mut rel, vers)| {
            rel.version_requirement = if vers.contains("all") {
                vec!["all".to_string()]
            } else {
                vers.into_iter().collect()
            };
            rel
        })
        .collect()
}

/// 解析 Mod 目錄下的 `About/About.xml`、`About/Manifest.xml` 與 `About/ModSync.xml`。
pub fn parse_mod_xml(mod_dir: &Path) -> ParsedModMetadata {
    let mut meta = ParsedModMetadata {
        name: mod_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Unknown")
            .to_string(),
        authors: vec!["Unknown".to_string()],
        ..Default::default()
    };

    let about_dir = mod_dir.join("About");
    let about_path = about_dir.join("About.xml");
    if let Ok(bytes) = fs::read(&about_path)
        && let Some(root) = parse_lenient_xml(&bytes)
    {
        if let Some(name) = root.child_text("name") {
            meta.name = name;
        }
        if let Some(raw_pid) = root.child_text("packageId") {
            meta.package_id_raw = Some(raw_pid.clone());
            meta.package_id = normalize_package_id(&raw_pid);
        }
        if let Some(ver) = root.child_text("modVersion") {
            meta.version = Some(ver);
        }
        if let Some(desc) = root.child_text("description") {
            meta.description = Some(desc);
        }
        if let Some(url) = root.child_text("url") {
            meta.url = Some(url);
        }
        if let Some(icon) = root.child_text("modIconPath") {
            meta.icon_path = Some(icon.replace('\\', "/"));
        }
        if let Some(sb) = root.child_text("SaveBreaking") {
            meta.save_breaking = Some(sb.eq_ignore_ascii_case("true"));
        }
        if let Some(dis) = root.child_text("disabled") {
            meta.disabled = dis.eq_ignore_ascii_case("true");
        }

        // 作者解析
        if let Some(author_str) = root.child_text("author") {
            let split: Vec<String> = AUTHOR_SPLIT_RE
                .split(&author_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .collect();
            if !split.is_empty() {
                meta.authors = split;
            }
        }
        if meta.authors.len() == 1
            && meta.authors[0] == "Unknown"
            && let Some(authors_node) = root.child("authors")
        {
            let list: Vec<String> = authors_node
                .li_children()
                .map(|li| li.full_text().trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !list.is_empty() {
                meta.authors = list;
            }
        }

        // supportedVersions
        if let Some(sv) = root.child("supportedVersions") {
            let mut vers = Vec::new();
            for li in sv.li_children() {
                let v = li.full_text().trim().to_ascii_lowercase();
                if !v.is_empty() && !vers.contains(&v) {
                    vers.push(v);
                }
            }
            meta.supported_versions = vers;
        }

        // descriptionsByVersion
        if let Some(dbv) = root.child("descriptionsByVersion") {
            for ver_node in &dbv.children {
                let ver = extract_version_from_tag(&ver_node.tag);
                let txt = ver_node.full_text().trim().to_string();
                if !txt.is_empty() {
                    meta.descriptions_by_version.insert(ver, txt);
                }
            }
        }

        meta.dependencies_mods = parse_dependencies(&root);
        meta.load_before_mods = merge_relations(
            &root,
            &[
                ("loadBefore", false, false),
                ("forceLoadBefore", false, true),
                ("loadBeforeByVersion", true, false),
            ],
        );
        meta.load_after_mods = merge_relations(
            &root,
            &[
                ("loadAfter", false, false),
                ("forceLoadAfter", false, true),
                ("loadAfterByVersion", true, false),
            ],
        );
        meta.incompatible_mods = merge_relations(
            &root,
            &[
                ("incompatibleWith", false, false),
                ("incompatibleWithByVersion", true, false),
            ],
        );
    }

    // 補充 Manifest.xml
    let manifest_path = about_dir.join("Manifest.xml");
    if let Ok(bytes) = fs::read(&manifest_path)
        && let Some(root) = parse_lenient_xml(&bytes)
    {
        if meta.version.is_none()
            && let Some(v) = root.child_text("version")
        {
            meta.version = Some(v);
        }
        if meta.incompatible_mods.is_empty()
            && let Some(inc) = root.child("incompatibleWith")
        {
            meta.incompatible_mods = inc
                .li_children()
                .map(|li| normalize_relation_pid(&li.full_text()))
                .filter(|p| !p.is_empty())
                .map(|package_id| ModRelationEntry {
                    package_id,
                    version_requirement: vec!["all".to_string()],
                    ..Default::default()
                })
                .collect();
        }
    }

    // 補充 ModSync.xml
    let modsync_path = about_dir.join("ModSync.xml");
    if let Ok(bytes) = fs::read(&modsync_path)
        && let Some(root) = parse_lenient_xml(&bytes)
    {
        if meta.version.is_none()
            && let Some(v) = root.child_text("Version")
        {
            meta.version = Some(v);
        }
        if let Some(sb) = root.child_text("SaveBreaking") {
            meta.save_breaking = Some(sb.eq_ignore_ascii_case("true"));
        }
    }

    meta
}

/// `LoadFolders.xml` 單一資料夾條目。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadFolderEntry {
    pub version: String,
    pub path: String,
    pub if_mod_active: Vec<String>,
    pub if_mod_not_active: Vec<String>,
}

/// 解析 `LoadFolders.xml`，回傳所有版本資料夾條目。
pub fn parse_load_folders_xml(mod_dir: &Path) -> Vec<LoadFolderEntry> {
    let path = mod_dir.join("LoadFolders.xml");
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    let Some(root) = parse_lenient_xml(&bytes) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for ver_node in &root.children {
        let ver = LOAD_FOLDER_VER_RE
            .captures(&ver_node.tag)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .unwrap_or_else(|| ver_node.tag.clone());
        for li in ver_node.li_children() {
            let raw_path = li.full_text().trim().replace('\\', "/");
            let normalized = if matches!(raw_path.as_str(), "" | "." | "./" | "/") {
                ".".to_string()
            } else {
                raw_path
            };
            let mut if_active = Vec::new();
            let mut if_not_active = Vec::new();
            for (k, v) in &li.attrs {
                let kl = k.to_ascii_lowercase();
                if kl == "ifmodactive" || kl == "ifmodactiveall" {
                    if_active.extend(
                        v.split(',')
                            .map(normalize_package_id)
                            .filter(|s| !s.is_empty()),
                    );
                } else if kl == "ifmodnotactive" {
                    if_not_active.extend(
                        v.split(',')
                            .map(normalize_package_id)
                            .filter(|s| !s.is_empty()),
                    );
                }
            }
            entries.push(LoadFolderEntry {
                version: ver.clone(),
                path: normalized,
                if_mod_active: if_active,
                if_mod_not_active: if_not_active,
            });
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn parse_malformed_and_bom_about_xml() {
        let dir = tempdir().unwrap();
        let about = dir.path().join("About");
        fs::create_dir_all(&about).unwrap();
        // 含 UTF-8 BOM 與未跳脫 `&`
        let xml = "\u{FEFF}<ModMetaData>
            <name>測試 & 模組</name>
            <packageId>Author.TestMod</packageId>
            <author>Alice、Bob</author>
            <supportedVersions><li>1.5</li><li>1.6</li></supportedVersions>
            <loadAfter><li>Core</li></loadAfter>
        </ModMetaData>";
        fs::write(about.join("About.xml"), xml).unwrap();

        let parsed = parse_mod_xml(dir.path());
        assert_eq!(parsed.name, "測試 & 模組");
        assert_eq!(parsed.package_id, "author.testmod");
        assert_eq!(parsed.package_id_raw.as_deref(), Some("Author.TestMod"));
        assert_eq!(parsed.authors, vec!["Alice", "Bob"]);
        assert_eq!(parsed.supported_versions, vec!["1.5", "1.6"]);
        assert_eq!(parsed.load_after_mods[0].package_id, "ludeon.rimworld");
    }
}
