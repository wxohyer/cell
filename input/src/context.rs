use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use winit::event::MouseButton;

use crate::action::{ActionId, ActionKind, ActionValue};
use crate::binding::{BindingDefinition, BindingRuntime, aggregate_value};
use crate::config::{ActionConfig, ContextConfig, InputConfig, InputConfigError, TriggerConfig};
use crate::event::InputEvent;

/// 一个已编译的输入映射 Context。
///
/// Context 的优先级越大越先处理；同优先级时保持加入 Manager 的顺序。
#[derive(Clone, Debug)]
pub struct InputContext {
    name: Arc<str>,
    priority: u32,
    enabled: bool,
    actions: Vec<ActionRuntime>,
}

impl InputContext {
    pub fn from_config(config: &ContextConfig) -> Result<Self, InputConfigError> {
        InputConfig {
            contexts: vec![config.clone()],
        }
        .validate()?;
        Self::from_validated_config(config)
    }

    pub(crate) fn from_validated_config(config: &ContextConfig) -> Result<Self, InputConfigError> {
        let actions = config
            .actions
            .iter()
            .map(ActionRuntime::from_config)
            .collect::<Result<_, _>>()?;
        Ok(Self {
            name: Arc::from(config.name.as_str()),
            priority: config.priority,
            enabled: config.enabled,
            actions,
        })
    }

    pub fn name(&self) -> &str {
        self.name.as_ref()
    }

    pub fn priority(&self) -> u32 {
        self.priority
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// 启用或禁用 Context。
    ///
    /// 状态切换时会清空该 Context 的运行时值，防止禁用期间没有收到 release
    /// 事件而在重新启用后产生粘键。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.reset();
            self.enabled = enabled;
        }
    }

    pub fn matches(&self, name: &str) -> bool {
        self.name.as_ref() == name
    }

    /// 仅暴露配置事实；无 trigger、纯 aggregate Modifier 的数字动作可在指针事件时求值。
    pub(crate) fn modifier_metadata(
        &self,
    ) -> Vec<(ActionId, Option<crate::UiModifiers>, crate::UiModifiers)> {
        self.actions
            .iter()
            .map(|action| {
                let mut mask = crate::UiModifiers::default();
                let mut pure = !action.bindings.is_empty();
                for binding in &action.bindings {
                    match binding.modifier_key() {
                        Some(crate::ModifierKey::Shift) => mask.shift = true,
                        Some(crate::ModifierKey::Control) => mask.control = true,
                        Some(crate::ModifierKey::Alt) => mask.alt = true,
                        Some(crate::ModifierKey::Command) => mask.command = true,
                        None => pure = false,
                    }
                }
                let eligible =
                    (pure && action.kind == ActionKind::Digital && action.triggers.is_empty())
                        .then_some(mask);
                (
                    action.id.clone(),
                    eligible,
                    if action.consume {
                        mask
                    } else {
                        Default::default()
                    },
                )
            })
            .collect()
    }

    pub(crate) fn action_definitions(
        &self,
    ) -> impl Iterator<Item = (&ActionId, ActionKind, &[TriggerConfig])> {
        self.actions
            .iter()
            .map(|action| (&action.id, action.kind, action.triggers.as_slice()))
    }

    pub(crate) fn handle_event(
        &mut self,
        event: InputEvent,
        pressed_mouse_buttons: &HashSet<MouseButton>,
        modifiers: &[bool; 4],
    ) -> bool {
        if !self.enabled {
            return false;
        }

        // Context 内的所有 Action 都有机会读取同一个事件；consume 只阻止更低
        // 优先级 Context，避免声明顺序意外改变同一 Context 的行为。
        let mut matched = Vec::with_capacity(self.actions.len());
        for action in &mut self.actions {
            matched.push(action.handle_event(event, pressed_mouse_buttons, modifiers));
        }
        let active_actions = self
            .actions
            .iter()
            .filter(|action| action.value.is_active(action.kind))
            .map(|action| action.id.clone())
            .collect::<HashSet<_>>();
        self.actions.iter().zip(matched).any(|(action, matched)| {
            matched && action.consume && action.consuming_chords_active(&active_actions)
        })
    }

    pub fn reset(&mut self) {
        for action in &mut self.actions {
            action.reset();
        }
    }

    pub(crate) fn cancel(&mut self) {
        for action in &mut self.actions {
            action.reset();
        }
    }

    pub(crate) fn collect_current_samples(&self, output: &mut Vec<ActionSample>) {
        if !self.enabled {
            return;
        }
        output.extend(
            self.actions
                .iter()
                .map(|action| action.sample(Some(Arc::clone(&self.name)))),
        );
    }

    pub(crate) fn collect_samples(&mut self, output: &mut Vec<ActionSample>) {
        if !self.enabled {
            return;
        }
        output.extend(
            self.actions
                .iter_mut()
                .map(|action| action.next_frame(Some(Arc::clone(&self.name)))),
        );
    }
}

