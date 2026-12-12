//! 当前书全文子串搜索（返回命中位置 + 片段，供阅读页跳转）。
//!
//! 匹配按 **字符** 逐个比较，ASCII 字母忽略大小写，中文等直接相等比较。
//! 命中位置同时给出 UTF-16 码元偏移（用于分页跳转）与字节偏移。

/// 一条搜索命中。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    /// 命中起点字节偏移。
    pub byte_offset: usize,
    /// 命中起点 UTF-16 码元偏移（用于 `Locator`）。
    pub start_char_offset: usize,
    /// 命中长度（UTF-16 码元）。
    pub match_char_len: usize,
    /// 上下文片段（含首尾省略号）。
    pub snippet: String,
}

fn chars_eq_fold(a: char, b: char) -> bool {
    a == b || a.to_ascii_lowercase() == b.to_ascii_lowercase()
}

/// 在 `text` 中查找 `query` 的全部不重叠命中，最多返回 `max_hits` 条。
pub fn search_text(text: &str, query: &str, max_hits: usize) -> Vec<SearchHit> {
    let q: Vec<char> = query.chars().collect();
    if q.is_empty() || max_hits == 0 {
        return Vec::new();
    }
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let m = q.len();

    // 字符索引 -> (字节偏移, UTF-16 偏移) 前缀表。
    let mut byte_at: Vec<usize> = Vec::with_capacity(n + 1);
    let mut units_at: Vec<usize> = Vec::with_capacity(n + 1);
    let mut byte_cursor = 0usize;
    let mut unit_cursor = 0usize;
    for c in &chars {
        byte_at.push(byte_cursor);
        units_at.push(unit_cursor);
        byte_cursor += c.len_utf8();
        unit_cursor += c.len_utf16();
    }
    byte_at.push(byte_cursor);
    units_at.push(unit_cursor);

    let mut hits = Vec::new();
    let mut i = 0usize;
    while i + m <= n {
        let mut matched = true;
        for j in 0..m {
            if !chars_eq_fold(chars[i + j], q[j]) {
                matched = false;
                break;
            }
        }
        if matched {
            let ctx = 20usize;
            let s = i.saturating_sub(ctx);
            let e = (i + m + ctx).min(n);
            let mut snippet = String::new();
            if s > 0 {
                snippet.push('…');
            }
            snippet.extend(&chars[s..e]);
            if e < n {
                snippet.push('…');
            }
            let match_char_len = chars[i..i + m].iter().map(|c| c.len_utf16()).sum();
            hits.push(SearchHit {
                byte_offset: byte_at[i],
                start_char_offset: units_at[i],
                match_char_len,
                snippet,
            });
            if hits.len() >= max_hits {
                break;
            }
            i += m; // 不重叠
        } else {
            i += 1;
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_prefix(text: &str, byte_idx: usize) -> usize {
        text[..byte_idx].encode_utf16().count()
    }

    #[test]
    fn finds_all_occurrences_with_utf16_offsets() {
        let text = "江湖路远，江湖再见。又是一段江湖。";
        let hits = search_text(text, "江湖", 10);
        assert_eq!(hits.len(), 3);
        for h in &hits {
            assert_eq!(h.start_char_offset, utf16_prefix(text, h.byte_offset));
            assert_eq!(h.match_char_len, 2);
        }
    }

    #[test]
    fn ascii_case_insensitive() {
        let text = "Hello world, HELLO Rust, hello!";
        let hits = search_text(text, "hello", 10);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn respects_max_hits() {
        let text = "a a a a a a";
        let hits = search_text(text, "a", 3);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn empty_query_yields_nothing() {
        assert!(search_text("abc", "", 10).is_empty());
    }

    #[test]
    fn offsets_correct_across_emoji() {
        let text = "😀江湖😀江湖";
        let hits = search_text(text, "江湖", 10);
        assert_eq!(hits.len(), 2);
        // 第一个"江湖"出现在 emoji 之后：UTF-16 偏移 = 2。
        assert_eq!(hits[0].start_char_offset, 2);
        // 第二个：😀(2) + 江湖(2) + 😀(2) = 6。
        assert_eq!(hits[1].start_char_offset, 6);
    }
}
