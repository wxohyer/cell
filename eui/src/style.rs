//! 可复用的主题样式，集中描述间距、颜色、描边、圆角和阴影。

use math::{Color32, CornerRadii, Stroke, Vec2};
use thiserror::Error;

use crate::{
    font::{FontRole, FontWeight},
    frame::{Margin, Shadow},
    motion::{MotionPreset, MotionTheme},
};

/// 完整 EUI 主题的高层配色模式。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// 主题布局密度选择，影响共享尺寸而不改变控件业务状态。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ThemeDensity {
    #[default]
    Compact,
    Comfortable,
}

/// 浮层阴影层级。所有浮窗类控件的默认阴影只引用档位，不写死数值；
/// 档位数值见 `Theme::shadow` 与 eui/docs/CONTRACTS.md 的浮层阴影规范。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShadowLevel {
    /// 静态卡片（Panel/Frame group 类）：极轻，只托起不抢戏。
    Card,
    /// L1 提示层：Tooltip。
    Tooltip,
    /// L2 弹出层：Popover、菜单、右键菜单及各类下拉弹层。
    Popup,
    /// L3 窗口层：Window、Modal、Drawer（Drawer 只借 alpha/blur，方向按贴边）。
    Window,
}

/// 组件稀疏样式补丁中的一个字段。
///
/// `Inherited` 跟随当前主题；`Override` 在切换主题时保留显式 Rust 或声明式值。
/// 以 `Option<T>` 为载荷时，还可区分“继承”与显式 `none`。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StyleOverride<T> {
    #[default]
    Inherited,
    Override(T),
}

impl<T> StyleOverride<T> {
    pub const fn inherited() -> Self {
        Self::Inherited
    }

    pub const fn explicit(value: T) -> Self {
        Self::Override(value)
    }

    pub const fn is_inherited(&self) -> bool {
        matches!(self, Self::Inherited)
    }

    pub fn resolve(self, inherited: T) -> T {
        match self {
            Self::Inherited => inherited,
            Self::Override(value) => value,
        }
    }
}

/// 作者输入的 sRGB 颜色；仅在 GPU 上传边界转换为线性颜色。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SrgbColor([u8; 4]);

impl SrgbColor {
    pub const fn rgb(red: u8, green: u8, blue: u8) -> Self {
        Self([red, green, blue, u8::MAX])
    }

    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self([red, green, blue, alpha])
    }

    /// 读取作者 sRGB 颜色对应的 Color32，不在此执行线性化。
    pub fn resolve(self) -> Color32 {
        Color32::from_rgba_unmultiplied(self.0[0], self.0[1], self.0[2], self.0[3])
    }
}

/// 从作者提供的 sRGB 字节构造语义 UI 颜色。
pub fn color_from_srgb(red: u8, green: u8, blue: u8) -> Color32 {
    color_from_srgb_rgba(red, green, blue, u8::MAX)
}

pub fn color_from_srgb_rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// 作者侧语义颜色定义，保留 sRGB 字节供完整主题校验与解析。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ThemePaletteDefinition {
    /// 应用外壳（顶栏／侧栏）底色，与舞台 canvas、卡片 surface 拉开明度档。
    pub shell: SrgbColor,
    pub canvas: SrgbColor,
    pub surface: SrgbColor,
    pub elevated: SrgbColor,
    pub field: SrgbColor,
    pub border: SrgbColor,
    pub text: SrgbColor,
    pub muted: SrgbColor,
    pub accent: SrgbColor,
    pub on_accent: SrgbColor,
    pub success: SrgbColor,
    pub warning: SrgbColor,
    pub danger: SrgbColor,
}

impl ThemePaletteDefinition {
    /// 将作者 sRGB 字节转换为语义颜色值，保持到 GPU 上传边界才线性化。
    pub fn resolve(self) -> ThemePalette {
        ThemePalette {
            shell: self.shell.resolve(),
            canvas: self.canvas.resolve(),
            surface: self.surface.resolve(),
            elevated: self.elevated.resolve(),
            field: self.field.resolve(),
            border: self.border.resolve(),
            text: self.text.resolve(),
            muted: self.muted.resolve(),
            accent: self.accent.resolve(),
            on_accent: self.on_accent.resolve(),
            success: self.success.resolve(),
            warning: self.warning.resolve(),
            danger: self.danger.resolve(),
        }
    }
}

