//! `import_probe`：端到端验证 TXT 导入 + 章节扫描。
//!
//! 生成两份约 10 万字的样本（UTF-8 / GB18030 各一），分别走
//! `import_txt_bytes`（编码检测 → 规范化 → 落盘）与 `scan_chapters`，
//! 打印检测编码、normalized 长度、章节数、前 3 章标题与偏移。
//!
//! 运行：`cargo run --example import_probe`

use std::path::PathBuf;

use youmeng_core::import::{import_txt_bytes, scan_chapters, DetectedEncoding};

const CHAPTERS: usize = 12;
const TARGET_CHARS_PER_CHAPTER: usize = 8_500; // 12 章 ≈ 10 万字

fn build_book() -> String {
    let cn_nums = [
        "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二",
    ];
    let names = [
        "初见", "风起", "夜行", "故人", "剑影", "远山", "旧梦", "归途", "灯火", "长歌",
        "破晓", "重逢",
    ];
    let para = "夜色像一块温润的墨玉，缓缓铺在城市上空。窗外的霓虹在一行行文字之间流动，\
                读者的手指停在屏幕边缘，翻过薄薄的一页；远处传来钟声，惊起一树寒鸦。\n";
    let para_chars = para.chars().count();

    let mut s = String::new();
    for c in 0..CHAPTERS {
        s.push_str(&format!("第{}章 {}\n", cn_nums[c], names[c]));
        let mut n = 0usize;
        while n < TARGET_CHARS_PER_CHAPTER {
            s.push_str(para);
            n += para_chars;
        }
        s.push('\n');
    }
    s
}

fn probe(dir: &PathBuf, label: &str, bytes: &[u8], file_name: &str) {
    println!("\n===== {label} =====");
    println!("源文件字节数        : {}", bytes.len());
    let imp = match import_txt_bytes(bytes, file_name, dir) {
        Ok(v) => v,
        Err(e) => {
            println!("导入失败: {e}");
            return;
        }
    };
    let toc = scan_chapters(&imp.normalized_text);
    println!("检测编码            : {}", imp.detected_encoding);
    println!("contentHash         : {}", imp.content_hash);
    println!("normalizedHash      : {}", imp.normalized_hash);
    println!(
        "normalized 长度     : {} 码元 (UTF-16) / {} chars / {} 字节",
        imp.normalized_character_length,
        imp.normalized_text.chars().count(),
        imp.normalized_text.len()
    );
    println!("落盘目录            : {}", imp.output_dir.display());
    println!("章节数              : {}", toc.len());
    println!("前 3 章：");
    for e in toc.iter().take(3) {
        println!(
            "  - [level {}] 偏移 {:<7} 《{}》",
            e.level, e.start_char_offset, e.title
        );
    }
    // 期望：UTF-8 与 GB18030 解码结果一致。
    println!("编码语义校验        : {}", imp.detected_encoding.as_str());
}

fn main() {
    println!("=== youmeng-core import_probe ===");
    let dir = std::env::temp_dir().join("youmeng_import_probe");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create probe dir");

    let book = build_book();
    println!("合成原文字符数      : {} chars", book.chars().count());
    println!("合成原文 UTF-16 码元: {}", book.encode_utf16().count());

    // 1) UTF-8 版本
    let utf8_bytes = book.as_bytes().to_vec();
    probe(&dir, "UTF-8 样本", &utf8_bytes, "probe_utf8.txt");

    // 2) GB18030 版本
    let (gb_bytes, _enc, had_errors) = encoding_rs::GB18030.encode(&book);
    assert!(!had_errors, "样本应可无损编码为 GB18030");
    probe(&dir, "GB18030 样本", gb_bytes.as_ref(), "probe_gb18030.txt");

    // 3) 一致性断言：GB18030 解码后应与 UTF-8 版本 normalized 完全一致。
    let utf8_imp = import_txt_bytes(&utf8_bytes, "probe_utf8.txt", &dir).unwrap();
    let gb_imp = import_txt_bytes(gb_bytes.as_ref(), "probe_gb18030.txt", &dir).unwrap();
    assert_eq!(utf8_imp.detected_encoding, DetectedEncoding::Utf8);
    assert_eq!(gb_imp.detected_encoding, DetectedEncoding::Gb18030);
    assert_eq!(
        utf8_imp.normalized_text, gb_imp.normalized_text,
        "UTF-8 与 GB18030 规范化结果必须一致"
    );
    assert_eq!(
        utf8_imp.normalized_character_length, gb_imp.normalized_character_length
    );
    println!("\n一致性校验通过：UTF-8 与 GB18030 的 normalized 文本与长度完全一致。");
    println!("=== done ===");
}
