//! AI 批次別名產生與模組簡介翻譯的背景任務。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use crate::views::tasks::run_job;
use gpui::Context;
use rimcrow_ai::tasks::{AliasInput, generate_mod_aliases, translate_segments};
use rimcrow_core::ModUserMeta;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_services::network::build_http_client;
use rimcrow_storage::MainDatabase;

/// 單筆簡介送進 AI 前的長度上限，避免長篇說明吃光分塊預算。
const ALIAS_DESCRIPTION_LIMIT: usize = 800;

/// 為啟用中、尚無別名的模組批次產生通俗別名與備註，寫入使用者資料庫。
pub fn start_alias_generation(this: &mut RimCrowApp, cx: &mut Context<RimCrowApp>) {
    let setup = this.state.ai_call_setup();
    let db_path = this.state.paths.as_ref().map(|p| p.main_db_path());
    let ((cfg, proxy), Some(db_path)) = (
        match setup {
            Ok(v) => v,
            Err(e) => {
                this.state.status_message = e;
                cx.notify();
                return;
            }
        },
        db_path,
    ) else {
        this.state.status_message = "找不到資料目錄".into();
        cx.notify();
        return;
    };
    let mut existing = Vec::new();
    let items: Vec<AliasInput> = this
        .state
        .active_ids
        .iter()
        .filter_map(|id| {
            let pid = normalize_package_id(id);
            let asset = this.state.assets_by_id.get(&pid)?;
            let meta = this.state.user_meta.get(&pid);
            if meta
                .and_then(|m| m.alias_name.as_deref())
                .is_some_and(|a| !a.trim().is_empty())
            {
                return None;
            }
            existing.push(meta.cloned().unwrap_or_else(|| empty_meta(&pid)));
            Some(AliasInput {
                package_id: pid,
                name: asset.name.clone(),
                description: asset
                    .description
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(ALIAS_DESCRIPTION_LIMIT)
                    .collect(),
            })
        })
        .collect();
    if items.is_empty() {
        this.state.status_message = "啟用中的模組都已有別名".into();
        cx.notify();
        return;
    }
    let lang = this.state.ai_target_lang();
    run_job(this, "AI 產生別名", false, cx, move |job| {
        let client = build_http_client(&proxy, 180).map_err(|e| e.to_string())?;
        let results = tokio::runtime::Handle::current()
            .block_on(generate_mod_aliases(
                &client,
                &cfg,
                &lang,
                &items,
                |d, t| {
                    job.report(format!("AI 產生別名：第 {d}/{t} 批完成"));
                },
            ))
            .map_err(|e| e.to_string())?;
        let db = MainDatabase::open(&db_path).map_err(|e| e.to_string())?;
        let mut written = 0usize;
        for out in &results {
            let Some(mut meta) = existing
                .iter()
                .find(|m| normalize_package_id(&m.mod_id) == out.package_id)
                .cloned()
            else {
                continue;
            };
            if !out.alias_name.is_empty() {
                meta.alias_name = Some(out.alias_name.clone());
            }
            if !out.notes.is_empty() {
                meta.notes = Some(out.notes.clone());
            }
            db.upsert_user_meta(&meta).map_err(|e| e.to_string())?;
            written += 1;
        }
        Ok(format!("{written}/{} 個模組已寫入別名或備註", items.len()))
    });
}

fn empty_meta(pid: &str) -> ModUserMeta {
    ModUserMeta {
        mod_id: pid.to_string(),
        alias_name: None,
        notes: None,
        tags: Vec::new(),
        sign_color: None,
        user_mod_type: None,
        interlock_id: None,
        ignored_issues: Vec::new(),
    }
}

/// 以 AI 把指定模組的名稱與簡介翻成介面語言，結果放進 `translated_description`。
pub fn start_translate_description(
    this: &mut RimCrowApp,
    pid: String,
    cx: &mut Context<RimCrowApp>,
) {
    if this.state.ai_busy {
        return;
    }
    let Some(asset) = this.state.assets_by_id.get(&pid) else {
        return;
    };
    let mut segments = vec![("title".to_string(), asset.name.clone())];
    if let Some(desc) = asset
        .description
        .as_deref()
        .filter(|d| !d.trim().is_empty())
    {
        segments.push(("description".to_string(), desc.to_string()));
    }
    let (cfg, proxy) = match this.state.ai_call_setup() {
        Ok(v) => v,
        Err(e) => {
            this.state.status_message = e;
            cx.notify();
            return;
        }
    };
    let lang = this.state.ai_target_lang();
    let context = format!("RimWorld 模組 {} 的名稱與簡介", asset.package_id);
    this.state.ai_busy = true;
    this.state.status_message = "AI 翻譯簡介中...".into();
    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let res = shared_runtime()
            .spawn(async move {
                let client = build_http_client(&proxy, 120).map_err(|e| e.to_string())?;
                translate_segments(&client, &cfg, &lang, "plain_text", &context, &segments)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await;
        let _ = weak_this.update(cx, |app, cx| {
            app.state.ai_busy = false;
            match res {
                Ok(Ok(parts)) => {
                    let text = parts
                        .into_iter()
                        .map(|(_, t)| t)
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    app.state.translated_description = Some((pid, text));
                    app.state.status_message = "AI 翻譯完成".into();
                }
                Ok(Err(e)) => app.state.status_message = format!("AI 翻譯失敗：{e}"),
                Err(e) => app.state.status_message = format!("AI 背景任務失敗：{e}"),
            }
            cx.notify();
        });
    })
    .detach();
}
