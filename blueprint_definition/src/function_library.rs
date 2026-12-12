//! Static scalar function-library contracts. No author-document or runtime state.
//!
//! These declarations describe registered Rust functions and packaged WASM tasks.
//! Validation is required after deserialization; the caller must bound encoded input
//! before parsing. Exact implementation references live outside the package whose
//! bytes they identify, avoiding self-referential package digests.

use crate::{AuthorValue, FieldId, PortId, TypeDeclaration, TypeId, VariantId};
use cell_id::{CellId, NamespacedIdGenerator};
use serde::Serialize;

mod integer_serde;
#[macro_use]
pub(crate) mod strict_serde;
pub mod author_value_codec;
mod author_values;
pub use author_values::*;
#[cfg(test)]
mod author_value_codec_tests;
mod bounded_author_serde;
mod validation;
pub use validation::validate_catalog_identities;
pub use validation::{
    stable_key_valid, validate_key, validate_wasm_callable_in_library,
    validate_wasm_library_profile,
};

pub const FUNCTION_LIBRARY_SCHEMA_ID: &str = "cell.blueprint_function_library";
pub const FUNCTION_LIBRARY_SCHEMA_VERSION: u32 = 1;
/// Maximum bytes in one runtime-only function buffer; no persistent scalar encoding.
pub const MAX_FUNCTION_BYTES: u32 = 8 * 1024 * 1024;
pub const HOST_TASK_WASM_PROFILE: &str = "cell.host.task.v1";
pub const HOST_PROGRESS_CAPABILITY: &str = "cell.host.progress";
pub const SCALAR_WASM_PROFILE: &str = "cell.scalar.v1";
/// A distinct host-free Task ABI for call-scoped buffer transport.
pub const BUFFER_WASM_PROFILE: &str = "cell.buffer.v1";
pub const TYPED_WASM_PROFILE: &str = "cell.typed.v1";
/// Explicit direct Number Function ABI; no memory, Host, or retained guest state.
pub const SYNC_NUMBER_WASM_PROFILE: &str = "cell.sync-number.v1";
/// Direct Number Function with an indexed, declared business-failure channel.
pub const SYNC_NUMBER_ERRORS_WASM_PROFILE: &str = "cell.sync-number-errors.v1";
pub const NODE_V2_WASM_PROFILE: &str = "cell.node.v2";
pub const NODE_V2_ABI_VERSION: u32 = 2;
pub const OBJECT_SLOT_KEY: &str = "object_slot";
pub const OBJECT_SLOT_DEFAULT: &str = "default";
pub const OBJECT_SLOT_MAX_BYTES: u32 = 64;

/// Descriptor shape only. Admission must compare the projection with the actual module.
pub fn is_callable_abi_profile(abi_version: u32, profile: &str) -> bool {
    match abi_version {
        1 => is_v1_callable_profile(profile),
        NODE_V2_ABI_VERSION => profile == NODE_V2_WASM_PROFILE,
        _ => false,
    }
}

/// Name classification only. Call shape, ABI and execution grants are checked separately.
pub fn is_v1_task_profile(profile: &str) -> bool {
    matches!(
        profile,
        SCALAR_WASM_PROFILE | BUFFER_WASM_PROFILE | TYPED_WASM_PROFILE | HOST_TASK_WASM_PROFILE
    )
}

pub fn is_sync_number_profile(profile: &str) -> bool {
    matches!(
        profile,
        SYNC_NUMBER_WASM_PROFILE | SYNC_NUMBER_ERRORS_WASM_PROFILE
    )
}

pub fn is_v1_callable_profile(profile: &str) -> bool {
    is_v1_task_profile(profile) || is_sync_number_profile(profile)
}

strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibrarySpec {
    pub schema_id: String,
    pub schema_version: u32,
    pub id: String,
    pub namespace: CellId,
    pub version: String,
    pub name: String,
    pub description: String,
    pub functions: Vec<CallableSpec>,
    #[serde(default,skip_serializing_if="Vec::is_empty")]
    pub types:Vec<TypeDeclaration>,
}
}

strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableSpec {
    pub id: String,
    pub version: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub effect: CallableEffect,
    pub call_kind: CallableKind,
    pub determinism: CallableDeterminism,
    pub query_epoch: QueryEpoch,
    pub state_model: CallableStateModel,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub host_context: Option<HostContextSpec>,
    pub inputs: Vec<CallablePortSpec>,
    pub parameters: Vec<CallableParameterSpec>,
    pub outputs: Vec<CallablePortSpec>,
    pub capabilities: Vec<String>,
    pub errors: Vec<CallableErrorSpec>,
}
}

