use super::*;
use std::collections::{BTreeMap, BTreeSet};

type Result<T = ()> = std::result::Result<T, LibraryValidationError>;

fn reject(code: LibraryErrorCode, path: &str, message: &str) -> LibraryValidationError {
    LibraryValidationError::new(code, path, message)
}

/// Allocation-free predicate shared by runtime and const SDK metadata gates.
pub const fn stable_key_valid(key: &str) -> bool {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || bytes[0] < b'a' || bytes[0] > b'z' {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if !((b >= b'a' && b <= b'z') || (b >= b'0' && b <= b'9') || b == b'_' || b == b'-') {
            return false;
        }
        i += 1;
    }
    true
}
pub fn validate_key(key: &str, path: &str) -> Result {
    if !stable_key_valid(key) {
        return Err(reject(
            LibraryErrorCode::InvalidIdentity,
            path,
            "expected stable ASCII key [a-z][a-z0-9_-]{0,63}",
        ));
    }
    Ok(())
}

fn library_id(id: &str, path: &str) -> Result {
    if id.len() > 128
        || !id.contains('.')
        || id.split('.').any(|part| validate_key(part, path).is_err())
    {
        return Err(reject(
            LibraryErrorCode::InvalidIdentity,
            path,
            "expected dotted stable library namespace, at most 128 bytes",
        ));
    }
    Ok(())
}

fn version(value: &str, path: &str) -> Result {
    let parts: Vec<_> = value.split('.').collect();
    if value.len() > 64
        || parts.len() != 3
        || parts.iter().any(|part| {
            part.is_empty()
                || (part.len() > 1 && part.starts_with('0'))
                || !part.bytes().all(|c| c.is_ascii_digit())
                || part.parse::<u64>().is_err()
        })
    {
        return Err(reject(
            LibraryErrorCode::InvalidIdentity,
            path,
            "expected exact major.minor.patch without leading zeros",
        ));
    }
    Ok(())
}

fn digest(value: &str, path: &str) -> Result {
    let Some(hex) = value.strip_prefix("sha256:") else {
        return Err(reject(
            LibraryErrorCode::InvalidIdentity,
            path,
            "expected sha256 digest",
        ));
    };
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    {
        return Err(reject(
            LibraryErrorCode::InvalidIdentity,
            path,
            "expected 64 lowercase hexadecimal digest digits",
        ));
    }
    Ok(())
}

fn label(value: &str, path: &str) -> Result {
    if value.trim().is_empty() || value.len() > 1024 {
        return Err(reject(
            LibraryErrorCode::InvalidValue,
            path,
            "label must be nonempty and at most 1024 UTF-8 bytes",
        ));
    }
    Ok(())
}

struct Budget {
    fields: usize,
    text: usize,
    limits: LibraryValidationLimits,
    default_bytes: usize,
    default_nodes: usize,
}

impl Budget {
    fn text(&mut self, text: &str, path: &str) -> Result {
        self.text = self.text.checked_add(text.len()).ok_or_else(|| {
            reject(
                LibraryErrorCode::BudgetExceeded,
                path,
                "text budget overflow",
            )
        })?;
        if self.text > self.limits.text_bytes {
            return Err(reject(
                LibraryErrorCode::BudgetExceeded,
                path,
                "library text budget exceeded",
            ));
        }
        Ok(())
    }

    fn field(&mut self, path: &str) -> Result {
        self.fields = self.fields.checked_add(1).ok_or_else(|| {
            reject(
                LibraryErrorCode::BudgetExceeded,
                path,
                "field budget overflow",
            )
        })?;
        if self.fields > self.limits.total_fields {
            return Err(reject(
                LibraryErrorCode::BudgetExceeded,
                path,
                "library field budget exceeded",
            ));
        }
        Ok(())
    }
}

