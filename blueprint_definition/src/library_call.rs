//! Persistent, bounded library snapshots. They preserve an author graph without
//! an installed implementation; a compiler must resolve the exact real contract.
use crate::function_library::{
    strict_serde::{self, strict_map_struct, strict_tagged_enum},
    *,
};
use crate::*;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Reserved Host receiver role. It is not a business PortId or author value.
pub const LIBRARY_PUBLIC_TARGET_PIN: &str = "public_target";

const CONTEXT_BINDING_TEXT_BYTES: usize = "bpbinding:".len() + 36;

/// Author-selected handling of declared business errors, independent of the callable ABI.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryErrorMode {
    #[default]
    Propagate,
    CaptureBusiness,
}
impl LibraryErrorMode {
    pub fn is_propagate(&self) -> bool {
        matches!(self, Self::Propagate)
    }
}
impl<'de> Deserialize<'de> for LibraryErrorMode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ModeVisitor;
        impl serde::de::Visitor<'_> for ModeVisitor {
            type Value = LibraryErrorMode;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("propagate or capture_business string")
            }
            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                match value {
                    "propagate" => Ok(LibraryErrorMode::Propagate),
                    "capture_business" => Ok(LibraryErrorMode::CaptureBusiness),
                    _ => Err(E::unknown_variant(
                        value,
                        &["propagate", "capture_business"],
                    )),
                }
            }
        }
        deserializer.deserialize_str(ModeVisitor)
    }
}

/// Reserved call-mode output identities; neither library names nor CallableSpec
/// outputs participate. These IDs never become part of the callable contract.
pub fn library_error_port_id(key: &str) -> Result<PortId, DefinitionError> {
    if !matches!(key, "code" | "message" | "field") {
        return Err(invalid("unknown reserved library error output key"));
    }
    let namespace = cell_id::CellId::from_bytes([
        0x52, 0x6d, 0x78, 0xd4, 0x54, 0x89, 0x4d, 0x29, 0x93, 0xa1, 0x9a, 0x6e, 0xdc, 0x19, 0x41,
        0x82,
    ])
    .expect("reserved library error namespace is non-nil");
    Ok(
        cell_id::NamespacedIdGenerator::new(namespace).derive(format!(
            "cell.blueprint.library-call.v1\0error-output\0{key}"
        )),
    )
}

strict_map_struct! {
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryPackageSource {
    pub project: cell_id::CellId,
    pub asset: cell_id::CellId,
    pub revision: cell_id::CellId,
}
}

strict_map_struct! {
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryImport {
    /// Readonly public projection ownership. It is not Runtime type provenance.
    #[serde(default,skip_serializing_if="Option::is_none")]
    pub reference_owner:Option<crate::DeclarationSource>,
    pub id: LibraryImportId,
    pub library: LibrarySpec,
    pub callables: Vec<ExactCallableRef>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub package_source: Option<LibraryPackageSource>,
}
}

/// Identity of one retained import, independent of its local LibraryImportId.
/// Several exact Project sources or implementation publications may coexist for
/// one library release. A module is not a package: different functions in one
/// import may be implemented by different modules of the same immutable package.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct LibraryImportSourceKey<'a> {
    library_id: &'a str,
    namespace: cell_id::CellId,
    library_version: &'a str,
    package_source: Option<(cell_id::CellId, cell_id::CellId, cell_id::CellId)>,
    publication: LibraryImplementationPublication<'a>,
}
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum LibraryImplementationPublication<'a> {
    Builtin { release: &'a str, targets: u8 },
    Wasm { package_digest: &'a str },
}
impl<'a> LibraryImportSourceKey<'a> {
    /// This is a comparison key, not an admission or authorization check.
    /// The owning import and real implementation still require full validation.
    pub fn for_callable(
        library: &'a LibrarySpec,
        source: Option<LibraryPackageSource>,
        implementation: &'a ImplementationRef,
    ) -> Self {
        let publication = match implementation {
            ImplementationRef::Builtin {
                implementation_release,
                targets,
            } => {
                let targets = targets.iter().fold(0, |mask, target| {
                    mask | match target {
                        LibraryTarget::Native => 1,
                        LibraryTarget::Web => 2,
                    }
                });
                LibraryImplementationPublication::Builtin {
                    release: implementation_release,
                    targets,
                }
            }
            ImplementationRef::Wasm { package_digest, .. } => {
                LibraryImplementationPublication::Wasm { package_digest }
            }
        };
        Self {
            library_id: &library.id,
            namespace: library.namespace,
            library_version: &library.version,
            package_source: source.map(|source| (source.project, source.asset, source.revision)),
            publication,
        }
    }
}

strict_tagged_enum! {
/// An author binding reference, never a runtime object or permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub enum LibraryContextTarget {
    Binding => "binding" { binding: BindingId },
    PublicInterface => "public_interface" { import: ImportId },
}
}

