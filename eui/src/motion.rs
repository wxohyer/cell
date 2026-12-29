//! 由工作区 `animation` crate 驱动的共享交互动画。

use animation::{Easing, SpringSpec, SpringState, Transition};

/// 单次视觉状态过渡的时长和曲线。
#[derive(Clone, Copy, Debug)]
pub struct TransitionSpec {
    pub duration: f32,
    pub easing: Easing,
}

impl TransitionSpec {
    pub const fn new(duration: f32, easing: Easing) -> Self {
        Self { duration, easing }
    }

    fn effective_duration(self, reduced_motion: bool) -> f32 {
        if reduced_motion { 0.0 } else { self.duration }
    }
}

/// 统一动效曲线描述：支持传统时间缓动或物理阻尼弹簧，零堆分配。
#[derive(Clone, Copy, Debug)]
pub enum MotionCurve {
    Easing(TransitionSpec),
    Spring(SpringSpec),
}

/// 主题级动效风格预设。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MotionPreset {
    /// 利落工具风（默认）：全部通道采用无过冲 `CubicOut`。
    #[default]
    Tool,
    /// 灵动弹簧风：Spatial 通道（指示条、抽屉、折叠面板）采用微弹性弹簧，Effects 通道保持无过冲 `CubicOut`。
    Expressive,
    /// 减少动效：所有通道瞬切到目标并立即休眠。
    Reduced,
}

/// Expressive 预设下选中指示条与开关滑块（如 SegmentedControl / Switch）的弹簧参数（$\zeta \approx 0.58$，约 10.7% 弹性过冲）。
pub const EXPRESSIVE_SELECTION_SPRING: SpringSpec = SpringSpec::new(360.0, 22.0, 1.0);

/// Expressive 预设下浮层与面板展开（如 Drawer / Collapse）的弹簧参数（$\zeta \approx 0.63$，约 7.9% 弹性过冲）。
pub const EXPRESSIVE_OVERLAY_SPRING: SpringSpec = SpringSpec::new(280.0, 21.0, 1.0);

/// Tool 预设下滚动触边回弹的临界阻尼弹簧参数（$\zeta \approx 1.00$，利落收敛、零过冲）。
pub const TOOL_SCROLL_BOUNCE_SPRING: SpringSpec = SpringSpec::new(420.0, 41.0, 1.0);

/// Expressive 预设下滚动触边回弹的欠阻尼弹簧参数（$\zeta \approx 0.63$，柔和回弹、约 7.9% 微过冲）。
pub const EXPRESSIVE_SCROLL_BOUNCE_SPRING: SpringSpec = SpringSpec::new(280.0, 21.0, 1.0);

/// 交互控件共享的主题级动画时间参数。
#[derive(Clone, Copy, Debug)]
pub struct MotionTheme {
    pub enabled: bool,
    pub reduced_motion: bool,
    pub preset: MotionPreset,
    pub hover_in: TransitionSpec,
    pub hover_out: TransitionSpec,
    pub press_in: TransitionSpec,
    pub press_out: TransitionSpec,
    pub focus_in: TransitionSpec,
    pub focus_out: TransitionSpec,
    pub selection: TransitionSpec,
    pub overlay: TransitionSpec,
    /// 选中指示条等空间位移通道曲线（`Tool` 为 `Easing`，`Expressive` 为 `Spring`）。
    pub selection_spatial: MotionCurve,
    /// 抽屉、折叠面板等空间展开通道曲线（`Tool` 为 `Easing`，`Expressive` 为 `Spring`）。
    pub overlay_spatial: MotionCurve,
}

impl MotionTheme {
    /// 利落工具风默认参数（向后兼容既有全部默认时长与 `CubicOut` 曲线）。
    pub fn tool() -> Self {
        let selection = TransitionSpec::new(0.16, Easing::CubicOut);
        let overlay = TransitionSpec::new(0.18, Easing::CubicOut);
        Self {
            enabled: true,
            reduced_motion: false,
            preset: MotionPreset::Tool,
            hover_in: TransitionSpec::new(0.10, Easing::CubicOut),
            hover_out: TransitionSpec::new(0.14, Easing::CubicOut),
            press_in: TransitionSpec::new(0.06, Easing::CubicOut),
            press_out: TransitionSpec::new(0.12, Easing::CubicOut),
            focus_in: TransitionSpec::new(0.12, Easing::CubicOut),
            focus_out: TransitionSpec::new(0.12, Easing::CubicOut),
            selection,
            overlay,
            selection_spatial: MotionCurve::Easing(selection),
            overlay_spatial: MotionCurve::Easing(overlay),
        }
    }

