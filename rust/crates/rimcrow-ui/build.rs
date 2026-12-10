//! Windows 下將 RimCrow 圖示嵌入 exe（資源 ID 1，GPUI 亦以此作為視窗圖示）。

fn main() {
    println!("cargo:rerun-if-changed=assets/rimcrow.rc");
    println!("cargo:rerun-if-changed=assets/rimcrow.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/rimcrow.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("嵌入 Windows 圖示資源失敗");
    }
}