/// 控件共享的语义颜色。控件按颜色角色取值，不内嵌产品专用颜色常量。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub shell: Color32,
    pub canvas: Color32,
    pub surface: Color32,
    pub elevated: Color32,
    pub field: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

impl ThemePalette {
    /// 在主题的 sRGB 字节空间内派生色阶。用于不透明令牌，不做绘制时的 alpha 合成。
    pub fn blend(base: Color32, ink: Color32, amount: f32) -> Color32 {
        let amount = amount.clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
        Color32::from_rgba_unmultiplied(
            mix(base.r(), ink.r()),
            mix(base.g(), ink.g()),
            mix(base.b(), ink.b()),
            mix(base.a(), ink.a()),
        )
    }

    /// 选中的导航项底色，与普通悬停表面区分。
    pub fn selection_surface(&self) -> Color32 {
        Self::blend(self.surface, self.accent, 0.11)
    }
}

/// 控件设计语言中共享的尺寸令牌。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeMetrics {
    pub control_height_compact: f32,
    pub control_height: f32,
    pub control_height_emphasized: f32,
    pub corner_radius: f32,
    pub overlay_corner_radius: f32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub spacing: f32,
}

/// 主题管理控件使用的语义字体角色。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TypographyToken {
    pub font_role: FontRole,
    pub font_size: f32,
    /// 应用于字号的无量纲行高倍率。
    pub line_height: f32,
}

/// 主题各语义角色的排版令牌集合，不拥有字体数据或字形缓存。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeTypography {
    pub ui: FontRole,
    pub body: FontRole,
    pub title: FontRole,
    pub code: FontRole,
    pub monospace: FontRole,
    pub text: TypographyToken,
    pub paragraph: TypographyToken,
    pub titles: [TypographyToken; 5],
    pub strong_weight: FontWeight,
}

impl Default for ThemeTypography {
    fn default() -> Self {
        Self {
            ui: FontRole::Ui,
            body: FontRole::Body,
            title: FontRole::Title,
            code: FontRole::Code,
            monospace: FontRole::Monospace,
            text: TypographyToken {
                font_role: FontRole::Body,
                font_size: 14.0,
                line_height: 1.571_428_5,
            },
            paragraph: TypographyToken {
                font_role: FontRole::Body,
                font_size: 14.0,
                line_height: 1.571_428_5,
            },
            titles: [
                TypographyToken {
                    font_role: FontRole::Title,
                    font_size: 38.0,
                    line_height: 1.210_526_3,
                },
                TypographyToken {
                    font_role: FontRole::Title,
                    font_size: 30.0,
                    line_height: 1.266_666_7,
                },
                TypographyToken {
                    font_role: FontRole::Title,
                    font_size: 24.0,
                    line_height: 1.333_333_4,
                },
                TypographyToken {
                    font_role: FontRole::Title,
                    font_size: 20.0,
                    line_height: 1.4,
                },
                TypographyToken {
                    font_role: FontRole::Title,
                    font_size: 16.0,
                    line_height: 1.5,
                },
            ],
            strong_weight: FontWeight::SEMIBOLD,
        }
    }
}

impl ThemeTypography {
    /// 按标题级别选择排版令牌，超出范围的级别钳制到有效端点。
    pub fn title(self, level: u8) -> TypographyToken {
        self.titles[usize::from(level.clamp(1, 5) - 1)]
    }
}

/// 作者侧主题定义，拥有可验证的配色、尺寸、排版与动画参数。
/// 此处从作者 sRGB 值解析语义颜色，仅在渲染上传边界转为线性颜色。
#[derive(Clone, Copy, Debug)]
pub struct ThemeDefinition {
    pub mode: ThemeMode,
    pub density: ThemeDensity,
    pub palette: ThemePaletteDefinition,
    pub metrics: ThemeMetrics,
    pub typography: ThemeTypography,
    pub motion: MotionTheme,
}

