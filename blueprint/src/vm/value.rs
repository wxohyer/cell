//! 16 字节紧凑虚拟机寄存器值（`VmVal`）。
//!
//! 相比公开 `Value`（160 字节），`VmVal` 将所有大型/冷变体统一放入 8 字节瘦指针 `Arc<VmHeapVal>`，
//! 使标量（`Int`/`Float`/`Bool`/`None`）零堆分配、零 `Arc` 计数，同时大幅提高 CPU 缓存命中率。

use crate::program::{FrozenResourceRef, RuntimeHandle};
use crate::{BytesLease, TypedArrayValue, TypedEnumValue, TypedStructValue, Value, ValueType};
use std::sync::Arc;

/// 虚拟机内部冷/大值堆对象，寄存器间传递仅递增引用计数，避免深拷贝。
#[derive(Debug, PartialEq)]
pub(crate) enum VmHeapVal {
    Str(String),
    Text(String),
    Name(String),
    Object(String),
    Color([f32; 4]),
    Vector([f64; 3]),
    Handle(RuntimeHandle),
    Resource(FrozenResourceRef),
    Bytes(BytesLease),
}

/// 16 字节紧凑寄存器值（Desktop 64 位与 `wasm32` 均严格占 16 字节，无 `unsafe`）。
#[derive(Clone, Debug)]
pub(crate) enum VmVal {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Array(Arc<TypedArrayValue>),
    Struct(Arc<TypedStructValue>),
    Enum(Arc<TypedEnumValue>),
    Heap(Arc<VmHeapVal>),
}

const _: () = assert!(std::mem::size_of::<VmVal>() == 16);

impl PartialEq for VmVal {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int(a), Self::Int(b)) => a == b,
            (Self::Float(a), Self::Float(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => a == b,
            (Self::Struct(a), Self::Struct(b)) => a == b,
            (Self::Enum(a), Self::Enum(b)) => a == b,
            (Self::Heap(a), Self::Heap(b)) => match (a.as_ref(), b.as_ref()) {
                // Vector 与 Color 含浮点元素（可能含 NaN），禁止按 Arc 指针短路以免相等性依赖共享关系。
                (VmHeapVal::Vector(x), VmHeapVal::Vector(y)) => x == y,
                (VmHeapVal::Color(x), VmHeapVal::Color(y)) => x == y,
                _ => Arc::ptr_eq(a, b) || a == b,
            },
            _ => false,
        }
    }
}

impl VmVal {
    /// 判断是否为内联标量（无堆引用、无需 Drop 释放）。
    #[inline]
    pub(crate) fn is_inline(&self) -> bool {
        matches!(
            self,
            Self::None | Self::Bool(_) | Self::Int(_) | Self::Float(_)
        )
    }

    /// 构造字符串值。
    #[inline]
    pub(crate) fn str(s: String) -> Self {
        Self::Heap(Arc::new(VmHeapVal::Str(s)))
    }

    /// 构造向量值。
    #[inline]
    pub(crate) fn vector(v: [f64; 3]) -> Self {
        Self::Heap(Arc::new(VmHeapVal::Vector(v)))
    }

    /// 从公开 `Value` 转换进入虚拟机寄存器空间。
    #[inline]
    pub(crate) fn from_value(value: Value) -> Self {
        match value {
            Value::None => Self::None,
            Value::Bool(b) => Self::Bool(b),
            Value::Int(i) => Self::Int(i),
            Value::Float(f) => Self::Float(f),
            Value::Array(a) => Self::Array(a),
            Value::Struct(s) => Self::Struct(s),
            Value::Enum(e) => Self::Enum(e),
            Value::Str(s) => Self::Heap(Arc::new(VmHeapVal::Str(s))),
            Value::Text(t) => Self::Heap(Arc::new(VmHeapVal::Text(t))),
            Value::Name(n) => Self::Heap(Arc::new(VmHeapVal::Name(n))),
            Value::Object(o) => Self::Heap(Arc::new(VmHeapVal::Object(o))),
            Value::Color(c) => Self::Heap(Arc::new(VmHeapVal::Color(c))),
            Value::Vector(v) => Self::Heap(Arc::new(VmHeapVal::Vector(v))),
            Value::Handle(h) => Self::Heap(Arc::new(VmHeapVal::Handle(h))),
            Value::Resource(r) => Self::Heap(Arc::new(VmHeapVal::Resource(r))),
            Value::Bytes(b) => Self::Heap(Arc::new(VmHeapVal::Bytes(b))),
        }
    }

