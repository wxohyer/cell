use crate::{TypeKey, TypedArrayValue, TypedEnumValue, TypedStructValue};
use std::sync::Arc;
/// 运行时值类型枚举。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    Int,
    Float,
    Bool,
    Str,
    Text,
    Color,
    Name,
    Vector,
    Object,
    Handle,
    Resource,
    None,
    Any,
    Typed(TypeKey),
    Bytes,
}

impl ValueType {
    pub fn can_cast_from(&self, from: &ValueType) -> bool {
        if self == from {
            return true;
        }
        if matches!(self, Self::Typed(_) | Self::Bytes)
            || matches!(from, Self::Typed(_) | Self::Bytes)
        {
            return false;
        }
        matches!(
            (self, from),
            (ValueType::Any, _)
                | (_, ValueType::Any)
                | (ValueType::Int, ValueType::Int)
                | (ValueType::Float, ValueType::Float)
                | (ValueType::Bool, ValueType::Bool)
                | (ValueType::Str, ValueType::Str)
                | (ValueType::Text, ValueType::Text)
                | (ValueType::Text, ValueType::Str)
                | (ValueType::Str, ValueType::Text)
                | (ValueType::Str, ValueType::Name)
                | (ValueType::Str, ValueType::Vector | ValueType::Object)
                | (
                    ValueType::Object,
                    ValueType::Handle | ValueType::Resource | ValueType::None
                )
                | (ValueType::Handle | ValueType::Resource, ValueType::None)
                | (ValueType::Color, ValueType::Color)
                | (ValueType::Name, ValueType::Name)
                | (ValueType::Name, ValueType::Str)
                | (ValueType::None, ValueType::None)
                | (ValueType::Float, ValueType::Int)
                | (ValueType::Int, ValueType::Float)
                | (
                    ValueType::Str,
                    ValueType::Int | ValueType::Float | ValueType::Bool
                )
                | (ValueType::None, _)
        )
    }
}

/// Runtime value used by the interpreter.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Text(String),
    Color([f32; 4]),
    Name(String),
    Vector([f64; 3]),
    Object(String),
    Handle(crate::program::RuntimeHandle),
    Resource(crate::program::FrozenResourceRef),
    None,
    Array(Arc<TypedArrayValue>),
    Struct(Arc<TypedStructValue>),
    Enum(Arc<TypedEnumValue>),
    Bytes(crate::BytesLease),
}

impl Value {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    pub fn to_string_lossy(&self) -> String {
        match self {
            Value::Int(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Str(s) => s.clone(),
            Value::Text(text) => text.clone(),
            Value::Color(color) => format!(
                "({:.3}, {:.3}, {:.3}, {:.3})",
                color[0], color[1], color[2], color[3]
            ),
            Value::Name(name) => name.clone(),
            Value::Vector(vector) => {
                format!("({:.3}, {:.3}, {:.3})", vector[0], vector[1], vector[2])
            }
            Value::Object(path) => path.clone(),
            Value::Handle(handle) => format!("{handle:?}"),
            Value::Resource(resource) => format!("{resource:?}"),
            Value::None => "<none>".into(),
            Value::Array(value) => format!("<array: {} items>", value.items().len()),
            Value::Struct(value) => format!("<struct: {} fields>", value.fields().len()),
            Value::Enum(_) => "<enum>".into(),
            Value::Bytes(value) => format!("<bytes: {} bytes>", value.len()),
        }
    }

    pub fn value_type(&self) -> ValueType {
        match self {
            Value::Int(_) => ValueType::Int,
            Value::Float(_) => ValueType::Float,
            Value::Bool(_) => ValueType::Bool,
            Value::Str(_) => ValueType::Str,
            Value::Text(_) => ValueType::Text,
            Value::Color(_) => ValueType::Color,
            Value::Name(_) => ValueType::Name,
            Value::Vector(_) => ValueType::Vector,
            Value::Object(_) => ValueType::Object,
            Value::Handle(_) => ValueType::Handle,
            Value::Resource(_) => ValueType::Resource,
            Value::None => ValueType::None,
            Value::Array(value) => ValueType::Typed(value.ty().clone()),
            Value::Struct(value) => ValueType::Typed(value.ty().clone()),
            Value::Enum(value) => ValueType::Typed(value.ty().clone()),
            Value::Bytes(_) => ValueType::Bytes,
        }
    }

    pub fn cast_to(&self, target: &ValueType) -> Option<Value> {
        if matches!(self.value_type(), ValueType::Typed(_) | ValueType::Bytes) {
            return (*target == self.value_type()).then(|| self.clone());
        }
        match target {
            ValueType::Typed(_) | ValueType::Bytes => None,
            ValueType::Any => Some(self.clone()),
            ValueType::Int => match self {
                Value::Int(i) => Some(Value::Int(*i)),
                Value::Float(f) => Some(Value::Int(*f as i64)),
                Value::Bool(b) => Some(Value::Int(if *b { 1 } else { 0 })),
                _ => None,
            },
            ValueType::Float => match self {
                Value::Int(i) => Some(Value::Float(*i as f64)),
                Value::Float(f) => Some(Value::Float(*f)),
                _ => None,
            },
            ValueType::Bool => match self {
                Value::Bool(b) => Some(Value::Bool(*b)),
                Value::Int(i) => Some(Value::Bool(*i != 0)),
                Value::Float(f) => Some(Value::Bool(*f != 0.0)),
                _ => None,
            },
            ValueType::Str => Some(Value::Str(self.to_string_lossy())),
            ValueType::Text => match self {
                Value::Text(text) | Value::Str(text) => Some(Value::Text(text.clone())),
                _ => None,
            },
            ValueType::Color => match self {
                Value::Color(color) => Some(Value::Color(*color)),
                _ => None,
            },
            ValueType::Name => match self {
                Value::Name(name) => Some(Value::Name(name.clone())),
                Value::Str(value) => Some(Value::Name(value.clone())),
                _ => None,
            },
            ValueType::Vector => match self {
                Value::Vector(vector) => Some(Value::Vector(*vector)),
                _ => None,
            },
            ValueType::Object => match self {
                Value::Object(path) => Some(Value::Object(path.clone())),
                Value::Handle(handle) => Some(Value::Handle(*handle)),
                Value::Resource(resource) => Some(Value::Resource(*resource)),
                Value::None => Some(Value::None),
                _ => None,
            },
            ValueType::Handle => match self {
                Value::Handle(handle) => Some(Value::Handle(*handle)),
                Value::None => Some(Value::None),
                _ => None,
            },
            ValueType::Resource => match self {
                Value::Resource(resource) => Some(Value::Resource(*resource)),
                Value::None => Some(Value::None),
                _ => None,
            },
            ValueType::None => Some(Value::None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_vector_and_object_values_preserve_their_types() {
        assert_eq!(Value::Text("HUD".into()).value_type(), ValueType::Text);
        assert_eq!(
            Value::Vector([1.0, 2.0, 3.0]).to_string_lossy(),
            "(1.000, 2.000, 3.000)"
        );
        assert_eq!(
            Value::Object("/Game/Player".into()).cast_to(&ValueType::Str),
            Some(Value::Str("/Game/Player".into()))
        );
    }

    #[test]
    fn string_and_text_convert_for_display_nodes() {
        assert_eq!(
            Value::Text("Localized".into()).cast_to(&ValueType::Str),
            Some(Value::Str("Localized".into()))
        );
        assert_eq!(
            Value::Str("Localized".into()).cast_to(&ValueType::Text),
            Some(Value::Text("Localized".into()))
        );
    }
}
