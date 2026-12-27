//! `Window` 的状态模型、几何边界、样式与互斥手势枚举。

use math::{Color32, CornerRadii, Rect, Vec2};

use super::super::cursor::CursorIcon;
use crate::frame::Shadow;
use crate::layout::Panel;
use crate::style::Theme;
use crate::motion::{MotionPreset, MotionTheme};
use crate::widgets::surface::{SpringParams, SpringValue, SurfaceMotionPreset, SurfaceStyle};

#[derive(Clone, Debug, Default)]
pub struct WindowEvent {
    pub moved: bool,
    pub resized: bool,
    pub collapsed: Option<bool>,
    pub maximized: Option<bool>,
    pub closed: bool,
}

impl WindowEvent {
    /// 查询当前集合或结果是否为空。
    pub fn is_empty(&self) -> bool {
        !self.moved
            && !self.resized
            && self.collapsed.is_none()
            && self.maximized.is_none()
            && !self.closed
    }
}

/// 一次窗口缩放手势启用的边集合，用于更新位置和尺寸。

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct ResizeEdges {
    pub(super) left: bool,
    pub(super) right: bool,
    pub(super) top: bool,
    pub(super) bottom: bool,
}

impl ResizeEdges {
    pub(super) fn any(&self) -> bool {
        self.left || self.right || self.top || self.bottom
    }

    pub(super) fn to_cursor_icon(self) -> Option<CursorIcon> {
        let horizontal = self.left || self.right;
        let vertical = self.top || self.bottom;

        if horizontal && vertical {
            if (self.left && self.top) || (self.right && self.bottom) {
                Some(CursorIcon::NwseResize)
            } else {
                Some(CursorIcon::NeswResize)
            }
        } else if horizontal {
            Some(CursorIcon::EwResize)
        } else if vertical {
            Some(CursorIcon::NsResize)
        } else {
            None
        }
    }
}

/// 当前窗口激活的拖拽或缩放手势状态（互斥枚举，避免布尔标志组合非法状态）。

#[derive(Clone, Copy, Debug, Default)]
pub(super) enum GestureState {
    #[default]
    Idle,
    Dragging {
        offset: Vec2,
    },
    Resizing {
        edges: ResizeEdges,
        start_pointer: Vec2,
        start_position: Vec2,
        start_size: Vec2,
    },
}

impl GestureState {
    pub(super) fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub(super) fn is_resizing(self) -> bool {
        matches!(self, Self::Resizing { .. })
    }

    pub(super) fn resize_edges(self) -> Option<ResizeEdges> {
        match self {
            Self::Resizing { edges, .. } => Some(edges),
            _ => None,
        }
    }
}

/// 窗口装饰按钮与交互热区的悬停/按压状态。

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct WindowChromeInteraction {
    pub(super) collapse_hovered: bool,
    pub(super) collapse_pressed: bool,
    pub(super) close_hovered: bool,
    pub(super) close_pressed: bool,
    pub(super) maximize_hovered: bool,
    pub(super) maximize_pressed: bool,
    pub(super) resize_hovered: bool,
    pub(super) hover_edges: ResizeEdges,
    pub(super) surface_hovered: bool,
    pub(super) surface_pointer_local: Vec2,
}

impl WindowChromeInteraction {
    pub(super) fn any_button_pressed(self) -> bool {
        self.close_pressed || self.collapse_pressed || self.maximize_pressed
    }

    pub(super) fn clear_all(&mut self) {
        *self = Self::default();
    }
}

/// 窗口内部标题栏、按钮、内容区与父容器几何边界。

#[derive(Clone, Copy, Debug)]
pub(super) struct WindowChromeBounds {
    pub(super) title_bar: Rect,
    pub(super) collapse_button: Rect,
    pub(super) close_button: Rect,
    pub(super) maximize_button: Rect,
    pub(super) resize_handle: Rect,
    pub(super) content: Rect,
    pub(super) title_text: Rect,
    pub(super) title_icon: Rect,
    pub(super) parent: Rect,
}

impl Default for WindowChromeBounds {
    fn default() -> Self {
        let zero = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Self {
            title_bar: zero,
            collapse_button: zero,
            close_button: zero,
            maximize_button: zero,
            resize_handle: zero,
            content: zero,
            title_text: zero,
            title_icon: zero,
            parent: zero,
        }
    }
}

