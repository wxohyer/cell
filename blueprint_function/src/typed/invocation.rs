use super::*;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CallArguments {
    pub inputs: BTreeMap<String, DataValue>,
    pub parameters: BTreeMap<String, DataValue>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DataLimits {
    pub value_bytes: usize,
    pub total_bytes: usize,
    pub string_bytes: usize,
    pub nodes: usize,
    pub depth: usize,
    pub error_bytes: usize,
}
impl Default for DataLimits {
    fn default() -> Self {
        Self {
            value_bytes: 1024 * 1024,
            total_bytes: 16 * 1024 * 1024,
            string_bytes: 64 * 1024,
            nodes: 16384,
            depth: 32,
            error_bytes: 4096,
        }
    }
}
pub struct PreparedInputs<'a> {
    inputs: BTreeMap<String, DataValue>,
    parameters: BTreeMap<String, DataValue>,
    spec: &'a CallableSpec,
    context: DataContext<'a>,
}
impl PreparedInputs<'_> {
    pub(crate) fn into_arguments(self) -> CallArguments {
        CallArguments {
            inputs: self.inputs,
            parameters: self.parameters,
        }
    }
    pub fn context(&self) -> &DataContext<'_> {
        &self.context
    }
    pub fn get<T: BlueprintData>(&self, key: &str) -> NodeResult<T> {
        let field = self
            .spec
            .inputs
            .iter()
            .find(|f| f.key == key)
            .ok_or_else(|| NodeError::invalid_input("unknown input key"))?;
        self.get_value::<T>(key, field.value_type, &self.inputs)
    }
    pub fn get_parameter<T: BlueprintData>(&self, key: &str) -> NodeResult<T> {
        let field = self
            .spec
            .parameters
            .iter()
            .find(|f| f.key == key)
            .ok_or_else(|| NodeError::invalid_input("unknown parameter key"))?;
        self.get_value::<T>(key, field.value_type, &self.parameters)
    }
    fn get_value<T: BlueprintData>(
        &self,
        key: &str,
        expected: ScalarType,
        values: &BTreeMap<String, DataValue>,
    ) -> NodeResult<T> {
        if T::DATA_TYPE.field_type(self.context.namespace())? != expected {
            return Err(NodeError::invalid_input(
                "requested Rust data type differs from actual callable field",
            ));
        }
        self.context.check_type::<T>()?;
        let value = values.get(key).ok_or_else(|| {
            NodeError::invalid_input("required typed value missing").with_field(key)
        })?;
        self.context.reserve_conversion(std::mem::size_of::<T>())?;
        T::from_data(value, &self.context)
    }
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnedOutputs {
    values: BTreeMap<String, DataValue>,
}
impl OwnedOutputs {
    pub fn from_return<T: BlueprintDataOutputs>(
        value: T,
        keys: &[&str],
        context: &DataContext<'_>,
    ) -> NodeResult<Self> {
        if keys.len() > 8
            || T::TYPES.len() != keys.len()
            || keys
                .iter()
                .enumerate()
                .any(|(i, key)| keys[..i].contains(key))
        {
            return Err(NodeError::invalid_output(
                "typed output key inventory differs before conversion",
            ));
        }
        let key_bytes = keys.iter().try_fold(0usize, |bytes, key| {
            crate::definition::validate_key(key, "output")
                .map_err(|e| NodeError::invalid_output(e.to_string()))?;
            bytes.checked_add(key.len()).ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed output key size overflow",
                )
            })
        })?;
        context.reserve_conversion(key_bytes)?;
        context.reserve_map_rows::<(String, DataValue)>(keys.len())?;
        let values = value.into_data_values(context)?;
        if values.len() != keys.len()
            || keys
                .iter()
                .enumerate()
                .any(|(i, key)| keys[..i].contains(key))
        {
            return Err(NodeError::invalid_output(
                "typed output slots differ from declared keys",
            ));
        }
        Ok(Self {
            values: keys
                .iter()
                .zip(values)
                .map(|(key, value)| ((*key).into(), value))
                .collect(),
        })
    }
    pub fn from_values(values: BTreeMap<String, DataValue>) -> Self {
        Self { values }
    }
    pub fn values(&self) -> &BTreeMap<String, DataValue> {
        &self.values
    }
    pub fn into_values(self) -> BTreeMap<String, DataValue> {
        self.values
    }
}
pub type TypedInvoker = for<'a> fn(&PreparedInputs<'a>) -> NodeResult<OwnedOutputs>;
pub(crate) struct Budget {
    bytes: usize,
    nodes: usize,
    limits: DataLimits,
}
impl Budget {
    pub(crate) fn new(limits: DataLimits) -> NodeResult<Self> {
        let max = DataLimits::default();
        if limits.value_bytes > max.value_bytes
            || limits.total_bytes > max.total_bytes
            || limits.string_bytes > max.string_bytes
            || limits.nodes > max.nodes
            || limits.depth > max.depth
            || limits.error_bytes > max.error_bytes
        {
            return Err(NodeError::invalid_contract(
                "typed invocation limits can only tighten",
            ));
        }
        Ok(Self {
            bytes: 0,
            nodes: 0,
            limits,
        })
    }
    pub(crate) fn reserve_conversion(&mut self, bytes: usize) -> NodeResult<()> {
        if bytes > self.limits.value_bytes {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "typed conversion allocation exceeds single-value budget",
            ));
        }
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .filter(|b| *b <= self.limits.total_bytes)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed conversion exceeds remaining aggregate budget",
                )
            })?;
        Ok(())
    }
    fn add_default(&mut self, key: &str, value: &DataValue) -> NodeResult<()> {
        let cost = blueprint_definition::function_library::library_author_value_copy_cost(
            value,
            blueprint_definition::function_library::LibraryAuthorValueLimits {
                value_bytes: self.limits.value_bytes,
                nodes: self.limits.nodes,
                depth: self.limits.depth,
                string_bytes: self.limits.string_bytes,
            },
        )
        .map_err(|e| NodeError::sdk(NodeErrorKind::BudgetExceeded, e.to_string()))?;
        self.nodes = self
            .nodes
            .checked_add(cost.nodes)
            .filter(|n| *n <= self.limits.nodes)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "complete default tuple exceeds node budget before clone",
                )
            })?;
        self.bytes = self
            .bytes
            .checked_add(cost.bytes)
            .and_then(|n| n.checked_add(key.len() + 2048))
            .filter(|n| *n <= self.limits.total_bytes)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "complete default tuple exceeds budget before clone",
                )
            })?;
        Ok(())
    }
    pub(crate) fn add(
        &mut self,
        key: &str,
        key_capacity: usize,
        value: &DataValue,
    ) -> NodeResult<()> {
        fn visit(
            value: &DataValue,
            depth: usize,
            nodes: &mut usize,
            limits: DataLimits,
        ) -> NodeResult<usize> {
            *nodes = nodes.checked_add(1).ok_or_else(|| {
                NodeError::sdk(NodeErrorKind::BudgetExceeded, "typed node overflow")
            })?;
            if depth > limits.depth || *nodes > limits.nodes {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed depth/node budget exceeded",
                ));
            }
            let mut bytes = std::mem::size_of::<DataValue>();
            let add = |a: usize, b: usize| {
                a.checked_add(b).ok_or_else(|| {
                    NodeError::sdk(NodeErrorKind::BudgetExceeded, "typed byte overflow")
                })
            };
            match value {
                DataValue::String(v) | DataValue::Text(v) | DataValue::Name(v) => {
                    if v.capacity() > limits.string_bytes || v.len() > limits.string_bytes {
                        return Err(NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "typed String capacity exceeded",
                        ));
                    }
                    bytes = add(bytes, v.capacity())?;
                }
                DataValue::Array { items, .. } => {
                    bytes = add(
                        bytes,
                        items
                            .capacity()
                            .checked_mul(std::mem::size_of::<DataValue>())
                            .ok_or_else(|| {
                                NodeError::sdk(
                                    NodeErrorKind::BudgetExceeded,
                                    "typed array capacity overflow",
                                )
                            })?,
                    )?;
                    for item in items {
                        bytes = add(
                            bytes,
                            visit(item, depth + 1, nodes, limits)?
                                .saturating_sub(std::mem::size_of::<DataValue>()),
                        )?;
                    }
                }
                DataValue::Struct { fields, .. } => {
                    bytes = add(
                        bytes,
                        fields
                            .len()
                            .checked_mul(std::mem::size_of::<(FieldId, DataValue)>() + 2048)
                            .ok_or_else(|| {
                                NodeError::sdk(
                                    NodeErrorKind::BudgetExceeded,
                                    "typed record capacity overflow",
                                )
                            })?,
                    )?;
                    for item in fields.values() {
                        bytes = add(
                            bytes,
                            visit(item, depth + 1, nodes, limits)?
                                .saturating_sub(std::mem::size_of::<DataValue>()),
                        )?;
                    }
                }
                DataValue::Binding(_) | DataValue::None => {
                    return Err(NodeError::invalid_input(
                        "typed DTO cannot contain runtime binding or None",
                    ));
                }
                _ => {}
            }
            if bytes > limits.value_bytes {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed value capacity exceeded",
                ));
            }
            Ok(bytes)
        }
        let bytes = visit(value, 0, &mut self.nodes, self.limits)?
            .checked_add(key_capacity.max(key.len()) + 2048)
            .ok_or_else(|| NodeError::sdk(NodeErrorKind::BudgetExceeded, "typed row overflow"))?;
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .filter(|b| *b <= self.limits.total_bytes)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed aggregate capacity exceeded",
                )
            })?;
        Ok(())
    }
}
pub(crate) fn typed_spec(library: &LibrarySpec, spec: &CallableSpec) -> NodeResult<()> {
    crate::native::require_no_host_context(spec)?;
    library
        .validate(Default::default())
        .map_err(NodeError::contract_validation)?;
    if spec.effect != CallableEffect::Compute
        || !spec.capabilities.is_empty()
        || spec.query_epoch != QueryEpoch::None
    {
        return Err(NodeError::invalid_contract(
            "typed adapter is host-free compute only",
        ));
    }
    if spec
        .inputs
        .iter()
        .chain(&spec.outputs)
        .any(|f| f.value_type == ScalarType::Bytes)
        || spec
            .parameters
            .iter()
            .any(|f| f.value_type == ScalarType::Bytes)
    {
        return Err(NodeError::invalid_contract("typed profile excludes Bytes"));
    }
    Ok(())
}
/// Borrowed static/dynamic registration defaults must be checked before the
/// library builder clones any callable metadata.
pub(crate) fn preflight_registration(
    types: &[blueprint_definition::TypeDeclaration],
    callables: &[NativeCallable],
    header_text: usize,
) -> NodeResult<()> {
    blueprint_definition::validate_library_type_table(
        types,
        blueprint_definition::DefinitionLimits {
            declarations: 64,
            ports: 4096,
            text_bytes: 1024 * 1024,
            ..Default::default()
        },
    )
    .map_err(NodeError::definition_validation)?;
    if callables.len() > 256 {
        return Err(NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "typed callable count exceeded",
        ));
    }
    let mut bytes = 0usize;
    let mut nodes = 0usize;
    let mut text = header_text;
    for ty in types {
        text = text.checked_add(ty.name.len()).ok_or_else(|| {
            NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "registration type text overflow",
            )
        })?;
        let extra = match &ty.body {
            blueprint_definition::TypeDeclarationKind::Array { .. } => 0,
            blueprint_definition::TypeDeclarationKind::Struct { fields } => {
                fields.iter().map(|f| f.name.len()).sum::<usize>()
            }
            blueprint_definition::TypeDeclarationKind::Enum { variants } => {
                variants.iter().map(|f| f.name.len()).sum::<usize>()
            }
        };
        text = text.checked_add(extra).ok_or_else(|| {
            NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "registration type text overflow",
            )
        })?;
    }
    if text > 1024 * 1024 {
        return Err(NodeError::sdk(
            NodeErrorKind::BudgetExceeded,
            "registration type/header text exceeded before clone",
        ));
    }
    let mut fields = types
        .iter()
        .map(|ty| match &ty.body {
            blueprint_definition::TypeDeclarationKind::Array { .. } => 0,
            blueprint_definition::TypeDeclarationKind::Struct { fields } => fields.len(),
            blueprint_definition::TypeDeclarationKind::Enum { variants } => variants.len(),
        })
        .sum::<usize>();
    for callable in callables {
        let spec = &callable.spec;
        let mut add_text = |s: &str, limit: usize| -> NodeResult<()> {
            if s.len() > limit {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed registration metadata text exceeded before clone",
                ));
            }
            text = text
                .checked_add(s.len())
                .filter(|n| *n <= 1024 * 1024)
                .ok_or_else(|| {
                    NodeError::sdk(
                        NodeErrorKind::BudgetExceeded,
                        "registration aggregate metadata text exceeded before clone",
                    )
                })?;
            Ok(())
        };
        for (s, n) in [
            (&spec.id, 64),
            (&spec.version, 64),
            (&spec.name, 1024),
            (&spec.category, 1024),
            (&spec.description, 16384),
        ] {
            add_text(s, n)?;
        }
        if spec.errors.len() > 64 || spec.capabilities.len() > 64 {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "registration metadata inventory exceeded before clone",
            ));
        }
        for e in &spec.errors {
            add_text(&e.code, 256)?;
            add_text(&e.name, 1024)?;
            add_text(&e.description, 16384)?;
        }
        for c in &spec.capabilities {
            add_text(c, 128)?;
        }
        for (k, n) in spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .map(|p| (&p.key, &p.name))
            .chain(spec.parameters.iter().map(|p| (&p.key, &p.name)))
        {
            add_text(k, 64)?;
            add_text(n, 1024)?;
        }
        fields = fields
            .checked_add(spec.inputs.len() + spec.outputs.len() + spec.parameters.len())
            .filter(|n| *n <= 4096)
            .ok_or_else(|| {
                NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "registration total field budget exceeded before clone",
                )
            })?;
        if spec.inputs.len() > 256 || spec.outputs.len() > 256 || spec.parameters.len() > 256 {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "typed field group count exceeded",
            ));
        }
        for (ty, c, v) in spec
            .inputs
            .iter()
            .chain(&spec.outputs)
            .map(|p| (p.value_type, &p.constraints, p.default.as_ref()))
            .chain(
                spec.parameters
                    .iter()
                    .map(|p| (p.value_type, &p.constraints, p.default.as_ref())),
            )
        {
            if let Some(v) = v {
                let expected = blueprint_definition::function_library::library_field_pin_type(ty)
                    .map_err(NodeError::contract_validation)?;
                let cost = blueprint_definition::function_library::validate_library_author_field(
                    v,
                    expected,
                    ty,
                    c,
                    blueprint_definition::AuthorTypeContext::Library(types),
                    Default::default(),
                )
                .map_err(NodeError::contract_validation)?;
                text = text
                    .checked_add(cost.text_bytes)
                    .filter(|n| *n <= 1024 * 1024)
                    .ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "registration aggregate default text exceeded before clone",
                        )
                    })?;
                bytes = bytes
                    .checked_add(cost.bytes)
                    .filter(|n| *n <= 16 * 1024 * 1024)
                    .ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "typed registration default bytes exceeded before clone",
                        )
                    })?;
                nodes = nodes
                    .checked_add(cost.nodes)
                    .filter(|n| *n <= 131072)
                    .ok_or_else(|| {
                        NodeError::sdk(
                            NodeErrorKind::BudgetExceeded,
                            "typed registration default nodes exceeded before clone",
                        )
                    })?;
            }
        }
    }
    Ok(())
}
pub(crate) fn normalize_registration_defaults(
    types: &[blueprint_definition::TypeDeclaration],
    callables: &mut [NativeCallable],
) -> NodeResult<()> {
    preflight_registration(types, callables, 0)?;
    for callable in callables {
        for (ty, c, v) in callable
            .spec
            .inputs
            .iter_mut()
            .chain(&mut callable.spec.outputs)
            .map(|p| (p.value_type, &p.constraints, p.default.as_mut()))
            .chain(
                callable
                    .spec
                    .parameters
                    .iter_mut()
                    .map(|p| (p.value_type, &p.constraints, p.default.as_mut())),
            )
        {
            if let Some(v) = v {
                let expected = blueprint_definition::function_library::library_field_pin_type(ty)
                    .map_err(NodeError::contract_validation)?;
                blueprint_definition::function_library::normalize_library_author_field(
                    v,
                    expected,
                    ty,
                    c,
                    blueprint_definition::AuthorTypeContext::Library(types),
                    Default::default(),
                )
                .map_err(NodeError::contract_validation)?;
            }
        }
    }
    Ok(())
}
fn field_error(e: blueprint_definition::function_library::LibraryValidationError) -> NodeError {
    if e.code == blueprint_definition::function_library::LibraryErrorCode::BudgetExceeded {
        NodeError::sdk(NodeErrorKind::BudgetExceeded, e.to_string())
    } else {
        NodeError::invalid_input(e.to_string())
    }
}
fn limits(
    context: &DataContext<'_>,
) -> blueprint_definition::function_library::LibraryAuthorValueLimits {
    let l = context.budget.borrow().limits;
    blueprint_definition::function_library::LibraryAuthorValueLimits {
        value_bytes: l.value_bytes,
        nodes: l.nodes,
        depth: l.depth,
        string_bytes: l.string_bytes,
    }
}
fn validate_field(
    context: &DataContext<'_>,
    value: &mut DataValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    blueprint_definition::function_library::validate_library_author_field(
        value,
        blueprint_definition::function_library::library_field_pin_type(ty)
            .map_err(|e| NodeError::invalid_input(e.to_string()))?,
        ty,
        constraints,
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
        limits(context),
    )
    .map(|_| ())
    .map_err(field_error)
}
fn validate_default(
    context: &DataContext<'_>,
    value: &DataValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    blueprint_definition::function_library::validate_library_author_field(
        value,
        blueprint_definition::function_library::library_field_pin_type(ty)
            .map_err(|e| NodeError::invalid_input(e.to_string()))?,
        ty,
        constraints,
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
        limits(context),
    )
    .map(|_| ())
    .map_err(field_error)
}
fn normalize_field(
    context: &DataContext<'_>,
    value: &mut DataValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    blueprint_definition::function_library::normalize_library_author_field(
        value,
        blueprint_definition::function_library::library_field_pin_type(ty)
            .map_err(|e| NodeError::invalid_input(e.to_string()))?,
        ty,
        constraints,
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
        limits(context),
    )
    .map(|_| ())
    .map_err(field_error)
}
#[cfg(test)]
std::thread_local! {static DEFAULT_COPIES:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};}
fn default_value(value: &DataValue, _limits: DataLimits) -> NodeResult<DataValue> {
    // Whole default tuple was budgeted and validated before any payload copy.
    #[cfg(test)]
    if matches!(
        value,
        DataValue::String(_)
            | DataValue::Text(_)
            | DataValue::Name(_)
            | DataValue::Struct { .. }
            | DataValue::Array { .. }
    ) {
        DEFAULT_COPIES.with(|count| count.set(count.get() + 1));
    }
    Ok(value.clone())
}
pub(crate) fn prepare<'a>(
    library: &'a LibrarySpec,
    spec: &'a CallableSpec,
    mut arguments: CallArguments,
    limits: DataLimits,
) -> NodeResult<PreparedInputs<'a>> {
    typed_spec(library, spec)?;
    let budget = std::rc::Rc::new(std::cell::RefCell::new(Budget::new(limits)?));
    let context = DataContext::with_budget(library, budget.clone())?;
    if arguments
        .inputs
        .keys()
        .any(|k| !spec.inputs.iter().any(|f| &f.key == k))
        || arguments
            .parameters
            .keys()
            .any(|k| !spec.parameters.iter().any(|f| &f.key == k))
    {
        return Err(NodeError::invalid_input(
            "unknown typed input or parameter key",
        ));
    }
    // Complete borrowed tuple and aggregate defaults are checked before any
    // default payload/key is cloned or any Rust data conversion is started.
    for field in &spec.inputs {
        if let Some((key, value)) = arguments.inputs.get_key_value(&field.key) {
            budget.borrow_mut().add(key, key.capacity(), value)?;
        }
        if let Some(value) = arguments.inputs.get_mut(&field.key) {
            validate_field(&context, value, field.value_type, &field.constraints)
                .map_err(|e| e.with_field(&field.key))?;
        } else {
            let default = field.default.as_ref().ok_or_else(|| {
                NodeError::invalid_input("required typed input missing").with_field(&field.key)
            })?;
            validate_default(&context, default, field.value_type, &field.constraints)?;
            budget.borrow_mut().add_default(&field.key, default)?;
        }
    }
    for field in &spec.parameters {
        if let Some((key, value)) = arguments.parameters.get_key_value(&field.key) {
            budget.borrow_mut().add(key, key.capacity(), value)?;
        }
        if let Some(value) = arguments.parameters.get_mut(&field.key) {
            validate_field(&context, value, field.value_type, &field.constraints)
                .map_err(|e| e.with_field(&field.key))?;
        } else {
            let default = field.default.as_ref().ok_or_else(|| {
                NodeError::invalid_input("required parameter missing").with_field(&field.key)
            })?;
            validate_default(&context, default, field.value_type, &field.constraints)?;
            budget.borrow_mut().add_default(&field.key, default)?;
        }
    }
    for field in &spec.inputs {
        if !arguments.inputs.contains_key(&field.key) {
            let default = field.default.as_ref().ok_or_else(|| {
                NodeError::invalid_input("required typed input missing").with_field(&field.key)
            })?;
            arguments
                .inputs
                .insert(field.key.clone(), default_value(default, limits)?);
        }
        let value = arguments
            .inputs
            .get_mut(&field.key)
            .expect("complete input");
        normalize_field(&context, value, field.value_type, &field.constraints)
            .map_err(|e| e.with_field(&field.key))?;
    }
    for field in &spec.parameters {
        if !arguments.parameters.contains_key(&field.key) {
            let default = field.default.as_ref().ok_or_else(|| {
                NodeError::invalid_input("required parameter missing").with_field(&field.key)
            })?;
            arguments
                .parameters
                .insert(field.key.clone(), default_value(default, limits)?);
        }
        let value = arguments
            .parameters
            .get_mut(&field.key)
            .expect("complete parameter");
        normalize_field(&context, value, field.value_type, &field.constraints)
            .map_err(|e| e.with_field(&field.key))?;
    }
    Ok(PreparedInputs {
        inputs: arguments.inputs,
        parameters: arguments.parameters,
        spec,
        context,
    })
}
pub(crate) fn execute(
    library: &LibrarySpec,
    callable: &NativeCallable,
    arguments: CallArguments,
    limits: DataLimits,
) -> NodeResult<OwnedOutputs> {
    let spec = callable.spec();
    let prepared = prepare(library, spec, arguments, limits)?;
    let crate::NativeInvoker::TypedCompute(invoke) = callable.invoker else {
        return Err(NodeError::invalid_contract(
            "typed callable requires its actual typed invoker",
        ));
    };
    let mut outputs = invoke(&prepared).map_err(|e| {
        crate::native::validate_error(
            spec,
            e,
            InvocationLimits {
                error_bytes: limits.error_bytes,
                ..Default::default()
            },
        )
    })?;
    validate_outputs_with_context(spec, &mut outputs, prepared.context())?;
    Ok(outputs)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compound_default_waits_for_complete_tuple_and_copy_credit_before_clone() {
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        let id = derive_type_id(library.namespace, "defaults").unwrap();
        library.types = vec![blueprint_definition::TypeDeclaration {
            id,
            name: "Defaults".into(),
            body: blueprint_definition::TypeDeclarationKind::Array {
                element: PinType::Boolean,
                element_numeric: None,
                max_items: 4096,
            },
        }];
        let mut spec = library.functions[0].clone();
        spec.outputs.clear();
        spec.parameters.clear();
        spec.inputs = vec![
            CallablePortSpec {
                key: "defaulted".into(),
                name: "Defaulted".into(),
                value_type: ScalarType::Named(id),
                default: Some(DataValue::Array {
                    ty: PinType::NamedType(id),
                    items: vec![DataValue::Boolean(true); 64],
                }),
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "required".into(),
                name: "Required".into(),
                value_type: ScalarType::Boolean,
                default: None,
                constraints: ScalarConstraints::None,
            },
        ];
        library.functions = vec![spec.clone()];
        DEFAULT_COPIES.with(|n| n.set(0));
        let missing = prepare(&library, &spec, Default::default(), Default::default())
            .err()
            .unwrap();
        assert_eq!(missing.kind(), NodeErrorKind::InvalidInput);
        assert_eq!(missing.field(), Some("required"));
        assert_eq!(DEFAULT_COPIES.with(std::cell::Cell::get), 0);
        let args = || CallArguments {
            inputs: BTreeMap::from([("required".into(), DataValue::Boolean(true))]),
            parameters: BTreeMap::new(),
        };
        let low = prepare(
            &library,
            &spec,
            args(),
            DataLimits {
                total_bytes: 1024,
                ..Default::default()
            },
        )
        .err()
        .unwrap();
        assert_eq!(low.kind(), NodeErrorKind::BudgetExceeded);
        assert_eq!(DEFAULT_COPIES.with(std::cell::Cell::get), 0);
        let prepared = prepare(&library, &spec, args(), Default::default()).unwrap();
        assert_eq!(DEFAULT_COPIES.with(std::cell::Cell::get), 1);
        assert_eq!(
            prepared.inputs["defaulted"],
            spec.inputs[0].default.clone().unwrap()
        );
    }
    #[test]
    fn late_missing_required_value_does_not_clone_an_earlier_string_default() {
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        let mut spec = library.functions.remove(0);
        spec.inputs = vec![
            CallablePortSpec {
                key: "defaulted".into(),
                name: "defaulted".into(),
                value_type: ScalarType::String,
                default: Some(DataValue::String("test".repeat(100))),
                constraints: ScalarConstraints::None,
            },
            CallablePortSpec {
                key: "required".into(),
                name: "required".into(),
                value_type: ScalarType::Boolean,
                default: None,
                constraints: ScalarConstraints::None,
            },
        ];
        spec.outputs.clear();
        spec.parameters.clear();
        library.functions = vec![spec.clone()];
        let callable = NativeCallable::new(
            spec,
            NativeInvoker::TypedCompute(|_| panic!("missing tuple reached body")),
        );
        DEFAULT_COPIES.with(|count| count.set(0));
        let error = execute(
            &library,
            &callable,
            Default::default(),
            DataLimits::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), NodeErrorKind::InvalidInput);
        assert_eq!(error.field(), Some("required"));
        assert_eq!(DEFAULT_COPIES.with(std::cell::Cell::get), 0);
    }
}

