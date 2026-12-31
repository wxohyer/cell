//! 平板触屏输入统一适配层（Tablet Touch Input）：将三星（Android/One UI）、苹果（iPadOS）、
//! 华为（HarmonyOS）及其他常见平板的原始触摸事件归为一类，统一映射为 EUI 语义事件。
//!
//! - 单指点击/拖拽：主指针（左键），按下后保持静止超过阈值自动转为右键（弹出上下文菜单）。
//! - 双指捏合/展开：`InputEvent::TouchpadPinch` -> `UiEventKind::Zoom`（以双指中点为锚点缩放）。
//! - 双指同向拖拽：`UiInputEventKind::TouchpadScroll`（3D 视口旋转 / 2D 画布平移 / 列表滚动）。
//! - 三指拖拽：带临时 Shift 修饰键的 `UiInputEventKind::TouchpadScroll`（3D 视口平移，无需外接键盘）。
//! - 兼容鼠标事件抑制：触屏抬起后在短冷却窗口内屏蔽浏览器补发的合成鼠标事件，防止误触双击。

use math::Vec2;
use winit::event::{DeviceId, Touch, TouchPhase};
use winit::keyboard::ModifiersState;

use crate::ui::{UiGesture, UiGesturePhase, UiInputCollector};

/// 平板触屏统一手势配置（适用于三星 Galaxy Tab、苹果 iPad、华为 MatePad 等主流平板）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabletTouchProfile {
    /// 单指长按触发右键菜单的静止时长阈值（秒）。
    pub long_press_delay_secs: f32,
    /// 单指长按判定期间允许的手指抖动半径（逻辑像素）。
    pub long_press_slop_px: f32,
    /// 双指捏合计算缩放比时的最小指距（逻辑像素），避免指距过近产生数值跳变。
    pub min_pinch_distance_px: f32,
    /// 触摸结束后屏蔽浏览器补发兼容鼠标事件的冷却时长（秒）。
    pub synthetic_mouse_cooldown_secs: f32,
}

impl TabletTouchProfile {
    pub const fn standard() -> Self {
        Self {
            long_press_delay_secs: 0.45,
            long_press_slop_px: 10.0,
            min_pinch_distance_px: 8.0,
            synthetic_mouse_cooldown_secs: 0.5,
        }
    }
}

impl Default for TabletTouchProfile {
    fn default() -> Self {
        Self::standard()
    }
}

type TouchId = (DeviceId, u64);

/// 触摸事件处理后的附加输出，供 `InputManager` 同步通知动作绑定层。
#[derive(Default)]
pub(super) struct TouchEventOutcome {
    pub consumed: bool,
    pub pinch_delta: Option<f32>,
}

pub(super) struct TouchGestureTracker {
    profile: TabletTouchProfile,
    active_touches: Vec<(TouchId, Vec2)>,
    primary_touch: Option<TouchId>,
    primary_origin: Vec2,
    primary_position: Vec2,
    primary_elapsed_secs: f32,
    primary_moved_beyond_slop: bool,
    long_press_triggered: bool,
    multi_touch_cooldown: bool,
    pinch_active: bool,
    prev_centroid: Option<Vec2>,
    prev_distance: Option<f32>,
    synthetic_mouse_cooldown_remaining: f32,
}

impl Default for TouchGestureTracker {
    fn default() -> Self {
        Self {
            profile: TabletTouchProfile::standard(),
            active_touches: Vec::new(),
            primary_touch: None,
            primary_origin: Vec2::ZERO,
            primary_position: Vec2::ZERO,
            primary_elapsed_secs: 0.0,
            primary_moved_beyond_slop: false,
            long_press_triggered: false,
            multi_touch_cooldown: false,
            pinch_active: false,
            prev_centroid: None,
            prev_distance: None,
            synthetic_mouse_cooldown_remaining: 0.0,
        }
    }
}

impl TouchGestureTracker {
    pub(super) fn profile(&self) -> TabletTouchProfile {
        self.profile
    }

    pub(super) fn set_profile(&mut self, profile: TabletTouchProfile) {
        self.profile = profile;
    }

    /// 当前是否仍有任意手指接触屏幕。
    pub(super) fn has_active_touch(&self) -> bool {
        !self.active_touches.is_empty()
    }