/// 窗口配置与可变状态模型。
pub(super) struct WindowModel {
    pub(super) title: String,
    pub(super) subtitle: String,
    pub(super) title_icon: Option<crate::IconRef>,
    pub(super) content: Panel,
    pub(super) open: bool,
    pub(super) collapsed: bool,
    pub(super) title_bar: bool,
    pub(super) closable: bool,
    pub(super) maximizable: bool,
    pub(super) maximized: bool,
    pub(super) collapsible: bool,
    pub(super) resizable: bool,
    pub(super) constrain_to_parent: bool,
    pub(super) allow_hscroll: bool,
    pub(super) allow_vscroll: bool,
    pub(super) theme_managed: bool,
    pub(super) dirty: bool,
}

/// 窗口位置、尺寸与派生装饰边界集合。
pub(super) struct WindowGeometry {
    pub(super) position: Vec2,
    pub(super) world_position: Vec2,
    pub(super) size: Vec2,
    pub(super) min_size: Vec2,
    pub(super) normal_geometry: Option<(Vec2, Vec2)>,
    pub(super) has_parent_layout: bool,
    pub(super) bounds: Rect,
    pub(super) parent_origin: Vec2,
    pub(super) chrome_bounds: WindowChromeBounds,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowStyle {
    pub background: Color32,
    pub border_color: Color32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    /// 单 Pass SDF `Surface` 浮窗底板材质（默认随主题同步，支持独立覆写）。
    pub surface: SurfaceStyle,
    pub title_bar_color: Color32,
    pub title_text_color: Color32,
    pub title_font_size: f32,
    pub subtitle_font_size: f32,
    pub subtitle_text_color: Color32,
    pub title_bar_height: f32,
    pub title_bar_corner_radii: CornerRadii,
    pub padding: Vec2,
    /// None 保留旧的标题／内容共用留边。
    pub content_padding: Option<Vec2>,
    /// 仅在悬停或按压时绘制按钮装饰。
    pub transparent_idle_chrome: bool,
    pub button_size: Vec2,
    pub button_spacing: f32,
    pub button_idle_color: Color32,
    pub button_hover_color: Color32,
    pub button_pressed_color: Color32,
    pub button_icon_color: Color32,
    /// 关闭按钮悬停／按压时的底色（danger 系淡色）；按压时在此基础上加深 alpha。
    pub close_hover_background: Color32,
    /// 关闭按钮悬停／按压时的图标色（danger 系）。
    pub close_hover_icon_color: Color32,
    pub button_icon_font_size: f32,
    pub button_icon_line_width: f32,
    pub button_corner_radii: CornerRadii,
    pub resize_handle_size: f32,
    pub resize_edge_size: f32,
}

impl Default for WindowStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl WindowStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    ///
    /// 默认视觉为单表面工具窗：本体与标题栏同用 `surface`，靠标题栏下
    /// 发丝线分层；装饰按钮为幽灵态，悬停／按压才显底。与 `Drawer`
    /// 同属一个表面家族，不再使用 `elevated` 托盘底。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        // 工具窗专用圆角，不动全局 overlay token（Popover／Menu 不受影响）。
        const CORNER_RADIUS: f32 = 12.0;
        Self {
            background: palette.surface,
            // 边框降到 70% alpha，浅色下不再发蓝灰；标题栏发丝线在此基础上再淡一档。
            border_color: with_alpha(palette.border, 179),
            border_width: 1.0,
            corner_radii: CornerRadii::same(CORNER_RADIUS),
            shadow: Some(theme.shadow(crate::ShadowLevel::Window)),
            surface: SurfaceStyle::floating_window(theme),
            title_bar_color: palette.surface,
            title_text_color: palette.text,
            title_font_size: 13.0,
            subtitle_font_size: 12.,
            subtitle_text_color: palette.muted,
            title_bar_height: 38.0,
            title_bar_corner_radii: CornerRadii::new(CORNER_RADIUS, CORNER_RADIUS, 0.0, 0.0),
            // padding.x 只管标题栏左右留边；内容留边由 content_padding 独立给出，
            // 避免标题栏收窄到 8 时把内容一起压窄。padding.y 在 content_padding
            // 为 Some 时不参与内容布局，保留 0 以示解耦。
            padding: Vec2::new(8.0, 0.0),
            content_padding: Some(Vec2::new(16.0, 14.0)),
            transparent_idle_chrome: true,
            button_size: Vec2::new(26.0, 26.0),
            button_spacing: 2.0,
            button_idle_color: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            button_hover_color: with_alpha(palette.text, 18),
            button_pressed_color: with_alpha(palette.text, 30),
            button_icon_color: palette.muted,
            close_hover_background: with_alpha(palette.danger, 26),
            close_hover_icon_color: palette.danger,
            button_icon_font_size: 14.0,
            button_icon_line_width: 1.8,
            button_corner_radii: CornerRadii::same(7.0),
            resize_handle_size: 14.0,
            resize_edge_size: 6.0,
        }
    }
}

