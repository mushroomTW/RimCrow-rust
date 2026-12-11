//! 加權依賴圖拓樸排序引擎（對齊 `backend/managers/mgr_sorter.py`）。

use crate::load_order::language_pack::{
    LanguagePackOwnership, infer_language_pack_ownership, is_language_pack,
};
use crate::rules::{POSITION_WEIGHT_BOTTOM, POSITION_WEIGHT_TOP, ResolvedModRules};
use indexmap::IndexMap;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_core::{ModAsset, ModInterlock};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};

const CONSTRAINT_EDGE_FORCE_BONUS: i64 = 1_000_000;

/// 排序策略枚舉。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortStrategy {
    #[default]
    Classic,
    EdgeEnhanced,
}

/// 排序設定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortConfig {
    pub strategy: SortStrategy,
    pub regular_mods_follow_dependencies: bool,
    pub language_packs_follow_targets: bool,
    /// 原版 `wide_language_pack_detection`：依檔案統計把純翻譯 Mod 也視為語言包。
    #[serde(default)]
    pub wide_language_pack_detection: bool,
}

impl Default for SortConfig {
    fn default() -> Self {
        Self {
            strategy: SortStrategy::Classic,
            regular_mods_follow_dependencies: true,
            language_packs_follow_targets: true,
            wide_language_pack_detection: false,
        }
    }
}

/// 排序過程產生的診斷警告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortWarning {
    pub code: String,
    pub message: String,
}

/// 排序結果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortResult {
    pub sorted_ids: Vec<String>,
    pub warnings: Vec<SortWarning>,
    pub auto_activated: Vec<String>,
}

#[derive(Debug, Clone)]
struct AtomicGroup {
    id: u64,
    mod_ids: Vec<String>,
    sort_key: (String, String),
    base_weight: i64,
    anchor_top: bool,
    anchor_bottom: bool,
    is_pure_language_pack: bool,
    direct_deps: HashSet<u64>,
}

fn constraint_edge_weight(priority_idx: i32, is_force: bool) -> i64 {
    let base = if priority_idx == 999 {
        100
    } else {
        (10 - i64::from(priority_idx)) * 1000
    };
    if is_force {
        base + CONSTRAINT_EDGE_FORCE_BONUS
    } else {
        base
    }
}

fn build_atomic_groups(
    active_ids: &[String],
    assets_by_id: &HashMap<String, ModAsset>,
    interlocks: &[ModInterlock],
    rules_by_id: &HashMap<String, ResolvedModRules>,
    wide_detection: bool,
    warnings: &mut Vec<SortWarning>,
    auto_activated: &mut Vec<String>,
) -> (Vec<AtomicGroup>, HashMap<String, usize>) {
    let make_group =
        |id, mod_ids| make_group(id, mod_ids, assets_by_id, rules_by_id, wide_detection);
    let mut active_ordered = Vec::new();
    let mut active_set = HashSet::new();
    for raw in active_ids {
        let pid = normalize_package_id(raw);
        if !pid.is_empty() && active_set.insert(pid.clone()) {
            active_ordered.push(pid);
        }
    }

    let mut assigned = HashSet::new();
    let mut groups = Vec::new();
    let mut next_id = 1u64;

    // 1. 處理聯鎖組
    for il in interlocks {
        let mut chain_present = Vec::new();
        let mut missing_any = false;
        for raw_pid in &il.chain {
            let pid = normalize_package_id(raw_pid);
            if assets_by_id.contains_key(&pid) {
                chain_present.push(pid);
            } else {
                missing_any = true;
            }
        }
        if missing_any {
            warnings.push(SortWarning {
                code: "interlock_broken_local".into(),
                message: format!("聯鎖組 {} 部分成員本機缺失", il.id),
            });
        }
        if chain_present
            .iter()
            .any(|pid| active_set.contains(pid) && !assigned.contains(pid))
        {
            let mut members = Vec::new();
            for pid in chain_present {
                if assigned.insert(pid.clone()) {
                    if !active_set.contains(&pid) {
                        auto_activated.push(pid.clone());
                    }
                    members.push(pid);
                }
            }
            if !members.is_empty() {
                groups.push(make_group(next_id, members));
                next_id += 1;
            }
        }
    }

    // 2. 其餘啟用 Mod 各自成為單元素原子組
    for pid in active_ordered {
        if assigned.insert(pid.clone()) {
            groups.push(make_group(next_id, vec![pid]));
            next_id += 1;
        }
    }

    let mut mod_to_group_idx = HashMap::new();
    for (idx, g) in groups.iter().enumerate() {
        for m in &g.mod_ids {
            mod_to_group_idx.insert(m.clone(), idx);
        }
    }
    (groups, mod_to_group_idx)
}

