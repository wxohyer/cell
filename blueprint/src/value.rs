/// 运行时值类型枚举。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ValueType {
    Int,
    Float,
    Bool,
    Str,
    None,
    Any,
}

impl ValueType {
    pub fn can_cast_from(self, from: ValueType) -> bool {
        matches!(
            (self, from),
            (ValueType::Any, _)
                | (_, ValueType::Any)
                | (ValueType::Int, ValueType::Int)
                | (ValueType::Float, ValueType::Float)
                | (ValueType::Bool, ValueType::Bool)
                | (ValueType::Str, ValueType::Str)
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
    None,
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
            Value::None => "<none>".into(),
        }
    }

    pub fn value_type(&self) -> ValueType {
        match self {
            Value::Int(_) => ValueType::Int,
            Value::Float(_) => ValueType::Float,
            Value::Bool(_) => ValueType::Bool,
            Value::Str(_) => ValueType::Str,
            Value::None => ValueType::None,
        }
    }

    pub fn cast_to(&self, target: ValueType) -> Option<Value> {
        match target {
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
            ValueType::None => Some(Value::None),
        }
    }
}
