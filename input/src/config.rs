use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use crate::action::{ActionId, ActionKind};
use crate::binding::BindingDefinition;

#[derive(Debug, Error)]
pub enum InputConfigError {
    #[error("无法读取输入配置: {0}")]
    Io(#[from] std::io::Error),
    #[error("解析输入配置失败: {0}")]
    Parse(#[from] ron::error::SpannedError),
    #[error("未知的键位标识: {0}")]
    UnknownKey(String),
    #[error("未知的鼠标按键标识: {0}")]
    UnknownMouseButton(String),
    #[error("Context 名称不能为空")]
    EmptyContextName,
    #[error("Context `{context}` 中的 Action 名称不能为空")]
    EmptyActionName { context: String },
    #[error("Context 名称重复: {0}")]
    DuplicateContext(String),
    #[error("Context `{context}` 中的 Action 名称重复: {action}")]
    DuplicateAction { context: String, action: String },
    #[error("Action `{action}` 使用了冲突的类型: {first:?} 与 {second:?}")]
    ConflictingActionKind {
        action: String,
        first: ActionKind,
        second: ActionKind,
    },
    #[error("Action `{action}` 的 `{binding}` 绑定不支持 {kind:?} 类型")]
    IncompatibleBinding {
        action: String,
        binding: &'static str,
        kind: ActionKind,
    },
    #[error("Action `{action}` 的 `{binding}.{field}` 必须是有限数值，实际为 {value}")]
    NonFiniteParameter {
        action: String,
        binding: &'static str,
        field: &'static str,
        value: f32,
    },
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct InputConfig {
    #[serde(default)]
    pub contexts: Vec<ContextConfig>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ContextConfig {
    pub name: String,
    #[serde(default)]
    pub priority: u32,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub actions: Vec<ActionConfig>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ActionConfig {
    pub name: String,
    #[serde(default)]
    pub kind: ActionKind,
    #[serde(default)]
    pub consume: bool,
    #[serde(default)]
    pub bindings: Vec<BindingConfig>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BindingConfig {
    Keyboard {
        key: String,
        #[serde(default = "default_scale")]
        scale: f32,
    },
    MouseButton {
        button: String,
    },
    MouseWheel {
        #[serde(default = "default_scale")]
        scale: f32,
    },
    PointerDelta {
        #[serde(default)]
        button: Option<String>,
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
    TouchpadPinch {
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
    TouchpadRotate {
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
    TouchpadSwipe {
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
    },
}

impl InputConfig {
    pub fn from_reader(mut reader: impl Read) -> Result<Self, InputConfigError> {
        let mut source = String::new();
        reader.read_to_string(&mut source)?;
        Self::from_ron_str(&source)
    }

    /// 解析并校验 RON 配置。
    pub fn from_ron_str(source: &str) -> Result<Self, InputConfigError> {
        let config = ron::from_str::<Self>(source)?;
        config.validate()?;
        Ok(config)
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, InputConfigError> {
        Self::from_reader(File::open(path)?)
    }

    /// 校验名称唯一性、跨 Context 的 Action 类型以及 Binding 参数。
    pub fn validate(&self) -> Result<(), InputConfigError> {
        let mut context_names = HashSet::new();
        let mut action_kinds = HashMap::<&str, ActionKind>::new();

        for context in &self.contexts {
            if context.name.trim().is_empty() {
                return Err(InputConfigError::EmptyContextName);
            }
            if !context_names.insert(context.name.as_str()) {
                return Err(InputConfigError::DuplicateContext(context.name.clone()));
            }

            let mut action_names = HashSet::new();
            for action in &context.actions {
                if action.name.trim().is_empty() {
                    return Err(InputConfigError::EmptyActionName {
                        context: context.name.clone(),
                    });
                }
                if !action_names.insert(action.name.as_str()) {
                    return Err(InputConfigError::DuplicateAction {
                        context: context.name.clone(),
                        action: action.name.clone(),
                    });
                }
                if let Some(first) = action_kinds.insert(action.name.as_str(), action.kind)
                    && first != action.kind
                {
                    return Err(InputConfigError::ConflictingActionKind {
                        action: action.name.clone(),
                        first,
                        second: action.kind,
                    });
                }

                for binding in &action.bindings {
                    let definition = binding.to_definition_for(&action.name)?;
                    if !definition.supports(action.kind) {
                        return Err(InputConfigError::IncompatibleBinding {
                            action: action.name.clone(),
                            binding: definition.name(),
                            kind: action.kind,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

impl ContextConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            priority: 0,
            enabled: true,
            actions: Vec::new(),
        }
    }

    pub fn action_configs(&self) -> impl Iterator<Item = &ActionConfig> {
        self.actions.iter()
    }

    pub fn with_priority(mut self, priority: u32) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_action(mut self, action: ActionConfig) -> Self {
        self.actions.push(action);
        self
    }
}

impl ActionConfig {
    pub fn new(name: impl Into<String>, kind: ActionKind) -> Self {
        Self {
            name: name.into(),
            kind,
            consume: false,
            bindings: Vec::new(),
        }
    }

    pub fn id(&self) -> ActionId {
        ActionId::from(self.name.as_str())
    }

    pub fn with_binding(mut self, binding: BindingConfig) -> Self {
        self.bindings.push(binding);
        self
    }

    pub fn consuming(mut self) -> Self {
        self.consume = true;
        self
    }
}

impl BindingConfig {
    pub(crate) fn to_definition_for(
        &self,
        action: &str,
    ) -> Result<BindingDefinition, InputConfigError> {
        match self {
            Self::Keyboard { key, scale } => {
                ensure_finite(action, "keyboard", "scale", *scale)?;
                let key_code =
                    parse_key_code(key).ok_or_else(|| InputConfigError::UnknownKey(key.clone()))?;
                Ok(BindingDefinition::Keyboard {
                    key: key_code,
                    scale: *scale,
                })
            }
            Self::MouseButton { button } => {
                let button = parse_mouse_button(button)
                    .ok_or_else(|| InputConfigError::UnknownMouseButton(button.clone()))?;
                Ok(BindingDefinition::MouseButton { button })
            }
            Self::MouseWheel { scale } => {
                ensure_finite(action, "mouse_wheel", "scale", *scale)?;
                Ok(BindingDefinition::MouseWheel { scale: *scale })
            }
            Self::PointerDelta {
                button,
                sensitivity,
            } => {
                ensure_finite(action, "pointer_delta", "sensitivity", *sensitivity)?;
                let button = button
                    .as_deref()
                    .map(|name| {
                        parse_mouse_button(name)
                            .ok_or_else(|| InputConfigError::UnknownMouseButton(name.to_owned()))
                    })
                    .transpose()?;
                Ok(BindingDefinition::PointerDelta {
                    sensitivity: *sensitivity,
                    button,
                })
            }
            Self::TouchpadPinch { sensitivity } => {
                ensure_finite(action, "touchpad_pinch", "sensitivity", *sensitivity)?;
                Ok(BindingDefinition::TouchpadPinch {
                    sensitivity: *sensitivity,
                })
            }
            Self::TouchpadRotate { sensitivity } => {
                ensure_finite(action, "touchpad_rotate", "sensitivity", *sensitivity)?;
                Ok(BindingDefinition::TouchpadRotate {
                    sensitivity: *sensitivity,
                })
            }
            Self::TouchpadSwipe { sensitivity } => {
                ensure_finite(action, "touchpad_swipe", "sensitivity", *sensitivity)?;
                Ok(BindingDefinition::TouchpadSwipe {
                    sensitivity: *sensitivity,
                })
            }
        }
    }
}

fn parse_key_code(name: &str) -> Option<KeyCode> {
    ron::from_str(name.trim()).ok()
}

fn parse_mouse_button(name: &str) -> Option<MouseButton> {
    ron::from_str(name.trim()).ok()
}

fn ensure_finite(
    action: &str,
    binding: &'static str,
    field: &'static str,
    value: f32,
) -> Result<(), InputConfigError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(InputConfigError::NonFiniteParameter {
            action: action.to_owned(),
            binding,
            field,
            value,
        })
    }
}

const fn default_scale() -> f32 {
    1.0
}

const fn default_sensitivity() -> f32 {
    1.0
}

const fn default_enabled() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_natural_and_legacy_axis_names() {
        for kind in ["axis1d", "axis1_d", "axis2d", "axis2_d"] {
            let source =
                format!("(contexts:[(name:\"test\",actions:[(name:\"axis\",kind:{kind})])])");
            assert!(InputConfig::from_ron_str(&source).is_ok(), "{kind}");
        }
    }

    #[test]
    fn parses_all_winit_key_codes_instead_of_a_small_allowlist() {
        assert_eq!(parse_key_code("KeyT"), Some(KeyCode::KeyT));
        assert_eq!(parse_key_code("F12"), Some(KeyCode::F12));
        assert_eq!(parse_key_code("Numpad7"), Some(KeyCode::Numpad7));
        assert_eq!(parse_mouse_button("Back"), Some(MouseButton::Back));
        assert_eq!(parse_mouse_button("Forward"), Some(MouseButton::Forward));
        assert_eq!(parse_mouse_button("Other(4)"), Some(MouseButton::Other(4)));
    }

    #[test]
    fn rejects_incompatible_binding_kind() {
        let config = InputConfig {
            contexts: vec![
                ContextConfig::new("test").with_action(
                    ActionConfig::new("bad", ActionKind::Axis2D)
                        .with_binding(BindingConfig::MouseWheel { scale: 1.0 }),
                ),
            ],
        };

        assert!(matches!(
            config.validate(),
            Err(InputConfigError::IncompatibleBinding { .. })
        ));
    }

    #[test]
    fn validates_names_kinds_and_finite_parameters() {
        let duplicate = InputConfig {
            contexts: vec![ContextConfig::new("same"), ContextConfig::new("same")],
        };
        assert!(matches!(
            duplicate.validate(),
            Err(InputConfigError::DuplicateContext(_))
        ));

        let conflicting = InputConfig {
            contexts: vec![
                ContextConfig::new("one")
                    .with_action(ActionConfig::new("move", ActionKind::Digital)),
                ContextConfig::new("two")
                    .with_action(ActionConfig::new("move", ActionKind::Axis1D)),
            ],
        };
        assert!(matches!(
            conflicting.validate(),
            Err(InputConfigError::ConflictingActionKind { .. })
        ));

        let not_finite = InputConfig {
            contexts: vec![
                ContextConfig::new("one").with_action(
                    ActionConfig::new("zoom", ActionKind::Axis1D)
                        .with_binding(BindingConfig::MouseWheel { scale: f32::NAN }),
                ),
            ],
        };
        assert!(matches!(
            not_finite.validate(),
            Err(InputConfigError::NonFiniteParameter { .. })
        ));
    }

    #[test]
    fn repository_config_files_stay_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        for relative in [
            "arena/render_playground/input.ron",
            "app/cell_app/assets/input.ron",
        ] {
            let config = InputConfig::load_from_file(root.join(relative));
            assert!(config.is_ok(), "{relative}: {config:?}");
        }
    }
}
