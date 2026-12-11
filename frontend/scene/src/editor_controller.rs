//! 无窗口可测的 Scene 编辑器会话控制器。
//!
//! 持有选择模型、变换工具、坐标系、枢轴与吸附设置，对外暴露意图式 API；
//! App 组合根只负责连接 ProjectSession 与平台事件。

use crate::scene_gizmo::Tool;
use crate::selection::{SceneSelection, SelectionMode};
use cell_3d::document::SceneEntityId;
use eui_components::ImageViewportAction;

/// Gizmo 与变换操作的坐标系。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransformSpace {
    #[default]
    Local,
    World,
}

impl TransformSpace {
    pub fn toggled(self) -> Self {
        match self {
            Self::Local => Self::World,
            Self::World => Self::Local,
        }
    }
}

/// 多对象变换时的枢轴参考点。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PivotMode {
    /// 选中对象的包围盒/位置中位点。
    #[default]
    Median,
    /// 当前主选中对象（active）的原点。
    Active,
    /// 每个对象各自绕自身原点变换。
    IndividualOrigins,
}

/// 增量吸附配置（视图会话状态，不进入持久化文档）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapSettings {
    pub enabled: bool,
    pub translate_step: f64,
    pub rotate_step_deg: f64,
    pub scale_step: f64,
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            translate_step: 0.25,
            rotate_step_deg: 15.0,
            scale_step: 0.1,
        }
    }
}

impl SnapSettings {
    /// 按给定步长量化标量；未启用或步长非正有限值时原样返回。
    pub fn snap_value(value: f64, step: f64, active: bool) -> f64 {
        if !active || !step.is_finite() || step <= 0.0 || !value.is_finite() {
            return value;
        }
        (value / step).round() * step
    }

    pub fn snap_translation(&self, delta: [f64; 3], override_active: Option<bool>) -> [f64; 3] {
        let active = override_active.unwrap_or(self.enabled);
        [
            Self::snap_value(delta[0], self.translate_step, active),
            Self::snap_value(delta[1], self.translate_step, active),
            Self::snap_value(delta[2], self.translate_step, active),
        ]
    }

    pub fn snap_rotation_radians(&self, radians: f64, override_active: Option<bool>) -> f64 {
        let active = override_active.unwrap_or(self.enabled);
        let step_rad = self.rotate_step_deg.to_radians();
        Self::snap_value(radians, step_rad, active)
    }

    pub fn snap_scale_factor(&self, factor: f64, override_active: Option<bool>) -> f64 {
        let active = override_active.unwrap_or(self.enabled);
        let snapped = Self::snap_value(factor, self.scale_step, active);
        if snapped.abs() < 1.0e-6 {
            factor
        } else {
            snapped
        }
    }
}

/// 将视口交互意图映射为统一的选择模式。
pub fn selection_mode_from_viewport_action(
    action: Option<&ImageViewportAction>,
) -> SelectionMode {
    match action {
        Some(ImageViewportAction::ActivateToggle(_)) => SelectionMode::Toggle,
        Some(ImageViewportAction::ActivateAdd(_)) => SelectionMode::Add,
        _ => SelectionMode::Replace,
    }
}

/// Scene 编辑器的无窗口会话状态控制器。
#[derive(Clone, Debug)]
pub struct SceneEditorController {
    selection: SceneSelection,
    tool: Tool,
    space: TransformSpace,
    pivot: PivotMode,
    snap: SnapSettings,
}

impl Default for SceneEditorController {
    fn default() -> Self {
        Self {
            selection: SceneSelection::new(),
            tool: Tool::Move,
            space: TransformSpace::Local,
            pivot: PivotMode::Median,
            snap: SnapSettings::default(),
        }
    }
}

impl SceneEditorController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn selection(&self) -> &SceneSelection {
        &self.selection
    }

    pub fn selection_mut(&mut self) -> &mut SceneSelection {
        &mut self.selection
    }

    pub fn apply_viewport_pick(
        &mut self,
        picked: Option<SceneEntityId>,
        action: Option<&ImageViewportAction>,
    ) -> bool {
        match picked {
            Some(entity) => self
                .selection
                .apply_pick(entity, selection_mode_from_viewport_action(action)),
            None => self.selection.clear(),
        }
    }

    pub fn tool(&self) -> Tool {
        self.tool
    }

    pub fn set_tool(&mut self, tool: Tool) -> bool {
        if self.tool == tool {
            return false;
        }
        self.tool = tool;
        true
    }

    pub fn space(&self) -> TransformSpace {
        self.space
    }

    pub fn set_space(&mut self, space: TransformSpace) -> bool {
        if self.space == space {
            return false;
        }
        self.space = space;
        true
    }

    pub fn toggle_space(&mut self) -> TransformSpace {
        self.space = self.space.toggled();
        self.space
    }

    pub fn pivot(&self) -> PivotMode {
        self.pivot
    }

    pub fn set_pivot(&mut self, pivot: PivotMode) -> bool {
        if self.pivot == pivot {
            return false;
        }
        self.pivot = pivot;
        true
    }

    pub fn snap(&self) -> SnapSettings {
        self.snap
    }

    pub fn set_snap(&mut self, snap: SnapSettings) {
        self.snap = snap;
    }

    pub fn toggle_snap(&mut self) -> bool {
        self.snap.enabled = !self.snap.enabled;
        self.snap.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::Vec2;

    #[test]
    fn viewport_pick_routes_replace_add_toggle_and_clear() {
        let mut ids = SequenceIdGenerator::new(10);
        let a: SceneEntityId = ids.generate();
        let b: SceneEntityId = ids.generate();
        let mut controller = SceneEditorController::new();

        assert!(controller.apply_viewport_pick(Some(a), None));
        assert_eq!(controller.selection().entities(), &[a]);
        assert_eq!(controller.selection().primary(), Some(a));

        let add = ImageViewportAction::ActivateAdd(Vec2::ZERO);
        assert!(controller.apply_viewport_pick(Some(b), Some(&add)));
        assert_eq!(controller.selection().entities(), &[a, b]);
        assert_eq!(controller.selection().primary(), Some(b));

        let toggle = ImageViewportAction::ActivateToggle(Vec2::ZERO);
        assert!(controller.apply_viewport_pick(Some(b), Some(&toggle)));
        assert_eq!(controller.selection().entities(), &[a]);
        assert_eq!(controller.selection().primary(), Some(a));

        assert!(controller.apply_viewport_pick(None, None));
        assert!(controller.selection().is_empty());
    }

    #[test]
    fn snap_and_space_settings_quantize_cleanly() {
        let mut controller = SceneEditorController::new();
        assert_eq!(controller.space(), TransformSpace::Local);
        assert_eq!(controller.toggle_space(), TransformSpace::World);
        assert!(controller.toggle_snap());

        let snapped = controller
            .snap()
            .snap_translation([0.38, -0.11, 1.13], None);
        assert!((snapped[0] - 0.5).abs() < 1.0e-9);
        assert!((snapped[1] - 0.0).abs() < 1.0e-9);
        assert!((snapped[2] - 1.25).abs() < 1.0e-9);

        let rot = controller
            .snap()
            .snap_rotation_radians(23.0_f64.to_radians(), None);
        assert!((rot.to_degrees() - 30.0).abs() < 1.0e-9);
    }
}
