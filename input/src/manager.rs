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
    contexts: Vec<InputContext>,
    cursor_position: Option<Vec2>,
    pressed_mouse_buttons: HashSet<MouseButton>,
    previous_actions: HashMap<ActionId, PreviousAction>,
    live_actions: HashMap<ActionId, PreviousAction>,
    live_action_owners: HashMap<ActionId, Arc<str>>,
    pending_edges: HashMap<ActionId, PendingEdges>,
    pending_chord_starts: HashSet<ActionId>,
    trigger_runtimes: HashMap<ActionId, ActionTriggerRuntime>,
    previous_trigger_states: HashMap<ActionId, TriggerState>,
    ui: UiInputCollector,
    pointer_scale_factor: f32,
    window_focus: Option<bool>,
    modifier_state: [bool; 4],
}

impl Default for InputManager {
    fn default() -> Self {
        Self {
            contexts: Vec::new(),
            cursor_position: None,
            pressed_mouse_buttons: HashSet::new(),
            previous_actions: HashMap::new(),
            live_actions: HashMap::new(),
            live_action_owners: HashMap::new(),
            pending_edges: HashMap::new(),
            pending_chord_starts: HashSet::new(),
            trigger_runtimes: HashMap::new(),
            previous_trigger_states: HashMap::new(),
            ui: UiInputCollector::default(),
            pointer_scale_factor: 1.0,
            window_focus: None,
            modifier_state: [false; 4],
        }
    }
}

impl InputManager {
    /// Seeds a newly attached host from an actual platform focus sample. An
    /// already delivered focus event always wins; sampling never reorders it.
    /// This only queues the ordinary Input fact and does not focus a window.
    pub fn seed_window_focus(&mut self, focused: bool) -> bool {
        if self.window_focus.is_some() {
            return false;
        }
        self.observe_window_focus(focused);
        true
    }

    /// Last platform focus fact, retained across ordinary input frame drains.
    pub fn observed_window_focus(&self) -> Option<bool> {
        self.window_focus
    }

    /// Records a platform-reported activation fact in the ordered Input stream.
    /// Non-winit hosts use this same boundary; it never activates a window.
    pub fn observe_window_focus(&mut self, focused: bool) {
        self.window_focus = Some(focused);
        if focused {
            self.ui.focus_gained();
        } else {
            self.focus_lost();
        }
    }

    /// Number of ordered UI events collected since the previous frame.
    pub fn pending_ui_event_count(&self) -> usize {
        self.ui.pending_event_count()
    }

    /// Supplies a native clipboard command before collecting later window events.
    pub fn clipboard_command(&mut self, command: crate::UiInputCommand, text: Option<String>) {
        self.ui.clipboard_command(command, text);
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// 设置从物理像素到逻辑像素的缩放系数。
    ///
    /// 倍率改变会清除旧的光标基线，避免用两个不同坐标系的位置计算出虚假 delta。
    pub fn set_pointer_scale_factor(&mut self, scale_factor: f32) {
        let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        if (self.pointer_scale_factor - scale_factor).abs() > f32::EPSILON {
            self.pointer_scale_factor = scale_factor;
            self.cursor_position = None;
            self.ui.pointer_left();
        }
    }

    pub fn pointer_scale_factor(&self) -> f32 {
        self.pointer_scale_factor
    }

    /// 校验并添加 Context；名称相同的旧 Context 会被原子替换。
    pub fn add_context(
        &mut self,
        mut context: InputContext,
    ) -> Result<Option<InputContext>, InputConfigError> {
        // Context 可能来自另一个 Manager 的 clone；加入前统一从中性状态开始。
        context.reset();
        let replacement_index = self
            .contexts
            .iter()
            .position(|current| current.matches(context.name()));
        let definitions = context
            .action_definitions()
            .map(|(id, kind, triggers)| (id.clone(), kind, triggers.to_vec()))
            .collect::<Vec<_>>();

        for (id, kind, triggers) in &definitions {
            self.validate_tracked_action_kind(id, *kind)?;
            self.validate_tracked_action_triggers(id, triggers)?;
            for (index, existing) in self.contexts.iter().enumerate() {
                // 同名 Context 是原子替换；它自身的旧定义不应与新定义
                // 互相冲突，但其它 Context 中的同名 Action 仍必须同类型。
                if replacement_index == Some(index) {
                    continue;
                }
                if let Some((_, first, first_triggers)) = existing
                    .action_definitions()
                    .find(|(existing_id, _, _)| *existing_id == id)
                {
                    if first != *kind {
                        return Err(InputConfigError::ConflictingActionKind {
                            action: id.to_string(),
                            first,
                            second: *kind,
                        });
                    }
                    if first_triggers != triggers.as_slice() {
                        return Err(InputConfigError::ConflictingActionTriggers {
                            action: id.to_string(),
                        });
                    }
                }
            }
        }

        let replacement_owner = Arc::<str>::from(context.name());
        let before = self.current_action_samples();

        let replaced = if let Some(index) = replacement_index {
            let mut replaced = std::mem::replace(&mut self.contexts[index], context);
            replaced.reset();
            Some(replaced)
        } else {
            self.contexts.push(context);
            None
        };
        self.sort_contexts();
        self.sync_trigger_runtimes();
        let after = self.current_action_samples();
        self.record_lifecycle_action_states(&before, &after, &replacement_owner);
        Ok(replaced)
    }

    pub fn remove_context(&mut self, name: &str) -> Option<InputContext> {
        let index = self
            .contexts
            .iter()
            .position(|context| context.matches(name))?;
        let owner = Arc::<str>::from(self.contexts[index].name());
        let before = self.current_action_samples();
        let mut removed = self.contexts.remove(index);
        self.sync_trigger_runtimes();
        let after = self.current_action_samples();
        self.record_lifecycle_action_states(&before, &after, &owner);
        removed.reset();
        Some(removed)
    }

    pub fn contexts(&self) -> impl Iterator<Item = &InputContext> {
        self.contexts.iter()
    }

    pub fn context(&self, name: &str) -> Option<&InputContext> {
        self.contexts.iter().find(|context| context.matches(name))
    }

    pub fn load_config_file(&mut self, path: impl AsRef<Path>) -> Result<(), InputConfigError> {
        self.apply_config(InputConfig::load_from_file(path)?)
    }

    /// 编译并原子替换所有 Context。
    pub fn apply_config(&mut self, config: InputConfig) -> Result<(), InputConfigError> {
        config.validate()?;
        let mut contexts = config
            .contexts
            .iter()
            .map(InputContext::from_validated_config)
            .collect::<Result<Vec<_>, _>>()?;
        contexts.sort_by_key(|context| Reverse(context.priority()));

        // 活动/待交付的 Action 在快照交付前不能换类型，否则同一 ID
        // 的旧生命周期边沿和新值无法用一份强类型快照表达。
        for context in &contexts {
            for (id, kind, triggers) in context.action_definitions() {
                self.validate_tracked_action_kind(id, kind)?;
                self.validate_tracked_action_triggers(id, triggers)?;
            }
        }

        self.contexts = contexts;
        let current = self.current_action_samples();
        // Reconcile while the old trigger runtimes are still available, so an
        // action removed by the reload keeps its original lifecycle semantics.
        self.reconcile_all_action_states(&current);
        self.trigger_runtimes = self
            .trigger_definitions()
            .into_iter()
            .map(|(id, triggers)| (id, ActionTriggerRuntime::new(triggers)))
            .collect();
        // 整组替换是一次明确的生命周期切换：旧配置中仍活动的
        // Action 会在下一快照得到 Completed，本帧已产生的边沿也不会丢失。
        Ok(())
    }

    pub fn set_context_enabled(&mut self, name: &str, enabled: bool) -> bool {
        let Some(index) = self
            .contexts
            .iter()
            .position(|context| context.matches(name))
        else {
            return false;
        };
        if self.contexts[index].enabled() == enabled {
            return true;
        }
        let owner = Arc::<str>::from(self.contexts[index].name());
        let before = self.current_action_samples();
        self.contexts[index].set_enabled(enabled);
        let after = self.current_action_samples();
        self.record_lifecycle_action_states(&before, &after, &owner);
        true
    }

    /// 直接注入一个底层输入事件。
    ///
    /// 这条入口适用于测试、输入回放和非 winit 后端。返回值表示事件是否被某个
    /// 高优先级 Context 消费。
    pub fn handle_input_event(&mut self, event: InputEvent) -> bool {
        if !event.is_finite() {
            return false;
        }
        if let InputEvent::TouchpadPinch(delta) = event {
            self.ui.pinch(delta);
        }
        let before = self.current_action_samples();
        if let InputEvent::MouseButton { button, state } = event {
            if state == ElementState::Pressed {
                self.pressed_mouse_buttons.insert(button);
            } else {
                self.pressed_mouse_buttons.remove(&button);
            }
        }

        if let InputEvent::Modifier { modifier, state } = event {
            self.modifier_state[modifier.index()] = state == ElementState::Pressed;
        }
        let consumed = self.dispatch_to_contexts(event);
        let after = self.current_action_samples();
        self.record_changed_action_states(&before, &after);
        self.record_instant_chord_starts(&before, &after);
        consumed
    }

    fn configured_modifier_masks(&self) -> HashMap<ActionId, crate::UiModifiers> {
        fn intersects(a: crate::UiModifiers, b: crate::UiModifiers) -> bool {
            (a.shift && b.shift)
                || (a.control && b.control)
                || (a.alt && b.alt)
                || (a.command && b.command)
        }
        let mut masks: HashMap<ActionId, Option<crate::UiModifiers>> = HashMap::new();
        let mut consumers = crate::UiModifiers::default();
        for context in self.contexts.iter().filter(|context| context.enabled()) {
            let rows = context.modifier_metadata();
            for (id, mask, _) in &rows {
                let eligible = mask.filter(|mask| !intersects(*mask, consumers));
                match masks.entry(id.clone()) {
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        entry.insert(eligible);
                    }
                    std::collections::hash_map::Entry::Occupied(mut entry) => {
                        entry.insert(None);
                    }
                }
            }
            for (_, _, consumed) in rows {
                consumers.shift |= consumed.shift;
                consumers.control |= consumed.control;
                consumers.alt |= consumed.alt;
                consumers.command |= consumed.command;
            }
        }
        masks
            .into_iter()
            .filter_map(|(id, value)| value.map(|value| (id, value)))
            .collect()
    }

