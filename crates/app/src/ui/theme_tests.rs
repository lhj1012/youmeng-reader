//! 无头 egui 断言：验证 Material 3 样式常量（颜色/圆角/间距/字号）等于 Flutter token。

#[cfg(test)]
mod theme_tests {
    use crate::ui::theme::*;
    use egui::{Color32, Context, TextStyle, Theme};

    #[test]
    fn token_colors_match_flutter_hex() {
        // 直接对照 app_tokens.dart 的十六进制原值。
        assert_eq!(argb_to_color32(tokens::PRIMARY), Color32::from_rgb(0x44, 0xD9, 0xE6));
        assert_eq!(argb_to_color32(tokens::ACCENT), Color32::from_rgb(0xFF, 0xBD, 0x4A));
        assert_eq!(argb_to_color32(tokens::SECONDARY), Color32::from_rgb(0x2E, 0xB3, 0xFF));
        assert_eq!(argb_to_color32(tokens::BACKGROUND), Color32::from_rgb(0x0F, 0x1A, 0x1E));
        assert_eq!(argb_to_color32(tokens::SURFACE), Color32::from_rgb(0x16, 0x26, 0x2B));
        assert_eq!(argb_to_color32(tokens::ON_SURFACE), Color32::from_rgb(0xC9, 0xDD, 0xE3));
        assert_eq!(argb_to_color32(tokens::LIGHT_SURFACE), Color32::WHITE);
        assert_eq!(argb_to_color32(tokens::LIGHT_BACKGROUND), Color32::from_rgb(0xF4, 0xF7, 0xF8));
    }

    #[test]
    fn palette_uses_tokens_directly() {
        let dark = palette(true);
        assert_eq!(dark.primary, argb_to_color32(tokens::PRIMARY));
        assert_eq!(dark.surface, argb_to_color32(tokens::SURFACE));
        assert_eq!(dark.background, argb_to_color32(tokens::BACKGROUND));
        let light = palette(false);
        assert_eq!(light.primary, argb_to_color32(tokens::PRIMARY));
        assert_eq!(light.surface, Color32::WHITE);
    }

    #[test]
    fn geometry_tokens_match_flutter() {
        // Reader/navigation tokens keep M3 geometry; settings controls are intentionally
        // denser (stage15: controlHeight 36) after user feedback that settings were too large.
        assert_eq!(tokens::RADIUS_SMALL, 10.0);
        assert_eq!(tokens::RADIUS_MEDIUM, 14.0);
        assert_eq!(tokens::CONTROL_HEIGHT, 36.0);
        assert_eq!(tokens::AA_CONTROL_HEIGHT, 32.0);
        assert_eq!(tokens::FONT_BUTTON, 13.0);
        assert_eq!(tokens::ICON_SIZE, 22.0);
        // library_page.dart grid params
        assert_eq!(tokens::SHELF_GRID_MAX_EXTENT, 440.0);
        assert_eq!(tokens::SHELF_GRID_MAIN_EXTENT, 140.0);
        assert_eq!(tokens::COVER_WIDTH, 72.0);
        assert_eq!(tokens::DESKTOP_BREAKPOINT, 720.0);
        // reader_chrome.dart
        assert_eq!(tokens::READER_BOTTOM_ITEM_HEIGHT, 62.0);
    }

    #[test]
    fn applied_visuals_carry_token_values() {
        let ctx = Context::default();
        // 处理一帧以便 style 生效。
        let _ = ctx.run(Default::default(), |_| {});
        ctx.set_theme(Theme::Dark);
        apply_material_style(&ctx, Theme::Dark);

        let style = ctx.style();
        let p = palette(true);
        assert_eq!(style.visuals.panel_fill, p.background, "panel_fill 应等于背景 token");
        assert_eq!(style.visuals.window_fill, p.surface, "window_fill 应等于表面 token");
        assert_eq!(
            style.visuals.widgets.inactive.rounding,
            egui::Rounding::same(tokens::RADIUS_SMALL),
            "控件圆角应等于 radiusSmall"
        );
        assert_eq!(
            style.spacing.interact_size.y, tokens::CONTROL_HEIGHT,
            "控件高度应等于 controlHeight"
        );
        // 字号阶梯：Body=bodyMedium(14)、Heading=headlineSmall(24)。
        let body = style.text_styles.get(&TextStyle::Body).unwrap().size;
        let heading = style.text_styles.get(&TextStyle::Heading).unwrap().size;
        assert_eq!(body, 14.0);
        assert_eq!(heading, 24.0);
    }