strict_map_struct! {
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LibraryCallProperty {
    pub import: Option<LibraryImportId>,
    pub function_id: String,
    #[serde(default, skip_serializing_if="LibraryErrorMode::is_propagate")]
    pub error_mode: LibraryErrorMode,
    #[serde(default, skip_serializing_if="Option::is_none")]
    pub context_target: Option<LibraryContextTarget>,
    #[serde(with="crate::function_library::author_value_codec::map")]
    pub input_overrides: BTreeMap<PortId, AuthorValue>,
    #[serde(with="crate::function_library::author_value_codec::map")]
    pub parameter_overrides: BTreeMap<FieldId, AuthorValue>,
}
}

fn invalid(message: impl Into<String>) -> DefinitionError {
    DefinitionError::InvalidDeclaration(message.into())
}
fn contract_error(error: LibraryValidationError) -> DefinitionError {
    if error.code == LibraryErrorCode::BudgetExceeded {
        DefinitionError::Budget
    } else {
        invalid(error.to_string())
    }
}

impl LibraryImport {
    /// All callables in one import share one implementation publication and one
    /// Project provenance. Exact per-function/module references remain separate.
    pub fn source_key(&self) -> Result<LibraryImportSourceKey<'_>, DefinitionError> {
        let first = self
            .callables
            .first()
            .ok_or_else(|| invalid("library import requires an exact callable"))?;
        let key = LibraryImportSourceKey::for_callable(
            &self.library,
            self.package_source,
            &first.implementation,
        );
        if self.callables.iter().skip(1).any(|reference| {
            LibraryImportSourceKey::for_callable(
                &self.library,
                self.package_source,
                &reference.implementation,
            ) != key
        }) {
            return Err(invalid(
                "one library import cannot mix implementation publications",
            ));
        }
        Ok(key)
    }

    pub fn callable(
        &self,
        function_id: &str,
    ) -> Result<(&CallableSpec, &ExactCallableRef), DefinitionError> {
        let spec = self
            .library
            .functions
            .iter()
            .find(|function| function.id == function_id)
            .ok_or_else(|| invalid("library function is absent from retained contract"))?;
        let reference = self
            .callables
            .iter()
            .find(|reference| reference.identity.function_id == function_id)
            .ok_or_else(|| invalid("library function has no exact implementation reference"))?;
        Ok((spec, reference))
    }

    /// No hashing or platform lookup occurs here. A valid digest spelling is not
    /// evidence that the retained signature matches an installed implementation.
    pub fn validate(&self, limits: DefinitionLimits) -> Result<(), DefinitionError> {
        let contract_limits = LibraryValidationLimits {
            functions: limits.declarations.min(256),
            fields_per_group: limits.ports.min(256),
            total_fields: limits.ports.min(4096),
            text_bytes: limits.text_bytes.min(1024 * 1024),
            ..Default::default()
        };
        self.library
            .validate(contract_limits)
            .map_err(contract_error)?;
        if self.callables.is_empty() || self.callables.len() > self.library.functions.len() {
            return Err(invalid(
                "library import requires a bounded nonempty exact callable set",
            ));
        }
        self.source_key()?;
        let mut functions = BTreeSet::new();
        for reference in &self.callables {
            reference.validate().map_err(contract_error)?;
            if matches!(reference.implementation, ImplementationRef::Builtin { .. })
                && self.package_source.is_some()
            {
                return Err(invalid("Builtin imports cannot have package sources"));
            }
            if !functions.insert(&reference.identity.function_id) {
                return Err(DefinitionError::DuplicateIdentity);
            }
            let (spec, _) = self.callable(&reference.identity.function_id)?;
            if reference.identity.library != self.library.identity()
                || reference.identity.contract_version != spec.version
            {
                return Err(invalid(
                    "library reference differs from retained library/function identity",
                ));
            }
            if let ImplementationRef::Wasm { profile, .. } = &reference.implementation {
                validate_wasm_callable_in_library(&self.library, spec, profile)
                    .map_err(contract_error)?;
            }
        }
        Ok(())
    }

    pub fn text_bytes(&self) -> usize {
        let library = &self.library;
        let type_bytes = library
            .types
            .iter()
            .map(|t| {
                t.name.len()
                    + match &t.body {
                        crate::TypeDeclarationKind::Array { .. } => 0,
                        crate::TypeDeclarationKind::Struct { fields } => {
                            fields.iter().map(|f| f.name.len()).sum()
                        }
                        crate::TypeDeclarationKind::Enum { variants } => {
                            variants.iter().map(|v| v.name.len()).sum()
                        }
                    }
            })
            .sum::<usize>();
        let mut bytes = [
            &library.schema_id,
            &library.id,
            &library.version,
            &library.name,
            &library.description,
        ]
        .iter()
        .fold(0usize, |n, s| n.saturating_add(s.len()));
        bytes = bytes.saturating_add(type_bytes);
        for function in &library.functions {
            if let Some(HostContextSpec::BoundObject { object_kind }) = function.host_context {
                bytes = bytes.saturating_add("bound_object".len() + object_kind.wire_name().len());
            }
            if function.host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
                bytes = bytes.saturating_add("ui_public_property_number".len());
            }
            for text in [
                &function.id,
                &function.version,
                &function.name,
                &function.category,
                &function.description,
            ] {
                bytes = bytes.saturating_add(text.len());
            }
            for field in function.inputs.iter().chain(&function.outputs) {
                bytes = bytes
                    .saturating_add(field.key.len())
                    .saturating_add(field.name.len());
                if let Some(value) = &field.default {
                    bytes = bytes.saturating_add(value.text_bytes());
                }
            }
            for field in &function.parameters {
                bytes = bytes
                    .saturating_add(field.key.len())
                    .saturating_add(field.name.len());
                if let Some(value) = &field.default {
                    bytes = bytes.saturating_add(value.text_bytes());
                }
            }
            for capability in &function.capabilities {
                bytes = bytes.saturating_add(capability.len());
            }
            for error in &function.errors {
                for text in [&error.code, &error.name, &error.description] {
                    bytes = bytes.saturating_add(text.len());
                }
            }
        }
        for reference in &self.callables {
            for text in [
                &reference.identity.library.id,
                &reference.identity.library.version,
                &reference.identity.function_id,
                &reference.identity.contract_version,
                &reference.identity.contract_digest,
            ] {
                bytes = bytes.saturating_add(text.len());
            }
            match &reference.implementation {
                ImplementationRef::Builtin {
                    implementation_release,
                    ..
                } => bytes = bytes.saturating_add(implementation_release.len()),
                ImplementationRef::Wasm {
                    package_digest,
                    module_digest,
                    profile,
                    ..
                } => {
                    for text in [package_digest, module_digest, profile] {
                        bytes = bytes.saturating_add(text.len());
                    }
                }
            }
        }
        bytes
    }

    pub(crate) fn field_count(&self) -> usize {
        self.library.functions.iter().fold(0usize, |n, f| {
            n.saturating_add(f.inputs.len())
                .saturating_add(f.parameters.len())
                .saturating_add(f.outputs.len())
        })
    }
}

