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
            left: 12.0,
            right: 12.0,
            top: 6.0,
            bottom: 6.0,
        })
}

/// 包裹一段内容为 Material Card。
pub fn card<R>(ui: &mut Ui, p: &Palette, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    card_frame(p).show(ui, add)
}

/// Section 小标题：labelLarge（14）/ primary 色，左 4、下 8 内边距（Flutter _MeSectionLabel）。
pub fn section_label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text)
            .size(tokens::FONT_SETTINGS_BODY)
            .strong()
            .color(p.primary),
    );
    ui.add_space(2.0);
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
    let height = if subtitle.is_empty() { 48.0 } else { 64.0 };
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
        if is_vector_icon(icon) {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            paint_icon(ui.painter(), icon, ir.center(), 24.0, p.on_surface_variant);
        } else {
            ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        }
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.add_space(2.0);
            ui.label(
                RichText::new(title)
                    .size(15.0)
                    .color(p.on_surface),
            );
            if !subtitle.is_empty() {
                ui.add_space(1.0);
                ui.label(
                    RichText::new(subtitle)
                        .size(tokens::FONT_SETTINGS_BODY)
                        .color(p.on_surface_variant),
                );
            }
        });
    });
    resp
}

/// xaocen 底部弹层的 Material ListTile：无边框、无卡片底色，hover 为 onSurface 8%。
/// leading 24px 单色矢量 + 16 gap + titleMedium 标题 / bodyMedium 副标题；右侧可选 ›。
pub fn list_tile_flat(
    ui: &mut Ui,
    p: &Palette,
    icon: &str,
    title: &str,
    subtitle: &str,
    chevron: bool,
) -> Response {
    let height = if subtitle.is_empty() { 48.0 } else { 64.0 };
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(12.0),
            p.on_surface.gamma_multiply(0.08),
        );
    }
    let inner = rect.shrink2(egui::vec2(16.0, 0.0));
    let mut row = ui.child_ui(inner, Layout::right_to_left(Align::Center), None);
    if chevron {
        row.label(RichText::new("›").size(20.0).color(p.on_surface_variant));
    }
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let (ir, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
        paint_icon(ui.painter(), icon, ir.center(), 24.0, p.on_surface_variant);
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(title)
                    .size(15.0)
                    .color(p.on_surface),
            );
            if !subtitle.is_empty() {
                ui.label(
                    RichText::new(subtitle)
                        .size(tokens::FONT_SETTINGS_BODY)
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
    let height = if subtitle.is_empty() { 48.0 } else { 64.0 };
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
    let (sw_rect, _) = row.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::hover());
    paint_switch(row.painter(), sw_rect, p, *value);
    row.add_space(16.0);
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        if is_vector_icon(icon) {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            paint_icon(ui.painter(), icon, ir.center(), 24.0, p.on_surface_variant);
        } else {
            ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        }
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.label(
                RichText::new(title)
                    .size(14.0)
                    .color(p.on_surface),
            );
            if !subtitle.is_empty() {
                ui.label(
                    RichText::new(subtitle)
                        .size(tokens::FONT_SETTINGS_SMALL)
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
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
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
    let (sw_rect, _) = row.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::hover());
    paint_switch(row.painter(), sw_rect, p, *value);
    row.add_space(12.0);
    row.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.label(
            RichText::new(label)
                .size(tokens::FONT_SETTINGS_BODY)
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
    let lo = *range.start();
    let hi = *range.end();
    let can_dec = *value > lo + f32::EPSILON;
    let can_inc = *value < hi - f32::EPSILON;
    let value_text = format!("{:.1}{}", value, suffix);
    // 窄窗（卡片内可用宽度不足）时改为两行：
    // 第一行「名称 ………… 当前值」，第二行「− 滑杆 ＋」。
    // 宽屏维持 xaocen 的一行布局。这样不会因固定列宽把弹层撑出窗口外。
    let compact = ui.available_width() < 430.0;
    if compact {
        ui.horizontal(|ui| {
            if is_vector_icon(icon) && !icon.is_empty() {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                paint_icon(ui.painter(), icon, ir.center(), 22.0, p.on_surface_variant);
            } else if !icon.is_empty() {
                ui.label(RichText::new(icon).size(18.0).color(p.on_surface_variant));
            }
            ui.add(
                egui::Label::new(
                    RichText::new(label)
                        .size(tokens::FONT_SETTINGS_BODY)
                        .color(p.on_surface),
                )
                .truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(&value_text)
                        .size(tokens::FONT_SETTINGS_SMALL)
                        .color(p.on_surface_variant),
                );
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let avail = ui.available_width();
            let slider_w = (avail - 28.0 * 2.0 - 6.0 * 2.0).max(48.0);
            let dec = ui
                .add_enabled(
                    can_dec,
                    egui::Button::new(RichText::new("−").size(18.0).color(p.on_surface))
                        .min_size(Vec2::new(28.0, 28.0)),
                )
                .on_hover_text("减小");
            if dec.clicked() {
                *value = (*value - step).clamp(lo, hi);
                changed = true;
            }
            let resp = ui.add_sized(
                Vec2::new(slider_w, 28.0),
                egui::Slider::new(value, range.clone())
                    .step_by(step as f64)
                    .show_value(false)
                    .trailing_fill(true),
            );
            if resp.changed() {
                changed = true;
            }
            let inc = ui
                .add_enabled(
                    can_inc,
                    egui::Button::new(RichText::new("＋").size(15.0).color(p.on_surface))
                        .min_size(Vec2::new(28.0, 28.0)),
                )
                .on_hover_text("增大");
            if inc.clicked() {
                *value = (*value + step).clamp(lo, hi);
                changed = true;
            }
        });
        return changed;
    }
    ui.horizontal(|ui| {
        if is_vector_icon(icon) {
            let (ir, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
            paint_icon(ui.painter(), icon, ir.center(), 24.0, p.on_surface_variant);
        } else {
            ui.label(RichText::new(icon).size(tokens::ICON_SIZE).color(p.on_surface_variant));
        }
        ui.add_sized(
            Vec2::new(88.0, 24.0),
            egui::Label::new(
                RichText::new(label)
                    .size(tokens::FONT_SETTINGS_BODY)
                    .color(p.on_surface),
            ),
        );
        // 滑条太灵敏时用两侧的「− / ＋」精确步进（与滑块同步，单步 = step）。
        let dec = ui
            .add_enabled(
                can_dec,
                egui::Button::new(RichText::new("−").size(18.0).color(p.on_surface))
                    .min_size(Vec2::new(28.0, 24.0)),
            )
            .on_hover_text("减小");
        if dec.clicked() {
            *value = (*value - step).clamp(lo, hi);
            changed = true;
        }
        let resp = ui.add(
            egui::Slider::new(value, range.clone())
                .step_by(step as f64)
                .show_value(false)
                .trailing_fill(true),
        );
        if resp.changed() {
            changed = true;
        }
        let inc = ui
            .add_enabled(
                can_inc,
                egui::Button::new(RichText::new("＋").size(15.0).color(p.on_surface))
                    .min_size(Vec2::new(28.0, 24.0)),
            )
            .on_hover_text("增大");
        if inc.clicked() {
            *value = (*value + step).clamp(lo, hi);
            changed = true;
        }
        ui.add_sized(
            Vec2::new(56.0, 24.0),
            egui::Label::new(
                RichText::new(&value_text)
                    .size(tokens::FONT_SETTINGS_SMALL)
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
            FontId::proportional(tokens::FONT_BUTTON),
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
    let padding = egui::vec2(16.0, 6.0);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_BUTTON),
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
    // Material 3 FilledButton 默认 stadium 形状（高 40 → 圆角 20）。
    ui.painter().rect(
        rect,
        egui::Rounding::same(tokens::CONTROL_HEIGHT * 0.5),
        fill,
        Stroke::NONE,
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(tokens::FONT_BUTTON), p.on_primary);
    resp
}

/// 描边按钮（OutlinedButton）：透明填充 + outline 描边 + primary 文字。
pub fn outlined_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let padding = egui::vec2(16.0, 6.0);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_BUTTON),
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
        egui::Rounding::same(tokens::CONTROL_HEIGHT * 0.5),
        fill,
        Stroke::new(1.0_f32, p.outline),
    );
    ui.painter()
        .text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(tokens::FONT_BUTTON), p.primary);
    resp
}

/// Material TextButton：无描边/无填充的 40 高胶囊按钮（hover primary 8%），
/// 用于自动阅读状态条和列表操作，对齐 xaocen 的 TextButton。
pub fn text_button(ui: &mut Ui, p: &Palette, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_BUTTON),
        p.primary,
    );
    let width = (galley.size().x + 20.0).max(56.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(17.0),
            p.primary.gamma_multiply(0.08),
        );
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(tokens::FONT_BUTTON),
        p.primary,
    );
    resp
}