    /// 灵动弹簧风：仅 Spatial 通道启用微弹性阻尼弹簧，颜色/透明度类 Effects 通道保持无过冲 `CubicOut`。
    pub fn expressive() -> Self {
        Self {
            preset: MotionPreset::Expressive,
            selection_spatial: MotionCurve::Spring(EXPRESSIVE_SELECTION_SPRING),
            overlay_spatial: MotionCurve::Spring(EXPRESSIVE_OVERLAY_SPRING),
            ..Self::tool()
        }
    }

    /// 减少动效预设：等价于 `reduced_motion = true` 的瞬切语义。
    pub fn reduced() -> Self {
        Self {
            preset: MotionPreset::Reduced,
            reduced_motion: true,
            ..Self::tool()
        }
    }

    /// 按预设构建完整 `MotionTheme`。
    pub fn from_preset(preset: MotionPreset) -> Self {
        match preset {
            MotionPreset::Tool => Self::tool(),
            MotionPreset::Expressive => Self::expressive(),
            MotionPreset::Reduced => Self::reduced(),
        }
    }

    /// 切换动效预设，保留当前 `enabled` 开关。
    pub fn with_preset(self, preset: MotionPreset) -> Self {
        let mut next = Self::from_preset(preset);
        next.enabled = self.enabled;
        next
    }

    pub fn disabled() -> Self {
        Self {
            enabled: false,
            reduced_motion: true,
            preset: MotionPreset::Reduced,
            ..Self::tool()
        }
    }

    pub fn with_reduced_motion(mut self, reduced_motion: bool) -> Self {
        self.reduced_motion = reduced_motion;
        if reduced_motion {
            self.preset = MotionPreset::Reduced;
        } else if self.preset == MotionPreset::Reduced {
            self.preset = MotionPreset::Tool;
        }
        self
    }

    pub(crate) fn is_reduced(self) -> bool {
        !self.enabled || self.reduced_motion
    }

    /// 按当前动效预设返回滚动触边回弹弹簧；`Reduced` 或禁用动效时返回 `None`（硬钳制无回弹）。
    pub fn scroll_bounce_spring(self) -> Option<SpringSpec> {
        if self.is_reduced() {
            return None;
        }
        match self.preset {
            MotionPreset::Tool => Some(TOOL_SCROLL_BOUNCE_SPRING),
            MotionPreset::Expressive => Some(EXPRESSIVE_SCROLL_BOUNCE_SPRING),
            MotionPreset::Reduced => None,
        }
    }

    fn spec(self, active: bool, enter: TransitionSpec, exit: TransitionSpec) -> TransitionSpec {
        let spec = if active { enter } else { exit };
        TransitionSpec {
            duration: if self.enabled {
                spec.effective_duration(self.reduced_motion)
            } else {
                0.0
            },
            easing: spec.easing,
        }
    }

    fn selection_spatial_curve(self) -> MotionCurve {
        match self.selection_spatial {
            MotionCurve::Spring(spring) => MotionCurve::Spring(spring),
            // 保留调用方通过 `MotionTheme { selection: custom, ..theme }` 覆写缓动时长的兼容性。
            MotionCurve::Easing(_) => MotionCurve::Easing(self.selection),
        }
    }

    fn overlay_spatial_curve(self) -> MotionCurve {
        match self.overlay_spatial {
            MotionCurve::Spring(spring) => MotionCurve::Spring(spring),
            MotionCurve::Easing(_) => MotionCurve::Easing(self.overlay),
        }
    }
}

impl Default for MotionTheme {
    fn default() -> Self {
        Self::tool()
    }
}

/// 零堆分配的标量通道：支持在 `Easing` 与 `Spring` 间运行时热切换且不产生跳变。
#[derive(Clone, Copy, Debug)]
struct ScalarChannel {
    transition: Transition<f32>,
    spring: SpringState,
    target: f32,
    active: bool,
    using_spring: bool,
}

impl Default for ScalarChannel {
    fn default() -> Self {
        Self {
            transition: Transition::new(0.0),
            spring: SpringState::new(0.0),
            target: 0.0,
            active: false,
            using_spring: false,
        }
    }
}

impl ScalarChannel {
    fn value(&self) -> f32 {
        if self.using_spring {
            self.spring.value
        } else {
            self.transition.value()
        }
    }

