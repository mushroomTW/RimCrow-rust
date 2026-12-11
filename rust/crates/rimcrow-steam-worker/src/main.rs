//! Steamworks 獨立 Worker：以子行程執行工坊訂閱 / 取消訂閱 / 下載（對應原版 `run_steam_worker`）。
//!
//! 以獨立程序執行，避免主程式載入 `steam_api` 或在 Steam 上顯示為「遊玩中」。
//! 用法：`rimcrow-steam-worker <subscribe|unsubscribe|download|subscribed> [id,id,...]`
//! 成功時 stdout 輸出以 `SUCCESS` 開頭的行；`subscribed` 另輸出 `SUBSCRIBED:<id,...>`。

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use steamworks::{Client, PublishedFileId};

const RIMWORLD_APP_ID: u32 = 294100;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let action = args.first().map(String::as_str).unwrap_or("");
    let ids: Vec<u64> = args
        .get(1)
        .map(|p| {
            p.split(',')
                .filter_map(|x| x.trim().parse::<u64>().ok())
                .collect()
        })
        .unwrap_or_default();

    let client = match Client::init_app(RIMWORLD_APP_ID) {
        Ok(c) => c,
        Err(e) => {
            println!("ERROR: Steam API 初始化失敗：{e:?}");
            std::process::exit(2);
        }
    };
    let ugc = client.ugc();

    if action == "subscribed" {
        let items: Vec<String> = ugc
            .subscribed_items(false)
            .into_iter()
            .map(|id| id.0.to_string())
            .collect();
        println!("SUBSCRIBED:{}", items.join(","));
        println!("SUCCESS: subscribed");
        return;
    }
    if ids.is_empty() {
        println!("ERROR: 缺少有效的工坊 ID");
        std::process::exit(2);
    }

    let completed = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicUsize::new(0));
    for &id in &ids {
        let file = PublishedFileId(id);
        let done = completed.clone();
        let fail = failed.clone();
        let cb = move |res: Result<(), steamworks::SteamError>| {
            if res.is_err() {
                fail.fetch_add(1, Ordering::Relaxed);
            }
            done.fetch_add(1, Ordering::Relaxed);
        };
        match action {
            "subscribe" => ugc.subscribe_item(file, cb),
            "unsubscribe" => ugc.unsubscribe_item(file, cb),
            "download" => {
                if !ugc.download_item(file, true) {
                    failed.fetch_add(1, Ordering::Relaxed);
                }
                completed.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                println!("ERROR: 未知 Steam 工坊操作：{action}");
                std::process::exit(2);
            }
        }
    }
    println!("SUCCESS: {action} request sent for {} items", ids.len());

    // 等待回調：每項 0.5 秒，總時間 2～15 秒（同原版）
    let timeout = Duration::from_secs_f64((ids.len() as f64 * 0.5).clamp(2.0, 15.0));
    let start = Instant::now();
    while completed.load(Ordering::Relaxed) < ids.len() && start.elapsed() < timeout {
        client.run_callbacks();
        std::thread::sleep(Duration::from_millis(100));
    }
    // 退出前多給 Steam 用戶端 0.5 秒處理 IPC
    std::thread::sleep(Duration::from_millis(500));
    client.run_callbacks();
    println!(
        "RESULT: completed={} failed={}",
        completed.load(Ordering::Relaxed),
        failed.load(Ordering::Relaxed)
    );
}
