//! 视觉框架描述：边距、填充、描边、圆角和阴影。
//!
//! `Frame` 不拥有子控件，它只计算内容区域与外框的关系，并由容器在渲染阶段使用。

use math::{Color32, CornerRadii, Rect, Stroke, Vec2};

use crate::image::{ImageHandle, NineSlice};
use crate::style::{FrameTheme, FrameVisuals, Theme};

/// Rust 与声明式构造共享、由主题管理的 Frame 预设。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FrameRole {
    #[default]
    None,
    Group,
    Window,
    Canvas,
    Surface,
    Elevated,
}

/// 引用图片句柄的九宫格画刷，保存边界切片和 tint，不拥有纹理。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSliceBrush {
    pub image: ImageHandle,
    pub slice: NineSlice,
    pub tint: Color32,
}

/// SDF 画刷的发光颜色和逻辑宽度参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdfGlow {
    pub color: Color32,
    pub width: f32,
}

/// 九宫格 SDF 画刷，组合距离范围、填充、描边和发光外观。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SdfBrush {
    pub image: ImageHandle,
    pub slice: NineSlice,
    pub distance_range: f32,
    pub fill: Color32,
    pub stroke: Option<Stroke>,
    pub glow: Option<SdfGlow>,
}

/// Frame 背景的绘制描述，选择纯色、普通图片或 SDF 九宫格。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum FrameBrush {
    #[default]
    None,
    Solid(Color32),
    NineSlice(NineSliceBrush),
    SdfNineSlice(SdfBrush),
}

/// 描述内容周围的额外空间和视觉装饰。
///
/// ```text
/// +-----------------^-------------------------------------- -+
/// |                 | outer_margin                        | |
/// |    +------------v----^------------------------------+ | |
/// |    |                 | stroke width                 | | |
/// |    |    +------------v---^---------------------+    | | |
/// |    |    |                | inner_margin        |    | | |
/// |    |    |    +-----------v----------------+    |    | | |
/// |    |    |    |             ^              |    |    | | |
/// |    |    |    |             |              |    |    | | |
/// |    |    |    |<------ content_size ------>|    |    | | |
/// |    |    |    |             |              |    |    | | |
/// |    |    |    |             v              |    |    | | |
/// |    |    |    +------- content_rect -------+    |    | | |
/// |    |    |                                      |    | | |
/// |    |    +-------------fill_rect ---------------+    | | |
/// |    |                                                | | |
/// |    +----------------- widget_rect ------------------+ | |
/// |                                                      | |
/// +---------------------- outer_rect ----------------------+ |
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    inner_margin: Margin,
    outer_margin: Margin,
    brush: FrameBrush,
    stroke: Option<Stroke>,
    rounding: CornerRadii,
    shadow: Shadow,
    effects: Option<SurfaceEffects>,
}

/// 从一个已分配外部矩形派生的归一化分层矩形。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRects {
    pub outer: Rect,
    pub widget: Rect,
    pub fill: Rect,
    pub content: Rect,
}

impl Frame {
    /// 没有额外间距或外观的 Frame。
    pub const fn none() -> Self {
        Self {
            inner_margin: Margin::ZERO,
            outer_margin: Margin::ZERO,
            brush: FrameBrush::None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
            effects: None,
        }
    }