pub(crate) fn validate_outputs_with_context(
    spec: &CallableSpec,
    outputs: &mut OwnedOutputs,
    context: &DataContext<'_>,
) -> NodeResult<()> {
    if outputs.values.len() != spec.outputs.len()
        || outputs
            .values
            .keys()
            .any(|k| !spec.outputs.iter().any(|f| &f.key == k))
    {
        return Err(NodeError::invalid_output(
            "typed output tuple must be complete and exact",
        ));
    }
    for field in &spec.outputs {
        let capacity = outputs
            .values
            .get_key_value(&field.key)
            .ok_or_else(|| NodeError::invalid_output("typed output missing"))?
            .0
            .capacity();
        let value = outputs.values.get_mut(&field.key).ok_or_else(|| {
            NodeError::invalid_output("typed output missing").with_field(&field.key)
        })?;
        context
            .budget
            .borrow_mut()
            .add(&field.key, capacity, value)?;
        normalize_field(context, value, field.value_type, &field.constraints)
            .map_err(|e| NodeError::invalid_output(e.message()).with_field(&field.key))?;
    }

    Ok(())
}
pub(crate) fn validate_outputs(
    library: &LibrarySpec,
    spec: &CallableSpec,
    mut outputs: OwnedOutputs,
    limits: DataLimits,
) -> NodeResult<OwnedOutputs> {
    typed_spec(library, spec)?;
    let context = DataContext::with_budget(
        library,
        std::rc::Rc::new(std::cell::RefCell::new(Budget::new(limits)?)),
    )?;
    validate_outputs_with_context(spec, &mut outputs, &context)?;
    Ok(outputs)
}
