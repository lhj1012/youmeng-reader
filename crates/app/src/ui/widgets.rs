//! Material 3 观感组件（egui 自绘）。
//!
//! 这里把 Flutter 侧用到的 Card / ListTile / Switch / Slider / SegmentedButton /
//! 导航项收敛成一组可复用函数，全部读取 `theme::Palette` 的 token 值，
//! 保证配色、圆角、间距与 Flutter 源码一致（数值出处见 theme::tokens）。

use egui::{
    Align, Align2, Color32, FontId, Layout, Rect, Response, RichText, Sense, Stroke, Ui, Vec2,
};

use super::theme::{self, tokens, Palette};

/// Material Card 外框：surface 填充 + outlineVariant(.55) 描边 + radiusMedium 圆角。
pub fn card_frame(p: &Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.outline_variant.gamma_multiply(0.55)))
        .rounding(egui::Rounding::same(tokens::RADIUS_MEDIUM))
        .inner_margin(egui::Margin {
            left: 16.0,
            right: 16.0,
            top: 8.0,
            bottom: 8.0,
        })
}

/// 包裹一段内容为 Material Card。
pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    card_frame(p).show(ui, add)
}

/// Section 小标题：labelLarge（14）/ primary 色，左 4、下 8 内边距（Flutter _MeSectionLabel）。
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(4.0);
    ui.label(
        RichText::new(text)
            .size(tokens::FONT_LABEL_LARGE)
            .strong()
            .color(p.primary),
    );
    ui.add_space(4.0);
}

/// 1px 分隔线（dividerTheme：outlineVariant .7）。
pub fn divider(ui: &mut Ui, p: &Palette) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 6.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [
            egui::pos2(rect.left() + 4.0, y),
            egui::pos2(rect.right() - 4.0, y),
        ],
        Stroke::new(1.0_f32, p.outline_variant.gamma_multiply(0.7)),
    );
}

/// Material ListTile：图标 + 标题 + 副标题 + 右箭头，整行可点击。
/// 返回整行 response（`.clicked()` 表示点按）。
pub fn list_tile(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    subtitle: &str,
    chevron: bool,
) -> Response {
    let height = if subtitle.is_empty() { 56.0 } else { 72.0 };
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = resp.hovered();
    let bg = if hovered {
        p.surface_container_high
    } else {
        p.surface
    };
    ui.painter().rect(
        rect,
        egui::Rounding::same(tokens::RADIUS_MEDIUM),
        bg,
        Stroke::new(1.0_f32, p.outline_variant.gamma_multiply(0.55)),
    );

    let inner = rect.shrink2(egui::vec2(16.0, 0.0));
    let mut row = ui.child_ui(inner, Layout::right_to_left(Align::Center), None);
    if chevron {
        row.label(
            RichText::new("›")
                .size(20.0)
                .color(p.on_surface_variant),
        );
    }
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.label(
                RichText::new(title)
                    .size(tokens::FONT_TITLE_MEDIUM)
                    .color(p.on_surface),
            );
            if !subtitle.is_empty() {
                ui.add_space(1.0);
                ui.label(
                    RichText::new(subtitle)
                        .size(tokens::FONT_BODY_MEDIUM)
                        .color(p.on_surface_variant),
                );
            }
        });
    });
    resp
}

/// 绘制一个独立 Material Switch 到指定矩形，返回是否被点击切换。
fn paint_switch(painter: &egui::Painter, rect: Rect, p: &Palette, on: bool) {
    let r = rect.height() * 0.5;
    let track = if on {
        p.primary
    } else {
        theme::blend_public(p.on_surface_variant, p.surface, 0.6)
    };
    painter.rect_filled(rect, egui::Rounding::same(r), track);
    let knob_r = r - 3.0;
    let cx = if on { rect.right() - r } else { rect.left() + r };
    painter.circle_filled(
        egui::pos2(cx, rect.center().y),
        knob_r,
        if on {
            p.on_primary
        } else {
            theme::blend_public(p.on_surface_variant, p.surface, 0.1)
        },
    );
}

