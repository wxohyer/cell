use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use crate::action::{ActionId, ActionKind};
use crate::binding::BindingDefinition;
use crate::event::{ModifierKey, ScrollUnit};

#[derive(Debug, Error)]
pub enum InputConfigError {
    #[error("未知修饰键组: {0}")]
    UnknownModifier(String),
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
    #[error("Action `{action}` 的 `{trigger}.{field}` 必须是有限且非负的数值，实际为 {value}")]
    InvalidTriggerDuration {
        action: String,
        trigger: &'static str,
        field: &'static str,
        value: f32,
    },
    #[error("Action `{action}` 引用了不存在的 Chord Action `{chord}`")]
    UnknownChordAction { action: String, chord: String },
    #[error("Chord Trigger 形成循环依赖: {0}")]
    ChordCycle(String),
    #[error("同名 Action `{action}` 在不同 Context 中使用了不同的 Trigger 配置")]
    ConflictingActionTriggers { action: String },
}

#[derive(Clone, Debug, Default)]
pub struct InputConfig {
    pub contexts: Vec<ContextConfig>,
}

pub const INPUT_SCHEMA_ID: &str = "cell.input_config";
pub const INPUT_SCHEMA_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredInputConfig {
    schema_id: String,
    schema_version: u32,
    #[serde(default)]
    contexts: Vec<ContextConfig>,
}
impl<'de> Deserialize<'de> for InputConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = StoredInputConfig::deserialize(deserializer)?;
        if stored.schema_id != INPUT_SCHEMA_ID || stored.schema_version != INPUT_SCHEMA_VERSION {
            return Err(serde::de::Error::custom(
                "unsupported Cell input format identity/version",
            ));
        }
        Ok(Self {
            contexts: stored.contexts,
        })
    }
}
impl Serialize for InputConfig {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(serde::ser::Error::custom)?;
        StoredInputConfig {
            schema_id: INPUT_SCHEMA_ID.into(),
            schema_version: INPUT_SCHEMA_VERSION,
            contexts: self.contexts.clone(),
        }
        .serialize(serializer)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextConfig {
    pub name: String,
    #[serde(default)]
    pub priority: u32,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub actions: Vec<ActionConfig>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionConfig {
    pub name: String,
    #[serde(default)]
    pub kind: ActionKind,
    #[serde(default)]
    pub consume: bool,
    #[serde(default)]
    pub triggers: Vec<TriggerConfig>,
    #[serde(default)]
    pub bindings: Vec<BindingConfig>,
}

/// UE Enhanced Input-inspired trigger conditions. Multiple entries on one Action
/// are combined with AND semantics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum TriggerConfig {
    Hold { duration: f32 },
    Tap { max_duration: f32 },
    Chord { action: String },
}

/// Optional modifier condition evaluated when a scroll or swipe event arrives.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierFilterConfig {
    pub key: String,
    pub pressed: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BindingConfig {
    Modifier {
        modifier: String,
    },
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
    /// Unit-filtered two-dimensional scroll input. Axis1D actions receive the
    /// vertical component; Axis2D actions receive both components.
    PointerScroll {
        #[serde(serialize_with = "serialize_scroll_unit")]
        unit: ScrollUnit,
        #[serde(default = "default_sensitivity")]
        sensitivity: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modifier: Option<ModifierFilterConfig>,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        modifier: Option<ModifierFilterConfig>,
    },
}

fn serialize_scroll_unit<S: serde::Serializer>(
    unit: &ScrollUnit,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(match unit {
        ScrollUnit::Line => "line",
        ScrollUnit::Pixel => "pixel",
    })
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
        let mut action_triggers = HashMap::<&str, &[TriggerConfig]>::new();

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
                if let Some(first) = action_triggers.insert(action.name.as_str(), &action.triggers)
                    && first != action.triggers.as_slice()
                {
                    return Err(InputConfigError::ConflictingActionTriggers {
                        action: action.name.clone(),
                    });
                }

                for trigger in &action.triggers {
                    match trigger {
                        TriggerConfig::Hold { duration } => {
                            ensure_trigger_duration(&action.name, "hold", "duration", *duration)?
                        }
                        TriggerConfig::Tap { max_duration } => ensure_trigger_duration(
                            &action.name,
                            "tap",
                            "max_duration",
                            *max_duration,
                        )?,
                        TriggerConfig::Chord { action: chord } if chord.trim().is_empty() => {
                            return Err(InputConfigError::UnknownChordAction {
                                action: action.name.clone(),
                                chord: chord.clone(),
                            });
                        }
                        TriggerConfig::Chord { .. } => {}
                    }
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
        validate_chords(&action_triggers)?;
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
            triggers: Vec::new(),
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

    pub fn with_trigger(mut self, trigger: TriggerConfig) -> Self {
        self.triggers.push(trigger);
        self
    }

    pub fn consuming(mut self) -> Self {
        self.consume = true;
        self
    }
}

fn parse_modifier(key: &str) -> Result<ModifierKey, InputConfigError> {
    match key {
        "shift" => Ok(ModifierKey::Shift),
        "control" => Ok(ModifierKey::Control),
        "alt" => Ok(ModifierKey::Alt),
        "command" => Ok(ModifierKey::Command),
        _ => Err(InputConfigError::UnknownModifier(key.to_owned())),
    }
}

impl ModifierFilterConfig {
    fn to_binding(&self) -> Result<(ModifierKey, bool), InputConfigError> {
        Ok((parse_modifier(&self.key)?, self.pressed))
    }
}

impl BindingConfig {
    pub(crate) fn to_definition_for(
        &self,
        action: &str,
    ) -> Result<BindingDefinition, InputConfigError> {
        match self {
            Self::Modifier { modifier } => Ok(BindingDefinition::Modifier {
                modifier: parse_modifier(modifier)?,
            }),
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
            Self::PointerScroll {
                unit,
                sensitivity,
                modifier,
            } => {
                ensure_finite(action, "pointer_scroll", "sensitivity", *sensitivity)?;
                Ok(BindingDefinition::PointerScroll {
                    unit: *unit,
                    sensitivity: *sensitivity,
                    modifier: modifier
                        .as_ref()
                        .map(ModifierFilterConfig::to_binding)
                        .transpose()?,
                })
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
            Self::TouchpadSwipe {
                sensitivity,
                modifier,
            } => {
                ensure_finite(action, "touchpad_swipe", "sensitivity", *sensitivity)?;
                Ok(BindingDefinition::TouchpadSwipe {
                    sensitivity: *sensitivity,
                    modifier: modifier
                        .as_ref()
                        .map(ModifierFilterConfig::to_binding)
                        .transpose()?,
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

fn ensure_trigger_duration(
    action: &str,
    trigger: &'static str,
    field: &'static str,
    value: f32,
) -> Result<(), InputConfigError> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(InputConfigError::InvalidTriggerDuration {
            action: action.to_owned(),
            trigger,
            field,
            value,
        })
    }
}

fn validate_chords(actions: &HashMap<&str, &[TriggerConfig]>) -> Result<(), InputConfigError> {
    for (&action, triggers) in actions {
        for trigger in *triggers {
            if let TriggerConfig::Chord { action: chord } = trigger
                && !actions.contains_key(chord.as_str())
            {
                return Err(InputConfigError::UnknownChordAction {
                    action: action.to_owned(),
                    chord: chord.clone(),
                });
            }
        }
    }

    fn visit<'a>(
        action: &'a str,
        actions: &HashMap<&'a str, &'a [TriggerConfig]>,
        visiting: &mut HashSet<&'a str>,
        visited: &mut HashSet<&'a str>,
    ) -> Result<(), InputConfigError> {
        if visited.contains(action) {
            return Ok(());
        }
        if !visiting.insert(action) {
            return Err(InputConfigError::ChordCycle(action.to_owned()));
        }
        if let Some(triggers) = actions.get(action) {
            for trigger in *triggers {
                if let TriggerConfig::Chord { action: chord } = trigger {
                    visit(chord, actions, visiting, visited)?;
                }
            }
        }
        visiting.remove(action);
        visited.insert(action);
        Ok(())
    }

    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    for &action in actions.keys() {
        visit(action, actions, &mut visiting, &mut visited)?;
    }
    Ok(())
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
    fn accepts_canonical_axis_names() {
        for kind in ["axis1d", "axis2d"] {
            let source = format!(
                "(schema_id:\"cell.input_config\",schema_version:1,contexts:[(name:\"test\",actions:[(name:\"axis\",kind:{kind})])])"
            );
            assert!(InputConfig::from_ron_str(&source).is_ok(), "{kind}");
        }
    }

    #[test]
    fn current_ron_identity_roundtrips_and_old_header_or_action_aliases_reject() {
        let config = InputConfig::from_ron_str(include_str!(
            "../../app/cell_editor/input/cell_editor.input.ron"
        ))
        .unwrap();
        let current = ron::to_string(&config).unwrap();
        assert_eq!(
            ron::to_string(&InputConfig::from_ron_str(&current).unwrap()).unwrap(),
            current
        );
        assert!(InputConfig::from_ron_str("(contexts:[])").is_err());
        for invalid in [
            current.replace("schema_id:\"cell.input_config\",", ""),
            current.replace("schema_version:1,", ""),
            current.replace("cell.input_config", "cell.explorer_view_state"),
            current.replace("schema_version:1", "schema_version:2"),
        ] {
            assert_ne!(invalid, current);
            assert!(InputConfig::from_ron_str(&invalid).is_err());
        }
        for kind in ["Digital", "Axis1D", "Axis2D", "axis1_d", "axis2_d"] {
            let source = format!(
                "(schema_id:\"cell.input_config\",schema_version:1,contexts:[(name:\"test\",actions:[(name:\"a\",kind:{kind})])])"
            );
            assert!(InputConfig::from_ron_str(&source).is_err(), "{kind}");
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn wrong_input_file_does_not_replace_active_context_or_rewrite_the_file() {
        let mut manager = crate::InputManager::new();
        manager
            .apply_config(InputConfig {
                contexts: vec![ContextConfig::new("kept")],
            })
            .unwrap();
        let path = std::env::temp_dir().join(format!(
            "cell-input-format-{}-{}.ron",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bytes = b"(schema_id:\"cell.input_config\",schema_version:2,contexts:[])";
        std::fs::write(&path, bytes).unwrap();
        assert!(manager.load_config_file(&path).is_err());
        assert!(manager.context("kept").is_some());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        std::fs::remove_file(path).unwrap();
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
        let relative = "app/cell_editor/input/cell_editor.input.ron";
        let config = InputConfig::load_from_file(root.join(relative));
        assert!(config.is_ok(), "{relative}: {config:?}");
    }

    #[test]
    fn parses_and_validates_trigger_configuration() {
        let source = r#"(
            schema_id: "cell.input_config",
            schema_version: 1,
            contexts: [(name: "game", actions: [
                (name: "modifier", bindings: [(type: "keyboard", key: "ShiftLeft")]),
                (name: "hold", triggers: [(type: "hold", duration: 0.5)]),
                (name: "tap", triggers: [(type: "tap", max_duration: 0.2)]),
                (name: "chord", triggers: [(type: "chord", action: "modifier")]),
            ])],
        )"#;
        assert!(InputConfig::from_ron_str(source).is_ok());

        let missing = source.replace("action: \"modifier\"", "action: \"missing\"");
        assert!(matches!(
            InputConfig::from_ron_str(&missing),
            Err(InputConfigError::UnknownChordAction { .. })
        ));

        let cycle = r#"(schema_id:"cell.input_config",schema_version:1,contexts: [(name: "game", actions: [
            (name: "a", triggers: [(type: "chord", action: "b")]),
            (name: "b", triggers: [(type: "chord", action: "a")]),
        ])])"#;
        assert!(matches!(
            InputConfig::from_ron_str(cycle),
            Err(InputConfigError::ChordCycle(_))
        ));
    }

    #[test]
    fn chord_can_reference_an_action_in_another_context() {
        let config = InputConfig::from_ron_str(
            r#"(schema_id:"cell.input_config",schema_version:1,contexts: [
                (name: "modifier", actions: [
                    (name: "aim", bindings: [(type: "keyboard", key: "ShiftLeft")]),
                ]),
                (name: "game", actions: [
                    (name: "shot",
                     triggers: [(type: "chord", action: "aim")],
                     bindings: [(type: "keyboard", key: "KeyE")]),
                ]),
            ])"#,
        )
        .unwrap();
        assert!(crate::InputManager::new().apply_config(config).is_ok());
    }
}
