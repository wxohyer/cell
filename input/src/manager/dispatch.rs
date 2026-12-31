//! InputManager 上下文管理、窗口事件分发与帧推进实现。

use super::*;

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
            if self.touch.reset() {
                self.ui.cancel_primary_touch();
                self.cursor_position = None;
                return;
            }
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

    pub(super) fn configured_modifier_masks(&self) -> HashMap<ActionId, crate::UiModifiers> {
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

    pub(super) fn dispatch_to_contexts(&mut self, event: InputEvent) -> bool {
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
    pub(super) fn observe_modifiers(&mut self, state: winit::keyboard::ModifiersState) -> bool {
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

    /// 返回当前平板触屏手势参数配置。
    pub fn tablet_touch_profile(&self) -> TabletTouchProfile {
        self.touch.profile()
    }

    /// 更新平板触屏手势参数配置（统一作用于三星/苹果/华为等平板触控输入）。
    pub fn set_tablet_touch_profile(&mut self, profile: TabletTouchProfile) {
        self.touch.set_profile(profile);
    }

    /// 当前是否处于等待单指长按触发右键菜单的阶段，供宿主事件循环按需唤醒。
    pub fn has_pending_touch_long_press(&self) -> bool {
        self.touch.has_pending_long_press()
    }

    fn current_modifiers_state(&self) -> winit::keyboard::ModifiersState {
        let mut state = winit::keyboard::ModifiersState::empty();
        if self.modifier_state[ModifierKey::Shift.index()] {
            state |= winit::keyboard::ModifiersState::SHIFT;
        }
        if self.modifier_state[ModifierKey::Control.index()] {
            state |= winit::keyboard::ModifiersState::CONTROL;
        }
        if self.modifier_state[ModifierKey::Alt.index()] {
            state |= winit::keyboard::ModifiersState::ALT;
        }
        if self.modifier_state[ModifierKey::Command.index()] {
            state |= winit::keyboard::ModifiersState::SUPER;
        }
        state
    }

    /// 统一处理单指点击/拖拽/长按右键，以及双指捏合缩放、双指旋转/平移、三指平移手势。
    fn handle_touch(&mut self, touch: &winit::event::Touch) -> bool {
        let modifiers = self.current_modifiers_state();
        let outcome = self.touch.handle_touch(
            touch,
            self.pointer_scale_factor,
            !self.pressed_mouse_buttons.is_empty(),
            modifiers,
            &mut self.cursor_position,
            &mut self.ui,
        );
        if let Some(pinch_delta) = outcome.pinch_delta {
            self.handle_input_event(InputEvent::TouchpadPinch(pinch_delta));
        }
        outcome.consumed
    }

    pub fn has_pending_file_drop(&self) -> bool {
        self.pending_drop.is_some()
    }

    /// Record a completed native drop. Drag hover and cancellation never enqueue files.
    pub fn drop_file(&mut self, path: std::path::PathBuf, position: Option<Vec2>) {
        const MAX_PENDING_PATHS: usize = 32;
        let drop = self.pending_drop.get_or_insert_with(|| FileDrop {
            paths: Vec::new(),
            position,
            overflow: false,
        });
        if drop.paths.len() < MAX_PENDING_PATHS {
            drop.paths.push(path);
        } else {
            drop.overflow = true;
        }
    }

    /// 把 winit 窗口事件适配为底层输入事件，并同步收集 EUI 所需的文本/指针输入。
    pub fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput {
                device_id,
                event,
                is_synthetic,
            } => {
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
                self.ui
                    .window_keyboard_input(*device_id, event, *is_synthetic, consumed);
                return consumed;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                return self.observe_modifiers(modifiers.state());
            }
            WindowEvent::Ime(Ime::Commit(text)) => self.ui.commit_text(text),
            WindowEvent::Ime(Ime::Preedit(text, cursor)) => {
                self.ui.preedit_text(text, *cursor);
            }
            WindowEvent::Touch(touch) => return self.handle_touch(touch),
            // Some hosts interleave compatibility mouse events with touch.
            // Do not let them steal or duplicate a captured finger transaction.
            WindowEvent::CursorMoved { .. } | WindowEvent::CursorLeft { .. }
                if self.touch.should_suppress_compat_mouse() => return true,
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. }
                if self.touch.should_suppress_compat_mouse() => {
                    self.ignore_touch_mouse_release = *state == ElementState::Pressed;
                    return true;
                }
            WindowEvent::MouseInput { state: ElementState::Released, button: MouseButton::Left, .. }
                if self.ignore_touch_mouse_release => {
                    self.ignore_touch_mouse_release = false;
                    return true;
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
                    self.ignore_touch_mouse_release = false;
                }
                let consumed = self.handle_input_event(InputEvent::MouseButton {
                    button: *button,
                    state: *state,
                });
                let button = match button {
                    MouseButton::Left => crate::UiPointerButton::Primary,
                    MouseButton::Right => crate::UiPointerButton::Secondary,
                    MouseButton::Middle => crate::UiPointerButton::Middle,
                    MouseButton::Back => crate::UiPointerButton::Back,
                    MouseButton::Forward => crate::UiPointerButton::Forward,
                    _ => return consumed,
                };
                self.ui.set_pointer_meta(crate::UiPointerMeta::default());
                self.ui
                    .pointer_button(button, *state == ElementState::Pressed, consumed);
                return consumed;
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (delta, unit) = normalize_scroll_delta(delta, self.pointer_scale_factor);
                let has_delta = delta.length_squared() > 1.0e-6;
                let logical = if has_delta {
                    normalize_ui_scroll_delta(delta, unit)
                } else {
                    Vec2::ZERO
                };
                let precise_macos = crate::is_macos_host() && unit == ScrollUnit::Pixel;
                let mut is_momentum = false;
                let mut deferred_scroll_ended: Option<TouchPhase> = None;

                if precise_macos || matches!(*phase, TouchPhase::Ended | TouchPhase::Cancelled) {
                    match *phase {
                        TouchPhase::Started => {
                            if !has_delta {
                                // AppKit NSEventPhase::MayBegin：手指刚落上触控板。
                                if self.scroll_phase.in_momentum {
                                    observe_gesture(
                                        &mut self.ui,
                                        crate::UiGesture::ScrollMomentum,
                                        TouchPhase::Ended,
                                    );
                                }
                                self.scroll_phase.fingers_touching = true;
                                self.scroll_phase.in_momentum = false;
                                self.scroll_phase.since_touch_ended = None;
                                self.scroll_phase.peak_touch_delta_len = 0.0;
                                observe_gesture(
                                    &mut self.ui,
                                    crate::UiGesture::Scroll,
                                    TouchPhase::Started,
                                );
                            } else {
                                let within_window = self
                                    .scroll_phase
                                    .since_touch_ended
                                    .is_some_and(|elapsed| elapsed <= 0.15);
                                let same_dir =
                                    logical.dot(self.scroll_phase.last_touch_delta) > 0.0;
                                let ref_speed = self
                                    .scroll_phase
                                    .last_touch_delta
                                    .length()
                                    .max(self.scroll_phase.peak_touch_delta_len);
                                let plausible_speed = logical.length() <= ref_speed * 2.0 + 16.0;
                                if !self.scroll_phase.fingers_touching
                                    && within_window
                                    && same_dir
                                    && plausible_speed
                                {
                                    // AppKit momentumPhase::Began：紧随抬手后的系统惯性滚动。
                                    self.scroll_phase.in_momentum = true;
                                    self.scroll_phase.since_touch_ended = None;
                                    is_momentum = true;
                                    observe_gesture(
                                        &mut self.ui,
                                        crate::UiGesture::ScrollMomentum,
                                        TouchPhase::Started,
                                    );
                                } else {
                                    if self.scroll_phase.in_momentum {
                                        observe_gesture(
                                            &mut self.ui,
                                            crate::UiGesture::ScrollMomentum,
                                            TouchPhase::Ended,
                                        );
                                    }
                                    self.scroll_phase.fingers_touching = true;
                                    self.scroll_phase.in_momentum = false;
                                    self.scroll_phase.since_touch_ended = None;
                                    self.scroll_phase.last_touch_delta = logical;
                                    self.scroll_phase.peak_touch_delta_len = logical.length();
                                    observe_gesture(
                                        &mut self.ui,
                                        crate::UiGesture::Scroll,
                                        TouchPhase::Started,
                                    );
                                }
                            }
                        }
                        TouchPhase::Moved => {
                            if self.scroll_phase.in_momentum {
                                is_momentum = true;
                            } else if !self.scroll_phase.fingers_touching
                                && has_delta
                                && self
                                    .scroll_phase
                                    .since_touch_ended
                                    .is_some_and(|elapsed| elapsed <= 0.15)
                                && logical.dot(self.scroll_phase.last_touch_delta) > 0.0
                            {
                                self.scroll_phase.in_momentum = true;
                                self.scroll_phase.since_touch_ended = None;
                                is_momentum = true;
                                observe_gesture(
                                    &mut self.ui,
                                    crate::UiGesture::ScrollMomentum,
                                    TouchPhase::Started,
                                );
                            } else if has_delta {
                                let len = logical.length();
                                self.scroll_phase.peak_touch_delta_len =
                                    self.scroll_phase.peak_touch_delta_len.max(len);
                                if len >= 1.0
                                    || self.scroll_phase.last_touch_delta.length_squared() <= 1.0e-6
                                {
                                    self.scroll_phase.last_touch_delta = logical;
                                }
                            }
                        }
                        TouchPhase::Ended | TouchPhase::Cancelled => {
                            if self.scroll_phase.in_momentum {
                                self.scroll_phase.in_momentum = false;
                                self.scroll_phase.fingers_touching = false;
                                self.scroll_phase.since_touch_ended = None;
                                self.scroll_phase.peak_touch_delta_len = 0.0;
                                observe_gesture(
                                    &mut self.ui,
                                    crate::UiGesture::ScrollMomentum,
                                    *phase,
                                );
                            } else {
                                self.scroll_phase.fingers_touching = false;
                                self.scroll_phase.since_touch_ended = Some(0.0);
                                deferred_scroll_ended = Some(*phase);
                            }
                        }
                    }
                }

                let mut handled = false;
                if has_delta {
                    // AppKit 及 macOS 浏览器的精确滚动走 PixelDelta，普通滚轮保留 LineDelta。
                    if precise_macos {
                        let _ = is_momentum;
                        self.ui.touchpad_scroll(logical);
                    } else {
                        self.ui.scroll(logical);
                    }
                    handled = self.handle_input_event(InputEvent::PointerScroll { delta, unit });
                }
                if let Some(end_phase) = deferred_scroll_ended {
                    // 若末尾帧既带微小增量又带 Ended，先分发增量再发抬手边沿，确保立刻回弹。
                    observe_gesture(&mut self.ui, crate::UiGesture::Scroll, end_phase);
                }
                if handled {
                    return true;
                }
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                observe_gesture(&mut self.ui, crate::UiGesture::Pinch, *phase);
                let amount = *delta as f32;
                if should_process_touchpad_axis(amount, *phase) {
                    return self.handle_input_event(InputEvent::TouchpadPinch(amount));
                }
            }
            WindowEvent::RotationGesture { delta, phase, .. } => {
                observe_gesture(&mut self.ui, crate::UiGesture::Rotate, *phase);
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
            WindowEvent::DroppedFile(path) => self.drop_file(path.clone(), None),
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
        self.touch
            .advance_frame(delta_seconds, &mut self.cursor_position, &mut self.ui);
        if let Some(elapsed) = &mut self.scroll_phase.since_touch_ended {
            *elapsed += delta_seconds;
            if *elapsed > 0.15 {
                self.scroll_phase.since_touch_ended = None;
            }
        }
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
            file_drop: self.pending_drop.take(),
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
        self.touch.reset();
        self.ignore_touch_mouse_release = false;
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

    pub(super) fn focus_lost(&mut self) {
        self.touch.reset();
        self.ignore_touch_mouse_release = false;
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
}

fn observe_gesture(ui: &mut crate::UiInputCollector, gesture: crate::UiGesture, phase: TouchPhase) {
    use crate::UiGesturePhase;
    let phase = match phase {
        TouchPhase::Started => UiGesturePhase::Started,
        TouchPhase::Ended => UiGesturePhase::Ended,
        TouchPhase::Cancelled => UiGesturePhase::Cancelled,
        TouchPhase::Moved => return,
    };
    ui.gesture(gesture, phase);
}

pub(super) fn should_process_touchpad_axis(amount: f32, phase: TouchPhase) -> bool {
    !matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled) && amount.abs() > f32::EPSILON
}

pub(super) fn normalize_scroll_delta(delta: &MouseScrollDelta, scale_factor: f32) -> (Vec2, ScrollUnit) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => (Vec2::new(*x, *y), ScrollUnit::Line),
        MouseScrollDelta::PixelDelta(position) => (
            Vec2::new(position.x as f32, position.y as f32) / scale_factor,
            ScrollUnit::Pixel,
        ),
    }
}

pub(super) fn normalize_ui_scroll_delta(delta: Vec2, unit: ScrollUnit) -> Vec2 {
    let sensitivity = match unit {
        ScrollUnit::Line => -38.0,
        ScrollUnit::Pixel => -1.0,
    };
    delta * sensitivity
}

