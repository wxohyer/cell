//! 蓝图检查器上下文（InspectorContext）、函数库字段描述符生成、校验与上下文编辑解析。

use super::*;

#[derive(Clone, Debug)]
pub struct InspectorContext {
    pub document: cell_id::CellId,
    pub graph: crate::GraphTarget,
    pub definition: std::sync::Arc<crate::BlueprintDefinition>,
    pub host_specs: Vec<blueprint::HostOperationSpec>,
    /// Validated owning-host binding categories; absent metadata cannot grant Animator choices.
    pub library_bindings: Option<LibraryBindingContext>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryBindingContext {
    pub host_kind: blueprint_definition::LibraryHostKind,
    pub bindings: std::collections::BTreeMap<crate::BindingId, blueprint_definition::ObjectKind>,
    /// Exact imports whose owning resource contract was verified as UI.
    pub public_ui_imports: std::collections::BTreeSet<crate::ImportId>,
}
impl LibraryBindingContext {
    pub fn validate(&self, definition: &crate::BlueprintDefinition) -> Result<(), String> {
        let declared = definition
            .bindings
            .iter()
            .filter(|binding| binding.kind == crate::BindingKind::LocalTarget)
            .map(|binding| binding.id)
            .collect::<std::collections::BTreeSet<_>>();
        if self.public_ui_imports.len() > crate::DefinitionLimits::default().declarations
            || self.public_ui_imports.iter().any(|id| {
                !definition.imports.iter().any(|import| {
                    import.id == *id
                        && definition.bindings.iter().any(|binding| {
                            binding.id == import.binding
                                && binding.kind == crate::BindingKind::Resource
                        })
                })
            })
        {
            return Err("公开属性 UI import 投影不属于当前定义".into());
        }
        if self.bindings.len() > crate::DefinitionLimits::default().declarations
            || self.bindings.keys().any(|id| !declared.contains(id))
        {
            return Err("对象绑定类别投影不属于当前定义".into());
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceChoice {
    pub label: String,
    pub value: cell_semantics::SemanticValue,
}

/// Labels are presentation only. Keep the original eligible declaration order
/// and exact BindingId value independently of normalized, potentially repeated names.
pub(super) fn library_context_choices(
    bindings: &[crate::BindingDeclaration],
) -> Vec<ReferenceChoice> {
    const UNCONFIGURED: &str = "未配置对象绑定";
    let eligible = bindings
        .iter()
        .filter(|binding| binding.kind == crate::BindingKind::LocalTarget)
        .map(|binding| {
            (
                binding,
                binding
                    .name
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        })
        .collect::<Vec<_>>();
    let mut names = std::collections::BTreeSet::new();
    let ambiguous = eligible
        .iter()
        .any(|(_, name)| name == UNCONFIGURED || !names.insert(name.as_str()));
    let mut result = Vec::with_capacity(eligible.len() + 1);
    result.push(ReferenceChoice {
        label: UNCONFIGURED.into(),
        value: cell_semantics::SemanticValue::Null,
    });
    result.extend(
        eligible
            .into_iter()
            .enumerate()
            .map(|(index, (binding, name))| ReferenceChoice {
                label: if ambiguous {
                    format!("{}. {}", index + 1, name)
                } else {
                    name
                },
                value: crate::function_library::context_value(binding.id),
            }),
    );
    result
}
#[derive(Clone, Copy)]
pub(super) struct ChoiceContext<'a> {
    pub(super) document: cell_id::CellId,
    pub(super) graph: crate::GraphTarget,
    pub(super) current: Option<&'a crate::BlueprintWorkingDefinition>,
    pub(super) current_graph: Option<&'a crate::BlueprintWorkingGraph>,
    pub(super) definition: &'a crate::BlueprintDefinition,
    pub(super) host_specs: &'a [blueprint::HostOperationSpec],
    pub(super) library_bindings: Option<&'a LibraryBindingContext>,
}
impl<'a> From<&'a InspectorContext> for ChoiceContext<'a> {
    fn from(ctx: &'a InspectorContext) -> Self {
        Self {
            document: ctx.document,
            graph: ctx.graph,
            current: None,
            current_graph: None,
            definition: &ctx.definition,
            host_specs: &ctx.host_specs,
            library_bindings: ctx.library_bindings.as_ref(),
        }
    }
}
impl ChoiceContext<'_> {
    pub(super) fn input_event(&self, node: &BlueprintNode) -> Option<crate::BlueprintInputEvent> {
        let crate::GraphTarget::Definition { graph, .. } = self.graph;
        if !node.template.is_event_entry() || !choice_context_valid(self) {
            return None;
        }
        crate::BlueprintInputEvent::from_entry_bindings(
            node.template,
            self.handlers()
                .filter(|handler| handler.entry == node.id && handler.graph == graph)
                .map(|handler| {
                    let event = self.events().find(|event| event.id == handler.event)?;
                    crate::BlueprintInputEvent::from_declarations(handler, event)
                }),
        )
    }

    pub(super) fn variables(&self) -> impl Iterator<Item = &crate::VariableDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.variables_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.variables)
                    .into_iter()
                    .flatten(),
            )
    }
    pub(super) fn interfaces(&self) -> impl Iterator<Item = &crate::InterfaceDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.interfaces_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.interfaces)
                    .into_iter()
                    .flatten(),
            )
    }
    pub(super) fn bindings(&self) -> impl Iterator<Item = &crate::BindingDeclaration> {
        self.current
            .into_iter()
            .flat_map(|c| c.bindings_iter())
            .chain(
                self.current
                    .is_none()
                    .then_some(&self.definition.bindings)
                    .into_iter()
                    .flatten(),
            )
    }
    pub(super) fn handlers(&self) -> impl Iterator<Item = &crate::EventHandlerDeclaration> {
        self.current.into_iter().flat_map(|c| c.handlers()).chain(
            self.current
                .is_none()
                .then_some(&self.definition.handlers)
                .into_iter()
                .flatten(),
        )
    }
    pub(super) fn events(&self) -> impl Iterator<Item = &crate::EventDeclaration> {
        self.current.into_iter().flat_map(|c| c.events()).chain(
            self.current
                .is_none()
                .then_some(&self.definition.events)
                .into_iter()
                .flatten(),
        )
    }
}
pub(super) fn choice_context_valid(ctx: &ChoiceContext<'_>) -> bool {
    let crate::GraphTarget::Definition { definition, graph } = ctx.graph;
    ctx.definition.id == definition
        && match ctx.current {
            Some(_) => ctx.current_graph.is_some_and(|g| g.target() == ctx.graph),
            None => ctx.definition.graph(graph).is_some(),
        }
}
pub(super) fn context_valid(ctx: &InspectorContext) -> bool {
    choice_context_valid(&ctx.into())
}
pub(super) fn choice_port_ref(
    ctx: &ChoiceContext<'_>,
    group: &str,
    owner: impl std::fmt::Display,
    port: crate::PortId,
) -> cell_semantics::SemanticValue {
    cell_semantics::SemanticValue::Reference(Box::new(cell_semantics::SemanticRef::document_path(
        "blueprint.interface_port".parse().unwrap(),
        ctx.document,
        cell_semantics::SemanticPath::new(format!(
            "behavior/{}/{group}/{owner}/ports/{port}",
            ctx.definition.id
        ))
        .unwrap(),
    )))
}
pub(super) fn contextualize_field(
    node: &BlueprintNode,
    field: &mut FieldSpec,
    ctx: &InspectorContext,
) {
    if matches!(
        field.field,
        Field::Symbol
            | Field::ReceiverEvent
            | Field::HostOperation
            | Field::ConversionType
            | Field::Comparison
    ) {
        field.editor = FieldEditorKind::Reference;
    }
    if field.field == Field::HostVersion {
        field.editor = FieldEditorKind::ReadOnly;
        return;
    }
    if field.editor == FieldEditorKind::Reference {
        if !context_valid(ctx) {
            field.editor = FieldEditorKind::ReadOnly;
        } else if let Some(value) = field_value(node, field.field, ctx)
            && let Some(choice) = choices(node, field.field, ctx)
                .iter()
                .find(|c| c.value == value)
        {
            field.value = choice.label.clone();
        }
    }
}

