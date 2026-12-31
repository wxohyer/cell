//! 输入管理器门面：定义 InputManager 与 InputFrame 核心结构，并拆分事件分发、动作状态协调与单元测试子模块。

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use math::Vec2;
use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::keyboard::PhysicalKey;

use crate::action::{ActionId, ActionPhase, ActionValue, InputActionSnapshot, TriggerState};
use crate::config::{InputConfig, InputConfigError, TriggerConfig};
use crate::context::{ActionSample, InputContext};
use crate::event::{InputEvent, ModifierKey, ScrollUnit};
use crate::trigger::{ActionTriggerRuntime, TriggerInput, evaluate_triggers};
use crate::ui::{UiInputCollector, UiInputFrame};

pub struct InputManager {
    // Native hosts emit one event per file in a completed drag.
    pending_drop: Option<FileDrop>,
    contexts: Vec<InputContext>,
    cursor_position: Option<Vec2>,
    touch: touch::TouchGestureTracker,
    ignore_touch_mouse_release: bool,
    pressed_mouse_buttons: HashSet<MouseButton>,
    previous_actions: HashMap<ActionId, PreviousAction>,
    live_actions: HashMap<ActionId, PreviousAction>,
    live_action_owners: HashMap<ActionId, Arc<str>>,
    pending_edges: HashMap<ActionId, PendingEdges>,
    pending_chord_starts: HashSet<ActionId>,
    trigger_runtimes: HashMap<ActionId, ActionTriggerRuntime>,
    previous_trigger_states: HashMap<ActionId, TriggerState>,
    ui: UiInputCollector,
    scroll_phase: ScrollPhaseTracker,
    pointer_scale_factor: f32,
    window_focus: Option<bool>,
    modifier_state: [bool; 4],
}

impl Default for InputManager {
    fn default() -> Self {
        Self {
            pending_drop: None,
            contexts: Vec::new(),
            cursor_position: None,
            touch: touch::TouchGestureTracker::default(),
            ignore_touch_mouse_release: false,
            pressed_mouse_buttons: HashSet::new(),
            previous_actions: HashMap::new(),
            live_actions: HashMap::new(),
            live_action_owners: HashMap::new(),
            pending_edges: HashMap::new(),
            pending_chord_starts: HashSet::new(),
            trigger_runtimes: HashMap::new(),
            previous_trigger_states: HashMap::new(),
            ui: UiInputCollector::default(),
            scroll_phase: ScrollPhaseTracker::default(),
            pointer_scale_factor: 1.0,
            window_focus: None,
            modifier_state: [false; 4],
        }
    }
}


mod actions;
mod dispatch;
mod touch;
pub use touch::TabletTouchProfile;

use actions::resolve_action_samples;
#[cfg(test)]
use dispatch::{normalize_scroll_delta, normalize_ui_scroll_delta};

