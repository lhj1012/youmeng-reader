//! 配色方案 `ReaderPaletteId` 与预设色值（ARGB，`0xAARRGGBB`）。

use serde::{Deserialize, Serialize};

/// 配色方案 ID。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReaderPaletteId {
    Custom,
    #[default]
    PaperWhite,
    WarmYellow,
    TealGreen,
    CyanBlue,
    Night,
    InkBlack,
}

/// 一套配色在浅色 / 深色下的正文色与背景色（ARGB u32）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteColors {
    pub light_text: u32,
    pub light_bg: u32,
    pub dark_text: u32,
    pub dark_bg: u32,
}

impl ReaderPaletteId {
    /// 预设配色；`Custom` 无内置色值，返回 `None`（由 preferences 里的自定义色接管）。
    pub fn colors(self) -> Option<PaletteColors> {
        use ReaderPaletteId::*;
        Some(match self {
            Custom => return None,
            PaperWhite => PaletteColors {
                light_text: 0xff1c1b1f,
                light_bg: 0xfffffdf8,
                dark_text: 0xfff4f1ea,
                dark_bg: 0xff242424,
            },
            WarmYellow => PaletteColors {
                light_text: 0xff3b2a1b,
                light_bg: 0xfffff1c2,
                dark_text: 0xfffff1c2,
                dark_bg: 0xff3b2d18,
            },
            TealGreen => PaletteColors {
                light_text: 0xff17362a,
                light_bg: 0xffcbe8d8,
                dark_text: 0xffcbe8d8,
                dark_bg: 0xff16372a,
            },
            CyanBlue => PaletteColors {
                light_text: 0xff17313a,
                light_bg: 0xffc7e7f2,
                dark_text: 0xffc7e7f2,
                dark_bg: 0xff16323c,
            },
            Night => PaletteColors {
                light_text: 0xff303238,
                light_bg: 0xffd9d9d9,
                dark_text: 0xfff0f0f0,
                dark_bg: 0xff4a4a4a,
            },
            InkBlack => PaletteColors {
                light_text: 0xfff2f2f2,
                light_bg: 0xff000000,
                dark_text: 0xfff2f2f2,
                dark_bg: 0xff000000,
            },
        })
    }

    /// 6 个非自定义预设的枚举值，供 UI 下拉框使用。
    pub fn presets() -> [ReaderPaletteId; 6] {
        [
            ReaderPaletteId::PaperWhite,
            ReaderPaletteId::WarmYellow,
            ReaderPaletteId::TealGreen,
            ReaderPaletteId::CyanBlue,
            ReaderPaletteId::Night,
            ReaderPaletteId::InkBlack,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            ReaderPaletteId::Custom => "自定义",
            ReaderPaletteId::PaperWhite => "纸白",
            ReaderPaletteId::WarmYellow => "暖黄",
            ReaderPaletteId::TealGreen => "青绿",
            ReaderPaletteId::CyanBlue => "青蓝",
            ReaderPaletteId::Night => "夜间",
            ReaderPaletteId::InkBlack => "墨黑",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_values_match_spec() {
        let pw = ReaderPaletteId::PaperWhite.colors().unwrap();
        assert_eq!(pw.light_text, 0xff1c1b1f);
        assert_eq!(pw.light_bg, 0xfffffdf8);
        assert_eq!(pw.dark_text, 0xfff4f1ea);
        assert_eq!(pw.dark_bg, 0xff242424);

        let wy = ReaderPaletteId::WarmYellow.colors().unwrap();
        assert_eq!(wy.light_text, 0xff3b2a1b);
        assert_eq!(wy.light_bg, 0xfffff1c2);
        assert_eq!(wy.dark_text, 0xfffff1c2);
        assert_eq!(wy.dark_bg, 0xff3b2d18);

        let tg = ReaderPaletteId::TealGreen.colors().unwrap();
        assert_eq!((tg.light_text, tg.light_bg), (0xff17362a, 0xffcbe8d8));
        assert_eq!((tg.dark_text, tg.dark_bg), (0xffcbe8d8, 0xff16372a));

        let cb = ReaderPaletteId::CyanBlue.colors().unwrap();
        assert_eq!((cb.light_text, cb.light_bg), (0xff17313a, 0xffc7e7f2));
        assert_eq!((cb.dark_text, cb.dark_bg), (0xffc7e7f2, 0xff16323c));

        let ni = ReaderPaletteId::Night.colors().unwrap();
        assert_eq!((ni.light_text, ni.light_bg), (0xff303238, 0xffd9d9d9));
        assert_eq!((ni.dark_text, ni.dark_bg), (0xfff0f0f0, 0xff4a4a4a));

        let ib = ReaderPaletteId::InkBlack.colors().unwrap();
        assert_eq!((ib.light_text, ib.light_bg), (0xfff2f2f2, 0xff000000));
        assert_eq!((ib.dark_text, ib.dark_bg), (0xfff2f2f2, 0xff000000));

        assert!(ReaderPaletteId::Custom.colors().is_none());
        assert_eq!(ReaderPaletteId::default(), ReaderPaletteId::PaperWhite);
    }
}
