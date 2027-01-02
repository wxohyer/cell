use super::*;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ImageViewportSecondaryPolicy {
    /// Existing viewports continue to pan with an ordinary secondary drag.
    #[default]
    Pan,
    /// Scene authoring: secondary click requests a menu; Shift + secondary drag pans.
    ContextMenuShiftPan,
}

/// Input intent for a host-controlled image viewport.
///
/// Drag values are logical-pixel deltas; wheel values retain EUI's logical-pixel convention
/// (positive right/down). Activation is a local logical-pixel position, with keyboard activation
/// at the viewport center. These actions never contain a persistent or GPU resource identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageViewportAction {
    PrimaryDrag(Vec2),
    SecondaryDrag(Vec2),
    Orbit(Vec2),
    Pan(Vec2),
    Wheel(Vec2),
    Activate(Vec2),
    ActivateToggle(Vec2),
    ActivateAdd(Vec2),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ViewportIntent {
    Orbit(Vec2),
    Pan(Vec2),
    Zoom(Vec2),
    Activate(Vec2),
    Cancel,
}

impl ImageViewportAction {
    pub fn intent(self) -> ViewportIntent {
        match self {
            Self::PrimaryDrag(value) | Self::Orbit(value) => ViewportIntent::Orbit(value),
            Self::SecondaryDrag(value) | Self::Pan(value) => ViewportIntent::Pan(value),
            Self::Wheel(value) => ViewportIntent::Zoom(value),
            Self::Activate(value) | Self::ActivateToggle(value) | Self::ActivateAdd(value) => {
                ViewportIntent::Activate(value)
            }
            Self::Cancel => ViewportIntent::Cancel,
        }
    }
}

impl ImageViewportAction {
    pub fn activation_point(self) -> Option<Vec2> {
        match self {
            Self::Activate(point) | Self::ActivateToggle(point) | Self::ActivateAdd(point) => {
                Some(point)
            }
            _ => None,
        }
    }
    /// Decodes only this viewport's documented action kind and property payload.
    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        if action.source != viewport {
            return None;
        }
        if action.kind == UiActionKind::Cancelled && action.value == UiActionValue::None {
            return Some(Self::Cancel);
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Vector2(value),
        } = &action.value
        else {
            return None;
        };
        let delta = Vec2::new(value[0] as f32, value[1] as f32);
        if !finite(delta) {
            return None;
        }
        match (action.kind, key.as_str()) {
            (UiActionKind::Moved, PRIMARY) => Some(Self::PrimaryDrag(delta)),
            (UiActionKind::Moved, SECONDARY) => Some(Self::SecondaryDrag(delta)),
            (UiActionKind::Moved, ORBIT) => Some(Self::Orbit(delta)),
            (UiActionKind::Moved, PAN) => Some(Self::Pan(delta)),
            (UiActionKind::ValueChanged, WHEEL) => Some(Self::Wheel(delta)),
            (UiActionKind::Activated, ACTIVATE) => Some(Self::Activate(delta)),
            (UiActionKind::Activated, ACTIVATE_TOGGLE) => Some(Self::ActivateToggle(delta)),
            (UiActionKind::Activated, ACTIVATE_ADD) => Some(Self::ActivateAdd(delta)),
            _ => None,
        }
    }

    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        let (kind, key, value) = match self {
            Self::PrimaryDrag(value) => (UiActionKind::Moved, PRIMARY, value),
            Self::SecondaryDrag(value) => (UiActionKind::Moved, SECONDARY, value),
            Self::Orbit(value) => (UiActionKind::Moved, ORBIT, value),
            Self::Pan(value) => (UiActionKind::Moved, PAN, value),
            Self::Wheel(value) => (UiActionKind::ValueChanged, WHEEL, value),
            Self::Activate(value) => (UiActionKind::Activated, ACTIVATE, value),
            Self::ActivateToggle(value) => (UiActionKind::Activated, ACTIVATE_TOGGLE, value),
            Self::ActivateAdd(value) => (UiActionKind::Activated, ACTIVATE_ADD, value),
            Self::Cancel => return UiAction::new(viewport, UiActionKind::Cancelled),
        };
        UiAction::new(viewport, kind).with_value(UiActionValue::Property {
            key: key.into(),
            value: UiPropertyValue::Vector2([f64::from(value.x), f64::from(value.y)]),
        })
    }
}

/// Optional detailed pointer intent, independent of [`ImageViewportAction`].
///
/// Positions are absolute logical pixels relative to the viewport's current top-left, not
/// deltas or normalized coordinates. Captured positions may be outside its bounds. Begin is
/// immediate, Update includes motion below the legacy drag threshold, and End contains the
/// matching release's final position. Cancel carries no potentially invalid position.
/// Leaving without a press also emits Cancel to clear host hover; captured drags retain ownership.
/// The host arbitrates these intents with the legacy camera/activation intents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageViewportGestureAction {
    Hover(Vec2),
    Begin {
        button: PointerButton,
        position: Vec2,
    },
    Update {
        button: PointerButton,
        position: Vec2,
    },
    End {
        button: PointerButton,
        position: Vec2,
    },
    Cancel,
}

