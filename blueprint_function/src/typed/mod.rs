//! Source-less transport candidates. The one AuthorValue representation and one
//! TypeDeclaration contract are reused; none of these APIs grants a VM source.
use crate::*;
use blueprint_definition::{
    AuthorValue, EnumVariantDeclaration, FieldId, NumericContract, PinType, StructFieldDeclaration,
    TypeDeclaration, TypeDeclarationKind, TypeId, VariantId,
};
use std::collections::BTreeMap;
mod invocation;
pub mod raw;
pub mod wire;
pub use crate::guest::StaticConstraints;
pub use invocation::{CallArguments, DataLimits, OwnedOutputs, PreparedInputs, TypedInvoker};
pub(crate) use invocation::{
    execute, normalize_registration_defaults, preflight_registration, prepare, typed_spec,
    validate_outputs,
};
/// A candidate DTO. Bindings and foreign author contexts are rejected by typed
/// admission; a caller constructing this enum does not acquire runtime authority.
pub type DataValue = AuthorValue;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticDataType {
    Primitive(ScalarType),
    Text,
    Name,
    Named(&'static str),
}
impl StaticDataType {
    pub fn pin_type(self, namespace: CellId) -> NodeResult<PinType> {
        Ok(match self {
            Self::Primitive(ScalarType::Boolean) => PinType::Boolean,
            Self::Primitive(ScalarType::Integer) => PinType::Integer,
            Self::Primitive(ScalarType::Number | ScalarType::Number32) => PinType::Number,
            Self::Primitive(ScalarType::String) => PinType::String,
            Self::Primitive(ScalarType::Color) => PinType::Color,
            Self::Primitive(ScalarType::Vector) => PinType::Vector,
            Self::Text => PinType::Text,
            Self::Name => PinType::Name,
            Self::Named(key) => PinType::NamedType(
                derive_type_id(namespace, key)
                    .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
            ),
            _ => {
                return Err(NodeError::invalid_contract(
                    "typed data excludes Bytes and pre-derived foreign Named identities",
                ));
            }
        })
    }
    pub fn field_type(self, namespace: CellId) -> NodeResult<ScalarType> {
        match self {
            Self::Primitive(ty)
                if matches!(
                    ty,
                    ScalarType::Boolean
                        | ScalarType::Integer
                        | ScalarType::Number
                        | ScalarType::Number32
                        | ScalarType::String
                        | ScalarType::Color
                        | ScalarType::Vector
                ) =>
            {
                Ok(ty)
            }
            Self::Named(key) => derive_type_id(namespace, key)
                .map(ScalarType::Named)
                .map_err(|e| NodeError::invalid_contract(e.to_string())),
            _ => Err(NodeError::invalid_contract(
                "Text/Name are record leaves; direct callable fields require a published nominal wrapper",
            )),
        }
    }
}
#[derive(Clone, Copy)]
pub struct StaticMember {
    pub key: &'static str,
    pub name: &'static str,
    pub data_type: StaticDataType,
    pub constraints: StaticConstraints,
    pub integer_bounds: Option<(i64, i64)>,
}
#[derive(Clone, Copy)]
pub struct StaticVariant {
    pub key: &'static str,
    pub name: &'static str,
}
impl StaticMember {
    pub const fn checked(self) -> Self {
        match self.data_type {
            StaticDataType::Primitive(
                ty @ (ScalarType::Integer | ScalarType::Number | ScalarType::Number32),
            ) => {
                crate::guest::StaticField {
                    key: self.key,
                    name: self.name,
                    value_type: ty,
                    default: None,
                    constraints: self.constraints.with_integer_bounds(self.integer_bounds),
                }
                .checked();
            }
            _ => {
                assert!(
                    matches!(self.constraints, StaticConstraints::None)
                        && self.integer_bounds.is_none(),
                    "numeric annotations require numeric Rust members"
                );
            }
        }
        self
    }
}
#[derive(Clone, Copy)]
pub enum StaticTypeBody {
    Record(&'static [StaticMember]),
    List {
        element: StaticDataType,
        max_items: u32,
        constraints: StaticConstraints,
        integer_bounds: Option<(i64, i64)>,
    },
    TagEnum(&'static [StaticVariant]),
}
#[derive(Clone, Copy)]
pub struct StaticTypeDeclaration {
    pub key: &'static str,
    pub name: &'static str,
    pub body: StaticTypeBody,
}
fn constraints(value: StaticConstraints) -> NodeResult<ScalarConstraints> {
    Ok(match value {
        StaticConstraints::None => ScalarConstraints::None,
        StaticConstraints::Integer { min, max } => ScalarConstraints::Integer { min, max },
        StaticConstraints::Number { min, max } => ScalarConstraints::Number { min, max },
        _ => {
            return Err(NodeError::invalid_contract(
                "member declarations currently support numeric constraints only",
            ));
        }
    })
}
fn numeric(
    data_type: StaticDataType,
    value: StaticConstraints,
    bounds: Option<(i64, i64)>,
) -> NodeResult<Option<NumericContract>> {
    match data_type {
        StaticDataType::Primitive(
            ty @ (ScalarType::Integer | ScalarType::Number | ScalarType::Number32),
        ) => {
            let mut constraints = constraints(value)?;
            constraints
                .validate_for(ty)
                .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
            if let Some((low, high)) = bounds {
                if ty != ScalarType::Integer || low > high {
                    return Err(NodeError::invalid_contract(
                        "invalid intrinsic integer range",
                    ));
                }
                let (min, max) = match constraints {
                    ScalarConstraints::None => (low, high),
                    ScalarConstraints::Integer { min, max } => {
                        (min.unwrap_or(low).max(low), max.unwrap_or(high).min(high))
                    }
                    _ => {
                        return Err(NodeError::invalid_contract(
                            "intrinsic integer range does not match numeric mode",
                        ));
                    }
                };
                if min > max {
                    return Err(NodeError::invalid_contract(
                        "empty intrinsic integer range intersection",
                    ));
                }
                constraints = ScalarConstraints::Integer {
                    min: Some(min),
                    max: Some(max),
                };
            }
            let numeric = NumericContract {
                value_type: ty,
                constraints,
            };
            numeric
                .validate_for(if ty == ScalarType::Integer {
                    PinType::Integer
                } else {
                    PinType::Number
                })
                .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
            Ok(Some(numeric))
        }
        _ => {
            if !matches!(value, StaticConstraints::None) || bounds.is_some() {
                return Err(NodeError::invalid_contract(
                    "numeric annotations require an actual numeric Rust member",
                ));
            }
            Ok(None)
        }
    }
}
impl StaticTypeDeclaration {
    pub const fn record_len(self) -> usize {
        match self.body {
            StaticTypeBody::Record(fields) => fields.len(),
            _ => 0,
        }
    }
    pub fn resolve(self, namespace: CellId) -> NodeResult<TypeDeclaration> {
        let id = derive_type_id(namespace, self.key)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
        let body = match self.body {
            StaticTypeBody::Record(members) => {
                if members.len() > 256 {
                    return Err(NodeError::invalid_contract("record member budget exceeded"));
                }
                TypeDeclarationKind::Struct {
                    fields: members
                        .iter()
                        .map(|field| {
                            Ok(StructFieldDeclaration {
                                id: derive_type_field_id(namespace, self.key, field.key)
                                    .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                                name: field.name.into(),
                                data_type: field.data_type.pin_type(namespace)?,
                                numeric: numeric(
                                    field.data_type,
                                    field.constraints,
                                    field.integer_bounds,
                                )?,
                            })
                        })
                        .collect::<NodeResult<_>>()?,
                }
            }
            StaticTypeBody::List {
                element,
                max_items,
                constraints,
                integer_bounds,
            } => TypeDeclarationKind::Array {
                element: element.pin_type(namespace)?,
                max_items,
                element_numeric: numeric(element, constraints, integer_bounds)?,
            },
            StaticTypeBody::TagEnum(variants) => {
                if variants.len() > 256 {
                    return Err(NodeError::invalid_contract("enum member budget exceeded"));
                }
                TypeDeclarationKind::Enum {
                    variants: variants
                        .iter()
                        .map(|variant| {
                            Ok(EnumVariantDeclaration {
                                id: derive_type_variant_id(namespace, self.key, variant.key)
                                    .map_err(|e| NodeError::invalid_contract(e.to_string()))?,
                                name: variant.name.into(),
                            })
                        })
                        .collect::<NodeResult<_>>()?,
                }
            }
        };
        Ok(TypeDeclaration {
            id,
            name: self.name.into(),
            body,
        })
    }
}
/// Implementations supply candidate metadata and conversion only. The actual
/// library always validates the whole descriptor and every input/output candidate.
pub trait BlueprintData: Sized {
    const DATA_TYPE: StaticDataType;
    const INTEGER_BOUNDS: Option<(i64, i64)> = None;
    const DECLARATION: Option<StaticTypeDeclaration> = None;
    fn from_data(value: &DataValue, context: &DataContext<'_>) -> NodeResult<Self>;
    fn into_data(self, context: &DataContext<'_>) -> NodeResult<DataValue>;
}
/// Pure, immutable descriptor context. There is no Project/Host/Run or TypeSource.
pub struct DataContext<'a> {
    library: &'a LibrarySpec,
    budget: std::rc::Rc<std::cell::RefCell<invocation::Budget>>,
}
impl<'a> DataContext<'a> {
    pub fn new(library: &'a LibrarySpec) -> NodeResult<Self> {
        library
            .validate(Default::default())
            .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
        Ok(Self {
            library,
            budget: std::rc::Rc::new(std::cell::RefCell::new(invocation::Budget::new(
                DataLimits::default(),
            )?)),
        })
    }
    pub(crate) fn with_budget(
        library: &'a LibrarySpec,
        budget: std::rc::Rc<std::cell::RefCell<invocation::Budget>>,
    ) -> NodeResult<Self> {
        library
            .validate(Default::default())
            .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
        Ok(Self { library, budget })
    }
    pub fn reserve_conversion(&self, bytes: usize) -> NodeResult<()> {
        self.budget.borrow_mut().reserve_conversion(bytes)
    }
    pub fn reserve_rows<T>(&self, count: usize) -> NodeResult<()> {
        self.reserve_conversion(
            count
                .checked_mul(std::mem::size_of::<T>() + 128)
                .ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "typed conversion rows overflow",
                    )
                })?,
        )
    }
    pub fn reserve_map_rows<T>(&self, count: usize) -> NodeResult<()> {
        self.reserve_conversion(
            count
                .checked_mul(std::mem::size_of::<T>() + 2048)
                .ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "typed map conversion rows overflow",
                    )
                })?,
        )
    }
    pub fn namespace(&self) -> CellId {
        self.library.namespace
    }
    pub fn type_id(&self, key: &str) -> NodeResult<TypeId> {
        self.reserve_conversion(256)?;
        derive_type_id(self.namespace(), key)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))
    }
    pub fn field_id(&self, key: &str, field: &str) -> NodeResult<FieldId> {
        self.reserve_conversion(256)?;
        derive_type_field_id(self.namespace(), key, field)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))
    }
    pub fn variant_id(&self, key: &str, variant: &str) -> NodeResult<VariantId> {
        self.reserve_conversion(256)?;
        derive_type_variant_id(self.namespace(), key, variant)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))
    }
    pub fn declaration(
        &self,
        ty: PinType,
    ) -> Result<&TypeDeclaration, blueprint_definition::DefinitionError> {
        let PinType::NamedType(id) = ty else {
            return Err(blueprint_definition::DefinitionError::InvalidValue);
        };
        self.library
            .types
            .iter()
            .find(|d| d.id == id)
            .ok_or(blueprint_definition::DefinitionError::InvalidValue)
    }
    pub fn normalize(&self, value: &mut DataValue, ty: StaticDataType) -> NodeResult<()> {
        let pin = ty.pin_type(self.namespace())?;
        intrinsic(value, false)?;
        let root_number = match (ty, &*value) {
            (
                StaticDataType::Primitive(kind @ (ScalarType::Number | ScalarType::Number32)),
                DataValue::Number(v),
            ) => Some(
                ScalarValue::Number(*v)
                    .normalized_for(kind)
                    .map_err(|e| NodeError::invalid_input(e.to_string()))?,
            ),
            _ => None,
        };
        blueprint_definition::normalize_author_value_with_context(
            value,
            pin,
            Default::default(),
            blueprint_definition::AuthorTypeContext::Library(&self.library.types),
        )
        .map_err(|e| NodeError::invalid_input(e.to_string()))?;
        // Intrinsic Color and Vector rules belong to the typed transport, not to
        // ordinary existing Definition values. Validate before changing any leaf.
        if let Some(ScalarValue::Number(number)) = root_number {
            *value = DataValue::Number(number);
        }
        intrinsic(value, true)
    }
    pub fn check_type<T: BlueprintData>(&self) -> NodeResult<()> {
        match (T::DATA_TYPE, T::DECLARATION) {
            (StaticDataType::Named(key), Some(declaration)) if declaration.key == key => {
                let mut cost = declaration
                    .key
                    .len()
                    .checked_add(declaration.name.len())
                    .and_then(|n| n.checked_add(std::mem::size_of::<TypeDeclaration>() + 512))
                    .ok_or_else(|| {
                        NodeError::sdk(NodeErrorKind::BudgetExceeded, "typed metadata overflow")
                    })?;
                match declaration.body {
                    StaticTypeBody::Record(fields) => {
                        for field in fields {
                            cost = cost
                                .checked_add(
                                    field.key.len()
                                        + field.name.len()
                                        + std::mem::size_of::<StructFieldDeclaration>() * 2
                                        + 640,
                                )
                                .ok_or_else(|| {
                                    NodeError::sdk(
                                        NodeErrorKind::BudgetExceeded,
                                        "typed metadata overflow",
                                    )
                                })?;
                        }
                    }
                    StaticTypeBody::TagEnum(variants) => {
                        for variant in variants {
                            cost = cost
                                .checked_add(
                                    variant.key.len()
                                        + variant.name.len()
                                        + std::mem::size_of::<EnumVariantDeclaration>() * 2
                                        + 512,
                                )
                                .ok_or_else(|| {
                                    NodeError::sdk(
                                        NodeErrorKind::BudgetExceeded,
                                        "typed metadata overflow",
                                    )
                                })?;
                        }
                    }
                    StaticTypeBody::List { .. } => {}
                }
                self.reserve_conversion(cost)?;
                let expected = declaration.resolve(self.namespace())?;
                let actual = self
                    .declaration(PinType::NamedType(expected.id))
                    .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
                if !blueprint_definition::library_type_tables_equivalent(
                    std::slice::from_ref(actual),
                    std::slice::from_ref(&expected),
                ) {
                    return Err(NodeError::invalid_contract(
                        "Rust candidate declaration differs from actual library contract",
                    ));
                }
            }
            (StaticDataType::Named(_), _) => {
                return Err(NodeError::invalid_contract(
                    "named data requires its explicit declaration",
                ));
            }
            (_, Some(_)) => {
                return Err(NodeError::invalid_contract(
                    "primitive data cannot publish a nominal declaration",
                ));
            }
            _ => {}
        }
        Ok(())
    }
    pub fn list<'b>(
        &self,
        value: &'b DataValue,
        key: &str,
        max_items: u32,
    ) -> NodeResult<&'b [DataValue]> {
        let DataValue::Array { ty, items } = value else {
            return Err(NodeError::invalid_input("named List required"));
        };
        if *ty != PinType::NamedType(self.type_id(key)?) || items.len() > max_items as usize {
            return Err(NodeError::invalid_input("List identity/capacity differs"));
        }
        Ok(items)
    }
    pub fn list_value(&self, key: &str, items: Vec<DataValue>) -> NodeResult<DataValue> {
        let mut value = DataValue::Array {
            ty: PinType::NamedType(self.type_id(key)?),
            items,
        };
        intrinsic(&mut value, false)?;
        blueprint_definition::normalize_author_value_with_context(
            &mut value,
            PinType::NamedType(self.type_id(key)?),
            Default::default(),
            blueprint_definition::AuthorTypeContext::Library(&self.library.types),
        )
        .map_err(|e| NodeError::invalid_output(e.to_string()))?;
        intrinsic(&mut value, true)?;
        Ok(value)
    }
    pub fn tag(&self, value: &DataValue, key: &str) -> NodeResult<VariantId> {
        let DataValue::Enum { ty, variant } = value else {
            return Err(NodeError::invalid_input("tag Enum required"));
        };
        if *ty != PinType::NamedType(self.type_id(key)?) {
            return Err(NodeError::invalid_input("Enum identity differs"));
        }
        Ok(*variant)
    }
    pub fn tag_value(&self, key: &str, variant: &str) -> NodeResult<DataValue> {
        let mut value = DataValue::Enum {
            ty: PinType::NamedType(self.type_id(key)?),
            variant: self.variant_id(key, variant)?,
        };
        blueprint_definition::normalize_author_value_with_context(
            &mut value,
            PinType::NamedType(self.type_id(key)?),
            Default::default(),
            blueprint_definition::AuthorTypeContext::Library(&self.library.types),
        )
        .map_err(|e| NodeError::invalid_output(e.to_string()))?;
        Ok(value)
    }
    pub fn record_field<'b>(
        &self,
        value: &'b DataValue,
        key: &str,
        field: &str,
    ) -> NodeResult<&'b DataValue> {
        let DataValue::Struct { ty, fields } = value else {
            return Err(NodeError::invalid_input("record value required"));
        };
        if *ty != PinType::NamedType(self.type_id(key)?) {
            return Err(NodeError::invalid_input("record nominal identity differs"));
        }
        fields.get(&self.field_id(key, field)?).ok_or_else(|| {
            NodeError::invalid_input("required record field is missing").with_field(field)
        })
    }
    pub fn record(&self, key: &str, fields: Vec<(&str, DataValue)>) -> NodeResult<DataValue> {
        self.reserve_map_rows::<(FieldId, DataValue)>(fields.len())?;
        let mut result = BTreeMap::new();
        for (field, value) in fields {
            if result.insert(self.field_id(key, field)?, value).is_some() {
                return Err(NodeError::invalid_output("duplicate record field"));
            }
        }
        let mut value = DataValue::Struct {
            ty: PinType::NamedType(self.type_id(key)?),
            fields: result,
        };
        // The dynamic key is validated directly; StaticDataType is only static metadata.
        intrinsic(&mut value, false)?;
        blueprint_definition::normalize_author_value_with_context(
            &mut value,
            PinType::NamedType(self.type_id(key)?),
            Default::default(),
            blueprint_definition::AuthorTypeContext::Library(&self.library.types),
        )
        .map_err(|e| NodeError::invalid_output(e.to_string()))?;
        intrinsic(&mut value, true)?;
        Ok(value)
    }
}
fn intrinsic(value: &mut DataValue, write: bool) -> NodeResult<()> {
    fn walk(value: &mut DataValue, write: bool, depth: usize, nodes: &mut usize) -> NodeResult<()> {
        *nodes += 1;
        if depth > 32 || *nodes > 16384 {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "typed intrinsic value budget exceeded",
            ));
        }
        match value {
            DataValue::Binding(_) | DataValue::None => {
                return Err(NodeError::invalid_input(
                    "typed transport excludes bindings and empty runtime references",
                ));
            }
            DataValue::Color(values) => {
                for value in values {
                    let rounded = *value as f32;
                    if !value.is_finite() || !rounded.is_finite() {
                        return Err(NodeError::invalid_input(
                            "Color requires finite binary32 components",
                        ));
                    }
                    if write {
                        *value = if rounded == 0.0 { 0.0 } else { rounded };
                    }
                }
            }
            DataValue::Vector(values) => {
                for value in values {
                    if !value.is_finite() {
                        return Err(NodeError::invalid_input(
                            "Vector requires finite binary64 components",
                        ));
                    }
                    if write && *value == 0.0 {
                        *value = 0.0;
                    }
                }
            }
            DataValue::Array { items, .. } => {
                for value in items {
                    walk(value, write, depth + 1, nodes)?;
                }
            }
            DataValue::Struct { fields, .. } => {
                for value in fields.values_mut() {
                    walk(value, write, depth + 1, nodes)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    walk(value, write, 0, &mut 0)
}

macro_rules! primitive_data {($($rust:ty => $variant:ident),+)=>{$(
    impl BlueprintData for $rust {
        const DATA_TYPE:StaticDataType=StaticDataType::Primitive(<Self as BlueprintScalar>::TYPE);
        const INTEGER_BOUNDS:Option<(i64,i64)>=<Self as BlueprintScalar>::INTEGER_BOUNDS;
        fn from_data(value:&DataValue,_:&DataContext<'_>)->NodeResult<Self> {
            let DataValue::$variant(value)=value else {return Err(NodeError::invalid_input("typed primitive differs from actual Rust trait"));};
            <Self as BlueprintScalar>::from_value(&ScalarValue::$variant(value.clone()))
        }
        fn into_data(self,_:&DataContext<'_>)->NodeResult<DataValue> {
            match <Self as BlueprintScalar>::into_value(self)? {ScalarValue::$variant(value)=>Ok(DataValue::$variant(value)),_=>unreachable!("sealed scalar trait")}
        }
    }
)+};}
primitive_data!(bool=>Boolean,i64=>Integer,i8=>Integer,i16=>Integer,i32=>Integer,u8=>Integer,u16=>Integer,u32=>Integer,f32=>Number,f64=>Number);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub [f32; 4]);
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vector(pub [f64; 3]);
impl BlueprintData for Color {
    const DATA_TYPE: StaticDataType = StaticDataType::Primitive(ScalarType::Color);
    fn from_data(value: &DataValue, _: &DataContext<'_>) -> NodeResult<Self> {
        let DataValue::Color(values) = value else {
            return Err(NodeError::invalid_input("Color tuple required"));
        };
        let mut output = [0.0f32; 4];
        for (slot, value) in output.iter_mut().zip(values) {
            let rounded = *value as f32;
            if !value.is_finite() || !rounded.is_finite() {
                return Err(NodeError::invalid_input(
                    "Color requires finite binary32 components",
                ));
            }
            *slot = if rounded == 0.0 { 0.0 } else { rounded };
        }
        Ok(Self(output))
    }
    fn into_data(self, context: &DataContext<'_>) -> NodeResult<DataValue> {
        let mut value = DataValue::Color(self.0);
        context.normalize(&mut value, Self::DATA_TYPE)?;
        Ok(value)
    }
}
impl BlueprintData for Vector {
    const DATA_TYPE: StaticDataType = StaticDataType::Primitive(ScalarType::Vector);
    fn from_data(value: &DataValue, _: &DataContext<'_>) -> NodeResult<Self> {
        let DataValue::Vector(values) = value else {
            return Err(NodeError::invalid_input("Vector tuple required"));
        };
        if values.iter().any(|v| !v.is_finite()) {
            return Err(NodeError::invalid_input(
                "Vector requires finite binary64 components",
            ));
        }
        Ok(Self(values.map(|v| if v == 0.0 { 0.0 } else { v })))
    }
    fn into_data(self, context: &DataContext<'_>) -> NodeResult<DataValue> {
        let mut value = DataValue::Vector(self.0);
        context.normalize(&mut value, Self::DATA_TYPE)?;
        Ok(value)
    }
}

impl BlueprintData for String {
    const DATA_TYPE: StaticDataType = StaticDataType::Primitive(ScalarType::String);
    fn from_data(value: &DataValue, context: &DataContext<'_>) -> NodeResult<Self> {
        let DataValue::String(value) = value else {
            return Err(NodeError::invalid_input("String data required"));
        };
        context.reserve_conversion(value.len())?;
        Ok(value.clone())
    }
    fn into_data(self, _: &DataContext<'_>) -> NodeResult<DataValue> {
        Ok(DataValue::String(self))
    }
}
pub trait BlueprintDataOutputs: Sized {
    const TYPES: &'static [StaticDataType];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>];
    fn into_data_values(self, context: &DataContext<'_>) -> NodeResult<Vec<DataValue>>;
}
impl<T: BlueprintData> BlueprintDataOutputs for T {
    const TYPES: &'static [StaticDataType] = &[T::DATA_TYPE];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = &[T::INTEGER_BOUNDS];
    fn into_data_values(self, context: &DataContext<'_>) -> NodeResult<Vec<DataValue>> {
        context.reserve_rows::<DataValue>(1)?;
        Ok(vec![self.into_data(context)?])
    }
}
impl BlueprintDataOutputs for () {
    const TYPES: &'static [StaticDataType] = &[];
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = &[];
    fn into_data_values(self, _: &DataContext<'_>) -> NodeResult<Vec<DataValue>> {
        Ok(vec![])
    }
}
impl<T: BlueprintDataOutputs> BlueprintDataOutputs for NodeResult<T> {
    const TYPES: &'static [StaticDataType] = T::TYPES;
    const INTEGER_BOUNDS: &'static [Option<(i64, i64)>] = T::INTEGER_BOUNDS;
    fn into_data_values(self, context: &DataContext<'_>) -> NodeResult<Vec<DataValue>> {
        self?.into_data_values(context)
    }
}
macro_rules! tuple_data_outputs {($($type:ident:$index:tt),+)=> {
    impl<$($type:BlueprintData),+> BlueprintDataOutputs for ($($type,)+) {
        const TYPES:&'static [StaticDataType]=&[$($type::DATA_TYPE),+];
        const INTEGER_BOUNDS:&'static [Option<(i64,i64)>]=&[$($type::INTEGER_BOUNDS),+];
        fn into_data_values(self,context:&DataContext<'_>)->NodeResult<Vec<DataValue>> {context.reserve_rows::<DataValue>(<Self as BlueprintDataOutputs>::TYPES.len())?;Ok(vec![$(self.$index.into_data(context)?),+])}
    }
};}
tuple_data_outputs!(A:0);
tuple_data_outputs!(A:0,B:1);
tuple_data_outputs!(A:0,B:1,C:2);
tuple_data_outputs!(A:0,B:1,C:2,D:3);
tuple_data_outputs!(A:0,B:1,C:2,D:3,E:4);
tuple_data_outputs!(A:0,B:1,C:2,D:3,E:4,F:5);
tuple_data_outputs!(A:0,B:1,C:2,D:3,E:4,F:5,G:6);
tuple_data_outputs!(A:0,B:1,C:2,D:3,E:4,F:5,G:6,H:7);
#[derive(Clone, Copy)]
pub struct StaticTypedField {
    pub key: &'static str,
    pub name: &'static str,
    pub data_type: StaticDataType,
    pub default: Option<crate::guest::StaticScalar>,
    pub constraints: StaticConstraints,
    pub integer_bounds: Option<(i64, i64)>,
}
impl StaticTypedField {
    pub const fn checked(mut self, _parameter: bool) -> Self {
        match self.data_type {
            StaticDataType::Primitive(
                ty @ (ScalarType::Boolean
                | ScalarType::Integer
                | ScalarType::Number
                | ScalarType::Number32
                | ScalarType::String),
            ) => {
                let checked = crate::guest::StaticField {
                    key: self.key,
                    name: self.name,
                    value_type: ty,
                    default: self.default,
                    constraints: self.constraints.with_integer_bounds(self.integer_bounds),
                }
                .checked();
                self.default = checked.default;
            }
            StaticDataType::Named(_)
            | StaticDataType::Primitive(ScalarType::Color | ScalarType::Vector) => {
                assert!(
                    matches!(self.constraints, StaticConstraints::None)
                        && self.integer_bounds.is_none(),
                    "compound fields cannot carry scalar constraints"
                );
                if let Some(default) = self.default {
                    let _ = default.checked_cost();
                    let valid = match (self.data_type, default) {
                        (
                            StaticDataType::Named(expected),
                            crate::StaticAuthorValue::List { ty, .. }
                            | crate::StaticAuthorValue::Record { ty, .. }
                            | crate::StaticAuthorValue::TagEnum { ty, .. },
                        ) => crate::static_author::equal(expected, ty),
                        (
                            StaticDataType::Primitive(ScalarType::Color),
                            crate::StaticAuthorValue::Color(_),
                        )
                        | (
                            StaticDataType::Primitive(ScalarType::Vector),
                            crate::StaticAuthorValue::Vector(_),
                        ) => true,
                        _ => false,
                    };
                    assert!(valid, "compound default root type differs");
                }
            }
            _ => panic!("typed callable fields exclude Bytes and direct Text/Name"),
        }
        self
    }
    pub fn port(self, namespace: CellId) -> NodeResult<CallablePortSpec> {
        let value_type = self.data_type.field_type(namespace)?;
        let mut constraints = match self.constraints {
            StaticConstraints::None => ScalarConstraints::None,
            StaticConstraints::Integer { min, max } => ScalarConstraints::Integer { min, max },
            StaticConstraints::Number { min, max } => ScalarConstraints::Number { min, max },
            StaticConstraints::String { max_bytes } => ScalarConstraints::String { max_bytes },
            StaticConstraints::Bytes { .. } => {
                return Err(NodeError::invalid_contract(
                    "typed fields cannot carry Bytes constraints",
                ));
            }
        };
        constraints
            .validate_for(value_type)
            .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
        if let Some((low, high)) = self.integer_bounds {
            if value_type != ScalarType::Integer || low > high {
                return Err(NodeError::invalid_contract(
                    "typed field intrinsic range differs",
                ));
            }
            let (min, max) = match constraints {
                ScalarConstraints::None => (low, high),
                ScalarConstraints::Integer { min, max } => {
                    (min.unwrap_or(low).max(low), max.unwrap_or(high).min(high))
                }
                _ => {
                    return Err(NodeError::invalid_contract(
                        "typed intrinsic range must be integer",
                    ));
                }
            };
            if min > max {
                return Err(NodeError::invalid_contract(
                    "typed field intrinsic intersection empty",
                ));
            }
            constraints = ScalarConstraints::Integer {
                min: Some(min),
                max: Some(max),
            };
        }
        let default = self.default.map(|v| v.resolve(namespace)).transpose()?;
        Ok(CallablePortSpec {
            key: self.key.into(),
            name: self.name.into(),
            value_type,
            default,
            constraints,
        })
    }
    pub fn parameter(self, namespace: CellId) -> NodeResult<CallableParameterSpec> {
        let port = self.port(namespace)?;
        Ok(CallableParameterSpec {
            key: port.key,
            name: port.name,
            value_type: port.value_type,
            default: port.default,
            constraints: port.constraints,
        })
    }
}
#[derive(Clone, Copy)]
pub struct StaticTypedCallable {
    pub id: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    pub category: Option<&'static str>,
    pub description: &'static str,
    pub call_kind: CallableKind,
    pub determinism: CallableDeterminism,
    pub inputs: &'static [StaticTypedField],
    pub parameters: &'static [StaticTypedField],
    pub outputs: &'static [StaticTypedField],
    pub errors: &'static [crate::guest::StaticError],
}
impl StaticTypedCallable {
    pub fn spec(
        self,
        namespace: CellId,
        library_id: &str,
        category: &str,
    ) -> NodeResult<CallableSpec> {
        if self.inputs.len() > 256
            || self.outputs.len() > 256
            || self.parameters.len() > 256
            || self.errors.len() > 64
        {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "static callable inventory exceeded before resolve",
            ));
        }
        let mut text = 0usize;
        let mut bytes = 0usize;
        let mut nodes = 0usize;
        let mut default_text = 0usize;
        let mut add_text = |s: &str, max: usize| -> NodeResult<()> {
            if s.len() > max {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "static metadata text exceeded before resolve",
                ));
            }
            text = text
                .checked_add(s.len())
                .filter(|n| *n <= 1024 * 1024)
                .ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "static metadata aggregate text exceeded before resolve",
                    )
                })?;
            Ok(())
        };
        for (s, max) in [
            (self.id, 64),
            (self.version, 64),
            (self.name, 1024),
            (self.category.unwrap_or(category), 1024),
            (self.description, 16384),
            (library_id, 128),
        ] {
            add_text(s, max)?;
        }
        for f in self
            .inputs
            .iter()
            .chain(self.parameters)
            .chain(self.outputs)
        {
            add_text(f.key, 64)?;
            add_text(f.name, 1024)?;
            if let Some(v) = f.default {
                let (b, n, t) = v.copy_plan()?;
                default_text = default_text.checked_add(t).ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "static default text overflow",
                    )
                })?;
                bytes = bytes
                    .checked_add(b)
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static callable default tuple bytes exceeded before resolve",
                        )
                    })?;
                nodes = nodes
                    .checked_add(n)
                    .filter(|n| *n <= 131072)
                    .ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "static callable default tuple nodes exceeded before resolve",
                        )
                    })?;
            }
        }
        for e in self.errors {
            add_text(e.key, 128)?;
            add_text(e.name, 1024)?;
            add_text(e.description, 16384)?;
        }
        if text
            .checked_add(default_text)
            .is_none_or(|n| n > 1024 * 1024)
        {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "static callable aggregate text exceeded before resolve",
            ));
        }
        Ok(CallableSpec {
            host_context: None,
            id: self.id.into(),
            version: self.version.into(),
            name: self.name.into(),
            category: self.category.unwrap_or(category).into(),
            description: self.description.into(),
            effect: CallableEffect::Compute,
            call_kind: self.call_kind,
            determinism: self.determinism,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            inputs: self
                .inputs
                .iter()
                .map(|f| f.port(namespace))
                .collect::<NodeResult<_>>()?,
            parameters: self
                .parameters
                .iter()
                .map(|f| f.parameter(namespace))
                .collect::<NodeResult<_>>()?,
            outputs: self
                .outputs
                .iter()
                .map(|f| f.port(namespace))
                .collect::<NodeResult<_>>()?,
            capabilities: vec![],
            errors: self
                .errors
                .iter()
                .map(|e| CallableErrorSpec {
                    code: format!("{library_id}.{}", e.key),
                    name: e.name.into(),
                    description: e.description.into(),
                    retryable: false,
                })
                .collect(),
        })
    }
}