impl ThemeDefinition {
    /// 创建深色作者主题定义，尚未替换任何运行中 Scene。
    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            density: ThemeDensity::Compact,
            palette: ThemePaletteDefinition {
                shell: SrgbColor::rgb(0x27, 0x2f, 0x3e),
                canvas: SrgbColor::rgb(0x15, 0x18, 0x1e),
                surface: SrgbColor::rgb(0x21, 0x25, 0x2c),
                elevated: SrgbColor::rgb(0x2d, 0x33, 0x3d),
                field: SrgbColor::rgb(0x19, 0x1c, 0x23),
                border: SrgbColor::rgb(0x39, 0x3f, 0x4a),
                text: SrgbColor::rgb(0xe8, 0xed, 0xf5),
                muted: SrgbColor::rgb(0xa7, 0xb2, 0xc2),
                accent: SrgbColor::rgb(0x85, 0xb6, 0xff),
                on_accent: SrgbColor::rgb(0x10, 0x1b, 0x2f),
                success: SrgbColor::rgb(0x6d, 0xd4, 0xa6),
                warning: SrgbColor::rgb(0xf2, 0xbf, 0x72),
                danger: SrgbColor::rgb(0xff, 0x85, 0x8e),
            },
            metrics: ThemeMetrics::default(),
            typography: ThemeTypography::default(),
            motion: MotionTheme::default(),
        }
    }

    /// 创建浅色作者主题定义，使用对应语义配色和默认排版/动画。
    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            density: ThemeDensity::Compact,
            palette: ThemePaletteDefinition {
                shell: SrgbColor::rgb(0xd9, 0xe2, 0xef),
                canvas: SrgbColor::rgb(0xed, 0xf1, 0xf6),
                surface: SrgbColor::rgb(0xff, 0xff, 0xff),
                elevated: SrgbColor::rgb(0xe5, 0xeb, 0xf3),
                field: SrgbColor::rgb(0xf6, 0xf8, 0xfb),
                border: SrgbColor::rgb(0xca, 0xd3, 0xdf),
                text: SrgbColor::rgb(0x1c, 0x29, 0x3d),
                muted: SrgbColor::rgb(0x53, 0x64, 0x7b),
                accent: SrgbColor::rgb(0x20, 0x5a, 0xce),
                on_accent: SrgbColor::rgb(0xff, 0xff, 0xff),
                success: SrgbColor::rgb(0x11, 0x6e, 0x50),
                warning: SrgbColor::rgb(0x94, 0x52, 0x07),
                danger: SrgbColor::rgb(0xb4, 0x26, 0x41),
            },
            metrics: ThemeMetrics::default(),
            typography: ThemeTypography::default(),
            motion: MotionTheme::default(),
        }
    }

    /// 设置减少动画偏好；解析后由控件共享动画参数消费。
    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.motion = self.motion.with_reduced_motion(reduced_motion);
        self
    }

    /// 切换主题动效预设（Tool / Expressive / Reduced）。
    pub fn with_motion_preset(mut self, preset: MotionPreset) -> Self {
        self.motion = self.motion.with_preset(preset);
        self
    }

    /// 切换密度并同步替换共享尺寸令牌。
    pub fn with_density(mut self, density: ThemeDensity) -> Self {
        self.density = density;
        self.metrics = ThemeMetrics::for_density(density);
        self
    }

    /// 解析 sRGB 配色并校验完整主题；失败不生成可安装的运行时主题。
    pub fn resolve(self) -> Result<Theme, ThemeValidationError> {
        let palette = self.palette.resolve();
        let theme = Theme {
            mode: self.mode,
            density: self.density,
            palette,
            metrics: self.metrics,
            typography: self.typography,
            motion: self.motion,
        };
        theme.validate()?;
        Ok(theme)
    }
}

/// 可在运行时完整切换的 EUI 主题。
/// 由已校验的主题定义解析而来；Scene 将它应用到控件，显式样式覆盖仍由控件保留。
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub mode: ThemeMode,
    pub density: ThemeDensity,
    pub palette: ThemePalette,
    pub metrics: ThemeMetrics,
    pub typography: ThemeTypography,
    pub motion: MotionTheme,
}

/// 主题整体替换前的校验失败；失败时 Scene 保留此前主题。
#[derive(Clone, Copy, Debug, Error, PartialEq)]
pub enum ThemeValidationError {
    #[error("theme metric '{name}' must be finite and {requirement}, got {value}")]
    InvalidMetric {
        name: &'static str,
        value: f32,
        requirement: &'static str,
    },
    #[error("theme palette role '{role}' must be opaque")]
    TranslucentPaletteRole { role: &'static str },
    #[error("theme contrast for '{role}' is {actual:.2}, below required {required:.2}")]
    InsufficientContrast {
        role: &'static str,
        actual: f32,
        required: f32,
    },
}

impl Theme {
    /// 采用 EUI 控件系统设计中的深色编辑器配色。
    pub fn dark() -> Self {
        ThemeDefinition::dark()
            .resolve()
            .expect("built-in dark theme")
    }

