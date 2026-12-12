//! 可取消、可回報進度的背景長任務（SteamCMD、Git / zip 安裝、貼圖處理等共用）。

use crate::state::shared_runtime;
use crate::views::RimCrowApp;
use gpui::Context;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 背景任務可用的進度與取消控制。
#[derive(Clone)]
pub struct JobCtx {
    progress: Arc<Mutex<String>>,
    pub cancel: Arc<AtomicBool>,
}

impl JobCtx {
    pub fn report(&self, msg: impl Into<String>) {
        if let Ok(mut p) = self.progress.lock() {
            *p = msg.into();
        }
    }
}

/// 在背景執行阻塞任務；期間每 400ms 把進度寫到狀態列，完成後可選擇重新掃描模組。
/// 同一時間只允許一個長任務。
pub fn run_job<F>(
    this: &mut RimCrowApp,
    label: &str,
    rescan: bool,
    cx: &mut Context<RimCrowApp>,
    job: F,
) where
    F: FnOnce(JobCtx) -> Result<String, String> + Send + 'static,
{
    if this.state.task_cancel.is_some() {
        this.state.status_message = "已有背景任務執行中，請等待完成或取消".into();
        cx.notify();
        return;
    }
    let ctx = JobCtx {
        progress: Arc::new(Mutex::new(format!("{label}：準備中..."))),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    this.state.task_cancel = Some(ctx.cancel.clone());
    this.state.status_message = format!("{label}：準備中...");
    cx.notify();

    let label = label.to_string();
    let progress = ctx.progress.clone();
    cx.spawn(async move |weak_this, cx| {
        let handle = shared_runtime().spawn_blocking(move || job(ctx));
        while !handle.is_finished() {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let msg = progress.lock().map(|p| p.clone()).unwrap_or_default();
            let _ = weak_this.update(cx, |app, cx| {
                app.state.status_message = msg;
                cx.notify();
            });
        }
        let res = handle.await;
        let _ = weak_this.update(cx, |app, cx| {
            app.state.task_cancel = None;
            app.state.reload_remote_sources();
            app.state.reload_user_meta();
            app.state.reload_mirror_catalog();
            app.state.reload_texture_history();
            let msg = match res {
                Ok(Ok(summary)) => format!("{label}完成：{summary}"),
                Ok(Err(e)) => format!("{label}失敗：{e}"),
                Err(e) => format!("{label}背景任務失敗：{e}"),
            };
            if rescan {
                app.state.scan_mods();
            }
            app.state.status_message = msg;
            cx.notify();
        });
    })
    .detach();
}

/// 取消目前的背景任務。
pub fn cancel_job(this: &mut RimCrowApp) {
    if let Some(c) = &this.state.task_cancel {
        c.store(true, Ordering::Relaxed);
        this.state.status_message = "正在取消背景任務...".into();
    }
}