    fn dispatch_to_contexts(&mut self, event: InputEvent) -> bool {
        let mut consumed = false;
        for context in &mut self.contexts {
            if context.handle_event(event, &self.pressed_mouse_buttons, &self.modifier_state) {
                consumed = true;
                // Release 必须继续广播，以清理此前可能已经在低优先级 Context
                // 中按下的持久状态；返回值仍表示它已被高优先级 Context 消费。
                if !event.is_release() {
                    break;
                }
            }
        }
        consumed
    }

    // 一个 ModifiersChanged 是原子快照：先投递各组真实变化，再记录一次 Action 边沿，
    // 避免 Alt→Control 同快照切换使两组 OR 绑定产生虚假的 Completed/Started。
    fn observe_modifiers(&mut self, state: winit::keyboard::ModifiersState) -> bool {
        let before = self.current_action_samples();
        let mut consumed = false;
        for (modifier, pressed) in [
            (ModifierKey::Shift, state.shift_key()),
            (ModifierKey::Control, state.control_key()),
            (ModifierKey::Alt, state.alt_key()),
            (ModifierKey::Command, state.super_key()),
        ] {
            if self.modifier_state[modifier.index()] != pressed {
                self.modifier_state[modifier.index()] = pressed;
                consumed |= self.dispatch_to_contexts(InputEvent::Modifier {
                    modifier,
                    state: if pressed {
                        ElementState::Pressed
                    } else {
                        ElementState::Released
                    },
                });
            }
        }
        let after = self.current_action_samples();
        self.record_changed_action_states(&before, &after);
        self.record_instant_chord_starts(&before, &after);
        self.ui.modifiers_changed(state);
        consumed
    }