    /// 与深色设计对应的中性浅色配色，保持相当的对比度与语义含义。
    pub fn light() -> Self {
        ThemeDefinition::light()
            .resolve()
            .expect("built-in light theme")
    }

    /// 返回修改了减少动画偏好的主题副本；安装到 Scene 后才影响运行控件。
    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.motion = self.motion.with_reduced_motion(reduced_motion);
        self
    }

    /// 返回切换了动效预设的主题副本；安装到 Scene 后支持运行时热切换，不重建 GPU 管线。
    pub fn with_motion_preset(mut self, preset: MotionPreset) -> Self {
        self.motion = self.motion.with_preset(preset);
        self
    }

    /// 返回在当前深浅色背景表面（surface / elevated）上具备足够可读性的强调色文字墨色。
    /// 当主题的 `accent` 在暗底上对比度不足 4.5:1（例如自定义深蓝 `#2563EB`）时，自动向白色提亮，
    /// 同时不影响实心主按钮的 `palette.accent` 填充色与 `palette.on_accent` 文字色。
    pub fn accent_ink(&self) -> Color32 {
        if self.mode == ThemeMode::Dark
            && contrast_ratio(self.palette.accent, self.palette.surface) < 4.5
        {
            ThemePalette::blend(self.palette.accent, Color32::from_rgb(255, 255, 255), 0.42)
        } else {
            self.palette.accent
        }
    }

    /// 从当前语义调色板按需派生 Frame 预设，
    /// 避免公开配色被修改后留下失效的第二份颜色副本。
    pub fn frame(&self) -> FrameTheme {
        FrameTheme::from_theme(self.mode, self.palette)
    }

    /// 浮层阴影规范的唯一数值来源：同档一致、跨档可辨。
    /// 浅色阴影带冷色调（#1C2940 系）避免发灰；深色用纯黑更高 alpha
    /// 才能在暗底上读出层级。Window 档锚定浮动窗口定版值（46/32）。
    pub fn shadow(&self, level: ShadowLevel) -> Shadow {
        Self::shadow_for(self.mode, level)
    }

    /// 按模式取档位阴影，供只有 mode/palette 的派生路径使用。
    pub fn shadow_for(mode: ThemeMode, level: ShadowLevel) -> Shadow {
        let (offset_y, blur, light_alpha, dark_alpha) = match level {
            ShadowLevel::Card => (4.0, 16.0, 26, 56),
            ShadowLevel::Tooltip => (3.0, 12.0, 30, 64),
            ShadowLevel::Popup => (6.0, 24.0, 40, 84),
            ShadowLevel::Window => (12.0, 32.0, 46, 96),
        };
        let color = match mode {
            ThemeMode::Light => {
                Color32::from_rgba_unmultiplied(0x1C, 0x29, 0x40, light_alpha)
            }
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(0, 0, 0, dark_alpha),
        };
        Shadow {
            offset: Vec2::new(0.0, offset_y),
            spread: 0.0,
            blur,
            color,
        }
    }

    /// 校验所有运行时主题必须满足的不变量。
    pub fn validate(&self) -> Result<(), ThemeValidationError> {
        let positive = [
            (
                "control_height_compact",
                self.metrics.control_height_compact,
            ),
            ("control_height", self.metrics.control_height),
            (
                "control_height_emphasized",
                self.metrics.control_height_emphasized,
            ),
            ("corner_radius", self.metrics.corner_radius),
            ("overlay_corner_radius", self.metrics.overlay_corner_radius),
            ("focus_ring_width", self.metrics.focus_ring_width),
        ];
        for (name, value) in positive {
            if !value.is_finite() || value <= 0.0 {
                return Err(ThemeValidationError::InvalidMetric {
                    name,
                    value,
                    requirement: "greater than zero",
                });
            }
        }
        for (name, value) in [
            ("focus_ring_gap", self.metrics.focus_ring_gap),
            ("spacing", self.metrics.spacing),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(ThemeValidationError::InvalidMetric {
                    name,
                    value,
                    requirement: "non-negative",
                });
            }
        }

