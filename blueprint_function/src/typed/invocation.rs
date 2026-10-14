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
        context.reserve_rows::<(String, DataValue)>(keys.len())?;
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
    fn add_default(&mut self, key: &str, value: &ScalarValue) -> NodeResult<()> {
        let text = match value {
            ScalarValue::String(value) => value.len(),
            _ => 0,
        };
        if text > self.limits.string_bytes
            || text + std::mem::size_of::<DataValue>() > self.limits.value_bytes
            || self.nodes >= self.limits.nodes
        {
            return Err(NodeError::sdk(
                NodeErrorKind::BudgetExceeded,
                "typed default budget exceeded before clone",
            ));
        }
        self.nodes += 1;
        self.bytes = self
            .bytes
            .checked_add(text + std::mem::size_of::<DataValue>() + key.len() + 128)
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
                            .checked_mul(std::mem::size_of::<(FieldId, DataValue)>() + 128)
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
            .checked_add(key_capacity.max(key.len()) + 128)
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
    library
        .validate(Default::default())
        .map_err(|e| NodeError::invalid_contract(e.to_string()))?;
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
        || spec.parameters.iter().any(|f| {
            matches!(
                f.value_type,
                ScalarType::Named(_) | ScalarType::Bytes | ScalarType::Color | ScalarType::Vector
            )
        })
    {
        return Err(NodeError::invalid_contract(
            "typed first profile excludes Bytes and compound callable parameters",
        ));
    }
    Ok(())
}
fn validate_field(
    context: &DataContext<'_>,
    value: &mut DataValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    let pin = match ty {
        ScalarType::Boolean => PinType::Boolean,
        ScalarType::Integer => PinType::Integer,
        ScalarType::Number | ScalarType::Number32 => PinType::Number,
        ScalarType::String => PinType::String,
        ScalarType::Color => PinType::Color,
        ScalarType::Vector => PinType::Vector,
        ScalarType::Named(id) => PinType::NamedType(id),
        ScalarType::Bytes => {
            return Err(NodeError::invalid_input(
                "Bytes requires its independent profile",
            ));
        }
    };
    constraints
        .validate_for(ty)
        .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    intrinsic(value, false)?;
    blueprint_definition::validate_author_value_with_context(
        value,
        pin,
        Default::default(),
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
    )
    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    match (ty, &*value) {
        (ScalarType::Boolean, DataValue::Boolean(v)) => {
            constraints
                .validate_value(ty, &ScalarValue::Boolean(*v))
                .map_err(|e| NodeError::invalid_input(e.to_string()))?;
        }
        (ScalarType::Integer, DataValue::Integer(v)) => {
            constraints
                .validate_value(ty, &ScalarValue::Integer(*v))
                .map_err(|e| NodeError::invalid_input(e.to_string()))?;
        }
        (ScalarType::Number | ScalarType::Number32, DataValue::Number(v)) => {
            constraints
                .validate_value(ty, &ScalarValue::Number(*v))
                .map_err(|e| NodeError::invalid_input(e.to_string()))?;
        }
        (ScalarType::String, DataValue::String(v)) => constraints
            .validate_string_value(v)
            .map_err(|e| NodeError::invalid_input(e.to_string()))?,
        _ => {}
    };
    Ok(())
}
fn validate_default(
    value: &ScalarValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    if let ScalarValue::String(value) = value {
        if ty != ScalarType::String {
            return Err(NodeError::invalid_input("default type differs"));
        }
        return constraints
            .validate_string_value(value)
            .map_err(|e| NodeError::invalid_input(e.to_string()));
    }
    constraints
        .validate_value(ty, value)
        .map(|_| ())
        .map_err(|e| NodeError::invalid_input(e.to_string()))
}
fn normalize_field(
    context: &DataContext<'_>,
    value: &mut DataValue,
    ty: ScalarType,
    constraints: &ScalarConstraints,
) -> NodeResult<()> {
    let pin = match ty {
        ScalarType::Boolean => PinType::Boolean,
        ScalarType::Integer => PinType::Integer,
        ScalarType::Number | ScalarType::Number32 => PinType::Number,
        ScalarType::String => PinType::String,
        ScalarType::Color => PinType::Color,
        ScalarType::Vector => PinType::Vector,
        ScalarType::Named(id) => PinType::NamedType(id),
        ScalarType::Bytes => {
            return Err(NodeError::invalid_input(
                "Bytes requires its independent profile",
            ));
        }
    };
    constraints
        .validate_for(ty)
        .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    intrinsic(value, false)?;
    blueprint_definition::validate_author_value_with_context(
        value,
        pin,
        Default::default(),
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
    )
    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    let scalar = match (ty, &*value) {
        (ScalarType::Boolean, DataValue::Boolean(v)) => Some(ScalarValue::Boolean(*v)),
        (ScalarType::Integer, DataValue::Integer(v)) => Some(ScalarValue::Integer(*v)),
        (ScalarType::Number | ScalarType::Number32, DataValue::Number(v)) => {
            Some(ScalarValue::Number(*v))
        }
        (ScalarType::String, DataValue::String(v)) => {
            constraints
                .validate_string_value(v)
                .map_err(|e| NodeError::invalid_input(e.to_string()))?;
            None
        }
        _ => None,
    };
    let scalar = scalar
        .map(|v| {
            constraints
                .validate_value(ty, &v)
                .map_err(|e| NodeError::invalid_input(e.to_string()))
        })
        .transpose()?;
    blueprint_definition::normalize_author_value_with_context(
        value,
        pin,
        Default::default(),
        blueprint_definition::AuthorTypeContext::Library(&context.library.types),
    )
    .map_err(|e| NodeError::invalid_input(e.to_string()))?;
    if let Some(value_scalar) = scalar {
        *value = match value_scalar {
            ScalarValue::Boolean(v) => DataValue::Boolean(v),
            ScalarValue::Integer(v) => DataValue::Integer(v),
            ScalarValue::Number(v) => DataValue::Number(v),
            ScalarValue::String(_) => unreachable!("String preflight avoids copying"),
        };
    }
    intrinsic(value, true)
}
#[cfg(test)]
std::thread_local! {static DEFAULT_COPIES:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};}
fn default_value(value: &ScalarValue, limits: DataLimits) -> NodeResult<DataValue> {
    Ok(match value {
        ScalarValue::Boolean(v) => DataValue::Boolean(*v),
        ScalarValue::Integer(v) => DataValue::Integer(*v),
        ScalarValue::Number(v) => DataValue::Number(*v),
        ScalarValue::String(v) => {
            if v.len() > limits.string_bytes
                || v.len() + std::mem::size_of::<DataValue>() + 128 > limits.total_bytes
            {
                return Err(NodeError::sdk(
                    NodeErrorKind::BudgetExceeded,
                    "typed default budget exceeded before clone",
                ));
            }
            #[cfg(test)]
            DEFAULT_COPIES.with(|count| count.set(count.get() + 1));
            DataValue::String(v.clone())
        }
    })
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
            validate_default(default, field.value_type, &field.constraints)?;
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
            validate_default(default, field.value_type, &field.constraints)?;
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
                default: Some(ScalarValue::String("test".repeat(100))),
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