/// Whether this exact implementation supports the author-selected failure branch.
/// Synchronous Functions require the explicit indexed-error WASM profile; ordinary
/// Native Functions and the original zero-import Number profile remain data calls.
pub fn library_call_can_capture_business_errors(
    spec: &CallableSpec,
    reference: &ExactCallableRef,
) -> bool {
    spec.effect == CallableEffect::Compute
        && !spec.errors.is_empty()
        && (spec.call_kind == CallableKind::Task
            || (spec.call_kind == CallableKind::Function
                && matches!(&reference.implementation, ImplementationRef::Wasm { profile, .. }
                    if profile == SYNC_NUMBER_ERRORS_WASM_PROFILE)))
}

impl LibraryCallProperty {
    pub fn is_unselected(&self) -> bool {
        self.import.is_none()
            && self.function_id.is_empty()
            && self.context_target.is_none()
            && self.input_overrides.is_empty()
            && self.parameter_overrides.is_empty()
    }
    pub(crate) fn validate_local(&self) -> Result<(), DefinitionError> {
        if self.is_unselected() {
            return if self.error_mode.is_propagate() {
                Ok(())
            } else {
                Err(invalid("an unselected library call must propagate errors"))
            };
        }
        if self.import.is_none() {
            return Err(invalid("a selected library function requires an import"));
        }
        validate_key(&self.function_id, "function_id").map_err(contract_error)?;
        if self.input_overrides.len() > 256 || self.parameter_overrides.len() > 256 {
            return Err(DefinitionError::Budget);
        }
        for value in self
            .input_overrides
            .values()
            .chain(self.parameter_overrides.values())
        {
            library_author_value_copy_cost(value, Default::default())?;
        }
        Ok(())
    }
    pub(crate) fn validate_error_mode(
        &self,
        spec: &CallableSpec,
        reference: &ExactCallableRef,
    ) -> Result<(), DefinitionError> {
        Self::validate_error_mode_value(self.error_mode, spec, reference)
    }
    pub(crate) fn validate_error_mode_value(
        mode: LibraryErrorMode,
        spec: &CallableSpec,
        reference: &ExactCallableRef,
    ) -> Result<(), DefinitionError> {
        if mode == LibraryErrorMode::CaptureBusiness
            && !library_call_can_capture_business_errors(spec, reference)
        {
            return Err(invalid(
                "business error capture requires a declared-error compute Task or explicit sync Number errors Function",
            ));
        }
        Ok(())
    }
    pub(crate) fn text_bytes(&self) -> usize {
        self.input_overrides
            .values()
            .chain(self.parameter_overrides.values())
            .fold(
                self.function_id
                    .len()
                    .saturating_add(if self.context_target.is_some() {
                        CONTEXT_BINDING_TEXT_BYTES
                    } else {
                        0
                    }),
                |n, value| n.saturating_add(value.text_bytes()),
            )
    }
}