        for (name, value) in [
            ("typography.text.font_size", self.typography.text.font_size),
            (
                "typography.text.line_height",
                self.typography.text.line_height,
            ),
            (
                "typography.paragraph.font_size",
                self.typography.paragraph.font_size,
            ),
            (
                "typography.paragraph.line_height",
                self.typography.paragraph.line_height,
            ),
            (
                "typography.title1.font_size",
                self.typography.titles[0].font_size,
            ),
            (
                "typography.title1.line_height",
                self.typography.titles[0].line_height,
            ),
            (
                "typography.title2.font_size",
                self.typography.titles[1].font_size,
            ),
            (
                "typography.title2.line_height",
                self.typography.titles[1].line_height,
            ),
            (
                "typography.title3.font_size",
                self.typography.titles[2].font_size,
            ),
            (
                "typography.title3.line_height",
                self.typography.titles[2].line_height,
            ),
            (
                "typography.title4.font_size",
                self.typography.titles[3].font_size,
            ),
            (
                "typography.title4.line_height",
                self.typography.titles[3].line_height,
            ),
            (
                "typography.title5.font_size",
                self.typography.titles[4].font_size,
            ),
            (
                "typography.title5.line_height",
                self.typography.titles[4].line_height,
            ),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(ThemeValidationError::InvalidMetric {
                    name,
                    value,
                    requirement: "greater than zero",
                });
            }
        }

        for (role, color) in [
            ("shell", self.palette.shell),
            ("canvas", self.palette.canvas),
            ("surface", self.palette.surface),
            ("elevated", self.palette.elevated),
            ("field", self.palette.field),
            ("border", self.palette.border),
            ("text", self.palette.text),
            ("muted", self.palette.muted),
            ("accent", self.palette.accent),
            ("on_accent", self.palette.on_accent),
            ("success", self.palette.success),
            ("warning", self.palette.warning),
            ("danger", self.palette.danger),
        ] {
            if color.a() != u8::MAX {
                return Err(ThemeValidationError::TranslucentPaletteRole { role });
            }
        }

        for (role, foreground, required) in [
            ("text_on_surface", self.palette.text, 4.5),
            ("muted_on_surface", self.palette.muted, 4.5),
            ("text_on_canvas", self.palette.text, 4.5),
            ("on_accent", self.palette.on_accent, 4.5),
        ] {
            let background = match role {
                "text_on_canvas" => self.palette.canvas,
                "on_accent" => self.palette.accent,
                _ => self.palette.surface,
            };
            let actual = contrast_ratio(foreground, background);
            if actual < required {
                return Err(ThemeValidationError::InsufficientContrast {
                    role,
                    actual,
                    required,
                });
            }
        }
        Ok(())
    }
}

