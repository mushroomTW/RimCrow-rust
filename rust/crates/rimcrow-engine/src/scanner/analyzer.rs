//! 載入順序相容性分析器（缺漏依賴、不相容、重複包名、版本不符、順序違規）。

use rimcrow_core::ModAsset;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::versioning::matches_major_game_version;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueSeverity {
    Error,
    Warning,
}

/// 單一模組相容性診斷問題。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModIssue {
    pub package_id: String,
    pub severity: IssueSeverity,
    pub code: String,
    pub target_id: Option<String>,
    pub message: String,
}

/// 分析目前啟用清單與可用資產清單中的相容性問題。
pub fn analyze_load_order(
    active_ids: &[String],
    assets_by_id: &HashMap<String, ModAsset>,
    game_version: Option<&str>,
) -> Vec<ModIssue> {
    let mut issues = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    let mut seen_counts: HashMap<String, usize> = HashMap::new();

    for (idx, raw_id) in active_ids.iter().enumerate() {
        let pid = normalize_package_id(raw_id);
        positions.entry(pid.clone()).or_insert(idx);
        *seen_counts.entry(pid).or_insert(0) += 1;
    }

    for (pid, count) in &seen_counts {
        if *count > 1 {
            issues.push(ModIssue {
                package_id: pid.clone(),
                severity: IssueSeverity::Error,
                code: "duplicate_package_id".into(),
                target_id: None,
                message: format!("模組 {pid} 在啟用清單中重複出現 {count} 次"),
            });
        }
    }

    let active_set: HashSet<String> = positions.keys().cloned().collect();

    for raw_id in active_ids {
        let pid = normalize_package_id(raw_id);
        let Some(asset) = assets_by_id.get(&pid) else {
            issues.push(ModIssue {
                package_id: pid.clone(),
                severity: IssueSeverity::Error,
                code: "missing_asset".into(),
                target_id: None,
                message: format!("找不到啟用模組 {pid} 的本機檔案"),
            });
            continue;
        };

        // 版本支援檢查
        if let Some(ver) = game_version
            && !ver.trim().is_empty()
            && !asset.supported_versions.is_empty()
            && !asset
                .supported_versions
                .iter()
                .any(|sv| matches_major_game_version(ver, sv))
        {
            issues.push(ModIssue {
                package_id: pid.clone(),
                severity: IssueSeverity::Warning,
                code: "version_mismatch".into(),
                target_id: None,
                message: format!("{} 不支援目前遊戲版本 {ver}", asset.name),
            });
        }

        // 依賴缺失與順序檢查
        let self_pos = positions[&pid];
        for dep in &asset.dependencies_mods {
            let dep_pid = normalize_package_id(&dep.package_id);
            let satisfied = active_set.contains(&dep_pid)
                || dep
                    .alternatives
                    .iter()
                    .any(|alt| active_set.contains(&normalize_package_id(alt)));
            if !satisfied {
                issues.push(ModIssue {
                    package_id: pid.clone(),
                    severity: IssueSeverity::Error,
                    code: "missing_dependency".into(),
                    target_id: Some(dep_pid.clone()),
                    message: format!("{} 缺少前置依賴 {dep_pid}", asset.name),
                });
            } else if let Some(&dep_pos) = positions.get(&dep_pid)
                && dep_pos > self_pos
            {
                issues.push(ModIssue {
                    package_id: pid.clone(),
                    severity: IssueSeverity::Warning,
                    code: "dependency_order".into(),
                    target_id: Some(dep_pid.clone()),
                    message: format!("{} 必須排在依賴 {dep_pid} 之後", asset.name),
                });
            }
        }

        // loadAfter / loadBefore 檢查
        for after in &asset.load_after_mods {
            let target = normalize_package_id(&after.package_id);
            if let Some(&target_pos) = positions.get(&target)
                && target_pos > self_pos
            {
                issues.push(ModIssue {
                    package_id: pid.clone(),
                    severity: IssueSeverity::Warning,
                    code: "load_after_violation".into(),
                    target_id: Some(target.clone()),
                    message: format!("{} 應載入於 {target} 之後", asset.name),
                });
            }
        }
        for before in &asset.load_before_mods {
            let target = normalize_package_id(&before.package_id);
            if let Some(&target_pos) = positions.get(&target)
                && target_pos < self_pos
            {
                issues.push(ModIssue {
                    package_id: pid.clone(),
                    severity: IssueSeverity::Warning,
                    code: "load_before_violation".into(),
                    target_id: Some(target.clone()),
                    message: format!("{} 應載入於 {target} 之前", asset.name),
                });
            }
        }

        // 不相容檢查
        for inc in &asset.incompatible_mods {
            let target = normalize_package_id(&inc.package_id);
            if active_set.contains(&target) {
                issues.push(ModIssue {
                    package_id: pid.clone(),
                    severity: IssueSeverity::Error,
                    code: "incompatible_mod".into(),
                    target_id: Some(target.clone()),
                    message: format!("{} 與 {target} 不相容", asset.name),
                });
            }
        }
    }

    issues
}
