//! Borrowed access to the current SemanticValue argument codec. The wire form
//! is read only for reservation; the ordinary typed decoder still owns strict
//! request/identity validation before an author mutation is accepted.
use super::*;
use cell_semantics::SemanticValueKind;
#[derive(Clone, Copy)]
pub(super) enum SignatureArgument<'a> {
    Typed(&'a SemanticValue),
    Wire(&'a serde_json::Value),
    Plain(&'a serde_json::Value),
}
fn field<'a>(
    value: &'a serde_json::Value,
    name: &str,
    index: usize,
) -> Option<&'a serde_json::Value> {
    value.get(name).or_else(|| value.as_array()?.get(index))
}
impl<'a> SignatureArgument<'a> {
    pub(super) fn is_plain(self) -> bool {
        matches!(self, Self::Plain(_))
    }
    pub(super) fn kind(self) -> Option<SemanticValueKind> {
        match self {
            Self::Typed(value) => Some(value.kind()),
            Self::Plain(value) => Some(match value {
                serde_json::Value::Null => SemanticValueKind::Null,
                serde_json::Value::Bool(_) => SemanticValueKind::Bool,
                serde_json::Value::Number(n) if n.as_i64().is_some() => SemanticValueKind::Integer,
                serde_json::Value::Number(_) => SemanticValueKind::Number,
                serde_json::Value::String(_) => SemanticValueKind::Text,
                serde_json::Value::Array(_) => SemanticValueKind::List,
                serde_json::Value::Object(_) => SemanticValueKind::Object,
            }),
            Self::Wire(value) => Some(match field(value, "kind", 0)?.as_str()? {
                "null" => SemanticValueKind::Null,
                "boolean" => SemanticValueKind::Bool,
                "integer" => SemanticValueKind::Integer,
                "number" => SemanticValueKind::Number,
                "text" => SemanticValueKind::Text,
                "list" => SemanticValueKind::List,
                "object" => SemanticValueKind::Object,
                "reference" => SemanticValueKind::Reference,
                _ => return None,
            }),
        }
    }
    fn content(self) -> Option<&'a serde_json::Value> {
        match self {
            Self::Wire(value) => field(value, "value", 1),
            _ => None,
        }
    }
    pub(super) fn is_null(self) -> bool {
        self.kind() == Some(SemanticValueKind::Null)
    }
    pub(super) fn text(self) -> Option<&'a str> {
        match self {
            Self::Plain(value) => value.as_str(),
            Self::Typed(SemanticValue::Text(value)) => Some(value),
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Text) => {
                self.content()?.as_str()
            }
            _ => None,
        }
    }
    pub(super) fn integer(self) -> Option<i64> {
        match self {
            Self::Plain(value) => value.as_i64(),
            Self::Typed(SemanticValue::Integer(value)) => Some(*value),
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Integer) => {
                self.content()?.as_i64()
            }
            _ => None,
        }
    }
    pub(super) fn number(self) -> Option<f64> {
        match self {
            Self::Plain(value) => value.as_f64(),
            Self::Typed(SemanticValue::Number(value)) => Some(*value),
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Number) => {
                self.content()?.as_f64()
            }
            _ => None,
        }
    }
    pub(super) fn boolean(self) -> Option<bool> {
        match self {
            Self::Plain(value) => value.as_bool(),
            Self::Typed(SemanticValue::Bool(value)) => Some(*value),
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Bool) => {
                self.content()?.as_bool()
            }
            _ => None,
        }
    }
    pub(super) fn reference_path(self) -> Option<&'a str> {
        match self {
            Self::Typed(SemanticValue::Reference(reference)) => match &reference.identity {
                SemanticIdentity::DocumentPath { path, .. } => Some(path.as_str()),
                _ => None,
            },
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Reference) => {
                let identity = field(self.content()?, "identity", 1)?;
                if field(identity, "identity", 0)?.as_str()? != "document_path" {
                    return None;
                }
                field(identity, "path", 2)?.as_str()
            }
            _ => None,
        }
    }
    pub(super) fn fields(self) -> Option<ArgumentFields<'a>> {
        match self {
            Self::Plain(value) => Some(ArgumentFields::Plain(value.as_object()?.iter())),
            Self::Typed(SemanticValue::Object(fields)) => {
                Some(ArgumentFields::Typed(fields.iter()))
            }
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::Object) => {
                Some(ArgumentFields::Wire(self.content()?.as_object()?.iter()))
            }
            _ => None,
        }
    }
    pub(super) fn field(self, name: &str) -> Option<Self> {
        self.fields()?
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    }
    pub(super) fn items(self) -> Option<ArgumentItems<'a>> {
        match self {
            Self::Plain(value) => Some(ArgumentItems::Plain(value.as_array()?.iter())),
            Self::Typed(SemanticValue::List(items)) => Some(ArgumentItems::Typed(items.iter())),
            Self::Wire(_) if self.kind() == Some(SemanticValueKind::List) => {
                Some(ArgumentItems::Wire(self.content()?.as_array()?.iter()))
            }
            _ => None,
        }
    }
}
pub(super) enum ArgumentFields<'a> {
    Typed(std::collections::btree_map::Iter<'a, cell_semantics::SemanticName, SemanticValue>),
    Wire(serde_json::map::Iter<'a>),
    Plain(serde_json::map::Iter<'a>),
}
impl<'a> Iterator for ArgumentFields<'a> {
    type Item = (&'a str, SignatureArgument<'a>);
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Plain(values) => values
                .next()
                .map(|(name, value)| (name.as_str(), SignatureArgument::Plain(value))),
            Self::Typed(values) => values
                .next()
                .map(|(name, value)| (name.as_str(), SignatureArgument::Typed(value))),
            Self::Wire(values) => values
                .next()
                .map(|(name, value)| (name.as_str(), SignatureArgument::Wire(value))),
        }
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Plain(values) => values.size_hint(),
            Self::Typed(values) => values.size_hint(),
            Self::Wire(values) => values.size_hint(),
        }
    }
}
impl ExactSizeIterator for ArgumentFields<'_> {}
pub(super) enum ArgumentItems<'a> {
    Typed(std::slice::Iter<'a, SemanticValue>),
    Wire(std::slice::Iter<'a, serde_json::Value>),
    Plain(std::slice::Iter<'a, serde_json::Value>),
}
impl<'a> Iterator for ArgumentItems<'a> {
    type Item = SignatureArgument<'a>;
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Plain(values) => values.next().map(SignatureArgument::Plain),
            Self::Typed(values) => values.next().map(SignatureArgument::Typed),
            Self::Wire(values) => values.next().map(SignatureArgument::Wire),
        }
    }
}
