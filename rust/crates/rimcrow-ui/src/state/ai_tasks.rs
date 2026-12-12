//! AI 結構化任務（別名產生、簡介翻譯）共用的狀態輔助。

use super::RimCrowState;
use rimcrow_ai::contracts::{AiProvider, EndpointMode, ReasoningMode};
use rimcrow_ai::gateway::AiCallConfig;
use rimcrow_ai::model_capabilities::resolved_max_output_tokens;
use rimcrow_core::ModUserMeta;
use rimcrow_core::i18n::get_language_label;
use rimcrow_core::package_tokens::normalize_package_id;
use rimcrow_services::network::{ProxyConfig, ProxyMode};

impl RimCrowState {
    /// 從資料庫重新載入模組使用者資料。
    pub fn reload_user_meta(&mut self) {
        let Some(db) = &self.db else {
            return;
        };
        if let Ok(list) = db.list_user_meta() {
            self.user_meta = list
                .into_iter()
                .map(|m| (normalize_package_id(&m.mod_id), m))
                .collect();
        }
    }

    /// 手動儲存模組別名與備註（空白視為清除），保留其他使用者資料欄位。
    pub fn save_user_alias(&mut self, pid: &str, alias: &str, notes: &str) -> Result<(), String> {
        let db = self.db.as_ref().ok_or("資料庫未開啟")?;
        let norm = normalize_package_id(pid);
        let mut meta = self.user_meta.get(&norm).cloned().unwrap_or(ModUserMeta {
            mod_id: norm.clone(),
            ..Default::default()
        });
        let clean = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
        meta.alias_name = clean(alias);
        meta.notes = clean(notes);
        db.upsert_user_meta(&meta).map_err(|e| e.to_string())?;
        self.user_meta.insert(norm, meta);
        Ok(())
    }

    /// 清單顯示名稱：有別名時用別名（同原版）。
    pub fn display_name(&self, norm_pid: &str) -> Option<String> {
        self.user_meta
            .get(norm_pid)
            .and_then(|m| m.alias_name.clone())
            .filter(|a| !a.trim().is_empty())
            .or_else(|| self.assets_by_id.get(norm_pid).map(|a| a.name.clone()))
    }

    /// 單一模組的聯機相容狀態（搜尋與排序用，不計算 MP Compat 是否生效）；未啟用檢查時為 None。
    pub fn mp_status(
        &self,
        norm_pid: &str,
    ) -> Option<rimcrow_services::multiplayer_compat::MpModStatus> {
        let idx = self.mp_index.as_ref()?;
        let asset = self.assets_by_id.get(norm_pid)?;
        Some(rimcrow_services::multiplayer_compat::mod_status(
            idx,
            &asset.package_id,
            asset.workshop_id.as_deref(),
            &asset.name,
            &asset.file_stats,
            &Default::default(),
        ))
    }

    /// 組出 AI 呼叫設定與代理設定；未設定模型時回傳錯誤。
    pub fn ai_call_setup(&self) -> Result<(AiCallConfig, ProxyConfig), String> {
        let ai = &self.settings.ai;
        if ai.model.trim().is_empty() {
            return Err("尚未設定 AI 模型名稱，請先至「設定」分頁填寫 Model 與 API Key。".into());
        }
        let cfg = AiCallConfig {
            provider: AiProvider::from_str_lossy(&ai.provider),
            base_url: ai.base_url.clone(),
            api_key: self.load_ai_api_key(),
            model: ai.model.clone(),
            endpoint_mode: EndpointMode::Auto,
            reasoning_mode: ReasoningMode::Auto,
            temperature: ai.temperature,
            max_output_tokens: Some(resolved_max_output_tokens(
                &ai.provider,
                &ai.model,
                &ai.base_url,
                ai.max_output_tokens,
            )),
        };
        let proxy = if self.settings.network.use_proxy_on_ai {
            ProxyConfig {
                mode: ProxyMode::from_str_lossy(&self.settings.network.proxy_mode),
                custom_url: self.settings.network.proxy_url.clone(),
            }
        } else {
            ProxyConfig {
                mode: ProxyMode::Direct,
                custom_url: String::new(),
            }
        };
        Ok((cfg, proxy))
    }

    /// AI 產生內容使用的目標語言名稱（跟隨介面語言）。
    pub fn ai_target_lang(&self) -> String {
        let code = &self.settings.general.language;
        get_language_label(code, code)
    }
}