    fn velocity(&self) -> f32 {
        if self.using_spring {
            self.spring.velocity
        } else {
            0.0
        }
    }

    fn target(&self) -> f32 {
        self.target
    }

    fn is_active(&self) -> bool {
        self.active
    }

    fn snap_to(&mut self, value: f32) {
        self.transition.snap_to(value);
        self.spring.snap_to(value);
        self.target = value;
        self.active = false;
    }

    fn update(&mut self, target: f32, delta_seconds: f32, curve: MotionCurve, reduced: bool) -> bool {
        let before = self.value();
        self.target = target;
        if reduced {
            self.snap_to(target);
            return before != self.value();
        }
        match curve {
            MotionCurve::Easing(spec) => {
                if self.using_spring {
                    self.transition.snap_to(self.spring.value);
                    self.using_spring = false;
                }
                self.transition.retarget(target, spec.duration, spec.easing);
                self.transition.advance(delta_seconds);
                self.spring.snap_to(self.transition.value());
                self.active = self.transition.is_active();
            }
            MotionCurve::Spring(spec) => {
                if !self.using_spring {
                    self.spring.snap_to(self.transition.value());
                    self.using_spring = true;
                }
                self.active = self.spring.step(target, delta_seconds, spec, false);
                self.transition.snap_to(self.spring.value);
            }
        }
        before != self.value()
    }
}

/// 简单交互控件共享的进度通道，不产生堆分配。
#[derive(Clone, Copy, Debug, Default)]
pub struct InteractionMotion {
    hover: Transition<f32>,
    press: Transition<f32>,
    focus: Transition<f32>,
}

/// 选择和开关状态可复用的 0..1 过渡通道。
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionMotion {
    value: Transition<f32>,
}

/// 选中指示器在索引项之间移动时可复用的标量通道，
/// 例如分段选择和页签。
#[derive(Clone, Copy, Debug, Default)]
pub struct SelectionPositionMotion {
    channel: ScalarChannel,
}

/// 抽屉、面板和其他浮层表面使用的可反向 0..1 通道。
#[derive(Clone, Copy, Debug, Default)]
pub struct OverlayMotion {
    channel: ScalarChannel,
}

impl OverlayMotion {
    pub fn value(&self) -> f32 {
        self.channel.value()
    }

    pub fn velocity(&self) -> f32 {
        self.channel.velocity()
    }

    pub fn is_active(&self) -> bool {
        self.channel.is_active()
    }

    /// 通道是否还需要帧来观察或达到请求的可见状态。
    /// 场景生成帧摘要后，外部应用仍可能修改控件目标；
    /// 目标不匹配使宿主保持唤醒，直到下一次场景更新重新定向过渡。
    pub fn needs_update(&self, visible: bool) -> bool {
        self.is_active() || self.channel.target() != progress_target(visible)
    }

    pub fn update(&mut self, visible: bool, delta_seconds: f32, theme: MotionTheme) -> bool {
        self.channel.update(
            progress_target(visible),
            delta_seconds,
            theme.overlay_spatial_curve(),
            theme.is_reduced(),
        )
    }

    pub fn snap_to(&mut self, visible: bool) {
        self.channel.snap_to(progress_target(visible));
    }
}

impl SelectionMotion {
    pub fn value(&self) -> f32 {
        self.value.value()
    }

    pub fn is_active(&self) -> bool {
        self.value.is_active()
    }

    pub fn update(&mut self, selected: bool, delta_seconds: f32, theme: MotionTheme) -> bool {
        let before = self.value();
        let spec = theme.spec(selected, theme.selection, theme.selection);
        retarget(&mut self.value, selected, spec);
        self.value.advance(delta_seconds);
        before != self.value()
    }

    pub fn snap_to(&mut self, selected: bool) {
        self.value.snap_to(progress_target(selected));
    }
}

impl SelectionPositionMotion {
    pub fn value(&self) -> f32 {
        self.channel.value()
    }

    pub fn velocity(&self) -> f32 {
        self.channel.velocity()
    }

    pub fn is_active(&self) -> bool {
        self.channel.is_active()
    }

    pub fn needs_update(&self, target: f32) -> bool {
        self.is_active() || self.channel.target() != target
    }

    pub fn update(&mut self, target: f32, delta_seconds: f32, theme: MotionTheme) -> bool {
        self.channel.update(
            target,
            delta_seconds,
            theme.selection_spatial_curve(),
            theme.is_reduced(),
        )
    }

