//! `Window` 的绘制逻辑：阴影底板、标题栏、装饰按钮与内容区裁剪。

use math::{Color32, Rect, Vec2};

use super::Window;
use super::layout::icon_rect;
use super::{CLOSE_ICON, MAXIMIZE_ICON, RESTORE_ICON};
use crate::renderer::{Renderer, StrokeStyle};

impl Window {
    pub(super) fn render_window(&self, renderer: &mut Renderer) {
        if !self.model.open {
            return;
        }

        let border = if self.style.border_width > f32::EPSILON {
            Some(StrokeStyle::new(
                self.style.border_color,
                self.style.border_width,
            ))
        } else {
            None
        };
        renderer.draw_rounded_rect_with_shadow(
            self.geometry.bounds,
            self.style.corner_radii,
            Some(self.style.background),
            border,
            self.style.shadow,
        );

        if self.model.title_bar {
            self.render_title_bar(renderer);
        }

        if !self.model.collapsed {
            let clip_width =
                self.geometry.chrome_bounds.content.max.x - self.geometry.chrome_bounds.content.min.x;
            let clip_height =
                self.geometry.chrome_bounds.content.max.y - self.geometry.chrome_bounds.content.min.y;
            let use_clip = clip_width > 0.0 && clip_height > 0.0;
            if use_clip {
                renderer.push_clip(self.geometry.chrome_bounds.content);
            }
            renderer.render_widget(&self.model.content);
            if use_clip {
                renderer.pop_clip();
            }
        }
    }