fn input_key_field(event: crate::BlueprintInputEvent) -> FieldSpec {
    FieldSpec {
        field: Field::InputKey,
        key: Field::InputKey.key(),
        label: "Input Key".into(),
        editor: FieldEditorKind::Reference,
        value: event.input.label().into(),
    }
}

impl InputModifier {
    const ALL: [Self; 4] = [Self::Command, Self::Alt, Self::Shift, Self::Control];

    fn field(self, modifiers: crate::BlueprintInputModifiers) -> FieldSpec {
        let field = Field::InputModifier(self);
        let (label, value) = match self {
            Self::Command => ("Command", modifiers.command),
            Self::Alt => ("Alt", modifiers.alt),
            Self::Shift => ("Shift", modifiers.shift),
            Self::Control => ("Control", modifiers.control),
        };
        FieldSpec {
            field,
            key: field.key(),
            label: label.into(),
            editor: FieldEditorKind::Boolean,
            value: value.to_string(),
        }
    }

    fn set(self, modifiers: &mut crate::BlueprintInputModifiers, value: bool) {
        match self {
            Self::Command => modifiers.command = value,
            Self::Alt => modifiers.alt = value,
            Self::Shift => modifiers.shift = value,
            Self::Control => modifiers.control = value,
        }
    }
}

