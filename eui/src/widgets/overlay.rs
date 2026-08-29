//! Global overlay stack metadata shared by painting, hit testing, and focus.

use math::{Rect, Vec2};

use super::WidgetId;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u32)]
pub enum OverlayLayer {
    Popup = 10,
    Window = 20,
    Transient = 30,
    Modal = 40,
    Message = 50,
    Drag = 60,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayKind {
    Dropdown,
    Select,
    AutoComplete,
    ColorPicker,
    TimePicker,
    DatePicker,
    Window,
    Popover,
    Popconfirm,
    ContextMenu,
    Modal,
    Drawer,
    Message,
    CustomPopup,
    CustomWindow,
    CustomTransient,
    CustomModal,
    CustomMessage,
    DragPreview,
}

impl OverlayKind {
    pub fn layer(self) -> OverlayLayer {
        match self {
            Self::Dropdown
            | Self::Select
            | Self::AutoComplete
            | Self::ColorPicker
            | Self::TimePicker
            | Self::DatePicker
            | Self::CustomPopup => OverlayLayer::Popup,
            Self::Window | Self::CustomWindow => OverlayLayer::Window,
            Self::Popover | Self::Popconfirm | Self::ContextMenu | Self::CustomTransient => {
                OverlayLayer::Transient
            }
            Self::Modal | Self::Drawer | Self::CustomModal => OverlayLayer::Modal,
            Self::Message | Self::CustomMessage => OverlayLayer::Message,
            Self::DragPreview => OverlayLayer::Drag,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayPointerPolicy {
    PassThrough,
    BlockWithin,
    BlockAll,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OverlayDismissPolicy {
    pub outside_pointer: bool,
    pub escape: bool,
    pub modal_background: bool,
    pub timeout: bool,
}

impl OverlayDismissPolicy {
    pub const MANUAL: Self = Self {
        outside_pointer: false,
        escape: false,
        modal_background: false,
        timeout: false,
    };

    pub const POPUP: Self = Self {
        outside_pointer: true,
        escape: true,
        modal_background: false,
        timeout: false,
    };

    pub const MODAL: Self = Self {
        outside_pointer: false,
        escape: true,
        modal_background: true,
        timeout: false,
    };

    pub const TIMEOUT: Self = Self {
        outside_pointer: false,
        escape: false,
        modal_background: false,
        timeout: true,
    };

    pub fn dismisses(self, reason: OverlayDismissReason) -> bool {
        match reason {
            OverlayDismissReason::OutsidePointer => self.outside_pointer,
            OverlayDismissReason::Escape => self.escape,
            OverlayDismissReason::ModalBackground => self.modal_background,
            OverlayDismissReason::Timeout => self.timeout,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OverlayDismissReason {
    OutsidePointer,
    Escape,
    ModalBackground,
    Timeout,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayEntry {
    pub owner: WidgetId,
    pub kind: OverlayKind,
    pub bounds: Rect,
    pub pointer_policy: OverlayPointerPolicy,
    pub dismiss_policy: OverlayDismissPolicy,
    pub focus_scope: bool,
    pub portal: bool,
    pub creates_stacking_context: bool,
    /// Lexicographic stacking-context path, ordered back-to-front.
    pub stacking_path: Vec<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayDescriptor {
    pub kind: OverlayKind,
    pub bounds: Rect,
    pub pointer_policy: OverlayPointerPolicy,
    pub dismiss_policy: OverlayDismissPolicy,
    pub focus_scope: bool,
    pub portal: bool,
    pub creates_stacking_context: bool,
}

impl OverlayDescriptor {
    pub fn popup(kind: OverlayKind, bounds: Rect) -> Self {
        Self {
            kind,
            bounds,
            pointer_policy: OverlayPointerPolicy::BlockAll,
            dismiss_policy: OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        }
    }
}

impl OverlayEntry {
    pub fn blocks_pointer(&self, position: Vec2) -> bool {
        match self.pointer_policy {
            OverlayPointerPolicy::PassThrough => false,
            OverlayPointerPolicy::BlockWithin => rect_contains(self.bounds, position),
            OverlayPointerPolicy::BlockAll => true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct OverlayManager {
    entries: Vec<OverlayEntry>,
    next_order: u32,
}

impl OverlayManager {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.next_order = 0;
    }

    pub fn entries(&self) -> &[OverlayEntry] {
        &self.entries
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register(
        &mut self,
        owner: WidgetId,
        kind: OverlayKind,
        bounds: Rect,
        context: &[u32],
        pointer_policy: OverlayPointerPolicy,
        dismiss_policy: OverlayDismissPolicy,
        focus_scope: bool,
    ) -> Vec<u32> {
        self.register_descriptor(
            owner,
            OverlayDescriptor {
                kind,
                bounds,
                pointer_policy,
                dismiss_policy,
                focus_scope,
                portal: matches!(
                    kind,
                    OverlayKind::Window
                        | OverlayKind::Popover
                        | OverlayKind::Popconfirm
                        | OverlayKind::ContextMenu
                        | OverlayKind::Modal
                        | OverlayKind::Drawer
                ),
                creates_stacking_context: matches!(
                    kind,
                    OverlayKind::Window | OverlayKind::Modal | OverlayKind::Drawer
                ),
            },
            context,
        )
    }

    pub fn register_descriptor(
        &mut self,
        owner: WidgetId,
        descriptor: OverlayDescriptor,
        context: &[u32],
    ) -> Vec<u32> {
        let mut stacking_path = if matches!(
            descriptor.kind.layer(),
            OverlayLayer::Message | OverlayLayer::Drag
        ) {
            Vec::new()
        } else {
            context.to_vec()
        };
        stacking_path.push(descriptor.kind.layer() as u32);
        stacking_path.push(self.next_order);
        self.next_order = self.next_order.saturating_add(1);
        self.entries.push(OverlayEntry {
            owner,
            kind: descriptor.kind,
            bounds: descriptor.bounds,
            pointer_policy: descriptor.pointer_policy,
            dismiss_policy: descriptor.dismiss_policy,
            focus_scope: descriptor.focus_scope,
            portal: descriptor.portal,
            creates_stacking_context: descriptor.creates_stacking_context,
            stacking_path: stacking_path.clone(),
        });
        stacking_path
    }

    pub fn finish(&mut self) {
        self.entries
            .sort_by(|left, right| left.stacking_path.cmp(&right.stacking_path));
    }

    pub fn topmost_blocking(&self, position: Vec2) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.blocks_pointer(position))
    }

    pub fn topmost_kind_at(&self, kind: OverlayKind, position: Vec2) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.kind == kind && rect_contains(entry.bounds, position))
    }

    pub fn focus_scopes(&self) -> impl Iterator<Item = WidgetId> + '_ {
        self.entries
            .iter()
            .filter(|entry| entry.focus_scope)
            .map(|entry| entry.owner)
    }

    /// Returns the topmost overlay eligible for Escape dismissal.
    pub fn topmost_escape_dismissible(&self) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| entry.dismiss_policy.dismisses(OverlayDismissReason::Escape))
    }

    /// Returns the topmost outside-pointer overlay only when the pointer is
    /// outside that overlay. A click inside a nested/topmost overlay never
    /// dismisses a lower parent overlay.
    pub fn topmost_outside_pointer_dismissible(&self, position: Vec2) -> Option<&OverlayEntry> {
        self.entries
            .iter()
            .rev()
            .find(|entry| {
                entry
                    .dismiss_policy
                    .dismisses(OverlayDismissReason::OutsidePointer)
            })
            .filter(|entry| !rect_contains(entry.bounds, position))
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn nested_popup_stays_above_its_window_but_below_later_window() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
        let mut overlays = OverlayManager::default();
        let first_window = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Window,
            bounds,
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        let popup = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Dropdown,
            bounds,
            &first_window,
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        let later_window = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Window,
            bounds,
            &[],
            OverlayPointerPolicy::BlockWithin,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.finish();

        assert!(first_window < popup);
        assert!(popup < later_window);
        assert_eq!(overlays.entries()[1].kind, OverlayKind::Dropdown);
        assert_eq!(overlays.entries()[2].kind, OverlayKind::Window);
    }

    #[test]
    fn nested_popup_inside_click_does_not_dismiss_its_parent() {
        let parent_bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(200.0));
        let child_bounds = Rect::from_min_max(Vec2::splat(40.0), Vec2::splat(120.0));
        let mut overlays = OverlayManager::default();
        let context = overlays.register(
            Uuid::new_v4(),
            OverlayKind::Popover,
            parent_bounds,
            &[],
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::Popconfirm,
            child_bounds,
            &context,
            OverlayPointerPolicy::BlockAll,
            OverlayDismissPolicy::POPUP,
            false,
        );
        overlays.finish();

        assert!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::splat(80.0))
                .is_none()
        );
        assert_eq!(
            overlays
                .topmost_outside_pointer_dismissible(Vec2::splat(180.0))
                .map(|entry| entry.kind),
            Some(OverlayKind::Popconfirm)
        );
    }

    #[test]
    fn drag_preview_is_always_above_message_and_modal_layers() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::splat(100.0));
        let mut overlays = OverlayManager::default();
        let modal = overlays.register(
            Uuid::new_v4(),
            OverlayKind::CustomModal,
            bounds,
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::CustomMessage,
            bounds,
            &[],
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.register(
            Uuid::new_v4(),
            OverlayKind::DragPreview,
            bounds,
            &modal,
            OverlayPointerPolicy::PassThrough,
            OverlayDismissPolicy::MANUAL,
            false,
        );
        overlays.finish();
        assert_eq!(
            overlays.entries().last().map(|entry| entry.kind),
            Some(OverlayKind::DragPreview)
        );
    }
}