    /// 当前是否应屏蔽浏览器/系统为触屏补发的兼容鼠标事件。
    pub(super) fn should_suppress_compat_mouse(&self) -> bool {
        self.has_active_touch() || self.synthetic_mouse_cooldown_remaining > 0.0
    }

    /// 当前是否正在等待单指长按计时到达阈值（用于通知宿主事件循环保持唤醒）。
    pub(super) fn has_pending_long_press(&self) -> bool {
        self.primary_touch.is_some()
            && self.active_touches.len() == 1
            && !self.primary_moved_beyond_slop
            && !self.long_press_triggered
            && !self.multi_touch_cooldown
    }

    /// 彻底清空所有触摸状态（窗口失焦、缩放倍率变更或内容输入退役时调用）。
    pub(super) fn reset(&mut self) -> bool {
        let had_active = self.has_active_touch() || self.primary_touch.is_some();
        self.active_touches.clear();
        self.primary_touch = None;
        self.primary_origin = Vec2::ZERO;
        self.primary_position = Vec2::ZERO;
        self.primary_elapsed_secs = 0.0;
        self.primary_moved_beyond_slop = false;
        self.long_press_triggered = false;
        self.multi_touch_cooldown = false;
        self.pinch_active = false;
        self.prev_centroid = None;
        self.prev_distance = None;
        self.synthetic_mouse_cooldown_remaining = 0.0;
        had_active
    }

    /// 在每帧推进时更新长按计时器与兼容鼠标冷却窗口。
    pub(super) fn advance_frame(
        &mut self,
        delta_seconds: f32,
        cursor_position: &mut Option<Vec2>,
        ui: &mut UiInputCollector,
    ) {
        if !delta_seconds.is_finite() || delta_seconds <= 0.0 {
            return;
        }
        if !self.has_active_touch() && self.synthetic_mouse_cooldown_remaining > 0.0 {
            self.synthetic_mouse_cooldown_remaining =
                (self.synthetic_mouse_cooldown_remaining - delta_seconds).max(0.0);
        }
        if !self.has_pending_long_press() {
            return;
        }
        self.primary_elapsed_secs += delta_seconds;
        if self.primary_elapsed_secs >= self.profile.long_press_delay_secs {
            self.long_press_triggered = true;
            self.primary_touch = None;
            ui.cancel_primary_touch();
            *cursor_position = Some(self.primary_position);
            ui.pointer_moved(self.primary_position);
            ui.secondary_pressed();
            ui.secondary_released();
        }
    }

