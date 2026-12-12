//! 基于字符数估算的简单分页。
//!
//! 返回的是**每页的 UTF-16 码元区间** `(start, end)`（`end` 为开区间），与
//! [`crate::locator::Locator`] 的偏移语义保持一致。分页按 `char`（Unicode scalar）
//! 逐个累加其 UTF-16 长度，因此**绝不会把 surrogate pair 拆到两页**；单个字符
//! 的 UTF-16 长度即便超过 `chars_per_page` 也会独占一页，保证总能前进、不会死循环。

/// 把 `text` 按每页 `chars_per_page` 个 UTF-16 码元切分为若干页的 `(start, end)` 区间。
///
/// - `chars_per_page` 会被规整到至少 1。
/// - 空文本返回空 `Vec`。
/// - 所有区间首尾相接、覆盖完整文本，且每个边界都落在字符边界上。
pub fn paginate(text: &str, chars_per_page: usize) -> Vec<(usize, usize)> {
    let cap = chars_per_page.max(1);
    let mut pages: Vec<(usize, usize)> = Vec::new();
    if text.is_empty() {
        return pages;
    }

    let mut start_units: usize = 0; // 当前页起始（UTF-16 码元）
    let mut cur_units: usize = 0; // 当前页已累计（UTF-16 码元）

    for ch in text.chars() {
        let clen = ch.len_utf16();
        // 若加入本字符会超出容量，且当前页非空，则先封存当前页。
        if cur_units + clen > cap && cur_units > 0 {
            pages.push((start_units, start_units + cur_units));
            start_units += cur_units;
            cur_units = 0;
        }
        cur_units += clen;
    }
    if cur_units > 0 {
        pages.push((start_units, start_units + cur_units));
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16_len(s: &str) -> usize {
        s.encode_utf16().count()
    }

    /// 校验所有页区间合法、连续、覆盖全文，且边界都落在字符边界上（不劈开 surrogate）。
    fn assert_well_formed(text: &str, pages: &[(usize, usize)], cap: usize) {
        let total = utf16_len(text);
        if text.is_empty() {
            assert!(pages.is_empty());
            return;
        }
        assert_eq!(pages.first().unwrap().0, 0);
        assert_eq!(pages.last().unwrap().1, total);
        let mut prev_end = 0usize;
        for &(s, e) in pages {
            assert_eq!(s, prev_end, "页区间必须连续");
            assert!(e > s, "页必须非空");
            prev_end = e;
            // 尝试把 [s,e) 解码为合法 UTF-16：若不合法说明劈开了 surrogate。
            let units: Vec<u16> = text.encode_utf16().collect();
            let slice = &units[s..e];
            assert!(
                String::from_utf16(slice).is_ok(),
                "页区间 [{s},{e}) 劈开了 surrogate pair"
            );
            let _ = cap;
        }
    }

    #[test]
    fn ascii_pagination() {
        let text = "abcdefghij"; // 10 个码元
        let pages = paginate(text, 3);
        assert_eq!(pages, vec![(0, 3), (3, 6), (6, 9), (9, 10)]);
        assert_well_formed(text, &pages, 3);
    }

    #[test]
    fn exact_fit_single_page() {
        let text = "abcdef";
        let pages = paginate(text, 6);
        assert_eq!(pages, vec![(0, 6)]);
        let pages = paginate(text, 100);
        assert_eq!(pages, vec![(0, 6)]);
    }

    #[test]
    fn empty_text() {
        assert!(paginate("", 10).is_empty());
    }

    #[test]
    fn chinese_pagination() {
        let text = "你好世界你好世界"; // 8 个码元
        let pages = paginate(text, 3);
        assert_eq!(pages, vec![(0, 3), (3, 6), (6, 8)]);
        assert_well_formed(text, &pages, 3);
    }

    #[test]
    fn emoji_never_split_across_pages() {
        // "a😀b😀c" 码元：a(1) 😀(2) b(1) 😀(2) c(1) = 7
        let text = "a😀b😀c";
        assert_eq!(utf16_len(text), 7);
        let pages = paginate(text, 2);
        assert_well_formed(text, &pages, 2);
        // 每个 emoji 必须完整落在某一页内（由 assert_well_formed 的 from_utf16 校验）。
        // 期望切分：(0,1)(1,3)(3,4)(4,6)(6,7)
        assert_eq!(pages, vec![(0, 1), (1, 3), (3, 4), (4, 6), (6, 7)]);
    }

    #[test]
    fn cap_zero_is_treated_as_one() {
        let text = "abc";
        let pages = paginate(text, 0);
        assert_eq!(pages, vec![(0, 1), (1, 2), (2, 3)]);
        assert_well_formed(text, &pages, 1);
    }

    #[test]
    fn covers_full_text_random() {
        let text = "汉字abc😀🙂xyz测试😀end";
        for cap in 1..20 {
            let pages = paginate(text, cap);
            assert_well_formed(text, &pages, cap);
        }
    }
}
