//! `mem_probe`：纯核心逻辑（不含 GUI）的内存对照实验。
//!
//! 流程：
//! 1. 生成一本 **50 万字符** 的合成 TXT 并落盘；
//! 2. 从磁盘读回（`读入`），记录加载后 RSS；
//! 3. 构造 `ReaderPreferences`、按每页 800 码元调用 `paginate` 分页，记录分页后 RSS；
//! 4. 打印 `/proc/self/status` 的 VmSize / VmHWM / VmRSS。
//!
//! 运行：`cargo run --example mem_probe -p youmeng-core --release`

use std::io::Write;

use youmeng_core::paginate::paginate;
use youmeng_core::settings::ReaderPreferences;

const TARGET_CHARS: usize = 500_000;
const CHARS_PER_PAGE: usize = 800;

fn status_kb(key: &str) -> u64 {
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for line in s.lines() {
            if let Some(rest) = line.strip_prefix(key) {
                let val = rest.trim().split_whitespace().next().unwrap_or("0");
                return val.parse::<u64>().unwrap_or(0);
            }
        }
    }
    0
}

fn print_mem(label: &str) {
    let rss = status_kb("VmRSS:");
    let hwm = status_kb("VmHWM:");
    let size = status_kb("VmSize:");
    println!(
        "[mem] {label:<18} VmRSS={rss:>7} KiB ({:.2} MiB)  VmHWM={hwm:>7} KiB  VmSize={size:>7} KiB",
        rss as f64 / 1024.0
    );
}

fn main() {
    println!("=== youmeng-core mem_probe ===");
    print_mem("baseline");

    // 1) 合成 50 万字符文本（中文正文，按字符数精确截断）。
    let seed = "夜色像一块温润的墨玉，缓缓铺在城市上空。窗外的霓虹在一行行文字之间流动，读者的手指停在屏幕边缘，翻过薄薄的一页。\n";
    let seed_chars = seed.chars().count();
    let reps = TARGET_CHARS / seed_chars + 1;
    let mut built = String::with_capacity(seed.len() * reps);
    let mut n = 0usize;
    while n < TARGET_CHARS {
        built.push_str(seed);
        n += seed_chars;
    }
    let synth: String = built.chars().take(TARGET_CHARS).collect();
    drop(built);
    debug_assert_eq!(synth.chars().count(), TARGET_CHARS);
    let _synth_utf16 = synth.encode_utf16().count();

    let sample_path = std::env::temp_dir().join("youmeng_mem_probe_sample.txt");
    {
        let mut f = std::fs::File::create(&sample_path).expect("create sample");
        f.write_all(synth.as_bytes()).expect("write sample");
    }
    drop(synth);
    print_mem("after_generate");

    // 2) 从磁盘读回全文。
    let text = std::fs::read_to_string(&sample_path).expect("read sample");
    let total_chars = text.chars().count();
    let total_utf16 = text.encode_utf16().count();
    let bytes = text.len();
    print_mem("after_load");

    // 3) 构造默认偏好 + 分页。
    let prefs = ReaderPreferences::default();
    let pages = paginate(&text, CHARS_PER_PAGE);
    let page_count = pages.len();
    // 模拟按当前页索引取第 1 页文本（仅切片，不复制全部）。
    let first_page_units: usize = pages.first().map(|(s, e)| e - s).unwrap_or(0);
    print_mem("after_paginate");

    println!("--- 统计 ---");
    println!("文件路径         : {}", sample_path.display());
    println!("合成目标字符数   : {TARGET_CHARS}");
    println!("实际字符数(chars): {total_chars}");
    println!("UTF-16 码元数    : {total_utf16}");
    println!("UTF-8 字节数     : {bytes}");
    println!("字号/行距        : {} / {}", prefs.font_size, prefs.line_height);
    println!("每页码元容量     : {CHARS_PER_PAGE}");
    println!("页数             : {page_count}");
    println!("首页码元数       : {first_page_units}");
    println!(
        "平均每页码元     : {:.1}",
        total_utf16 as f64 / page_count.max(1) as f64
    );

    println!("--- /proc/self/status (VmSize/VmHWM/VmRSS) ---");
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if line.starts_with("VmSize:")
                || line.starts_with("VmHWM:")
                || line.starts_with("VmRSS:")
                || line.starts_with("VmPeak:")
            {
                println!("{line}");
            }
        }
    }
    println!("=== done ===");
}
