use super::*;

pub(crate) fn render_date_picker_popup(picker: &DatePicker, renderer: &mut Renderer) {
    if !picker.open {
        return;
    }
    renderer.draw_rounded_rect_with_shadow(
        picker.popup_bounds,
        picker.style.popup_corner_radii,
        Some(picker.style.popup_background),
        Some(StrokeStyle::new(
            picker.style.popup_border_color,
            picker.style.border_width,
        )),
        Some(picker.style.popup_shadow),
    );
    draw_centered(
        renderer,
        picker.previous_year_bounds,
        "«",
        picker.style.icon_color,
        picker.style.font_size,
    );
    draw_centered(
        renderer,
        picker.previous_month_bounds,
        "‹",
        picker.style.icon_color,
        picker.style.font_size,
    );
    draw_centered(
        renderer,
        picker.next_month_bounds,
        "›",
        picker.style.icon_color,
        picker.style.font_size,
    );
    draw_centered(
        renderer,
        picker.next_year_bounds,
        "»",
        picker.style.icon_color,
        picker.style.font_size,
    );
    let locale = crate::locale::current_locale();
    if picker.panel_mode == DatePanelMode::Year {
        let decade = picker.panel_year / 10 * 10;
        draw_centered(
            renderer,
            picker.header_bounds(),
            &format!(
                "{} – {}",
                decade.max(1),
                (decade as u32 + 9).min(u16::MAX as u32)
            ),
            picker.style.text_color,
            picker.style.header_font_size,
        );
    } else {
        draw_centered(
            renderer,
            picker.year_title_bounds,
            &format!(
                "{}{}",
                picker.panel_year,
                locale.text(crate::UiTextKey::DateYearSuffix)
            ),
            picker.style.text_color,
            picker.style.header_font_size,
        );
        let month_label = locale.months()[usize::from(picker.panel_month.clamp(1, 12) - 1)].as_ref();
        draw_centered(
            renderer,
            picker.month_title_bounds,
            month_label,
            picker.style.text_color,
            picker.style.header_font_size,
        );
    }
    if picker.panel_mode != DatePanelMode::Date {
        for index in 0..12 {
            let rect = picker.panel_cell_bounds(index);
            let enabled = picker.panel_cell_enabled(index);
            let active = match picker.panel_mode {
                DatePanelMode::Month => index + 1 == picker.cursor.month as usize,
                DatePanelMode::Year => picker.cell_year(index) == Some(picker.cursor.year),
                _ => false,
            };
            if active {
                renderer.draw_rounded_rect(
                    rect,
                    CornerRadii::same(4.),
                    Some(picker.style.hover_background),
                    Some(StrokeStyle::new(picker.style.accent_color, 1.)),
                );
            }
            let label = if picker.panel_mode == DatePanelMode::Month {
                locale.months()[index].to_string()
            } else {
                picker
                    .cell_year(index)
                    .map(|year| year.to_string())
                    .unwrap_or_default()
            };
            draw_centered(
                renderer,
                rect,
                &label,
                if enabled {
                    picker.style.text_color
                } else {
                    picker.style.disabled_text_color
                },
                picker.style.font_size,
            );
        }
        render_footer(picker, renderer);
        return;
    }
    let grid = picker.grid_bounds();
    let weekday_y = grid.min.y - picker.style.weekday_height;
    let weekdays = locale.weekdays_short();
    // 日历网格以周一为首列，locale.weekdays_short() 以周日为索引 0。
    for (column, day_index) in [1usize, 2, 3, 4, 5, 6, 0].iter().enumerate() {
        let label = weekdays[*day_index].as_ref();
        let rect = Rect::from_min_max(
            Vec2::new(grid.min.x + column as f32 * picker.cell_width(), weekday_y),
            Vec2::new(
                grid.min.x + (column + 1) as f32 * picker.cell_width(),
                grid.min.y,
            ),
        );
        draw_centered(
            renderer,
            rect,
            label,
            picker.style.muted_text_color,
            picker.style.weekday_font_size,
        );
    }
    let today = DateValue::today();
    for index in 0..42 {
        let row = index / 7;
        let column = index % 7;
        let Some(value) = picker.date_for_cell(index) else {
            continue;
        };
        let rect = Rect::from_min_max(
            Vec2::new(
                grid.min.x + column as f32 * picker.cell_width(),
                grid.min.y + row as f32 * picker.style.cell_height,
            ),
            Vec2::new(
                grid.min.x + (column + 1) as f32 * picker.cell_width(),
                grid.min.y + (row + 1) as f32 * picker.style.cell_height,
            ),
        );
        let selected = picker.draft == Some(value);
        let enabled = picker.date_is_enabled(value);
        if selected {
            let inset = 4.0;
            renderer.draw_rounded_rect(
                Rect::from_min_max(
                    rect.min + Vec2::new(inset, inset),
                    rect.max - Vec2::new(inset, inset),
                ),
                CornerRadii::same((picker.style.cell_height - inset * 2.0) * 0.5),
                Some(picker.style.selected_background),
                None,
            );
        } else if picker.hovered == Some(value) || (picker.focus_visible && picker.cursor == value)
        {
            renderer.draw_rounded_rect(
                rect,
                CornerRadii::same(4.0),
                Some(picker.style.hover_background),
                if picker.focus_visible && picker.cursor == value {
                    Some(StrokeStyle::new(picker.style.accent_color, 1.))
                } else {
                    None
                },
            );
        }
        let color = if selected {
            picker.style.selected_text_color
        } else if !enabled {
            picker.style.disabled_text_color
        } else if value.month != picker.panel_month {
            picker.style.muted_text_color
        } else if value == today {
            picker.style.accent_color
        } else {
            picker.style.text_color
        };
        draw_centered(
            renderer,
            rect,
            &value.day.to_string(),
            color,
            picker.style.font_size,
        );
    }
    render_footer(picker, renderer);
}

fn render_footer(picker: &DatePicker, renderer: &mut Renderer) {
    if picker.show_today || picker.need_confirm {
        renderer.draw_polyline(
            &[
                Vec2::new(picker.popup_bounds.min.x, picker.today_bounds.min.y),
                Vec2::new(picker.popup_bounds.max.x, picker.today_bounds.min.y),
            ],
            StrokeStyle::new(picker.style.popup_border_color, 1.),
            false,
        );
    }
    if picker.show_today {
        draw_centered(
            renderer,
            picker.today_bounds,
            &crate::locale::current_text(crate::UiTextKey::DateToday),
            if picker.date_is_enabled(DateValue::today()) {
                picker.style.accent_color
            } else {
                picker.style.disabled_text_color
            },
            picker.style.footer_font_size,
        );
    }
    if picker.need_confirm {
        let enabled = if picker.input_dirty {
            picker.parse_text(picker.input.text())
        } else {
            picker.draft
        }
        .is_some_and(|v| picker.date_is_enabled(v));
        let rect = Rect::from_min_max(
            picker.confirm_bounds.min + Vec2::new(10., 5.),
            picker.confirm_bounds.max - Vec2::new(6., 5.),
        );
        renderer.draw_rounded_rect(
            rect,
            CornerRadii::same(4.),
            Some(if enabled {
                picker.style.selected_background
            } else {
                picker.style.hover_background
            }),
            None,
        );
        draw_centered(
            renderer,
            rect,
            &crate::locale::current_text(crate::UiTextKey::CommonOk),
            if enabled {
                picker.style.selected_text_color
            } else {
                picker.style.disabled_text_color
            },
            picker.style.footer_font_size,
        );
    }
}