impl BlueprintDefinition {
    /// Validates the author target against this exact definition's declaration.
    /// Missing targets remain saveable; runtime compilation requires a target.
    /// Actual object category is additionally checked by LibraryRequirements.
    pub fn validate_library_context_target(
        &self,
        property: &LibraryCallProperty,
    ) -> Result<(), DefinitionError> {
        self.validate_library_context_with_bindings(property, |id| {
            self.bindings.iter().find(|b| b.id == id).map(|b| b.kind)
        })
    }
    /// Resolve a library's immutable signature/imports against the current
    /// owning Definition's binding collection.
    pub fn validate_library_context_with_bindings(
        &self,
        property: &LibraryCallProperty,
        binding_kind: impl Fn(BindingId) -> Option<BindingKind>,
    ) -> Result<(), DefinitionError> {
        if property.is_unselected() {
            return Ok(());
        }
        let (_, spec, _) = self.library_callable(property)?;
        match property.context_target {
            None => {}
            Some(LibraryContextTarget::Binding { binding }) => {
                if spec
                    .host_context
                    .and_then(HostContextSpec::bound_object_kind)
                    .is_none()
                    || binding_kind(binding) != Some(BindingKind::LocalTarget)
                {
                    return Err(DefinitionError::InvalidBinding);
                }
            }
            Some(LibraryContextTarget::PublicInterface { import }) => {
                if spec.host_context != Some(HostContextSpec::UiPublicPropertyNumber) {
                    return Err(DefinitionError::InvalidBinding);
                }
                let imported = self
                    .imports
                    .iter()
                    .find(|i| i.id == import)
                    .ok_or(DefinitionError::InvalidBinding)?;
                if binding_kind(imported.binding) != Some(BindingKind::Resource) {
                    return Err(DefinitionError::InvalidBinding);
                }
                let signature = &imported.signature;
                if signature.kind != InterfaceKind::Property
                    || signature.outputs.len() != 1
                    || signature.outputs[0].data_type != PinType::Number
                    || (spec
                        .capabilities
                        .iter()
                        .any(|cap| cap == "ui.public_property.write")
                        && (signature.inputs.len() != 1
                            || signature.inputs[0].data_type != PinType::Number))
                {
                    return Err(DefinitionError::InvalidBinding);
                }
            }
        }
        Ok(())
    }
    pub fn library_callable(
        &self,
        property: &LibraryCallProperty,
    ) -> Result<(&LibraryImport, &CallableSpec, &ExactCallableRef), DefinitionError> {
        let import = property
            .import
            .and_then(|id| self.library_imports.iter().find(|import| import.id == id))
            .ok_or_else(|| invalid("library call is unselected or references a missing import"))?;
        let (spec, reference) = import.callable(&property.function_id)?;
        Ok((import, spec, reference))
    }