impl ScalarConstraints {
    pub fn validate_for(&self, ty: ScalarType) -> Result {
        match self {
            Self::None => Ok(()),
            Self::Integer { min, max } if ty == ScalarType::Integer => {
                if min.zip(*max).is_some_and(|(min, max)| min > max) {
                    Err(reject(
                        LibraryErrorCode::InvalidValue,
                        "constraints",
                        "minimum exceeds maximum",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::Number { min, max }
                if matches!(ty, ScalarType::Number | ScalarType::Number32) =>
            {
                if min.into_iter().chain(max).any(|v| !v.is_finite())
                    || min.zip(*max).is_some_and(|(min, max)| min > max)
                {
                    Err(reject(
                        LibraryErrorCode::InvalidValue,
                        "constraints",
                        "numeric bounds must be finite and ordered",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::String { .. } if ty == ScalarType::String => Ok(()),
            Self::Bytes { max_bytes } if ty == ScalarType::Bytes => {
                if *max_bytes > MAX_FUNCTION_BYTES {
                    Err(reject(
                        LibraryErrorCode::BudgetExceeded,
                        "constraints",
                        "bytes maximum exceeds the 8 MiB runtime buffer limit",
                    ))
                } else {
                    Ok(())
                }
            }
            _ => Err(reject(
                LibraryErrorCode::InvalidType,
                "constraints",
                "constraints do not match declared scalar type",
            )),
        }
    }

    /// Borrowed admission before any String cloning. This is the same declared constraint policy.
    pub fn validate_string_value(&self, value: &str) -> Result {
        self.validate_for(ScalarType::String)?;
        if let Self::String { max_bytes } = self
            && value.len() > *max_bytes as usize
        {
            return Err(reject(
                LibraryErrorCode::InvalidValue,
                "value",
                "value violates declared constraints",
            ));
        }
        Ok(())
    }

    /// Shared descriptor-bound validation for defaults, inputs and complete outputs.
    /// Returns the canonical scalar; it performs no implicit type coercion.
    pub fn validate_value(&self, ty: ScalarType, value: &ScalarValue) -> Result<ScalarValue> {
        self.validate_for(ty)?;
        if ty == ScalarType::String
            && let ScalarValue::String(text) = value
        {
            self.validate_string_value(text)?;
            return Ok(ScalarValue::String(text.clone()));
        }
        let value = value.normalized_for(ty)?;
        let valid = match (self, &value) {
            (Self::Integer { min, max }, ScalarValue::Integer(v)) => {
                min.is_none_or(|min| *v >= min) && max.is_none_or(|max| *v <= max)
            }
            (Self::Number { min, max }, ScalarValue::Number(v)) => {
                min.is_none_or(|min| *v >= min) && max.is_none_or(|max| *v <= max)
            }
            (Self::String { max_bytes }, ScalarValue::String(v)) => v.len() <= *max_bytes as usize,
            (Self::None, _) => true,
            _ => false,
        };
        if !valid {
            return Err(reject(
                LibraryErrorCode::InvalidValue,
                "value",
                "value violates declared constraints",
            ));
        }
        Ok(value)
    }
}

impl CallableSpec {
    pub fn is_pure(&self) -> bool {
        self.effect != CallableEffect::Write
    }
    pub fn can_suspend(&self) -> bool {
        self.call_kind == CallableKind::Task
    }
    pub fn has_execution_pins(&self) -> bool {
        self.can_suspend() || !self.is_pure()
    }

    fn validate(&self, library: &str, types: &[TypeDeclaration], budget: &mut Budget) -> Result {
        let path = format!("functions.{}", self.id);
        validate_key(&self.id, &path)?;
        version(&self.version, &format!("{path}.version"))?;
        label(&self.name, &format!("{path}.name"))?;
        label(&self.category, &format!("{path}.category"))?;
        for text in [
            &self.id,
            &self.version,
            &self.name,
            &self.category,
            &self.description,
        ] {
            budget.text(text, &path)?;
        }
        if let Some(HostContextSpec::BoundObject { object_kind }) = self.host_context {
            let animator_task = object_kind == HostContextObjectKind::Animator
                && self.call_kind == CallableKind::Task
                && self.effect == CallableEffect::Write
                && self.parameters.is_empty()
                && self.errors.is_empty()
                && ((self.capabilities == ["animator.get_phase"]
                    && self.inputs.is_empty()
                    && self.outputs.len() == 1)
                    || (self.capabilities == ["animator.seek"]
                        && self.inputs.len() == 1
                        && self.outputs.is_empty()));
            if (!animator_task && self.call_kind != CallableKind::Function)
                || !matches!(self.effect, CallableEffect::Query | CallableEffect::Write)
                || self.state_model != CallableStateModel::Invocation
                || self
                    .inputs
                    .iter()
                    .chain(&self.outputs)
                    .any(|field| field.value_type != ScalarType::Number)
                || self
                    .parameters
                    .iter()
                    .any(|field| field.value_type != ScalarType::Number)
            {
                return Err(reject(
                    LibraryErrorCode::InvalidSemantics,
                    &path,
                    "bound object context requires a Query/Write Function with Number fields and invocation state",
                ));
            }
            budget.text("bound_object", &path)?;
            budget.text(object_kind.wire_name(), &path)?;
        }
        if self.host_context == Some(HostContextSpec::UiPublicPropertyNumber) {
            let read = self.effect == CallableEffect::Query
                && self.call_kind == CallableKind::Function
                && self.inputs.is_empty()
                && self.outputs.len() == 1
                && self.capabilities == ["ui.public_property.read"];
            let read_task = self.effect == CallableEffect::Write
                && self.call_kind == CallableKind::Task
                && self.inputs.is_empty()
                && self.outputs.len() == 1
                && self.capabilities == ["ui.public_property.read"];
            let write = self.effect == CallableEffect::Write
                && self.call_kind == CallableKind::Task
                && self.inputs.len() == 1
                && self.outputs.is_empty()
                && self.capabilities == ["ui.public_property.write"];
            if !(read || read_task || write)
                || !self.parameters.is_empty()
                || !self.errors.is_empty()
                || self
                    .inputs
                    .iter()
                    .chain(&self.outputs)
                    .any(|p| p.value_type != ScalarType::Number)
                || self.state_model != CallableStateModel::Invocation
            {
                return Err(reject(
                    LibraryErrorCode::InvalidSemantics,
                    &path,
                    "public Number context requires an exact read Function or write Task contract",
                ));
            }
            budget.text("ui_public_property_number", &path)?;
        }
        let query_function =
            self.effect == CallableEffect::Query && self.call_kind == CallableKind::Function;
        if (self.query_epoch == QueryEpoch::HostEpoch) != query_function {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "only Query Function requires host_epoch; other calls require none",
            ));
        }
        if self.effect == CallableEffect::Compute
            && self.call_kind == CallableKind::Function
            && self.determinism != CallableDeterminism::InputDeterministic
        {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "compute Function must be input_deterministic in scalar v1",
            ));
        }
        if self.effect == CallableEffect::Compute
            && self.call_kind == CallableKind::Function
            && !self.capabilities.is_empty()
        {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "compute Function cannot request host capabilities",
            ));
        }
        if self.effect != CallableEffect::Compute
            && self.determinism != CallableDeterminism::Unspecified
        {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "host query and write calls cannot promise input determinism",
            ));
        }
        if self.effect != CallableEffect::Compute && self.capabilities.is_empty() {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "host query and write calls require explicit capabilities",
            ));
        }
        if self.capabilities.len() > budget.limits.capabilities_per_callable
            || self.errors.len() > budget.limits.errors_per_callable
        {
            return Err(reject(
                LibraryErrorCode::BudgetExceeded,
                &path,
                "callable capability or error count exceeded",
            ));
        }
        let mut capabilities = BTreeSet::new();
        for capability in &self.capabilities {
            library_id(capability, &format!("{path}.capabilities"))?;
            budget.text(capability, &path)?;
            if !capabilities.insert(capability) {
                return Err(reject(
                    LibraryErrorCode::DuplicateIdentity,
                    &path,
                    "duplicate capability",
                ));
            }
        }
        let mut errors = BTreeSet::new();
        let prefix = format!("{library}.");
        for error in &self.errors {
            let Some(key) = error.code.strip_prefix(&prefix) else {
                return Err(reject(
                    LibraryErrorCode::InvalidIdentity,
                    &path,
                    "business error must use the library namespace",
                ));
            };
            validate_key(key, &format!("{path}.errors"))?;
            label(&error.name, &format!("{path}.errors.name"))?;
            if error.retryable {
                return Err(reject(
                    LibraryErrorCode::InvalidSemantics,
                    &path,
                    "scalar v1 does not enable retries",
                ));
            }
            for text in [&error.code, &error.name, &error.description] {
                budget.text(text, &path)?;
            }
            if !errors.insert(&error.code) {
                return Err(reject(
                    LibraryErrorCode::DuplicateIdentity,
                    &path,
                    "duplicate business error code",
                ));
            }
        }
        for count in [self.inputs.len(), self.parameters.len(), self.outputs.len()] {
            if count > budget.limits.fields_per_group {
                return Err(reject(
                    LibraryErrorCode::BudgetExceeded,
                    &path,
                    "callable field group budget exceeded",
                ));
            }
        }
        let mut keys = BTreeSet::new();
        for field in self.inputs.iter().chain(&self.outputs) {
            if !keys.insert(&field.key) {
                return Err(reject(
                    LibraryErrorCode::DuplicateIdentity,
                    &path,
                    "stable field keys must be unique across inputs, parameters and outputs",
                ));
            }
            validate_field(
                &field.key,
                &field.name,
                field.value_type,
                field.default.as_ref(),
                &field.constraints,
                types,
                budget,
                &path,
            )?;
        }
        for field in &self.parameters {
            if matches!(field.value_type, ScalarType::Bytes) {
                return Err(reject(
                    LibraryErrorCode::InvalidSemantics,
                    &path,
                    "Bytes cannot be persistent parameters",
                ));
            }
            if !keys.insert(&field.key) {
                return Err(reject(
                    LibraryErrorCode::DuplicateIdentity,
                    &path,
                    "stable field keys must be unique across inputs, parameters and outputs",
                ));
            }
            validate_field(
                &field.key,
                &field.name,
                field.value_type,
                field.default.as_ref(),
                &field.constraints,
                types,
                budget,
                &path,
            )?;
        }
        if self.outputs.iter().any(|field| field.default.is_some()) {
            return Err(reject(
                LibraryErrorCode::InvalidSemantics,
                &path,
                "output ports cannot declare defaults",
            ));
        }
        Ok(())
    }
}