/// 按 WCAG 相对亮度计算语义 sRGB 颜色的对比度。
pub fn contrast_ratio(left: Color32, right: Color32) -> f32 {
    fn luminance(color: Color32) -> f32 {
        fn linear(channel: u8) -> f32 {
            let value = channel as f32 / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }
    let left = luminance(left);
    let right = luminance(right);
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl eui_declarative::ThemeTokenResolver for Theme {
    fn resolve_token(&self, name: &str) -> Result<String, eui_declarative::DeclarativeError> {
        let palette = self.palette;
        let color = match name {
            "color.shell" => Some(palette.shell),
            "color.canvas" => Some(palette.canvas),
            "color.surface" => Some(palette.surface),
            "color.elevated" => Some(palette.elevated),
            "color.field" => Some(palette.field),
            "color.border" => Some(palette.border),
            "color.text" => Some(palette.text),
            "color.muted" => Some(palette.muted),
            "color.accent" => Some(palette.accent),
            "color.on-accent" => Some(palette.on_accent),
            "color.success" => Some(palette.success),
            "color.warning" => Some(palette.warning),
            "color.danger" => Some(palette.danger),
            "shadow.card-color" => Some(self.shadow(ShadowLevel::Card).color),
            "shadow.tooltip-color" => Some(self.shadow(ShadowLevel::Tooltip).color),
            "shadow.popup-color" => Some(self.shadow(ShadowLevel::Popup).color),
            "shadow.window-color" => Some(self.shadow(ShadowLevel::Window).color),
            _ => None,
        };
        if let Some(color) = color {
            let [red, green, blue, alpha] = color.to_rgba();
            return Ok(if alpha == u8::MAX {
                format!("#{red:02X}{green:02X}{blue:02X}")
            } else {
                format!("#{red:02X}{green:02X}{blue:02X}{alpha:02X}")
            });
        }
        let offset = match name {
            "shadow.card-offset" => Some(ShadowLevel::Card),
            "shadow.tooltip-offset" => Some(ShadowLevel::Tooltip),
            "shadow.popup-offset" => Some(ShadowLevel::Popup),
            "shadow.window-offset" => Some(ShadowLevel::Window),
            _ => None,
        };
        if let Some(level) = offset {
            let shadow = self.shadow(level);
            return Ok(format!("{} {}", shadow.offset.x, shadow.offset.y));
        }
        let number = match name {
            "metric.control-height-compact" => Some(self.metrics.control_height_compact),
            "metric.control-height" => Some(self.metrics.control_height),
            "metric.control-height-emphasized" => Some(self.metrics.control_height_emphasized),
            "metric.corner-radius" => Some(self.metrics.corner_radius),
            "metric.overlay-corner-radius" => Some(self.metrics.overlay_corner_radius),
            "metric.focus-ring-width" => Some(self.metrics.focus_ring_width),
            "metric.focus-ring-gap" => Some(self.metrics.focus_ring_gap),
            "metric.spacing" => Some(self.metrics.spacing),
            "shadow.card-blur" => Some(self.shadow(ShadowLevel::Card).blur),
            "shadow.tooltip-blur" => Some(self.shadow(ShadowLevel::Tooltip).blur),
            "shadow.popup-blur" => Some(self.shadow(ShadowLevel::Popup).blur),
            "shadow.window-blur" => Some(self.shadow(ShadowLevel::Window).blur),
            "typography.text-size" => Some(self.typography.text.font_size),
            "typography.text-line-height" => Some(self.typography.text.line_height),
            "typography.paragraph-size" => Some(self.typography.paragraph.font_size),
            "typography.paragraph-line-height" => Some(self.typography.paragraph.line_height),
            "typography.title-1-size" => Some(self.typography.title(1).font_size),
            "typography.title-2-size" => Some(self.typography.title(2).font_size),
            "typography.title-3-size" => Some(self.typography.title(3).font_size),
            "typography.title-4-size" => Some(self.typography.title(4).font_size),
            "typography.title-5-size" => Some(self.typography.title(5).font_size),
            _ => None,
        };
        number
            .map(|value| value.to_string())
            .ok_or_else(|| eui_declarative::DeclarativeError::Css(format!("unknown theme token '{name}'")))
    }
}

impl Default for ThemeMetrics {
    fn default() -> Self {
        Self {
            control_height_compact: 28.0,
            control_height: 32.0,
            control_height_emphasized: 40.0,
            corner_radius: 6.0,
            overlay_corner_radius: 10.0,
            focus_ring_width: 2.0,
            focus_ring_gap: 2.0,
            spacing: 8.0,
        }
    }
}

impl ThemeMetrics {
    /// 按紧凑或舒适密度派生共享尺寸令牌，不读取控件状态。
    pub fn for_density(density: ThemeDensity) -> Self {
        match density {
            ThemeDensity::Compact => Self::default(),
            ThemeDensity::Comfortable => Self {
                control_height_compact: 32.0,
                control_height: 36.0,
                control_height_emphasized: 44.0,
                spacing: 10.0,
                ..Self::default()
            },
        }
    }
}

/// 用于构建统一视觉框架的共享样式信息。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct FrameTheme {
    pub spacing: Spacing,
    pub visuals: Visuals,
}

impl FrameTheme {
    /// 从主题模式和语义配色派生各 Frame 角色预设，不保留另一份独立主题权威。
    pub fn from_theme(mode: ThemeMode, palette: ThemePalette) -> Self {
        let shadow = Theme::shadow_for(mode, ShadowLevel::Window);
        Self {
            spacing: Spacing::default(),
            visuals: Visuals {
                none: FrameVisuals::none(),
                // group 是布局内分组：靠边框分界，不带阴影，避免嵌套时层层投影。
                group: FrameVisuals {
                    fill: Some(palette.surface),
                    stroke: Some(Stroke::new(1.0, palette.border)),
                    rounding: CornerRadii::same(8.0),
                    shadow: Shadow::NONE,
                },
                // window 与浮动 Window 同档：单表面 surface、圆角 12、L3 阴影。
                window: FrameVisuals {
                    fill: Some(palette.surface),
                    stroke: Some(Stroke::new(1.0, palette.border)),
                    rounding: CornerRadii::same(12.0),
                    shadow,
                },
                canvas: FrameVisuals {
                    fill: Some(palette.canvas),
                    stroke: None,
                    rounding: CornerRadii::ZERO,
                    shadow: Shadow::NONE,
                },
            },
        }
    }
}

/// 定义不同 Frame 类别使用的默认间距。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spacing {
    pub group_inner_margin: Margin,
    pub group_outer_margin: Margin,
    pub window_inner_margin: Margin,
    pub window_outer_margin: Margin,
    pub canvas_margin: Margin,
}