impl ImageViewportGestureAction {
    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        if action.source != viewport {
            return None;
        }
        let UiActionValue::Property { key, value } = &action.value else {
            return None;
        };
        if action.kind == UiActionKind::Cancelled && key == GESTURE_CANCEL {
            return (*value == UiPropertyValue::Boolean(true)).then_some(Self::Cancel);
        }
        let UiPropertyValue::Vector2(value) = value else {
            return None;
        };
        let position = Vec2::new(value[0] as f32, value[1] as f32);
        if !finite(position) {
            return None;
        }
        if action.kind == UiActionKind::Moved && key == GESTURE_HOVER {
            return Some(Self::Hover(position));
        }
        let button = match key.as_str() {
            GESTURE_PRIMARY => PointerButton::Primary,
            GESTURE_SECONDARY => PointerButton::Secondary,
            GESTURE_MIDDLE => PointerButton::Middle,
            _ => return None,
        };
        match action.kind {
            UiActionKind::Pressed => Some(Self::Begin { button, position }),
            UiActionKind::Moved => Some(Self::Update { button, position }),
            UiActionKind::Released => Some(Self::End { button, position }),
            _ => None,
        }
    }

    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        let (kind, button, position) = match self {
            Self::Hover(position) => (UiActionKind::Moved, None, position),
            Self::Begin { button, position } => (UiActionKind::Pressed, Some(button), position),
            Self::Update { button, position } => (UiActionKind::Moved, Some(button), position),
            Self::End { button, position } => (UiActionKind::Released, Some(button), position),
            Self::Cancel => {
                return UiAction::new(viewport, UiActionKind::Cancelled).with_value(
                    UiActionValue::Property {
                        key: GESTURE_CANCEL.into(),
                        value: UiPropertyValue::Boolean(true),
                    },
                );
            }
        };
        let key = match button {
            Some(PointerButton::Primary) => GESTURE_PRIMARY,
            Some(PointerButton::Secondary) => GESTURE_SECONDARY,
            Some(PointerButton::Middle) => GESTURE_MIDDLE,
            Some(PointerButton::Back | PointerButton::Forward) | None => GESTURE_HOVER,
        };
        UiAction::new(viewport, kind).with_value(UiActionValue::Property {
            key: key.into(),
            value: UiPropertyValue::Vector2([f64::from(position.x), f64::from(position.y)]),
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Press {
    pub(super) selection: ActivationSelection,
    pub(super) button: PointerButton,
    pub(super) origin: Vec2,
    pub(super) last: Vec2,
    pub(super) dragging: bool,
    pub(super) emit_gestures: bool,
    pub(super) navigation: Option<DragNavigation>,
    pub(super) immediate: bool,
    pub(super) secondary_context: bool,
}

#[derive(Clone, Copy)]
pub(super) enum DragNavigation {
    Orbit,
    Pan,
    Zoom,
}

impl DragNavigation {
    pub(super) fn with_modifiers(modifiers: UiModifiers) -> Self {
        if modifiers.control || modifiers.command {
            Self::Zoom
        } else if modifiers.shift {
            Self::Pan
        } else {
            Self::Orbit
        }
    }

    pub(super) fn action(self, delta: Vec2, legacy: bool) -> ImageViewportAction {
        match self {
            Self::Orbit if legacy => ImageViewportAction::PrimaryDrag(delta),
            Self::Pan if legacy => ImageViewportAction::SecondaryDrag(delta),
            Self::Orbit => ImageViewportAction::Orbit(delta),
            Self::Pan => ImageViewportAction::Pan(delta),
            Self::Zoom => ImageViewportAction::Wheel(Vec2::new(0., delta.y)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ActivationSelection {
    Replace,
    Toggle,
    Add,
}

impl ActivationSelection {
    pub(super) fn action(self, point: Vec2) -> ImageViewportAction {
        match self {
            Self::Replace => ImageViewportAction::Activate(point),
            Self::Toggle => ImageViewportAction::ActivateToggle(point),
            Self::Add => ImageViewportAction::ActivateAdd(point),
        }
    }
}

/// A wrapper around [`ExternalImage`] with one registered Widget ID.
///
/// The image is painted directly and is not registered as a second child. The parent provides
/// backgrounds and overlays; the host binds/replaces the transient image and consumes actions.
/// A press captures immediately. Motion starts at 4 logical pixels and continues outside bounds
/// until the matching release, pointer cancellation, or focus loss. Escape cancels; Enter/Space
/// activate the center. No interaction changes layout or rebuilds the image mesh.
/// 由宿主投影到视口局部坐标的叠加线。与图像共享绘制裁剪区域。
#[derive(Clone, Debug, PartialEq)]
pub struct ViewportGuide {
    pub points: Vec<Vec2>,
    pub color: Color32,
    pub width: f32,
}