/// 保留 RGB、替换 alpha；与 drawer.rs 的同名私有辅助同义，
/// 此处供 window 的 state／render 共用。
pub(super) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

/// 浮动窗口的 `MotionTheme` 阻尼弹簧通道集合（支持 利落 Tool / 弹簧 Expressive / 减弱 Reduced，
/// 静止收敛后自动休眠，0% 空转）。
#[derive(Clone, Copy, Debug)]
pub(super) struct WindowSurfaceMotion {
    pub(super) scale: SpringValue,
    pub(super) opacity: SpringValue,
    pub(super) lift_px: SpringValue,
    pub(super) hover_boost: SpringValue,
    pub(super) pointer_mix: SpringValue,
    pub(super) glow_boost: SpringValue,
    sleeping: bool,
}

impl Default for WindowSurfaceMotion {
    fn default() -> Self {
        Self {
            scale: SpringValue::new(1.0),
            opacity: SpringValue::new(1.0),
            lift_px: SpringValue::new(0.0),
            hover_boost: SpringValue::new(0.0),
            pointer_mix: SpringValue::new(0.0),
            glow_boost: SpringValue::new(0.0),
            sleeping: true,
        }
    }
}

impl WindowSurfaceMotion {
    pub(super) fn is_sleeping(&self) -> bool {
        self.sleeping
    }

    pub(super) fn wake(&mut self) {
        self.sleeping = false;
    }

    /// 窗口从关闭切换到打开时触发入场弹簧；减弱动效模式下直接瞬时落位。
    pub(super) fn trigger_open(&mut self, motion: MotionTheme) {
        let reduced =
            !motion.enabled || motion.reduced_motion || motion.preset == MotionPreset::Reduced;
        if reduced {
            self.scale = SpringValue::new(1.0);
            self.opacity = SpringValue::new(1.0);
            self.lift_px = SpringValue::new(0.0);
            self.glow_boost = SpringValue::new(0.0);
            self.sleeping = true;
        } else {
            // 规范不变量：FloatWindow 外壳锁定 scale = 1.0 且不将底板透明度单独归零
            // （避免标题栏/子内容与底板淡入脱节，或在无 Frame tick 的首帧出现「透明空壳」）；
            // 开窗动效由阴影抬升落位与微光脉冲弹簧承载。
            self.scale = SpringValue::new(1.0);
            self.opacity = SpringValue::new(1.0);
            self.lift_px = SpringValue::new(10.0);
            self.glow_boost = SpringValue::new(0.08);
            self.sleeping = false;
        }
    }

    pub(super) fn reset_closed(&mut self) {
        *self = Self::default();
    }

    /// 推进一帧弹簧积分；返回 `true` 表示本帧参数有变化，需要重绘。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn step(
        &mut self,
        maximized: bool,
        dragging: bool,
        resizing: bool,
        hovered: bool,
        is_light_theme: bool,
        dt: f32,
        motion: MotionTheme,
    ) -> bool {
        let reduced =
            !motion.enabled || motion.reduced_motion || motion.preset == MotionPreset::Reduced;
        let preset = SurfaceMotionPreset::from_motion_preset(motion.preset);

        let target_scale = 1.0;
        let target_opacity = 1.0;
        let target_lift = if maximized {
            0.0
        } else if dragging {
            7.5
        } else if resizing {
            2.5
        } else {
            0.0
        };
        // 规范不变量：FloatWindow 关闭光标跟手反光，避免浮窗内操作控件时背景晃动干扰。
        let _ = (hovered, is_light_theme);
        let target_ptr = 0.0;
        let target_hover = if maximized {
            0.0
        } else if dragging {
            0.24
        } else if resizing {
            0.16
        } else if hovered {
            0.08
        } else {
            0.0
        };
        let target_glow = if maximized {
            0.0
        } else if dragging {
            0.10
        } else if resizing {
            0.06
        } else {
            0.0
        };

        let opacity_params = SpringParams {
            stiffness: 360.0,
            damping: 32.0,
        };

        let mut active = false;
        active |= self.scale.step(
            target_scale,
            preset.scale_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.opacity.step(
            target_opacity,
            opacity_params,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.lift_px.step(
            target_lift,
            preset.lift_spring,
            dt,
            reduced,
            0.01,
            0.02,
        );
        active |= self.hover_boost.step(
            target_hover,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.pointer_mix.step(
            target_ptr,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );
        active |= self.glow_boost.step(
            target_glow,
            preset.hover_spring,
            dt,
            reduced,
            preset.sleep_eps_pos,
            preset.sleep_eps_vel,
        );

        let was_sleeping = self.sleeping;
        self.sleeping = !active;
        active || !was_sleeping
    }
}
