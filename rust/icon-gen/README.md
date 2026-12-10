# icon-gen

由專案根目錄的原版 `icon.svg` 產生 Rust 色系的 RimCrow 圖示：

- `crates/rimcrow-ui/assets/rimcrow.svg`：替換配色後的 SVG。
- `crates/rimcrow-ui/assets/rimcrow.ico`：16–256 px 多尺寸 ICO，由 `rimcrow-ui/build.rs` 嵌入 exe（資源 ID 1，GPUI 亦用作視窗圖示）。

要調整配色請改 `src/main.rs` 的 `PALETTE`，再於 `rust/` 目錄執行：

```bash
cargo run --release --manifest-path icon-gen/Cargo.toml
```
