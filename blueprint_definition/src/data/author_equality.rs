//! Borrowed comparisons for validated author records. Ordinary PartialEq already
//! covers all fields except the signs of zero in finite floating-point values.
use crate::{AuthorValue, GraphDefinition, NodeData, NodePresentation, NodeProperty};

impl NodeData {
    /// Compare all author fields, preserving signed zero without encoding the node.
    pub fn same_author_record(&self, other: &Self) -> bool {
        let Self {
            id,
            template,
            title,
            enabled,
            property,
            format_text_arguments,
            pins,
            dynamic_pins,
        } = self;
        *id == other.id
            && *template == other.template
            && *title == other.title
            && *enabled == other.enabled
            && *format_text_arguments == other.format_text_arguments
            && *pins == other.pins
            && *dynamic_pins == other.dynamic_pins
            && property.same_author_record(&other.property)
    }
}

impl NodeProperty {
    /// Exact field equality for validated author properties. Keep the match
    /// exhaustive so a new property shape explicitly chooses its numeric rules.
    pub fn same_author_record(&self, other: &Self) -> bool {
        use NodeProperty as P;
        match self {
            P::Float(a) => matches!(other, P::Float(b) if a.to_bits() == b.to_bits()),
            P::Duration(a) => matches!(other, P::Duration(b) if a.to_bits() == b.to_bits()),
            P::Color(a) => {
                matches!(other, P::Color(b) if a.map(f32::to_bits) == b.map(f32::to_bits))
            }
            P::Vector(a) => {
                matches!(other, P::Vector(b) if a.map(f64::to_bits) == b.map(f64::to_bits))
            }
            // PrintStringColor already has bitwise equality.
            P::PrintString(a) => {
                self == other
                    && matches!(other, P::PrintString(b) if a.duration.to_bits() == b.duration.to_bits())
            }
            P::LibraryCall(a) => {
                let P::LibraryCall(b) = other else {
                    return false;
                };
                a.import == b.import
                    && a.function_id == b.function_id
                    && a.error_mode == b.error_mode
                    && a.context_target == b.context_target
                    && same_values(&a.input_overrides, &b.input_overrides)
                    && same_values(&a.parameter_overrides, &b.parameter_overrides)
            }
            P::Integer(_)
            | P::Text(_)
            | P::Boolean(_)
            | P::Object(_)
            | P::Variable(_)
            | P::Local(_)
            | P::Collection(_)
            | P::Event(_)
            | P::Parameter(_)
            | P::Binding(_)
            | P::Export(_)
            | P::Type(_)
            | P::Comparison(_)
            | P::HostCall(_)
            | P::PublicInterface(_)
            | P::None
            | P::FlowOutputs(_) => self == other,
        }
    }
}

fn same_values<K: Eq>(
    a: &std::collections::BTreeMap<K, AuthorValue>,
    b: &std::collections::BTreeMap<K, AuthorValue>,
) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|((k, a), (l, b))| k == l && a.same_author_record(b))
}

impl AuthorValue {
    /// Exact recursive value comparison, including compound literal leaves.
    pub fn same_author_record(&self, other: &Self) -> bool {
        use AuthorValue as V;
        match self {
            V::Number(a) => matches!(other, V::Number(b) if a.to_bits() == b.to_bits()),
            V::Color(a) => {
                matches!(other, V::Color(b) if a.map(f32::to_bits) == b.map(f32::to_bits))
            }
            V::Vector(a) => {
                matches!(other, V::Vector(b) if a.map(f64::to_bits) == b.map(f64::to_bits))
            }
            V::Array { ty, items } => {
                matches!(other, V::Array { ty: t, items: b } if ty == t && items.len() == b.len() && items.iter().zip(b).all(|(a,b)| a.same_author_record(b)))
            }
            V::Struct { ty, fields } => {
                matches!(other, V::Struct { ty: t, fields: b } if ty == t && same_values(fields,b))
            }
            V::Integer(_)
            | V::Boolean(_)
            | V::String(_)
            | V::Text(_)
            | V::Name(_)
            | V::Binding(_)
            | V::None
            | V::Enum { .. } => self == other,
        }
    }
}

impl NodePresentation {
    /// Compare geometry exactly, including signed zero.
    pub fn same_author_record(&self, other: &Self) -> bool {
        self.position.map(f32::to_bits) == other.position.map(f32::to_bits)
            && self.size.map(f32::to_bits) == other.size.map(f32::to_bits)
    }
}

impl GraphDefinition {
    /// Compare everything except the nodes and their individual presentations.
    pub fn same_author_topology(&self, other: &Self) -> bool {
        let a = &self.data.presentation;
        let b = &other.data.presentation;
        self.id == other.id
            && self.name == other.name
            && self.locals == other.locals
            && self
                .locals
                .iter()
                .zip(&other.locals)
                .all(|(a, b)| a.default.same_author_record(&b.default))
            && self.data.connections == other.data.connections
            && a.group_pins == b.group_pins
            && a.comments == b.comments
            && a.comments.values().zip(b.comments.values()).all(|(a, b)| {
                a.position.map(f32::to_bits) == b.position.map(f32::to_bits)
                    && a.size.map(f32::to_bits) == b.size.map(f32::to_bits)
                    && a.color.map(f32::to_bits) == b.color.map(f32::to_bits)
            })
            && a.groups == b.groups
            && a.groups.values().zip(b.groups.values()).all(|(a, b)| {
                a.position.map(f32::to_bits) == b.position.map(f32::to_bits)
                    && a.size.map(f32::to_bits) == b.size.map(f32::to_bits)
            })
            && a.routes == b.routes
            && a.routes.values().zip(b.routes.values()).all(|(a, b)| {
                a.points
                    .iter()
                    .zip(&b.points)
                    .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
            })
    }
}