/// Contextual single-field read. Dynamic SDK values use their typed descriptor directly.
pub fn field_with_context(
    node: &BlueprintNode,
    requested: Field,
    ctx: &InspectorContext,
) -> Option<FieldSpec> {
    match requested {
        Field::InputKey => ChoiceContext::from(ctx)
            .input_event(node)
            .map(input_key_field),
        Field::InputModifier(modifier) => ChoiceContext::from(ctx)
            .input_event(node)
            .map(|event| modifier.field(event.modifiers)),
        Field::LibraryInput(_) | Field::LibraryParameter(_) => {
            let (_, import, _, _) = library_context(node, ctx).ok()?;
            library_row(
                requested,
                library_field(node, requested, ctx).ok()?,
                import,
                ctx,
            )
            .ok()
        }
        Field::LibraryDiagnostic | Field::LibraryErrorMode | Field::LibraryContext => {
            // These rows depend on the callable schema, so they only participate in Structure.
            None
        }
        _ => {
            let mut row = field(node, requested)?;
            contextualize_field(node, &mut row, ctx);
            Some(row)
        }
    }
}

pub fn fields_with_context(node: &BlueprintNode, ctx: &InspectorContext) -> Vec<FieldSpec> {
    let mut result = fields(node);
    for field in &mut result {
        contextualize_field(node, field, ctx);
    }
    if let Some(event) = ChoiceContext::from(ctx).input_event(node) {
        result.push(input_key_field(event));
        result.extend(InputModifier::ALL.map(|modifier| modifier.field(event.modifiers)));
    }
    if matches!(node.property, crate::NodeProperty::LibraryCall(_)) {
        match library_fields(node, ctx) {
            Ok((diagnostic, fields)) => {
                if let Some(row) = result
                    .iter_mut()
                    .find(|row| row.field == Field::LibraryDiagnostic)
                {
                    row.value = diagnostic;
                }
                result.extend(fields);
            }
            Err(error) => {
                if let Some(row) = result
                    .iter_mut()
                    .find(|row| row.field == Field::LibraryDiagnostic)
                {
                    row.value = error;
                }
            }
        }
    }
    result
}

