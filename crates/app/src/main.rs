//! Youmeng Reader —— Rust + egui MVP 垂直切片。
//!
//! 本机无显示，只能 `cargo build`；`cargo run` 会因无 display 报错，属正常。

#![allow(dead_code)]

mod ui;

use ui::YoumengApp;

fn main() -> anyhow::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([960.0, 720.0])
            .with_min_inner_size([480.0, 360.0])
            .with_title("Youmeng Reader (Rust MVP)"),
        ..Default::default()
    };

    eframe::run_native(
        "Youmeng Reader (Rust MVP)",
        options,
        Box::new(|cc| Ok(Box::new(YoumengApp::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("eframe 启动失败: {e}"))?;
    Ok(())
}