    /// A library-call override belongs to this actual Definition's import address.
    /// The library-local contract default is validated separately against its LibrarySpec.
    pub fn validate_library_call_value(
        &self,
        import: LibraryImportId,
        ty: ScalarType,
        constraints: &ScalarConstraints,
        value: &AuthorValue,
    ) -> Result<LibraryAuthorValueCost, DefinitionError> {
        let expected = match ty {
            ScalarType::Named(type_id) => PinType::LibraryType { import, type_id },
            ty => crate::function_library::library_field_pin_type(ty).map_err(contract_error)?,
        };
        validate_library_author_field(
            value,
            expected,
            ty,
            constraints,
            AuthorTypeContext::Definition(self),
            Default::default(),
        )
        .map_err(contract_error)
    }
    pub fn normalize_library_call_value(
        &self,
        import: LibraryImportId,
        ty: ScalarType,
        constraints: &ScalarConstraints,
        value: &mut AuthorValue,
    ) -> Result<(), DefinitionError> {
        let expected = match ty {
            ScalarType::Named(type_id) => PinType::LibraryType { import, type_id },
            ty => crate::function_library::library_field_pin_type(ty).map_err(contract_error)?,
        };
        normalize_library_author_field(
            value,
            expected,
            ty,
            constraints,
            AuthorTypeContext::Definition(self),
            Default::default(),
        )
        .map_err(contract_error)?;
        Ok(())
    }
    /// After full owner-aware validation, produce a source-less library-local
    /// candidate for the frozen Core binding. No Source is accepted from the DTO.
    pub fn library_call_value_local(
        &self,
        import: LibraryImportId,
        ty: ScalarType,
        constraints: &ScalarConstraints,
        value: &AuthorValue,
    ) -> Result<AuthorValue, DefinitionError> {
        self.validate_library_call_value(import, ty, constraints, value)?;
        let mut value = value.clone();
        self.normalize_library_call_value(import, ty, constraints, &mut value)?;
        fn local(value: &mut AuthorValue) {
            match value {
                AuthorValue::Array { ty, items } => {
                    if let PinType::LibraryType { type_id, .. } = *ty {
                        *ty = PinType::NamedType(type_id);
                    }
                    for item in items {
                        local(item);
                    }
                }
                AuthorValue::Struct { ty, fields } => {
                    if let PinType::LibraryType { type_id, .. } = *ty {
                        *ty = PinType::NamedType(type_id);
                    }
                    for item in fields.values_mut() {
                        local(item);
                    }
                }
                AuthorValue::Enum { ty, .. } => {
                    if let PinType::LibraryType { type_id, .. } = *ty {
                        *ty = PinType::NamedType(type_id);
                    }
                }
                _ => {}
            }
        }
        local(&mut value);
        Ok(value)
    }