    /// 把 winit 窗口事件适配为底层输入事件，并同步收集 EUI 所需的文本/指针输入。
    pub fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. } => {
                let consumed = if let PhysicalKey::Code(key) = event.physical_key {
                    self.handle_input_event(InputEvent::Keyboard {
                        key,
                        state: event.state,
                    })
                } else {
                    false
                };
                // A consuming action is a global/application shortcut. Do not let
                // the same key press leak into the focused text editor after the
                // shortcut changes focus (for example, ` opening a console).
                if !consumed {
                    self.ui.keyboard_input(event);
                }
                return consumed;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                return self.observe_modifiers(modifiers.state());
            }
            WindowEvent::Ime(Ime::Commit(text)) => self.ui.commit_text(text),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.ui.preedit_text(text, *cursor);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let position = Vec2::new(
                    position.x as f32 / self.pointer_scale_factor,
                    position.y as f32 / self.pointer_scale_factor,
                );
                if !position.x.is_finite() || !position.y.is_finite() {
                    return false;
                }
                let consumed = self
                    .cursor_position
                    .map(|previous| position - previous)
                    .filter(|delta| delta.length_squared() > 1.0e-6)
                    .is_some_and(|delta| self.handle_input_event(InputEvent::PointerDelta(delta)));
                self.cursor_position = Some(position);
                self.ui.pointer_moved(position);
                return consumed;
            }
            WindowEvent::CursorLeft { .. } => {
                self.cursor_position = None;
                self.ui.pointer_left();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if *button == MouseButton::Left {
                    if *state == ElementState::Pressed {
                        self.ui.primary_pressed();
                    } else {
                        self.ui.primary_released();
                    }
                } else if *button == MouseButton::Right {
                    if *state == ElementState::Pressed {
                        self.ui.secondary_pressed();
                    } else {
                        self.ui.secondary_released();
                    }
                }
                return self.handle_input_event(InputEvent::MouseButton {
                    button: *button,
                    state: *state,
                });
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (delta, unit) = normalize_scroll_delta(delta, self.pointer_scale_factor);
                if delta.length_squared() > 1.0e-6 {
                    self.ui.scroll(normalize_ui_scroll_delta(delta, unit));
                    return self.handle_input_event(InputEvent::PointerScroll { delta, unit });
                }
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                let amount = *delta as f32;
                if should_process_touchpad_axis(amount, *phase) {
                    return self.handle_input_event(InputEvent::TouchpadPinch(amount));
                }
            }
            WindowEvent::RotationGesture { delta, phase, .. } => {
                if should_process_touchpad_axis(*delta, *phase) {
                    return self.handle_input_event(InputEvent::TouchpadRotate(*delta));
                }
            }
            WindowEvent::PanGesture { delta, phase, .. } => {
                let delta = Vec2::new(delta.x, delta.y) / self.pointer_scale_factor;
                if !matches!(*phase, TouchPhase::Ended | TouchPhase::Cancelled)
                    && delta.length_squared() > 1.0e-6
                {
                    return self.handle_input_event(InputEvent::TouchpadSwipe(delta));
                }
            }
            WindowEvent::Focused(focused) => self.observe_window_focus(*focused),
            _ => {}
        }
        false
    }

    /// 生成本应用帧唯一的一份输入快照，并清空 delta 类瞬时输入。
    pub fn next_frame(&mut self) -> InputFrame {
        self.next_frame_with_delta(0.0)
    }

    /// Generate a frame and advance timed Hold/Tap triggers by `delta_seconds`.
    /// Invalid or negative deltas are treated as zero.
    pub fn next_frame_with_delta(&mut self, delta_seconds: f32) -> InputFrame {
        let delta_seconds = if delta_seconds.is_finite() && delta_seconds >= 0.0 {
            delta_seconds
        } else {
            0.0
        };
        let mut samples = Vec::new();
        for context in &mut self.contexts {
            context.collect_samples(&mut samples);
        }
        let mut selected = resolve_action_samples(samples);
        // 帧边界让未再收到增量的瞬时 Action 从上一帧的激活状态
        // 转为 Completed；若本帧仍有增量，则保持 Ongoing。
        self.reconcile_all_action_states(&selected);

        // Context 在取样前被禁用/移除时可能已没有当前样本，但已记录
        // 的边沿仍需要一个中性值快照承载。
        for (id, edges) in &self.pending_edges {
            selected.entry(id.clone()).or_insert_with(|| ActionSample {
                id: id.clone(),
                kind: edges.kind,
                value: ActionValue::zero(edges.kind),
                owner: None,
            });
        }

        let trigger_inputs = selected
            .iter()
            .map(|(id, sample)| {
                let edges = self.pending_edges.get(id.as_str());
                (
                    id.clone(),
                    TriggerInput {
                        active: sample.value.is_active(sample.kind),
                        started: edges.is_some_and(|edges| edges.started),
                        completed: edges.is_some_and(|edges| edges.completed),
                    },
                )
            })
            .collect::<HashMap<_, _>>();
        let trigger_states =
            evaluate_triggers(&mut self.trigger_runtimes, &trigger_inputs, delta_seconds);

        let mut next_actions = HashMap::with_capacity(selected.len());
        let mut next_owners = HashMap::with_capacity(selected.len());
        let actions = selected
            .into_iter()
            .map(|(id, sample)| {
                let active = sample.value.is_active(sample.kind);
                let edges = self.pending_edges.get(id.as_str());
                let trigger_state = trigger_states
                    .get(id.as_str())
                    .copied()
                    .unwrap_or(TriggerState::None);
                let trigger_active = trigger_state == TriggerState::Triggered;
                let plain = self
                    .trigger_runtimes
                    .get(id.as_str())
                    .is_some_and(ActionTriggerRuntime::is_plain)
                    || edges.is_some_and(|edges| edges.plain);
                let previous_triggered = self
                    .previous_trigger_states
                    .get(id.as_str())
                    .is_some_and(|state| *state == TriggerState::Triggered);
                let just_triggered = if plain {
                    edges.is_some_and(|edges| edges.started)
                } else {
                    (trigger_active && !previous_triggered)
                        || self.pending_chord_starts.contains(id.as_str())
                };
                let just_released = if plain {
                    edges.is_some_and(|edges| edges.completed)
                } else {
                    !trigger_active
                        && (previous_triggered || self.pending_chord_starts.contains(id.as_str()))
                };
                if let Some(owner) = sample.owner.as_ref() {
                    next_owners.insert(id.clone(), Arc::clone(owner));
                }
                next_actions.insert(
                    id.clone(),
                    PreviousAction {
                        kind: sample.kind,
                        active,
                    },
                );
                (
                    id.clone(),
                    InputActionSnapshot {
                        id,
                        kind: sample.kind,
                        value: sample.value,
                        trigger_state,
                        triggered: trigger_active,
                        just_triggered,
                        just_released,
                    },
                )
            })
            .collect();
        self.previous_actions = next_actions.clone();
        self.live_actions = next_actions;
        self.live_action_owners = next_owners;
        self.previous_trigger_states = trigger_states;
        self.pending_edges.clear();
        self.pending_chord_starts.clear();

        InputFrame {
            modifier_masks: self.configured_modifier_masks(),
            actions,
            pointer_position: self.cursor_position,
            ui: self
                .ui
                .next_frame_with_delta(self.cursor_position, delta_seconds),
        }
    }

    pub fn pointer_position(&self) -> Option<Vec2> {
        self.cursor_position
    }

    /// Retire application interaction after an unpresentable UI candidate.
    /// Real OS focus is unchanged; queued focus facts remain in canonical order.
    pub fn retire_content_input(&mut self) {
        self.cursor_position = None;
        self.pressed_mouse_buttons.clear();
        self.modifier_state = [false; 4];
        for context in &mut self.contexts {
            context.cancel();
        }
        self.previous_actions.clear();
        self.live_actions.clear();
        self.live_action_owners.clear();
        self.pending_edges.clear();
        self.pending_chord_starts.clear();
        self.trigger_runtimes.clear();
        self.previous_trigger_states.clear();
        self.ui.retire_content_input();
    }

    fn focus_lost(&mut self) {
        self.cursor_position = None;
        self.pressed_mouse_buttons.clear();
        self.modifier_state = [false; 4];
        for context in &mut self.contexts {
            context.cancel();
        }
        let current = self.current_action_samples();
        self.reconcile_all_action_states(&current);
        self.ui.focus_lost();
    }

    fn sort_contexts(&mut self) {
        self.contexts
            .sort_by_key(|context| Reverse(context.priority()));
    }

    fn trigger_definitions(&self) -> HashMap<ActionId, Vec<TriggerConfig>> {
        let mut definitions = HashMap::new();
        for context in &self.contexts {
            for (id, _, triggers) in context.action_definitions() {
                definitions
                    .entry(id.clone())
                    .or_insert_with(|| triggers.to_vec());
            }
        }
        definitions
    }

    fn sync_trigger_runtimes(&mut self) {
        let definitions = self.trigger_definitions();
        self.trigger_runtimes.retain(|id, runtime| {
            definitions
                .get(id.as_str())
                .is_some_and(|triggers| runtime.matches(triggers))
        });
        for (id, triggers) in definitions {
            self.trigger_runtimes
                .entry(id)
                .or_insert_with(|| ActionTriggerRuntime::new(triggers));
        }
    }

    fn current_action_samples(&self) -> HashMap<ActionId, ActionSample> {
        let mut samples = Vec::new();
        for context in &self.contexts {
            context.collect_current_samples(&mut samples);
        }
        resolve_action_samples(samples)
    }

    /// Keep an instantaneous chord's actual overlap edge, even if all keys are
    /// released before the application samples its frame. Mere unrelated taps
    /// in the same frame do not overlap. Clone timed state for observation only:
    /// Hold/Tap clocks still advance exactly once, at the frame boundary.
    fn record_instant_chord_starts(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
    ) {
        // Pointer motion that changes magnitude but no activation cannot create
        // a chord edge; keep its high-frequency path free of trigger clones.
        if !before.keys().chain(after.keys()).any(|id| {
            before.get(id).is_some_and(|s| s.value.is_active(s.kind))
                != after.get(id).is_some_and(|s| s.value.is_active(s.kind))
        }) {
            return;
        }
        if !self
            .trigger_runtimes
            .values()
            .any(ActionTriggerRuntime::is_instant_chord)
        {
            return;
        }
        let states = |samples: &HashMap<ActionId, ActionSample>| {
            let inputs = samples
                .iter()
                .map(|(id, s)| {
                    (
                        id.clone(),
                        TriggerInput {
                            active: s.value.is_active(s.kind),
                            ..Default::default()
                        },
                    )
                })
                .collect();
            evaluate_triggers(&mut self.trigger_runtimes.clone(), &inputs, 0.)
        };
        let before_states = states(before);
        let after_states = states(after);
        for (id, runtime) in &self.trigger_runtimes {
            if runtime.is_instant_chord()
                && after_states.get(id) == Some(&TriggerState::Triggered)
                && before_states.get(id) != Some(&TriggerState::Triggered)
            {
                self.pending_chord_starts.insert(id.clone());
            }
        }
    }

    /// 只记录这次底层事件真正改变的全局 Action。
    ///
    /// 瞬时 Binding 在上一次取样后内部已归零，因此不能把每个不相关
    /// 事件都当成它的 Completed；只对 before/after 发生变化的 ID 对齐
    /// 语义状态。
    fn record_changed_action_states(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
    ) {
        let ids = before
            .keys()
            .chain(after.keys())
            .cloned()
            .collect::<HashSet<_>>();
        for id in ids {
            let before_sample = before.get(id.as_str());
            let after_sample = after.get(id.as_str());
            let before_state = before_sample.map(PreviousAction::from_sample);
            let after_state = after_sample.map(PreviousAction::from_sample);
            let owner_changed = before_sample.and_then(|sample| sample.owner.as_deref())
                != after_sample.and_then(|sample| sample.owner.as_deref());
            if before_state != after_state || owner_changed {
                self.reconcile_action_state(&id, before_sample, after_sample);
            }
        }
    }

    /// Context 生命周期变化只强制对齐它当前真正提供的 Action。
    ///
    /// 这一点对瞬时输入很重要：取样后所有 Context 的 delta 都已内部
    /// 归零，禁用一个从未提供同名 Action 的空闲 Context，不应打断
    /// 另一个 Context 的连续 delta 生命周期。
    fn record_lifecycle_action_states(
        &mut self,
        before: &HashMap<ActionId, ActionSample>,
        after: &HashMap<ActionId, ActionSample>,
        changed_owner: &Arc<str>,
    ) {
        let ids = before
            .keys()
            .chain(after.keys())
            .chain(self.live_actions.keys())
            .cloned()
            .collect::<HashSet<_>>();
        for id in ids {
            let before_sample = before.get(id.as_str());
            let after_sample = after.get(id.as_str());
            let before_active =
                before_sample.is_some_and(|sample| sample.value.is_active(sample.kind));
            let after_active =
                after_sample.is_some_and(|sample| sample.value.is_active(sample.kind));
            let active_owner_changed = (before_active || after_active)
                && before_sample.and_then(|sample| sample.owner.as_deref())
                    != after_sample.and_then(|sample| sample.owner.as_deref());
            let live_owner_changed = self
                .live_action_owners
                .get(id.as_str())
                .is_some_and(|owner| owner == changed_owner);

            if before_active != after_active || active_owner_changed || live_owner_changed {
                self.reconcile_action_state(&id, before_sample, after_sample);
            }
        }
    }

    /// 将指定 Action 的语义状态对齐到当前全局解析结果。
    fn reconcile_action_ids(
        &mut self,
        current: &HashMap<ActionId, ActionSample>,
        ids: impl IntoIterator<Item = ActionId>,
    ) {
        for id in ids {
            self.reconcile_action_state(&id, None, current.get(id.as_str()));
        }
    }

    fn reconcile_all_action_states(&mut self, current: &HashMap<ActionId, ActionSample>) {
        let ids = self
            .live_actions
            .keys()
            .chain(self.previous_actions.keys())
            .chain(current.keys())
            .cloned()
            .collect::<HashSet<_>>();
        self.reconcile_action_ids(current, ids);
    }

    fn reconcile_action_state(
        &mut self,
        id: &ActionId,
        raw_before: Option<&ActionSample>,
        current: Option<&ActionSample>,
    ) {
        let raw_before = raw_before.map(PreviousAction::from_sample);
        let current_state = current.map(PreviousAction::from_sample);
        let semantic_before = self
            .live_actions
            .get(id.as_str())
            .copied()
            .or(raw_before)
            .or_else(|| self.previous_actions.get(id.as_str()).copied());
        let was_active = semantic_before.is_some_and(|state| state.active);
        let active = current_state.is_some_and(|state| state.active);

        if was_active != active {
            let kind = if active {
                current_state
                    .expect("active Action must have a current state")
                    .kind
            } else {
                semantic_before
                    .expect("an active Action must have a previous state")
                    .kind
            };
            let plain = self
                .trigger_runtimes
                .get(id.as_str())
                .is_none_or(ActionTriggerRuntime::is_plain);
            let edges = self
                .pending_edges
                .entry(id.clone())
                .or_insert(PendingEdges {
                    kind,
                    started: false,
                    completed: false,
                    plain,
                });
            debug_assert_eq!(edges.kind, kind);
            if active {
                edges.started = true;
            } else {
                edges.completed = true;
            }
        }

        if let Some(state) = current_state {
            self.live_actions.insert(id.clone(), state);
            if let Some(owner) = current.and_then(|sample| sample.owner.as_ref()) {
                self.live_action_owners
                    .insert(id.clone(), Arc::clone(owner));
            } else {
                self.live_action_owners.remove(id.as_str());
            }
        } else {
            self.live_actions.remove(id.as_str());
            self.live_action_owners.remove(id.as_str());
        }
    }

    fn validate_tracked_action_kind(
        &self,
        id: &ActionId,
        kind: crate::ActionKind,
    ) -> Result<(), InputConfigError> {
        let conflicting = self
            .pending_edges
            .get(id.as_str())
            .map(|edges| edges.kind)
            .or_else(|| {
                self.live_actions
                    .get(id.as_str())
                    .filter(|state| state.active)
                    .map(|state| state.kind)
            })
            .or_else(|| {
                self.previous_actions
                    .get(id.as_str())
                    .filter(|state| state.active)
                    .map(|state| state.kind)
            })
            .filter(|tracked| *tracked != kind);
        if let Some(first) = conflicting {
            return Err(InputConfigError::ConflictingActionKind {
                action: id.to_string(),
                first,
                second: kind,
            });
        }
        Ok(())
    }

    fn validate_tracked_action_triggers(
        &self,
        id: &ActionId,
        triggers: &[TriggerConfig],
    ) -> Result<(), InputConfigError> {
        let tracked = self.pending_edges.contains_key(id.as_str())
            || self
                .live_actions
                .get(id.as_str())
                .is_some_and(|state| state.active)
            || self
                .previous_trigger_states
                .get(id.as_str())
                .is_some_and(|state| *state != TriggerState::None);
        if tracked
            && self
                .trigger_runtimes
                .get(id.as_str())
                .is_some_and(|runtime| !runtime.matches(triggers))
        {
            return Err(InputConfigError::ConflictingActionTriggers {
                action: id.to_string(),
            });
        }
        Ok(())
    }
}

