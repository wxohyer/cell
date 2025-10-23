use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;
use thiserror::Error;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use crate::action::{ActionId, ActionKind};
use crate::binding::BindingDefinition;

/// 输入配置错误枚举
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

/// 输入配置结构体
#[derive(Clone, Debug, Deserialize)]
pub struct InputConfig {
    #[serde(default)]
    pub contexts: Vec<ContextConfig>,
}

/// 输入上下文配置结构体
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

/// 输入动作配置结构体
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

/// 输入绑定配置结构体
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

/// 输入配置实现
impl InputConfig {
    /// 从读取器中创建输入配置
    pub fn from_reader(mut reader: impl Read) -> Result<Self, InputConfigError> {
        let mut buf = String::new();
        reader.read_to_string(&mut buf)?;
        Self::from_ron_str(&buf)
    }
    /// 从 RON 字符串中创建输入配置
    pub fn from_ron_str(src: &str) -> Result<Self, InputConfigError> {
        Ok(ron::from_str::<InputConfig>(src)?)
    }
    /// 从文件中加载输入配置
    pub fn load_from_file(path: impl AsRef<Path>) -> Result<Self, InputConfigError> {
        let file = File::open(path)?;
        Self::from_reader(file)
    }
}
/// 上下文配置实现
impl ContextConfig {
    pub fn action_configs(&self) -> impl Iterator<Item = &ActionConfig> {
        self.actions.iter()
    }
}
/// 动作配置实现
impl ActionConfig {
    pub fn id(&self) -> ActionId {
        ActionId::from(self.name.as_str())
    }
}
/// 绑定配置实现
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
            BindingConfig::TouchpadPinch { sensitivity } => Ok(BindingDefinition::TouchpadPinch {
                sensitivity: *sensitivity,
            }),
            BindingConfig::TouchpadRotate { sensitivity } => {
                Ok(BindingDefinition::TouchpadRotate {
                    sensitivity: *sensitivity,
                })
            }
            BindingConfig::TouchpadSwipe { sensitivity } => Ok(BindingDefinition::TouchpadSwipe {
                sensitivity: *sensitivity,
            }),
        }
    }
}

/// 从字符串中解析按键代码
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
/// 从字符串中解析鼠标按键  
fn parse_mouse_button(name: &str) -> Option<MouseButton> {
    Some(match name {
        "Left" => MouseButton::Left,
        "Right" => MouseButton::Right,
        "Middle" => MouseButton::Middle,
        _other => return None,
    })
}
/// 默认缩放值
const fn default_scale() -> f32 {
    1.0
}
/// 默认灵敏度
const fn default_sensitivity() -> f32 {
    1.0
}
/// 默认启用状态
const fn default_enabled() -> bool {
    true
}