strict_string_enum! {
/// The object category required by a scoped library Host context.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum HostContextObjectKind {
    UiWidget => "ui_widget",
    Animator => "animator",
}
}

impl HostContextObjectKind {
    /// Exact author/runtime category; never inferred from a capability or label.
    pub const fn object_kind(self) -> crate::ObjectKind {
        match self {
            Self::UiWidget => crate::ObjectKind::UiWidget,
            Self::Animator => crate::ObjectKind::Animator,
        }
    }

    /// The strict wire spelling, also used by cumulative descriptor budgets.
    pub const fn wire_name(self) -> &'static str {
        match self {
            Self::UiWidget => "ui_widget",
            Self::Animator => "animator",
        }
    }
}

/// A declaration only. Public endpoints have no object category.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HostContextSpec {
    BoundObject { object_kind: HostContextObjectKind },
    UiPublicPropertyNumber,
}
impl<'de> serde::Deserialize<'de> for HostContextSpec {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, Visitor};
        struct Context;
        impl<'de> Visitor<'de> for Context {
            type Value = HostContextSpec;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("strict Host context object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut m: M) -> Result<Self::Value, M::Error> {
                let (mut kind, mut object_kind) = (None, None);
                while let Some(key) = m.next_key::<String>()? {
                    match key.as_str() {
                        "kind" if kind.is_none() => kind = Some(m.next_value::<String>()?),
                        "object_kind" if object_kind.is_none() => {
                            object_kind = Some(m.next_value::<HostContextObjectKind>()?)
                        }
                        "kind" => return Err(M::Error::duplicate_field("kind")),
                        "object_kind" => return Err(M::Error::duplicate_field("object_kind")),
                        _ => return Err(M::Error::unknown_field(&key, &["kind", "object_kind"])),
                    }
                }
                match kind.as_deref() {
                    Some("bound_object") => Ok(HostContextSpec::BoundObject {
                        object_kind: object_kind
                            .ok_or_else(|| M::Error::missing_field("object_kind"))?,
                    }),
                    Some("ui_public_property_number") if object_kind.is_none() => {
                        Ok(HostContextSpec::UiPublicPropertyNumber)
                    }
                    _ => Err(M::Error::custom("invalid Host context shape")),
                }
            }
        }
        d.deserialize_map(Context)
    }
}
impl HostContextSpec {
    pub const fn bound_object_kind(self) -> Option<crate::ObjectKind> {
        match self {
            Self::BoundObject { object_kind } => Some(object_kind.object_kind()),
            Self::UiPublicPropertyNumber => None,
        }
    }
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum CallableEffect {
    Compute => "compute",
    Query => "query",
    Write => "write",
}
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum CallableKind {
    Function => "function",
    Task => "task",
}
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum CallableDeterminism {
    InputDeterministic => "input_deterministic",
    Unspecified => "unspecified",
}
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum QueryEpoch {
    None => "none",
    HostEpoch => "host_epoch",
}
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum CallableStateModel {
    Invocation => "invocation",
}
}