fn resolve_action_samples(samples: Vec<ActionSample>) -> HashMap<ActionId, ActionSample> {
    let mut selected = HashMap::<ActionId, ActionSample>::new();
    for sample in samples {
        match selected.entry(sample.id.clone()) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(sample);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                // Context 已按优先级排列：高优先级值未激活时，低优先级
                // 同名 Action 可以提供活动值。
                let existing = entry.get();
                if !existing.value.is_active(existing.kind) && sample.value.is_active(sample.kind) {
                    entry.insert(sample);
                }
            }
        }
    }
    selected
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

fn should_process_touchpad_axis(amount: f32, phase: TouchPhase) -> bool {
    !matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) && amount.abs() > f32::EPSILON
}

fn normalize_scroll_delta(delta: &MouseScrollDelta, scale_factor: f32) -> (Vec2, ScrollUnit) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (Vec2::new(*x, *y), ScrollUnit::Line),
        MouseScrollDelta::PixelDelta(position) => (
            Vec2::new(position.x as f32, position.y as f32) / scale_factor,
            ScrollUnit::Pixel,
        ),
    }
}

fn normalize_ui_scroll_delta(delta: Vec2, unit: ScrollUnit) -> Vec2 {
    let sensitivity = match unit {
        ScrollUnit::Line => -38.0,
        ScrollUnit::Pixel => -1.0,
    };
    delta * sensitivity
}