/// Material 3 ChoiceChip：高 32、圆角 8；选中 secondaryContainer 底 + 对勾，
/// 未选中透明底 + outline 细描边。用于自动阅读预设等单选快捷值。
pub fn choice_chip(ui: &mut Ui, p: &Palette, text: &str, selected: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(tokens::FONT_BUTTON),
        if selected { p.on_secondary_container } else { p.on_surface },
    );
    let lead = if selected { 20.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(galley.size().x + 18.0 + lead, 28.0),
        Sense::click(),
    );
    let fill = if selected {
        p.secondary_container
    } else if resp.hovered() {
        p.on_surface.gamma_multiply(0.08)
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, p.outline)
    };
    ui.painter().rect(rect, egui::Rounding::same(8.0), fill, stroke);
    if selected {
        paint_icon(
            ui.painter(),
            "check",
            egui::pos2(rect.left() + 15.0, rect.center().y),
            14.0,
            p.on_secondary_container,
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 9.0 + lead, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(tokens::FONT_BUTTON),
        if selected { p.on_secondary_container } else { p.on_surface },
    );
    resp
}

/// 这些名字用自绘矢量图标（对齐 xaocen 的 Material Icons），而不是依赖字体里的 emoji。
pub fn is_vector_icon(name: &str) -> bool {
    matches!(
        name,
        "bookshelf"
            | "person"
            | "list"
            | "auto"
            | "pause_circle"
            | "play_circle"
            | "text_fields"
            | "bookmark"
            | "back"
            | "menu_book"
            | "view_stream"
            | "history"
            | "settings"
            | "add"
            | "remove"
            | "check"
            | "palette"
            | "tune"
    )
}