    pub fn snap_to(&mut self, target: f32) {
        self.channel.snap_to(target);
    }
}

impl InteractionMotion {
    pub fn hover(&self) -> f32 {
        self.hover.value()
    }

    pub fn press(&self) -> f32 {
        self.press.value()
    }

    pub fn focus(&self) -> f32 {
        self.focus.value()
    }

    pub fn is_active(&self) -> bool {
        self.hover.is_active() || self.press.is_active() || self.focus.is_active()
    }

    /// 重新指定全部通道目标，并推进一帧。
    pub fn update(
        &mut self,
        hovered: bool,
        pressed: bool,
        focus_visible: bool,
        delta_seconds: f32,
        theme: MotionTheme,
    ) -> bool {
        let before = (self.hover(), self.press(), self.focus());
        retarget(
            &mut self.hover,
            hovered,
            theme.spec(hovered, theme.hover_in, theme.hover_out),
        );
        retarget(
            &mut self.press,
            pressed,
            theme.spec(pressed, theme.press_in, theme.press_out),
        );
        retarget(
            &mut self.focus,
            focus_visible,
            theme.spec(focus_visible, theme.focus_in, theme.focus_out),
        );
        self.hover.advance(delta_seconds);
        self.press.advance(delta_seconds);
        self.focus.advance(delta_seconds);
        before != (self.hover(), self.press(), self.focus())
    }

    pub fn snap_to(&mut self, hovered: bool, pressed: bool, focus_visible: bool) {
        self.hover.snap_to(progress_target(hovered));
        self.press.snap_to(progress_target(pressed));
        self.focus.snap_to(progress_target(focus_visible));
    }
}

fn retarget(transition: &mut Transition<f32>, active: bool, spec: TransitionSpec) {
    transition.retarget(progress_target(active), spec.duration, spec.easing);
}

