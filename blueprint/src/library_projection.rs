//! Bounded source-less candidates for external algorithms. This codec reads the
//! actual compiled table; it never constructs a table, source grant or issuer.
use crate::*;
use blueprint_definition::{
    AuthorValue, NumericContract, PinType,
    function_library::{ScalarConstraints, ScalarType, ScalarValue},
};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug)]
pub struct LibraryProjectionLimits {
    pub bytes: usize,
    pub nodes: usize,
    pub depth: usize,
    pub string_bytes: usize,
}
impl Default for LibraryProjectionLimits {
    fn default() -> Self {
        Self {
            bytes: 16 * 1024 * 1024,
            nodes: 16384,
            depth: 32,
            string_bytes: 65536,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryProjectionCost {
    pub bytes: usize,
    pub nodes: usize,
    pub temporary_bytes: usize,
}
enum ProjectionFailure {
    Invalid(String),
    Budget(&'static str),
}
impl From<&str> for ProjectionFailure {
    fn from(s: &str) -> Self {
        Self::Invalid(s.into())
    }
}
impl From<String> for ProjectionFailure {
    fn from(s: String) -> Self {
        Self::Invalid(s)
    }
}
impl ProjectionFailure {
    fn message(self) -> String {
        match self {
            Self::Invalid(s) => s,
            Self::Budget(s) => s.into(),
        }
    }
}
struct Budget {
    cost: LibraryProjectionCost,
    limits: LibraryProjectionLimits,
}
impl Budget {
    fn new(limits: LibraryProjectionLimits) -> Result<Self, ProjectionFailure> {
        let max = LibraryProjectionLimits::default();
        if limits.bytes > max.bytes
            || limits.nodes > max.nodes
            || limits.depth > max.depth
            || limits.string_bytes > max.string_bytes
        {
            return Err("library projection limits may only tighten".into());
        }
        Ok(Self {
            cost: Default::default(),
            limits,
        })
    }
    fn reserve(&mut self, bytes: usize) -> Result<(), ProjectionFailure> {
        self.cost.bytes = self
            .cost
            .bytes
            .checked_add(bytes)
            .filter(|n| *n <= self.limits.bytes)
            .ok_or(ProjectionFailure::Budget(
                "library projection allocation budget exceeded",
            ))?;
        Ok(())
    }
    fn node(&mut self, depth: usize) -> Result<(), ProjectionFailure> {
        self.cost.nodes += 1;
        if self.cost.nodes > self.limits.nodes || depth > self.limits.depth {
            return Err(ProjectionFailure::Budget(
                "library projection node/depth budget exceeded",
            ));
        }
        self.reserve(192)
    }
}
#[derive(Clone, Copy)]
enum Node<'a> {
    Runtime(&'a Value),
    Candidate(&'a AuthorValue),
}
impl<'a> Node<'a> {
    fn integer(self) -> Option<i64> {
        match self {
            Self::Runtime(Value::Int(v)) | Self::Candidate(AuthorValue::Integer(v)) => Some(*v),
            _ => None,
        }
    }
    fn number(self) -> Option<f64> {
        match self {
            Self::Runtime(Value::Float(v)) | Self::Candidate(AuthorValue::Number(v)) => Some(*v),
            _ => None,
        }
    }
    fn text(self, ty: &ValueType) -> Option<&'a str> {
        match (ty, self) {
            (ValueType::Str, Self::Runtime(Value::Str(v)))
            | (ValueType::Str, Self::Candidate(AuthorValue::String(v)))
            | (ValueType::Text, Self::Runtime(Value::Text(v)))
            | (ValueType::Text, Self::Candidate(AuthorValue::Text(v)))
            | (ValueType::Name, Self::Runtime(Value::Name(v)))
            | (ValueType::Name, Self::Candidate(AuthorValue::Name(v))) => Some(v),
            _ => None,
        }
    }
    fn nominal(self, key: &TypeKey) -> bool {
        match self {
            Self::Runtime(Value::Array(v)) => v.ty() == key,
            Self::Runtime(Value::Struct(v)) => v.ty() == key,
            Self::Runtime(Value::Enum(v)) => v.ty() == key,
            Self::Candidate(
                AuthorValue::Array {
                    ty: PinType::NamedType(id),
                    ..
                }
                | AuthorValue::Struct {
                    ty: PinType::NamedType(id),
                    ..
                }
                | AuthorValue::Enum {
                    ty: PinType::NamedType(id),
                    ..
                },
            ) => id == &key.id,
            _ => false,
        }
    }
}
fn normalize(
    node: Node<'_>,
    numeric: Option<&NumericContract>,
) -> Result<Option<ScalarValue>, ProjectionFailure> {
    let scalar = if let Some(v) = node.integer() {
        Some(ScalarValue::Integer(v))
    } else {
        node.number().map(ScalarValue::Number)
    };
    match (numeric, scalar) {
        (Some(n), Some(v)) => n
            .normalize(&v)
            .map(Some)
            .map_err(|e| ProjectionFailure::Invalid(e.to_string())),
        (Some(_), None) => Err("numeric projection has wrong leaf kind".into()),
        (None, Some(ScalarValue::Number(v))) => {
            if !v.is_finite() {
                return Err("projection number must be finite".into());
            }
            Ok(Some(ScalarValue::Number(if v == 0.0 { 0.0 } else { v })))
        }
        (_, v) => Ok(v),
    }
}
fn scan(
    table: &TypeTable,
    source: Option<&std::sync::Arc<LibraryTypeSource>>,
    ty: &ValueType,
    node: Node<'_>,
    numeric: Option<&NumericContract>,
    depth: usize,
    budget: &mut Budget,
) -> Result<(), ProjectionFailure> {
    budget.node(depth)?;
    normalize(node, numeric)?;
    match ty {
        ValueType::Int if node.integer().is_some() => {}
        ValueType::Float if node.number().is_some() => {}
        ValueType::Bool
            if matches!(
                node,
                Node::Runtime(Value::Bool(_)) | Node::Candidate(AuthorValue::Boolean(_))
            ) => {}
        ValueType::Str | ValueType::Text | ValueType::Name => {
            let text = node.text(ty).ok_or("projection String kind differs")?;
            if text.len() > budget.limits.string_bytes {
                return Err(ProjectionFailure::Budget(
                    "projection String budget exceeded",
                ));
            }
            budget.reserve(text.len())?;
        }
        ValueType::Color => {
            let v = match node {
                Node::Runtime(Value::Color(v)) | Node::Candidate(AuthorValue::Color(v)) => v,
                _ => return Err("projection Color kind differs".into()),
            };
            if v.iter().any(|v| !v.is_finite()) {
                return Err("projection Color must be finite".into());
            }
        }
        ValueType::Vector => {
            let v = match node {
                Node::Runtime(Value::Vector(v)) | Node::Candidate(AuthorValue::Vector(v)) => v,
                _ => return Err("projection Vector kind differs".into()),
            };
            if v.iter().any(|v| !v.is_finite()) {
                return Err("projection Vector must be finite".into());
            }
        }
        ValueType::Typed(key) => {
            if !matches!(&key.source,TypeSource::Library(actual) if source.is_some_and(|s|s==actual))
                || !node.nominal(key)
            {
                return Err(
                    "projection nominal identity differs from actual binding source".into(),
                );
            }
            let declaration = table
                .get(key)
                .ok_or("projection declaration absent from actual table")?;
            match (declaration, node) {
                (
                    CompiledTypeDeclaration::Array {
                        element,
                        max_items,
                        element_numeric,
                    },
                    Node::Runtime(Value::Array(v)),
                ) => {
                    if v.items().len() > *max_items as usize || v.items().len() > 4096 {
                        return Err("projection List bound exceeded".into());
                    }
                    budget.reserve(v.items().len() * 128)?;
                    for child in v.items() {
                        scan(
                            table,
                            source,
                            element,
                            Node::Runtime(child),
                            element_numeric.as_ref(),
                            depth + 1,
                            budget,
                        )?;
                    }
                }
                (
                    CompiledTypeDeclaration::Array {
                        element,
                        max_items,
                        element_numeric,
                    },
                    Node::Candidate(AuthorValue::Array { items, .. }),
                ) => {
                    if items.len() > *max_items as usize || items.len() > 4096 {
                        return Err("projection List bound exceeded".into());
                    }
                    budget.reserve(items.len() * 128)?;
                    for child in items {
                        scan(
                            table,
                            source,
                            element,
                            Node::Candidate(child),
                            element_numeric.as_ref(),
                            depth + 1,
                            budget,
                        )?;
                    }
                }
                (CompiledTypeDeclaration::Struct { fields }, Node::Runtime(Value::Struct(v))) => {
                    if fields.len() != v.fields().len() || fields.len() > 256 {
                        return Err("projection Record field set differs".into());
                    }
                    budget.reserve(fields.len() * 2048)?;
                    for (id, f) in fields {
                        let child = v
                            .fields()
                            .get(id)
                            .ok_or("projection unknown/missing FieldId")?;
                        scan(
                            table,
                            source,
                            &f.data_type,
                            Node::Runtime(child),
                            f.numeric.as_ref(),
                            depth + 1,
                            budget,
                        )?;
                    }
                }
                (
                    CompiledTypeDeclaration::Struct { fields },
                    Node::Candidate(AuthorValue::Struct { fields: values, .. }),
                ) => {
                    if fields.len() != values.len() || fields.len() > 256 {
                        return Err("projection Record field set differs".into());
                    }
                    budget.reserve(fields.len() * 2048)?;
                    for (id, f) in fields {
                        let child = values.get(id).ok_or("projection unknown/missing FieldId")?;
                        scan(
                            table,
                            source,
                            &f.data_type,
                            Node::Candidate(child),
                            f.numeric.as_ref(),
                            depth + 1,
                            budget,
                        )?;
                    }
                }
                (CompiledTypeDeclaration::Enum { variants }, Node::Runtime(Value::Enum(v)))
                    if variants.contains_key(&v.variant()) => {}
                (
                    CompiledTypeDeclaration::Enum { variants },
                    Node::Candidate(AuthorValue::Enum { variant, .. }),
                ) if variants.contains_key(variant) => {}
                _ => return Err("projection nominal shape/VariantId differs".into()),
            }
        }
        _ => return Err("projection excludes bindings, resources, handles, Bytes and None".into()),
    }
    Ok(())
}
fn root_numeric(ty: ScalarType, constraints: &ScalarConstraints) -> Option<NumericContract> {
    matches!(
        ty,
        ScalarType::Integer | ScalarType::Number | ScalarType::Number32
    )
    .then(|| NumericContract {
        value_type: ty,
        constraints: constraints.clone(),
    })
}
fn failure(kind: LibraryCallErrorKind, message: String) -> LibraryCallError {
    LibraryCallError::new(kind, "cell.library.projection", message)
}
fn projection_failure(kind: LibraryCallErrorKind, error: ProjectionFailure) -> LibraryCallError {
    match error {
        ProjectionFailure::Budget(s) => failure(LibraryCallErrorKind::Budget, s.into()),
        ProjectionFailure::Invalid(s) => failure(kind, s),
    }
}
impl CompiledLibraryCall {
    /// Dry whole-tuple admission. No candidate String/map/Vec has been allocated.
    pub fn preflight_input_projection(
        &self,
        table: &TypeTable,
        values: &NamedValues,
        limits: LibraryProjectionLimits,
    ) -> Result<LibraryProjectionCost, LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        let mut budget = Budget::new(limits).map_err(bad)?;
        self.scan_inputs(table, values, &mut budget)?;
        Ok(budget.cost)
    }
    fn scan_inputs(
        &self,
        table: &TypeTable,
        values: &NamedValues,
        budget: &mut Budget,
    ) -> Result<(), LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        if values.len() != self.inputs().len()
            || values.keys().any(|id| !self.inputs().contains_key(id))
        {
            return Err(bad("projection input tuple incomplete".into()));
        }
        budget.reserve(values.len() * 2048).map_err(bad)?;
        for (id, p) in self.inputs() {
            budget.reserve(p.key.len()).map_err(bad)?;
            let node = Node::Runtime(&values[id]);
            if p.value_type == ScalarType::String {
                p.constraints
                    .validate_string_value(
                        node.text(&ValueType::Str)
                            .ok_or_else(|| bad("expected exact String".into()))?,
                    )
                    .map_err(|e| bad(ProjectionFailure::Invalid(e.to_string())))?;
            }
            scan(
                table,
                self.type_source(),
                self.input_value_type(id).expect("frozen input type"),
                node,
                root_numeric(p.value_type, &p.constraints).as_ref(),
                0,
                budget,
            )
            .map_err(bad)?;
        }
        Ok(())
    }
    /// Admit the real VM inputs and all frozen parameters as one borrowed tuple.
    pub fn preflight_task_projection(
        &self,
        table: &TypeTable,
        values: &NamedValues,
        limits: LibraryProjectionLimits,
    ) -> Result<LibraryProjectionCost, LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        let mut budget = Budget::new(limits).map_err(bad)?;
        self.scan_inputs(table, values, &mut budget)?;
        self.scan_parameters(table, &mut budget)?;
        Ok(budget.cost)
    }
    pub fn preflight_parameter_projection(
        &self,
        table: &TypeTable,
        limits: LibraryProjectionLimits,
    ) -> Result<LibraryProjectionCost, LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        let mut budget = Budget::new(limits).map_err(bad)?;
        self.scan_parameters(table, &mut budget)?;
        Ok(budget.cost)
    }
    fn scan_parameters(
        &self,
        table: &TypeTable,
        budget: &mut Budget,
    ) -> Result<(), LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        budget
            .reserve(
                self.parameters().len() * 2048 + if self.parameters().is_empty() { 0 } else { 256 },
            )
            .map_err(bad)?;
        for p in &self.spec().parameters {
            let id = blueprint_definition::function_library::derive_parameter_id(
                self.reference().identity.library.namespace,
                &self.spec().id,
                &p.key,
            )
            .expect("frozen parameter id");
            budget.reserve(p.key.len()).map_err(bad)?;
            scan(
                table,
                self.type_source(),
                self.parameter_value_type(&id)
                    .expect("frozen parameter type"),
                Node::Candidate(&self.parameters()[&id]),
                root_numeric(p.value_type, &p.constraints).as_ref(),
                0,
                budget,
            )
            .map_err(bad)?;
        }
        Ok(())
    }

    pub fn preflight_output_projection(
        &self,
        table: &TypeTable,
        values: &BTreeMap<String, AuthorValue>,
        limits: LibraryProjectionLimits,
    ) -> Result<LibraryProjectionCost, LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Output, s);
        let mut budget = Budget::new(limits).map_err(bad)?;
        if self
            .outputs()
            .keys()
            .any(|id| matches!(self.output_value_type(id), Some(ValueType::Typed(_))))
        {
            budget.cost.temporary_bytes = 2 * 1024 * 1024;
        }
        if values.len() != self.outputs().len()
            || values
                .keys()
                .any(|key| !self.outputs().values().any(|p| &p.key == key))
        {
            return Err(bad("projection output tuple incomplete".into()));
        }
        budget.reserve(values.len() * 2048).map_err(bad)?;
        for (id, p) in self.outputs() {
            let node = Node::Candidate(&values[&p.key]);
            if p.value_type == ScalarType::String {
                p.constraints
                    .validate_string_value(
                        node.text(&ValueType::Str)
                            .ok_or_else(|| bad("expected exact String".into()))?,
                    )
                    .map_err(|e| bad(ProjectionFailure::Invalid(e.to_string())))?;
            }
            scan(
                table,
                self.type_source(),
                self.output_value_type(id).expect("frozen output type"),
                node,
                root_numeric(p.value_type, &p.constraints).as_ref(),
                0,
                &mut budget,
            )
            .map_err(bad)?;
        }
        Ok(budget.cost)
    }
}

