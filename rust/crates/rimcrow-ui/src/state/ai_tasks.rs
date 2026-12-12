//! AI 結構化任務（別名產生、簡介翻譯）共用的狀態輔助。

use super::RimCrowState;
use rimcrow_ai::contracts::{AiProvider, EndpointMode, ReasoningMode};
use rimcrow_ai::gateway::AiCallConfig;
use rimcrow_ai::model_capabilities::resolved_max_output_tokens;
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