fn make_group(
    id: u64,
    mod_ids: Vec<String>,
    assets_by_id: &HashMap<String, ModAsset>,
    rules_by_id: &HashMap<String, ResolvedModRules>,
    wide_detection: bool,
) -> AtomicGroup {
    let first = &mod_ids[0];
    let first_name = assets_by_id
        .get(first)
        .map(|a| a.name.to_lowercase())
        .unwrap_or_else(|| first.clone());
    let mut base_weight = i64::MAX;
    let mut anchor_top = false;
    let mut anchor_bottom = false;
    let mut all_lang = true;

    for pid in &mod_ids {
        if let Some(r) = rules_by_id.get(pid) {
            base_weight = base_weight.min(r.final_weight);
            if r.absolute_type.as_deref() == Some("top") || r.final_weight <= POSITION_WEIGHT_TOP {
                anchor_top = true;
            }
            if r.absolute_type.as_deref() == Some("bottom")
                || r.final_weight >= POSITION_WEIGHT_BOTTOM
            {
                anchor_bottom = true;
            }
        } else {
            base_weight = base_weight.min(500);
        }
        if !assets_by_id
            .get(pid)
            .is_some_and(|a| is_language_pack(a, rules_by_id, wide_detection))
        {
            all_lang = false;
        }
    }
    if base_weight == i64::MAX {
        base_weight = 500;
    }

    AtomicGroup {
        id,
        mod_ids: mod_ids.clone(),
        sort_key: (first_name, first.clone()),
        base_weight,
        anchor_top,
        anchor_bottom,
        is_pure_language_pack: all_lang,
        direct_deps: HashSet::new(),
    }
}

