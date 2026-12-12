//! `Locator`：位置以 **UTF-16 码元偏移** 表示（不是 UTF-8 byte，也不是 Unicode scalar）。
//!
//! Flutter 端 `TextEditingController`/`String.length` 均以 UTF-16 码元计数，为与既有
//! 阅读器数据对齐，这里沿用同一语义。`clamp_to` 做数值裁剪；`snap_to_boundary`
//! 在裁剪基础上修正 surrogate pair：若 offset 指向一个 low surrogate 且前一码元是
//! high surrogate，则前移一码元，保证落在完整字符边界上。

/// 一个阅读位置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Locator {
    /// UTF-16 码元偏移。
    pub absolute_char_offset: usize,
}

fn is_high_surrogate(u: u16) -> bool {
    (0xD800..=0xDBFF).contains(&u)
}

fn is_low_surrogate(u: u16) -> bool {
    (0xDC00..=0xDFFF).contains(&u)
}

impl Locator {
    pub fn new(absolute_char_offset: usize) -> Self {
        Self {
            absolute_char_offset,
        }
    }

    /// 将偏移裁剪到 `[0, len]`。`len` 为 UTF-16 码元总数。
    pub fn clamp_to(&mut self, len: usize) {
        if self.absolute_char_offset > len {
            self.absolute_char_offset = len;
        }
    }

    /// 在裁剪到 `units.len()` 的基础之上，若偏移落在 surrogate pair 中间则前移一码元。
    /// `units` 为整段文本的 UTF-16 码元序列。
    pub fn snap_to_boundary(&mut self, units: &[u16]) {
        let len = units.len();
        self.clamp_to(len);
        let off = self.absolute_char_offset;
        if off > 0 && off < len {
            let prev = units[off - 1];
            let cur = units[off];
            if is_high_surrogate(prev) && is_low_surrogate(cur) {
                self.absolute_char_offset = off - 1;
            }
        }
    }

    /// 便捷方法：直接对 `&str` 做边界修正。
    pub fn snap_to_str(&mut self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        self.snap_to_boundary(&units);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_clamp() {
        let mut l = Locator::new(2);
        l.clamp_to(3);
        assert_eq!(l.absolute_char_offset, 2);
        l.clamp_to(1);
        assert_eq!(l.absolute_char_offset, 1);
        let mut l = Locator::new(999);
        l.clamp_to(3);
        assert_eq!(l.absolute_char_offset, 3);
    }

    #[test]
    fn chinese_counts_one_unit_each() {
        // "你好世界" 每个汉字 1 个 UTF-16 码元，共 4。
        let text = "你好世界";
        assert_eq!(text.encode_utf16().count(), 4);
        let mut l = Locator::new(2);
        l.snap_to_str(text);
        assert_eq!(l.absolute_char_offset, 2); // 正好在"世"前，合法边界
        let mut l = Locator::new(10);
        l.snap_to_str(text);
        assert_eq!(l.absolute_char_offset, 4); // clamp 到末尾
    }

    #[test]
    fn emoji_surrogate_pair_is_snapped() {
        // "a😀b" 的 UTF-16 码元：'a'(0), high(1), low(2), 'b'(3) —— 共 4 个。
        let text = "a😀b";
        let units: Vec<u16> = text.encode_utf16().collect();
        assert_eq!(units.len(), 4);
        assert!(is_high_surrogate(units[1]));
        assert!(is_low_surrogate(units[2]));

        // offset = 2 指向 low surrogate，应前移到 1（high surrogate 前）。
        let mut l = Locator::new(2);
        l.snap_to_boundary(&units);
        assert_eq!(l.absolute_char_offset, 1);

        // offset = 1 / 3 已是合法边界，不变。
        let mut l = Locator::new(1);
        l.snap_to_boundary(&units);
        assert_eq!(l.absolute_char_offset, 1);
        let mut l = Locator::new(3);
        l.snap_to_boundary(&units);
        assert_eq!(l.absolute_char_offset, 3);
    }
}