#[derive(Clone, Copy, Debug, Default)]
struct ScrollPhaseTracker {
    fingers_touching: bool,
    in_momentum: bool,
    since_touch_ended: Option<f32>,
    last_touch_delta: Vec2,
    /// 本次手指接触阶段记录到的最大单帧位移长度（避免抬手前最后一帧微小采样导致惯性阶段误判为新起点）。
    peak_touch_delta_len: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreviousAction {
    kind: crate::ActionKind,
    active: bool,
}

impl PreviousAction {
    fn from_sample(sample: &ActionSample) -> Self {
        Self {
            kind: sample.kind,
            active: sample.value.is_active(sample.kind),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct PendingEdges {
    kind: crate::ActionKind,
    started: bool,
    completed: bool,
    plain: bool,
}


#[derive(Clone, Debug)]
pub struct FileDrop {
    paths: Vec<std::path::PathBuf>,
    position: Option<Vec2>,
    overflow: bool,
}

impl FileDrop {
    pub fn paths(&self) -> &[std::path::PathBuf] {
        &self.paths
    }

    pub fn position(&self) -> Option<Vec2> {
        self.position
    }

    pub fn overflow(&self) -> bool {
        self.overflow
    }
}

#[derive(Clone, Debug, Default)]
pub struct InputFrame {
    file_drop: Option<FileDrop>,
    modifier_masks: HashMap<ActionId, crate::UiModifiers>,
    actions: HashMap<ActionId, InputActionSnapshot>,
    pointer_position: Option<Vec2>,
    ui: UiInputFrame,
}

impl InputFrame {
    /// A single released file and its logical position when supplied by the host.
    pub fn dropped_file(&self) -> Option<(&std::path::Path, Option<Vec2>)> {
        let drop = self.file_drop.as_ref()?;
        match drop.paths.as_slice() {
            [path] if !drop.overflow => Some((path, drop.position)),
            _ => None,
        }
    }

    /// Completed paths in the frame. An overflowed batch must never be imported in part.
    pub fn dropped_files(&self) -> Option<&FileDrop> {
        self.file_drop.as_ref()
    }

    /// 当前唯一启用、无 trigger 且纯 aggregate Modifier 的配置 OR mask。
    /// 歧义、混合键绑定、停用或可能被更高优先级消费时返回 None。
    /// 这是配置事实，供窄 Input adapter 对有序指针事件快照求值，不是最终按住状态。
    pub fn modifier_mask(&self, id: impl AsRef<str>) -> Option<crate::UiModifiers> {
        self.modifier_masks.get(id.as_ref()).copied()
    }
    /// 借用字符串直接查询，不会为临时 [`ActionId`] 分配内存。
    pub fn action(&self, id: impl AsRef<str>) -> Option<&InputActionSnapshot> {
        self.actions.get(id.as_ref())
    }

    /// 当前 Action 是否处于激活状态。
    pub fn triggered(&self, id: impl AsRef<str>) -> bool {
        self.action(id).is_some_and(InputActionSnapshot::is_active)
    }

    pub fn active(&self, id: impl AsRef<str>) -> bool {
        self.triggered(id)
    }

    pub fn just_triggered(&self, id: impl AsRef<str>) -> bool {
        self.action(id).is_some_and(|action| action.just_triggered)
    }

    pub fn just_released(&self, id: impl AsRef<str>) -> bool {
        self.action(id).is_some_and(|action| action.just_released)
    }

    pub fn phase(&self, id: impl AsRef<str>) -> Option<ActionPhase> {
        self.action(id).map(InputActionSnapshot::phase)
    }

    pub fn bool(&self, id: impl AsRef<str>) -> bool {
        self.action(id)
            .map(|action| action.value.as_bool())
            .unwrap_or(false)
    }

    pub fn axis1d(&self, id: impl AsRef<str>) -> f32 {
        self.action(id)
            .map(|action| action.value.axis1d())
            .unwrap_or(0.0)
    }

    pub fn axis2d(&self, id: impl AsRef<str>) -> Vec2 {
        self.action(id)
            .map(|action| action.value.axis2d())
            .unwrap_or(Vec2::ZERO)
    }

    /// 严格类型查询；Action 不存在或类型不匹配时返回 `None`。
    pub fn try_bool(&self, id: impl AsRef<str>) -> Option<bool> {
        match self.action(id)?.value {
            ActionValue::Bool(value) => Some(value),
            _ => None,
        }
    }

    pub fn try_axis1d(&self, id: impl AsRef<str>) -> Option<f32> {
        match self.action(id)?.value {
            ActionValue::Axis1D(value) => Some(value),
            _ => None,
        }
    }

    pub fn try_axis2d(&self, id: impl AsRef<str>) -> Option<Vec2> {
        match self.action(id)?.value {
            ActionValue::Axis2D(value) => Some(value),
            _ => None,
        }
    }

    pub fn pointer_position(&self) -> Option<Vec2> {
        self.pointer_position
    }

    pub fn ui(&self) -> &UiInputFrame {
        &self.ui
    }

    pub fn ui_mut(&mut self) -> &mut UiInputFrame {
        &mut self.ui
    }

    pub fn actions(&self) -> impl Iterator<Item = (&ActionId, &InputActionSnapshot)> {
        self.actions.iter()
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }
}


#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "manager_modifier_tests.rs"]
mod modifier_tests;