// 保留旧版公开 trait 行为供外部集合/排序代码使用。InputManager 自身使用稳定排序，
// 同优先级时仍以加入顺序决定调度，不依赖这里的名称比较。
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

#[derive(Clone, Debug)]
pub(crate) struct ActionSample {
    pub(crate) id: ActionId,
    pub(crate) kind: ActionKind,
    pub(crate) value: ActionValue,
    pub(crate) owner: Option<Arc<str>>,
}

#[derive(Clone, Debug)]
struct ActionRuntime {
    id: ActionId,
    kind: ActionKind,
    consume: bool,
    triggers: Vec<TriggerConfig>,
    value: ActionValue,
    bindings: Vec<BindingRuntime>,
}

impl ActionRuntime {
    fn from_config(config: &ActionConfig) -> Result<Self, InputConfigError> {
        let mut bindings = Vec::with_capacity(config.bindings.len());
        for binding in &config.bindings {
            let definition: BindingDefinition = binding.to_definition_for(&config.name)?;
            if !definition.supports(config.kind) {
                return Err(InputConfigError::IncompatibleBinding {
                    action: config.name.clone(),
                    binding: definition.name(),
                    kind: config.kind,
                });
            }
            bindings.push(BindingRuntime::new(definition, config.kind));
        }
        Ok(Self {
            id: config.id(),
            kind: config.kind,
            consume: config.consume,
            triggers: config.triggers.clone(),
            value: ActionValue::zero(config.kind),
            bindings,
        })
    }

    /// 返回该事件是否命中了至少一个 Binding。
    fn handle_event(
        &mut self,
        event: InputEvent,
        pressed_mouse_buttons: &HashSet<MouseButton>,
        modifiers: &[bool; 4],
    ) -> bool {
        let mut matched = false;
        let mut changed = false;
        for binding in &mut self.bindings {
            let result = binding.handle_event(event, pressed_mouse_buttons, self.kind, modifiers);
            matched |= result.matched;
            changed |= result.changed;
        }

        if changed {
            self.value = aggregate_value(self.kind, &self.bindings);
        }
        matched
    }

    fn consuming_chords_active(&self, active_actions: &HashSet<ActionId>) -> bool {
        self.triggers.iter().all(|trigger| match trigger {
            TriggerConfig::Chord { action } => active_actions.contains(action.as_str()),
            TriggerConfig::Hold { .. } | TriggerConfig::Tap { .. } => true,
        })
    }

    fn reset(&mut self) {
        self.value = ActionValue::zero(self.kind);
        for binding in &mut self.bindings {
            binding.reset(self.kind);
        }
    }

    fn sample(&self, owner: Option<Arc<str>>) -> ActionSample {
        ActionSample {
            id: self.id.clone(),
            kind: self.kind,
            value: self.value,
            owner,
        }
    }

    fn next_frame(&mut self, owner: Option<Arc<str>>) -> ActionSample {
        let sample = self.sample(owner);

        for binding in &mut self.bindings {
            binding.post_frame();
        }
        let next = aggregate_value(self.kind, &self.bindings);
        // delta 类 Binding 的帧后归零是内部记账，不是新的用户输入边沿。
        // Action 的跨帧 Completed 由 Manager 在全局 Context 解析后计算。
        self.value = next;
        sample
    }
}