    #[test]
    fn widgets_render_headless_without_panic() {
        use crate::ui::widgets;
        let ctx = Context::default();
        apply_material_style(&ctx, Theme::Dark);
        let mut flag = true;
        let mut f = 1.5f32;
        let mut sel = 0usize;
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let p = crate::ui::theme::current_palette(ui.ctx());
                widgets::section_label(ui, &p, "分组标题");
                let _ = widgets::list_tile(ui, &p, "📚", "标题", "副标题", true);
                let _ = widgets::card(ui, &p, |ui| {
                    ui.label("卡片内容");
                });
                let _ = widgets::segmented(ui, &p, &["甲", "乙", "丙"], &mut sel);
                let _ = widgets::slider_row(ui, &p, "A", "字号", &mut f, 0.0..=10.0, 0.5, "");
                let _ = widgets::switch_row(ui, &p, "开关", &mut flag);
                let _ = widgets::toggle_row(ui, &p, "🎨", "标题", "副标题", &mut flag);
                let _ = widgets::sidebar_item(ui, &p, "📚", "书架", true);
                let _ = widgets::bottom_nav_item(ui, &p, "📚", "书架", true);
                let _ = widgets::filled_button(ui, &p, "确定");
                let _ = widgets::outlined_button(ui, &p, "取消");
            });
        });
    }

    #[test]
    fn embedded_font_contains_common_chinese_glyphs() {
        use ab_glyph::Font as _;
        let font = ab_glyph::FontArc::try_from_slice(CJK_FONT).expect("内置字体可解析");
        for ch in ['中', '文', '出', '过', '重', '生', '第', '章'] {
            assert!(font.glyph_id(ch).0 != 0, "内置字体缺少常用字：{ch}");
        }
    }

    #[test]
    fn embedded_l3_font_covers_extension_ideographs_and_coexists_with_misans() {
        use ab_glyph::Font as _;
        let normal = ab_glyph::FontArc::try_from_slice(CJK_FONT).expect("MiSans Normal 可解析");
        let l3 = ab_glyph::FontArc::try_from_slice(CJK_FONT_L3).expect("MiSans L3 可解析");
        assert!(l3.glyph_count() > normal.glyph_count(), "L3 是增量字体，字形应更多");
        // 扩展 B 区汉字：MiSans Normal 没有，MiSans L3 提供。
        for ch in ['𠀀', '𠀁', '𠀂'] {
            assert!(l3.glyph_id(ch).0 != 0, "MiSans L3 缺少扩展字 {ch}");
            assert_eq!(normal.glyph_id(ch).0, 0, "MiSans Normal 不应包含扩展字 {ch}");
        }
        // 常用字仍由 MiSans Normal 命中（两者共存，Normal 优先）。
        assert!(normal.glyph_id('中').0 != 0);
    }

    #[test]
    fn font_family_orders_misans_normal_then_l3_fallback() {
        use egui::FontFamily;
        let defs = base_font_definitions();
        let fam = defs.families.get(&FontFamily::Proportional).unwrap();
        let i_n = fam.iter().position(|n| n == "cjk").expect("cjk 家族项存在");
        let i_l3 = fam.iter().position(|n| n == "cjk_l3").expect("cjk_l3 家族项存在");
        assert_eq!(i_l3, i_n + 1, "MiSans L3 应紧跟 MiSans Normal 作为增量回退");
        assert!(defs.font_data.contains_key("cjk_l3"));
        let mono = defs.families.get(&FontFamily::Monospace).unwrap();
        assert!(mono.iter().any(|n| n == "cjk_l3"));
    }

    #[test]
    fn install_font_copies_valid_font_and_rejects_bad_file() {
        let root = std::env::temp_dir().join(format!(
            "youmeng_font_import_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("EmbeddedTest.otf");
        std::fs::write(&src, CJK_FONT).unwrap();
        let imported = install_font(&root, &src).expect("合法字体可导入");
        assert_eq!(imported.name, "EmbeddedTest.otf");
        assert!(!imported.missing_common);
        let copied = root.join("fonts").join("EmbeddedTest.otf");
        assert_eq!(std::fs::read(&copied).unwrap(), CJK_FONT);

        let bad = root.join("bad.ttf");
        std::fs::write(&bad, b"not a font").unwrap();
        assert!(install_font(&root, &bad).is_err());
        assert!(!root.join("fonts").join("bad.ttf").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn install_simhei_when_available_on_windows() {
        let source = std::path::Path::new("C:/Windows/Fonts/simhei.ttf");
        if !source.exists() {
            return;
        }
        let root = std::env::temp_dir().join(format!("youmeng_simhei_test_{}", std::process::id()));
        let imported = install_font(&root, source).expect("simhei 可解析并导入");
        assert_eq!(imported.name, "simhei.ttf");
        assert!(!imported.missing_common, "simhei 应包含出/过等常用字");
        assert!(root.join("fonts").join("simhei.ttf").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
