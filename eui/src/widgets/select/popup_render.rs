//! Select 弹出列表渲染与辅助绘制。

use super::*;

/// 由 Scene 在普通内容之后绘制，避免 Popup 被父容器裁剪。
pub(super) fn group_icon_rect(style: &SelectStyle, row: Rect) -> Rect {
    let size = style.font_size.min((row.height() - 4.0).max(0.0));
    let min = Vec2::new(
        row.min.x + style.option_padding.x + style.font_size + 4.0,
        row.min.y + (row.height() - size) * 0.5,
    );
    Rect::from_min_max(min, min + Vec2::splat(size))
}

pub(crate) fn render_select_popup(select: &Select, renderer: &mut Renderer<'_>) {
    if !select.open {
        return;
    }
    crate::widgets::visual::draw_rounded_frame_inset_stroke(
        renderer,
        select.popup_bounds,
        select.style.popup_corner_radii,
        Some(select.style.popup_background),
        Some(StrokeStyle::new(
            select.style.popup_border,
            select.style.border_width,
        )),
        Some(select.style.popup_shadow),
    );
    if select.row_bounds.is_empty() {
        draw_centered(
            renderer,
            select.popup_bounds,
            &select.style.empty_text,
            select.style.placeholder_color,
            select.style.font_size,
        );
        return;
    }
    let r = select.style.popup_corner_radii;
    let popup_clip_radius = (r
        .top_left
        .min(r.top_right)
        .min(r.bottom_right)
        .min(r.bottom_left)
        - select.style.border_width)
        .max(0.0);
    let popup_inner = Rect::from_min_max(
        select.popup_bounds.min + Vec2::splat(select.style.border_width),
        select.popup_bounds.max - Vec2::splat(select.style.border_width),
    );
    let paint_popup_body = |renderer: &mut Renderer<'_>| {
        for &(row, rect) in &select.row_bounds {
            let selected =
                matches!(row, SelectRow::Option(index) if select.is_index_selected(index));
            let highlighted = select.highlighted == Some(row) || select.hovered == Some(row);
            let background = if selected {
                select.style.selected_background
            } else if highlighted && select.row_is_enabled(row) {
                select.style.hover_background
            } else {
                select.style.popup_background
            };
            renderer.draw_rounded_rect(
                rect,
                select.style.option_corner_radii,
                Some(background),
                None,
            );
            let group_inset = select.style.font_size + 4.0;
            let (label, color, inset) = match row {
                SelectRow::Group(index) => {
                    if !select.is_searching() {
                        let center = Vec2::new(
                            rect.min.x + select.style.option_padding.x + group_inset * 0.3,
                            (rect.min.y + rect.max.y) * 0.5,
                        );
                        draw_group_arrow(
                            renderer,
                            center,
                            select.style.font_size,
                            select.style.icon_color,
                            select.group_is_expanded(index),
                        );
                    }
                    let label_inset = if let Some(icon) = &select.groups[index].icon {
                        let icon_rect = group_icon_rect(&select.style, rect);
                        renderer.draw_icon(icon, icon_rect, select.style.icon_color);
                        group_inset + icon_rect.width() + 6.0
                    } else {
                        group_inset
                    };
                    (
                        select.groups[index].label(),
                        select.style.icon_color,
                        label_inset,
                    )
                }
                SelectRow::Option(index) => {
                    let option = &select.options[index];
                    let color = if option.disabled {
                        select.style.disabled_text_color
                    } else {
                        select.style.text_color
                    };
                    let grouped = option
                        .group()
                        .is_some_and(|key| select.groups.iter().any(|group| group.key() == key));
                    let mut inset = if grouped { group_inset + 4.0 } else { 0.0 };
                    if select.multiple {
                        let box_size = 14.0_f32.min((rect.height() - 6.0).max(10.0));
                        let bx = rect.min.x + select.style.option_padding.x + inset;
                        let by = rect.min.y + (rect.height() - box_size) * 0.5;
                        let box_rect = Rect::from_min_max(
                            Vec2::new(bx, by),
                            Vec2::new(bx + box_size, by + box_size),
                        );
                        let (fill, stroke) = if selected {
                            (
                                Some(select.style.accent_color),
                                Some(StrokeStyle::new(select.style.accent_color, 1.0)),
                            )
                        } else {
                            (
                                None,
                                Some(StrokeStyle::new(
                                    if option.disabled {
                                        select.style.disabled_text_color
                                    } else {
                                        select.style.border
                                    },
                                    1.2,
                                )),
                            )
                        };
                        renderer.draw_rounded_rect(box_rect, CornerRadii::same(3.0), fill, stroke);
                        if selected {
                            let cx = bx + box_size * 0.5;
                            let cy = by + box_size * 0.5;
                            renderer.draw_polyline_aa(
                                &[
                                    Vec2::new(cx - box_size * 0.28, cy + box_size * 0.02),
                                    Vec2::new(cx - box_size * 0.05, cy + box_size * 0.24),
                                    Vec2::new(cx + box_size * 0.30, cy - box_size * 0.22),
                                ],
                                StrokeStyle::new(select.style.popup_background, 1.6),
                            );
                        }
                        inset += box_size + 7.0;
                    }
                    if let Some(marker) = option.marker() {
                        let mut content = rect;
                        content.min.x += inset;
                        content.max.x -= select.style.option_padding.x + 20.;
                        let padding = select.style.option_padding.x;
                        inset +=
                            marker.paint(renderer, select.marker_mode, content, padding) - padding;
                    }
                    (option.label(), color, inset)
                }
            };
            let origin = Vec2::new(
                rect.min.x + select.style.option_padding.x + inset,
                rect.min.y + (rect.height() - select.style.font_size) * 0.5,
            );
            renderer.draw_text(
                origin,
                label,
                color,
                select.style.font_size,
                Some((rect.width() - select.style.option_padding.x * 2.0 - 20.0 - inset).max(0.0)),
            );
            if selected && !select.multiple {
                let check = Rect::from_min_max(Vec2::new(rect.max.x - 24.0, rect.min.y), rect.max);
                draw_centered(
                    renderer,
                    check,
                    "✓",
                    select.style.accent_color,
                    select.style.font_size,
                );
            }
        }
    };
    if popup_inner.max.x > popup_inner.min.x && popup_inner.max.y > popup_inner.min.y {
        renderer.render_clipped_rounded(popup_inner, popup_clip_radius, paint_popup_body);
    } else {
        paint_popup_body(renderer);
    }
    if let Some((track, thumb)) = select.popup_scrollbar_metrics() {
        let track_color = Color32::from_rgba_unmultiplied(
            select.style.popup_border.r(),
            select.style.popup_border.g(),
            select.style.popup_border.b(),
            90,
        );
        let thumb_base = if select.popup_scrollbar_dragging {
            select.style.accent_color
        } else {
            select.style.icon_color
        };
        let thumb_color = Color32::from_rgba_unmultiplied(
            thumb_base.r(),
            thumb_base.g(),
            thumb_base.b(),
            if select.popup_scrollbar_dragging {
                220
            } else {
                155
            },
        );
        renderer.draw_rounded_rect(track, CornerRadii::same(2.0), Some(track_color), None);
        renderer.draw_rounded_rect(thumb, CornerRadii::same(2.0), Some(thumb_color), None);
    }
}

pub(super) fn draw_group_arrow(
    renderer: &mut Renderer<'_>,
    center: Vec2,
    font_size: f32,
    color: Color32,
    expanded: bool,
) {
    let tip = (font_size * 0.16).clamp(0.0, 2.5);
    let wing = tip * 1.7;
    let mut points = [
        Vec2::new(-wing, -tip),
        Vec2::new(0.0, tip),
        Vec2::new(wing, -tip),
    ];
    for point in &mut points {
        if !expanded {
            *point = Vec2::new(point.y, -point.x);
        }
        *point += center;
    }
    renderer.draw_polyline(&points, StrokeStyle::new(color, 1.25), false);
}


pub(super) fn draw_centered(
    renderer: &mut Renderer<'_>,
    rect: Rect,
    text: &str,
    color: Color32,
    font_size: f32,
) {
    let measured = estimate_text_size(text, font_size);
    renderer.draw_text(
        Vec2::new(
            rect.min.x + (rect.width() - measured.x) * 0.5,
            rect.min.y + (rect.height() - measured.y) * 0.5,
        ),
        text,
        color,
        font_size,
        None,
    );
}