    fn render_title_bar(&self, renderer: &mut Renderer) {
        let radii = if self.model.collapsed {
            self.style.corner_radii
        } else {
            self.style.title_bar_corner_radii
        };
        renderer.draw_rounded_rect(
            self.geometry.chrome_bounds.title_bar,
            radii,
            Some(self.style.title_bar_color),
            None,
        );

        if self.style.transparent_idle_chrome && self.style.border_width > 0. && !self.model.collapsed {
            let y = self.geometry.chrome_bounds.title_bar.max.y - self.style.border_width * 0.5;
            renderer.draw_polyline(
                &[
                    Vec2::new(self.geometry.chrome_bounds.title_bar.min.x, y),
                    Vec2::new(self.geometry.chrome_bounds.title_bar.max.x, y),
                ],
                StrokeStyle::new(self.style.border_color, self.style.border_width),
                false,
            );
        }

        if self.model.collapsible {
            let fill = if self.chrome_interaction.collapse_pressed {
                self.style.button_pressed_color
            } else if self.chrome_interaction.collapse_hovered {
                self.style.button_hover_color
            } else {
                self.style.button_idle_color
            };
            let border = if self.style.border_width > f32::EPSILON {
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width.min(1.0),
                ))
            } else {
                None
            };
            renderer.draw_rounded_rect(
                self.geometry.chrome_bounds.collapse_button,
                self.style.button_corner_radii,
                Some(fill),
                border,
            );
            let icon = if self.model.collapsed { "▶" } else { "▼" };
            let layout =
                renderer.layout_text(icon, self.style.button_icon_font_size, Vec2::ZERO, None);
            let size = layout.bounds.size();
            let origin = Vec2::new(
                self.geometry.chrome_bounds.collapse_button.min.x
                    + (self.geometry.chrome_bounds.collapse_button.width() - size.x).max(0.0) * 0.5,
                self.geometry.chrome_bounds.collapse_button.min.y
                    + (self.geometry.chrome_bounds.collapse_button.height() - size.y).max(0.0) * 0.5,
            );
            renderer.draw_text(
                origin,
                icon,
                self.style.button_icon_color,
                self.style.button_icon_font_size,
                None,
            );
        }

        if self.model.maximizable {
            self.render_chrome_button(
                renderer,
                self.geometry.chrome_bounds.maximize_button,
                self.chrome_interaction.maximize_hovered,
                self.chrome_interaction.maximize_pressed,
                &if self.model.maximized {
                    RESTORE_ICON
                } else {
                    MAXIMIZE_ICON
                },
            );
        }
        if self.model.closable {
            self.render_chrome_button(
                renderer,
                self.geometry.chrome_bounds.close_button,
                self.chrome_interaction.close_hovered,
                self.chrome_interaction.close_pressed,
                &CLOSE_ICON,
            );
        }
        if self.geometry.chrome_bounds.title_text.width() > 0. {
            renderer.push_clip(self.geometry.chrome_bounds.title_text);
            let center_y = (self.geometry.chrome_bounds.title_bar.min.y + self.geometry.chrome_bounds.title_bar.max.y) * 0.5;
            let title = renderer.layout_text(
                &self.model.title,
                self.style.title_font_size,
                Vec2::new(self.geometry.chrome_bounds.title_text.min.x, 0.),
                None,
            );
            draw_centered_title(renderer, &title, center_y, self.style.title_text_color);
            if !self.model.subtitle.is_empty() {
                let x = self.geometry.chrome_bounds.title_text.min.x + title.bounds.width() + 8.;
                if x < self.geometry.chrome_bounds.title_text.max.x {
                    let subtitle = renderer.layout_text(
                        &self.model.subtitle,
                        self.style.subtitle_font_size,
                        Vec2::new(x, 0.),
                        None,
                    );
                    draw_centered_title(
                        renderer,
                        &subtitle,
                        center_y,
                        self.style.subtitle_text_color,
                    );
                }
            }
            renderer.pop_clip();
        }
        if let Some(icon) = &self.model.title_icon {
            renderer.push_clip(self.geometry.chrome_bounds.title_bar);
            renderer.draw_icon(icon, self.geometry.chrome_bounds.title_icon, self.style.button_icon_color);
            renderer.pop_clip();
        }
    }

    fn render_chrome_button(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        hovered: bool,
        pressed: bool,
        icon: &crate::IconRef,
    ) {
        let fill = if pressed {
            self.style.button_pressed_color
        } else if hovered {
            self.style.button_hover_color
        } else {
            self.style.button_idle_color
        };
        if !self.style.transparent_idle_chrome || hovered || pressed {
            let border = (self.style.border_width > f32::EPSILON).then(|| {
                StrokeStyle::new(self.style.border_color, self.style.border_width.min(1.))
            });
            renderer.draw_rounded_rect(bounds, self.style.button_corner_radii, Some(fill), border);
        }
        if *icon == CLOSE_ICON && !self.style.transparent_idle_chrome {
            // 旧窗口不要求图标注册表，保留原有 X 绘制。
            let inset = (bounds.width().min(bounds.height()) * 0.35)
                .max(self.style.button_icon_line_width * 0.5);
            let a = bounds.min + Vec2::splat(inset);
            let b = bounds.max - Vec2::splat(inset);
            let stroke = StrokeStyle::new(
                self.style.button_icon_color,
                self.style.button_icon_line_width,
            );
            renderer.draw_polyline(&[a, b], stroke, false);
            renderer.draw_polyline(&[Vec2::new(b.x, a.y), Vec2::new(a.x, b.y)], stroke, false);
        } else {
            renderer.draw_icon(icon, icon_rect(bounds), self.style.button_icon_color);
        }
    }
}

fn draw_centered_title(
    renderer: &mut Renderer,
    layout: &crate::font::TextLayout,
    center_y: f32,
    color: Color32,
) {
    let ink = layout
        .glyphs
        .iter()
        .fold(None::<(f32, f32)>, |bounds, glyph| {
            Some(match bounds {
                Some((top, bottom)) => (top.min(glyph.rect.min.y), bottom.max(glyph.rect.max.y)),
                None => (glyph.rect.min.y, glyph.rect.max.y),
            })
        });
    let text_center = ink.map_or(
        (layout.bounds.min.y + layout.bounds.max.y) * 0.5,
        |(top, bottom)| (top + bottom) * 0.5,
    );
    let translated =
        crate::font::translate_text_layout(layout, Vec2::new(0., center_y - text_center));
    let _ = renderer.draw_text_layout(&translated, color);
}
