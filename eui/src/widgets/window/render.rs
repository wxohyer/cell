//! `Window` 的绘制逻辑：阴影底板、标题栏、装饰按钮与内容区裁剪。
//!
//! 默认视觉为单表面工具窗：本体与标题栏同色，标题栏下以发丝线分层，
//! 装饰按钮幽灵态（悬停／按压才显底），关闭悬停转 danger 系。

use math::{Color32, CornerRadii, Rect, Vec2};

use cell_graphics::SurfaceInstance;

use super::Window;
use super::layout::icon_rect;
use super::state::with_alpha;
use super::{MAXIMIZE_ICON, RESTORE_ICON};
use crate::renderer::{Renderer, StrokeStyle};
use crate::widgets::surface::CornerRadii as SurfaceCornerRadii;

impl Window {
    pub(super) fn render_window(&self, renderer: &mut Renderer) {
        if !self.model.open {
            return;
        }

        // 单 Pass SDF Surface 作为浮窗底板：提供超椭圆连续圆角、方向性描边、
        // 1px 顶部高光发丝线、3 层解析 erf() 环境色阴影与拖拽抬升/微光交互反馈。
        renderer.draw_surface(self.build_surface_instance());

        if self.model.title_bar {
            self.render_title_bar(renderer);
        }

        if !self.model.collapsed {
            let clip_width = self.geometry.chrome_bounds.content.max.x
                - self.geometry.chrome_bounds.content.min.x;
            let clip_height = self.geometry.chrome_bounds.content.max.y
                - self.geometry.chrome_bounds.content.min.y;
            let use_clip = clip_width > 0.0 && clip_height > 0.0;
            if use_clip {
                renderer.push_clip(self.geometry.chrome_bounds.content);
            }
            renderer.render_widget(&self.model.content);
            if use_clip {
                renderer.pop_clip();
            }
            if self.model.resizable && !self.model.maximized {
                self.render_resize_grip(renderer);
            }
        }
    }

    /// 构造当前窗口对应的 240B `SurfaceInstance`（由 `MotionTheme` 阻尼弹簧实时驱动）。
    pub(crate) fn build_surface_instance(&self) -> SurfaceInstance {
        let maximized = self.model.maximized;
        let mut surface = self.style.surface;

        // 兼容直接覆写 `WindowStyle::background` / `border_color` / `border_width` 的旧调用方：
        // 若调用方修改了基础配色，自动同步到 `SurfaceStyle` 并按亮度重算阴影明暗极性。
        let [br, bg, bb, ba] = self.style.background.to_rgba();
        let bg_rgba = [
            f32::from(br) / 255.0,
            f32::from(bg) / 255.0,
            f32::from(bb) / 255.0,
            f32::from(ba) / 255.0,
        ];
        let bg_rgb_diff = (bg_rgba[0] - surface.fill_color[0])
            .abs()
            .max((bg_rgba[1] - surface.fill_color[1]).abs())
            .max((bg_rgba[2] - surface.fill_color[2]).abs());
        let background_customized = bg_rgb_diff > 0.005 || bg_rgba[3] < 0.995;
        if background_customized {
            surface.fill_color = bg_rgba;
            let luma = bg_rgba[0] * 0.299 + bg_rgba[1] * 0.587 + bg_rgba[2] * 0.114;
            surface.shadow.is_light_theme = luma > 0.55;
        }

        if maximized {
            // 最大化贴满宿主：浮起感无意义，去圆角、阴影、边框与高光。
            surface.radii = SurfaceCornerRadii::ZERO;
            surface.squircle = 0.0;
            surface.stroke.width = 0.0;
            surface.shadow.strength = 0.0;
            surface.outer_glow.intensity = 0.0;
            surface.inner_glow.hairline_strength = 0.0;
            surface.inner_glow.intensity = 0.0;
        } else {
            surface.radii = SurfaceCornerRadii::from(self.style.corner_radii);
            if self.style.border_width <= f32::EPSILON {
                surface.stroke.width = 0.0;
            } else {
                let [cr, cg, cb, ca] = self.style.border_color.to_rgba();
                let border_customized = background_customized
                    || ca != 179
                    || (self.style.border_width - 1.0).abs() > 0.01;
                if border_customized {
                    surface.stroke.width = self.style.border_width;
                    surface.stroke.color = [
                        f32::from(cr) / 255.0,
                        f32::from(cg) / 255.0,
                        f32::from(cb) / 255.0,
                        f32::from(ca) / 255.0,
                    ];
                }
            }
            if self.style.shadow.is_none() {
                surface.shadow.strength = 0.0;
            }
            surface.outer_glow.intensity =
                (surface.outer_glow.intensity + self.surface_motion.glow_boost.value.max(0.0))
                    .min(0.32);
        }

        surface.build_instance(
            self.geometry.bounds,
            1.0, // 规范不变量：FloatWindow 外壳始终锁定 scale = 1.0
            if maximized { 0.0 } else { self.surface_motion.lift_px.value },
            self.chrome_interaction.surface_pointer_local,
            0.0, // 规范不变量：FloatWindow 关闭光标跟手反光
            if maximized { 0.0 } else { self.surface_motion.hover_boost.value },
            0.0,
            self.surface_motion.opacity.value,
            false,
            0.0,
        )
    }

