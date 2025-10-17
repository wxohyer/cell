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
}

#[derive(Clone, Debug, Deserialize)]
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
}

impl InputConfig {
    pub fn from_reader(mut reader: impl Read) -> Result<Self, InputConfigError> {
        let mut buf = String::new();
        reader.read_to_string(&mut buf)?;
        Self::from_ron_str(&buf)
    }

    pub fn from_ron_str(src: &str) -> Result<Self, InputConfigError> {
        Ok(ron::from_str::<InputConfig>(src)?)
    }

    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, InputConfigError> {
        let file = File::open(path)?;
        Self::from_reader(file)
    }
}

impl ContextConfig {
    pub fn action_configs(&self) -> impl Iterator<Item = &ActionConfig> {
        self.actions.iter()
    }
}

impl ActionConfig {
    pub fn id(&self) -> ActionId {
        ActionId::from(self.name.as_str())
    }
}

impl BindingConfig {
    pub fn to_definition(&self) -> Result<BindingDefinition, InputConfigError> {
        match self {
            BindingConfig::Keyboard { key, scale } => {
                let key_code =
                    parse_key_code(key).ok_or_else(|| InputConfigError::UnknownKey(key.clone()))?;
                Ok(BindingDefinition::Keyboard {
                    key: key_code,
                    scale: *scale,
                })
            }
            BindingConfig::MouseButton { button } => {
                let button = parse_mouse_button(button)
                    .ok_or_else(|| InputConfigError::UnknownMouseButton(button.clone()))?;
                Ok(BindingDefinition::MouseButton { button })
            }
            BindingConfig::MouseWheel { scale } => {
                Ok(BindingDefinition::MouseWheel { scale: *scale })
            }
            BindingConfig::PointerDelta {
                button,
                sensitivity,
            } => {
                let button = if let Some(name) = button {
                    Some(
                        parse_mouse_button(name)
                            .ok_or_else(|| InputConfigError::UnknownMouseButton(name.clone()))?,
                    )
                } else {
                    None
                };
                Ok(BindingDefinition::PointerDelta {
                    sensitivity: *sensitivity,
                    button,
                })
            }
        }
    }
}

fn parse_key_code(name: &str) -> Option<KeyCode> {
    use KeyCode::*;
    Some(match name {
        "KeyW" => KeyW,
        "KeyA" => KeyA,
        "KeyS" => KeyS,
        "KeyD" => KeyD,
        "KeyQ" => KeyQ,
        "KeyE" => KeyE,
        "Space" => Space,
        "ShiftLeft" => ShiftLeft,
        "ShiftRight" => ShiftRight,
        "Escape" => Escape,
        "ArrowUp" => ArrowUp,
        "ArrowDown" => ArrowDown,
        "ArrowLeft" => ArrowLeft,
        "ArrowRight" => ArrowRight,
        _other => return None,
    })
}

fn parse_mouse_button(name: &str) -> Option<MouseButton> {
    Some(match name {
        "Left" => MouseButton::Left,
        "Right" => MouseButton::Right,
        "Middle" => MouseButton::Middle,
        _other => return None,
    })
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