    pub(super) fn handle_touch(
        &mut self,
        touch: &Touch,
        scale_factor: f32,
        has_pressed_mouse_buttons: bool,
        current_modifiers: ModifiersState,
        cursor_position: &mut Option<Vec2>,
        ui: &mut UiInputCollector,
    ) -> TouchEventOutcome {
        let id = (touch.device_id, touch.id);
        let point = Vec2::new(
            touch.location.x as f32 / scale_factor,
            touch.location.y as f32 / scale_factor,
        );
        let valid = point.x.is_finite() && point.y.is_finite();

        match touch.phase {
            TouchPhase::Started => {
                if !valid || (self.active_touches.is_empty() && has_pressed_mouse_buttons) {
                    return TouchEventOutcome::default();
                }
                self.synthetic_mouse_cooldown_remaining = self.profile.synthetic_mouse_cooldown_secs;
                self.upsert_touch(id, point);

                if self.active_touches.len() == 1 {
                    self.multi_touch_cooldown = false;
                    self.primary_touch = Some(id);
                    self.primary_origin = point;
                    self.primary_position = point;
                    self.primary_elapsed_secs = 0.0;
                    self.primary_moved_beyond_slop = false;
                    self.long_press_triggered = false;
                    *cursor_position = Some(point);
                    let pressure = match touch.force {
                        Some(winit::event::Force::Normalized(p)) => p as f32,
                        Some(winit::event::Force::Calibrated { force, max_possible_force, .. })
                            if max_possible_force > 0.0 =>
                        {
                            (force / max_possible_force) as f32
                        }
                        _ => 0.5,
                    };
                    ui.set_pointer_meta(crate::UiPointerMeta {
                        pointer_id: crate::UiPointerId(touch.id),
                        source: crate::UiPointerSource::Touch,
                        is_primary: true,
                        pressure,
                        tilt: None,
                        contact_size: None,
                    });
                    ui.pointer_moved(point);
                    ui.primary_pressed();
                } else {
                    // 进入多指手势：立即取消单指按压状态，避免误触点击或拖拽。
                    if self.primary_touch.take().is_some() {
                        ui.cancel_primary_touch();
                    }
                    self.multi_touch_cooldown = true;
                    self.long_press_triggered = false;
                    let center = self.centroid();
                    *cursor_position = Some(center);
                    ui.pointer_moved(center);
                    self.prev_centroid = Some(center);
                    self.prev_distance = self.two_finger_distance();
                    if self.active_touches.len() == 2 && !self.pinch_active {
                        self.pinch_active = true;
                        ui.gesture(UiGesture::Pinch, UiGesturePhase::Started);
                    }
                }
                TouchEventOutcome {
                    consumed: true,
                    pinch_delta: None,
                }
            }
            TouchPhase::Moved => {
                if !valid || !self.update_touch(id, point) {
                    return TouchEventOutcome::default();
                }
                if self.active_touches.len() == 1 {
                    if self.primary_touch == Some(id) {
                        self.primary_position = point;
                        if (point - self.primary_origin).length() > self.profile.long_press_slop_px
                        {
                            self.primary_moved_beyond_slop = true;
                        }
                        *cursor_position = Some(point);
                        ui.pointer_moved(point);
                    }
                    return TouchEventOutcome {
                        consumed: true,
                        pinch_delta: None,
                    };
                }

                let center = self.centroid();
                *cursor_position = Some(center);
                ui.pointer_moved(center);

                let mut pinch_delta = None;
                if self.active_touches.len() == 2 {
                    if let Some(prev_center) = self.prev_centroid {
                        let move_delta = center - prev_center;
                        if move_delta.length_squared() > 1.0e-4 {
                            // EUI TouchpadScroll 约定与触摸板一致，对屏幕位移取反使画面跟随手指。
                            ui.touchpad_scroll(-move_delta);
                        }
                    }
                    let distance = self.two_finger_distance();
                    if let (Some(prev_dist), Some(curr_dist)) = (self.prev_distance, distance)
                        && prev_dist >= self.profile.min_pinch_distance_px
                        && curr_dist >= self.profile.min_pinch_distance_px
                    {
                        let delta = (curr_dist / prev_dist).ln();
                        if delta.is_finite() && delta.abs() > 1.0e-4 {
                            // 仅通过返回值交给 InputManager::handle_input_event(TouchpadPinch) 统一派发到 UI 与 Action，避免双倍缩放。
                            pinch_delta = Some(delta);
                        }
                    }
                    self.prev_centroid = Some(center);
                    self.prev_distance = distance;
                } else {
                    // 三指及以上拖拽：附加临时 Shift 修饰键触发 3D 视口平移。
                    if let Some(prev_center) = self.prev_centroid {
                        let move_delta = center - prev_center;
                        if move_delta.length_squared() > 1.0e-4 {
                            let with_shift = current_modifiers | ModifiersState::SHIFT;
                            let changed_shift = with_shift != current_modifiers;
                            if changed_shift {
                                ui.modifiers_changed(with_shift);
                            }
                            ui.touchpad_scroll(-move_delta);
                            if changed_shift {
                                ui.modifiers_changed(current_modifiers);
                            }
                        }
                    }
                    self.prev_centroid = Some(center);
                    self.prev_distance = None;
                }

                TouchEventOutcome {
                    consumed: true,
                    pinch_delta,
                }
            }
            TouchPhase::Ended | TouchPhase::Cancelled => {
                if !self.remove_touch(id) {
                    return TouchEventOutcome::default();
                }

                if self.primary_touch == Some(id) {
                    if touch.phase == TouchPhase::Ended && valid {
                        if *cursor_position != Some(point) {
                            ui.pointer_moved(point);
                        }
                        ui.primary_released();
                        ui.pointer_left();
                    } else {
                        ui.cancel_primary_touch();
                    }
                    self.primary_touch = None;
                    *cursor_position = None;
                } else if self.active_touches.len() < 2 && self.pinch_active {
                    self.pinch_active = false;
                    let phase = if touch.phase == TouchPhase::Cancelled {
                        UiGesturePhase::Cancelled
                    } else {
                        UiGesturePhase::Ended
                    };
                    ui.gesture(UiGesture::Pinch, phase);
                }

                if self.active_touches.len() >= 2 {
                    self.prev_centroid = Some(self.centroid());
                    self.prev_distance = self.two_finger_distance();
                } else {
                    self.prev_centroid = None;
                    self.prev_distance = None;
                }

                if self.active_touches.is_empty() {
                    if self.multi_touch_cooldown || self.long_press_triggered {
                        ui.pointer_left();
                        *cursor_position = None;
                    }
                    self.multi_touch_cooldown = false;
                    self.long_press_triggered = false;
                    self.primary_elapsed_secs = 0.0;
                    self.primary_moved_beyond_slop = false;
                    self.synthetic_mouse_cooldown_remaining =
                        self.profile.synthetic_mouse_cooldown_secs;
                }

                TouchEventOutcome {
                    consumed: true,
                    pinch_delta: None,
                }
            }
        }
    }

