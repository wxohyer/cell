//! Frozen scalar library bindings and the checked boundary shared by VM and hosts.
use crate::{NamedValues, SourceLocation, Value, ValueType};
use blueprint_definition::function_library::*;
use blueprint_definition::{FieldId, LibraryErrorMode, PortId, library_error_port_id};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LibraryCallErrorKind {
    Unavailable,
    Permission,
    Input,
    Business,
    Budget,
    Trap,
    Timeout,
    Cancelled,
    Output,
    Protocol,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryCallError {
    pub kind: LibraryCallErrorKind,
    pub code: String,
    pub message: String,
    pub field: Option<String>,
    pub reference: Option<ExactCallableRef>,
    pub source: Option<SourceLocation>,
}
impl LibraryCallError {
    pub fn new(kind: LibraryCallErrorKind, code: &str, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: bounded(code.to_owned(), 256),
            message: bounded(message.into(), 4096),
            field: None,
            reference: None,
            source: None,
        }
    }
    pub fn unavailable() -> Self {
        Self::new(
            LibraryCallErrorKind::Unavailable,
            "cell.library.unavailable",
            "library adapter is unavailable",
        )
    }
    pub fn retained_bytes(&self) -> usize {
        self.code
            .len()
            .saturating_add(self.message.len())
            .saturating_add(self.field.as_ref().map_or(0, String::len))
            .saturating_add(1024)
    }
    pub fn attributed(
        mut self,
        call: &CompiledLibraryCall,
        source: Option<SourceLocation>,
    ) -> Self {
        if self.kind == LibraryCallErrorKind::Business
            && (!call.spec.errors.iter().any(|e| e.code == self.code)
                || self.field.as_ref().is_some_and(|key| {
                    !call
                        .spec
                        .inputs
                        .iter()
                        .chain(&call.spec.outputs)
                        .any(|p| &p.key == key)
                        && !call.spec.parameters.iter().any(|p| &p.key == key)
                }))
        {
            self = Self::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.undeclared_error",
                "adapter returned an undeclared business error or field",
            );
        }
        // Validate identity before bounding diagnostic text. Truncation must not
        // turn an unknown field into a different, declared 64-byte field.
        self.code = bounded(self.code, 256);
        self.message = bounded(self.message, 4096);
        self.field = self.field.map(|f| bounded(f, 64));
        self.reference = Some(call.reference.clone());
        self.source = source;
        self
    }
}
fn bounded(mut text: String, max: usize) -> String {
    if text.len() > max {
        let mut end = max;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}
impl std::fmt::Display for LibraryCallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for LibraryCallError {}

/// Fields are private: signature, effect and stable port mapping are constructed together.
#[derive(Clone, Debug, PartialEq)]
pub struct CompiledLibraryCall {
    error_mode: LibraryErrorMode,
    context_target: Option<blueprint_definition::BindingId>,
    public_context_import: Option<blueprint_definition::ImportId>,
    reference: ExactCallableRef,
    spec: CallableSpec,
    inputs: BTreeMap<PortId, CallablePortSpec>,
    outputs: BTreeMap<PortId, CallablePortSpec>,
    parameters: BTreeMap<FieldId, blueprint_definition::AuthorValue>,
    resolved_parameters: BTreeMap<FieldId, ValueType>,
    retained: usize,
    // Runtime projection of the exact package already resolved by the compiler.
    package_source: Option<blueprint_definition::LibraryPackageSource>,
    type_source: Option<std::sync::Arc<crate::LibraryTypeSource>>,
    resolved_inputs: BTreeMap<PortId, ValueType>,
    resolved_outputs: BTreeMap<PortId, ValueType>,
}
impl CompiledLibraryCall {
    /// The resolver supplies a digest already verified against authorized contract bytes.
    pub fn new(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, blueprint_definition::AuthorValue>,
    ) -> Result<Self, LibraryCallError> {
        Self::new_with_source(
            reference,
            library,
            verified_digest,
            overrides,
            None,
            None,
            None,
        )
    }
    pub fn new_typed(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, blueprint_definition::AuthorValue>,
        source: std::sync::Arc<crate::LibraryTypeSource>,
    ) -> Result<Self, LibraryCallError> {
        Self::new_with_source(
            reference,
            library,
            verified_digest,
            overrides,
            Some(source),
            None,
            None,
        )
    }
    /// Atomically freeze a scalar bound-object call. Target IDs are symbols,
    /// not runtime handles; Runtime resolves them through the actual instance plan.
    pub fn new_bound(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, blueprint_definition::AuthorValue>,
        target: blueprint_definition::BindingId,
    ) -> Result<Self, LibraryCallError> {
        Self::new_with_source(
            reference,
            library,
            verified_digest,
            overrides,
            None,
            Some(target),
            None,
        )
    }
    /// Atomically bind a public Number declaration. The actual receiver stays a Host pin.
    pub fn new_public_property(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, blueprint_definition::AuthorValue>,
        import: blueprint_definition::ImportId,
    ) -> Result<Self, LibraryCallError> {
        Self::new_with_source(
            reference,
            library,
            verified_digest,
            overrides,
            None,
            None,
            Some(import),
        )
    }
    pub fn public_context_import(&self) -> Option<blueprint_definition::ImportId> {
        self.public_context_import
    }
    pub fn context_target(&self) -> Option<blueprint_definition::BindingId> {
        self.context_target
    }
    fn new_with_source(
        reference: ExactCallableRef,
        library: &LibrarySpec,
        verified_digest: &str,
        overrides: BTreeMap<String, blueprint_definition::AuthorValue>,
        type_source: Option<std::sync::Arc<crate::LibraryTypeSource>>,
        context_target: Option<blueprint_definition::BindingId>,
        public_context_import: Option<blueprint_definition::ImportId>,
    ) -> Result<Self, LibraryCallError> {
        let bad = |message: String| {
            LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.binding",
                message,
            )
        };
        reference
            .validate_against_library(library, verified_digest, Default::default())
            .map_err(binding_validation_error)?;
        let spec = library
            .functions
            .iter()
            .find(|f| f.id == reference.identity.function_id)
            .expect("validated function");
        match (&spec.host_context, context_target, public_context_import) {
            (None, None, None) => {}
            (
                Some(HostContextSpec::BoundObject {
                    object_kind: HostContextObjectKind::UiWidget | HostContextObjectKind::Animator,
                }),
                Some(_),
                None,
            ) if type_source.is_none()
                && matches!(reference.implementation, ImplementationRef::Builtin { .. })
                && spec.call_kind == CallableKind::Function
                && matches!(spec.effect, CallableEffect::Query | CallableEffect::Write) => {}
            (
                Some(HostContextSpec::BoundObject {
                    object_kind: HostContextObjectKind::Animator,
                }),
                Some(_),
                None,
            ) if type_source.is_none()
                && spec.call_kind == CallableKind::Task
                && spec.effect == CallableEffect::Write
                && matches!(
                    &reference.implementation,
                    ImplementationRef::Wasm { profile, .. }
                        if profile == ANIMATOR_TASK_WASM_PROFILE
                ) => {}
            (Some(HostContextSpec::UiPublicPropertyNumber), None, Some(_))
                if type_source.is_none()
                    && (matches!(reference.implementation, ImplementationRef::Builtin { .. })
                        || matches!(
                            &reference.implementation,
                            ImplementationRef::Wasm { profile, .. }
                                if profile == PUBLIC_NUMBER_TASK_WASM_PROFILE
                        )) => {}
            _ => {
                return Err(bad(
                    "bound context requires one scalar Builtin Function target".into(),
                ));
            }
        }
        if overrides
            .keys()
            .any(|key| !spec.parameters.iter().any(|p| &p.key == key))
        {
            return Err(bad("unknown library parameter override".into()));
        }
        if let Some(source) = &type_source {
            let publication_ok = match (source.publication(), &reference.implementation) {
                (
                    crate::LibraryTypePublication::Builtin { release, targets },
                    ImplementationRef::Builtin {
                        implementation_release,
                        targets: actual,
                    },
                ) => {
                    release == implementation_release && {
                        let mut actual = actual.clone();
                        actual.sort();
                        &actual == targets
                    }
                }
                (
                    crate::LibraryTypePublication::Wasm { package_digest },
                    ImplementationRef::Wasm {
                        package_digest: actual,
                        ..
                    },
                ) => package_digest == actual,
                _ => false,
            };
            if !publication_ok {
                return Err(bad("library type and callable publication differ".into()));
            }
            if source.identity() != &library.identity() {
                return Err(bad("library type source identity differs".into()));
            }
            crate::compile_library_type_table(source, &library.types).map_err(&bad)?;
        }
        let resolve = |p: &CallablePortSpec| -> Result<ValueType, LibraryCallError> {
            match p.value_type {
                ScalarType::Named(id) => {
                    let source = type_source.as_ref().ok_or_else(|| {
                        bad("Named library port requires actual type source context".into())
                    })?;
                    if !matches!(p.constraints, ScalarConstraints::None)
                        || !library.types.iter().any(|ty| ty.id == id)
                    {
                        return Err(bad(
                            "Named port has invalid declaration/default/constraint".into()
                        ));
                    }
                    Ok(ValueType::Typed(crate::TypeKey {
                        source: crate::TypeSource::Library(source.clone()),
                        id,
                    }))
                }
                ty => runtime_scalar_type(ty),
            }
        };
        let resolve_parameter = |ty: ScalarType| -> Result<ValueType, LibraryCallError> {
            match ty {
                ScalarType::Named(id) => Ok(ValueType::Typed(crate::TypeKey {
                    source: crate::TypeSource::Library(
                        type_source
                            .as_ref()
                            .ok_or_else(|| {
                                bad("Named parameter requires actual type source context".into())
                            })?
                            .clone(),
                    ),
                    id,
                })),
                ty => runtime_scalar_type(ty),
            }
        };
        let context = blueprint_definition::AuthorTypeContext::Library(&library.types);
        let mut retained = binding_spec_bytes(spec)?.saturating_add(std::mem::size_of::<
            Option<blueprint_definition::LibraryPackageSource>,
        >());
        if context_target.is_some() || public_context_import.is_some() {
            retained = retained.saturating_add(
                std::mem::size_of::<blueprint_definition::BindingId>()
                    + std::mem::size_of::<HostContextSpec>()
                    + 64,
            );
        }
        // Inspect all borrowed candidates before cloning a contract or any default.
        for p in &spec.parameters {
            let value = overrides
                .get(&p.key)
                .or(p.default.as_ref())
                .ok_or_else(|| bad("required library parameter missing".into()))?;
            let cost = validate_library_author_field(
                value,
                library_field_pin_type(p.value_type).map_err(|e| bad(e.to_string()))?,
                p.value_type,
                &p.constraints,
                context,
                Default::default(),
            )
            .map_err(binding_validation_error)?;
            resolve_parameter(p.value_type)?;
            retained = retained.saturating_add(cost.bytes).saturating_add(2048);
        }
        if retained > 1024 * 1024 {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.binding_budget",
                "library binding exceeds byte budget",
            ));
        }
        for p in spec.inputs.iter().chain(&spec.outputs) {
            resolve(p)?;
        }
        let ports = |role,
                     list: &[CallablePortSpec]|
         -> Result<BTreeMap<PortId, CallablePortSpec>, LibraryCallError> {
            list.iter()
                .map(|p| {
                    Ok((
                        derive_port_id(library.namespace, &spec.id, role, &p.key)
                            .map_err(|e| bad(e.to_string()))?,
                        p.clone(),
                    ))
                })
                .collect()
        };
        let inputs = ports(CallablePortRole::Input, &spec.inputs)?;
        let outputs = ports(CallablePortRole::Output, &spec.outputs)?;
        let resolved_inputs = inputs
            .iter()
            .map(|(id, p)| Ok((*id, resolve(p)?)))
            .collect::<Result<_, LibraryCallError>>()?;
        let resolved_outputs = outputs
            .iter()
            .map(|(id, p)| Ok((*id, resolve(p)?)))
            .collect::<Result<_, LibraryCallError>>()?;
        let mut parameters = BTreeMap::new();
        let mut resolved_parameters = BTreeMap::new();
        for p in &spec.parameters {
            let mut value = overrides
                .get(&p.key)
                .or(p.default.as_ref())
                .expect("preflight default")
                .clone();
            normalize_library_author_field(
                &mut value,
                library_field_pin_type(p.value_type).map_err(|e| bad(e.to_string()))?,
                p.value_type,
                &p.constraints,
                context,
                Default::default(),
            )
            .map_err(binding_validation_error)?;
            let id = derive_parameter_id(library.namespace, &spec.id, &p.key)
                .map_err(|e| bad(e.to_string()))?;
            resolved_parameters.insert(id, resolve_parameter(p.value_type)?);
            parameters.insert(id, value);
        }
        let call = Self {
            error_mode: LibraryErrorMode::Propagate,
            context_target,
            public_context_import,
            reference,
            spec: spec.clone(),
            inputs,
            outputs,
            parameters,
            resolved_parameters,
            retained,
            package_source: type_source
                .as_ref()
                .and_then(|source| source.package_source()),
            type_source,
            resolved_inputs,
            resolved_outputs,
        };
        if call.retained_bytes() > 1024 * 1024 {
            return Err(bad("library binding exceeds byte budget".into()));
        }
        Ok(call)
    }
    pub fn reference(&self) -> &ExactCallableRef {
        &self.reference
    }
    pub fn spec(&self) -> &CallableSpec {
        &self.spec
    }
    /// Preserve the compiler's exact Project/asset/revision resolution without
    /// adding author authority. CellId already enforces non-nil identity.
    pub fn with_package_source(
        mut self,
        source: Option<blueprint_definition::LibraryPackageSource>,
    ) -> Result<Self, LibraryCallError> {
        if (matches!(
            self.reference.implementation,
            ImplementationRef::Builtin { .. }
        ) && source.is_some())
            || self
                .type_source
                .as_ref()
                .is_some_and(|types| types.package_source() != source)
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.package_source",
                "call package source differs from its implementation or nominal type source",
            ));
        }
        self.package_source = source;
        Ok(self)
    }
    pub fn package_source(&self) -> Option<blueprint_definition::LibraryPackageSource> {
        self.package_source
    }
    /// Capture is a checked calling mode, not part of the external success ABI.
    pub fn with_error_mode(mut self, mode: LibraryErrorMode) -> Result<Self, LibraryCallError> {
        if mode == LibraryErrorMode::CaptureBusiness {
            if !blueprint_definition::library_call_can_capture_business_errors(
                &self.spec,
                &self.reference,
            ) {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Protocol,
                    "cell.library.error_mode",
                    "business capture requires a declared-error compute Task or sync Number error Function",
                ));
            }
            for key in ["code", "message", "field"] {
                let id = library_error_port_id(key).map_err(|e| {
                    LibraryCallError::new(
                        LibraryCallErrorKind::Protocol,
                        "cell.library.error_mode",
                        e.to_string(),
                    )
                })?;
                if self.inputs.contains_key(&id) || self.outputs.contains_key(&id) {
                    return Err(LibraryCallError::new(
                        LibraryCallErrorKind::Protocol,
                        "cell.library.error_mode",
                        "reserved error port collides with a callable port",
                    ));
                }
            }
        }
        self.error_mode = mode;
        Ok(self)
    }
    pub fn error_mode(&self) -> LibraryErrorMode {
        self.error_mode
    }
    /// Host-defined failure data remains separate from spec/outputs/output_types.
    pub fn error_output_types(&self) -> BTreeMap<String, ValueType> {
        if self.error_mode != LibraryErrorMode::CaptureBusiness {
            return BTreeMap::new();
        }
        ["code", "message", "field"]
            .into_iter()
            .map(|key| {
                (
                    library_error_port_id(key)
                        .expect("reserved error key")
                        .to_string(),
                    ValueType::Str,
                )
            })
            .collect()
    }
    /// Prepaid before entering a synchronous guest, independently of the scalar
    /// success credit. The frozen catalogue bounds lookup/normalization copies,
    /// attribution and the three branch values (including frame aliases).
    pub(crate) fn sync_error_capture_bytes(&self) -> usize {
        if !matches!(&self.reference.implementation,
            ImplementationRef::Wasm { profile, .. } if profile == SYNC_NUMBER_ERRORS_WASM_PROFILE)
        {
            return 0;
        }
        let text = self
            .spec
            .errors
            .iter()
            .map(|error| error.code.len().saturating_add(error.description.len()))
            .max()
            .unwrap_or(0);
        self.error_attribution_bytes()
            .saturating_add(text.saturating_mul(8))
            .saturating_add(8192)
    }
    pub(crate) fn error_attribution_bytes(&self) -> usize {
        let id = &self.reference.identity;
        let identity = id.library.id.len()
            + id.library.version.len()
            + id.function_id.len()
            + id.contract_version.len()
            + id.contract_digest.len();
        let implementation = match &self.reference.implementation {
            ImplementationRef::Builtin {
                implementation_release,
                targets,
            } => {
                implementation_release.len() + targets.len() * std::mem::size_of::<LibraryTarget>()
            }
            ImplementationRef::Wasm {
                package_digest,
                module_digest,
                profile,
                ..
            } => package_digest.len() + module_digest.len() + profile.len(),
        };
        // Clone identity and possible replacement Protocol diagnostic before any
        // error data allocation. Strings returned by the transport are moved.
        4 * (identity + implementation + std::mem::size_of::<ExactCallableRef>() + 1024)
    }
    pub fn parameters(&self) -> &BTreeMap<FieldId, blueprint_definition::AuthorValue> {
        &self.parameters
    }
    pub fn parameter_bytes(&self) -> usize {
        self.parameters
            .values()
            .map(|v| {
                library_author_value_copy_cost(v, Default::default())
                    .map_or(usize::MAX, |c| c.bytes.saturating_add(2048))
            })
            .fold(0, usize::saturating_add)
    }
    pub fn inputs(&self) -> &BTreeMap<PortId, CallablePortSpec> {
        &self.inputs
    }
    pub fn outputs(&self) -> &BTreeMap<PortId, CallablePortSpec> {
        &self.outputs
    }
    pub fn is_write(&self) -> bool {
        self.spec.effect == CallableEffect::Write
    }
    pub fn is_sync_number_wasm(&self) -> bool {
        matches!(&self.reference.implementation,ImplementationRef::Wasm {profile,..} if profile == SYNC_NUMBER_WASM_PROFILE || profile == SYNC_NUMBER_ERRORS_WASM_PROFILE)
    }
    pub fn is_task(&self) -> bool {
        self.spec.call_kind == CallableKind::Task
    }
    pub fn validate_input_ref_in(
        &self,
        table: &crate::TypeTable,
        id: PortId,
        value: &Value,
        limit: usize,
    ) -> Result<(), LibraryCallError> {
        let bad = |message: &str| {
            LibraryCallError::new(LibraryCallErrorKind::Input, "cell.library.input", message)
        };
        let p = self
            .inputs
            .get(&id)
            .ok_or_else(|| bad("unknown frozen input port"))?;
        if crate::run_support::value_bytes(value) > limit {
            return Err(bad("input exceeds control budget"));
        }
        match p.value_type {
            ScalarType::Named(_) => {
                crate::estimate_canonical_cost(
                    table,
                    std::iter::once((self.resolved_inputs.get(&id).expect("frozen type"), value)),
                    crate::CanonicalLimits {
                        value: crate::ValueVisitLimits {
                            bytes: limit,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    false,
                )
                .map_err(|e| bad(&e))?;
            }
            ScalarType::Color => {
                let Value::Color(values) = value else {
                    return Err(bad("expected exact Color"));
                };
                if values.iter().any(|v| !v.is_finite()) {
                    return Err(bad("Color must be finite binary32"));
                }
            }
            ScalarType::Vector => {
                let Value::Vector(values) = value else {
                    return Err(bad("expected exact Vector"));
                };
                if values.iter().any(|v| !v.is_finite()) {
                    return Err(bad("Vector must be finite binary64"));
                }
            }
            ScalarType::String => {
                let Value::Str(s) = value else {
                    return Err(bad("expected exact String"));
                };
                p.constraints
                    .validate_string_value(s)
                    .map_err(|e| bad(&e.to_string()))?;
            }
            ScalarType::Bytes => {
                let Value::Bytes(v) = value else {
                    return Err(bad("expected Bytes lease"));
                };
                let max = match p.constraints {
                    ScalarConstraints::Bytes { max_bytes } => max_bytes,
                    ScalarConstraints::None => MAX_FUNCTION_BYTES,
                    _ => return Err(bad("invalid Bytes constraint")),
                };
                if v.len() > max as usize || v.len() > MAX_FUNCTION_BYTES as usize {
                    return Err(bad("Bytes bound exceeded"));
                }
            }
            _ => {
                let scalar = match (p.value_type, value) {
                    (ScalarType::Boolean, Value::Bool(v)) => ScalarValue::Boolean(*v),
                    (ScalarType::Integer, Value::Int(v)) => ScalarValue::Integer(*v),
                    (ScalarType::Number | ScalarType::Number32, Value::Float(v)) => {
                        ScalarValue::Number(*v)
                    }
                    _ => return Err(bad("expected exact scalar type")),
                };
                p.constraints
                    .validate_value(p.value_type, &scalar)
                    .map_err(|e| bad(&e.to_string()))?;
            }
        }
        Ok(())
    }
    pub fn input_value_type(&self, id: &PortId) -> Option<&ValueType> {
        self.resolved_inputs.get(id)
    }
    pub fn output_value_type(&self, id: &PortId) -> Option<&ValueType> {
        self.resolved_outputs.get(id)
    }
    pub fn type_source(&self) -> Option<&std::sync::Arc<crate::LibraryTypeSource>> {
        self.type_source.as_ref()
    }
    pub fn input_types(&self) -> BTreeMap<String, ValueType> {
        let mut types: BTreeMap<String, ValueType> = self
            .resolved_inputs
            .iter()
            .map(|(id, ty)| (id.to_string(), ty.clone()))
            .collect();
        if self.public_context_import.is_some() {
            types.insert(
                blueprint_definition::LIBRARY_PUBLIC_TARGET_PIN.into(),
                ValueType::Handle,
            );
        }
        types
    }
    pub(crate) fn validate_public_signature(
        &self,
        signature: &crate::CompiledPublicSignature,
    ) -> Result<(), String> {
        if self.public_context_import.is_none() {
            return Ok(());
        }
        if signature.declaration.kind != blueprint_definition::InterfaceKind::Property
            || signature.outputs.len() != 1
            || signature.outputs[0].ty != ValueType::Float
            || (self
                .spec
                .capabilities
                .iter()
                .any(|cap| cap == "ui.public_property.write")
                && (signature.inputs.len() != 1 || signature.inputs[0].ty != ValueType::Float))
        {
            return Err(
                "public Number library context differs from imported Property signature".into(),
            );
        }
        Ok(())
    }

    pub fn output_types(&self) -> BTreeMap<String, ValueType> {
        self.resolved_outputs
            .iter()
            .map(|(id, ty)| (id.to_string(), ty.clone()))
            .collect()
    }
    pub fn validate_inputs_in(
        &self,
        table: &crate::TypeTable,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(
            values,
            &self.inputs,
            limit,
            LibraryCallErrorKind::Input,
            Some(table),
        )
    }
    pub fn validate_outputs_in(
        &self,
        table: &crate::TypeTable,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(
            values,
            &self.outputs,
            limit,
            LibraryCallErrorKind::Output,
            Some(table),
        )
    }
    pub fn validate_inputs(
        &self,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(
            values,
            &self.inputs,
            limit,
            LibraryCallErrorKind::Input,
            None,
        )
    }
    pub fn validate_outputs(
        &self,
        values: NamedValues,
        limit: usize,
    ) -> Result<NamedValues, LibraryCallError> {
        self.validate_values(
            values,
            &self.outputs,
            limit,
            LibraryCallErrorKind::Output,
            None,
        )
    }
    fn validate_values(
        &self,
        mut values: NamedValues,
        ports: &BTreeMap<PortId, CallablePortSpec>,
        limit: usize,
        kind: LibraryCallErrorKind,
        table: Option<&crate::TypeTable>,
    ) -> Result<NamedValues, LibraryCallError> {
        let bad = |m| LibraryCallError::new(kind, "cell.library.value", m);
        if values.len() != ports.len() || values.keys().any(|k| !ports.contains_key(k)) {
            return Err(bad("library value set differs from frozen ports".to_owned()));
        }
        if values
            .values()
            .map(crate::run_support::value_bytes)
            .fold(0usize, usize::saturating_add)
            > 16 * 1024 * 1024
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Budget,
                "cell.library.aggregate_budget",
                "library value set exceeds invocation ceiling",
            ));
        }
        // Validate the entire tuple by borrowing before any String normalization copy.
        for (id, value) in &values {
            let p = &ports[id];
            match p.value_type {
                ScalarType::Named(type_id) => {
                    let table = table.ok_or_else(|| {
                        bad("Named values require the actual receiver TypeTable".to_owned())
                    })?;
                    let source = self
                        .type_source
                        .as_ref()
                        .ok_or_else(|| bad("missing library type source".to_owned()))?;
                    let expected = ValueType::Typed(crate::TypeKey {
                        source: crate::TypeSource::Library(source.clone()),
                        id: type_id,
                    });
                    crate::estimate_canonical_cost(
                        table,
                        std::iter::once((&expected, value)),
                        crate::CanonicalLimits {
                            value: crate::ValueVisitLimits {
                                bytes: limit.min(1024 * 1024),
                                ..Default::default()
                            },
                            ..Default::default()
                        },
                        false,
                    )
                    .map_err(&bad)?;
                }
                ScalarType::Color => {
                    let Value::Color(values) = value else {
                        return Err(bad("library Color requires exact Color".to_owned()));
                    };
                    if values.iter().any(|v| !v.is_finite()) {
                        return Err(bad("library Color must be finite binary32".to_owned()));
                    }
                }
                ScalarType::Vector => {
                    let Value::Vector(values) = value else {
                        return Err(bad("library Vector requires exact Vector".to_owned()));
                    };
                    if values.iter().any(|v| !v.is_finite()) {
                        return Err(bad("library Vector must be finite binary64".to_owned()));
                    }
                }
                ScalarType::String => {
                    let Value::Str(value) = value else {
                        return Err(bad("library String requires exact String".to_owned()));
                    };
                    p.constraints
                        .validate_string_value(value)
                        .map_err(|e| bad(e.to_string()))?;
                }
                ScalarType::Bytes => {
                    let Value::Bytes(bytes) = value else {
                        return Err(bad("library Bytes requires exact lease".to_owned()));
                    };
                    let max = match p.constraints {
                        ScalarConstraints::Bytes { max_bytes } => max_bytes,
                        ScalarConstraints::None => MAX_FUNCTION_BYTES,
                        _ => return Err(bad("incompatible Bytes constraints".to_owned())),
                    };
                    if bytes.len() > max as usize || bytes.len() > MAX_FUNCTION_BYTES as usize {
                        return Err(bad("library Bytes bound exceeded".to_owned()));
                    }
                }
                _ => {
                    let scalar = match (p.value_type, value) {
                        (ScalarType::Boolean, Value::Bool(v)) => ScalarValue::Boolean(*v),
                        (ScalarType::Integer, Value::Int(v)) => ScalarValue::Integer(*v),
                        (ScalarType::Number | ScalarType::Number32, Value::Float(v)) => {
                            ScalarValue::Number(*v)
                        }
                        _ => return Err(bad("library value requires exact scalar".to_owned())),
                    };
                    p.constraints
                        .validate_value(p.value_type, &scalar)
                        .map_err(|e| bad(e.to_string()))?;
                }
            }
        }
        let mut logical_bytes = 0usize;
        for (id, value) in &mut values {
            if crate::run_support::value_bytes(value) > limit {
                return Err(LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.value_budget",
                    "library value exceeds byte budget",
                ));
            }
            let p = &ports[id];
            if matches!(p.value_type, ScalarType::Named(_)) {
                continue;
            }
            if p.value_type == ScalarType::Color {
                let Value::Color(values) = value else {
                    return Err(bad("library Color requires exact Color".to_owned()));
                };
                for value in values {
                    if *value == 0.0 {
                        *value = 0.0;
                    }
                }
                continue;
            }
            if p.value_type == ScalarType::Vector {
                let Value::Vector(values) = value else {
                    return Err(bad("library Vector requires exact Vector".to_owned()));
                };
                for value in values {
                    if *value == 0.0 {
                        *value = 0.0;
                    }
                }
                continue;
            }
            if p.value_type == ScalarType::String {
                continue;
            }
            if p.value_type == ScalarType::Bytes {
                let Value::Bytes(bytes) = value else {
                    return Err(bad(
                        "library Bytes requires an exact runtime lease".to_owned()
                    ));
                };
                let max_bytes = match p.constraints {
                    ScalarConstraints::Bytes { max_bytes } => max_bytes,
                    ScalarConstraints::None => MAX_FUNCTION_BYTES,
                    _ => {
                        return Err(bad(
                            "library Bytes has an incompatible constraint".to_owned()
                        ));
                    }
                };
                if bytes.len() > max_bytes as usize || bytes.len() > MAX_FUNCTION_BYTES as usize {
                    return Err(LibraryCallError::new(
                        LibraryCallErrorKind::Budget,
                        "cell.library.bytes_budget",
                        "library Bytes exceeds its frozen length bound",
                    ));
                }
                logical_bytes = logical_bytes
                    .checked_add(bytes.len())
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or_else(|| {
                        LibraryCallError::new(
                            LibraryCallErrorKind::Budget,
                            "cell.library.bytes_aggregate_budget",
                            "library Bytes processing exceeds invocation ceiling",
                        )
                    })?;
                continue;
            }
            let scalar = scalar_from_value(std::mem::replace(value, Value::None))
                .map_err(|_| bad("library value requires an exact scalar type".to_owned()))?;
            let normalized = p
                .constraints
                .validate_value(p.value_type, &scalar)
                .map_err(|e| bad(e.to_string()))?;
            *value = value_from_scalar(normalized);
        }
        Ok(values)
    }
    pub fn retained_bytes(&self) -> usize {
        self.retained
    }
    pub fn parameter_value_type(&self, id: &FieldId) -> Option<&ValueType> {
        self.resolved_parameters.get(id)
    }
    /// Legacy scalar adapters explicitly reject compound parameters.
    pub fn scalar_parameter(&self, id: &FieldId) -> Result<ScalarValue, LibraryCallError> {
        ScalarValue::try_from(
            self.parameters
                .get(id)
                .ok_or_else(LibraryCallError::unavailable)?,
        )
        .map_err(|e| {
            LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.scalar_parameter",
                e.to_string(),
            )
        })
    }
}
fn binding_validation_error(e: LibraryValidationError) -> LibraryCallError {
    LibraryCallError::new(
        if e.code == LibraryErrorCode::BudgetExceeded {
            LibraryCallErrorKind::Budget
        } else {
            LibraryCallErrorKind::Protocol
        },
        "cell.library.binding",
        e.to_string(),
    )
}
fn binding_spec_bytes(spec: &CallableSpec) -> Result<usize, LibraryCallError> {
    let cost = |v: &blueprint_definition::AuthorValue| {
        library_author_value_copy_cost(v, Default::default())
            .map(|c| c.bytes)
            .map_err(|e| {
                LibraryCallError::new(
                    LibraryCallErrorKind::Budget,
                    "cell.library.binding_budget",
                    e.to_string(),
                )
            })
    };
    let mut bytes = 4096usize
        + spec.id.len()
        + spec.version.len()
        + spec.name.len()
        + spec.category.len()
        + spec.description.len();
    for p in spec.inputs.iter().chain(&spec.outputs) {
        bytes = bytes.saturating_add(
            2 * (4096 + p.key.len() + p.name.len() + p.default.as_ref().map_or(Ok(0), &cost)?),
        );
    }
    for p in &spec.parameters {
        bytes = bytes.saturating_add(
            4096 + p.key.len() + p.name.len() + p.default.as_ref().map_or(Ok(0), &cost)?,
        );
    }
    for c in &spec.capabilities {
        bytes = bytes.saturating_add(2048 + c.len());
    }
    for e in &spec.errors {
        bytes = bytes.saturating_add(2048 + e.code.len() + e.name.len() + e.description.len());
    }
    Ok(bytes)
}
pub fn runtime_scalar_type(ty: ScalarType) -> Result<ValueType, LibraryCallError> {
    Ok(match ty {
        ScalarType::Boolean => ValueType::Bool,
        ScalarType::Integer => ValueType::Int,
        ScalarType::Number | ScalarType::Number32 => ValueType::Float,
        ScalarType::String => ValueType::Str,
        ScalarType::Bytes => ValueType::Bytes,
        ScalarType::Color => ValueType::Color,
        ScalarType::Vector => ValueType::Vector,
        ScalarType::Named(_) => {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Protocol,
                "cell.library.named_context",
                "Named type requires actual library source context",
            ));
        }
    })
}
pub fn scalar_from_value(value: Value) -> Result<ScalarValue, LibraryCallError> {
    Ok(match value {
        Value::Bool(v) => ScalarValue::Boolean(v),
        Value::Int(v) => ScalarValue::Integer(v),
        Value::Float(v) => ScalarValue::Number(v),
        Value::Str(v) => ScalarValue::String(v),
        _ => {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Input,
                "cell.library.scalar",
                "expected supported scalar",
            ));
        }
    })
}
pub fn value_from_scalar(value: ScalarValue) -> Value {
    match value {
        ScalarValue::Boolean(v) => Value::Bool(v),
        ScalarValue::Integer(v) => Value::Int(v),
        ScalarValue::Number(v) => Value::Float(v),
        ScalarValue::String(v) => Value::Str(v),
    }
}