pub(super) type LibraryContextParts<'a> = (
    &'a blueprint_definition::LibraryCallProperty,
    &'a blueprint_definition::LibraryImport,
    &'a crate::function_library_contract::CallableSpec,
    &'a crate::function_library_contract::ExactCallableRef,
);

pub(super) fn library_context<'a>(
    node: &BlueprintNode,
    ctx: &'a InspectorContext,
) -> Result<LibraryContextParts<'a>, String> {
    library_choice_context(node, &ctx.into())
}
pub(super) fn library_choice_context<'a>(
    node: &BlueprintNode,
    ctx: &ChoiceContext<'a>,
) -> Result<LibraryContextParts<'a>, String> {
    if !choice_context_valid(ctx) {
        return Err("函数库字段上下文已失效或属于另一份定义".into());
    }
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    let author = ctx
        .definition
        .graph(graph)
        .and_then(|graph| graph.nodes.iter().find(|author| author.id == node.id))
        .ok_or_else(|| "函数库节点不属于当前图".to_owned())?;
    if node.template != crate::NodeTemplate::LibraryCall
        || author.template != node.template
        || author.property != node.property
        || author.dynamic_pins != node.dynamic_pins
        || author.pins.len() != node.pin_count()
        || author
            .pins
            .iter()
            .enumerate()
            .any(|(index, id)| node.pin_id(index) != Some(*id))
    {
        return Err("函数库节点投影已过期，请从当前作者状态刷新".into());
    }
    let crate::NodeProperty::LibraryCall(property) = &author.property else {
        return Err("当前节点不是函数库调用".into());
    };
    let (import, spec, reference) = ctx
        .definition
        .library_callable(property)
        .map_err(|error| error.to_string())?;
    reference.validate().map_err(|error| error.to_string())?;
    if reference.identity.library != import.library.identity()
        || reference.identity.contract_version != spec.version
    {
        return Err("保留的函数库合同与精确引用身份不一致".into());
    }
    Ok((property, import, spec, reference))
}

pub(super) struct LibraryField<'a> {
    pub(super) name: &'a str,
    pub(super) value_type: crate::function_library_contract::ScalarType,
    pub(super) constraints: &'a crate::function_library_contract::ScalarConstraints,
    pub(super) value: Option<&'a blueprint_definition::AuthorValue>,
    pub(super) is_override: bool,
}

pub(super) fn library_field<'a>(
    node: &BlueprintNode,
    field: Field,
    ctx: &'a InspectorContext,
) -> Result<LibraryField<'a>, String> {
    use crate::function_library_contract::{CallablePortRole, derive_parameter_id, derive_port_id};
    let (property, import, spec, _) = library_context(node, ctx)?;
    match field {
        Field::LibraryInput(id) => {
            let input = spec
                .inputs
                .iter()
                .find(|input| {
                    derive_port_id(
                        import.library.namespace,
                        &spec.id,
                        CallablePortRole::Input,
                        &input.key,
                    )
                    .ok()
                        == Some(id)
                })
                .ok_or_else(|| "输入 PortId 属于另一个函数、方向或旧合同".to_owned())?;
            Ok(LibraryField {
                name: &input.name,
                value_type: input.value_type,
                constraints: &input.constraints,
                value: property.input_overrides.get(&id).or(input.default.as_ref()),
                is_override: property.input_overrides.contains_key(&id),
            })
        }
        Field::LibraryParameter(id) => {
            let parameter = spec
                .parameters
                .iter()
                .find(|parameter| {
                    derive_parameter_id(import.library.namespace, &spec.id, &parameter.key).ok()
                        == Some(id)
                })
                .ok_or_else(|| "属性 FieldId 属于另一个函数或旧合同".to_owned())?;
            Ok(LibraryField {
                name: &parameter.name,
                value_type: parameter.value_type,
                constraints: &parameter.constraints,
                value: property
                    .parameter_overrides
                    .get(&id)
                    .or(parameter.default.as_ref()),
                is_override: property.parameter_overrides.contains_key(&id),
            })
        }
        _ => Err("当前字段不是函数库输入或属性".into()),
    }
}