    /// 按分组内容的默认值构造 Frame。
    pub fn group(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.group_inner_margin,
            style.spacing.group_outer_margin,
            style.visuals.group,
        )
    }

    /// 按浮动窗口的默认值构造 Frame。
    pub fn window(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.window_inner_margin,
            style.spacing.window_outer_margin,
            style.visuals.window,
        )
    }

    /// 按自由绘图画布的默认值构造 Frame。
    pub fn canvas(style: &FrameTheme) -> Self {
        Self::from_style(
            style.spacing.canvas_margin,
            Margin::ZERO,
            style.visuals.canvas,
        )
    }

    pub fn from_role(role: FrameRole, theme: &Theme) -> Self {
        match role {
            FrameRole::None => Self::none(),
            FrameRole::Group => Self::group(&theme.frame()),
            FrameRole::Window => Self::window(&theme.frame()),
            FrameRole::Canvas => Self::canvas(&theme.frame()),
            FrameRole::Surface => Self::none()
                .with_fill(theme.palette.surface)
                .with_rounding(theme.metrics.corner_radius),
            // elevated 是弹出面板预设：单表面 + 发丝边框 + L2 阴影。
            FrameRole::Elevated => Self::none()
                .with_fill(theme.palette.surface)
                .with_stroke(Stroke::new(1.0, theme.palette.border))
                .with_rounding(theme.metrics.overlay_corner_radius)
                .with_shadow(theme.shadow(crate::ShadowLevel::Popup)),
        }
    }

    fn from_style(inner: Margin, outer: Margin, visuals: FrameVisuals) -> Self {
        Self {
            inner_margin: inner,
            outer_margin: outer,
            brush: visuals.fill.map_or(FrameBrush::None, FrameBrush::Solid),
            stroke: visuals.stroke,
            rounding: visuals.rounding,
            shadow: visuals.shadow,
            effects: None,
        }
    }

    /// 替换内边距。
    pub fn with_inner_margin(mut self, margin: Margin) -> Self {
        self.inner_margin = margin;
        self
    }

    /// 替换外边距。
    pub fn with_outer_margin(mut self, margin: Margin) -> Self {
        self.outer_margin = margin;
        self
    }

    /// 设置填充色。
    pub fn with_fill(mut self, fill: impl Into<Option<Color32>>) -> Self {
        self.brush = fill.into().map_or(FrameBrush::None, FrameBrush::Solid);
        self
    }

    pub fn with_brush(mut self, brush: FrameBrush) -> Self {
        self.brush = brush;
        self
    }

    /// 设置描边样式。
    pub fn with_stroke(mut self, stroke: impl Into<Option<Stroke>>) -> Self {
        self.stroke = stroke.into();
        self
    }

    /// 设置 Frame 背景的绘制圆角。
    pub fn with_rounding(mut self, rounding: impl Into<CornerRadii>) -> Self {
        self.rounding = rounding.into();
        self
    }

    /// 替换阴影配置。
    pub fn with_shadow(mut self, shadow: Shadow) -> Self {
        self.shadow = shadow;
        self
    }

    /// 设置可选的表面视觉特效（内阴影、外阴影挖空、噪点、纹理等）。
    pub fn with_effects(mut self, effects: impl Into<Option<SurfaceEffects>>) -> Self {
        self.effects = effects.into();
        self
    }

    /// 将所有已存颜色乘以给定不透明度。
    pub fn multiply_alpha(mut self, alpha: f32) -> Self {
        let alpha = alpha.clamp(0.0, 1.0);
        self.brush = match self.brush {
            FrameBrush::None => FrameBrush::None,
            FrameBrush::Solid(fill) => FrameBrush::Solid(multiply_color_alpha(fill, alpha)),
            FrameBrush::NineSlice(mut brush) => {
                brush.tint = multiply_color_alpha(brush.tint, alpha);
                FrameBrush::NineSlice(brush)
            }
            FrameBrush::SdfNineSlice(mut brush) => {
                brush.fill = multiply_color_alpha(brush.fill, alpha);
                if let Some(mut stroke) = brush.stroke {
                    stroke.color = multiply_color_alpha(stroke.color, alpha);
                    brush.stroke = Some(stroke);
                }
                if let Some(mut glow) = brush.glow {
                    glow.color = multiply_color_alpha(glow.color, alpha);
                    brush.glow = Some(glow);
                }
                FrameBrush::SdfNineSlice(brush)
            }
        };
        if let Some(stroke) = self.stroke {
            self.stroke = Some(Stroke {
                color: multiply_color_alpha(stroke.color, alpha),
                ..stroke
            });
        }
        self.shadow.color = multiply_color_alpha(self.shadow.color, alpha);
        if let Some(mut effects) = self.effects {
            if let Some(inner) = effects.inner_shadow.as_mut() {
                inner.color = multiply_color_alpha(inner.color, alpha);
            }
            if let Some(noise) = effects.noise.as_mut() {
                noise.opacity *= alpha;
            }
            if let Some(texture) = effects.texture.as_mut() {
                texture.opacity *= alpha;
            }
            self.effects = Some(effects);
        }
        self
    }

    /// 读取内边距。
    pub const fn inner_margin(&self) -> Margin {
        self.inner_margin
    }

    /// 读取外边距。
    pub const fn outer_margin(&self) -> Margin {
        self.outer_margin
    }

    /// 读取可选填充色。
    pub const fn fill(&self) -> Option<Color32> {
        match self.brush {
            FrameBrush::Solid(fill) => Some(fill),
            FrameBrush::None | FrameBrush::NineSlice(_) | FrameBrush::SdfNineSlice(_) => None,
        }
    }

    pub const fn brush(&self) -> FrameBrush {
        self.brush
    }

    /// 读取可选描边。
    pub const fn stroke(&self) -> Option<Stroke> {
        self.stroke
    }

    /// 读取应用于 Frame 的圆角。
    pub const fn rounding(&self) -> CornerRadii {
        self.rounding
    }

    /// 读取阴影配置。
    pub const fn shadow(&self) -> Shadow {
        self.shadow
    }

    /// 读取可选表面视觉特效。
    pub const fn effects(&self) -> Option<SurfaceEffects> {
        self.effects
    }

    fn stroke_margin(&self) -> Margin {
        Margin::same(self.stroke.map(|stroke| stroke.width).unwrap_or(0.0))
    }

    /// 解析各层矩形，并保证受约束矩形有效。
    pub fn layout_rects(&self, outer: Rect) -> FrameRects {
        let widget = self.outer_margin.shrink_rect_clamped(outer);
        let fill = self.stroke_margin().shrink_rect_clamped(widget);
        let content = self.inner_margin.shrink_rect_clamped(fill);
        FrameRects {
            outer,
            widget,
            fill,
            content,
        }
    }

    /// 内边距、描边与外边距的总尺寸贡献。
    pub fn total_margin(&self) -> Margin {
        self.inner_margin + self.stroke_margin() + self.outer_margin
    }

    /// 将内容矩形扩展到填充矩形。
    pub fn fill_rect(&self, content_rect: Rect) -> Rect {
        self.inner_margin.expand_rect(content_rect)
    }

    /// 将内容矩形扩展到交互控件矩形。
    pub fn widget_rect(&self, content_rect: Rect) -> Rect {
        self.stroke_margin()
            .expand_rect(self.fill_rect(content_rect))
    }

    /// 将内容矩形扩展到父布局预留的外部矩形。
    pub fn outer_rect(&self, content_rect: Rect) -> Rect {
        self.outer_margin
            .expand_rect(self.widget_rect(content_rect))
    }

    /// 将外部矩形收缩回内容矩形。
    pub fn content_rect_from_outer(&self, outer_rect: Rect) -> Rect {
        self.layout_rects(outer_rect).content
    }
}