    /// 右下角极简 2 条斜线缩放抓手：静息低对比不抢戏，悬停/缩放时微微提亮。
    fn render_resize_grip(&self, renderer: &mut Renderer) {
        let active = self.chrome_interaction.resize_hovered || self.gesture.is_resizing();
        let alpha = if active { 155 } else { 64 };
        let color = with_alpha(self.style.button_icon_color, alpha);
        let stroke = StrokeStyle::new(color, 1.25);
        let br = self.geometry.bounds.max - Vec2::new(4.5, 4.5);
        renderer.draw_polyline(
            &[Vec2::new(br.x - 8.0, br.y), Vec2::new(br.x, br.y - 8.0)],
            stroke,
            false,
        );
        renderer.draw_polyline(
            &[Vec2::new(br.x - 4.0, br.y), Vec2::new(br.x, br.y - 4.0)],
            stroke,
            false,
        );
    }

    fn render_title_bar(&self, renderer: &mut Renderer) {
        let radii = if self.model.maximized {
            CornerRadii::ZERO
        } else if self.model.collapsed {
            self.style.corner_radii
        } else {
            self.style.title_bar_corner_radii
        };
        // 默认单表面模式下标题栏与本体同色，直接透出底层 Surface 的超椭圆顶边、
        // 1px 内高光发丝线与指针微光；仅当显式定制了不同标题栏底色时才叠加绘制。
        if self.style.title_bar_color != self.style.background {
            renderer.draw_rounded_rect(
                self.geometry.chrome_bounds.title_bar,
                radii,
                Some(self.style.title_bar_color),
                None,
            );
        }

        // 标题栏下发丝线：左右内缩 1px 贴合 Surface 1px 内描边内侧，收口干净。
        if self.style.border_width > 0. && !self.model.collapsed {
            let inset = if self.model.maximized { 0.0 } else { 1.0 };
            let y = self.geometry.chrome_bounds.title_bar.max.y - self.style.border_width * 0.5;
            let [_, _, _, alpha] = self.style.border_color.to_rgba();
            let hairline = with_alpha(self.style.border_color, (f32::from(alpha) * 0.72) as u8);
            renderer.draw_polyline(
                &[
                    Vec2::new(self.geometry.chrome_bounds.title_bar.min.x + inset, y),
                    Vec2::new(self.geometry.chrome_bounds.title_bar.max.x - inset, y),
                ],
                StrokeStyle::new(hairline, self.style.border_width),
                false,
            );
        }

        if self.model.collapsible {
            self.render_collapse_button(renderer);
        }

        if self.model.maximizable {
            self.render_chrome_button(
                renderer,
                self.geometry.chrome_bounds.maximize_button,
                self.chrome_interaction.maximize_hovered,
                self.chrome_interaction.maximize_pressed,
                ChromeButtonKind::Maximize,
            );
        }
        if self.model.closable {
            self.render_chrome_button(
                renderer,
                self.geometry.chrome_bounds.close_button,
                self.chrome_interaction.close_hovered,
                self.chrome_interaction.close_pressed,
                ChromeButtonKind::Close,
            );
        }
        if self.geometry.chrome_bounds.title_text.width() > 0. {
            renderer.push_clip(self.geometry.chrome_bounds.title_text);
            let center_y = (self.geometry.chrome_bounds.title_bar.min.y
                + self.geometry.chrome_bounds.title_bar.max.y)
                * 0.5;
            let mut title = renderer.layout_text(
                &self.model.title,
                self.style.title_font_size,
                Vec2::new(self.geometry.chrome_bounds.title_text.min.x, 0.),
                None,
            );
            draw_centered_title(renderer, &mut title, center_y, self.style.title_text_color);
            if !self.model.subtitle.is_empty() {
                let x = self.geometry.chrome_bounds.title_text.min.x + title.bounds.width() + 6.;
                if x < self.geometry.chrome_bounds.title_text.max.x {
                    // 副标题以「·」与主标题分隔，同行基线对齐。
                    let subtitle_text = format!("· {}", self.model.subtitle);
                    let mut subtitle = renderer.layout_text(
                        &subtitle_text,
                        self.style.subtitle_font_size,
                        Vec2::new(x, 0.),
                        None,
                    );
                    draw_centered_title(
                        renderer,
                        &mut subtitle,
                        center_y,
                        self.style.subtitle_text_color,
                    );
                }
            }
            renderer.pop_clip();
        }
        if let Some(icon) = &self.model.title_icon {
            renderer.push_clip(self.geometry.chrome_bounds.title_bar);
            renderer.draw_icon(
                icon,
                self.geometry.chrome_bounds.title_icon,
                self.style.button_icon_color,
            );
            renderer.pop_clip();
        }
    }

