use std::borrow::Borrow;
use std::fmt;
use std::sync::Arc;

use math::Vec2;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ActionId(Arc<str>);

impl ActionId {
    pub fn new(name: impl Into<Arc<str>>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for ActionId {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for ActionId {
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

impl From<&str> for ActionId {
    fn from(value: &str) -> Self {
        Self::new(Arc::<str>::from(value))
    }
}

impl From<String> for ActionId {
    fn from(value: String) -> Self {
        Self::new(Arc::<str>::from(value.into_boxed_str()))
    }
}

impl fmt::Display for ActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_str().fmt(f)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionKind {
    #[serde(rename = "digital", alias = "Digital")]
    Digital,
    #[serde(rename = "axis1d", alias = "axis1_d", alias = "Axis1D")]
    Axis1D,
    #[serde(rename = "axis2d", alias = "axis2_d", alias = "Axis2D")]
    Axis2D,
}

impl Default for ActionKind {
    fn default() -> Self {
        Self::Digital
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ActionValue {
    Bool(bool),
    Axis1D(f32),
    Axis2D(Vec2),
}

impl ActionValue {
    pub fn zero(kind: ActionKind) -> Self {
        match kind {
            ActionKind::Digital => Self::Bool(false),
            ActionKind::Axis1D => Self::Axis1D(0.0),
            ActionKind::Axis2D => Self::Axis2D(Vec2::ZERO),
        }
    }

    pub const fn kind(self) -> ActionKind {
        match self {
            Self::Bool(_) => ActionKind::Digital,
            Self::Axis1D(_) => ActionKind::Axis1D,
            Self::Axis2D(_) => ActionKind::Axis2D,
        }
    }

    pub fn is_active(self, kind: ActionKind) -> bool {
        match (self, kind) {
            (Self::Bool(value), ActionKind::Digital) => value,
            (Self::Axis1D(value), ActionKind::Axis1D) => value.abs() > f32::EPSILON,
            (Self::Axis2D(value), ActionKind::Axis2D) => value.length_squared() > 1.0e-6,
            _ => false,
        }
    }

    pub fn as_bool(self) -> bool {
        match self {
            Self::Bool(value) => value,
            Self::Axis1D(value) => value > 0.5,
            Self::Axis2D(value) => value.length_squared() > 1.0e-6,
        }
    }

    pub fn axis1d(self) -> f32 {
        match self {
            Self::Axis1D(value) => value,
            Self::Bool(value) => {
                if value {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Axis2D(value) => value.x,
        }
    }

    pub fn axis2d(self) -> Vec2 {
        match self {
            Self::Axis2D(value) => value,
            Self::Axis1D(value) => Vec2::new(value, 0.0),
            Self::Bool(value) => {
                if value {
                    Vec2::new(1.0, 0.0)
                } else {
                    Vec2::ZERO
                }
            }
        }
    }

    pub fn has_significant_change(self, other: Self, kind: ActionKind) -> bool {
        match (self, other, kind) {
            (Self::Bool(a), Self::Bool(b), ActionKind::Digital) => a != b,
            (Self::Axis1D(a), Self::Axis1D(b), ActionKind::Axis1D) => (a - b).abs() > 1.0e-4,
            (Self::Axis2D(a), Self::Axis2D(b), ActionKind::Axis2D) => {
                (a - b).length_squared() > 1.0e-6
            }
            _ => true,
        }
    }
}

impl Default for ActionValue {
    fn default() -> Self {
        Self::Bool(false)
    }
}

/// 简单值驱动 Action 的逐帧生命周期。
///
/// 该状态描述的是数值是否越过激活阈值，并不等同于 UE Enhanced Input
/// 中可组合的 Trigger 状态机。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActionPhase {
    #[default]
    Idle,
    Started,
    Ongoing,
    Completed,
}

#[derive(Clone, Debug)]
pub struct InputActionSnapshot {
    pub id: ActionId,
    pub kind: ActionKind,
    pub value: ActionValue,
    /// 当前值是否处于激活状态。
    pub triggered: bool,
    /// 本帧是否从未激活变为激活。
    pub just_triggered: bool,
    /// 本帧是否从激活变为未激活。
    pub just_released: bool,
}

impl InputActionSnapshot {
    pub fn phase(&self) -> ActionPhase {
        if self.just_released {
            ActionPhase::Completed
        } else if self.just_triggered {
            ActionPhase::Started
        } else if self.triggered {
            ActionPhase::Ongoing
        } else {
            ActionPhase::Idle
        }
    }

    pub fn is_active(&self) -> bool {
        self.triggered
    }

    pub fn is_triggered(&self) -> bool {
        self.triggered
    }

    pub fn value(&self) -> ActionValue {
        self.value
    }
}