impl Default for Spacing {
    fn default() -> Self {
        Self {
            group_inner_margin: Margin::symmetric(8.0, 5.0),
            group_outer_margin: Margin::same(4.0),
            window_inner_margin: Margin::symmetric(10.0, 10.0),
            window_outer_margin: Margin::same(6.0),
            canvas_margin: Margin::same(0.0),
        }
    }
}

/// 常用 Frame 变体的视觉默认值。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Visuals {
    pub none: FrameVisuals,
    pub group: FrameVisuals,
    pub window: FrameVisuals,
    pub canvas: FrameVisuals,
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            none: FrameVisuals::none(),
            group: FrameVisuals {
                fill: Some(Color32::from_rgb(37, 40, 46)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 25),
                )),
                rounding: CornerRadii::same(5.0),
                shadow: Shadow::NONE,
            },
            window: FrameVisuals {
                fill: Some(Color32::from_rgb(28, 30, 36)),
                stroke: Some(Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 45),
                )),
                rounding: CornerRadii::same(12.0),
                shadow: Theme::dark().shadow(ShadowLevel::Window),
            },
            canvas: FrameVisuals {
                fill: Some(Color32::from_rgb(20, 22, 26)),
                stroke: None,
                rounding: CornerRadii::same(4.0),
                shadow: Shadow::NONE,
            },
        }
    }
}

/// 某一种 Frame 变体的视觉配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameVisuals {
    pub fill: Option<Color32>,
    pub stroke: Option<Stroke>,
    pub rounding: CornerRadii,
    pub shadow: Shadow,
}