#[derive(Clone, Debug, Default)]
pub struct InputFrame {
    modifier_masks: HashMap<ActionId, crate::UiModifiers>,
    actions: HashMap<ActionId, InputActionSnapshot>,
    pointer_position: Option<Vec2>,
    ui: UiInputFrame,
}

impl InputFrame {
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
mod tests {
    use super::*;
    use crate::ActionKind;
    use crate::config::{ActionConfig, BindingConfig, ContextConfig, TriggerConfig};
    use winit::keyboard::KeyCode;

    fn keyboard(key: &str) -> BindingConfig {
        BindingConfig::Keyboard {
            key: key.to_owned(),
            scale: 1.0,
        }
    }

    fn key_event(key: KeyCode, state: ElementState) -> InputEvent {
        InputEvent::keyboard(key, state)
    }

    #[test]
    fn display_failure_retires_held_content_without_forging_window_focus() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("held", ActionKind::Digital).with_binding(keyboard("Space")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();
        manager.observe_window_focus(true);
        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        manager.retire_content_input();
        assert_eq!(manager.observed_window_focus(), Some(true));
        let frame = manager.next_frame();
        assert!(!frame.bool("held"));
        assert!(!frame.just_triggered("held"));
        assert!(!frame.just_released("held"));
        assert_eq!(
            frame
                .ui()
                .events()
                .iter()
                .filter_map(|event| {
                    if let crate::UiInputEventKind::WindowFocus(value) = event.kind {
                        Some(value)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>(),
            vec![true]
        );
        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        assert!(
            manager.next_frame().bool("held"),
            "new input after qualification can start anew"
        );
    }

    #[test]
    fn press_hold_and_release_have_stable_phases() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("jump", ActionKind::Digital).with_binding(keyboard("Space")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();

        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Pressed));
        let started = manager.next_frame();
        assert!(started.bool("jump"));
        assert!(started.just_triggered("jump"));
        assert_eq!(started.phase("jump"), Some(ActionPhase::Started));

        let ongoing = manager.next_frame();
        assert!(ongoing.bool("jump"));
        assert!(!ongoing.just_triggered("jump"));
        assert_eq!(ongoing.phase("jump"), Some(ActionPhase::Ongoing));

        manager.handle_input_event(key_event(KeyCode::Space, ElementState::Released));
        let completed = manager.next_frame();
        assert!(!completed.bool("jump"));
        assert!(completed.just_released("jump"));
        assert_eq!(completed.phase("jump"), Some(ActionPhase::Completed));
    }

    #[test]
    fn fast_tap_keeps_both_edges_in_one_frame() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("tap", ActionKind::Digital).with_binding(keyboard("KeyT")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        let frame = manager.next_frame();

        assert!(!frame.bool("tap"));
        assert!(frame.just_triggered("tap"));
        assert!(frame.just_released("tap"));
    }

    #[test]
    fn disabling_a_context_clears_held_state() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(
                ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyW")),
            )],
        };
        let mut manager = InputManager::new();
        manager.apply_config(config).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyW, ElementState::Pressed));
        assert!(manager.next_frame().bool("move"));

        assert!(manager.set_context_enabled("game", false));
        let disabled = manager.next_frame();
        assert!(!disabled.bool("move"));
        assert!(disabled.just_released("move"));
        manager.handle_input_event(key_event(KeyCode::KeyW, ElementState::Released));
        assert!(manager.set_context_enabled("game", true));
        assert!(!manager.next_frame().bool("move"));
    }

    #[test]
    fn consumed_release_still_clears_a_lower_context() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("high", ActionKind::Digital)
                .with_binding(keyboard("KeyA"))
                .consuming(),
        );
        let mut high = InputContext::from_config(&high).unwrap();
        high.set_enabled(false);
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("low", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low],
            })
            .unwrap();
        manager.add_context(high).unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().bool("low"));
        manager.set_context_enabled("high", true);
        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released)));

        let frame = manager.next_frame();
        assert!(!frame.bool("low"));
        assert!(frame.just_released("low"));
    }

    #[test]
    fn consume_blocks_lower_context_for_repeated_and_transient_events() {
        let high = ContextConfig::new("high")
            .with_priority(200)
            .with_action(
                ActionConfig::new("high.key", ActionKind::Digital)
                    .with_binding(keyboard("KeyA"))
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.wheel", ActionKind::Axis1D)
                    .with_binding(BindingConfig::MouseWheel { scale: 1.0 })
                    .consuming(),
            );
        let low = ContextConfig::new("low")
            .with_priority(100)
            .with_action(
                ActionConfig::new("low.key", ActionKind::Digital).with_binding(keyboard("KeyA")),
            )
            .with_action(
                ActionConfig::new("low.wheel", ActionKind::Axis1D)
                    .with_binding(BindingConfig::MouseWheel { scale: 1.0 }),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed)));
        assert!(manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed)));
        assert!(manager.handle_input_event(InputEvent::MouseWheel(2.0)));
        let frame = manager.next_frame();
        assert!(frame.bool("high.key"));
        assert_eq!(frame.axis1d("high.wheel"), 2.0);
        assert!(!frame.bool("low.key"));
        assert_eq!(frame.axis1d("low.wheel"), 0.0);
    }

    #[test]
    fn consuming_chord_only_blocks_its_key_while_modifier_is_active() {
        let high = ContextConfig::new("shortcuts")
            .with_priority(200)
            .with_action(
                ActionConfig::new("shortcut.command", ActionKind::Digital)
                    .with_binding(keyboard("ControlLeft")),
            )
            .with_action(
                ActionConfig::new("file.open", ActionKind::Digital)
                    .with_binding(keyboard("KeyO"))
                    .with_trigger(TriggerConfig::Chord {
                        action: "shortcut.command".into(),
                    })
                    .consuming(),
            );
        let low = ContextConfig::new("text").with_priority(100).with_action(
            ActionConfig::new("text.o", ActionKind::Digital).with_binding(keyboard("KeyO")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        assert!(!manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Pressed)));
        let plain = manager.next_frame();
        assert!(plain.bool("text.o"));
        assert!(!plain.triggered("file.open"));
        assert!(!manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Released)));
        manager.next_frame();

        assert!(
            !manager.handle_input_event(key_event(KeyCode::ControlLeft, ElementState::Pressed))
        );
        assert!(manager.handle_input_event(key_event(KeyCode::KeyO, ElementState::Pressed)));
        let chorded = manager.next_frame();
        assert!(chorded.just_triggered("file.open"));
        assert!(!chorded.bool("text.o"));
    }

    #[test]
    fn consume_is_consistent_for_mouse_pointer_and_touchpad_sources() {
        let high = ContextConfig::new("high")
            .with_priority(200)
            .with_action(
                ActionConfig::new("high.mouse", ActionKind::Digital)
                    .with_binding(BindingConfig::MouseButton {
                        button: "Left".into(),
                    })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.pointer", ActionKind::Axis2D)
                    .with_binding(BindingConfig::PointerDelta {
                        button: None,
                        sensitivity: 1.0,
                    })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.0 })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.rotate", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadRotate { sensitivity: 1.0 })
                    .consuming(),
            )
            .with_action(
                ActionConfig::new("high.swipe", ActionKind::Axis2D)
                    .with_binding(BindingConfig::TouchpadSwipe {
                        sensitivity: 1.0,
                        modifier: None,
                    })
                    .consuming(),
            );
        let low = ContextConfig::new("low")
            .with_priority(100)
            .with_action(
                ActionConfig::new("low.mouse", ActionKind::Digital).with_binding(
                    BindingConfig::MouseButton {
                        button: "Left".into(),
                    },
                ),
            )
            .with_action(
                ActionConfig::new("low.pointer", ActionKind::Axis2D).with_binding(
                    BindingConfig::PointerDelta {
                        button: None,
                        sensitivity: 1.0,
                    },
                ),
            )
            .with_action(
                ActionConfig::new("low.pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.0 }),
            )
            .with_action(
                ActionConfig::new("low.rotate", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadRotate { sensitivity: 1.0 }),
            )
            .with_action(
                ActionConfig::new("low.swipe", ActionKind::Axis2D).with_binding(
                    BindingConfig::TouchpadSwipe {
                        sensitivity: 1.0,
                        modifier: None,
                    },
                ),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![low, high],
            })
            .unwrap();

        for event in [
            InputEvent::mouse_button(MouseButton::Left, ElementState::Pressed),
            InputEvent::PointerDelta(Vec2::new(2.0, -1.0)),
            InputEvent::TouchpadPinch(0.25),
            InputEvent::TouchpadRotate(0.5),
            InputEvent::TouchpadSwipe(Vec2::new(1.0, 1.0)),
        ] {
            assert!(manager.handle_input_event(event), "{event:?}");
        }

        let frame = manager.next_frame();
        assert!(frame.bool("high.mouse"));
        assert_ne!(frame.axis2d("high.pointer"), Vec2::ZERO);
        assert_ne!(frame.axis1d("high.pinch"), 0.0);
        assert_ne!(frame.axis1d("high.rotate"), 0.0);
        assert_ne!(frame.axis2d("high.swipe"), Vec2::ZERO);
        assert!(!frame.bool("low.mouse"));
        assert_eq!(frame.axis2d("low.pointer"), Vec2::ZERO);
        assert_eq!(frame.axis1d("low.pinch"), 0.0);
        assert_eq!(frame.axis1d("low.rotate"), 0.0);
        assert_eq!(frame.axis2d("low.swipe"), Vec2::ZERO);
    }

    #[test]
    fn lower_active_action_is_not_hidden_by_higher_release() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("move", ActionKind::Digital).with_binding(keyboard("KeyD")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().bool("move"));
        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));

        let frame = manager.next_frame();
        assert!(frame.bool("move"));
        assert!(!frame.just_released("move"));
    }

    fn shared_action_manager() -> InputManager {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyD")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();
        manager
    }

    #[test]
    fn shared_action_edges_preserve_event_order() {
        let mut interrupted = shared_action_manager();
        interrupted.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(interrupted.next_frame().active("shared"));

        // 高优先级先释放、低优先级后接管：逻辑 Action 真正经历
        // active -> idle -> active，因此两个边沿都必须保留。
        interrupted.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        interrupted.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        let frame = interrupted.next_frame();
        assert!(frame.active("shared"));
        assert!(frame.just_released("shared"));
        assert!(frame.just_triggered("shared"));

        let mut seamless = shared_action_manager();
        seamless.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(seamless.next_frame().active("shared"));

        // 低优先级先就绪，高优先级再释放：整个过程中逻辑
        // Action 从未停止，所以不应产生新边沿。
        seamless.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        seamless.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        let frame = seamless.next_frame();
        assert!(frame.active("shared"));
        assert!(!frame.just_released("shared"));
        assert!(!frame.just_triggered("shared"));
    }

    #[test]
    fn lower_active_mapping_masks_a_higher_mapping_cycle() {
        let mut manager = shared_action_manager();
        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Released));
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        let frame = manager.next_frame();
        assert!(frame.active("shared"));
        assert!(!frame.just_released("shared"));
        assert!(!frame.just_triggered("shared"));
    }

    #[test]
    fn lower_priority_fast_tap_is_used_when_higher_action_is_idle() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyT")),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        manager.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));

        let frame = manager.next_frame();
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn touchpad_values_are_accumulated_then_cleared() {
        let context = ContextConfig::new("gestures")
            .with_action(
                ActionConfig::new("pinch", ActionKind::Axis1D)
                    .with_binding(BindingConfig::TouchpadPinch { sensitivity: 1.5 }),
            )
            .with_action(ActionConfig::new("swipe", ActionKind::Axis2D).with_binding(
                BindingConfig::TouchpadSwipe {
                    sensitivity: 0.5,
                    modifier: None,
                },
            ));
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();
        manager.handle_input_event(InputEvent::TouchpadPinch(0.5));
        manager.handle_input_event(InputEvent::TouchpadSwipe(Vec2::new(2.0, -1.0)));

        let frame = manager.next_frame();
        assert!((frame.axis1d("pinch") - 0.75).abs() < 1.0e-6);
        assert_eq!(frame.axis2d("swipe"), Vec2::new(1.0, -0.5));
        let next = manager.next_frame();
        assert_eq!(next.axis1d("pinch"), 0.0);
        assert_eq!(next.axis2d("swipe"), Vec2::ZERO);
    }

    #[test]
    fn pointer_scroll_preserves_axes_and_filters_units() {
        let context = ContextConfig::new("scroll")
            .with_action(
                ActionConfig::new("line.zoom", ActionKind::Axis1D).with_binding(
                    BindingConfig::PointerScroll {
                        unit: ScrollUnit::Line,
                        sensitivity: 2.0,
                        modifier: None,
                    },
                ),
            )
            .with_action(
                ActionConfig::new("pixel.pan", ActionKind::Axis2D).with_binding(
                    BindingConfig::PointerScroll {
                        unit: ScrollUnit::Pixel,
                        sensitivity: 0.5,
                        modifier: None,
                    },
                ),
            );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(3.0, 2.0),
            ScrollUnit::Line,
        ));
        let line = manager.next_frame();
        assert_eq!(line.axis1d("line.zoom"), 4.0);
        assert_eq!(line.axis2d("pixel.pan"), Vec2::ZERO);

        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(8.0, -4.0),
            ScrollUnit::Pixel,
        ));
        let pixel = manager.next_frame();
        assert_eq!(pixel.axis1d("line.zoom"), 0.0);
        assert_eq!(pixel.axis2d("pixel.pan"), Vec2::new(4.0, -2.0));
        assert_eq!(manager.next_frame().axis2d("pixel.pan"), Vec2::ZERO);
    }

    #[test]
    fn pixel_scroll_is_normalized_to_logical_pixels() {
        let (delta, unit) = normalize_scroll_delta(
            &MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(20.0, -10.0)),
            2.0,
        );
        assert_eq!(unit, ScrollUnit::Pixel);
        assert_eq!(delta, Vec2::new(10.0, -5.0));
        assert_eq!(
            normalize_ui_scroll_delta(delta, unit),
            Vec2::new(-10.0, 5.0)
        );

        let (delta, unit) = normalize_scroll_delta(&MouseScrollDelta::LineDelta(1.0, -2.0), 2.0);
        assert_eq!(unit, ScrollUnit::Line);
        assert_eq!(delta, Vec2::new(1.0, -2.0));
        assert_eq!(
            normalize_ui_scroll_delta(delta, unit),
            Vec2::new(-38.0, 76.0)
        );
    }

    #[test]
    fn window_scroll_is_exposed_through_the_ui_frame_once() {
        let mut manager = InputManager::new();
        manager.set_pointer_scale_factor(2.0);
        let event = WindowEvent::MouseWheel {
            device_id: winit::event::DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(12.0, -8.0)),
            phase: winit::event::TouchPhase::Moved,
        };

        manager.handle_window_event(&event);
        assert_eq!(
            manager.next_frame().ui().scroll_delta(),
            Vec2::new(-6.0, 4.0)
        );
        assert_eq!(manager.next_frame().ui().scroll_delta(), Vec2::ZERO);
    }

    #[test]
    fn consecutive_delta_frames_do_not_restart_or_complete_an_active_action() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                        BindingConfig::PointerDelta {
                            button: None,
                            sensitivity: 1.0,
                        },
                    ),
                )],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        let first = manager.next_frame();
        assert!(first.just_triggered("look"));
        assert!(!first.just_released("look"));

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        let second = manager.next_frame();
        assert!(second.active("look"));
        assert!(!second.just_triggered("look"));
        assert!(!second.just_released("look"));
        assert_eq!(second.phase("look"), Some(ActionPhase::Ongoing));

        let completed = manager.next_frame();
        assert!(completed.just_released("look"));
    }

    #[test]
    fn focus_loss_after_a_continuous_delta_only_completes_it() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                        BindingConfig::PointerDelta {
                            button: None,
                            sensitivity: 1.0,
                        },
                    ),
                )],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        assert!(manager.next_frame().just_triggered("look"));

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        manager.focus_lost();
        let frame = manager.next_frame();
        assert!(!frame.active("look"));
        assert!(!frame.just_triggered("look"));
        assert!(frame.just_released("look"));
    }

    #[test]
    fn disabling_an_idle_same_name_context_does_not_restart_delta() {
        let high = ContextConfig::new("high").with_priority(200).with_action(
            ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                BindingConfig::PointerDelta {
                    button: Some("Right".into()),
                    sensitivity: 1.0,
                },
            ),
        );
        let low = ContextConfig::new("low").with_priority(100).with_action(
            ActionConfig::new("look", ActionKind::Axis2D).with_binding(
                BindingConfig::PointerDelta {
                    button: None,
                    sensitivity: 1.0,
                },
            ),
        );
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![high, low],
            })
            .unwrap();

        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(1.0, 0.0)));
        assert!(manager.next_frame().just_triggered("look"));

        // high 因为没有按住 Right 从未提供过 look；禁用它不应影响
        // 由 low 持续提供的逻辑 Action。
        assert!(manager.set_context_enabled("high", false));
        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(2.0, 0.0)));
        let frame = manager.next_frame();
        assert!(frame.active("look"));
        assert!(!frame.just_triggered("look"));
        assert!(!frame.just_released("look"));
    }

    #[test]
    fn disabling_or_removing_before_sampling_keeps_both_edges() {
        let make_manager = || {
            let mut manager = InputManager::new();
            manager
                .apply_config(InputConfig {
                    contexts: vec![
                        ContextConfig::new("dynamic").with_action(
                            ActionConfig::new("action", ActionKind::Digital)
                                .with_binding(keyboard("KeyA")),
                        ),
                    ],
                })
                .unwrap();
            manager
        };

        let mut disabled = make_manager();
        disabled.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(disabled.set_context_enabled("dynamic", false));
        let frame = disabled.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));

        let mut removed = make_manager();
        removed.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        removed.remove_context("dynamic").unwrap();
        let frame = removed.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn focus_loss_completes_active_actions_and_releases_ui_pointer() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        manager.ui.primary_pressed();
        assert!(manager.next_frame().active("action"));

        manager.focus_lost();
        let frame = manager.next_frame();
        assert!(frame.just_released("action"));
        assert!(frame.ui().pointer_released());
        assert!(frame.ui().pointer_left());
    }

    #[test]
    fn failed_config_keeps_previous_contexts() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("good").with_action(
                    ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyD")),
                )],
            })
            .unwrap();
        let invalid = InputConfig {
            contexts: vec![ContextConfig::new("bad").with_action(
                ActionConfig::new("bad", ActionKind::Digital).with_binding(keyboard("NotAKey")),
            )],
        };
        assert!(manager.apply_config(invalid).is_err());

        manager.handle_input_event(key_event(KeyCode::KeyD, ElementState::Pressed));
        assert!(manager.next_frame().bool("action"));
    }

    #[test]
    fn applying_a_new_config_completes_old_action_lifecycles() {
        let make_manager = || {
            let mut manager = InputManager::new();
            manager
                .apply_config(InputConfig {
                    contexts: vec![
                        ContextConfig::new("old").with_action(
                            ActionConfig::new("action", ActionKind::Digital)
                                .with_binding(keyboard("KeyA")),
                        ),
                    ],
                })
                .unwrap();
            manager
        };

        let mut active = make_manager();
        active.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(active.next_frame().active("action"));
        active.apply_config(InputConfig::default()).unwrap();
        let frame = active.next_frame();
        assert!(!frame.active("action"));
        assert!(!frame.just_triggered("action"));
        assert!(frame.just_released("action"));

        let mut pending = make_manager();
        pending.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        pending.apply_config(InputConfig::default()).unwrap();
        let frame = pending.next_frame();
        assert!(!frame.active("action"));
        assert!(frame.just_triggered("action"));
        assert!(frame.just_released("action"));
    }

    #[test]
    fn config_reload_cannot_change_an_active_action_type() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("old").with_action(
                    ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        let different_kind = InputConfig {
            contexts: vec![
                ContextConfig::new("new")
                    .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
            ],
        };
        assert!(matches!(
            manager.apply_config(different_kind),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));

        // 失败时旧 Context 仍然原子保留。
        assert_eq!(manager.contexts().count(), 1);
        assert_eq!(manager.context("old").map(InputContext::name), Some("old"));
        assert!(manager.next_frame().active("shared"));
    }

    #[test]
    fn strict_queries_distinguish_missing_and_wrong_types() {
        let mut manager = InputManager::new();
        assert_eq!(manager.pointer_scale_factor(), 1.0);
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("test").with_action(
                    ActionConfig::new("axis", ActionKind::Axis1D).with_binding(keyboard("KeyA")),
                )],
            })
            .unwrap();
        let frame = manager.next_frame();

        assert_eq!(frame.try_axis1d("axis"), Some(0.0));
        assert_eq!(frame.try_bool("axis"), None);
        assert_eq!(frame.try_axis1d("missing"), None);
        assert_eq!(frame.axis1d("missing"), 0.0);
    }

    #[test]
    fn non_finite_injected_values_are_ignored() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![
                    ContextConfig::new("test").with_action(
                        ActionConfig::new("zoom", ActionKind::Axis1D)
                            .with_binding(BindingConfig::MouseWheel { scale: 1.0 }),
                    ),
                ],
            })
            .unwrap();

        assert!(!manager.handle_input_event(InputEvent::MouseWheel(f32::NAN)));
        assert!(!manager.handle_input_event(InputEvent::MouseWheel(f32::INFINITY)));
        assert_eq!(manager.next_frame().axis1d("zoom"), 0.0);
    }

    #[test]
    fn dynamic_contexts_cannot_change_an_action_type() {
        let mut manager = InputManager::new();
        let digital = InputContext::from_config(
            &ContextConfig::new("digital")
                .with_action(ActionConfig::new("shared", ActionKind::Digital)),
        )
        .unwrap();
        let axis = InputContext::from_config(
            &ContextConfig::new("axis")
                .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
        )
        .unwrap();

        manager.add_context(digital).unwrap();
        assert!(matches!(
            manager.add_context(axis),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));
    }

    #[test]
    fn pending_lifecycle_prevents_a_same_frame_action_type_change() {
        let mut manager = InputManager::new();
        let digital = InputContext::from_config(&ContextConfig::new("digital").with_action(
            ActionConfig::new("shared", ActionKind::Digital).with_binding(keyboard("KeyA")),
        ))
        .unwrap();
        manager.add_context(digital).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("shared"));

        manager.remove_context("digital").unwrap();
        let axis = InputContext::from_config(
            &ContextConfig::new("axis")
                .with_action(ActionConfig::new("shared", ActionKind::Axis1D)),
        )
        .unwrap();
        assert!(matches!(
            manager.add_context(axis.clone()),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));

        assert!(manager.next_frame().just_released("shared"));
        manager.add_context(axis).unwrap();
        assert_eq!(manager.next_frame().try_axis1d("shared"), Some(0.0));
    }

    #[test]
    fn removed_contexts_are_completed_and_safe_to_readd() {
        let mut manager = InputManager::new();
        let context = InputContext::from_config(&ContextConfig::new("dynamic").with_action(
            ActionConfig::new("action", ActionKind::Digital).with_binding(keyboard("KeyA")),
        ))
        .unwrap();
        manager.add_context(context).unwrap();
        manager.handle_input_event(key_event(KeyCode::KeyA, ElementState::Pressed));
        assert!(manager.next_frame().active("action"));

        let removed = manager.remove_context("dynamic").unwrap();
        assert!(manager.next_frame().just_released("action"));
        manager.add_context(removed).unwrap();
        assert!(!manager.next_frame().active("action"));
    }

    fn triggered_action(name: &str, key: &str, trigger: TriggerConfig) -> ActionConfig {
        ActionConfig::new(name, ActionKind::Digital)
            .with_binding(keyboard(key))
            .with_trigger(trigger)
    }

    #[test]
    fn hold_is_ongoing_until_its_duration_then_completes_on_release() {
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("game").with_action(triggered_action(
                    "charge",
                    "KeyH",
                    TriggerConfig::Hold { duration: 0.5 },
                ))],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyH, ElementState::Pressed));
        let ongoing = manager.next_frame_with_delta(0.2);
        assert_eq!(
            ongoing.action("charge").unwrap().trigger_state(),
            TriggerState::Ongoing
        );
        assert!(!ongoing.triggered("charge"));

        let triggered = manager.next_frame_with_delta(0.3);
        assert!(triggered.just_triggered("charge"));
        assert_eq!(
            triggered.action("charge").unwrap().trigger_state(),
            TriggerState::Triggered
        );

        manager.handle_input_event(key_event(KeyCode::KeyH, ElementState::Released));
        let completed = manager.next_frame_with_delta(0.1);
        assert!(completed.just_released("charge"));
        assert_eq!(completed.phase("charge"), Some(ActionPhase::Completed));
    }

    #[test]
    fn tap_only_triggers_when_released_within_the_window() {
        let config = InputConfig {
            contexts: vec![ContextConfig::new("game").with_action(triggered_action(
                "tap",
                "KeyT",
                TriggerConfig::Tap { max_duration: 0.25 },
            ))],
        };
        let mut quick = InputManager::new();
        quick.apply_config(config.clone()).unwrap();
        quick.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        assert_eq!(
            quick
                .next_frame_with_delta(0.1)
                .action("tap")
                .unwrap()
                .trigger_state(),
            TriggerState::Ongoing
        );
        quick.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        let tapped = quick.next_frame_with_delta(0.1);
        assert!(tapped.triggered("tap"));
        assert!(tapped.just_triggered("tap"));
        assert!(!tapped.bool("tap"));
        assert!(quick.next_frame_with_delta(0.0).just_released("tap"));

        let mut slow = InputManager::new();
        slow.apply_config(config).unwrap();
        slow.handle_input_event(key_event(KeyCode::KeyT, ElementState::Pressed));
        slow.next_frame_with_delta(0.3);
        slow.handle_input_event(key_event(KeyCode::KeyT, ElementState::Released));
        assert!(!slow.next_frame_with_delta(0.0).triggered("tap"));
    }

    #[test]
    fn chord_requires_the_referenced_action_to_be_triggered() {
        let context = ContextConfig::new("game")
            .with_action(
                ActionConfig::new("aim", ActionKind::Digital).with_binding(keyboard("ShiftLeft")),
            )
            .with_action(triggered_action(
                "special",
                "KeyE",
                TriggerConfig::Chord {
                    action: "aim".into(),
                },
            ));
        let mut manager = InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![context],
            })
            .unwrap();

        manager.handle_input_event(key_event(KeyCode::KeyE, ElementState::Pressed));
        assert_eq!(
            manager
                .next_frame()
                .action("special")
                .unwrap()
                .trigger_state(),
            TriggerState::Ongoing
        );
        manager.handle_input_event(key_event(KeyCode::ShiftLeft, ElementState::Pressed));
        let chorded = manager.next_frame();
        assert!(chorded.just_triggered("special"));
        assert!(chorded.triggered("special"));
    }
}

#[cfg(test)]
#[path = "manager_modifier_tests.rs"]
mod modifier_tests;