#[cfg(test)]
mod bytes_tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt};
    fn call(constraints: ScalarConstraints) -> CompiledLibraryCall {
        let field = |key: &str| CallablePortSpec {
            key: key.into(),
            name: key.into(),
            value_type: ScalarType::Bytes,
            default: None,
            constraints: constraints.clone(),
        };
        let library = LibrarySpec {
            types: Default::default(),
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.bytes".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: "bytes".into(),
            description: String::new(),
            functions: vec![CallableSpec {
                id: "pass".into(),
                version: "1.0.0".into(),
                name: "pass".into(),
                category: "test".into(),
                description: String::new(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Task,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                host_context: None,
                inputs: vec![field("input")],
                parameters: vec![],
                outputs: vec![field("output")],
                capabilities: vec![],
                errors: vec![],
            }],
        };
        let digest = format!("sha256:{}", "a".repeat(64));
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "pass".into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest.clone(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "test-1".into(),
                targets: vec![LibraryTarget::Native],
            },
        };
        CompiledLibraryCall::new(reference, &library, &digest, Default::default()).unwrap()
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn library_bytes_is_exact_lease_and_none_constraints_use_global_finite_bound() {
        let call = call(ScalarConstraints::None);
        let id = *call.inputs.keys().next().unwrap();
        let run = cell_id::SystemIdGenerator.generate();
        let owner = crate::OwnerHandle {
            run,
            owner: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = crate::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let lease = issuer.input(owner, &vec![0; 2 * 1024 * 1024]).unwrap();
        let values = call
            .validate_inputs(
                NamedValues::from([(id, Value::Bytes(lease.clone()))]),
                1024 * 1024,
            )
            .unwrap();
        assert_eq!(values[&id], Value::Bytes(lease));
        for value in [Value::None, Value::Str("bytes".into()), Value::Int(1)] {
            assert!(
                call.validate_inputs(NamedValues::from([(id, value)]), 1024 * 1024)
                    .is_err()
            );
        }
        assert!(scalar_from_value(values[&id].clone()).is_err());
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn library_bytes_zero_bound_allows_only_empty_and_preserves_control_gate() {
        let call = call(ScalarConstraints::Bytes { max_bytes: 0 });
        let id = *call.inputs.keys().next().unwrap();
        let run = cell_id::SystemIdGenerator.generate();
        let owner = crate::OwnerHandle {
            run,
            owner: cell_id::SystemIdGenerator.generate(),
            generation: 1,
        };
        let issuer = crate::BytesIssuer::new(run, Default::default()).unwrap();
        issuer.register_owner(owner).unwrap();
        let empty = Value::Bytes(issuer.input(owner, &[]).unwrap());
        assert!(
            call.validate_inputs(NamedValues::from([(id, empty.clone())]), 1024 * 1024)
                .is_ok()
        );
        assert!(
            call.validate_inputs(NamedValues::from([(id, empty)]), 0)
                .is_err()
        );
        assert!(
            call.validate_inputs(
                NamedValues::from([(id, Value::Bytes(issuer.input(owner, b"x").unwrap()))]),
                1024 * 1024
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod typed_tests {
    use super::*;
    use cell_id::{IdGenerator, IdGeneratorExt};
    fn fixture() -> (
        LibrarySpec,
        ExactCallableRef,
        std::sync::Arc<crate::LibraryTypeSource>,
        crate::TypeTable,
        blueprint_definition::TypeId,
    ) {
        let namespace = cell_id::SystemIdGenerator.next_raw();
        let id = cell_id::SystemIdGenerator.generate();
        let field = cell_id::SystemIdGenerator.generate();
        let port = |key: &str| CallablePortSpec {
            key: key.into(),
            name: key.into(),
            value_type: ScalarType::Named(id),
            default: None,
            constraints: ScalarConstraints::None,
        };
        let library = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.typed".into(),
            namespace,
            version: "1.0.0".into(),
            name: "typed".into(),
            description: String::new(),
            types: vec![blueprint_definition::TypeDeclaration {
                id,
                name: "Record".into(),
                body: blueprint_definition::TypeDeclarationKind::Struct {
                    fields: vec![blueprint_definition::StructFieldDeclaration {
                        numeric: None,
                        id: field,
                        name: "number".into(),
                        data_type: blueprint_definition::PinType::Number,
                    }],
                },
            }],
            functions: vec![CallableSpec {
                id: "echo".into(),
                version: "1.0.0".into(),
                name: "echo".into(),
                category: "test".into(),
                description: String::new(),
                call_kind: CallableKind::Function,
                effect: CallableEffect::Compute,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                host_context: None,
                inputs: vec![port("input")],
                outputs: vec![port("output")],
                parameters: vec![],
                capabilities: vec![],
                errors: vec![],
            }],
        };
        let digest = format!("sha256:{}", "a".repeat(64));
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "echo".into(),
                contract_version: "1.0.0".into(),
                contract_digest: digest.clone(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "typed-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let source = crate::LibraryTypeSource::new(
            library.identity(),
            "1".into(),
            digest,
            crate::LibraryTypePublication::Builtin {
                release: "typed-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            None,
        )
        .unwrap();
        let table = crate::compile_library_type_table(&source, &library.types).unwrap();
        (library, reference, source, table, id)
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn m4b_named_call_requires_actual_context_and_one_receiver_type_table() {
        let (library, reference, source, table, id) = fixture();
        let digest = reference.identity.contract_digest.clone();
        assert!(
            CompiledLibraryCall::new(reference.clone(), &library, &digest, Default::default())
                .is_err()
        );
        let call = CompiledLibraryCall::new_typed(
            reference,
            &library,
            &digest,
            Default::default(),
            source.clone(),
        )
        .unwrap();
        let key = crate::TypeKey {
            source: crate::TypeSource::Library(source),
            id,
        };
        let crate::CompiledTypeDeclaration::Struct { fields } = table.get(&key).unwrap() else {
            unreachable!()
        };
        let field = *fields.keys().next().unwrap();
        let value = Value::Struct(
            crate::TypedStructValue::new(
                &table,
                key.clone(),
                BTreeMap::from([(field, Value::Float(2.5))]),
            )
            .unwrap(),
        );
        let input = *call.inputs().keys().next().unwrap();
        let values = NamedValues::from([(input, value.clone())]);
        assert!(call.validate_inputs(values.clone(), 1024 * 1024).is_err());
        assert_eq!(
            call.validate_inputs_in(&table, values, 1024 * 1024)
                .unwrap()[&input],
            value
        );
        assert!(
            call.validate_inputs_in(
                &crate::TypeTable::new(),
                NamedValues::from([(input, value)]),
                1024 * 1024
            )
            .is_err()
        );
        assert_eq!(
            call.input_types()[&input.to_string()],
            ValueType::Typed(key)
        );
    }
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn m4b_type_projection_rejects_foreign_or_recursive_runtime_leaf_layouts() {
        let (library, _, source, _, _) = fixture();
        let mut declarations = library.types.clone();
        let id = declarations[0].id;
        {
            let blueprint_definition::TypeDeclarationKind::Struct { fields } =
                &mut declarations[0].body
            else {
                unreachable!()
            };
            fields[0].data_type = blueprint_definition::PinType::Bytes;
        }
        assert!(crate::compile_library_type_table(&source, &declarations).is_err());
        {
            let blueprint_definition::TypeDeclarationKind::Struct { fields } =
                &mut declarations[0].body
            else {
                unreachable!()
            };
            fields[0].data_type = blueprint_definition::PinType::NamedType(id);
        }
        assert!(crate::compile_library_type_table(&source, &declarations).is_err());
    }
}
#[cfg(test)]
mod typed_component_tests {
    use super::*;
    #[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
    #[cfg_attr(not(target_arch = "wasm32"), test)]
    fn color_vector_ports_preserve_width_reject_nonfinite_and_normalize_signed_zero() {
        let mut library: LibrarySpec = component_fixture();
        let function = &mut library.functions[0];
        function.inputs = vec![
            CallablePortSpec {
                key: "color".into(),
                name: "Color".into(),
                value_type: ScalarType::Color,
                default: None,
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "vector".into(),
                name: "Vector".into(),
                value_type: ScalarType::Vector,
                default: None,
                constraints: ScalarConstraints::None,
            },
        ];
        function.outputs = function.inputs.clone();
        for output in &mut function.outputs {
            output.key = format!("out_{}", output.key);
        }
        function.parameters.clear();
        let digest = format!("sha256:{}", "a".repeat(64));
        let function_id = function.id.clone();
        let function_version = function.version.clone();
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id,
                contract_version: function_version,
                contract_digest: digest.clone(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "typed-components-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let call =
            CompiledLibraryCall::new(reference, &library, &digest, Default::default()).unwrap();
        let color = *call
            .inputs
            .iter()
            .find(|(_, field)| field.value_type == ScalarType::Color)
            .unwrap()
            .0;
        let vector = *call
            .inputs
            .iter()
            .find(|(_, field)| field.value_type == ScalarType::Vector)
            .unwrap()
            .0;
        let values = call
            .validate_inputs(
                NamedValues::from([
                    (color, Value::Color([-0.0, 0.1, 1.0, 1.0])),
                    (vector, Value::Vector([-0.0, 0.1, 1.0])),
                ]),
                1024,
            )
            .unwrap();
        let Value::Color(c) = &values[&color] else {
            unreachable!()
        };
        let Value::Vector(v) = &values[&vector] else {
            unreachable!()
        };
        assert_eq!(c[0].to_bits(), 0.0f32.to_bits());
        assert_eq!(v[0].to_bits(), 0.0f64.to_bits());
        assert_eq!(c[1], 0.1f32);
        assert_eq!(v[1], 0.1f64);
        let mut bad = values.clone();
        bad.insert(color, Value::Color([f32::INFINITY, 0.0, 0.0, 0.0]));
        assert!(call.validate_inputs(bad, 1024).is_err());
        let mut bad = values;
        bad.insert(vector, Value::Vector([f64::NAN, 0.0, 0.0]));
        assert!(call.validate_inputs(bad, 1024).is_err());
    }
    fn component_fixture() -> LibrarySpec {
        use cell_id::IdGenerator;
        LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.components".into(),
            namespace: cell_id::SystemIdGenerator.next_raw(),
            version: "1.0.0".into(),
            name: "Components".into(),
            description: String::new(),
            types: vec![],
            functions: vec![CallableSpec {
                id: "pass".into(),
                version: "1.0.0".into(),
                name: "pass".into(),
                category: "test".into(),
                description: String::new(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Function,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                host_context: None,
                inputs: vec![],
                parameters: vec![],
                outputs: vec![],
                capabilities: vec![],
                errors: vec![],
            }],
        }
    }
}