/// 在 `center` 处以 `size` 画一个单色线性/面性图标（Material 风格近似）。
/// 不依赖 emoji 字体：CJK 字体子集缺 emoji 时不再出现方块/乱码。
pub fn paint_icon(
    painter: &egui::Painter,
    kind: &str,
    center: egui::Pos2,
    size: f32,
    color: Color32,
) {
    use egui::{pos2, vec2, Shape};
    let c = center;
    let s = size;
    let sw = (s * 0.095).clamp(1.4, 2.4);
    let stroke = Stroke::new(sw, color);
    let pt = |x: f32, y: f32| pos2(c.x + x * s, c.y + y * s);
    match kind {
        // 书架 / 打开的书：两页轮廓 + 中缝。
        "bookshelf" | "menu_book" => {
            let left = vec![pt(-0.44, -0.28), pt(-0.04, -0.18), pt(-0.04, 0.36), pt(-0.44, 0.24)];
            let right = vec![pt(0.44, -0.28), pt(0.04, -0.18), pt(0.04, 0.36), pt(0.44, 0.24)];
            painter.add(Shape::closed_line(left, stroke));
            painter.add(Shape::closed_line(right, stroke));
            painter.line_segment([pt(-0.04, -0.18), pt(0.04, -0.18)], stroke);
            painter.line_segment([pt(0.44, -0.28), pt(0.44, 0.24)], Stroke::new(sw * 0.8, color));
            painter.line_segment([pt(-0.44, -0.28), pt(-0.44, 0.24)], Stroke::new(sw * 0.8, color));
        }
        // 人像：圆头 + 肩部弧线（折线近似）。
        "person" => {
            painter.circle_stroke(pt(0.0, -0.22), s * 0.18, stroke);
            painter.add(Shape::line(
                vec![
                    pt(-0.34, 0.40),
                    pt(-0.31, 0.18),
                    pt(-0.18, 0.06),
                    pt(0.0, 0.02),
                    pt(0.18, 0.06),
                    pt(0.31, 0.18),
                    pt(0.34, 0.40),
                ],
                stroke,
            ));
        }
        // 目录：三行「圆点 + 横线」。
        "list" => {
            for dy in [-0.28_f32, 0.0, 0.28] {
                painter.rect_filled(
                    Rect::from_center_size(pt(-0.36, dy), vec2(s * 0.10, s * 0.10)),
                    egui::Rounding::same(1.0),
                    color,
                );
                painter.rect_filled(
                    Rect::from_center_size(pt(0.08, dy), vec2(s * 0.66, s * 0.095)),
                    egui::Rounding::same(1.5),
                    color,
                );
            }
        }
        // auto_awesome：一大一小两颗四角星（面性）。
        "auto" => {
            let star = |cx: f32, cy: f32, r: f32| -> Vec<egui::Pos2> {
                let mut pts = Vec::with_capacity(8);
                for i in 0..8 {
                    let ang = -std::f32::consts::FRAC_PI_2
                        + i as f32 * std::f32::consts::FRAC_PI_4;
                    let rad = if i % 2 == 0 { r } else { r * 0.24 };
                    pts.push(pos2(c.x + cx * s + ang.cos() * rad * s, c.y + cy * s + ang.sin() * rad * s));
                }
                pts
            };
            painter.add(Shape::convex_polygon(star(-0.06, 0.02, 0.42), color, Stroke::NONE));
            painter.add(Shape::convex_polygon(star(0.34, -0.32, 0.19), color, Stroke::NONE));
        }
        "pause_circle" | "play_circle" => {
            painter.circle_stroke(c, s * 0.44, Stroke::new(sw * 1.05, color));
            if kind == "pause_circle" {
                for dx in [-0.12_f32, 0.12] {
                    painter.rect_filled(
                        Rect::from_center_size(pt(dx, 0.0), vec2(s * 0.075, s * 0.30)),
                        egui::Rounding::same(1.0),
                        color,
                    );
                }
            } else {
                painter.add(Shape::convex_polygon(
                    vec![pt(-0.13, -0.20), pt(0.22, 0.0), pt(-0.13, 0.20)],
                    color,
                    Stroke::NONE,
                ));
            }
        }
        // text_fields：大 T 形。
        "text_fields" => {
            painter.rect_filled(
                Rect::from_center_size(pt(0.0, -0.34), vec2(s * 0.78, s * 0.11)),
                egui::Rounding::same(1.0),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pt(0.0, 0.06), vec2(s * 0.12, s * 0.78)),
                egui::Rounding::same(1.0),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(pt(0.0, 0.42), vec2(s * 0.44, s * 0.10)),
                egui::Rounding::same(1.0),
                color,
            );
        }
        // bookmark_outline：下缘带 V 缺口的书签轮廓。
        "bookmark" => {
            painter.add(Shape::closed_line(
                vec![
                    pt(-0.30, -0.44),
                    pt(0.30, -0.44),
                    pt(0.30, 0.46),
                    pt(0.0, 0.22),
                    pt(-0.30, 0.46),
                ],
                stroke,
            ));
        }
        "back" => {
            painter.add(Shape::line(
                vec![pt(0.30, -0.34), pt(-0.28, 0.0), pt(0.30, 0.34)],
                Stroke::new(sw * 1.1, color),
            ));
            painter.line_segment([pt(-0.28, 0.0), pt(0.42, 0.0)], Stroke::new(sw * 1.1, color));
        }
        // view_stream：三条圆角横条。
        "view_stream" => {
            for dy in [-0.28_f32, 0.0, 0.28] {
                painter.rect_filled(
                    Rect::from_center_size(pt(0.0, dy), vec2(s * 0.78, s * 0.15)),
                    egui::Rounding::same(s * 0.075),
                    color,
                );
            }
        }
        // history：时钟圆环 + 指针。
        "history" => {
            painter.circle_stroke(c, s * 0.42, stroke);
            painter.add(Shape::line(vec![pt(0.0, -0.24), pt(0.0, 0.0), pt(0.20, 0.12)], stroke));
        }
        // settings：圆环 + 八向齿。
        "settings" => {
            painter.circle_stroke(c, s * 0.20, stroke);
            painter.circle_stroke(c, s * 0.36, Stroke::new(sw * 0.9, color));
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::FRAC_PI_4;
                painter.line_segment(
                    [
                        pos2(c.x + ang.cos() * s * 0.36, c.y + ang.sin() * s * 0.36),
                        pos2(c.x + ang.cos() * s * 0.47, c.y + ang.sin() * s * 0.47),
                    ],
                    Stroke::new(sw * 1.2, color),
                );
            }
        }
        "add" => {
            painter.rect_filled(
                Rect::from_center_size(c, vec2(s * 0.72, sw * 1.15)),
                egui::Rounding::same(1.0),
                color,
            );
            painter.rect_filled(
                Rect::from_center_size(c, vec2(sw * 1.15, s * 0.72)),
                egui::Rounding::same(1.0),
                color,
            );
        }
        "remove" => {
            painter.rect_filled(
                Rect::from_center_size(c, vec2(s * 0.72, sw * 1.15)),
                egui::Rounding::same(1.0),
                color,
            );
        }
        "check" => {
            painter.add(Shape::line(
                vec![pt(-0.40, 0.02), pt(-0.10, 0.30), pt(0.42, -0.30)],
                Stroke::new(sw * 1.3, color),
            ));
        }
        // palette_outlined：画板轮廓 + 三个颜料孔。
        "palette" => {
            painter.circle_stroke(c, s * 0.39, stroke);
            for (dx, dy) in [(-0.17_f32, -0.13_f32), (0.08, -0.20), (0.21, 0.02)] {
                painter.circle_filled(pt(dx, dy), s * 0.065, color);
            }
            painter.circle_stroke(pt(0.07, 0.19), s * 0.085, Stroke::new(sw * 0.8, color));
        }
        // tune：三条滑杆（横线 + 圆形旋钮）。
        "tune" => {
            for (dy, kx) in [(-0.26_f32, -0.17_f32), (0.0, 0.18), (0.26, -0.06)] {
                painter.rect_filled(
                    Rect::from_center_size(pt(0.0, dy), vec2(s * 0.82, sw)),
                    egui::Rounding::same(sw * 0.5),
                    color,
                );
                painter.circle_filled(pt(kx, dy), s * 0.12, color);
            }
        }
        _ => {
            painter.text(
                c,
                Align2::CENTER_CENTER,
                kind,
                FontId::proportional(s),
                color,
            );
        }
    }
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
    if is_vector_icon(icon) {
        let (irect, _) = row.allocate_exact_size(Vec2::splat(tokens::ICON_SIZE), Sense::hover());
        paint_icon(row.painter(), icon, irect.center(), tokens::ICON_SIZE, fg);
    } else {
        row.label(RichText::new(icon).size(tokens::ICON_SIZE).color(fg));
    }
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
    if is_vector_icon(icon) {
        let (irect, _) =
            child.allocate_exact_size(Vec2::splat(tokens::READER_BOTTOM_ICON), Sense::hover());
        paint_icon(child.painter(), icon, irect.center(), tokens::READER_BOTTOM_ICON, fg);
    } else {
        child.label(RichText::new(icon).size(tokens::READER_BOTTOM_ICON).color(fg));
    }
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
    // IconButton 默认 48×48 命中区（对齐 xaocen ReaderChrome 的返回键）。
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(
            rect,
            egui::Rounding::same(24.0),
            p.primary.gamma_multiply(0.10),
        );
    }
    let fg = if selected { p.primary } else { p.on_surface };
    if is_vector_icon(icon) {
        paint_icon(ui.painter(), icon, rect.center(), tokens::ICON_SIZE, fg);
    } else {
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            icon,
            FontId::proportional(tokens::ICON_SIZE),
            fg,
        );
    }
    resp
}