    /// 在宿主/返回边界将寄存器值转换为公开 `Value`。
    #[inline]
    pub(crate) fn to_value(self) -> Value {
        match self {
            Self::None => Value::None,
            Self::Bool(b) => Value::Bool(b),
            Self::Int(i) => Value::Int(i),
            Self::Float(f) => Value::Float(f),
            Self::Array(a) => Value::Array(a),
            Self::Struct(s) => Value::Struct(s),
            Self::Enum(e) => Value::Enum(e),
            Self::Heap(h) => match Arc::try_unwrap(h) {
                Ok(owned) => match owned {
                    VmHeapVal::Str(s) => Value::Str(s),
                    VmHeapVal::Text(t) => Value::Text(t),
                    VmHeapVal::Name(n) => Value::Name(n),
                    VmHeapVal::Object(o) => Value::Object(o),
                    VmHeapVal::Color(c) => Value::Color(c),
                    VmHeapVal::Vector(v) => Value::Vector(v),
                    VmHeapVal::Handle(handle) => Value::Handle(handle),
                    VmHeapVal::Resource(res) => Value::Resource(res),
                    VmHeapVal::Bytes(bytes) => Value::Bytes(bytes),
                },
                Err(shared) => match shared.as_ref() {
                    VmHeapVal::Str(s) => Value::Str(s.clone()),
                    VmHeapVal::Text(t) => Value::Text(t.clone()),
                    VmHeapVal::Name(n) => Value::Name(n.clone()),
                    VmHeapVal::Object(o) => Value::Object(o.clone()),
                    VmHeapVal::Color(c) => Value::Color(*c),
                    VmHeapVal::Vector(v) => Value::Vector(*v),
                    VmHeapVal::Handle(handle) => Value::Handle(*handle),
                    VmHeapVal::Resource(res) => Value::Resource(*res),
                    VmHeapVal::Bytes(bytes) => Value::Bytes(bytes.clone()),
                },
            },
        }
    }

    /// 借用转换为公开 `Value`（直接借用内部堆对象克隆，避免多余的 `Arc` 计数增减与失败解包）。
    #[inline]
    pub(crate) fn to_value_cloned(&self) -> Value {
        match self {
            Self::None => Value::None,
            Self::Bool(b) => Value::Bool(*b),
            Self::Int(i) => Value::Int(*i),
            Self::Float(f) => Value::Float(*f),
            Self::Array(a) => Value::Array(Arc::clone(a)),
            Self::Struct(s) => Value::Struct(Arc::clone(s)),
            Self::Enum(e) => Value::Enum(Arc::clone(e)),
            Self::Heap(shared) => match shared.as_ref() {
                VmHeapVal::Str(s) => Value::Str(s.clone()),
                VmHeapVal::Text(t) => Value::Text(t.clone()),
                VmHeapVal::Name(n) => Value::Name(n.clone()),
                VmHeapVal::Object(o) => Value::Object(o.clone()),
                VmHeapVal::Color(c) => Value::Color(*c),
                VmHeapVal::Vector(v) => Value::Vector(*v),
                VmHeapVal::Handle(handle) => Value::Handle(*handle),
                VmHeapVal::Resource(res) => Value::Resource(*res),
                VmHeapVal::Bytes(bytes) => Value::Bytes(bytes.clone()),
            },
        }
    }