/// One function field type contract. Primitive strings retain their exact wire.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScalarType {
    Boolean,
    Integer,
    Number,
    Number32,
    String,
    Bytes,
    Color,
    Vector,
    Named(TypeId),
}
impl Serialize for ScalarType {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Boolean => s.serialize_str("boolean"),
            Self::Integer => s.serialize_str("integer"),
            Self::Number => s.serialize_str("number"),
            Self::Number32 => s.serialize_str("number32"),
            Self::String => s.serialize_str("string"),
            Self::Bytes => s.serialize_str("bytes"),
            Self::Color => s.serialize_str("color"),
            Self::Vector => s.serialize_str("vector"),
            Self::Named(id) => {
                use serde::ser::SerializeStruct;
                let mut object = s.serialize_struct("NamedFieldType", 2)?;
                object.serialize_field("kind", "named")?;
                object.serialize_field("type_id", id)?;
                object.end()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ScalarValue {
    Boolean(bool),
    Integer(#[serde(with = "integer_serde")] i64),
    Number(f64),
    String(String),
}

impl ScalarValue {
    pub fn value_type(&self) -> ScalarType {
        match self {
            Self::Boolean(_) => ScalarType::Boolean,
            Self::Integer(_) => ScalarType::Integer,
            Self::Number(_) => ScalarType::Number,
            Self::String(_) => ScalarType::String,
        }
    }

    /// Descriptor-directed normalization. Number32 retains Number(f64) transport
    /// while declaring IEEE binary32 rounding before any field constraints.
    pub fn normalized_for(&self, value_type: ScalarType) -> Result<Self, LibraryValidationError> {
        if matches!(
            value_type,
            ScalarType::Bytes | ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector
        ) {
            return Err(LibraryValidationError::new(
                LibraryErrorCode::InvalidType,
                "value",
                "runtime Bytes or named field has no scalar value representation",
            ));
        }
        if value_type == ScalarType::Number32 {
            let Self::Number(value) = self else {
                return Err(LibraryValidationError::new(
                    LibraryErrorCode::InvalidType,
                    "value",
                    "number32 requires a number value",
                ));
            };
            if !value.is_finite() {
                return Err(LibraryValidationError::new(
                    LibraryErrorCode::InvalidValue,
                    "value",
                    "number must be finite",
                ));
            }
            let rounded = *value as f32;
            if !rounded.is_finite() {
                return Err(LibraryValidationError::new(
                    LibraryErrorCode::InvalidValue,
                    "value",
                    "number32 rounding overflow",
                ));
            }
            return Ok(Self::Number(if rounded == 0.0 {
                0.0
            } else {
                f64::from(rounded)
            }));
        }
        if self.value_type() != value_type {
            return Err(LibraryValidationError::new(
                LibraryErrorCode::InvalidType,
                "value",
                "value does not match declared scalar type",
            ));
        }
        self.normalized()
    }

    /// Both native and guest adapters apply this before business code or range checks.
    pub fn normalized(&self) -> Result<Self, LibraryValidationError> {
        match self {
            Self::Number(value) if !value.is_finite() => Err(LibraryValidationError::new(
                LibraryErrorCode::InvalidValue,
                "value",
                "number must be finite",
            )),
            Self::Number(value) if *value == 0.0 => Ok(Self::Number(0.0)),
            _ => Ok(self.clone()),
        }
    }
}

impl From<ScalarValue> for AuthorValue {
    fn from(value: ScalarValue) -> Self {
        match value {
            ScalarValue::Boolean(v) => Self::Boolean(v),
            ScalarValue::Integer(v) => Self::Integer(v),
            ScalarValue::Number(v) => Self::Number(v),
            ScalarValue::String(v) => Self::String(v),
        }
    }
}
impl TryFrom<&AuthorValue> for ScalarValue {
    type Error = LibraryValidationError;
    fn try_from(value: &AuthorValue) -> Result<Self, Self::Error> {
        Ok(match value {
            AuthorValue::Boolean(v) => Self::Boolean(*v),
            AuthorValue::Integer(v) => Self::Integer(*v),
            AuthorValue::Number(v) => Self::Number(*v),
            AuthorValue::String(v) => Self::String(v.clone()),
            _ => {
                return Err(LibraryValidationError::new(
                    LibraryErrorCode::InvalidType,
                    "value",
                    "scalar adapter requires a primitive library author value",
                ));
            }
        })
    }
}
impl ScalarConstraints {
    /// Narrow legacy scalar adapters consume the single author value authority.
    /// Compound fields use the owning library/definition context separately.
    pub fn validate_author_scalar(
        &self,
        ty: ScalarType,
        value: &AuthorValue,
    ) -> Result<AuthorValue, LibraryValidationError> {
        self.scalar_from_author(ty, value).map(Into::into)
    }
    pub fn scalar_from_author(
        &self,
        ty: ScalarType,
        value: &AuthorValue,
    ) -> Result<ScalarValue, LibraryValidationError> {
        if let AuthorValue::String(text) = value {
            self.validate_for(ty)?;
            if ty != ScalarType::String {
                return Err(LibraryValidationError::new(
                    LibraryErrorCode::InvalidType,
                    "value",
                    "string does not match declared scalar type",
                ));
            }
            self.validate_string_value(text)?;
            return Ok(ScalarValue::String(text.clone()));
        }
        self.validate_value(ty, &ScalarValue::try_from(value)?)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScalarConstraints {
    #[default]
    None,
    Integer {
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "integer_serde::optional"
        )]
        min: Option<i64>,
        #[serde(
            default,
            skip_serializing_if = "Option::is_none",
            with = "integer_serde::optional"
        )]
        max: Option<i64>,
    },
    Number {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    String {
        max_bytes: u32,
    },
    Bytes {
        max_bytes: u32,
    },
}

strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallablePortSpec {
    pub key: String,
    pub name: String,
    pub value_type: ScalarType,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "author_value_codec::optional"
    )]
    pub default: Option<AuthorValue>,
    pub constraints: ScalarConstraints,
}
}

strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableParameterSpec {
    pub key: String,
    pub name: String,
    pub value_type: ScalarType,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "author_value_codec::optional"
    )]
    pub default: Option<AuthorValue>,
    pub constraints: ScalarConstraints,
}
}

