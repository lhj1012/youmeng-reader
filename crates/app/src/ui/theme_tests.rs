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
        // app_tokens.dart: radiusSmall 10 / radiusMedium 14 / controlHeight 44 / iconSize 22
        assert_eq!(tokens::RADIUS_SMALL, 10.0);
        assert_eq!(tokens::RADIUS_MEDIUM, 14.0);
        assert_eq!(tokens::CONTROL_HEIGHT, 44.0);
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
}