impl FrameVisuals {
    pub const fn none() -> Self {
        Self {
            fill: None,
            stroke: None,
            rounding: CornerRadii::ZERO,
            shadow: Shadow::NONE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_defaults_are_reasonable() {
        let style = FrameTheme::default();
        assert!(style.spacing.group_inner_margin.horizontal() > 0.0);
        assert!(style.visuals.window.shadow.blur > 0.0);
        assert!(style.visuals.canvas.rounding.top_left >= 0.0);
    }

    #[test]
    fn themes_expose_semantic_roles_and_motion_preferences() {
        let dark = Theme::dark();
        let light = Theme::light().with_reduced_motion(true);

        assert_eq!(dark.palette.canvas, color_from_srgb(0x15, 0x18, 0x1e));
        assert_ne!(dark.palette.text, light.palette.text);
        assert_eq!(dark.metrics.control_height, 32.0);
        assert!(light.motion.reduced_motion);
        dark.validate().unwrap();
        light.validate().unwrap();
        assert!(contrast_ratio(dark.palette.text, dark.palette.surface) >= 4.5);
        assert!(contrast_ratio(dark.palette.on_accent, dark.palette.accent) >= 4.5);
        assert!(contrast_ratio(light.palette.on_accent, light.palette.accent) >= 4.5);
    }

    #[test]
    fn editor_roles_stay_legible_on_layered_surfaces() {
        for p in [Theme::light().palette, Theme::dark().palette] {
            assert_editor_contrast(p);
        }
    }

    fn assert_editor_contrast(p: ThemePalette) {
        for bg in [
            p.surface,
            p.field,
            p.canvas,
            p.elevated,
            p.selection_surface(),
        ] {
            for fg in [p.text, p.muted, p.accent] {
                assert!(contrast_ratio(fg, bg) >= 4.5, "{fg:?} on {bg:?}");
            }
        }
        for fg in [p.warning, p.danger, p.success] {
            assert!(contrast_ratio(fg, p.canvas) >= 4.5);
        }
        assert_ne!(p.selection_surface(), p.elevated);
    }

    #[test]
    fn density_is_a_theme_axis_with_shared_control_metrics() {
        let compact = ThemeDefinition::dark()
            .with_density(ThemeDensity::Compact)
            .resolve()
            .unwrap();
        let comfortable = ThemeDefinition::dark()
            .with_density(ThemeDensity::Comfortable)
            .resolve()
            .unwrap();

        assert_eq!(compact.density, ThemeDensity::Compact);
        assert_eq!(comfortable.density, ThemeDensity::Comfortable);
        assert!(comfortable.metrics.control_height > compact.metrics.control_height);
        assert!(comfortable.metrics.spacing > compact.metrics.spacing);
    }

    #[test]
    fn frame_presets_are_derived_from_the_current_palette() {
        let mut theme = Theme::dark();
        theme.palette.surface = color_from_srgb(12, 34, 56);

        assert_eq!(
            theme.frame().visuals.group.fill,
            Some(theme.palette.surface)
        );
    }

    #[test]
    fn sparse_style_override_distinguishes_inherit_from_explicit_none() {
        let inherited = StyleOverride::<Option<Color32>>::Inherited;
        let cleared = StyleOverride::explicit(None);
        let white = Color32::from_rgb(255, 255, 255);

        assert_eq!(inherited.resolve(Some(white)), Some(white));
        assert_eq!(cleared.resolve(Some(white)), None);
    }

    #[test]
    fn invalid_theme_metrics_and_contrast_are_rejected() {
        let mut theme = Theme::dark();
        theme.metrics.control_height = f32::NAN;
        assert!(matches!(
            theme.validate(),
            Err(ThemeValidationError::InvalidMetric { .. })
        ));

        let mut theme = Theme::light();
        theme.palette.text = theme.palette.surface;
        assert!(matches!(
            theme.validate(),
            Err(ThemeValidationError::InsufficientContrast { .. })
        ));

        let mut theme = Theme::dark();
        theme.palette.on_accent = theme.palette.accent;
        assert!(matches!(
            theme.validate(),
            Err(ThemeValidationError::InsufficientContrast {
                role: "on_accent",
                ..
            })
        ));

        let mut theme = Theme::dark();
        theme.typography.titles[0].line_height = 0.0;
        assert!(matches!(
            theme.validate(),
            Err(ThemeValidationError::InvalidMetric {
                name: "typography.title1.line_height",
                ..
            })
        ));
    }

    #[test]
    fn default_theme_tokens_match_default_theme_exactly() {
        use eui_declarative::{DefaultThemeTokens, ThemeTokenResolver};
        let theme = Theme::default();
        for name in [
            "color.shell",
            "color.canvas",
            "color.surface",
            "color.elevated",
            "color.field",
            "color.border",
            "color.text",
            "color.muted",
            "color.accent",
            "color.on-accent",
            "color.success",
            "color.warning",
            "color.danger",
            "metric.control-height-compact",
            "metric.control-height",
            "metric.control-height-emphasized",
            "metric.corner-radius",
            "metric.overlay-corner-radius",
            "metric.focus-ring-width",
            "metric.focus-ring-gap",
            "metric.spacing",
            "typography.text-size",
            "typography.text-line-height",
            "typography.paragraph-size",
            "typography.paragraph-line-height",
            "typography.title-1-size",
            "typography.title-2-size",
            "typography.title-3-size",
            "typography.title-4-size",
            "typography.title-5-size",
            "shadow.card-color",
            "shadow.card-blur",
            "shadow.card-offset",
            "shadow.tooltip-color",
            "shadow.tooltip-blur",
            "shadow.tooltip-offset",
            "shadow.popup-color",
            "shadow.popup-blur",
            "shadow.popup-offset",
            "shadow.window-color",
            "shadow.window-blur",
            "shadow.window-offset",
        ] {
            assert_eq!(
                theme.resolve_token(name).unwrap(),
                DefaultThemeTokens.resolve_token(name).unwrap(),
                "token mismatch for {name}"
            );
        }
        assert!(theme.resolve_token("unknown.token").is_err());
        assert!(DefaultThemeTokens.resolve_token("unknown.token").is_err());
    }
}