/// 執行完整的自動排序流程。
pub fn sort_mods(
    active_ids: &[String],
    assets_by_id: &HashMap<String, ModAsset>,
    rules_by_id: &HashMap<String, ResolvedModRules>,
    interlocks: &[ModInterlock],
    config: &SortConfig,
) -> SortResult {
    let mut warnings = Vec::new();
    let mut auto_activated = Vec::new();

    let (mut groups, mod_to_group) = build_atomic_groups(
        active_ids,
        assets_by_id,
        interlocks,
        rules_by_id,
        config.wide_language_pack_detection,
        &mut warnings,
        &mut auto_activated,
    );
    let n = groups.len();
    if n == 0 {
        return SortResult {
            sorted_ids: Vec::new(),
            warnings,
            auto_activated,
        };
    }

    // 建構加權依賴圖 adj[u][v] = max_edge_weight (u 必須在 v 之前)
    let mut adj: Vec<IndexMap<usize, i64>> = vec![IndexMap::new(); n];
    let add_edge = |adj: &mut [IndexMap<usize, i64>], u: usize, v: usize, w: i64| {
        if u == v {
            return;
        }
        let entry = adj[u].entry(v).or_insert(i64::MIN);
        if w > *entry {
            *entry = w;
        }
    };

    for g_idx in 0..n {
        let members = groups[g_idx].mod_ids.clone();
        for pid in members {
            let Some(rules) = rules_by_id.get(&pid) else {
                continue;
            };
            for dep in &rules.dependencies {
                if let Some(&target_g) = mod_to_group.get(&dep.target_id)
                    && target_g != g_idx
                {
                    let target_gid = groups[target_g].id;
                    groups[g_idx].direct_deps.insert(target_gid);
                    add_edge(
                        &mut adj,
                        target_g,
                        g_idx,
                        constraint_edge_weight(dep.priority_idx, dep.is_force),
                    );
                }
            }
            for after in &rules.load_after {
                if let Some(&target_g) = mod_to_group.get(&after.target_id)
                    && target_g != g_idx
                {
                    add_edge(
                        &mut adj,
                        target_g,
                        g_idx,
                        constraint_edge_weight(after.priority_idx, after.is_force),
                    );
                }
            }
            for before in &rules.load_before {
                if let Some(&target_g) = mod_to_group.get(&before.target_id)
                    && target_g != g_idx
                {
                    add_edge(
                        &mut adj,
                        g_idx,
                        target_g,
                        constraint_edge_weight(before.priority_idx, before.is_force),
                    );
                }
            }
        }
    }

    // 確定性 DFS 破環
    break_cycles(&groups, &mut adj, &mut warnings);

    // 計算反向鄰接表
    let mut rev_adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (u, edges) in adj.iter().enumerate() {
        for &v in edges.keys() {
            rev_adj[v].push(u);
        }
    }

    // 經典權重傳播：後繼權重低於前置時，拉低前置有效權重
    let mut effective_weights: Vec<i64> = groups.iter().map(|g| g.base_weight).collect();
    loop {
        let mut changed = false;
        for (u, edges) in adj.iter().enumerate() {
            for &v in edges.keys() {
                if effective_weights[v] < effective_weights[u] {
                    effective_weights[u] = effective_weights[v];
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // 邊緣增強策略計算節點分類與指標
    let mut category: Vec<i32> = vec![1; n];
    let mut edge_metric: Vec<i64> = vec![0; n];

    if config.strategy == SortStrategy::EdgeEnhanced {
        let head_sizes = compute_reach_counts(&rev_adj);
        let tail_sizes = compute_reach_counts_map(&adj);

        let mut top_prop: Vec<Option<(usize, usize)>> = vec![None; n];
        let mut bot_prop: Vec<Option<(usize, usize)>> = vec![None; n];
        for i in 0..n {
            if groups[i].anchor_top {
                top_prop[i] = Some((head_sizes[i], 0));
            }
            if groups[i].anchor_bottom {
                bot_prop[i] = Some((tail_sizes[i], 0));
            }
        }

        for _ in 0..=n {
            let mut changed = false;
            for (u, edges) in adj.iter().enumerate() {
                for &v in edges.keys() {
                    // Top 沿反向邊往前傳播
                    if let Some((hs, dist)) = top_prop[v] {
                        let cand = (hs, dist + 1);
                        if top_prop[u].is_none_or(|cur| cand < cur) {
                            top_prop[u] = Some(cand);
                            changed = true;
                        }
                    }
                    // Bottom 沿正向邊往後傳播
                    if let Some((ts, dist)) = bot_prop[u] {
                        let cand = (ts, dist + 1);
                        if bot_prop[v].is_none_or(|cur| cand < cur) {
                            bot_prop[v] = Some(cand);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }

        for i in 0..n {
            let g = &groups[i];
            if g.anchor_top && g.anchor_bottom {
                warnings.push(SortWarning {
                    code: "edge_anchor_conflict".into(),
                    message: format!("模組 {} 同時具有置頂與置底錨點", g.mod_ids[0]),
                });
            } else if g.anchor_top {
                category[i] = 0;
                edge_metric[i] = top_prop[i].map(|(hs, _)| hs as i64).unwrap_or(0);
                if bot_prop[i].is_some() {
                    warnings.push(SortWarning {
                        code: "edge_anchor_overlap".into(),
                        message: format!("置頂錨點 {} 與置底鏈重疊", g.mod_ids[0]),
                    });
                }
            } else if g.anchor_bottom {
                category[i] = 2;
                edge_metric[i] = -(bot_prop[i].map(|(ts, _)| ts as i64).unwrap_or(0));
                if top_prop[i].is_some() {
                    warnings.push(SortWarning {
                        code: "edge_anchor_overlap".into(),
                        message: format!("置底錨點 {} 與置頂鏈重疊", g.mod_ids[0]),
                    });
                }
            } else if let (Some((hs, _)), None) = (top_prop[i], bot_prop[i]) {
                effective_weights[i] = POSITION_WEIGHT_TOP;
                category[i] = 0;
                edge_metric[i] = hs as i64;
            } else if let (None, Some((ts, _))) = (top_prop[i], bot_prop[i]) {
                effective_weights[i] = POSITION_WEIGHT_BOTTOM;
                category[i] = 2;
                edge_metric[i] = -(ts as i64);
            } else if top_prop[i].is_some() && bot_prop[i].is_some() {
                warnings.push(SortWarning {
                    code: "edge_closure_conflict".into(),
                    message: format!("模組 {} 同時位於置頂與置底依賴鏈之間", g.mod_ids[0]),
                });
            }
        }
    }

    // Kahn 拓樸排序 + 最小堆積
    let mut in_degree = vec![0usize; n];
    for edges in &adj {
        for &v in edges.keys() {
            in_degree[v] += 1;
        }
    }

    let mut heap = BinaryHeap::new();
    for i in 0..n {
        if in_degree[i] == 0 {
            heap.push(Reverse((
                effective_weights[i],
                category[i],
                edge_metric[i],
                groups[i].sort_key.clone(),
                groups[i].id,
                i,
            )));
        }
    }

    let mut order: Vec<usize> = Vec::with_capacity(n);
    while let Some(Reverse((_, _, _, _, _, u))) = heap.pop() {
        order.push(u);
        for &v in adj[u].keys() {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                heap.push(Reverse((
                    effective_weights[v],
                    category[v],
                    edge_metric[v],
                    groups[v].sort_key.clone(),
                    groups[v].id,
                    v,
                )));
            }
        }
    }

    if order.len() < n {
        let in_order: HashSet<usize> = order.iter().copied().collect();
        for i in 0..n {
            if !in_order.contains(&i) {
                order.push(i);
            }
        }
        warnings.push(SortWarning {
            code: "cycle_fatal".into(),
            message: "拓樸排序殘留未解循環，已追加至尾端".into(),
        });
    }

    // 貼邊後處理：一般依賴貼邊
    if config.regular_mods_follow_dependencies {
        tighten_dependency_groups(&groups, &adj, &effective_weights, &mut order);
    }

    // 貼邊後處理：語言包貼邊
    if config.language_packs_follow_targets {
        tighten_language_packs(
            &groups,
            &adj,
            &rev_adj,
            &mod_to_group,
            |pid| {
                let asset = assets_by_id.get(pid)?;
                Some(infer_language_pack_ownership(
                    asset,
                    assets_by_id,
                    rules_by_id,
                    config.wide_language_pack_detection,
                ))
            },
            &mut order,
            &mut warnings,
        );
    }

    let mut sorted_ids = Vec::new();
    for g_idx in order {
        sorted_ids.extend(groups[g_idx].mod_ids.iter().cloned());
    }

    SortResult {
        sorted_ids,
        warnings,
        auto_activated,
    }
}

fn break_cycles(
    groups: &[AtomicGroup],
    adj: &mut [IndexMap<usize, i64>],
    warnings: &mut Vec<SortWarning>,
) {
    let n = groups.len();
    let mut node_order: Vec<usize> = (0..n).collect();
    node_order.sort_by(|&a, &b| groups[a].sort_key.cmp(&groups[b].sort_key));

    loop {
        let mut color = vec![0u8; n]; // 0=white, 1=gray, 2=black
        let mut stack: Vec<usize> = Vec::new();
        let mut found_cycle: Option<Vec<usize>> = None;

        fn dfs(
            u: usize,
            groups: &[AtomicGroup],
            adj: &[IndexMap<usize, i64>],
            color: &mut [u8],
            stack: &mut Vec<usize>,
            found_cycle: &mut Option<Vec<usize>>,
        ) {
            if found_cycle.is_some() {
                return;
            }
            color[u] = 1;
            stack.push(u);
            let mut neighbors: Vec<usize> = adj[u].keys().copied().collect();
            neighbors.sort_by(|&a, &b| groups[a].sort_key.cmp(&groups[b].sort_key));
            for v in neighbors {
                if found_cycle.is_some() {
                    break;
                }
                if color[v] == 1 {
                    if let Some(pos) = stack.iter().position(|&x| x == v) {
                        *found_cycle = Some(stack[pos..].to_vec());
                    }
                    break;
                } else if color[v] == 0 {
                    dfs(v, groups, adj, color, stack, found_cycle);
                }
            }
            stack.pop();
            color[u] = 2;
        }

        for &start in &node_order {
            if color[start] == 0 {
                dfs(start, groups, adj, &mut color, &mut stack, &mut found_cycle);
                if found_cycle.is_some() {
                    break;
                }
            }
        }

        let Some(cyc) = found_cycle else {
            break;
        };
        let mut best: Option<(i64, String, String, usize, usize)> = None;
        for idx in 0..cyc.len() {
            let u = cyc[idx];
            let v = cyc[(idx + 1) % cyc.len()];
            if let Some(&w) = adj[u].get(&v) {
                let cand = (
                    w,
                    groups[u].sort_key.1.clone(),
                    groups[v].sort_key.1.clone(),
                    u,
                    v,
                );
                if best
                    .as_ref()
                    .is_none_or(|b| (cand.0, &cand.1, &cand.2) < (b.0, &b.1, &b.2))
                {
                    best = Some(cand);
                }
            }
        }
        if let Some((_, u_id, v_id, u, v)) = best {
            adj[u].shift_remove(&v);
            warnings.push(SortWarning {
                code: "cycle_broken".into(),
                message: format!("偵測到排序循環，已忽略約束 {u_id} -> {v_id}"),
            });
        } else {
            break;
        }
    }
}

fn compute_reach_counts_map(adj: &[IndexMap<usize, i64>]) -> Vec<usize> {
    let list: Vec<Vec<usize>> = adj.iter().map(|m| m.keys().copied().collect()).collect();
    compute_reach_counts(&list)
}

fn compute_reach_counts(adj: &[Vec<usize>]) -> Vec<usize> {
    let n = adj.len();
    let mut counts = vec![0usize; n];
    for (i, count) in counts.iter_mut().enumerate() {
        let mut seen = HashSet::new();
        let mut q = VecDeque::new();
        seen.insert(i);
        q.push_back(i);
        while let Some(u) = q.pop_front() {
            for &v in &adj[u] {
                if seen.insert(v) {
                    q.push_back(v);
                }
            }
        }
        *count = seen.len().saturating_sub(1);
    }
    counts
}

fn tighten_dependency_groups(
    groups: &[AtomicGroup],
    adj: &[IndexMap<usize, i64>],
    effective_weights: &[i64],
    order: &mut Vec<usize>,
) {
    let id_to_idx: HashMap<u64, usize> =
        groups.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
    let snapshot = order.clone();
    for g_idx in snapshot {
        let g = &groups[g_idx];
        if g.is_pure_language_pack || g.anchor_top || g.anchor_bottom || g.direct_deps.is_empty() {
            continue;
        }
        let Some(cur_pos) = order.iter().position(|&x| x == g_idx) else {
            continue;
        };
        let mut last_dep_pos = None;
        for dep_gid in &g.direct_deps {
            if let Some(&dep_idx) = id_to_idx.get(dep_gid)
                && let Some(p) = order.iter().position(|&x| x == dep_idx)
            {
                last_dep_pos = Some(last_dep_pos.map_or(p, |cur: usize| cur.max(p)));
            }
        }
        let Some(dep_pos) = last_dep_pos else {
            continue;
        };
        let target_pos = dep_pos + 1;
        if target_pos >= cur_pos {
            continue;
        }
        // 僅在相同 effective_weight 區段且不跨越必須排在其前面的節點時前移
        let w = effective_weights[g_idx];
        let can_move = order[target_pos..cur_pos]
            .iter()
            .all(|&mid| effective_weights[mid] == w && !adj[mid].contains_key(&g_idx));
        if can_move {
            let item = order.remove(cur_pos);
            order.insert(target_pos, item);
        }
    }
}

fn tighten_language_packs(
    groups: &[AtomicGroup],
    adj: &[IndexMap<usize, i64>],
    rev_adj: &[Vec<usize>],
    mod_to_group: &HashMap<String, usize>,
    ownership_of: impl Fn(&str) -> Option<LanguagePackOwnership>,
    order: &mut Vec<usize>,
    warnings: &mut Vec<SortWarning>,
) {
    let snapshot = order.clone();
    for g_idx in snapshot {
        if !groups[g_idx].is_pure_language_pack || groups[g_idx].mod_ids.len() != 1 {
            continue;
        }
        let pid = &groups[g_idx].mod_ids[0];
        let Some(ownership) = ownership_of(pid) else {
            continue;
        };
        if !ownership.confidence.is_usable() {
            continue;
        }
        let mut last_target_pos = None;
        for tid in &ownership.target_package_ids {
            if let Some(&t_idx) = mod_to_group.get(tid)
                && let Some(p) = order.iter().position(|&x| x == t_idx)
            {
                last_target_pos = Some(last_target_pos.map_or(p, |cur: usize| cur.max(p)));
            }
        }
        let Some(target_pos) = last_target_pos.map(|p| p + 1) else {
            continue;
        };
        let Some(cur_pos) = order.iter().position(|&x| x == g_idx) else {
            continue;
        };
        if target_pos >= cur_pos {
            continue;
        }
        // 不可跨越任何必須排在語言包前面的依賴節點，也不可違反 loadBefore
        let blocked = order[target_pos..cur_pos]
            .iter()
            .any(|&mid| adj[mid].contains_key(&g_idx) || rev_adj[mid].contains(&g_idx));
        if blocked {
            warnings.push(SortWarning {
                code: "language_pack_follow_blocked".into(),
                message: format!("語言包 {pid} 因拓樸約束無法貼緊目標模組"),
            });
        } else {
            let item = order.remove(cur_pos);
            order.insert(target_pos, item);
        }
    }
}

/// 智慧插入指定 Mod 與其必要依賴至既有載入順序。
pub fn smart_insert_mods(
    existing_ids: &[String],
    target_ids: &[String],
    assets_by_id: &HashMap<String, ModAsset>,
    rules_by_id: &HashMap<String, ResolvedModRules>,
) -> Vec<String> {
    let mut result: Vec<String> = existing_ids
        .iter()
        .map(|s| normalize_package_id(s))
        .filter(|s| !s.is_empty())
        .collect();
    let existing_set: HashSet<String> = result.iter().cloned().collect();

    // BFS 擴展目標依賴
    let mut expanded = HashSet::new();
    let mut queue: VecDeque<String> = target_ids
        .iter()
        .map(|s| normalize_package_id(s))
        .filter(|s| !s.is_empty())
        .collect();
    while let Some(pid) = queue.pop_front() {
        if existing_set.contains(&pid) || !expanded.insert(pid.clone()) {
            continue;
        }
        if let Some(asset) = assets_by_id.get(&pid) {
            for dep in &asset.dependencies_mods {
                let d = normalize_package_id(&dep.package_id);
                if assets_by_id.contains_key(&d) && !existing_set.contains(&d) {
                    queue.push_back(d);
                }
            }
        }
    }

    let mut to_insert: Vec<(i64, String)> = expanded
        .into_iter()
        .map(|pid| {
            let w = rules_by_id.get(&pid).map(|r| r.final_weight).unwrap_or(500);
            (w, pid)
        })
        .collect();
    to_insert.sort();

    for (weight, tid) in to_insert {
        let mut min_idx = 0usize;
        let mut max_idx = result.len();
        if let Some(rules) = rules_by_id.get(&tid) {
            for c in rules.dependencies.iter().chain(rules.load_after.iter()) {
                if let Some(pos) = result.iter().position(|x| x == &c.target_id) {
                    min_idx = min_idx.max(pos + 1);
                }
            }
            for c in &rules.load_before {
                if let Some(pos) = result.iter().position(|x| x == &c.target_id) {
                    max_idx = max_idx.min(pos);
                }
            }
        }
        if min_idx > max_idx {
            max_idx = min_idx;
        }

        let insert_at = if weight <= POSITION_WEIGHT_TOP {
            min_idx
        } else if weight >= POSITION_WEIGHT_BOTTOM {
            max_idx
        } else {
            let mut chosen = max_idx;
            for (idx, item) in result.iter().enumerate().take(max_idx).skip(min_idx) {
                let comp_w = rules_by_id.get(item).map(|r| r.final_weight).unwrap_or(500);
                if comp_w > weight || (comp_w == weight && item > &tid) {
                    chosen = idx;
                    break;
                }
            }
            chosen
        };
        result.insert(insert_at, tid);
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{RuleContext, resolve_mod_rules};
    use rimcrow_core::{ModAssetState, ModRelationEntry};
    use serde_json::json;

    fn dummy_mod(pid: &str, name: &str, deps: Vec<&str>) -> ModAsset {
        ModAsset {
            path_hash: pid.into(),
            package_id: pid.into(),
            package_id_raw: None,
            workshop_id: None,
            name: name.into(),
            authors: vec![],
            version: None,
            description: None,
            descriptions_by_version: Default::default(),
            path: pid.into(),
            url: None,
            source: "local".into(),
            store: "local".into(),
            state: ModAssetState::Present,
            icon_path: None,
            preview_path: None,
            gallery_paths: vec![],
            supported_versions: vec![],
            supported_languages: vec![],
            file_stats: json!({}),
            mod_type: "XML".into(),
            dependencies_mods: deps
                .into_iter()
                .map(|d| ModRelationEntry {
                    package_id: d.into(),
                    is_force: true,
                    ..Default::default()
                })
                .collect(),
            load_after_mods: vec![],
            load_before_mods: vec![],
            incompatible_mods: vec![],
            save_breaking: None,
            mod_update_time: 0,
            file_create_time: 0,
            file_modify_time: 0,
            last_active_time: 0,
            last_moved_time: 0,
            last_seen_at: 0,
            last_scanned_at: 0,
            file_size: 0,
            shadow_paths: vec![],
            disabled: false,
        }
    }

    #[test]
    fn sort_respects_weights_dependencies_and_cycles() {
        let mut assets: HashMap<String, ModAsset> = HashMap::new();
        assets.insert(
            "ludeon.rimworld".into(),
            dummy_mod("ludeon.rimworld", "Core", vec![]),
        );
        assets.insert(
            "brrainz.harmony".into(),
            dummy_mod("brrainz.harmony", "Harmony", vec![]),
        );
        assets.insert(
            "author.gameplay".into(),
            dummy_mod(
                "author.gameplay",
                "Gameplay",
                vec!["brrainz.harmony", "ludeon.rimworld"],
            ),
        );

        let ctx = RuleContext::default();
        let rules: HashMap<String, ResolvedModRules> = assets
            .iter()
            .map(|(k, v)| (k.clone(), resolve_mod_rules(v, None, &ctx)))
            .collect();

        let res = sort_mods(
            &[
                "author.gameplay".into(),
                "ludeon.rimworld".into(),
                "brrainz.harmony".into(),
            ],
            &assets,
            &rules,
            &[],
            &SortConfig {
                strategy: SortStrategy::EdgeEnhanced,
                ..Default::default()
            },
        );
        assert_eq!(
            res.sorted_ids,
            vec!["brrainz.harmony", "ludeon.rimworld", "author.gameplay"]
        );
    }
}
