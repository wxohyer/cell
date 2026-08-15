use std::fmt;

use serde::{Deserialize, Serialize};

use super::ControlError;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValueKind {
    Bool,
    Integer,
    Float,
    Text,
}

impl fmt::Display for ValueKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bool => "bool",
            Self::Integer => "integer",
            Self::Float => "float",
            Self::Text => "text",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlValue {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
}

impl ControlValue {
    pub fn kind(&self) -> ValueKind {
        match self {
            Self::Bool(_) => ValueKind::Bool,
            Self::Integer(_) => ValueKind::Integer,
            Self::Float(_) => ValueKind::Float,
            Self::Text(_) => ValueKind::Text,
        }
    }

    pub fn parse_as(kind: ValueKind, raw: &str) -> Result<Self, ControlError> {
        let invalid = || ControlError::InvalidValue {
            expected: kind,
            value: raw.to_owned(),
        };

        match kind {
            ValueKind::Bool => match raw.to_ascii_lowercase().as_str() {
                "true" | "on" | "yes" | "1" => Ok(Self::Bool(true)),
                "false" | "off" | "no" | "0" => Ok(Self::Bool(false)),
                _ => Err(invalid()),
            },
            ValueKind::Integer => raw.parse().map(Self::Integer).map_err(|_| invalid()),
            ValueKind::Float => {
                let value: f64 = raw.parse().map_err(|_| invalid())?;
                if value.is_finite() {
                    Ok(Self::Float(value))
                } else {
                    Err(invalid())
                }
            }
            ValueKind::Text => Ok(Self::Text(raw.to_owned())),
        }
    }

    pub fn display_text(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::Integer(value) => value.to_string(),
            Self::Float(value) => value.to_string(),
            Self::Text(value) => value.clone(),
        }
    }
}

impl From<bool> for ControlValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for ControlValue {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<f64> for ControlValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<String> for ControlValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for ControlValue {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ValueConstraints {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub choices: Vec<String>,
    pub max_text_len: Option<usize>,
}

impl ValueConstraints {
    pub fn numeric_range(min: f64, max: f64) -> Self {
        Self {
            min: Some(min),
            max: Some(max),
            ..Self::default()
        }
    }

    pub fn choices(values: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            choices: values.into_iter().map(Into::into).collect(),
            ..Self::default()
        }
    }

    pub fn validate(&self, value: &ControlValue) -> Result<(), ControlError> {
        if let ControlValue::Float(value) = value
            && !value.is_finite()
        {
            return Err(ControlError::ConstraintViolation(
                "floating-point values must be finite".to_owned(),
            ));
        }
        let numeric = match value {
            ControlValue::Integer(value) => Some(*value as f64),
            ControlValue::Float(value) => Some(*value),
            _ => None,
        };

        if let (Some(min), Some(value)) = (self.min, numeric)
            && value < min
        {
            return Err(ControlError::ConstraintViolation(format!(
                "value {value} is below minimum {min}"
            )));
        }
        if let (Some(max), Some(value)) = (self.max, numeric)
            && value > max
        {
            return Err(ControlError::ConstraintViolation(format!(
                "value {value} is above maximum {max}"
            )));
        }

        if !self.choices.is_empty() {
            let ControlValue::Text(value) = value else {
                return Err(ControlError::ConstraintViolation(
                    "choice constraints require a text value".to_owned(),
                ));
            };
            if !self.choices.iter().any(|choice| choice == value) {
                return Err(ControlError::ConstraintViolation(format!(
                    "`{value}` is not one of: {}",
                    self.choices.join(", ")
                )));
            }
        }

        if let (Some(max_len), ControlValue::Text(value)) = (self.max_text_len, value)
            && value.chars().count() > max_len
        {
            return Err(ControlError::ConstraintViolation(format!(
                "text exceeds maximum length {max_len}"
            )));
        }

        Ok(())
    }
}