fn validate_field(
    key: &str,
    name: &str,
    ty: ScalarType,
    default: Option<&AuthorValue>,
    constraints: &ScalarConstraints,
    types: &[TypeDeclaration],
    budget: &mut Budget,
    parent: &str,
) -> Result {
    let path = format!("{parent}.fields.{key}");
    validate_key(key, &path)?;
    label(name, &path)?;
    budget.field(&path)?;
    budget.text(key, &path)?;
    budget.text(name, &path)?;
    constraints.validate_for(ty).map_err(|mut error| {
        error.path = path.clone();
        error
    })?;
    if ty == ScalarType::Bytes && default.is_some() {
        return Err(reject(
            LibraryErrorCode::InvalidSemantics,
            &path,
            "Bytes cannot declare persistent defaults",
        ));
    }
    if let Some(value) = default {
        let limits = LibraryAuthorValueLimits {
            string_bytes: budget.limits.default_string_bytes.min(64 * 1024),
            ..Default::default()
        };
        let cost = validate_library_author_field(
            value,
            library_field_pin_type(ty)?,
            ty,
            constraints,
            crate::AuthorTypeContext::Library(types),
            limits,
        )
        .map_err(|mut e| {
            e.path = path.clone();
            e
        })?;
        budget.default_bytes = budget
            .default_bytes
            .checked_add(cost.bytes)
            .filter(|n| *n <= 16 * 1024 * 1024)
            .ok_or_else(|| {
                reject(
                    LibraryErrorCode::BudgetExceeded,
                    &path,
                    "aggregate default byte budget exceeded",
                )
            })?;
        budget.default_nodes = budget
            .default_nodes
            .checked_add(cost.nodes)
            .filter(|n| *n <= 131072)
            .ok_or_else(|| {
                reject(
                    LibraryErrorCode::BudgetExceeded,
                    &path,
                    "aggregate default node budget exceeded",
                )
            })?;
        budget.text = budget
            .text
            .checked_add(cost.text_bytes)
            .filter(|n| *n <= budget.limits.text_bytes)
            .ok_or_else(|| {
                reject(
                    LibraryErrorCode::BudgetExceeded,
                    &path,
                    "library text budget exceeded",
                )
            })?;
    }
    Ok(())
}