/// 矩形每一侧的额外空间。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margin {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Margin {
    pub const ZERO: Self = Self::same(0.0);

    pub const fn new(left: f32, right: f32, top: f32, bottom: f32) -> Self {
        Self {
            left,
            right,
            top,
            bottom,
        }
    }

    pub const fn same(value: f32) -> Self {
        Self::new(value, value, value, value)
    }

    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self::new(horizontal, horizontal, vertical, vertical)
    }

    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    pub fn expand_rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(
            Vec2::new(rect.min.x - self.left, rect.min.y - self.top),
            Vec2::new(rect.max.x + self.right, rect.max.y + self.bottom),
        )
    }

    pub fn shrink_rect(self, rect: Rect) -> Rect {
        Rect::from_min_max(
            Vec2::new(rect.min.x + self.left, rect.min.y + self.top),
            Vec2::new(rect.max.x - self.right, rect.max.y - self.bottom),
        )
    }

    /// 收缩矩形；某轴空间不足时在中心折叠为零。
    pub fn shrink_rect_clamped(self, rect: Rect) -> Rect {
        let shrunk = self.shrink_rect(rect);
        let center = (rect.min + rect.max) * 0.5;
        Rect::from_min_max(
            Vec2::new(
                if shrunk.min.x <= shrunk.max.x {
                    shrunk.min.x
                } else {
                    center.x
                },
                if shrunk.min.y <= shrunk.max.y {
                    shrunk.min.y
                } else {
                    center.y
                },
            ),
            Vec2::new(
                if shrunk.min.x <= shrunk.max.x {
                    shrunk.max.x
                } else {
                    center.x
                },
                if shrunk.min.y <= shrunk.max.y {
                    shrunk.max.y
                } else {
                    center.y
                },
            ),
        )
    }
}

impl Default for Margin {
    fn default() -> Self {
        Self::ZERO
    }
}

impl core::ops::Add for Margin {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self::new(
            self.left + rhs.left,
            self.right + rhs.right,
            self.top + rhs.top,
            self.bottom + rhs.bottom,
        )
    }
}