pub(super) fn library_fields(
    node: &BlueprintNode,
    ctx: &InspectorContext,
) -> Result<(String, Vec<FieldSpec>), String> {
    use crate::function_library_contract::{
        CallablePortRole, ImplementationRef, derive_parameter_id, derive_port_id,
    };
    let (property, import, spec, reference) = library_context(node, ctx)?;
    let source = match &reference.implementation {
        ImplementationRef::Builtin {
            implementation_release,
            ..
        } => format!("内置发行 {implementation_release}"),
        ImplementationRef::Wasm { package_digest, .. } => format!("WASM 包 {package_digest}"),
    };
    let diagnostic = format!(
        "{} @ {}；{} @ {}；{:?} / {:?}；{}；契约 {}。运行可用性由编译核验。",
        import.library.id,
        import.library.version,
        spec.id,
        spec.version,
        spec.effect,
        spec.call_kind,
        source,
        reference.identity.contract_digest
    );
    let mut rows = Vec::with_capacity(spec.inputs.len() + spec.parameters.len());
    if crate::library_error_authoring::capture_business_eligible(spec, reference) {
        rows.push(FieldSpec {
            field: Field::LibraryErrorMode,
            key: Field::LibraryErrorMode.key(),
            label: "业务错误".into(),
            editor: FieldEditorKind::Choice,
            value: crate::library_error_authoring::error_mode_name(property.error_mode).into(),
        });
    }
    if spec.host_context.is_some() {
        let public = spec.host_context
            == Some(crate::function_library_contract::HostContextSpec::UiPublicPropertyNumber);
        let label = property
            .context_target
            .and_then(|target| match target {
                blueprint_definition::LibraryContextTarget::Binding { binding } => ctx
                    .definition
                    .bindings
                    .iter()
                    .find(|candidate| candidate.id == binding)
                    .map(|candidate| candidate.name.clone()),
                blueprint_definition::LibraryContextTarget::PublicInterface { import } => ctx
                    .definition
                    .imports
                    .iter()
                    .find(|candidate| candidate.id == import)
                    .map(|candidate| candidate.name.clone()),
            })
            .unwrap_or_else(|| {
                if public {
                    "未配置公开属性".into()
                } else {
                    "未配置对象绑定".into()
                }
            });
        rows.push(FieldSpec {
            field: Field::LibraryContext,
            key: Field::LibraryContext.key(),
            label: if public {
                "公开 Number 属性".into()
            } else {
                "对象绑定".into()
            },
            editor: FieldEditorKind::Reference,
            value: label,
        });
    }
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    let connected_inputs = ctx
        .definition
        .graph(graph)
        .unwrap()
        .connections
        .iter()
        .filter(|connection| connection.to_node == node.id)
        .map(|connection| connection.to_pin)
        .collect::<std::collections::BTreeSet<_>>();
    for input in &spec.inputs {
        let id = derive_port_id(
            import.library.namespace,
            &spec.id,
            CallablePortRole::Input,
            &input.key,
        )
        .map_err(|error| error.to_string())?;
        let field = Field::LibraryInput(id);
        let mut row = library_row(
            field,
            LibraryField {
                name: &input.name,
                value_type: input.value_type,
                constraints: &input.constraints,
                value: property.input_overrides.get(&id).or(input.default.as_ref()),
                is_override: property.input_overrides.contains_key(&id),
            },
            import,
            ctx,
        )?;
        if node
            .pins()
            .iter()
            .position(|pin| pin.port == Some(id))
            .and_then(|index| node.pin_id(index))
            .is_some_and(|pin| connected_inputs.contains(&pin))
        {
            // The override remains editable as the value used after disconnect.
            // Connections retain priority; no runtime value is copied into it.
            row.label = format!("{}（已连线）", row.label).into();
        }
        rows.push(row);
    }
    for parameter in &spec.parameters {
        let id = derive_parameter_id(import.library.namespace, &spec.id, &parameter.key)
            .map_err(|error| error.to_string())?;
        let field = Field::LibraryParameter(id);
        rows.push(library_row(
            field,
            LibraryField {
                name: &parameter.name,
                value_type: parameter.value_type,
                constraints: &parameter.constraints,
                value: property
                    .parameter_overrides
                    .get(&id)
                    .or(parameter.default.as_ref()),
                is_override: property.parameter_overrides.contains_key(&id),
            },
            import,
            ctx,
        )?);
    }
    Ok((diagnostic, rows))
}