impl LibrarySpec {
    pub fn identity(&self) -> LibraryIdentity {
        LibraryIdentity {
            id: self.id.clone(),
            namespace: self.namespace,
            version: self.version.clone(),
        }
    }

    pub fn validate(&self, limits: LibraryValidationLimits) -> Result {
        if self.schema_id != FUNCTION_LIBRARY_SCHEMA_ID
            || self.schema_version != FUNCTION_LIBRARY_SCHEMA_VERSION
        {
            return Err(reject(
                LibraryErrorCode::UnsupportedSchema,
                "schema",
                "unsupported function library format identity/version",
            ));
        }
        library_id(&self.id, "id")?;
        version(&self.version, "version")?;
        label(&self.name, "name")?;
        if self.functions.len() > limits.functions {
            return Err(reject(
                LibraryErrorCode::BudgetExceeded,
                "functions",
                "library function count exceeded",
            ));
        }
        let mut budget = Budget {
            fields: 0,
            text: 0,
            limits,
            default_bytes: 0,
            default_nodes: 0,
        };
        for text in [
            &self.schema_id,
            &self.id,
            &self.version,
            &self.name,
            &self.description,
        ] {
            budget.text(text, "library")?;
        }
        crate::validate_library_type_table(
            &self.types,
            crate::DefinitionLimits {
                declarations: 64,
                ports: limits.total_fields,
                text_bytes: limits.text_bytes,
                ..Default::default()
            },
        )
        .map_err(|error| reject(LibraryErrorCode::InvalidType, "types", &error.to_string()))?;
        for declaration in &self.types {
            budget.text(&declaration.name, "types")?;
            match &declaration.body {
                crate::TypeDeclarationKind::Array { .. } => {}
                crate::TypeDeclarationKind::Struct { fields } => {
                    for field in fields {
                        budget.field("types.fields")?;
                        budget.text(&field.name, "types.fields")?;
                    }
                }
                crate::TypeDeclarationKind::Enum { variants } => {
                    for variant in variants {
                        budget.field("types.variants")?;
                        budget.text(&variant.name, "types.variants")?;
                    }
                }
            }
        }
        let mut ids = BTreeSet::new();
        for function in &self.functions {
            if !ids.insert(&function.id) {
                return Err(reject(
                    LibraryErrorCode::DuplicateIdentity,
                    "functions",
                    "duplicate function ID",
                ));
            }
            function.validate(&self.id, &self.types, &mut budget)?;
            for ty in function
                .inputs
                .iter()
                .chain(&function.outputs)
                .map(|f| f.value_type)
                .chain(function.parameters.iter().map(|f| f.value_type))
            {
                if let ScalarType::Named(id) = ty
                    && !self.types.iter().any(|declaration| declaration.id == id)
                {
                    return Err(reject(
                        LibraryErrorCode::InvalidType,
                        "functions.fields",
                        "named field declaration missing from owning library",
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Catalogs may hold multiple releases, but a library's namespace is immutable
/// and the same namespace cannot be republished under another logical library ID.
pub fn validate_catalog_identities(libraries: &[LibraryIdentity]) -> Result {
    let mut ids = BTreeMap::new();
    let mut namespaces = BTreeMap::new();
    let mut releases = BTreeSet::new();
    for library in libraries {
        library_id(&library.id, "library.id")?;
        version(&library.version, "library.version")?;
        if ids
            .insert(&library.id, library.namespace)
            .is_some_and(|old| old != library.namespace)
            || namespaces
                .insert(library.namespace, &library.id)
                .is_some_and(|old| old != &library.id)
        {
            return Err(reject(
                LibraryErrorCode::IdentityMismatch,
                "library.namespace",
                "library ID and namespace must retain a one-to-one relationship",
            ));
        }
        if !releases.insert((&library.id, &library.version)) {
            return Err(reject(
                LibraryErrorCode::DuplicateIdentity,
                "library.version",
                "duplicate library release",
            ));
        }
    }
    Ok(())
}

impl LibraryIdentity {
    /// Validates identity shape only. Admission still verifies the frozen
    /// library contract and immutable publication through the owning resolver.
    pub fn validate(&self) -> Result {
        library_id(&self.id, "id")?;
        version(&self.version, "version")
    }
}

impl ExactCallableRef {
    /// Checks reference shape, not the content hash or authenticity of the source.
    pub fn validate(&self) -> Result {
        library_id(&self.identity.library.id, "identity.library.id")?;
        version(&self.identity.library.version, "identity.library.version")?;
        validate_key(&self.identity.function_id, "identity.function_id")?;
        version(&self.identity.contract_version, "identity.contract_version")?;
        digest(&self.identity.contract_digest, "identity.contract_digest")?;
        match &self.implementation {
            ImplementationRef::Builtin {
                implementation_release,
                targets,
            } => {
                if implementation_release.is_empty()
                    || implementation_release.len() > 128
                    || !implementation_release
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    || targets.is_empty()
                    || targets.len() > 2
                    || targets.iter().collect::<BTreeSet<_>>().len() != targets.len()
                {
                    return Err(reject(
                        LibraryErrorCode::InvalidImplementation,
                        "implementation",
                        "builtin release and distinct supported targets are required",
                    ));
                }
            }
            ImplementationRef::Wasm {
                package_digest,
                module_digest,
                abi_version,
                profile,
                ..
            } => {
                digest(package_digest, "implementation.package_digest")?;
                digest(module_digest, "implementation.module_digest")?;
                if *abi_version != 1
                    || !matches!(
                        profile.as_str(),
                        SCALAR_WASM_PROFILE
                            | BUFFER_WASM_PROFILE
                            | TYPED_WASM_PROFILE
                            | HOST_TASK_WASM_PROFILE
                            | PUBLIC_NUMBER_TASK_WASM_PROFILE
                            | ANIMATOR_TASK_WASM_PROFILE
                            | SYNC_NUMBER_WASM_PROFILE
                            | SYNC_NUMBER_ERRORS_WASM_PROFILE
                    )
                {
                    return Err(reject(
                        LibraryErrorCode::InvalidImplementation,
                        "implementation",
                        "unsupported WASM ABI/profile",
                    ));
                }
            }
        }
        Ok(())
    }

    /// `verified_contract_digest` must be computed from the real authorized spec
    /// by the resolver. This pure layer deliberately contains no hashing or I/O.
    pub fn validate_against_library(
        &self,
        library: &LibrarySpec,
        verified_contract_digest: &str,
        limits: LibraryValidationLimits,
    ) -> Result {
        self.validate()?;
        library.validate(limits)?;
        digest(verified_contract_digest, "verified_contract_digest")?;
        let function = library
            .functions
            .iter()
            .find(|function| function.id == self.identity.function_id);
        if library.identity() != self.identity.library
            || function.is_none_or(|function| function.version != self.identity.contract_version)
            || self.identity.contract_digest != verified_contract_digest
        {
            return Err(reject(
                LibraryErrorCode::IdentityMismatch,
                "identity",
                "resolved library/function/contract does not match exact reference",
            ));
        }
        if let ImplementationRef::Wasm { profile, .. } = &self.implementation {
            validate_wasm_callable_in_library(
                library,
                function.expect("checked function presence"),
                profile,
            )?;
        }
        Ok(())
    }
}

/// Shared profile gate for an actual resolved callable and its owning type table.
/// Other callables may have independent Native implementations.
pub fn validate_wasm_callable_in_library(
    library: &LibrarySpec,
    function: &CallableSpec,
    profile: &str,
) -> Result {
    if profile != TYPED_WASM_PROFILE && !library.types.is_empty() {
        return Err(reject(
            LibraryErrorCode::InvalidImplementation,
            "types",
            "scalar/buffer WASM profiles cannot publish named type tables",
        ));
    }
    validate_wasm_callable(function, profile)
}
/// A static module publishes only WASM callables, so all its functions use this profile.
pub fn validate_wasm_library_profile(library: &LibrarySpec, profile: &str) -> Result {
    for function in &library.functions {
        validate_wasm_callable_in_library(library, function, profile)?;
    }
    Ok(())
}
/// Author snapshots and exact resolved calls share the same profile semantics.
pub(crate) fn validate_wasm_callable(function: &CallableSpec, profile: &str) -> Result {
    if matches!(
        profile,
        SYNC_NUMBER_WASM_PROFILE | SYNC_NUMBER_ERRORS_WASM_PROFILE
    ) {
        let number = |ports: &[CallablePortSpec]| {
            ports.len() == 1 && ports[0].value_type == ScalarType::Number
        };
        if function.call_kind != CallableKind::Function
            || function.effect != CallableEffect::Compute
            || function.state_model != CallableStateModel::Invocation
            || function.determinism != CallableDeterminism::InputDeterministic
            || function.query_epoch != QueryEpoch::None
            || function.host_context.is_some()
            || !function.capabilities.is_empty()
            || (function.errors.is_empty() != (profile == SYNC_NUMBER_WASM_PROFILE))
            || (profile == SYNC_NUMBER_ERRORS_WASM_PROFILE
                && function.errors.iter().any(|error| {
                    error.description.len() > 4096
                        || error.code.len().saturating_add(error.description.len()) > 4096
                }))
            || !function.parameters.is_empty()
            || !number(&function.inputs)
            || !number(&function.outputs)
        {
            return Err(reject(
                LibraryErrorCode::InvalidImplementation,
                "implementation.profile",
                "sync Number requires one Number input/output, deterministic invocation compute Function, no Host/parameters; errors must match the explicit profile",
            ));
        }
        return Ok(());
    }
    if profile != TYPED_WASM_PROFILE
        && (function
            .inputs
            .iter()
            .chain(&function.outputs)
            .any(|field| {
                matches!(
                    field.value_type,
                    ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector
                )
            })
            || function.parameters.iter().any(|field| {
                matches!(
                    field.value_type,
                    ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector
                )
            }))
    {
        return Err(reject(
            LibraryErrorCode::InvalidImplementation,
            "implementation",
            "named fields require a typed profile; scalar/buffer reject them",
        ));
    }
    if profile == ANIMATOR_TASK_WASM_PROFILE {
        let read = function.capabilities == ["animator.get_phase"]
            && function.inputs.is_empty()
            && function.outputs.len() == 1;
        let seek = function.capabilities == ["animator.seek"]
            && function.inputs.len() == 1
            && function.outputs.is_empty();
        if !(read || seek)
            || function.call_kind != CallableKind::Task
            || function.effect != CallableEffect::Write
            || function.host_context
                != Some(HostContextSpec::BoundObject {
                    object_kind: HostContextObjectKind::Animator,
                })
            || function.query_epoch != QueryEpoch::None
            || function.state_model != CallableStateModel::Invocation
            || !function.parameters.is_empty()
            || !function.errors.is_empty()
            || function
                .inputs
                .iter()
                .chain(&function.outputs)
                .any(|p| p.value_type != ScalarType::Number)
        {
            return Err(reject(
                LibraryErrorCode::InvalidImplementation,
                "implementation.profile",
                "Animator Task requires exact read or seek Number contract",
            ));
        }
        return Ok(());
    }
    if profile == PUBLIC_NUMBER_TASK_WASM_PROFILE {
        let read = function.capabilities == ["ui.public_property.read"]
            && function.inputs.is_empty()
            && function.outputs.len() == 1;
        let write = function.capabilities == ["ui.public_property.write"]
            && function.inputs.len() == 1
            && function.outputs.is_empty();
        if !(read || write)
            || function.call_kind != CallableKind::Task
            || function.effect != CallableEffect::Write
            || function.query_epoch != QueryEpoch::None
            || function.state_model != CallableStateModel::Invocation
            || function.host_context != Some(HostContextSpec::UiPublicPropertyNumber)
            || !function.parameters.is_empty()
            || !function.errors.is_empty()
            || function
                .inputs
                .iter()
                .chain(&function.outputs)
                .any(|p| p.value_type != ScalarType::Number)
        {
            return Err(reject(
                LibraryErrorCode::InvalidImplementation,
                "implementation.profile",
                "public Number guest requires exact once-only read or write Task",
            ));
        }
        return Ok(());
    }
    if profile == HOST_TASK_WASM_PROFILE {
        if function.call_kind != CallableKind::Task
            || function.effect != CallableEffect::Compute
            || function.host_context.is_some()
            || function.state_model != CallableStateModel::Invocation
            || function.query_epoch != QueryEpoch::None
            || function.capabilities != [HOST_PROGRESS_CAPABILITY]
            || function
                .inputs
                .iter()
                .chain(&function.outputs)
                .any(|p| p.value_type == ScalarType::Bytes)
            || function
                .parameters
                .iter()
                .any(|p| p.value_type == ScalarType::Bytes)
        {
            return Err(reject(
                LibraryErrorCode::InvalidImplementation,
                "implementation.profile",
                "Host Task requires invocation scalar compute Task and exact progress capability",
            ));
        }
        return Ok(());
    }
    if !matches!(
        profile,
        SCALAR_WASM_PROFILE
            | BUFFER_WASM_PROFILE
            | TYPED_WASM_PROFILE
            | HOST_TASK_WASM_PROFILE
            | PUBLIC_NUMBER_TASK_WASM_PROFILE
            | ANIMATOR_TASK_WASM_PROFILE
    ) || function.call_kind != CallableKind::Task
        || function.effect != CallableEffect::Compute
        || !function.capabilities.is_empty()
        || function.host_context.is_some()
    {
        return Err(reject(
            LibraryErrorCode::InvalidImplementation,
            "implementation",
            "WASM profiles require host-free compute Task",
        ));
    }
    if matches!(profile, SCALAR_WASM_PROFILE | TYPED_WASM_PROFILE)
        && function
            .inputs
            .iter()
            .chain(&function.outputs)
            .any(|port| port.value_type == ScalarType::Bytes)
    {
        return Err(reject(
            LibraryErrorCode::InvalidImplementation,
            "implementation.profile",
            &format!("Bytes is unsupported by {profile}"),
        ));
    }
    Ok(())
}