    /// 若当前寄存器保存字符串类值，直接借用其 `&str`（供 `FormatText` 零复制读取）。
    #[inline]
    pub(crate) fn as_str_ref(&self) -> Option<&str> {
        match self {
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(s)
                | VmHeapVal::Text(s)
                | VmHeapVal::Name(s)
                | VmHeapVal::Object(s) => Some(s.as_str()),
                _ => None,
            },
            _ => None,
        }
    }

    /// 以零克隆借用方式计算与 `controlled_value::preflight_children` 一致的单子项访问成本，
    /// 供受控集合算子在执行任何元素克隆前完成预算预检与收费。
    #[inline]
    pub(crate) fn visit_cost(&self) -> crate::ValueVisitCost {
        match self {
            Self::Array(a) => a.cost(),
            Self::Struct(s) => s.cost(),
            Self::Enum(e) => e.cost(),
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(s)
                | VmHeapVal::Text(s)
                | VmHeapVal::Name(s)
                | VmHeapVal::Object(s) => crate::ValueVisitCost {
                    bytes: std::mem::size_of::<Value>().saturating_add(s.len()),
                    logical_bytes: 0,
                    nodes: 1,
                    depth: 1,
                },
                VmHeapVal::Bytes(b) => crate::ValueVisitCost {
                    bytes: std::mem::size_of::<Value>(),
                    logical_bytes: b.len(),
                    nodes: 1,
                    depth: 1,
                },
                VmHeapVal::Color(_)
                | VmHeapVal::Vector(_)
                | VmHeapVal::Handle(_)
                | VmHeapVal::Resource(_) => crate::ValueVisitCost {
                    bytes: std::mem::size_of::<Value>(),
                    logical_bytes: 0,
                    nodes: 1,
                    depth: 1,
                },
            },
            Self::None | Self::Bool(_) | Self::Int(_) | Self::Float(_) => crate::ValueVisitCost {
                bytes: std::mem::size_of::<Value>(),
                logical_bytes: 0,
                nodes: 1,
                depth: 1,
            },
        }
    }

    #[inline]
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(i) => Some(*i),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(i) => Some(*i as f64),
            Self::Float(f) => Some(*f),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(i) => Some(*i != 0),
            Self::Float(f) => Some(*f != 0.0),
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn as_vector(&self) -> Option<[f64; 3]> {
        match self {
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Vector(v) => Some(*v),
                _ => None,
            },
            _ => None,
        }
    }

    #[inline]
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(s) => Some(s.as_str()),
                _ => None,
            },
            _ => None,
        }
    }

    /// 获取对应的公开 `ValueType`。
    pub(crate) fn value_type(&self) -> ValueType {
        match self {
            Self::None => ValueType::None,
            Self::Bool(_) => ValueType::Bool,
            Self::Int(_) => ValueType::Int,
            Self::Float(_) => ValueType::Float,
            Self::Array(a) => ValueType::Typed(a.ty().clone()),
            Self::Struct(s) => ValueType::Typed(s.ty().clone()),
            Self::Enum(e) => ValueType::Typed(e.ty().clone()),
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(_) => ValueType::Str,
                VmHeapVal::Text(_) => ValueType::Text,
                VmHeapVal::Name(_) => ValueType::Name,
                VmHeapVal::Object(_) => ValueType::Object,
                VmHeapVal::Color(_) => ValueType::Color,
                VmHeapVal::Vector(_) => ValueType::Vector,
                VmHeapVal::Handle(_) => ValueType::Handle,
                VmHeapVal::Resource(_) => ValueType::Resource,
                VmHeapVal::Bytes(_) => ValueType::Bytes,
            },
        }
    }

    /// 宽松转字符串，语义与 `Value::to_string_lossy` 完全一致。
    pub(crate) fn to_string_lossy(&self) -> String {
        match self {
            Self::Int(i) => i.to_string(),
            Self::Float(f) => f.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::None => "<none>".into(),
            Self::Array(a) => format!("<array: {} items>", a.items().len()),
            Self::Struct(s) => format!("<struct: {} fields>", s.fields().len()),
            Self::Enum(_) => "<enum>".into(),
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(s)
                | VmHeapVal::Text(s)
                | VmHeapVal::Name(s)
                | VmHeapVal::Object(s) => s.clone(),
                VmHeapVal::Color(c) => {
                    format!("({:.3}, {:.3}, {:.3}, {:.3})", c[0], c[1], c[2], c[3])
                }
                VmHeapVal::Vector(v) => format!("({:.3}, {:.3}, {:.3})", v[0], v[1], v[2]),
                VmHeapVal::Handle(handle) => format!("{handle:?}"),
                VmHeapVal::Resource(res) => format!("{res:?}"),
                VmHeapVal::Bytes(b) => format!("<bytes: {} bytes>", b.len()),
            },
        }
    }

    /// 运行期类型转换，语义与 `Value::cast_to` 完全一致。
    pub(crate) fn cast_to(&self, target: &ValueType) -> Option<Self> {
        let actual = self.value_type();
        if matches!(actual, ValueType::Typed(_) | ValueType::Bytes) {
            return (*target == actual).then(|| self.clone());
        }
        match target {
            ValueType::Typed(_) | ValueType::Bytes => None,
            ValueType::Any => Some(self.clone()),
            ValueType::Int => match self {
                Self::Int(i) => Some(Self::Int(*i)),
                Self::Float(f) => Some(Self::Int(*f as i64)),
                Self::Bool(b) => Some(Self::Int(if *b { 1 } else { 0 })),
                _ => None,
            },
            ValueType::Float => match self {
                Self::Int(i) => Some(Self::Float(*i as f64)),
                Self::Float(f) => Some(Self::Float(*f)),
                _ => None,
            },
            ValueType::Bool => self.as_bool().map(Self::Bool),
            ValueType::Str if matches!(self, Self::Heap(h) if matches!(h.as_ref(), VmHeapVal::Str(_))) => {
                Some(self.clone())
            }
            ValueType::Str => Some(Self::str(self.to_string_lossy())),
            ValueType::Text => match self {
                Self::Heap(h) => match h.as_ref() {
                    VmHeapVal::Text(_) => Some(self.clone()),
                    VmHeapVal::Str(s) => Some(Self::Heap(Arc::new(VmHeapVal::Text(s.clone())))),
                    _ => None,
                },
                _ => None,
            },
            ValueType::Name => match self {
                Self::Heap(h) => match h.as_ref() {
                    VmHeapVal::Name(_) => Some(self.clone()),
                    VmHeapVal::Str(s) => Some(Self::Heap(Arc::new(VmHeapVal::Name(s.clone())))),
                    _ => None,
                },
                _ => None,
            },
            ValueType::Color => {
                matches!(self, Self::Heap(h) if matches!(h.as_ref(), VmHeapVal::Color(_)))
                    .then(|| self.clone())
            }
            ValueType::Vector => {
                matches!(self, Self::Heap(h) if matches!(h.as_ref(), VmHeapVal::Vector(_)))
                    .then(|| self.clone())
            }
            ValueType::Object => match self {
                Self::None => Some(Self::None),
                Self::Heap(h)
                    if matches!(
                        h.as_ref(),
                        VmHeapVal::Object(_) | VmHeapVal::Handle(_) | VmHeapVal::Resource(_)
                    ) =>
                {
                    Some(self.clone())
                }
                _ => None,
            },
            ValueType::Handle => match self {
                Self::None => Some(Self::None),
                Self::Heap(h) if matches!(h.as_ref(), VmHeapVal::Handle(_)) => Some(self.clone()),
                _ => None,
            },
            ValueType::Resource => match self {
                Self::None => Some(Self::None),
                Self::Heap(h) if matches!(h.as_ref(), VmHeapVal::Resource(_)) => Some(self.clone()),
                _ => None,
            },
            ValueType::None => Some(Self::None),
        }
    }

    /// 逻辑字节大小估算，与 `run_support::value_bytes` 保持一致。
    #[inline]
    pub(crate) fn byte_size(&self) -> usize {
        match self {
            Self::None | Self::Bool(_) | Self::Int(_) | Self::Float(_) => {
                std::mem::size_of::<Value>()
            }
            Self::Array(a) => a.cost().bytes,
            Self::Struct(s) => s.cost().bytes,
            Self::Enum(e) => e.cost().bytes,
            Self::Heap(h) => match h.as_ref() {
                VmHeapVal::Str(s)
                | VmHeapVal::Text(s)
                | VmHeapVal::Name(s)
                | VmHeapVal::Object(s) => s.len(),
                // `Bytes` 载荷走独立的 8 MiB `BytesLease` / `check_bytes_lengths` 通道，
                // 此处按 `run_support::value_bytes` 保持仅计入控制头大小，严禁重复计费。
                VmHeapVal::Bytes(_) => std::mem::size_of::<Value>(),
                _ => std::mem::size_of::<Value>(),
            },
        }
    }
}
