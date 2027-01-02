//! 将当前 3D 视口的按键解释为变换意图。草稿和提交由文档处理。

use eui::widgets::UiPropertyValue;
use eui::{
    EventContext, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiFocusEventKind,
    UiInputKey, UiKey, WidgetId,
};

const TRANSFORM: &str = "viewport-transform";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportTransformKind {
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportTransformAxis {
    X,
    Y,
    Z,
}

impl ViewportTransformAxis {
    pub const fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewportTransformAction {
    Begin(ViewportTransformKind),
    Constrain(ViewportTransformAxis, bool),
    Numeric(char),
    Backspace,
    Confirm,
    Cancel,
}

impl ViewportTransformAction {
    pub fn to_ui(self, viewport: WidgetId) -> UiAction {
        use ViewportTransformAxis::{X, Y, Z};
        use ViewportTransformKind::{Move, Rotate, Scale};
        let token = match self {
            Self::Begin(Move) => "move",
            Self::Begin(Rotate) => "rotate",
            Self::Begin(Scale) => "scale",
            Self::Constrain(X, false) => "axis-x",
            Self::Constrain(Y, false) => "axis-y",
            Self::Constrain(Z, false) => "axis-z",
            Self::Constrain(X, true) => "plane-x",
            Self::Constrain(Y, true) => "plane-y",
            Self::Constrain(Z, true) => "plane-z",
            Self::Numeric(ch) => {
                return Self::encode(viewport, ch.to_string());
            }
            Self::Backspace => "backspace",
            Self::Confirm => "confirm",
            Self::Cancel => "cancel",
        };
        Self::encode(viewport, token.into())
    }

    fn encode(viewport: WidgetId, token: String) -> UiAction {
        UiAction::new(viewport, UiActionKind::Custom).with_value(UiActionValue::Property {
            key: TRANSFORM.into(),
            value: UiPropertyValue::Text(token),
        })
    }

    pub fn from_ui(action: &UiAction, viewport: WidgetId) -> Option<Self> {
        use ViewportTransformAxis::{X, Y, Z};
        use ViewportTransformKind::{Move, Rotate, Scale};
        if action.source != viewport || action.kind != UiActionKind::Custom {
            return None;
        }
        let UiActionValue::Property {
            key,
            value: UiPropertyValue::Text(token),
        } = &action.value
        else {
            return None;
        };
        if key != TRANSFORM {
            return None;
        }
        Some(match token.as_str() {
            "move" => Self::Begin(Move),
            "rotate" => Self::Begin(Rotate),
            "scale" => Self::Begin(Scale),
            "axis-x" => Self::Constrain(X, false),
            "axis-y" => Self::Constrain(Y, false),
            "axis-z" => Self::Constrain(Z, false),
            "plane-x" => Self::Constrain(X, true),
            "plane-y" => Self::Constrain(Y, true),
            "plane-z" => Self::Constrain(Z, true),
            "backspace" => Self::Backspace,
            "confirm" => Self::Confirm,
            "cancel" => Self::Cancel,
            token => Self::Numeric(numeric_char(token)?),
        })
    }
}

fn numeric_char(text: &str) -> Option<char> {
    let [byte] = text.as_bytes() else { return None };
    (byte.is_ascii_digit() || matches!(byte, b'.' | b'-' | b'+')).then_some(*byte as char)
}

pub(crate) fn emit_transform_key(event: &UiEvent, ctx: &mut EventContext<'_>, id: WidgetId) {
    use ViewportTransformAction as Action;
    use ViewportTransformAxis::{X, Y, Z};
    use ViewportTransformKind::{Move, Rotate, Scale};
    let action = match &event.kind {
        UiEventKind::Focus(event) if event.kind == UiFocusEventKind::Out => Action::Cancel,
        UiEventKind::Key(key) if ctx.is_focused() => match key.key {
            UiKey::Escape => Action::Cancel,
            UiKey::Enter if key.repeat_count <= 1 => Action::Confirm,
            UiKey::Backspace => Action::Backspace,
            _ => return,
        },
        UiEventKind::KeyState {
            key: UiInputKey::Character(key),
            pressed: true,
            repeat,
            modifiers,
        } if ctx.is_focused() && !modifiers.control && !modifiers.command && !modifiers.alt => {
            match key.to_ascii_lowercase().as_str() {
                "g" if !repeat && !modifiers.shift => Action::Begin(Move),
                "r" if !repeat && !modifiers.shift => Action::Begin(Rotate),
                "s" if !repeat && !modifiers.shift => Action::Begin(Scale),
                "x" if !repeat => Action::Constrain(X, modifiers.shift),
                "y" if !repeat => Action::Constrain(Y, modifiers.shift),
                "z" if !repeat => Action::Constrain(Z, modifiers.shift),
                token => match numeric_char(token) {
                    Some(ch) => Action::Numeric(ch),
                    None => return,
                },
            }
        }
        _ => return,
    };
    let action = action.to_ui(id);
    ctx.emit_action_value(action.kind, action.value);
}