#[cfg(test)]
std::thread_local! {static PROJECTION_MATERIALIZATIONS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)};}
#[cfg(test)]
pub(crate) fn reset_materializations() {
    PROJECTION_MATERIALIZATIONS.with(|n| n.set(0));
}
#[cfg(test)]
pub(crate) fn materializations() -> usize {
    PROJECTION_MATERIALIZATIONS.with(std::cell::Cell::get)
}
#[cfg(test)]
fn materializing() {
    PROJECTION_MATERIALIZATIONS.with(|n| n.set(n.get() + 1));
}
fn to_candidate(
    table: &TypeTable,
    ty: &ValueType,
    value: &Value,
    numeric: Option<&NumericContract>,
) -> Result<AuthorValue, String> {
    #[cfg(test)]
    materializing();
    if let Some(scalar) =
        normalize(Node::Runtime(value), numeric).map_err(ProjectionFailure::message)?
    {
        return Ok(match scalar {
            ScalarValue::Integer(v) => AuthorValue::Integer(v),
            ScalarValue::Number(v) => AuthorValue::Number(v),
            _ => unreachable!(),
        });
    }
    Ok(match (ty, value) {
        (ValueType::Bool, Value::Bool(v)) => AuthorValue::Boolean(*v),
        (ValueType::Str, Value::Str(v)) => AuthorValue::String(v.clone()),
        (ValueType::Text, Value::Text(v)) => AuthorValue::Text(v.clone()),
        (ValueType::Name, Value::Name(v)) => AuthorValue::Name(v.clone()),
        (ValueType::Color, Value::Color(v)) => {
            AuthorValue::Color(v.map(|v| if v == 0.0 { 0.0 } else { v }))
        }
        (ValueType::Vector, Value::Vector(v)) => {
            AuthorValue::Vector(v.map(|v| if v == 0.0 { 0.0 } else { v }))
        }
        (ValueType::Typed(key), Value::Array(v)) => {
            let CompiledTypeDeclaration::Array {
                element,
                element_numeric,
                ..
            } = &table[key]
            else {
                return Err("prechecked List declaration changed".into());
            };
            let mut items = Vec::with_capacity(v.items().len());
            for value in v.items() {
                items.push(to_candidate(
                    table,
                    element,
                    value,
                    element_numeric.as_ref(),
                )?);
            }
            AuthorValue::Array {
                ty: PinType::NamedType(key.id),
                items,
            }
        }
        (ValueType::Typed(key), Value::Struct(v)) => {
            let CompiledTypeDeclaration::Struct { fields } = &table[key] else {
                return Err("prechecked Record declaration changed".into());
            };
            AuthorValue::Struct {
                ty: PinType::NamedType(key.id),
                fields: fields
                    .iter()
                    .map(|(id, f)| {
                        Ok((
                            *id,
                            to_candidate(table, &f.data_type, &v.fields()[id], f.numeric.as_ref())?,
                        ))
                    })
                    .collect::<Result<_, String>>()?,
            }
        }
        (ValueType::Typed(key), Value::Enum(v)) => AuthorValue::Enum {
            ty: PinType::NamedType(key.id),
            variant: v.variant(),
        },
        _ => return Err("prechecked projection kind changed".into()),
    })
}
fn to_runtime(
    table: &TypeTable,
    ty: &ValueType,
    value: &AuthorValue,
    numeric: Option<&NumericContract>,
) -> Result<Value, String> {
    #[cfg(test)]
    materializing();
    if let Some(scalar) =
        normalize(Node::Candidate(value), numeric).map_err(ProjectionFailure::message)?
    {
        return Ok(match scalar {
            ScalarValue::Integer(v) => Value::Int(v),
            ScalarValue::Number(v) => Value::Float(v),
            _ => unreachable!(),
        });
    }
    Ok(match (ty, value) {
        (ValueType::Bool, AuthorValue::Boolean(v)) => Value::Bool(*v),
        (ValueType::Str, AuthorValue::String(v)) => Value::Str(v.clone()),
        (ValueType::Text, AuthorValue::Text(v)) => Value::Text(v.clone()),
        (ValueType::Name, AuthorValue::Name(v)) => Value::Name(v.clone()),
        (ValueType::Color, AuthorValue::Color(v)) => {
            Value::Color(v.map(|v| if v == 0.0 { 0.0 } else { v }))
        }
        (ValueType::Vector, AuthorValue::Vector(v)) => {
            Value::Vector(v.map(|v| if v == 0.0 { 0.0 } else { v }))
        }
        (ValueType::Typed(key), AuthorValue::Array { items, .. }) => {
            let CompiledTypeDeclaration::Array {
                element,
                element_numeric,
                ..
            } = &table[key]
            else {
                return Err("prechecked List declaration changed".into());
            };
            let mut projected = Vec::with_capacity(items.len());
            for value in items {
                projected.push(to_runtime(table, element, value, element_numeric.as_ref())?);
            }
            Value::Array(TypedArrayValue::new(table, key.clone(), projected)?)
        }
        (ValueType::Typed(key), AuthorValue::Struct { fields: values, .. }) => {
            let CompiledTypeDeclaration::Struct { fields } = &table[key] else {
                return Err("prechecked Record declaration changed".into());
            };
            Value::Struct(TypedStructValue::new(
                table,
                key.clone(),
                fields
                    .iter()
                    .map(|(id, f)| {
                        Ok((
                            *id,
                            to_runtime(table, &f.data_type, &values[id], f.numeric.as_ref())?,
                        ))
                    })
                    .collect::<Result<_, String>>()?,
            )?)
        }
        (ValueType::Typed(key), AuthorValue::Enum { variant, .. }) => {
            Value::Enum(TypedEnumValue::new(table, key.clone(), *variant)?)
        }
        _ => return Err("prechecked projection kind changed".into()),
    })
}
impl CompiledLibraryCall {
    /// Materialization rechecks the whole borrowed tuple. The caller must retain
    /// its external copy reservation; this pure API does not issue Runtime credits.
    pub fn project_inputs(
        &self,
        table: &TypeTable,
        values: &NamedValues,
        limits: LibraryProjectionLimits,
    ) -> Result<BTreeMap<String, AuthorValue>, LibraryCallError> {
        self.preflight_input_projection(table, values, limits)?;
        self.inputs()
            .iter()
            .map(|(id, p)| {
                Ok((
                    p.key.clone(),
                    to_candidate(
                        table,
                        self.input_value_type(id).expect("frozen input type"),
                        &values[id],
                        root_numeric(p.value_type, &p.constraints).as_ref(),
                    )
                    .map_err(|s| failure(LibraryCallErrorKind::Input, s))?,
                ))
            })
            .collect()
    }
    /// No candidate is copied until the whole input + parameter tuple passes.
    pub fn project_task_arguments(
        &self,
        table: &TypeTable,
        values: &NamedValues,
        limits: LibraryProjectionLimits,
    ) -> Result<(BTreeMap<String, AuthorValue>, BTreeMap<String, AuthorValue>), LibraryCallError>
    {
        self.preflight_task_projection(table, values, limits)?;
        let inputs = self.project_inputs(table, values, limits)?;
        let parameters = self
            .spec()
            .parameters
            .iter()
            .map(|p| {
                let id = blueprint_definition::function_library::derive_parameter_id(
                    self.reference().identity.library.namespace,
                    &self.spec().id,
                    &p.key,
                )
                .expect("frozen id");
                #[cfg(test)]
                materializing();
                Ok((p.key.clone(), self.parameters()[&id].clone()))
            })
            .collect::<Result<_, LibraryCallError>>()?;
        Ok((inputs, parameters))
    }
    /// The compiler supplies a validated library-local literal. Authority comes
    /// only from this frozen binding and the actual receiving program table.
    pub fn project_input_default(
        &self,
        table: &TypeTable,
        id: &blueprint_definition::PortId,
        value: &AuthorValue,
        limits: LibraryProjectionLimits,
    ) -> Result<Value, LibraryCallError> {
        let bad = |s| projection_failure(LibraryCallErrorKind::Input, s);
        let p = self
            .inputs()
            .get(id)
            .ok_or_else(|| bad("unknown default input".into()))?;
        let ty = self.input_value_type(id).expect("frozen input type");
        let numeric = root_numeric(p.value_type, &p.constraints);
        let mut budget = Budget::new(limits).map_err(bad)?;
        if let AuthorValue::String(s) = value {
            p.constraints
                .validate_string_value(s)
                .map_err(|e| bad(e.to_string().into()))?;
        }
        scan(
            table,
            self.type_source(),
            ty,
            Node::Candidate(value),
            numeric.as_ref(),
            0,
            &mut budget,
        )
        .map_err(bad)?;
        to_runtime(table, ty, value, numeric.as_ref())
            .map_err(|s| failure(LibraryCallErrorKind::Input, s))
    }
    /// Candidate IDs gain only the actual binding's source identity. Run authority,
    /// canonical admission and the original suspended ticket remain Runtime gates.
    pub fn project_outputs(
        &self,
        table: &TypeTable,
        values: &BTreeMap<String, AuthorValue>,
        limits: LibraryProjectionLimits,
    ) -> Result<NamedValues, LibraryCallError> {
        self.preflight_output_projection(table, values, limits)?;
        self.outputs()
            .iter()
            .map(|(id, p)| {
                Ok((
                    *id,
                    to_runtime(
                        table,
                        self.output_value_type(id).expect("frozen output type"),
                        &values[&p.key],
                        root_numeric(p.value_type, &p.constraints).as_ref(),
                    )
                    .map_err(|s| failure(LibraryCallErrorKind::Output, s))?,
                ))
            })
            .collect()
    }
}