/// Switch 行：图标 + 标题/副标题 + 右侧开关；整行可点击切换。
pub fn toggle_row(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    subtitle: &str,
    value: &mut bool,
) -> bool {
    let height = if subtitle.is_empty() { 56.0 } else { 72.0 };
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(tokens::RADIUS_SMALL),
            p.surface_container_high.gamma_multiply(0.5),
        );
    }
    let inner = rect.shrink2(egui::vec2(4.0, 0.0));
    let mut row = ui.child_ui(inner, Layout::right_to_left(Align::Center), None);
    let (sw_rect, _) = row.allocate_exact_size(Vec2::new(46.0, 26.0), Sense::hover());
    paint_switch(row.painter(), sw_rect, p, *value);
    row.add_space(16.0);
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(title)
                    .size(tokens::FONT_BODY_LARGE)
                    .color(p.on_surface),
            );
            if !subtitle.is_empty() {
                ui.label(
                    RichText::new(subtitle)
                        .size(tokens::FONT_BODY_SMALL)
                        .color(p.on_surface_variant),
                );
            }
        });
    });
    if resp.clicked() {
        *value = !*value;
        return true;
    }
    false
}

/// 紧凑 Switch 行（无图标）：label + 右侧开关，整行可点击。用于设置分组内的布尔项。
pub fn switch_row(ui: &mut Ui, p: &Palette, label: &str, value: &mut bool) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(tokens::RADIUS_SMALL),
            p.surface_container_high.gamma_multiply(0.5),
        );
    }
    let mut row = ui.child_ui(
        rect.shrink2(egui::vec2(4.0, 0.0)),
        Layout::right_to_left(Align::Center),
        None,
    );
    let (sw_rect, _) = row.allocate_exact_size(Vec2::new(46.0, 26.0), Sense::hover());
    paint_switch(row.painter(), sw_rect, p, *value);
    row.add_space(12.0);
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(
            RichText::new(label)
                .size(tokens::FONT_BODY_MEDIUM)
                .color(p.on_surface),
        );
    });
    if resp.clicked() {
        *value = !*value;
        return true;
    }
    false
}

/// Slider 行：图标 + 标签 + 滑杆 + 数值；返回是否变化。
pub fn slider_row(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    suffix: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        ui.add_sized(
            Vec2::new(88.0, 24.0),
            egui::Label::new(
                RichText::new(label)
                    .size(tokens::FONT_BODY_MEDIUM)
                    .color(p.on_surface),
            ),
        );
        let resp = ui.add(
            egui::Slider::new(value, range.clone())
                .step_by(step as f64)
                .show_value(false)
                .trailing_fill(true),
        );
        if resp.changed() {
            changed = true;
        }
        ui.add_sized(
            Vec2::new(56.0, 24.0),
            egui::Label::new(
                RichText::new(format!("{:.1}{}", value, suffix))
                    .size(tokens::FONT_BODY_SMALL)
                    .color(p.on_surface_variant),
            ),
        );
    });
    changed
}

/// SegmentedButton：一排等宽分段，选中段填充 primary；返回是否变化。
pub fn segmented(ui: &mut Ui, p: &Palette, options: &[&str], selected: &mut usize) -> bool {
    let mut changed = false;
    let width = ui.available_width();
    let height = tokens::AA_CONTROL_HEIGHT;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    ui.painter().rect(
        rect,
        egui::Rounding::same(tokens::RADIUS_SMALL),
        p.surface_container,
        Stroke::new(1.0_f32, p.outline_variant),
    );
    let n = options.len().max(1);
    let seg_w = rect.width() / n as f32;
    let group = options.join("\u{1f}");
    for (i, label) in options.iter().enumerate() {
        let seg = Rect::from_min_size(
            egui::pos2(rect.left() + i as f32 * seg_w, rect.top()),
            Vec2::new(seg_w, rect.height()),
        )
        .shrink(2.0);
        let resp = ui.interact(
            seg,
            ui.id().with(("segmented", group.as_str(), i)),
            Sense::click(),
        );
        let on = i == *selected;
        if on {
            ui.painter()
                .rect_filled(seg, egui::Rounding::same(tokens::RADIUS_SMALL - 2.0), p.primary);
        }
        let color = if on { p.on_primary } else { p.on_surface_variant };
        ui.painter().text(
            seg.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(tokens::FONT_LABEL_LARGE),
            color,
        );
        if resp.clicked() && !on {
            *selected = i;
            changed = true;
        }
    }
    changed
}