    /// Validate exact import publications and count the source contribution
    /// shared by the graph/port and library literal limits.
    pub fn validated_library_inventory(
        &self,
        limits: DefinitionLimits,
    ) -> Result<(usize, usize, usize), DefinitionError> {
        let mut ids = BTreeMap::new();
        let mut namespaces = BTreeMap::new();
        let mut sources = BTreeSet::new();
        let mut fields = 0usize;
        let mut literal_bytes = 0usize;
        let mut literal_nodes = 0usize;
        for import in &self.library_imports {
            if import.reference_owner.is_some() {
                return Err(invalid(
                    "author-local library imports cannot claim readonly reference ownership",
                ));
            }
            import.validate(limits)?;
            for function in &import.library.functions {
                for value in function
                    .inputs
                    .iter()
                    .chain(&function.outputs)
                    .filter_map(|f| f.default.as_ref())
                    .chain(
                        function
                            .parameters
                            .iter()
                            .filter_map(|f| f.default.as_ref()),
                    )
                {
                    let cost = library_author_value_copy_cost(value, Default::default())?;
                    literal_bytes = literal_bytes.saturating_add(cost.bytes);
                    literal_nodes = literal_nodes.saturating_add(cost.nodes);
                    if literal_bytes > 16 * 1024 * 1024 || literal_nodes > 131072 {
                        return Err(DefinitionError::Budget);
                    }
                }
            }
            let identity = import.library.identity();
            if ids
                .insert(identity.id.clone(), identity.namespace)
                .is_some_and(|old| old != identity.namespace)
                || namespaces
                    .insert(identity.namespace, identity.id.clone())
                    .is_some_and(|old| old != identity.id)
            {
                return Err(invalid("library identity/namespace relationship changed"));
            }
            if !sources.insert(import.source_key()?) {
                return Err(invalid("duplicate exact library source import"));
            }
            fields = fields.saturating_add(import.field_count());
        }
        Ok((fields, literal_bytes, literal_nodes))
    }
    pub(crate) fn validate_library_imports(
        &self,
        limits: DefinitionLimits,
    ) -> Result<(), DefinitionError> {
        let (fields, literal_bytes, literal_nodes) = self.validated_library_inventory(limits)?;
        let authored_ports = self
            .graphs
            .iter()
            .flat_map(|g| &g.data.nodes)
            .map(|n| n.pins.len())
            .sum::<usize>()
            .saturating_add(
                self.events
                    .iter()
                    .map(|event| event.parameters.len())
                    .sum::<usize>(),
            )
            .saturating_add(
                self.interfaces
                    .iter()
                    .map(|interface| interface.inputs.len() + interface.outputs.len())
                    .sum::<usize>(),
            );
        if fields.saturating_add(authored_ports) > limits.ports
            || self.total_text_bytes() > limits.text_bytes
        {
            return Err(DefinitionError::Budget);
        }
        let mut override_bytes = literal_bytes;
        let mut override_nodes = literal_nodes;
        for node in self.graphs.iter().flat_map(|graph| &graph.data.nodes) {
            let NodeProperty::LibraryCall(property) = &node.property else {
                continue;
            };
            property.validate_local()?;
            for value in property
                .input_overrides
                .values()
                .chain(property.parameter_overrides.values())
            {
                let cost = library_author_value_copy_cost(value, Default::default())?;
                override_bytes = override_bytes.saturating_add(cost.bytes);
                override_nodes = override_nodes.saturating_add(cost.nodes);
                if override_bytes > 16 * 1024 * 1024 || override_nodes > 131072 {
                    return Err(DefinitionError::Budget);
                }
            }
            if property.is_unselected() {
                continue;
            }
            let (import, spec, reference) = self.library_callable(property)?;
            property.validate_error_mode(spec, reference)?;
            self.validate_library_context_target(property)?;
            for (port, value) in &property.input_overrides {
                let field = spec
                    .inputs
                    .iter()
                    .find(|field| {
                        derive_port_id(
                            import.library.namespace,
                            &spec.id,
                            CallablePortRole::Input,
                            &field.key,
                        )
                        .ok()
                            == Some(*port)
                    })
                    .ok_or_else(|| invalid("library input override belongs to no input port"))?;
                self.validate_library_call_value(
                    import.id,
                    field.value_type,
                    &field.constraints,
                    value,
                )?;
            }
            for (id, value) in &property.parameter_overrides {
                let field = spec
                    .parameters
                    .iter()
                    .find(|field| {
                        derive_parameter_id(import.library.namespace, &spec.id, &field.key).ok()
                            == Some(*id)
                    })
                    .ok_or_else(|| invalid("library parameter override belongs to no parameter"))?;
                self.validate_library_call_value(
                    import.id,
                    field.value_type,
                    &field.constraints,
                    value,
                )?;
            }
        }
        Ok(())
    }
}

