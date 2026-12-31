use math::Vec2;
use winit::event::{DeviceId, ElementState, KeyEvent};
use winit::keyboard::{Key, ModifiersState, NamedKey};

mod key_binding;
use key_binding::KeyBindings;
pub use key_binding::{UiKeyBinding, UiKeyStroke, UiKeypadKey};

/// A platform-independent request to move keyboard focus through the UI tree.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiFocusNavigation {
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UiModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    /// The platform Super/Meta key: Command on macOS, Windows/Super elsewhere.
    pub command: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UiImePreedit {
    pub text: String,
    pub cursor: Option<(usize, usize)>,
}

/// Keys with UI meaning. Text is delivered separately from keyboard identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UiInputKey {
    Enter,
    Space,
    Escape,
    Tab,
    Backspace,
    Delete,
    F2,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Home,
    End,
    PageUp,
    PageDown,
    Character(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiInputCommand {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Rename,
    Duplicate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiGesture {
    Pinch,
    Rotate,
    Scroll,
    /// macOS 触控板/妙控鼠标在抬手后由系统发出的惯性滚动阶段，与手指直接滑动区分。
    ScrollMomentum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiGesturePhase {
    Started,
    Ended,
    Cancelled,
}

/// 平台无关的指针唯一身份（鼠标固定为 `MOUSE`，触摸/触控笔由平台分配）。
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct UiPointerId(pub u64);

impl UiPointerId {
    pub const MOUSE: Self = Self(0);
}

/// 平台无关的指针设备来源。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum UiPointerSource {
    #[default]
    Mouse,
    Touch,
    Pen,
}

/// 平台无关的指针元数据（指针身份、来源、主指针标识、压感、倾斜与接触面积）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiPointerMeta {
    pub pointer_id: UiPointerId,
    pub source: UiPointerSource,
    pub is_primary: bool,
    /// 归一化压感（`0.0..=1.0`，普通鼠标默认 `0.5`）。
    pub pressure: f32,
    /// 可选触控笔倾斜角 `(x, y)`（度数）。
    pub tilt: Option<Vec2>,
    /// 可选触摸接触区域尺寸 `(width, height)`（逻辑像素）。
    pub contact_size: Option<Vec2>,
}

impl Default for UiPointerMeta {
    fn default() -> Self {
        Self {
            pointer_id: UiPointerId::MOUSE,
            source: UiPointerSource::Mouse,
            is_primary: true,
            pressure: 0.5,
            tilt: None,
            contact_size: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiPointerButton {
    Primary,
    Secondary,
    Middle,
    Back,
    Forward,
}

/// One ordered, platform-neutral interaction. It never contains widget identities.
#[derive(Clone, Debug, PartialEq)]
pub enum UiInputEventKind {
    Gesture {
        gesture: UiGesture,
        phase: UiGesturePhase,
    },
    PointerMove,
    PointerLeave,
    PointerButton {
        button: UiPointerButton,
        pressed: bool,
    },
    Wheel(Vec2),
    /// macOS 的精确滚动，保留来源供视口识别双指手势。
    TouchpadScroll(Vec2),
    /// Ordered logarithmic zoom from a platform-neutral pinch input.
    Pinch(f32),
    Key {
        key: UiInputKey,
        pressed: bool,
        repeat: bool,
    },
    /// A key binding edge with no accompanying Widget input.
    KeyBindingOnly,
    Text(String),
    Ime(UiImePreedit),
    WindowFocus(bool),
    Modifiers,
    Command {
        command: UiInputCommand,
        text: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiInputEvent {
    pub kind: UiInputEventKind,
    /// Binding identity for a platform key, including keys translated to UI commands.
    pub key_binding: Option<UiKeyBinding>,
    /// A host action claimed this mouse edge. Widgets still receive the pointer event.
    pub pointer_binding_consumed: bool,
    pub pointer_position: Option<Vec2>,
    pub pointer_meta: UiPointerMeta,
    pub pointer_down: bool,
    pub secondary_pointer_down: bool,
    pub modifiers: UiModifiers,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UiInputFrame {
    events: Vec<UiInputEvent>,
    diagnostic_batch: Option<u64>,
    pub pointer_position: Option<Vec2>,
    delta_seconds: f32,
    pointer_left: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    pointer_down: bool,
    secondary_pointer_pressed: bool,
    secondary_pointer_released: bool,
    secondary_pointer_down: bool,
    scroll_delta: Vec2,
    activate: bool,
    cancel: bool,
    focus_navigation: Vec<UiFocusNavigation>,
    submit_text: bool,
    inserted_text: String,
    backspace: u32,
    delete: u32,
    move_left: u32,
    move_right: u32,
    move_up: u32,
    move_down: u32,
    move_to_start: bool,
    move_to_end: bool,
    select_all: bool,
    copy: bool,
    cut: bool,
    paste: bool,
    undo: bool,
    redo: bool,
    rename: bool,
    duplicate: bool,
    paste_text: Option<String>,
    modifiers: UiModifiers,
    window_focused: Option<bool>,
    ime_preedit: Option<UiImePreedit>,
}

impl UiInputFrame {
    /// Optional host-local diagnostic correlation, never an input/authority ID.
    pub fn diagnostic_batch(&self) -> Option<u64> {
        self.diagnostic_batch
    }

    /// Attaches observation-only correlation without modifying ordered events.
    pub fn set_diagnostic_batch(&mut self, batch: Option<u64>) {
        self.diagnostic_batch = batch;
    }
    /// Interactions in arrival order. Aggregate getters are query projections.
    pub fn events(&self) -> &[UiInputEvent] {
        &self.events
    }
    pub fn pointer_pressed(&self) -> bool {
        self.pointer_pressed
    }

    pub fn delta_seconds(&self) -> f32 {
        self.delta_seconds
    }

    pub fn pointer_position(&self) -> Option<Vec2> {
        self.pointer_position
    }

    pub fn pointer_released(&self) -> bool {
        self.pointer_released
    }

    pub fn pointer_down(&self) -> bool {
        self.pointer_down
    }

    pub fn secondary_pointer_pressed(&self) -> bool {
        self.secondary_pointer_pressed
    }

    pub fn secondary_pointer_released(&self) -> bool {
        self.secondary_pointer_released
    }

    pub fn secondary_pointer_down(&self) -> bool {
        self.secondary_pointer_down
    }

    pub fn scroll_delta(&self) -> Vec2 {
        self.scroll_delta
    }

    pub fn pointer_left(&self) -> bool {
        self.pointer_left
    }

    pub fn activate_requested(&self) -> bool {
        self.activate
    }

    /// Whether the user requested cancellation, normally with Escape.
    pub fn cancel_requested(&self) -> bool {
        self.cancel
    }

    pub fn focus_navigation(&self) -> &[UiFocusNavigation] {
        &self.focus_navigation
    }

    pub fn text_submitted(&self) -> bool {
        self.submit_text
    }

    pub fn inserted_text(&self) -> &str {
        &self.inserted_text
    }

    pub fn backspace_count(&self) -> u32 {
        self.backspace
    }

    pub fn delete_count(&self) -> u32 {
        self.delete
    }

    pub fn move_left_count(&self) -> u32 {
        self.move_left
    }

    pub fn move_right_count(&self) -> u32 {
        self.move_right
    }

    pub fn move_up_count(&self) -> u32 {
        self.move_up
    }

    pub fn move_down_count(&self) -> u32 {
        self.move_down
    }

    pub fn move_to_start_requested(&self) -> bool {
        self.move_to_start
    }

    pub fn move_to_end_requested(&self) -> bool {
        self.move_to_end
    }

    pub fn select_all_requested(&self) -> bool {
        self.select_all
    }

    /// Whether the platform copy shortcut was pressed during this frame.
    pub fn copy_requested(&self) -> bool {
        self.copy
    }

    pub fn cut_requested(&self) -> bool {
        self.cut
    }

    pub fn paste_requested(&self) -> bool {
        self.paste
    }

    pub fn undo_requested(&self) -> bool {
        self.undo
    }

    pub fn redo_requested(&self) -> bool {
        self.redo
    }

    pub fn rename_requested(&self) -> bool {
        self.rename
    }

    pub fn duplicate_requested(&self) -> bool {
        self.duplicate
    }

    pub fn paste_text(&self) -> Option<&str> {
        self.paste_text.as_deref()
    }

    pub fn supply_paste_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        for event in &mut self.events {
            if let UiInputEventKind::Command {
                command: UiInputCommand::Paste,
                text: payload,
            } = &mut event.kind
            {
                *payload = Some(text.clone());
            }
        }
        self.paste_text = Some(text);
    }

    pub fn modifiers(&self) -> UiModifiers {
        self.modifiers
    }

    pub fn window_focused(&self) -> Option<bool> {
        self.window_focused
    }

    pub fn ime_preedit(&self) -> Option<&UiImePreedit> {
        self.ime_preedit.as_ref()
    }
}

// Collector that accumulates input events for the UI system.
#[derive(Default)]
pub struct UiInputCollector {
    key_bindings: KeyBindings,
    events: Vec<UiInputEvent>,
    pointer_position: Option<Vec2>,
    pointer_meta: UiPointerMeta,
    pointer_left: bool,
    pointer_pressed: bool,
    pointer_released: bool,
    pointer_down: bool,
    secondary_pointer_pressed: bool,
    secondary_pointer_released: bool,
    secondary_pointer_down: bool,
    scroll_delta: Vec2,
    activate: bool,
    cancel: bool,
    focus_navigation: Vec<UiFocusNavigation>,
    submit_text: bool,
    inserted_text: String,
    backspace: u32,
    delete: u32,
    move_left: u32,
    move_right: u32,
    move_up: u32,
    move_down: u32,
    move_to_start: bool,
    move_to_end: bool,
    select_all: bool,
    copy: bool,
    cut: bool,
    paste: bool,
    undo: bool,
    redo: bool,
    rename: bool,
    duplicate: bool,
    modifiers: ModifiersState,
    window_focused: Option<bool>,
    ime_preedit: Option<UiImePreedit>,
}

impl UiInputCollector {
    /// Position for host-side events interleaved with the next UI frame.
    pub fn pending_event_count(&self) -> usize {
        self.events.len()
    }

    /// Retire content held/queued state without inventing an OS focus event.
    pub fn retire_content_input(&mut self) {
        let modifiers = self.modifiers;
        let window_focused = self.window_focused;
        let events = self
            .events
            .drain(..)
            .filter(|event| matches!(event.kind, UiInputEventKind::WindowFocus(_)))
            .collect();
        *self = Self {
            modifiers,
            window_focused,
            events,
            ..Self::default()
        };
    }

    pub fn gesture(&mut self, gesture: UiGesture, phase: UiGesturePhase) {
        self.emit(UiInputEventKind::Gesture { gesture, phase });
    }

    fn emit(&mut self, kind: UiInputEventKind) {
        self.events.push(self.event(kind));
    }

    fn emit_with_binding(&mut self, kind: UiInputEventKind, key_binding: Option<UiKeyBinding>) {
        self.events.push(UiInputEvent {
            key_binding,
            ..self.event(kind)
        });
    }

    fn event(&self, kind: UiInputEventKind) -> UiInputEvent {
        UiInputEvent {
            kind,
            key_binding: None,
            pointer_binding_consumed: false,
            pointer_position: self.pointer_position,
            pointer_meta: self.pointer_meta,
            pointer_down: self.pointer_down,
            secondary_pointer_down: self.secondary_pointer_down,
            modifiers: UiModifiers {
                shift: self.modifiers.shift_key(),
                control: self.modifiers.control_key(),
                alt: self.modifiers.alt_key(),
                command: self.modifiers.super_key(),
            },
        }
    }

    pub fn pointer_moved(&mut self, position: Vec2) {
        self.pointer_position = Some(position);
        self.pointer_left = false;
        self.emit(UiInputEventKind::PointerMove);
    }

    pub fn pointer_left(&mut self) {
        self.pointer_position = None;
        self.pointer_left = true;
        self.emit(UiInputEventKind::PointerLeave);
    }

    /// Cancel capture through the normal pointer-leave transaction, not a click.
    pub(crate) fn cancel_primary_touch(&mut self) {
        self.pointer_down = false;
        self.pointer_left();
    }

    pub fn primary_pressed(&mut self) {
        self.pointer_button(UiPointerButton::Primary, true, false);
    }

    pub fn primary_released(&mut self) {
        self.pointer_button(UiPointerButton::Primary, false, false);
    }

    pub fn secondary_pressed(&mut self) {
        self.pointer_button(UiPointerButton::Secondary, true, false);
    }

    pub fn secondary_released(&mut self) {
        self.pointer_button(UiPointerButton::Secondary, false, false);
    }

    pub fn middle_button(&mut self, pressed: bool) {
        self.pointer_button(UiPointerButton::Middle, pressed, false);
    }

    /// 更新当前指针设备元数据（由输入适配层在触摸/触控笔/鼠标切换时设置）。
    pub fn set_pointer_meta(&mut self, mut meta: UiPointerMeta) {
        if meta.pressure.is_finite() {
            meta.pressure = meta.pressure.clamp(0.0, 1.0);
        } else {
            meta.pressure = 0.5;
        }
        self.pointer_meta = meta;
    }

    /// Collect an ordered mouse edge together with the host action's disposition.
    pub fn pointer_button(&mut self, button: UiPointerButton, pressed: bool, host_consumed: bool) {
        match button {
            UiPointerButton::Primary => {
                self.pointer_pressed |= pressed;
                self.pointer_released |= !pressed;
                self.pointer_down = pressed;
            }
            UiPointerButton::Secondary => {
                self.secondary_pointer_pressed |= pressed;
                self.secondary_pointer_released |= !pressed;
                self.secondary_pointer_down = pressed;
            }
            UiPointerButton::Middle | UiPointerButton::Back | UiPointerButton::Forward => {}
        }
        self.events.push(UiInputEvent {
            pointer_binding_consumed: host_consumed,
            ..self.event(UiInputEventKind::PointerButton { button, pressed })
        });
    }

    pub fn pinch(&mut self, delta: f32) {
        if delta.is_finite() && delta != 0.0 {
            self.emit(UiInputEventKind::Pinch(delta.clamp(-1.0, 1.0)));
        }
    }

    pub fn scroll(&mut self, delta: Vec2) {
        self.collect_scroll(delta, UiInputEventKind::Wheel);
    }

    pub fn touchpad_scroll(&mut self, delta: Vec2) {
        self.collect_scroll(delta, UiInputEventKind::TouchpadScroll);
    }

    fn collect_scroll(&mut self, delta: Vec2, kind: fn(Vec2) -> UiInputEventKind) {
        if delta.x.is_finite() && delta.y.is_finite() {
            self.scroll_delta += delta;
            self.emit(kind(delta));
        }
    }

    pub fn keyboard_input(&mut self, event: &KeyEvent) {
        self.window_keyboard_input(DeviceId::dummy(), event, false, false);
    }

    pub(crate) fn window_keyboard_input(
        &mut self,
        device: DeviceId,
        event: &KeyEvent,
        synthetic: bool,
        consumed: bool,
    ) {
        let binding = (!synthetic)
            .then(|| {
                self.key_bindings
                    .observe(device, event, self.modifiers, consumed)
            })
            .flatten();
        if consumed {
            if binding.is_some() {
                self.emit_with_binding(UiInputEventKind::KeyBindingOnly, binding);
            }
            return;
        }
        if event.state != ElementState::Pressed {
            if let Some(key) = ui_key(&event.logical_key) {
                self.emit_with_binding(
                    UiInputEventKind::Key {
                        key,
                        pressed: false,
                        repeat: event.repeat,
                    },
                    binding,
                );
            } else if binding.is_some() {
                self.emit_with_binding(UiInputEventKind::KeyBindingOnly, binding);
            }
            return;
        }
        self.key_pressed(
            &event.logical_key,
            event.text.as_deref(),
            event.repeat,
            binding,
        );
    }

    fn key_pressed(
        &mut self,
        key: &Key,
        text: Option<&str>,
        repeat: bool,
        binding: Option<UiKeyBinding>,
    ) {
        if let Some(command) = keyboard_command(key, self.modifiers) {
            self.command_with_binding(command, binding);
            return;
        }
        match key {
            Key::Character(value) => self.emit_with_binding(
                UiInputEventKind::Key {
                    key: UiInputKey::Character(value.to_string()),
                    pressed: true,
                    repeat,
                },
                binding,
            ),
            Key::Named(named) => {
                if let Some(text) = text {
                    self.push_text(text);
                }
                self.named_key_event(*named, repeat, binding);
                return;
            }
            _ if binding.is_some() => {
                self.emit_with_binding(UiInputEventKind::KeyBindingOnly, binding)
            }
            _ => {}
        }
        if let Some(text) = text
            && !self.modifiers.super_key()
            && !(self.modifiers.control_key() && !self.modifiers.alt_key())
        {
            self.push_text(text);
        }
    }

    #[cfg(test)]
    fn named_key_pressed(&mut self, named: NamedKey) {
        self.named_key_event(named, false, None);
    }

    fn named_key_event(&mut self, named: NamedKey, repeat: bool, binding: Option<UiKeyBinding>) {
        if let Some(key) = ui_key(&Key::Named(named)) {
            self.emit_with_binding(
                UiInputEventKind::Key {
                    key,
                    pressed: true,
                    repeat,
                },
                binding,
            );
        } else if binding.is_some() {
            self.emit_with_binding(UiInputEventKind::KeyBindingOnly, binding);
        }
        match named {
            NamedKey::Enter => {
                self.activate = true;
                self.submit_text = true;
            }
            NamedKey::Space => {
                self.activate = true;
            }
            NamedKey::Escape => {
                self.cancel = true;
            }
            NamedKey::Tab => {
                self.focus_navigation.push(if self.modifiers.shift_key() {
                    UiFocusNavigation::Previous
                } else {
                    UiFocusNavigation::Next
                });
            }
            NamedKey::Backspace => {
                self.backspace = self.backspace.saturating_add(1);
            }
            NamedKey::Delete => {
                self.delete = self.delete.saturating_add(1);
            }
            NamedKey::F2 => {
                self.rename = true;
            }
            NamedKey::ArrowLeft => {
                self.move_left = self.move_left.saturating_add(1);
            }
            NamedKey::ArrowRight => {
                self.move_right = self.move_right.saturating_add(1);
            }
            NamedKey::ArrowUp => {
                self.move_up = self.move_up.saturating_add(1);
            }
            NamedKey::ArrowDown => {
                self.move_down = self.move_down.saturating_add(1);
            }
            NamedKey::Home => {
                self.move_to_start = true;
            }
            NamedKey::End => {
                self.move_to_end = true;
            }
            _ => {}
        }
    }

    /// Injects a UI key without platform event types; text is supplied separately.
    pub fn key_input(&mut self, key: UiInputKey, pressed: bool, repeat: bool) {
        let binding = Some(UiKeyBinding::injected(key.clone(), pressed, repeat));
        if !pressed {
            self.emit_with_binding(
                UiInputEventKind::Key {
                    key,
                    pressed,
                    repeat,
                },
                binding,
            );
            return;
        }
        let named = match key {
            UiInputKey::Enter => NamedKey::Enter,
            UiInputKey::Space => NamedKey::Space,
            UiInputKey::Escape => NamedKey::Escape,
            UiInputKey::Tab => NamedKey::Tab,
            UiInputKey::Backspace => NamedKey::Backspace,
            UiInputKey::Delete => NamedKey::Delete,
            UiInputKey::F2 => NamedKey::F2,
            UiInputKey::ArrowLeft => NamedKey::ArrowLeft,
            UiInputKey::ArrowRight => NamedKey::ArrowRight,
            UiInputKey::ArrowUp => NamedKey::ArrowUp,
            UiInputKey::ArrowDown => NamedKey::ArrowDown,
            UiInputKey::Home => NamedKey::Home,
            UiInputKey::End => NamedKey::End,
            UiInputKey::PageUp => NamedKey::PageUp,
            UiInputKey::PageDown => NamedKey::PageDown,
            UiInputKey::Character(_) => {
                self.emit_with_binding(
                    UiInputEventKind::Key {
                        key,
                        pressed,
                        repeat,
                    },
                    binding,
                );
                return;
            }
        };
        self.named_key_event(named, repeat, binding);
    }

    pub fn insert_text(&mut self, text: &str) {
        self.push_text(text);
    }

    /// Delivers browser/OS clipboard data in event order, coalescing only the
    /// matching keyboard command with no intervening semantic input.
    pub fn clipboard_command(&mut self, command: UiInputCommand, text: Option<String>) {
        let last = self.events.iter_mut().rev().find(|event| {
            !matches!(
                event.kind,
                UiInputEventKind::Modifiers
                    | UiInputEventKind::KeyBindingOnly
                    | UiInputEventKind::Key { pressed: false, .. }
            )
        });
        if let Some(event) = last
            && let UiInputEventKind::Command {
                command: pending,
                text: payload,
            } = &mut event.kind
            && *pending == command
            && payload.is_none()
        {
            *payload = text;
            return;
        }
        self.command(command);
        if let Some(event) = self.events.last_mut()
            && let UiInputEventKind::Command { text: payload, .. } = &mut event.kind
        {
            *payload = text;
        }
    }

    pub fn command(&mut self, command: UiInputCommand) {
        self.command_with_binding(command, None);
    }

    fn command_with_binding(&mut self, command: UiInputCommand, binding: Option<UiKeyBinding>) {
        match command {
            UiInputCommand::Redo => self.redo = true,
            UiInputCommand::Undo => self.undo = true,
            UiInputCommand::Duplicate => self.duplicate = true,
            UiInputCommand::SelectAll => self.select_all = true,
            UiInputCommand::Copy => self.copy = true,
            UiInputCommand::Cut => self.cut = true,
            UiInputCommand::Paste => self.paste = true,
            UiInputCommand::Rename => self.rename = true,
        }
        self.emit_with_binding(
            UiInputEventKind::Command {
                command,
                text: None,
            },
            binding,
        );
    }

    /// 保存当前修饰键状态，用于识别 Command+A 等文本编辑快捷键。
    pub fn modifiers_changed(&mut self, modifiers: ModifiersState) {
        self.modifiers = modifiers;
        self.emit(UiInputEventKind::Modifiers);
    }

    /// Injects a normalized modifier snapshot through the same ordered input path.
    pub fn modifiers_input(&mut self, modifiers: UiModifiers) {
        let mut state = ModifiersState::empty();
        state.set(ModifiersState::SHIFT, modifiers.shift);
        state.set(ModifiersState::CONTROL, modifiers.control);
        state.set(ModifiersState::ALT, modifiers.alt);
        state.set(ModifiersState::SUPER, modifiers.command);
        self.modifiers_changed(state);
    }

    pub fn focus_lost(&mut self) {
        self.modifiers = ModifiersState::empty();
        self.key_bindings.clear();
        self.pointer_position = None;
        self.pointer_released |= self.pointer_down;
        self.pointer_down = false;
        self.pointer_pressed = false;
        self.secondary_pointer_released |= self.secondary_pointer_down;
        self.secondary_pointer_down = false;
        self.secondary_pointer_pressed = false;
        self.pointer_left = true;
        self.window_focused = Some(false);
        self.ime_preedit = None;
        self.emit(UiInputEventKind::WindowFocus(false));
    }

    pub fn focus_gained(&mut self) {
        self.window_focused = Some(true);
        self.emit(UiInputEventKind::WindowFocus(true));
    }

    pub fn preedit_text(&mut self, text: &str, cursor: Option<(usize, usize)>) {
        self.ime_preedit = Some(UiImePreedit {
            text: text.to_owned(),
            cursor,
        });
        self.emit(UiInputEventKind::Ime(self.ime_preedit.clone().unwrap()));
    }

    pub fn commit_text(&mut self, text: &str) {
        self.preedit_text("", None);
        self.push_text(text);
    }

    #[cfg(test)]
    pub fn next_frame(&mut self, cursor: Option<Vec2>) -> UiInputFrame {
        self.next_frame_with_delta(cursor, 0.0)
    }

    pub fn next_frame_with_delta(
        &mut self,
        cursor: Option<Vec2>,
        delta_seconds: f32,
    ) -> UiInputFrame {
        let frame = UiInputFrame {
            events: std::mem::take(&mut self.events),
            diagnostic_batch: None,
            pointer_position: cursor.or(self.pointer_position),
            delta_seconds: if delta_seconds.is_finite() && delta_seconds >= 0.0 {
                delta_seconds
            } else {
                0.0
            },
            pointer_left: self.pointer_left,
            pointer_pressed: self.pointer_pressed,
            pointer_released: self.pointer_released,
            pointer_down: self.pointer_down,
            secondary_pointer_pressed: self.secondary_pointer_pressed,
            secondary_pointer_released: self.secondary_pointer_released,
            secondary_pointer_down: self.secondary_pointer_down,
            scroll_delta: self.scroll_delta,
            activate: self.activate,
            cancel: self.cancel,
            focus_navigation: std::mem::take(&mut self.focus_navigation),
            submit_text: self.submit_text,
            inserted_text: std::mem::take(&mut self.inserted_text),
            backspace: self.backspace,
            delete: self.delete,
            move_left: self.move_left,
            move_right: self.move_right,
            move_up: self.move_up,
            move_down: self.move_down,
            move_to_start: self.move_to_start,
            move_to_end: self.move_to_end,
            select_all: self.select_all,
            copy: self.copy,
            cut: self.cut,
            paste: self.paste,
            undo: self.undo,
            redo: self.redo,
            rename: self.rename,
            duplicate: self.duplicate,
            paste_text: None,
            modifiers: UiModifiers {
                shift: self.modifiers.shift_key(),
                control: self.modifiers.control_key(),
                alt: self.modifiers.alt_key(),
                command: self.modifiers.super_key(),
            },
            window_focused: self.window_focused.take(),
            ime_preedit: self.ime_preedit.take(),
        };
        self.pointer_left = false;
        self.pointer_pressed = false;
        self.pointer_released = false;
        self.secondary_pointer_pressed = false;
        self.secondary_pointer_released = false;
        self.scroll_delta = Vec2::ZERO;
        self.activate = false;
        self.cancel = false;
        self.submit_text = false;
        self.backspace = 0;
        self.delete = 0;
        self.move_left = 0;
        self.move_right = 0;
        self.move_up = 0;
        self.move_down = 0;
        self.move_to_start = false;
        self.move_to_end = false;
        self.select_all = false;
        self.copy = false;
        self.cut = false;
        self.paste = false;
        self.undo = false;
        self.redo = false;
        self.rename = false;
        self.duplicate = false;
        frame
    }

    fn push_text(&mut self, text: &str) {
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if !filtered.is_empty() {
            self.inserted_text.push_str(&filtered);
            self.emit(UiInputEventKind::Text(filtered));
        }
    }
}

fn keyboard_command(key: &Key, modifiers: ModifiersState) -> Option<UiInputCommand> {
    if !modifiers.super_key() && !modifiers.control_key() {
        return None;
    }
    let Key::Character(character) = key else {
        return None;
    };
    Some(match character.as_bytes() {
        [b'z' | b'Z'] if modifiers.shift_key() => UiInputCommand::Redo,
        [b'z' | b'Z'] => UiInputCommand::Undo,
        [b'y' | b'Y'] => UiInputCommand::Redo,
        [b'd' | b'D'] => UiInputCommand::Duplicate,
        [b'a' | b'A'] => UiInputCommand::SelectAll,
        [b'c' | b'C'] => UiInputCommand::Copy,
        [b'x' | b'X'] => UiInputCommand::Cut,
        [b'v' | b'V'] => UiInputCommand::Paste,
        _ => return None,
    })
}

fn ui_key(key: &Key) -> Option<UiInputKey> {
    Some(match key {
        Key::Named(NamedKey::Enter) => UiInputKey::Enter,
        Key::Named(NamedKey::Space) => UiInputKey::Space,
        Key::Named(NamedKey::Escape) => UiInputKey::Escape,
        Key::Named(NamedKey::Tab) => UiInputKey::Tab,
        Key::Named(NamedKey::Backspace) => UiInputKey::Backspace,
        Key::Named(NamedKey::Delete) => UiInputKey::Delete,
        Key::Named(NamedKey::F2) => UiInputKey::F2,
        Key::Named(NamedKey::ArrowLeft) => UiInputKey::ArrowLeft,
        Key::Named(NamedKey::ArrowRight) => UiInputKey::ArrowRight,
        Key::Named(NamedKey::ArrowUp) => UiInputKey::ArrowUp,
        Key::Named(NamedKey::ArrowDown) => UiInputKey::ArrowDown,
        Key::Named(NamedKey::Home) => UiInputKey::Home,
        Key::Named(NamedKey::End) => UiInputKey::End,
        Key::Named(NamedKey::PageUp) => UiInputKey::PageUp,
        Key::Named(NamedKey::PageDown) => UiInputKey::PageDown,
        Key::Character(value) => UiInputKey::Character(value.to_string()),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_and_injected_paging_keys_share_normalized_identity_and_order() {
        assert_eq!(
            ui_key(&Key::Named(NamedKey::PageUp)),
            Some(UiInputKey::PageUp)
        );
        assert_eq!(
            ui_key(&Key::Named(NamedKey::PageDown)),
            Some(UiInputKey::PageDown)
        );
        let mut collector = UiInputCollector::default();
        collector.named_key_pressed(NamedKey::PageUp);
        collector.key_input(UiInputKey::PageDown, true, true);
        collector.key_input(UiInputKey::PageDown, false, false);
        let frame = collector.next_frame(None);
        assert_eq!(
            frame
                .events()
                .iter()
                .map(|event| event.kind.clone())
                .collect::<Vec<_>>(),
            vec![
                UiInputEventKind::Key {
                    key: UiInputKey::PageUp,
                    pressed: true,
                    repeat: false
                },
                UiInputEventKind::Key {
                    key: UiInputKey::PageDown,
                    pressed: true,
                    repeat: true
                },
                UiInputEventKind::Key {
                    key: UiInputKey::PageDown,
                    pressed: false,
                    repeat: false
                },
            ]
        );
    }

    #[test]
    fn events_keep_arrival_order_and_event_time_context() {
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(Vec2::new(10.0, 20.0));
        collector.primary_pressed();
        collector.push_text("a");
        collector.named_key_pressed(NamedKey::Backspace);
        collector.modifiers_changed(ModifiersState::SHIFT);
        collector.pointer_moved(Vec2::new(30.0, 40.0));
        collector.primary_released();
        let frame = collector.next_frame(None);
        assert!(matches!(&frame.events()[2].kind, UiInputEventKind::Text(text) if text == "a"));
        assert!(matches!(
            frame.events()[3].kind,
            UiInputEventKind::Key {
                key: UiInputKey::Backspace,
                pressed: true,
                ..
            }
        ));
        assert_eq!(
            frame.events()[1].pointer_position,
            Some(Vec2::new(10.0, 20.0))
        );
        assert!(!frame.events()[1].modifiers.shift);
        assert_eq!(
            frame.events()[6].pointer_position,
            Some(Vec2::new(30.0, 40.0))
        );
        assert!(frame.events()[6].modifiers.shift);
        assert!(collector.next_frame(None).events().is_empty());
    }

    #[test]
    fn native_clipboard_coalesces_only_the_adjacent_keyboard_command() {
        let mut collector = UiInputCollector::default();
        collector.command(UiInputCommand::Paste);
        collector.clipboard_command(UiInputCommand::Paste, Some("first".into()));
        collector.insert_text("middle");
        collector.clipboard_command(UiInputCommand::Paste, Some("second".into()));
        let frame = collector.next_frame(None);
        assert_eq!(frame.events().len(), 3);
        assert!(
            matches!(&frame.events()[0].kind, UiInputEventKind::Command { text: Some(text), .. } if text == "first")
        );
        assert!(
            matches!(&frame.events()[1].kind, UiInputEventKind::Text(text) if text == "middle")
        );
        assert!(
            matches!(&frame.events()[2].kind, UiInputEventKind::Command { text: Some(text), .. } if text == "second")
        );
        collector.command(UiInputCommand::Cut);
        collector.clipboard_command(UiInputCommand::Cut, None);
        assert_eq!(collector.next_frame(None).events().len(), 1);
    }

    #[test]
    fn keyboard_command_carries_the_binding_and_coalesces_clipboard_data() {
        let mut collector = UiInputCollector::default();
        collector.modifiers_changed(ModifiersState::CONTROL);
        collector.key_pressed(
            &Key::Character("v".into()),
            Some("v"),
            false,
            Some(UiKeyBinding::injected(
                UiInputKey::Character("v".into()),
                true,
                false,
            )),
        );
        collector.clipboard_command(UiInputCommand::Paste, Some("pasted".into()));
        let frame = collector.next_frame(None);
        assert_eq!(frame.events().len(), 2);
        let event = &frame.events()[1];
        assert!(matches!(
            &event.kind,
            UiInputEventKind::Command { command: UiInputCommand::Paste, text: Some(text) }
            if text == "pasted"
        ));
        assert_eq!(
            event.key_binding.as_ref().unwrap().key,
            UiInputKey::Character("v".into())
        );
        assert!(event.modifiers.control);
        assert!(!event.modifiers.command);
        assert!(frame.inserted_text().is_empty());
    }

    #[test]
    fn paste_payload_stays_at_its_command_position() {
        let mut collector = UiInputCollector::default();
        collector.push_text("before");
        collector.command(UiInputCommand::Paste);
        collector.push_text("after");
        let mut frame = collector.next_frame(None);
        frame.supply_paste_text("clipboard");
        assert!(
            matches!(&frame.events()[1].kind, UiInputEventKind::Command { command: UiInputCommand::Paste, text: Some(text) } if text == "clipboard")
        );
        assert_eq!(frame.events().len(), 3);
    }

    #[test]
    fn ime_commit_clears_composition_then_delivers_text_once() {
        let mut collector = UiInputCollector::default();
        collector.preedit_text("拼音", Some((0, 6)));
        collector.commit_text("字");
        let frame = collector.next_frame(None);
        assert!(
            matches!(&frame.events()[0].kind, UiInputEventKind::Ime(value) if value.text == "拼音")
        );
        assert!(
            matches!(&frame.events()[1].kind, UiInputEventKind::Ime(value) if value.text.is_empty())
        );
        assert!(matches!(&frame.events()[2].kind, UiInputEventKind::Text(text) if text == "字"));
        assert_eq!(frame.events().len(), 3);
    }

    #[test]
    fn transient_ui_events_are_emitted_once() {
        let mut collector = UiInputCollector::default();
        collector.pointer_moved(Vec2::new(10.0, 20.0));
        collector.primary_pressed();
        collector.scroll(Vec2::new(0.0, 38.0));
        collector.commit_text("你\n好");

        let frame = collector.next_frame(None);
        assert!(frame.pointer_pressed());
        assert!(frame.pointer_down());
        assert_eq!(frame.scroll_delta(), Vec2::new(0.0, 38.0));
        assert_eq!(frame.inserted_text(), "你好");

        let next = collector.next_frame(None);
        assert!(!next.pointer_pressed());
        assert!(next.pointer_down());
        assert_eq!(next.scroll_delta(), Vec2::ZERO);
        assert!(next.inserted_text().is_empty());
    }

    #[test]
    fn frame_delta_is_normalized_and_emitted_once() {
        let mut collector = UiInputCollector::default();
        assert_eq!(
            collector.next_frame_with_delta(None, 0.016).delta_seconds(),
            0.016
        );
        assert_eq!(collector.next_frame(None).delta_seconds(), 0.0);
        assert_eq!(
            collector
                .next_frame_with_delta(None, f32::NAN)
                .delta_seconds(),
            0.0
        );
    }

    #[test]
    fn focus_loss_releases_a_held_pointer() {
        let mut collector = UiInputCollector::default();
        collector.primary_pressed();
        collector.secondary_pressed();
        let _ = collector.next_frame(None);
        collector.focus_lost();

        let frame = collector.next_frame(None);
        assert!(frame.pointer_left());
        assert!(frame.pointer_released());
        assert!(!frame.pointer_down());
        assert!(frame.secondary_pointer_released());
        assert!(!frame.secondary_pointer_down());
    }

    #[test]
    fn vertical_arrows_are_normalized_and_transient() {
        let mut collector = UiInputCollector::default();
        collector.named_key_pressed(NamedKey::ArrowUp);
        collector.named_key_pressed(NamedKey::ArrowDown);
        let frame = collector.next_frame(None);
        assert_eq!(frame.move_up_count(), 1);
        assert_eq!(frame.move_down_count(), 1);
        let next = collector.next_frame(None);
        assert_eq!(next.move_up_count(), 0);
        assert_eq!(next.move_down_count(), 0);
    }

    #[test]
    fn tab_navigation_is_normalized_and_transient() {
        let mut collector = UiInputCollector::default();
        collector.named_key_pressed(NamedKey::Tab);
        assert_eq!(
            collector.next_frame(None).focus_navigation(),
            [UiFocusNavigation::Next]
        );
        assert!(collector.next_frame(None).focus_navigation().is_empty());

        collector.modifiers_changed(ModifiersState::SHIFT);
        collector.named_key_pressed(NamedKey::Tab);
        assert_eq!(
            collector.next_frame(None).focus_navigation(),
            [UiFocusNavigation::Previous]
        );
    }

    #[test]
    fn escape_is_normalized_as_a_transient_cancel_request() {
        let mut collector = UiInputCollector::default();
        collector.named_key_pressed(NamedKey::Escape);
        assert!(collector.next_frame(None).cancel_requested());
        assert!(!collector.next_frame(None).cancel_requested());
    }

    #[test]
    fn copy_request_is_emitted_once() {
        let mut collector = UiInputCollector {
            copy: true,
            ..UiInputCollector::default()
        };

        assert!(collector.next_frame(None).copy_requested());
        assert!(!collector.next_frame(None).copy_requested());
    }

    #[test]
    fn ime_preedit_and_window_focus_are_transient_without_committing_text() {
        let mut collector = UiInputCollector::default();
        collector.focus_gained();
        collector.preedit_text("拼音", Some((0, 6)));

        let frame = collector.next_frame(None);
        assert_eq!(frame.window_focused(), Some(true));
        assert_eq!(frame.ime_preedit().unwrap().text, "拼音");
        assert_eq!(frame.ime_preedit().unwrap().cursor, Some((0, 6)));
        assert!(frame.inserted_text().is_empty());

        let next = collector.next_frame(None);
        assert_eq!(next.window_focused(), None);
        assert!(next.ime_preedit().is_none());
    }

    #[test]
    fn cut_and_paste_requests_are_emitted_once_and_paste_data_is_supplied_later() {
        let mut collector = UiInputCollector {
            cut: true,
            paste: true,
            ..UiInputCollector::default()
        };
        let mut frame = collector.next_frame(None);
        assert!(frame.cut_requested());
        assert!(frame.paste_requested());
        frame.supply_paste_text("clipboard");
        assert_eq!(frame.paste_text(), Some("clipboard"));
        assert!(!collector.next_frame(None).cut_requested());
        assert!(!collector.next_frame(None).paste_requested());
    }

    #[test]
    fn undo_and_redo_requests_are_emitted_once() {
        let mut collector = UiInputCollector {
            undo: true,
            redo: true,
            rename: true,
            duplicate: true,
            ..UiInputCollector::default()
        };
        let frame = collector.next_frame(None);
        assert!(frame.undo_requested());
        assert!(frame.redo_requested());
        assert!(frame.rename_requested());
        assert!(frame.duplicate_requested());
        let next = collector.next_frame(None);
        assert!(!next.undo_requested());
        assert!(!next.redo_requested());
        assert!(!next.rename_requested());
        assert!(!next.duplicate_requested());
    }
}

#[cfg(test)]
mod display_retirement_tests {
    use super::*;
    #[test]
    fn retirement_discards_pointer_text_ime_and_commands_but_keeps_real_focus_order() {
        let mut collector = UiInputCollector::default();
        collector.focus_gained();
        collector.primary_pressed();
        collector.push_text("must not replay");
        collector.command(UiInputCommand::Paste);
        collector.preedit_text("draft", None);
        collector.focus_lost();
        collector.retire_content_input();
        let frame = collector.next_frame(None);
        assert_eq!(frame.events().len(), 2);
        assert!(matches!(
            frame.events()[0].kind,
            UiInputEventKind::WindowFocus(true)
        ));
        assert!(matches!(
            frame.events()[1].kind,
            UiInputEventKind::WindowFocus(false)
        ));
        assert!(!frame.pointer_down());
        assert!(!frame.pointer_pressed());
        assert!(!frame.pointer_released());
        assert!(frame.inserted_text().is_empty());
        assert!(frame.ime_preedit().is_none());
    }

    #[test]
    fn pointer_meta_and_side_buttons_preserve_identity_and_clamp_pressure() {
        let mut collector = UiInputCollector::default();
        collector.set_pointer_meta(UiPointerMeta {
            pointer_id: UiPointerId(42),
            source: UiPointerSource::Pen,
            is_primary: true,
            pressure: 1.8,
            tilt: Some(Vec2::new(12.0, -4.0)),
            contact_size: Some(Vec2::new(2.0, 2.0)),
        });
        collector.pointer_button(UiPointerButton::Back, true, false);
        collector.set_pointer_meta(UiPointerMeta {
            pointer_id: UiPointerId(43),
            source: UiPointerSource::Touch,
            is_primary: false,
            pressure: f32::NAN,
            tilt: None,
            contact_size: None,
        });
        collector.pointer_button(UiPointerButton::Forward, false, false);
        let frame = collector.next_frame(None);
        assert_eq!(frame.events().len(), 2);
        let first = &frame.events()[0];
        assert!(matches!(
            first.kind,
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Back,
                pressed: true
            }
        ));
        assert_eq!(first.pointer_meta.pointer_id, UiPointerId(42));
        assert_eq!(first.pointer_meta.source, UiPointerSource::Pen);
        assert_eq!(first.pointer_meta.pressure, 1.0);
        let second = &frame.events()[1];
        assert!(matches!(
            second.kind,
            UiInputEventKind::PointerButton {
                button: UiPointerButton::Forward,
                pressed: false
            }
        ));
        assert_eq!(second.pointer_meta.pointer_id, UiPointerId(43));
        assert_eq!(second.pointer_meta.source, UiPointerSource::Touch);
        assert!(!second.pointer_meta.is_primary);
        assert_eq!(second.pointer_meta.pressure, 0.5);
    }
}