impl core::ops::AddAssign for Margin {
    fn add_assign(&mut self, rhs: Self) {
        self.left += rhs.left;
        self.right += rhs.right;
        self.top += rhs.top;
        self.bottom += rhs.bottom;
    }
}

/// 应用于 Frame 背景的投影参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub offset: Vec2,
    pub spread: f32,
    pub blur: f32,
    pub color: Color32,
}

impl Shadow {
    pub const NONE: Self = Self {
        offset: Vec2::new(0.0, 0.0),
        spread: 0.0,
        blur: 0.0,
        color: Color32::transparent(),
    };
}

/// 噪点颗粒模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NoiseMode {
    #[default]
    Mono,
    Duo,
    MultiColor,
}

/// 程序化噪点特效参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoiseEffect {
    pub mode: NoiseMode,
    /// 颗粒尺寸（逻辑像素，`1.0..=8.0`）。
    pub size: f32,
    /// 叠加不透明度（`0.0..=1.0`）。
    pub opacity: f32,
}

impl Default for NoiseEffect {
    fn default() -> Self {
        Self {
            mode: NoiseMode::Mono,
            size: 1.5,
            opacity: 0.16,
        }
    }
}

/// 程序化纹理类型。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextureKind {
    #[default]
    Paper,
    Linen,
    Dots,
}

/// 程序化纹理特效参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureEffect {
    pub kind: TextureKind,
    /// 叠加不透明度（`0.0..=1.0`）。
    pub opacity: f32,
    /// 纹理缩放倍率（`0.4..=3.0`）。
    pub scale: f32,
    /// 粗糙度 / 颗粒感（`0.0..=1.0`）。
    pub roughness: f32,
}

impl Default for TextureEffect {
    fn default() -> Self {
        Self {
            kind: TextureKind::Paper,
            opacity: 0.4,
            scale: 1.0,
            roughness: 0.55,
        }
    }
}

/// 圆角矩形内阴影参数（语义对齐 Figma Inner Shadow）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InnerShadow {
    pub offset: Vec2,
    pub spread: f32,
    pub blur: f32,
    pub color: Color32,
}

impl InnerShadow {
    pub const NONE: Self = Self {
        offset: Vec2::new(0.0, 0.0),
        spread: 0.0,
        blur: 0.0,
        color: Color32::transparent(),
    };

    pub fn is_visible(&self) -> bool {
        self.color.a() > 0
            && (self.blur > 0.0
                || self.spread.abs() > f32::EPSILON
                || self.offset.length_squared() > f32::EPSILON)
    }
}

/// 均匀 / 渐进模糊参数（Phase 2/3 使用）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BlurEffect {
    Uniform {
        radius: f32,
    },
    Progressive {
        start: f32,
        end: f32,
        angle_deg: f32,
    },
}

/// 编译期互斥的背景采样特效（Phase 3 使用）：`BackgroundBlur` 与 `Glass` 二选一。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackdropEffect {
    BackgroundBlur {
        blur: BlurEffect,
        /// 饱和度倍率（`1.0` 为原饱和度，范围 `0.0..=2.5`）。
        saturation: f32,
    },
    Glass {
        refraction: f32,
        depth: f32,
        dispersion: f32,
        frost: f32,
        angle_deg: f32,
    },
}

/// 固定槽位、零堆分配、全 `Copy` 的表面视觉特效集合。
///
/// 由 `Frame`（UI 控件/主题）和蓝图画布卡片（`Renderer::draw_rounded_surface`）共用。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceEffects {
    /// 外阴影是否透出在卡片内部透明区域后方（默认 `true`，对齐现有行为；`false` 时执行精确挖空）。
    pub drop_shadow_show_behind: bool,
    pub inner_shadow: Option<InnerShadow>,
    pub layer_blur: Option<BlurEffect>,
    pub backdrop: Option<BackdropEffect>,
    pub noise: Option<NoiseEffect>,
    pub texture: Option<TextureEffect>,
}

impl Default for SurfaceEffects {
    fn default() -> Self {
        Self {
            drop_shadow_show_behind: true,
            inner_shadow: None,
            layer_blur: None,
            backdrop: None,
            noise: None,
            texture: None,
        }
    }
}