    /// 折叠按钮：幽灵态与其它装饰按钮一致，图标为手绘 chevron 折线
    /// （展开朝下、折叠朝右），不依赖文本字形或图标注册表。
    fn render_collapse_button(&self, renderer: &mut Renderer) {
        let bounds = self.geometry.chrome_bounds.collapse_button;
        let hovered = self.chrome_interaction.collapse_hovered;
        let pressed = self.chrome_interaction.collapse_pressed;
        self.render_button_plate(
            renderer,
            bounds,
            hovered,
            pressed,
            ChromeButtonKind::Collapse,
        );

        let center = (bounds.min + bounds.max) * 0.5;
        let half_w = 4.5;
        let half_h = 2.25;
        let points = if self.model.collapsed {
            [
                Vec2::new(center.x - half_h, center.y - half_w),
                Vec2::new(center.x + half_h, center.y),
                Vec2::new(center.x - half_h, center.y + half_w),
            ]
        } else {
            [
                Vec2::new(center.x - half_w, center.y - half_h),
                Vec2::new(center.x, center.y + half_h),
                Vec2::new(center.x + half_w, center.y - half_h),
            ]
        };
        renderer.draw_polyline(
            &points,
            StrokeStyle::new(
                self.chrome_icon_color(hovered, pressed, ChromeButtonKind::Collapse),
                self.style.button_icon_line_width,
            ),
            false,
        );
    }

    fn render_chrome_button(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        hovered: bool,
        pressed: bool,
        kind: ChromeButtonKind,
    ) {
        self.render_button_plate(renderer, bounds, hovered, pressed, kind);
        let icon_color = self.chrome_icon_color(hovered, pressed, kind);
        match kind {
            ChromeButtonKind::Close => {
                // 关闭图标手绘 X：默认幽灵态下不依赖图标注册表，
                // 无图标包的宿主也不会丢关闭按钮。
                let center = (bounds.min + bounds.max) * 0.5;
                let half = (self.style.button_icon_font_size * 0.32)
                    .min(bounds.width().min(bounds.height()) * 0.5 - 2.0)
                    .max(2.0);
                let stroke = StrokeStyle::new(icon_color, self.style.button_icon_line_width);
                renderer.draw_polyline(
                    &[
                        Vec2::new(center.x - half, center.y - half),
                        Vec2::new(center.x + half, center.y + half),
                    ],
                    stroke,
                    false,
                );
                renderer.draw_polyline(
                    &[
                        Vec2::new(center.x + half, center.y - half),
                        Vec2::new(center.x - half, center.y + half),
                    ],
                    stroke,
                    false,
                );
            }
            ChromeButtonKind::Maximize => {
                let icon = if self.model.maximized {
                    &RESTORE_ICON
                } else {
                    &MAXIMIZE_ICON
                };
                renderer.draw_icon(icon, icon_rect(bounds), icon_color);
            }
            ChromeButtonKind::Collapse => unreachable!("collapse uses render_collapse_button"),
        }
    }

    /// 装饰按钮底板：幽灵模式下 idle 不绘制，悬停／按压只显底色不描边；
    /// 非幽灵显式样式保留旧的填充＋描边。
    fn render_button_plate(
        &self,
        renderer: &mut Renderer,
        bounds: Rect,
        hovered: bool,
        pressed: bool,
        kind: ChromeButtonKind,
    ) {
        if self.style.transparent_idle_chrome && !hovered && !pressed {
            return;
        }
        let fill = if kind == ChromeButtonKind::Close && (hovered || pressed) {
            if pressed {
                let [_, _, _, alpha] = self.style.close_hover_background.to_rgba();
                with_alpha(
                    self.style.close_hover_background,
                    (f32::from(alpha) * 1.6).min(255.0) as u8,
                )
            } else {
                self.style.close_hover_background
            }
        } else if pressed {
            self.style.button_pressed_color
        } else if hovered {
            self.style.button_hover_color
        } else {
            self.style.button_idle_color
        };
        let border =
            if !self.style.transparent_idle_chrome && self.style.border_width > f32::EPSILON {
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width.min(1.0),
                ))
            } else {
                None
            };
        renderer.draw_rounded_rect(bounds, self.style.button_corner_radii, Some(fill), border);
    }

    /// 装饰图标色：idle 为 muted；悬停／按压转 text，关闭转 danger。
    fn chrome_icon_color(&self, hovered: bool, pressed: bool, kind: ChromeButtonKind) -> Color32 {
        if hovered || pressed {
            if kind == ChromeButtonKind::Close {
                self.style.close_hover_icon_color
            } else {
                self.style.title_text_color
            }
        } else {
            self.style.button_icon_color
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChromeButtonKind {
    Collapse,
    Maximize,
    Close,
}

fn draw_centered_title(
    renderer: &mut Renderer,
    layout: &mut crate::font::TextLayout,
    center_y: f32,
    color: Color32,
) {
    crate::widgets::text_helpers::center_text_layout_vertically(layout, center_y);
    let _ = renderer.draw_text_layout(layout, color);
}
