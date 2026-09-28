//! Common retained state and accessibility semantics shared by every widget.

use math::Rect;

use super::{WidgetId, WidgetInvalidation};

/// Whether a widget participates in layout, painting, hit testing, and semantics.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum WidgetVisibility {
    /// The widget participates in every UI phase.
    #[default]
    Visible,
    /// Layout space is retained, but painting, input, focus, and semantics are disabled.
    Hidden,
    /// The widget and its layout space are removed from the active tree.
    Collapsed,
}

impl WidgetVisibility {
    pub fn is_visible(self) -> bool {
        self == Self::Visible
    }

    pub fn participates_in_layout(self) -> bool {
        self != Self::Collapsed
    }
}

/// Declares whether a child consumes space in its parent's normal layout flow.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutParticipation {
    #[default]
    Flow,
    Overlay,
}

/// How a widget can enter the global keyboard-focus chain.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FocusPolicy {
    /// The widget never owns keyboard focus.
    #[default]
    None,
    /// Pointer interaction can focus the widget, but sequential navigation skips it.
    Click,
    /// Sequential navigation can focus the widget.
    Tab,
    /// Pointer and sequential keyboard navigation can both focus the widget.
    Strong,
}

impl FocusPolicy {
    pub fn accepts_pointer(self) -> bool {
        matches!(self, Self::Click | Self::Strong)
    }

    pub fn accepts_tab(self) -> bool {
        matches!(self, Self::Tab | Self::Strong)
    }

    pub fn accepts_programmatic(self) -> bool {
        self != Self::None
    }
}

/// Whether activating an action should implicitly transfer keyboard focus.
/// Explicit Focus requests and sequential keyboard navigation are independent.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ActivationFocusPolicy {
    #[default]
    Default,
    Preserve,
}

/// Platform-neutral roles used to build an accessibility semantics tree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SemanticsRole {
    #[default]
    Generic,
    Group,
    Button,
    CheckBox,
    RadioButton,
    Switch,
    Slider,
    SpinButton,
    Text,
    TextInput,
    ComboBox,
    List,
    ListItem,
    Tree,
    TreeItem,
    TabList,
    Tab,
    Menu,
    MenuItem,
    Dialog,
    Alert,
    ProgressIndicator,
    Separator,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckedState {
    False,
    True,
    Mixed,
}

/// A platform-independent accessibility snapshot for one retained widget.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WidgetSemantics {
    pub role: SemanticsRole,
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub checked: Option<CheckedState>,
    pub selected: Option<bool>,
    pub expanded: Option<bool>,
    /// Protected editable content. Value and selection must not be exposed to observers.
    pub sensitive: bool,
    pub read_only: bool,
    pub required: bool,
    pub actions: Vec<crate::SemanticsActionKind>,
    /// UTF-8 byte offsets for editable text.
    pub text_selection: Option<(usize, usize)>,
}

/// Platform-neutral accessibility tree node produced by [`crate::UiScene`].
#[derive(Clone, Debug, PartialEq)]
pub struct SemanticsNode {
    pub id: WidgetId,
    /// Retained widget that executes actions for this node, including virtual children.
    pub owner: WidgetId,
    pub clips_children: bool,
    pub bounds: Rect,
    pub enabled: bool,
    pub focused: bool,
    pub semantics: WidgetSemantics,
    pub children: Vec<SemanticsNode>,
}

impl SemanticsNode {
    pub fn find(&self, id: WidgetId) -> Option<&Self> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }
}

impl WidgetSemantics {
    pub fn with_role(role: SemanticsRole) -> Self {
        Self {
            role,
            ..Self::default()
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

/// Authoritative common state snapshot consumed by scene services.
///
/// Concrete widgets can keep specialized visual and editing state, but focus,
/// hit testing, diagnostics, and accessibility must read this protocol instead
/// of downcasting to the concrete control.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetState {
    pub id: WidgetId,
    pub bounds: Rect,
    pub visibility: WidgetVisibility,
    pub layout_participation: LayoutParticipation,
    pub enabled: bool,
    pub hit_test_visible: bool,
    pub invalidation: WidgetInvalidation,
    pub focus_policy: FocusPolicy,
    pub activation_focus_policy: ActivationFocusPolicy,
    pub tab_index: i32,
    pub semantics: WidgetSemantics,
}

impl WidgetState {
    pub fn accepts_pointer(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.hit_test_visible
    }

    pub fn accepts_pointer_focus(&self) -> bool {
        self.accepts_pointer() && self.focus_policy.accepts_pointer()
    }

    pub fn accepts_tab_focus(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.focus_policy.accepts_tab()
    }

    pub fn accepts_programmatic_focus(&self) -> bool {
        self.visibility.is_visible() && self.enabled && self.focus_policy.accepts_programmatic()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_and_disabled_widgets_do_not_accept_input_or_focus() {
        let mut state = WidgetState {
            id: WidgetId::from_u128(1),
            bounds: Rect::from_min_max(math::Vec2::ZERO, math::Vec2::ZERO),
            visibility: WidgetVisibility::Visible,
            layout_participation: LayoutParticipation::Flow,
            enabled: true,
            hit_test_visible: true,
            invalidation: WidgetInvalidation::Clean,
            focus_policy: FocusPolicy::Strong,
            activation_focus_policy: ActivationFocusPolicy::Default,
            tab_index: 0,
            semantics: WidgetSemantics::default(),
        };
        assert!(state.accepts_pointer());
        assert!(state.accepts_pointer_focus());
        assert!(state.accepts_tab_focus());

        state.enabled = false;
        assert!(!state.accepts_pointer());
        assert!(!state.accepts_tab_focus());

        state.enabled = true;
        state.visibility = WidgetVisibility::Hidden;
        assert!(!state.accepts_pointer());
        assert!(!state.accepts_programmatic_focus());
    }
}