    fn upsert_touch(&mut self, id: TouchId, point: Vec2) {
        if let Some((_, existing)) = self.active_touches.iter_mut().find(|(tid, _)| *tid == id) {
            *existing = point;
        } else {
            self.active_touches.push((id, point));
        }
    }

    fn update_touch(&mut self, id: TouchId, point: Vec2) -> bool {
        if let Some((_, existing)) = self.active_touches.iter_mut().find(|(tid, _)| *tid == id) {
            *existing = point;
            true
        } else {
            false
        }
    }

    fn remove_touch(&mut self, id: TouchId) -> bool {
        if let Some(index) = self.active_touches.iter().position(|(tid, _)| *tid == id) {
            self.active_touches.remove(index);
            true
        } else {
            false
        }
    }

    fn centroid(&self) -> Vec2 {
        if self.active_touches.is_empty() {
            return Vec2::ZERO;
        }
        let sum = self
            .active_touches
            .iter()
            .fold(Vec2::ZERO, |acc, (_, p)| acc + *p);
        sum / self.active_touches.len() as f32
    }

    fn two_finger_distance(&self) -> Option<f32> {
        if self.active_touches.len() == 2 {
            Some((self.active_touches[0].1 - self.active_touches[1].1).length())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InputManager, UiInputEventKind as E, UiPointerButton};
    use winit::dpi::PhysicalPosition;
    use winit::event::{ElementState, MouseButton, WindowEvent};

    fn touch_event(id: u64, phase: TouchPhase, x: f64, y: f64) -> WindowEvent {
        WindowEvent::Touch(Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: PhysicalPosition::new(x, y),
            force: None,
            id,
        })
    }