pub fn library_scalar_pin_type(ty: ScalarType) -> Result<PinType, DefinitionError> {
    match ty {
        ScalarType::Named(_) => Err(invalid("named field requires a real LibraryImportId")),
        ScalarType::Boolean => Ok(PinType::Boolean),
        ScalarType::Integer => Ok(PinType::Integer),
        ScalarType::Number | ScalarType::Number32 => Ok(PinType::Number),
        ScalarType::String => Ok(PinType::String),
        ScalarType::Bytes => Ok(PinType::Bytes),
        ScalarType::Color => Ok(PinType::Color),
        ScalarType::Vector => Ok(PinType::Vector),
    }
}
pub fn library_field_pin_type(import: LibraryImportId, ty: ScalarType) -> PinType {
    match ty {
        ScalarType::Named(type_id) => PinType::LibraryType { import, type_id },
        ScalarType::Boolean => PinType::Boolean,
        ScalarType::Integer => PinType::Integer,
        ScalarType::Number | ScalarType::Number32 => PinType::Number,
        ScalarType::String => PinType::String,
        ScalarType::Bytes => PinType::Bytes,
        ScalarType::Color => PinType::Color,
        ScalarType::Vector => PinType::Vector,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NodeSemantics {
    pub has_external_effect: bool,
    pub may_suspend: bool,
}

/// Uses declaration facts rather than treating every LibraryCall as pure or
/// effectful. An unresolved declaration is an error, never implicit purity.
pub fn node_semantics(
    definition: &BlueprintDefinition,
    node: &NodeData,
) -> Result<NodeSemantics, DefinitionError> {
    if let NodeProperty::LibraryCall(property) = &node.property {
        let (_, spec, _) = definition.library_callable(property)?;
        return Ok(NodeSemantics {
            has_external_effect: spec.effect == CallableEffect::Write,
            may_suspend: spec.call_kind == CallableKind::Task,
        });
    }
    let export = match &node.property {
        NodeProperty::Export(Some(id))
            if matches!(
                node.template,
                NodeTemplate::CallFunction | NodeTemplate::CallTask
            ) =>
        {
            Some(*id)
        }
        NodeProperty::Collection(property) if node.template == NodeTemplate::ForEach => {
            property.body
        }
        _ => None,
    };
    if let Some(export) = export {
        let export = definition
            .interfaces
            .iter()
            .find(|e| e.id == export)
            .ok_or_else(|| invalid("call semantics require an existing declaration"))?;
        return Ok(NodeSemantics {
            has_external_effect: export.purity != FunctionPurity::Pure,
            may_suspend: export.kind == InterfaceKind::Task,
        });
    }
    if matches!(
        node.template,
        NodeTemplate::CallFunction | NodeTemplate::CallTask | NodeTemplate::ForEach
    ) {
        return Err(invalid("call semantics require a selected declaration"));
    }
    let may_suspend = matches!(
        node.template,
        NodeTemplate::Delay
            | NodeTemplate::Timeline
            | NodeTemplate::WaitEvent
            | NodeTemplate::HostTask
            | NodeTemplate::SetPublicProperty
    ) || (node.template == NodeTemplate::PublicCall
        && match &node.property {
            NodeProperty::PublicInterface(p) => p
                .import
                .and_then(|id| definition.imports.iter().find(|i| i.id == id))
                .is_none_or(|i| i.signature.kind != InterfaceKind::Function),
            _ => true,
        });
    Ok(NodeSemantics {
        has_external_effect: node.template.has_external_effect(),
        may_suspend,
    })
}

#[cfg(test)]
mod tests;
