//! 排版性能基准：用真实大书测量「打开书籍排版」的耗时构成。
//!
//! 运行：`layout_bench <book.txt> [width] [height] [mode] [indent_em]`
//! - `mode`: `prog`（默认，走 ProgressiveFlat，即打开书籍的真实路径）| `base`（纯整形基线）
//! - `indent_em`: 首行缩进（字符宽度倍数），默认 0
//!
//! 注意：egui 的 galley 有缓存，**同一进程内第二次整形会命中缓存**。要测冷启动
//! 成本请每次只跑一种 mode。

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::LayoutJob;
use egui::Context;
use youmeng_app::ui::{paging, theme};
use youmeng_core::settings::ReaderPreferences;

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: layout_bench <book.txt> [width] [height] [prog|base] [indent_em]");
    let width: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(760.0);
    let height: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(900.0);
    let mode = args.next().unwrap_or_else(|| "prog".to_string());
    let indent_em: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);

    let text = std::fs::read_to_string(&path).expect("read book text");
    let chars = text.chars().count();
    let units = text.encode_utf16().count();
    let paras = text.split('\n').count();
    println!(
        "text: {} bytes, {} chars, {} utf16 units, {} paragraphs",
        text.len(),
        chars,
        units,
        paras
    );

    let ctx: Context = Context::default();
    let _ = ctx.run(Default::default(), |_| {});
    theme::install_cjk_fonts(&ctx);
    let _ = ctx.run(Default::default(), |_| {});

    let mut prefs = ReaderPreferences::default();
    prefs.first_line_indent = indent_em;
    let cfg = paging::PageConfig::from_prefs(&prefs, width, height);
    println!(
        "cfg: w={:.0} h={:.0} font={:.1} line_px={:.1} usable_w={:.1} indent={:.1} mode={}",
        cfg.page_width,
        cfg.page_height,
        cfg.font_size,
        cfg.line_px(),
        cfg.usable_width(),
        cfg.first_line_indent,
        mode
    );

    match mode.as_str() {
        "open" => {
            // 打开书籍的前置成本（不含排版）：UTF-16 转换 / UTF-8 重建 / 章节扫描 / 会话构造。
            let t = Instant::now();
            let units: Vec<u16> = text.encode_utf16().collect();
            println!("[open] encode_utf16: {:?} ({} units)", t.elapsed(), units.len());
            let t = Instant::now();
            let back = String::from_utf16_lossy(&units);
            println!("[open] from_utf16_lossy: {:?} ({} bytes)", t.elapsed(), back.len());
            let t = Instant::now();
            let toc = youmeng_core::import::toc_scan::scan_chapters(&back);
            println!("[open] scan_chapters: {:?} ({} entries)", t.elapsed(), toc.len());
            let t = Instant::now();
            let sess = youmeng_app::ui::ReaderSession::new(0, "bench".into(), text.clone(), 0);
            println!("[open] ReaderSession::new: {:?} ({} chapters)", t.elapsed(), sess.toc.len());
            let t = Instant::now();
            let u2 = sess.text_utf8();
            println!("[open] session.text_utf8: {:?} ({} bytes)", t.elapsed(), u2.len());
        }
        "slice" => {
            // 冷启动下的 8ms 时间片循环：只统计 CPU（不含帧间等待）。
            let arc = Arc::new(text);
            let t = Instant::now();
            let mut b = paging::ProgressiveFlat::new(Arc::clone(&arc), &cfg, &[], &[]);
            let mut slices = 0usize;
            loop {
                slices += 1;
                if b.step(&ctx, Duration::from_millis(8)) {
                    break;
                }
                if slices > 5_000_000 {
                    panic!("progressive layout did not terminate");
                }
            }
            println!("[slices] 8ms budget: {:?} CPU over {} slices", t.elapsed(), slices);
        }
        "base" => {
            let tf = cfg.text_format(egui::Color32::WHITE);
            let t = Instant::now();
            let mut rows = 0usize;
            for p in text.split('\n') {
                let mut job = LayoutJob::default();
                job.wrap.max_width = cfg.usable_width();
                job.append(p, 0.0, tf.clone());
                let g = ctx.fonts(|f| f.layout_job(job));
                rows += g.rows.len();
            }
            println!("[baseline] single shaping pass: {:?} -> {} rows", t.elapsed(), rows);
        }
        _ => {
            let arc = Arc::new(text);
            let t = Instant::now();
            let mut b = paging::ProgressiveFlat::new(Arc::clone(&arc), &cfg, &[], &[]);
            let mut steps = 0usize;
            while !b.step(&ctx, Duration::from_secs(3600)) {
                steps += 1;
                if steps > 5_000_000 {
                    panic!("progressive layout did not terminate");
                }
            }
            let flat = b.finish();
            let full = t.elapsed();
            println!("[progressive] full layout: {:?} -> {} rows ({} steps)", full, flat.len(), steps);
            println!(
                "[rate] {:.0} kchars/s",
                chars as f64 / full.as_secs_f64().max(1e-9) / 1000.0
            );
            let doc = paging::partition_flat(flat, units, cfg.usable_height(), cfg.line_px());
            println!("[partition] {} pages, {} elements", doc.pages.len(), doc.elements.len());
        }
    }
}
