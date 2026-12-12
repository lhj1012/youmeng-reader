//! TXT 章节扫描 → 目录。
//!
//! 单遍扫描每一行（行间用 UTF-16 码元累计偏移），用一条锚定行首的正则匹配：
//! - `第X章/卷/节/回/部`（X 支持中文数字与阿拉伯数字）
//! - `卷X`
//! - `楔子/序章/序言/前言/后记/尾声/番外/终章`
//!
//! 相邻去重：若两条候选行距 ≤ 3 行且章号相同，只保留第一处（常见于页眉/重复标题）。
//! 偏移一律为 **UTF-16 码元**，与 [`crate::locator::Locator`] 语义一致。

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// 一条扫描出的目录项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TocEntry {
    /// 标题（整行 trim 后文本）。
    pub title: String,
    /// 章首的 UTF-16 码元偏移。
    pub start_char_offset: usize,
    /// 层级：0=卷/部，1=章/节/回/特殊。用于目录树缩进。
    pub level: i64,
}

/// 中文数字 + 阿拉伯数字字符类（`第X章` / `卷X` 中的 X）。
const NUM_CLASS: &str = "0-9〇零一二三四五六七八九十百千万两";

/// 标题行最大字符数；超过则视为正文段落，避免误把“第三章的内容……”当标题。
const MAX_TITLE_CHARS: usize = 50;

fn heading_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let pat = format!(
            r"^(?:第[{NUM_CLASS}]{{1,12}}[章卷节回部]|卷[{NUM_CLASS}]{{1,12}}|楔子|序章|序言|前言|后记|尾声|番外|终章)"
        );
        regex::Regex::new(&pat).expect("章节正则编译失败")
    })
}

/// 依据匹配到的关键字推断层级。
fn level_for(keyword: &str) -> i64 {
    if keyword.ends_with('卷') || keyword.ends_with('部') {
        0
    } else {
        1
    }
}

/// 扫描全文，返回章节列表（按出现顺序）。
pub fn scan_chapters(text: &str) -> Vec<TocEntry> {
    let re = heading_regex();
    let mut out: Vec<TocEntry> = Vec::new();
    let mut offset_units: usize = 0; // 当前行行首的 UTF-16 偏移
    let mut line_no: usize = 0;
    let mut last: Option<(usize, String)> = None; // (line_no, 章号关键字)

    for line in text.split('\n') {
        let trimmed = line.trim();
        if !trimmed.is_empty() && trimmed.chars().count() <= MAX_TITLE_CHARS {
            if let Some(caps) = re.captures(trimmed) {
                let key = caps.get(0).unwrap().as_str().to_string();
                let dup = matches!(&last, Some((ln, k)) if *k == key && line_no - *ln <= 3);
                if !dup {
                    // 行首若含缩进空白，标题起点要算上这些空白码元。
                    let lead_units: usize = line
                        .chars()
                        .take_while(|c| c.is_whitespace())
                        .map(|c| c.len_utf16())
                        .sum();
                    out.push(TocEntry {
                        title: trimmed.to_string(),
                        start_char_offset: offset_units + lead_units,
                        level: level_for(&key),
                    });
                    last = Some((line_no, key));
                }
            }
        }
        offset_units += line.encode_utf16().count() + 1; // +1 表示 '\n'
        line_no += 1;
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_prefix_len(text: &str, byte_idx: usize) -> usize {
        text[..byte_idx].encode_utf16().count()
    }

    #[test]
    fn scans_multiple_chapters_with_correct_offsets() {
        let text = "楔子\n这是一段序。\n第一章 初见\n正文一。\n第二章 再会\n正文二。\n第三章 离别\n正文三。";
        let toc = scan_chapters(text);
        let titles: Vec<&str> = toc.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["楔子", "第一章 初见", "第二章 再会", "第三章 离别"]);
        assert_eq!(toc.len(), 4);

        for e in &toc {
            let b = text.find(&e.title).expect("标题应能定位");
            assert_eq!(e.start_char_offset, utf16_prefix_len(text, b), "标题 {:?} 偏移错误", e.title);
        }
        // 特殊结构（楔子）与章同级。
        assert_eq!(toc[0].level, 1);
        assert_eq!(toc[1].level, 1);
    }

    #[test]
    fn supports_juan_and_sections_and_special_names() {
        let text = "第一卷 风起\n第一章 开始\n第一节 微光\n序章\n番外 一\n终章";
        let toc = scan_chapters(text);
        let titles: Vec<&str> = toc.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["第一卷 风起", "第一章 开始", "第一节 微光", "序章", "番外 一", "终章"]
        );
        assert_eq!(toc[0].level, 0, "卷应为 0 级");
        assert_eq!(toc[1].level, 1);
        assert_eq!(toc[2].level, 1);
    }

    #[test]
    fn arabic_and_chinese_numerals_both_match() {
        let text = "第1章 A\n第2章 B\n第十二章 C\n第一百二十三章 D\n卷5\n第9节 E";
        let toc = scan_chapters(text);
        let titles: Vec<&str> = toc.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["第1章 A", "第2章 B", "第十二章 C", "第一百二十三章 D", "卷5", "第9节 E"]);
    }

    #[test]
    fn dedups_adjacent_same_chapter_within_three_lines() {
        // 同一章号在两行内重复出现（模拟页眉），应只保留第一处。
        let text = "第一章 开端\n正文。\n第一章 开端\n正文继续。";
        let toc = scan_chapters(text);
        let titles: Vec<&str> = toc.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["第一章 开端"]);
    }

    #[test]
    fn does_not_match_long_body_paragraph_starting_with_chapter_word() {
        let long = format!("第三章的内容非常长{}", "啊".repeat(80));
        let text = format!("第一章 正常\n{}", long);
        let toc = scan_chapters(&text);
        // 长段落超长不应被当成标题。
        assert_eq!(toc.len(), 1);
        assert_eq!(toc[0].title, "第一章 正常");
    }

    #[test]
    fn offsets_are_utf16_units_across_emoji() {
        // 含 emoji（代理对）时，偏移必须是 UTF-16 码元而非字节/字符。
        let text = "楔子\n😀😀\n第一章 笑\n正文";
        let toc = scan_chapters(text);
        assert_eq!(toc.len(), 2);
        let e = &toc[1];
        let b = text.find("第一章 笑").unwrap();
        assert_eq!(e.start_char_offset, utf16_prefix_len(text, b));
        // 前缀："楔子\n" (3) + "😀😀\n" (2+2+1=5) = 8 码元。
        assert_eq!(e.start_char_offset, 8);
    }
}