strict_map_struct! {
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableErrorSpec {
    pub code: String,
    pub name: String,
    pub description: String,
    pub retryable: bool,
}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallablePortRole {
    Input,
    Output,
}

/// Versioned, length-delimited namespace input; presentation and release versions
/// intentionally do not participate. The role is never supplied as arbitrary text.
fn identity_bytes(function: &str, role: &str, key: &str) -> Vec<u8> {
    let mut bytes = b"cell.blueprint.function-field.v1\0".to_vec();
    for part in [function, role, key] {
        bytes.extend_from_slice(&(part.len() as u32).to_be_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    bytes
}

pub fn derive_port_id(
    namespace: CellId,
    function: &str,
    role: CallablePortRole,
    key: &str,
) -> Result<PortId, LibraryValidationError> {
    validation::validate_key(function, "function_id")?;
    validation::validate_key(key, "port_key")?;
    let role = match role {
        CallablePortRole::Input => "input",
        CallablePortRole::Output => "output",
    };
    Ok(NamespacedIdGenerator::new(namespace).derive(identity_bytes(function, role, key)))
}

pub fn derive_parameter_id(
    namespace: CellId,
    function: &str,
    key: &str,
) -> Result<FieldId, LibraryValidationError> {
    validation::validate_key(function, "function_id")?;
    validation::validate_key(key, "parameter_key")?;
    Ok(NamespacedIdGenerator::new(namespace).derive(identity_bytes(function, "parameter", key)))
}

strict_map_struct! {
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryIdentity {
    pub id: String,
    pub namespace: CellId,
    pub version: String,
}
}

strict_map_struct! {
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallableIdentity {
    pub library: LibraryIdentity,
    pub function_id: String,
    pub contract_version: String,
    /// Canonical `sha256:` plus 64 lowercase hexadecimal digits. The authorized
    /// resolver must also verify the actual versioned contract projection bytes.
    pub contract_digest: String,
}
}

strict_string_enum! {
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub enum LibraryTarget {
    Native => "native",
    Web => "web",
}
}

strict_tagged_enum! {
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub enum ImplementationRef {
    Builtin => "builtin" {
        implementation_release: String,
        targets: Vec<LibraryTarget>,
    },
    Wasm => "wasm" {
        package_digest: String,
        module_digest: String,
        entry_key: u32,
        abi_version: u32,
        profile: String,
    },
}
}

strict_map_struct! {
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExactCallableRef {
    pub identity: CallableIdentity,
    pub implementation: ImplementationRef,
}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LibraryValidationLimits {
    pub functions: usize,
    pub fields_per_group: usize,
    pub total_fields: usize,
    pub text_bytes: usize,
    pub default_string_bytes: usize,
    pub capabilities_per_callable: usize,
    pub errors_per_callable: usize,
}

impl Default for LibraryValidationLimits {
    fn default() -> Self {
        Self {
            functions: 256,
            fields_per_group: 256,
            total_fields: 4096,
            text_bytes: 1024 * 1024,
            default_string_bytes: 64 * 1024,
            capabilities_per_callable: 64,
            errors_per_callable: 64,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryErrorCode {
    UnsupportedSchema,
    InvalidIdentity,
    DuplicateIdentity,
    InvalidSemantics,
    InvalidType,
    InvalidValue,
    InvalidImplementation,
    IdentityMismatch,
    BudgetExceeded,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryValidationError {
    pub code: LibraryErrorCode,
    pub path: String,
    pub message: String,
}

impl LibraryValidationError {
    fn new(code: LibraryErrorCode, path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            path: path.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for LibraryValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: {}", self.path, self.message)
    }
}

impl std::error::Error for LibraryValidationError {}

#[cfg(test)]
mod tests;

/// Stable external type identities belong to the library namespace, not a function or packing order.
pub fn derive_type_id(namespace: CellId, key: &str) -> Result<TypeId, LibraryValidationError> {
    validation::validate_key(key, "type_id")?;
    Ok(NamespacedIdGenerator::new(namespace).derive(format!("type/{key}")))
}
pub fn derive_type_field_id(
    namespace: CellId,
    type_key: &str,
    field_key: &str,
) -> Result<FieldId, LibraryValidationError> {
    validation::validate_key(type_key, "type_id")?;
    validation::validate_key(field_key, "field_id")?;
    Ok(NamespacedIdGenerator::new(namespace).derive(format!("type/{type_key}/field/{field_key}")))
}
pub fn derive_type_variant_id(
    namespace: CellId,
    type_key: &str,
    variant_key: &str,
) -> Result<VariantId, LibraryValidationError> {
    validation::validate_key(type_key, "type_id")?;
    validation::validate_key(variant_key, "variant_id")?;
    Ok(NamespacedIdGenerator::new(namespace)
        .derive(format!("type/{type_key}/variant/{variant_key}")))
}