pub(super) fn validate_library_field(
    descriptor: &LibraryField<'_>,
    import: &blueprint_definition::LibraryImport,
    ctx: &InspectorContext,
) -> Result<(), String> {
    use crate::function_library_contract::*;
    if let Some(value) = descriptor.value {
        if descriptor.is_override {
            ctx.definition
                .validate_library_call_value(
                    import.id,
                    descriptor.value_type,
                    descriptor.constraints,
                    value,
                )
                .map_err(|e| e.to_string())?;
        } else {
            validate_library_author_field(
                value,
                library_field_pin_type(descriptor.value_type).map_err(|e| e.to_string())?,
                descriptor.value_type,
                descriptor.constraints,
                blueprint_definition::AuthorTypeContext::Library(&import.library.types),
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
pub(super) fn library_row(
    field: Field,
    descriptor: LibraryField<'_>,
    import: &blueprint_definition::LibraryImport,
    ctx: &InspectorContext,
) -> Result<FieldSpec, String> {
    use crate::function_library_contract::ScalarType;
    use blueprint_definition::AuthorValue;
    validate_library_field(&descriptor, import, ctx)?;
    let editor = match descriptor.value_type {
        ScalarType::Boolean if descriptor.value.is_some() => FieldEditorKind::Boolean,
        ScalarType::Boolean => FieldEditorKind::Text,
        ScalarType::Integer => FieldEditorKind::Integer,
        ScalarType::Number | ScalarType::Number32 => FieldEditorKind::Decimal,
        ScalarType::String => FieldEditorKind::Text,
        ScalarType::Bytes => FieldEditorKind::ReadOnly,
        ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector => {
            FieldEditorKind::AuthorValue
        }
    };
    let value = match descriptor.value {
        Some(AuthorValue::Boolean(v)) => v.to_string(),
        Some(AuthorValue::Integer(v)) => v.to_string(),
        Some(AuthorValue::Number(v)) if descriptor.value_type == ScalarType::Number32 => {
            (*v as f32).to_string()
        }
        Some(AuthorValue::Number(v)) => v.to_string(),
        Some(AuthorValue::String(v)) => v.clone(),
        Some(AuthorValue::Array { items, .. }) => format!("列表 · {} 项", items.len()),
        Some(AuthorValue::Struct { fields, .. }) => format!("记录 · {} 个字段", fields.len()),
        Some(AuthorValue::Enum { .. }) => "枚举值".into(),
        Some(AuthorValue::Color(_)) => "颜色 · RGBA".into(),
        Some(AuthorValue::Vector(_)) => "向量 · XYZ".into(),
        None if descriptor.value_type == ScalarType::Bytes => "仅连线输入".into(),
        None if editor == FieldEditorKind::AuthorValue => "未设置".into(),
        None => String::new(),
        Some(_) => return Err("函数库字段类型不匹配".into()),
    };
    Ok(FieldSpec {
        field,
        key: field.key(),
        label: library_field_label(descriptor.name, descriptor.constraints).into(),
        editor,
        value,
    })
}

/// Owned, bounded display candidate; it carries author addresses, never a Run Source.
pub struct LibraryAuthorField {
    pub ty: crate::PinType,
    pub value: Option<blueprint_definition::AuthorValue>,
}
pub fn library_author_field_with_context(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Result<LibraryAuthorField, String> {
    use crate::function_library_contract::*;
    use blueprint_definition::{AuthorValue, PinType};
    let (_, import, _, _) = library_context(node, ctx)?;
    let descriptor = library_field(node, field, ctx)?;
    if descriptor.value_type == ScalarType::Bytes {
        return Err("字节值只能由运行时连线提供".into());
    }
    validate_library_field(&descriptor, import, ctx)?;
    let ty = blueprint_definition::library_field_pin_type(import.id, descriptor.value_type);
    let value = descriptor
        .value
        .map(|value| -> Result<AuthorValue, String> {
            let mut value = value.clone(); // Whole borrowed shape/cost admitted above.
            if descriptor.is_override {
                ctx.definition
                    .normalize_library_call_value(
                        import.id,
                        descriptor.value_type,
                        descriptor.constraints,
                        &mut value,
                    )
                    .map_err(|e| e.to_string())?;
            } else {
                normalize_library_author_field(
                    &mut value,
                    library_field_pin_type(descriptor.value_type).map_err(|e| e.to_string())?,
                    descriptor.value_type,
                    descriptor.constraints,
                    blueprint_definition::AuthorTypeContext::Library(&import.library.types),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
                fn qualify(value: &mut AuthorValue, import: crate::LibraryImportId) {
                    match value {
                        AuthorValue::Array { ty, items } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                            for value in items {
                                qualify(value, import);
                            }
                        }
                        AuthorValue::Struct { ty, fields } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                            for value in fields.values_mut() {
                                qualify(value, import);
                            }
                        }
                        AuthorValue::Enum { ty, .. } => {
                            if let PinType::NamedType(type_id) = *ty {
                                *ty = PinType::LibraryType { import, type_id };
                            }
                        }
                        _ => {}
                    }
                }
                qualify(&mut value, import.id);
            }
            Ok(value)
        })
        .transpose()?;
    Ok(LibraryAuthorField { ty, value })
}
pub fn author_field_edit_with_context(
    node: &BlueprintNode,
    field: Field,
    value: &blueprint_definition::AuthorValue,
    ctx: &InspectorContext,
) -> Result<(BlueprintEditKind, blueprint_definition::AuthorValue), String> {
    let (_, import, _, _) = library_context(node, ctx)?;
    let descriptor = library_field(node, field, ctx)?;
    ctx.definition
        .validate_library_call_value(
            import.id,
            descriptor.value_type,
            descriptor.constraints,
            value,
        )
        .map_err(|e| e.to_string())?;
    let mut value = value.clone();
    ctx.definition
        .normalize_library_call_value(
            import.id,
            descriptor.value_type,
            descriptor.constraints,
            &mut value,
        )
        .map_err(|e| e.to_string())?;
    let edit = library_edit(
        node,
        field,
        crate::function_library::library_author_semantic(&value),
        ctx,
    )?;
    Ok((edit, value))
}

pub(super) fn library_field_label(
    name: &str,
    constraints: &crate::function_library_contract::ScalarConstraints,
) -> String {
    use crate::function_library_contract::ScalarConstraints;
    let bounds = match constraints {
        ScalarConstraints::None => Vec::new(),
        ScalarConstraints::Integer { min, max } => min
            .map(|value| format!("≥ {value}"))
            .into_iter()
            .chain(max.map(|value| format!("≤ {value}")))
            .collect(),
        ScalarConstraints::Number { min, max } => min
            .map(|value| format!("≥ {value}"))
            .into_iter()
            .chain(max.map(|value| format!("≤ {value}")))
            .collect(),
        ScalarConstraints::String { max_bytes } => vec![format!("UTF-8 ≤ {max_bytes} 字节")],
        ScalarConstraints::Bytes { max_bytes } => vec![format!("≤ {max_bytes} 字节")],
    };
    if bounds.is_empty() {
        name.into()
    } else {
        format!("{name}（{}）", bounds.join("，"))
    }
}

/// Shared GUI/headless author-intent conversion; it only validates a candidate
/// node property. Actual publication still uses the owning Project Command.
pub fn parse_field_with_context(
    node: &BlueprintNode,
    field: Field,
    text: &str,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    use crate::function_library_contract::ScalarType;
    use cell_semantics::SemanticValue as V;
    if let Field::InputModifier(modifier) = field {
        let value = text
            .trim()
            .parse::<bool>()
            .map_err(|_| "布尔输入只接受 true 或 false")?;
        let mut modifiers = ChoiceContext::from(ctx)
            .input_event(node)
            .ok_or("按键事件已失效")?
            .modifiers;
        modifier.set(&mut modifiers, value);
        return Ok(BlueprintEditKind::SetKeyEventModifiers {
            node: node.id,
            modifiers,
        });
    }
    if !matches!(field, Field::LibraryInput(_) | Field::LibraryParameter(_)) {
        return parse_field(node, field, text);
    }
    let descriptor = library_field(node, field, ctx)?;
    let value = match descriptor.value_type {
        ScalarType::Boolean => match text.trim() {
            "true" => V::Bool(true),
            "false" => V::Bool(false),
            _ => return Err("布尔输入只接受 true 或 false；空值使用恢复默认操作".into()),
        },
        ScalarType::Integer => V::Integer(
            text.trim()
                .parse::<i64>()
                .map_err(|_| "请输入完整范围内的 64 位整数".to_owned())?,
        ),
        ScalarType::Number | ScalarType::Number32 => V::Number(
            text.trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
                .ok_or_else(|| "请输入有限数值".to_owned())?,
        ),
        ScalarType::String => V::Text(text.into()),
        ScalarType::Bytes | ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector => {
            return Err("复合值请打开结构化值编辑器；字节值仅接受运行时连线".into());
        }
    };
    library_edit(node, field, value, ctx)
}

/// Null removes the selected override, preserving absence when the contract has
/// no default. It does not synthesize false, zero or an empty string.
pub fn reset_field_with_context(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    if field == Field::LibraryContext {
        return parse_typed_field(node, field, &cell_semantics::SemanticValue::Null, ctx);
    }
    library_field(node, field, ctx)?;
    library_edit(node, field, cell_semantics::SemanticValue::Null, ctx)
}

pub(super) fn library_edit(
    node: &BlueprintNode,
    field: Field,
    value: cell_semantics::SemanticValue,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    let (name, id) = match field {
        Field::LibraryInput(id) => ("blueprint.library_input", id.to_string()),
        Field::LibraryParameter(id) => ("blueprint.library_parameter", id.to_string()),
        _ => return Err("当前字段不可作为函数库输入或属性编辑".into()),
    };
    let value = crate::function_library::override_value(id, value);
    let (call, _, _, _) = library_context(node, ctx)?;
    // The whole owner is already validated. This reducer checks only this field;
    // do not copy unrelated compound overrides into a throwaway preview.
    let mut candidate =
        crate::NodeProperty::LibraryCall(blueprint_definition::LibraryCallProperty {
            context_target: call.context_target,
            import: call.import,
            function_id: call.function_id.clone(),
            error_mode: call.error_mode,
            input_overrides: Default::default(),
            parameter_overrides: Default::default(),
        });
    crate::function_library::apply_override(&ctx.definition, &mut candidate, name, &value)
        .map_err(|error| error.to_string())?;
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: name.into(),
        value,
    })
}