impl SurfaceEffects {
    pub fn is_empty(&self) -> bool {
        self.drop_shadow_show_behind
            && self.inner_shadow.is_none_or(|s| !s.is_visible())
            && self.layer_blur.is_none()
            && self.backdrop.is_none()
            && self.noise.is_none_or(|n| n.opacity <= f32::EPSILON)
            && self.texture.is_none_or(|t| t.opacity <= f32::EPSILON)
    }

    pub fn with_drop_shadow_show_behind(mut self, show_behind: bool) -> Self {
        self.drop_shadow_show_behind = show_behind;
        self
    }

    pub fn with_inner_shadow(mut self, inner_shadow: Option<InnerShadow>) -> Self {
        self.inner_shadow = inner_shadow;
        self
    }

    pub fn with_noise(mut self, noise: Option<NoiseEffect>) -> Self {
        self.noise = noise;
        self
    }

    pub fn with_texture(mut self, texture: Option<TextureEffect>) -> Self {
        self.texture = texture;
        self
    }

    pub fn with_layer_blur(mut self, layer_blur: Option<BlurEffect>) -> Self {
        self.layer_blur = layer_blur;
        self
    }

    pub fn with_backdrop(mut self, backdrop: Option<BackdropEffect>) -> Self {
        self.backdrop = backdrop;
        self
    }
}

fn multiply_color_alpha(color: Color32, alpha: f32) -> Color32 {
    let [r, g, b, a] = color.to_rgba();
    let new_alpha = ((a as f32 * alpha).round().clamp(0.0, 255.0)) as u8;
    Color32::from_rgba_unmultiplied(r, g, b, new_alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_follow_expected_expansion() {
        let style = FrameTheme::default();
        let frame = Frame::group(&style)
            .with_inner_margin(Margin::symmetric(4.0, 2.0))
            .with_outer_margin(Margin::same(3.0))
            .with_stroke(Stroke::new(2.0, Color32::white()));

        let content = Rect::from_min_max(Vec2::new(10.0, 10.0), Vec2::new(30.0, 30.0));
        let fill = frame.fill_rect(content);
        let widget = frame.widget_rect(content);
        let outer = frame.outer_rect(content);

        assert_eq!(fill.min, Vec2::new(6.0, 8.0));
        assert_eq!(fill.max, Vec2::new(34.0, 32.0));
        assert_eq!(widget.min, Vec2::new(4.0, 6.0));
        assert_eq!(widget.max, Vec2::new(36.0, 34.0));
        assert_eq!(outer.min, Vec2::new(1.0, 3.0));
        assert_eq!(outer.max, Vec2::new(39.0, 37.0));

        let reconstructed = frame.content_rect_from_outer(outer);
        assert_eq!(reconstructed, content);
    }

    #[test]
    fn multiply_alpha_scales_all_colors() {
        let shadow_color = Color32::from_rgba_unmultiplied(10, 20, 30, 200);
        let frame = Frame::none()
            .with_fill(Color32::from_rgba_unmultiplied(100, 110, 120, 220))
            .with_stroke(Stroke::new(
                4.0,
                Color32::from_rgba_unmultiplied(30, 40, 50, 180),
            ))
            .with_shadow(Shadow {
                offset: Vec2::new(1.0, 1.0),
                spread: 2.0,
                blur: 6.0,
                color: shadow_color,
            })
            .multiply_alpha(0.5);

        assert_eq!(frame.fill().unwrap().to_rgba()[3], 110);
        assert_eq!(frame.stroke().unwrap().color.to_rgba()[3], 90);
        assert_eq!(frame.shadow().color.to_rgba()[3], 100);
    }

    #[test]
    fn constrained_rectangles_collapse_without_inverting() {
        let frame = Frame::none()
            .with_inner_margin(Margin::same(20.0))
            .with_outer_margin(Margin::same(20.0))
            .with_stroke(Stroke::new(10.0, Color32::white()));
        let rects = frame.layout_rects(Rect::from_min_max(Vec2::ZERO, Vec2::new(12.0, 8.0)));

        for rect in [rects.widget, rects.fill, rects.content] {
            assert!(rect.min.x <= rect.max.x);
            assert!(rect.min.y <= rect.max.y);
            assert!(rect.width() >= 0.0);
            assert!(rect.height() >= 0.0);
        }
        assert_eq!(rects.content.width(), 0.0);
        assert_eq!(rects.content.height(), 0.0);
    }
}