/// 主色填充按钮（FilledButton）：primary 填充 + onPrimary 文字。
pub fn filled_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let padding = egui::vec2(20.0, 10.0);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_LABEL_LARGE),
        p.on_primary,
    );
    let size = Vec2::new(
        galley.size().x + padding.x * 2.0,
        tokens::CONTROL_HEIGHT.max(galley.size().y + padding.y * 2.0),
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() {
        theme::blend_public(p.primary, Color32::WHITE, 0.12)
    } else {
        p.primary
    };
    ui.painter()
        .rect(rect, egui::Rounding::same(tokens::RADIUS_SMALL), fill, Stroke::NONE);
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(tokens::FONT_LABEL_LARGE), p.on_primary);
    resp
}

/// 描边按钮（OutlinedButton）：透明填充 + outline 描边 + primary 文字。
pub fn outlined_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let padding = egui::vec2(20.0, 10.0);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_LABEL_LARGE),
        p.primary,
    );
    let size = Vec2::new(
        galley.size().x + padding.x * 2.0,
        tokens::CONTROL_HEIGHT.max(galley.size().y + padding.y * 2.0),
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.hovered() {
        p.primary.gamma_multiply(0.08)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        egui::Rounding::same(tokens::RADIUS_SMALL),
        fill,
        Stroke::new(1.0_f32, p.outline),
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(tokens::FONT_LABEL_LARGE), p.primary);
    resp
}

/// 侧栏导航项（ListTile 风格）：高度 48，选中用 secondaryContainer 填充 + 圆角 12。
pub fn sidebar_item(ui: &mut Ui, p: &Palette, icon: &str, label: &str, selected: bool) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::click());
    let fill = if selected {
        p.secondary_container
    } else if resp.hovered() {
        p.primary.gamma_multiply(0.08)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, egui::Rounding::same(12.0), fill);
    let fg = if selected {
        p.on_secondary_container
    } else {
        p.on_surface_variant
    };
    let mut row = ui.child_ui(
        rect.shrink2(egui::vec2(16.0, 0.0)),
        Layout::left_to_right(Align::Center),
        None,
    );
    row.label(RichText::new(icon).size(tokens::ICON_SIZE).color(fg));
    row.add_space(12.0);
    row.label(
        RichText::new(label)
            .size(tokens::FONT_LABEL_LARGE)
            .strong()
            .color(fg),
    );
    resp
}

/// 底部导航项：图标 + label，高 62（reader_chrome 同款），选中高亮 primary。
pub fn bottom_nav_item(ui: &mut Ui, p: &Palette, icon: &str, label: &str, selected: bool) -> Response {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, tokens::READER_BOTTOM_ITEM_HEIGHT), Sense::click());
    let fg = if selected { p.primary } else { p.on_surface_variant };
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(12.0),
            p.primary.gamma_multiply(0.08),
        );
    }
    let mut child = ui.child_ui(rect, Layout::top_down(Align::Center), None);
    child.add_space(10.0);
    child.label(RichText::new(icon).size(tokens::READER_BOTTOM_ICON).color(fg));
    child.add_space(3.0);
    child.label(
        RichText::new(label)
            .size(tokens::FONT_LABEL_SMALL)
            .strong()
            .color(fg),
    );
    resp
}

/// 标题栏按钮：仅图标，返回 response。
pub fn chrome_icon_button(ui: &mut Ui, p: &Palette, icon: &str, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(10.0),
            p.primary.gamma_multiply(0.10),
        );
    }
    let fg = if selected { p.primary } else { p.on_surface };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon,
        FontId::proportional(tokens::ICON_SIZE),
        fg,
    );
    resp
}
