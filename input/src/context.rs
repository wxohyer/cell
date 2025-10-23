use std::cmp::Ordering;
use std::collections::HashSet;

use math::Vec2;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::KeyCode;

use crate::action::{ActionId, ActionKind, ActionValue, InputActionSnapshot};
use crate::binding::{BindingDefinition, BindingRuntime, aggregate_value};
use crate::config::{ActionConfig, ContextConfig, InputConfigError};

/// 输入上下文运行时结构体
#[derive(Clone, Debug)]
pub struct InputContext {
    /// 上下文名称
    name: String,
    /// 上下文优先级
    priority: u32,
    /// 上下文启用状态
    enabled: bool,
    /// 动作运行时列表
    actions: Vec<ActionRuntime>,
}

impl InputContext {
    pub fn from_config(config: &ContextConfig) -> Result<Self, InputConfigError> {
        let mut actions = Vec::new();
        for action_config in &config.actions {
            actions.push(ActionRuntime::from_config(action_config)?);
        }
        Ok(Self {
            name: config.name.clone(),
            priority: config.priority,
            enabled: config.enabled,
            actions,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn priority(&self) -> u32 {
        self.priority
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn matches(&self, name: &str) -> bool {
        self.name == name
    }

    pub fn handle_keyboard(&mut self, key: KeyCode, state: ElementState) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            if action.handle_keyboard(key, state) {
                consumed = true;
            }
            if consumed {
                break;
            }
        }
        consumed
    }

    pub fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            if action.handle_mouse_button(button, state) {
                consumed = true;
            }
            if consumed {
                break;
            }
        }
        consumed
    }

    pub fn handle_pointer_delta(&mut self, delta: Vec2, pressed: &HashSet<MouseButton>) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            if action.handle_pointer_delta(delta, pressed) {
                consumed = true;
            }
        }
        consumed
    }

    pub fn handle_wheel(&mut self, delta: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            if action.handle_wheel(delta) {
                consumed = true;
            }
        }
        consumed
    }

    pub fn handle_touchpad_pinch(&mut self, delta: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            // 将捏合距离传入每个动作，让绑定累积缩放量
            if action.handle_touchpad_pinch(delta) {
                consumed = true;
            }
        }
        consumed
    }

    pub fn handle_touchpad_rotate(&mut self, delta: f32) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            // 将旋转角度传入动作，便于产生连续旋转输入
            if action.handle_touchpad_rotate(delta) {
                consumed = true;
            }
        }
        consumed
    }

    pub fn handle_touchpad_swipe(&mut self, delta: Vec2) -> bool {
        if !self.enabled {
            return false;
        }
        let mut consumed = false;
        for action in &mut self.actions {
            // 将二维平移向量传入动作，供滑动手势绑定消费
            if action.handle_touchpad_swipe(delta) {
                consumed = true;
            }
        }
        consumed
    }

    pub fn reset(&mut self) {
        for action in &mut self.actions {
            action.reset();
        }
    }

    pub fn collect_snapshots(&mut self, output: &mut Vec<InputActionSnapshot>) {
        if !self.enabled {
            return;
        }
        for action in &mut self.actions {
            output.push(action.next_frame());
        }
    }
}

impl PartialEq for InputContext {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.name == other.name
    }
}

impl Eq for InputContext {}

impl PartialOrd for InputContext {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for InputContext {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .reverse()
            .then_with(|| self.name.cmp(&other.name))
    }
}
/// 动作运行时结构体
#[derive(Clone, Debug)]
struct ActionRuntime {
    id: ActionId,
    kind: ActionKind,
    consume: bool,
    value: ActionValue,
    previous_value: ActionValue,
    bindings: Vec<BindingRuntime>,
}
/// 动作运行时实现
impl ActionRuntime {
    fn from_config(config: &ActionConfig) -> Result<Self, InputConfigError> {
        let mut bindings = Vec::new();
        for binding in &config.bindings {
            let definition: BindingDefinition = binding.to_definition()?;
            bindings.push(BindingRuntime::new(definition, config.kind));
        }
        Ok(Self {
            id: config.id(),
            kind: config.kind,
            consume: config.consume,
            value: ActionValue::zero(config.kind),
            previous_value: ActionValue::zero(config.kind),
            bindings,
        })
    }

    fn handle_keyboard(&mut self, key: KeyCode, state: ElementState) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            if binding.handle_keyboard(key, state, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_mouse_button(&mut self, button: MouseButton, state: ElementState) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            if binding.handle_mouse_button(button, state, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_pointer_delta(&mut self, delta: Vec2, pressed: &HashSet<MouseButton>) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            if binding.handle_pointer_delta(delta, pressed, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_wheel(&mut self, delta: f32) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            if binding.handle_wheel(delta, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_touchpad_pinch(&mut self, delta: f32) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            // 捏合绑定按灵敏度累积缩放值
            if binding.handle_touchpad_pinch(delta, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_touchpad_rotate(&mut self, delta: f32) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            // 旋转绑定按灵敏度累积角度
            if binding.handle_touchpad_rotate(delta, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_touchpad_swipe(&mut self, delta: Vec2) -> bool {
        let mut changed = false;
        for binding in &mut self.bindings {
            // 滑动绑定按灵敏度累积二维位移
            if binding.handle_touchpad_swipe(delta, self.kind) {
                changed = true;
            }
        }
        self.handle_change(changed)
    }

    fn handle_change(&mut self, changed: bool) -> bool {
        if !changed {
            return false;
        }
        let previous = self.value;
        self.value = aggregate_value(self.kind, &self.bindings);
        let consumed = self.consume && self.value.has_significant_change(previous, self.kind);
        consumed
    }

    fn reset(&mut self) {
        self.value = ActionValue::zero(self.kind);
        self.previous_value = ActionValue::zero(self.kind);
        for binding in &mut self.bindings {
            binding.reset();
        }
    }

    fn next_frame(&mut self) -> InputActionSnapshot {
        let current_value = self.value;
        let triggered = current_value.is_active(self.kind);
        let prev_triggered = self.previous_value.is_active(self.kind);
        let snapshot = InputActionSnapshot {
            id: self.id.clone(),
            kind: self.kind,
            value: current_value,
            triggered,
            just_triggered: triggered && !prev_triggered,
            just_released: prev_triggered && !triggered,
        };
        self.previous_value = current_value;
        for binding in &mut self.bindings {
            binding.post_frame();
        }
        // 更新动作状态，确保像指针位移或滚轮等瞬时输入在下一帧归零。
        self.value = aggregate_value(self.kind, &self.bindings);
        snapshot
    }
}
