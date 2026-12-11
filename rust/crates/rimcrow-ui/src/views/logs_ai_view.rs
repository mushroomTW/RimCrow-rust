//! 遊戲日誌分析（`Player.log`）與 AI 診斷助手視圖。

use crate::state::{ChatRole, UiChatMessage, shared_runtime};
use crate::views::RimCrowApp;
use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::{ActiveTheme as _, Sizable as _, StyledExt as _};
use rimcrow_ai::contracts::{AiProvider, ChatMessage, EndpointMode, ReasoningMode};
use rimcrow_ai::gateway::{AiCallConfig, complete_chat};
use rimcrow_ai::model_capabilities::resolved_max_output_tokens;
use rimcrow_services::network::{ProxyConfig, ProxyMode, build_http_client};

fn dispatch_ai_prompt(this: &mut RimCrowApp, user_prompt: String, cx: &mut Context<RimCrowApp>) {
    if this.state.ai_busy || user_prompt.trim().is_empty() {
        return;
    }
    if this.state.settings.ai.model.trim().is_empty() {
        this.state.ai_messages.push(UiChatMessage::new(
            ChatRole::Assistant,
            "尚未設定 AI 模型名稱，請先至「設定」分頁填寫 Model 與 API Key。",
        ));
        cx.notify();
        return;
    }

    this.state
        .ai_messages
        .push(UiChatMessage::new(ChatRole::User, user_prompt));
    this.state.ai_busy = true;
    this.state.status_message = "AI 思考診斷中...".into();

    let cfg = AiCallConfig {
        provider: AiProvider::from_str_lossy(&this.state.settings.ai.provider),
        base_url: this.state.settings.ai.base_url.clone(),
        api_key: this.state.load_ai_api_key(),
        model: this.state.settings.ai.model.clone(),
        endpoint_mode: EndpointMode::Auto,
        reasoning_mode: ReasoningMode::Auto,
        temperature: this.state.settings.ai.temperature,
        max_output_tokens: Some(resolved_max_output_tokens(
            &this.state.settings.ai.provider,
            &this.state.settings.ai.model,
            &this.state.settings.ai.base_url,
            this.state.settings.ai.max_output_tokens,
        )),
    };
    let proxy_cfg = if this.state.settings.network.use_proxy_on_ai {
        ProxyConfig {
            mode: ProxyMode::from_str_lossy(&this.state.settings.network.proxy_mode),
            custom_url: this.state.settings.network.proxy_url.clone(),
        }
    } else {
        ProxyConfig {
            mode: ProxyMode::Direct,
            custom_url: String::new(),
        }
    };
    let history: Vec<ChatMessage> = this
        .state
        .ai_messages
        .iter()
        .map(|m| ChatMessage {
            role: m.role.as_str().to_string(),
            content: m.content.clone(),
            reasoning_content: None,
            tool_calls: Vec::new(),
            tool_call_id: None,
        })
        .collect();

    cx.notify();
    cx.spawn(async move |weak_this, cx| {
        let res = shared_runtime()
            .spawn(async move {
                let client = build_http_client(&proxy_cfg, 60)
                    .map_err(|e| format!("建立 HTTP 用戶端失敗: {e}"))?;
                complete_chat(&client, &cfg, &history, None)
                    .await
                    .map_err(|e| format!("AI 請求失敗: {e}"))
            })
            .await;
        let _ = weak_this.update(cx, |app, cx| {
            app.state.ai_busy = false;
            match res {
                Ok(Ok((reply, _, _))) => {
                    app.state
                        .ai_messages
                        .push(UiChatMessage::new(ChatRole::Assistant, reply));
                    app.state.status_message = "AI 回覆完成".into();
                }
                Ok(Err(err)) => {
                    app.state
                        .ai_messages
                        .push(UiChatMessage::new(ChatRole::Assistant, err.clone()));
                    app.state.status_message = err;
                }
                Err(e) => {
                    app.state.ai_messages.push(UiChatMessage::new(
                        ChatRole::Assistant,
                        format!("背景任務失敗: {e}"),
                    ));
                    app.state.status_message = "AI 背景任務異常".into();
                }
            }
            cx.notify();
        });
    })
    .detach();
}

pub fn render_logs_ai_view(app: &RimCrowApp, cx: &mut Context<RimCrowApp>) -> impl IntoElement {
    let border = cx.theme().border;
    let secondary = cx.theme().secondary;
    let busy = app.state.ai_busy;
    div()
        .flex()
        .flex_1()
        .gap_3()
        .p_3()
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_col()
                .w_1_2()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(div().font_semibold().child(format!(
                            "Player.log 錯誤分組 ({})",
                            app.state.log_groups.len()
                        )))
                        .child(
                            Button::new("reload-log")
                                .small()
                                .primary()
                                .label("解析日誌")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.reload_player_log();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .id("log-groups-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(app.state.log_groups.iter().take(40).map(|g| {
                            div().text_xs().child(format!(
                                "[{} x{}] {}",
                                g.level.as_str(),
                                g.count,
                                g.signature
                            ))
                        })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .w_1_2()
                .border_1()
                .border_color(border)
                .rounded_md()
                .p_3()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(div().font_semibold().child(format!(
                            "AI 診斷助手（{} / {}）",
                            app.state.settings.ai.provider,
                            if app.state.settings.ai.model.is_empty() {
                                "未指定模型"
                            } else {
                                &app.state.settings.ai.model
                            }
                        )))
                        .child(
                            Button::new("ai-diagnose-now")
                                .small()
                                .label("一鍵診斷日誌與衝突")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let prompt = this.state.build_diagnostic_context_prompt();
                                    dispatch_ai_prompt(this, prompt, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .id("ai-chat-scroll")
                        .flex_1()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(app.state.ai_messages.iter().map(|m| {
                            div()
                                .p_2()
                                .rounded_sm()
                                .bg(secondary)
                                .text_sm()
                                .child(format!("[{}] {}", m.role.as_str(), m.content))
                        })),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&app.modal_inputs.ai_prompt).small()),
                        )
                        .child(
                            Button::new("ai-send")
                                .small()
                                .primary()
                                .label(if busy { "處理中..." } else { "送出" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let text = this
                                        .modal_inputs
                                        .ai_prompt
                                        .read(cx)
                                        .value()
                                        .trim()
                                        .to_string();
                                    if !text.is_empty() {
                                        this.modal_inputs
                                            .ai_prompt
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        dispatch_ai_prompt(this, text, cx);
                                    }
                                })),
                        ),
                ),
        )
}