fn progress_target(active: bool) -> f32 {
    if active { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_reverses_from_the_current_sample() {
        let theme = MotionTheme::default();
        let mut motion = InteractionMotion::default();
        assert!(motion.update(true, false, false, 0.05, theme));
        let entered = motion.hover();
        assert!(entered > 0.0 && entered < 1.0);

        motion.update(false, false, false, 0.0, theme);
        assert_eq!(motion.hover(), entered);
        motion.update(false, false, false, 0.07, theme);
        assert!(motion.hover() < entered);
    }

    #[test]
    fn reduced_motion_snaps_without_staying_active() {
        let theme = MotionTheme::default().with_reduced_motion(true);
        let mut motion = InteractionMotion::default();
        assert!(motion.update(true, true, true, 0.0, theme));
        assert_eq!(motion.hover(), 1.0);
        assert_eq!(motion.press(), 1.0);
        assert_eq!(motion.focus(), 1.0);
        assert!(!motion.is_active());
    }

    #[test]
    fn overlay_reports_an_external_target_change_before_first_advance() {
        let mut motion = OverlayMotion::default();
        assert!(!motion.needs_update(false));
        assert!(motion.needs_update(true));

        motion.update(true, 0.0, MotionTheme::default());
        assert!(motion.needs_update(true));
        motion.update(true, 1.0, MotionTheme::default());
        assert!(!motion.needs_update(true));
    }

    #[test]
    fn selection_motion_uses_the_shared_theme_timing() {
        let mut motion = SelectionMotion::default();
        assert!(motion.update(true, 0.08, MotionTheme::default()));
        assert!(motion.value() > 0.0 && motion.value() < 1.0);
        assert!(motion.is_active());
        motion.update(true, 0.08, MotionTheme::default());
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.is_active());
    }

    #[test]
    fn selection_position_retargets_without_jumping() {
        let mut motion = SelectionPositionMotion::default();
        assert!(motion.update(2.0, 0.08, MotionTheme::default()));
        let midway = motion.value();
        assert!(midway > 0.0 && midway < 2.0);

        motion.update(1.0, 0.0, MotionTheme::default());
        assert_eq!(motion.value(), midway);
        motion.update(1.0, 0.16, MotionTheme::default());
        assert_eq!(motion.value(), 1.0);
        assert!(!motion.is_active());
    }

    #[test]
    fn motion_presets_preserve_tool_defaults_and_enable_spring_in_expressive() {
        let tool = MotionTheme::default();
        assert_eq!(tool.preset, MotionPreset::Tool);
        assert!(!tool.reduced_motion);
        assert!(matches!(tool.selection_spatial, MotionCurve::Easing(_)));
        assert!(matches!(tool.overlay_spatial, MotionCurve::Easing(_)));
        assert_eq!(tool.hover_in.duration, 0.10);
        assert_eq!(tool.hover_out.duration, 0.14);
        assert_eq!(tool.press_in.duration, 0.06);
        assert_eq!(tool.press_out.duration, 0.12);
        assert_eq!(tool.focus_in.duration, 0.12);
        assert_eq!(tool.selection.duration, 0.16);
        assert_eq!(tool.overlay.duration, 0.18);

        let expressive = MotionTheme::from_preset(MotionPreset::Expressive);
        assert_eq!(expressive.preset, MotionPreset::Expressive);
        assert!(!expressive.reduced_motion);
        assert!(matches!(expressive.selection_spatial, MotionCurve::Spring(_)));
        assert!(matches!(expressive.overlay_spatial, MotionCurve::Spring(_)));
        // 阻尼比位于 0.55..=0.68 鲜明弹性区间，单次触发即有肉眼可见回弹
        let sel_zeta = EXPRESSIVE_SELECTION_SPRING.damping_ratio();
        let ovl_zeta = EXPRESSIVE_OVERLAY_SPRING.damping_ratio();
        assert!((0.55..=0.68).contains(&sel_zeta), "sel_zeta={sel_zeta}");
        assert!((0.55..=0.68).contains(&ovl_zeta), "ovl_zeta={ovl_zeta}");

        // 验证 Expressive 预设确实产生可感知的过冲，而 Tool 预设严格无过冲
        let mut spring_ch = SelectionPositionMotion::default();
        let mut max_spring = 0.0_f32;
        for _ in 0..60 {
            spring_ch.update(1.0, 1.0 / 60.0, expressive);
            max_spring = max_spring.max(spring_ch.value());
        }
        assert!(max_spring > 1.05, "expected visible overshoot, got {max_spring}");

        let mut tool_ch = SelectionPositionMotion::default();
        let mut max_tool = 0.0_f32;
        for _ in 0..60 {
            tool_ch.update(1.0, 1.0 / 60.0, tool);
            max_tool = max_tool.max(tool_ch.value());
        }
        assert!(max_tool <= 1.0001, "tool preset must not overshoot, got {max_tool}");

        let reduced = MotionTheme::from_preset(MotionPreset::Reduced);
        assert_eq!(reduced.preset, MotionPreset::Reduced);
        assert!(reduced.reduced_motion);
    }

    #[test]
    fn expressive_spatial_channels_use_spring_preserve_velocity_and_settle() {
        let expressive = MotionTheme::expressive();
        let mut overlay = OverlayMotion::default();
        assert!(overlay.needs_update(true));

        for _ in 0..5 {
            assert!(overlay.update(true, 1.0 / 60.0, expressive));
        }
        let val_before_turn = overlay.value();
        let vel_before_turn = overlay.velocity();
        assert!(vel_before_turn > 0.0);

        // 中途反向折返：速度继承连续，不瞬跳
        assert!(overlay.update(false, 0.002, expressive));
        assert!(overlay.value() > val_before_turn);
        assert!(overlay.velocity() < vel_before_turn);

        // 持续推进后收敛并休眠
        let mut steps = 0;
        while overlay.is_active() {
            overlay.update(false, 1.0 / 60.0, expressive);
            steps += 1;
            assert!(steps < 300);
        }
        assert_eq!(overlay.value(), 0.0);
        assert_eq!(overlay.velocity(), 0.0);
        assert!(!overlay.needs_update(false));

        // Reduced 预设下立即瞬切
        let reduced = MotionTheme::reduced();
        assert!(overlay.update(true, 0.0, reduced));
        assert_eq!(overlay.value(), 1.0);
        assert!(!overlay.is_active());
    }

    #[test]
    fn hot_switching_preset_mid_flight_preserves_sample_without_jump() {
        let mut pos = SelectionPositionMotion::default();
        assert!(pos.update(1.0, 0.05, MotionTheme::expressive()));
        let mid_spring = pos.value();
        assert!(mid_spring > 0.0 && mid_spring < 1.0);

        // 运行时热切回 Tool 预设，当前值保持连续
        pos.update(1.0, 0.0, MotionTheme::tool());
        assert_eq!(pos.value(), mid_spring);
        assert!(pos.is_active());
        pos.update(1.0, 0.20, MotionTheme::tool());
        assert_eq!(pos.value(), 1.0);
        assert!(!pos.is_active());
    }
}