    #[test]
    fn single_finger_long_press_emits_secondary_click_and_suppresses_primary_release() {
        let mut m = InputManager::new();
        m.next_frame();

        assert!(m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 120.)));
        assert!(m.has_pending_touch_long_press());
        let frame = m.next_frame_with_delta(0.2);
        assert!(!frame.ui().secondary_pointer_pressed());

        // 抖动在容差范围内，继续计时直至触发长按。
        assert!(m.handle_window_event(&touch_event(1, TouchPhase::Moved, 104., 123.)));
        assert!(m.has_pending_touch_long_press());
        let frame = m.next_frame_with_delta(0.3);
        assert!(!m.has_pending_touch_long_press());
        assert!(frame.ui().secondary_pointer_pressed());
        assert!(frame.ui().secondary_pointer_released());
        assert!(frame.ui().events().iter().any(|e| matches!(
            e.kind,
            E::PointerButton {
                button: UiPointerButton::Secondary,
                pressed: true
            }
        )));

        // 抬起手指不应再补发主指针释放点击。
        assert!(m.handle_window_event(&touch_event(1, TouchPhase::Ended, 104., 123.)));
        let frame = m.next_frame();
        assert!(!frame.ui().pointer_released());
    }

    #[test]
    fn single_finger_drag_beyond_slop_cancels_long_press() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 100.));
        m.handle_window_event(&touch_event(1, TouchPhase::Moved, 130., 100.));
        assert!(!m.has_pending_touch_long_press());

        let frame = m.next_frame_with_delta(0.6);
        assert!(!frame.ui().secondary_pointer_pressed());
    }

    #[test]
    fn two_finger_pinch_emits_single_pinch_zoom_and_cancels_primary_touch() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Started, 200., 100.));
        assert!(!m.has_pending_touch_long_press());

        // 双指向外展开：距离从 100 增至 150，pinch delta 应精确等于 ln(1.5)。
        m.handle_window_event(&touch_event(1, TouchPhase::Moved, 75., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Moved, 225., 100.));

        let frame = m.next_frame();
        let pinch_sum: f32 = frame
            .ui()
            .events()
            .iter()
            .filter_map(|e| match e.kind {
                E::Pinch(delta) => Some(delta),
                _ => None,
            })
            .sum();
        assert!(
            (pinch_sum - 1.5_f32.ln()).abs() < 1e-3,
            "expected pinch sum ~ln(1.5), got {pinch_sum}"
        );
    }

    #[test]
    fn two_finger_parallel_drag_emits_touchpad_scroll() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Started, 200., 100.));
        m.next_frame();

        // 双指整体向右下方拖动 (+20, +10)。
        m.handle_window_event(&touch_event(1, TouchPhase::Moved, 120., 110.));
        m.handle_window_event(&touch_event(2, TouchPhase::Moved, 220., 110.));
        let frame = m.next_frame();

        let scroll_sum = frame.ui().events().iter().fold(Vec2::ZERO, |acc, e| match e.kind {
            E::TouchpadScroll(delta) => acc + delta,
            _ => acc,
        });
        assert!(
            (scroll_sum - Vec2::new(-20., -10.)).length() < 1e-3,
            "expected touchpad scroll (-20, -10), got {scroll_sum:?}"
        );
    }

    #[test]
    fn three_finger_drag_emits_shift_modified_touchpad_scroll_for_viewport_pan() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Started, 150., 100.));
        m.handle_window_event(&touch_event(3, TouchPhase::Started, 200., 100.));
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Moved, 130., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Moved, 180., 100.));
        m.handle_window_event(&touch_event(3, TouchPhase::Moved, 230., 100.));
        let frame = m.next_frame();

        let scroll_events: Vec<_> = frame
            .ui()
            .events()
            .iter()
            .filter(|e| matches!(e.kind, E::TouchpadScroll(_)))
            .collect();
        assert!(!scroll_events.is_empty());
        assert!(scroll_events.iter().all(|e| e.modifiers.shift));
        // 结束后不应残留 Shift 修饰键状态。
        assert!(!frame.ui().modifiers().shift);
    }

    #[test]
    fn multi_touch_cooldown_prevents_stray_tap_when_lifting_one_finger() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 100., 100.));
        m.handle_window_event(&touch_event(2, TouchPhase::Started, 200., 100.));
        m.next_frame();

        // 抬起第二根手指后，剩下的第一根手指移动与抬起不应触发左键点击。
        m.handle_window_event(&touch_event(2, TouchPhase::Ended, 200., 100.));
        m.handle_window_event(&touch_event(1, TouchPhase::Moved, 110., 100.));
        m.handle_window_event(&touch_event(1, TouchPhase::Ended, 110., 100.));
        let frame = m.next_frame();
        assert!(!frame.ui().pointer_pressed());
        assert!(!frame.ui().pointer_released());

        // 全部手指离屏后，新的单指点击应恢复正常。
        m.handle_window_event(&touch_event(3, TouchPhase::Started, 50., 50.));
        m.handle_window_event(&touch_event(3, TouchPhase::Ended, 50., 50.));
        let frame = m.next_frame();
        assert!(frame.ui().pointer_pressed());
        assert!(frame.ui().pointer_released());
    }

    #[test]
    fn trailing_compat_mouse_events_are_suppressed_after_touch_and_resume_after_cooldown() {
        let mut m = InputManager::new();
        m.next_frame();

        m.handle_window_event(&touch_event(1, TouchPhase::Started, 80., 90.));
        m.handle_window_event(&touch_event(1, TouchPhase::Ended, 80., 90.));
        m.next_frame_with_delta(0.05);

        // 触屏结束后 50ms 内浏览器补发的兼容鼠标点击必须被屏蔽。
        m.handle_window_event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Left,
        });
        m.handle_window_event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Released,
            button: MouseButton::Left,
        });
        let frame = m.next_frame_with_delta(0.1);
        assert!(!frame.ui().pointer_pressed());
        assert!(!frame.ui().pointer_released());

        // 超过冷却期后，真实外接鼠标点击应正常工作。
        m.next_frame_with_delta(0.5);
        m.handle_window_event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: ElementState::Pressed,
            button: MouseButton::Left,
        });
        let frame = m.next_frame();
        assert!(frame.ui().pointer_pressed());
    }
}
