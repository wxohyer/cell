//! 节点行属性值来源、属性访问器与节点属性/动作遍历逻辑。

use super::*;

#[derive(Clone, Copy)]
pub(super) enum ValueSource<'a> {
    Null,
    Bool(bool),
    Integer(i64),
    Number(f64),
    Text(&'a str),
    TitleText(&'a str),
    PropertyText(&'a str),
    List(&'a [ValueSource<'a>]),
    Object(&'a [(&'static str, ValueSource<'a>)]),
    Reference(RefSource),
    NodeValue(NodePropertyRef<'a>),
    OpaqueJson(NodePropertyRef<'a>),
}
pub(super) trait PropertyVisitor {
    type Error;
    fn eligibility_slot(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn property(
        &mut self,
        key: &'static str,
        value: ValueSource<'_>,
        mutable: bool,
    ) -> Result<(), Self::Error>;
}
pub(super) fn comparison(mode: blueprint_definition::CompareMode) -> &'static str {
    use blueprint_definition::CompareMode::*;
    match mode {
        Equal => "equal",
        NotEqual => "not_equal",
        Less => "less",
        LessEqual => "less_equal",
        Greater => "greater",
        GreaterEqual => "greater_equal",
    }
}
pub(super) fn intent(intent: NodeIntent) -> &'static str {
    match intent {
        NodeIntent::Trigger => "blueprint.intent.trigger",
        NodeIntent::Decide => "blueprint.intent.decide",
        NodeIntent::ControlFlow => "blueprint.intent.control_flow",
        NodeIntent::Provide => "blueprint.intent.provide",
        NodeIntent::Transform => "blueprint.intent.transform",
        NodeIntent::Wait => "blueprint.intent.wait",
        NodeIntent::Communicate => "blueprint.intent.communicate",
    }
}
pub(super) fn with_node_value<T>(
    property: NodePropertyRef<'_>,
    visit: impl FnOnce(ValueSource<'_>) -> T,
) -> T {
    use ValueSource as V;
    match property {
        NodePropertyRef::Float(v) | NodePropertyRef::Duration(v) => visit(V::Number(v)),
        NodePropertyRef::Integer(v) => visit(V::Integer(v)),
        NodePropertyRef::Boolean(v) => visit(V::Bool(v)),
        NodePropertyRef::Text(v) | NodePropertyRef::Object(v) => visit(V::PropertyText(v)),
        NodePropertyRef::Color(v) => visit(V::List(&v.map(|v| V::Number(f64::from(v))))),
        NodePropertyRef::Vector(v) => visit(V::List(&v.map(V::Number))),
        NodePropertyRef::PrintString(p) => {
            let rgba = p.color.rgba().map(|value| V::Number(f64::from(value)));
            let color = p
                .color
                .legacy_name()
                .map_or(V::List(&rgba), V::PropertyText);
            visit(V::Object(&[
                ("blueprint.text", V::PropertyText(&p.text)),
                ("blueprint.print_to_screen", V::Bool(p.print_to_screen)),
                ("blueprint.print_to_log", V::Bool(p.print_to_log)),
                ("blueprint.key", V::PropertyText(&p.key)),
                ("blueprint.text_color", color),
                ("blueprint.duration", V::Number(p.duration)),
            ]))
        }
        NodePropertyRef::None => visit(V::Null),
        NodePropertyRef::LibraryCall(_)
        | NodePropertyRef::FlowOutputs(_)
        | NodePropertyRef::Collection(_)
        | NodePropertyRef::Local(_)
        | NodePropertyRef::Variable(_)
        | NodePropertyRef::Event(_)
        | NodePropertyRef::Parameter(_)
        | NodePropertyRef::Binding(_)
        | NodePropertyRef::Export(_)
        | NodePropertyRef::Type(_)
        | NodePropertyRef::Comparison(_)
        | NodePropertyRef::HostCall(_)
        | NodePropertyRef::PublicInterface(_) => visit(V::OpaqueJson(property)),
    }
}
impl NodeRowSource<'_> {
    pub(super) fn title(&self) -> &str {
        self.overrides.title.unwrap_or(self.node.title)
    }
    pub(super) fn enabled(&self) -> bool {
        self.overrides.enabled.unwrap_or(self.node.enabled)
    }
    pub(super) fn reference(&self, target: RefTarget) -> RefSource {
        RefSource {
            document: self.document,
            target,
        }
    }
    pub(super) fn eligible(&self) -> bool {
        match (self.definition, self.node.property) {
            (Some(definition), NodePropertyRef::LibraryCall(call))
                if self.node.template == NodeTemplate::LibraryCall =>
            {
                if call.import.is_none() || call.function_id.is_empty() {
                    return false;
                }
                if let Some(lookup) = self.signature_lookup {
                    let Some(NodeProperty::LibraryCall(author)) = self.node.author_property else {
                        return false;
                    };
                    return lookup.lookup.library_callable(author).is_ok_and(
                        |(_, spec, reference)| {
                            crate::library_error_authoring::capture_business_eligible(
                                spec, reference,
                            )
                        },
                    );
                }
                definition
                    .library_imports
                    .iter()
                    .find(|import| Some(import.id) == call.import)
                    .and_then(|import| {
                        let spec = import
                            .library
                            .functions
                            .iter()
                            .find(|function| function.id == call.function_id)?;
                        let reference = import
                            .callables
                            .iter()
                            .find(|reference| reference.identity.function_id == call.function_id)?;
                        Some(crate::library_error_authoring::capture_business_eligible(
                            spec, reference,
                        ))
                    })
                    .unwrap_or(false)
            }
            (None, _) => true,
            _ => false,
        }
    }
    pub(super) fn action_names(&self) -> impl Iterator<Item = &'static str> {
        self.action_names_mode(false)
    }
    pub(super) fn action_names_mode(&self, schema_walk: bool) -> impl Iterator<Item = &'static str> {
        [
            Some(ROW_ACTION_ROLES[0]),
            Some(ROW_ACTION_ROLES[1]),
            Some(ROW_ACTION_ROLES[2]),
            Some(ROW_ACTION_ROLES[3]),
            Some(ROW_ACTION_ROLES[4]),
            (self.node.template == NodeTemplate::LibraryCall).then_some(ROW_ACTION_ROLES[5]),
            (self.node.template == NodeTemplate::LibraryCall && (schema_walk || self.eligible()))
                .then_some(ROW_ACTION_ROLES[6]),
        ]
        .into_iter()
        .flatten()
    }
    pub(super) fn visit_properties<V: PropertyVisitor>(&self, sink: &mut V) -> Result<(), V::Error> {
        self.visit_properties_mode(sink, false)
    }
    pub(super) fn visit_properties_mode<V: PropertyVisitor>(
        &self,
        sink: &mut V,
        schema_walk: bool,
    ) -> Result<(), V::Error> {
        use ValueSource as S;
        let node = self.node;
        let make_ref = |target| {
            let reference = self.reference(target);
            if schema_walk {
                reference.schema()
            } else {
                reference
            }
        };
        let GraphTarget::Definition { definition, graph } = self.graph;
        for (key, value, mutable) in [
            ("blueprint.title", S::TitleText(self.title()), true),
            (
                "blueprint.position_x",
                S::Number(f64::from(self.geometry[0])),
                true,
            ),
            (
                "blueprint.position_y",
                S::Number(f64::from(self.geometry[1])),
                true,
            ),
            (
                "blueprint.width",
                S::Number(f64::from(self.geometry[2])),
                true,
            ),
            (
                "blueprint.height",
                S::Number(f64::from(self.geometry[3])),
                true,
            ),
            ("blueprint.enabled", S::Bool(self.enabled()), true),
            (
                "blueprint.intent",
                S::Text(intent(self.registry.intent)),
                false,
            ),
            (
                "blueprint.category",
                S::Text(self.registry.category.label()),
                false,
            ),
        ] {
            sink.property(key, value, mutable)?;
        }
        if node.template == NodeTemplate::FormatText {
            sink.property(
                "blueprint.arguments",
                S::Integer(node.format_text_arguments as i64),
                true,
            )?;
        }
        if matches!(node.property, NodePropertyRef::PrintString(_)) {
            with_node_value(node.property, |value| {
                let S::Object(fields) = value else {
                    unreachable!("PrintString fields")
                };
                for (key, value) in fields {
                    sink.property(key, *value, true)?;
                }
                Ok(())
            })?;
        }
        if node.template == NodeTemplate::MathExpression
            && let NodePropertyRef::Text(source) = node.property
        {
            sink.property("blueprint.math_expression", S::PropertyText(source), true)?;
        }
        if node.template == NodeTemplate::Timeline
            && let NodePropertyRef::Text(source) = node.property
        {
            sink.property("blueprint.timeline", S::PropertyText(source), true)?;
        }
        sink.property(
            "blueprint.value",
            S::NodeValue(node.property),
            !matches!(
                node.property,
                NodePropertyRef::None | NodePropertyRef::FlowOutputs(_)
            ) && !matches!(
                node.template,
                NodeTemplate::MathExpression | NodeTemplate::Timeline
            )
                && !node.template.requires_definition_context(),
        )?;
        sink.property(
            "blueprint.requires_definition_context",
            S::Bool(node.template.requires_definition_context()),
            false,
        )?;
        let kind = match node.property {
            NodePropertyRef::Local(_) => Some("blueprint.local"),
            NodePropertyRef::Variable(_) => Some("blueprint.variable"),
            NodePropertyRef::Binding(_) => Some("blueprint.binding"),
            NodePropertyRef::Event(_) => Some("blueprint.event"),
            NodePropertyRef::Export(_) => Some("blueprint.interface"),
            NodePropertyRef::Parameter(_) => Some("blueprint.interface_port"),
            NodePropertyRef::PublicInterface(_) => Some("blueprint.import"),
            _ => None,
        };
        if let Some(kind) = kind {
            let base = [
                (
                    "blueprint.declaration_scope",
                    S::Reference(make_ref(RefTarget::Definition(definition))),
                ),
                ("blueprint.allowed_kinds", S::List(&[S::Text(kind)])),
                ("blueprint.allow_clear", S::Bool(true)),
            ];
            let entry = matches!(
                node.template,
                NodeTemplate::EventParameter | NodeTemplate::Return
            );
            let callable = matches!(
                node.template,
                NodeTemplate::CallFunction | NodeTemplate::CallTask
            );
            if entry {
                sink.property(
                    "blueprint.symbol_schema",
                    S::Object(&[
                        base[0],
                        base[1],
                        base[2],
                        (
                            "blueprint.entry_graph",
                            S::Reference(make_ref(RefTarget::Graph(self.graph))),
                        ),
                    ]),
                    false,
                )?;
            } else if callable {
                let kinds: &[ValueSource<'_>] = if node.template == NodeTemplate::CallTask {
                    &[S::Text("task")]
                } else {
                    &[S::Text("function"), S::Text("command")]
                };
                sink.property(
                    "blueprint.symbol_schema",
                    S::Object(&[
                        base[0],
                        base[1],
                        base[2],
                        ("blueprint.interface_kinds", S::List(kinds)),
                    ]),
                    false,
                )?;
            } else {
                sink.property("blueprint.symbol_schema", S::Object(&base), false)?;
            }
        }
        let optional_member = |id: Option<SymbolId>, group: &'static str| {
            if schema_walk {
                Some(RefSource {
                    document: self.document,
                    target: RefTarget::Schema(member_schema(group)),
                })
            } else {
                id.map(|id| make_ref(RefTarget::Member(definition, group, id)))
            }
        };
        let symbol = match node.property {
            NodePropertyRef::PublicInterface(p) => {
                optional_member(p.import.map(SymbolId::Import), "imports")
            }
            NodePropertyRef::Local(id) => {
                if schema_walk {
                    Some(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(ReferenceSchema {
                            kind: "blueprint.local",
                            parts: LOCAL_PARTS,
                        }),
                    })
                } else {
                    id.map(|id| make_ref(RefTarget::Local(definition, graph, id)))
                }
            }
            NodePropertyRef::Variable(id) => {
                optional_member(id.map(SymbolId::Variable), "variables")
            }
            NodePropertyRef::Event(id) => optional_member(id.map(SymbolId::Event), "events"),
            NodePropertyRef::Binding(id) => optional_member(id.map(SymbolId::Binding), "bindings"),
            NodePropertyRef::Export(id) => optional_member(id.map(SymbolId::Export), "interfaces"),
            _ => None,
        };
        if let Some(symbol) = symbol {
            sink.property("blueprint.symbol", S::Reference(symbol), true)?;
        }
        if let NodePropertyRef::PublicInterface(p) = node.property {
            let receiver = || {
                if schema_walk {
                    S::Reference(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(member_schema("events")),
                    })
                } else {
                    p.event
                        .map(|id| {
                            S::Reference(make_ref(RefTarget::Member(
                                definition,
                                "events",
                                SymbolId::Event(id),
                            )))
                        })
                        .unwrap_or(S::Null)
                }
            };
            let signature_from = || {
                if schema_walk {
                    S::Reference(RefSource {
                        document: self.document,
                        target: RefTarget::Schema(member_schema("imports")),
                    })
                } else {
                    p.import
                        .map(|id| {
                            S::Reference(make_ref(RefTarget::Member(
                                definition,
                                "imports",
                                SymbolId::Import(id),
                            )))
                        })
                        .unwrap_or(S::Null)
                }
            };

            let kinds: &[ValueSource<'_>] = match node.template {
                NodeTemplate::PublicCall => &[S::Text("command"), S::Text("function")],
                NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
                    &[S::Text("property")]
                }
                NodeTemplate::SubscribePublicSignal => &[S::Text("event")],
                _ => &[],
            };
            sink.property("blueprint.public_interface_kinds", S::List(kinds), false)?;
            if node.template == NodeTemplate::SubscribePublicSignal {
                sink.property("blueprint.receiver_event", receiver(), true)?;
                sink.property(
                    "blueprint.receiver_event_schema",
                    S::Object(&[
                        (
                            "blueprint.declaration_scope",
                            S::Reference(make_ref(RefTarget::Definition(definition))),
                        ),
                        ("blueprint.required_kind", S::Text("blueprint.event")),
                        ("blueprint.signature_from", signature_from()),
                        ("blueprint.allow_clear", S::Bool(true)),
                        (
                            "blueprint.signature_rule",
                            S::Text("exact input names/types/arity; receiver PortIds remain local"),
                        ),
                    ]),
                    false,
                )?;
            }
        }
        if matches!(node.property, NodePropertyRef::HostCall(_)) {
            sink.property(
                "blueprint.host_signature_schema",
                S::Object(&[
                    (
                        "blueprint.catalog_owner",
                        S::Reference(make_ref(RefTarget::Owner)),
                    ),
                    (
                        "blueprint.catalog_property",
                        S::Text("behavior.host_operations"),
                    ),
                    (
                        "blueprint.host_kind",
                        S::Text(match node.template {
                            NodeTemplate::HostQuery => "query",
                            NodeTemplate::HostCommand => "command",
                            _ => "task",
                        }),
                    ),
                ]),
                false,
            )?;
        }
        if let NodePropertyRef::Type(ty) = node.property {
            let types = [
                PinType::Boolean,
                PinType::Integer,
                PinType::Number,
                PinType::String,
                PinType::Text,
                PinType::Name,
                PinType::Color,
                PinType::Vector,
                PinType::Object,
                PinType::Any,
            ]
            .map(|ty| S::Text(crate::behavior::data_type_name(ty)));
            sink.property("blueprint.conversion_choices", S::List(&types), false)?;
            sink.property(
                "blueprint.conversion_type",
                S::PropertyText(crate::behavior::data_type_name(ty)),
                true,
            )?;
        }
        if let NodePropertyRef::Comparison(mode) = node.property {
            sink.property(
                "blueprint.comparison_choices",
                S::List(&[
                    S::Text("equal"),
                    S::Text("not_equal"),
                    S::Text("less"),
                    S::Text("less_equal"),
                    S::Text("greater"),
                    S::Text("greater_equal"),
                ]),
                false,
            )?;
            sink.property(
                "blueprint.comparison",
                S::PropertyText(comparison(mode)),
                true,
            )?;
        }
        if let NodePropertyRef::HostCall(call) = node.property
            && (call.operation.is_some() || schema_walk)
        {
            sink.property(
                "blueprint.host_signature",
                S::Object(&[
                    (
                        "blueprint.host_operation",
                        S::PropertyText(call.operation.map(|op| op.identifier()).unwrap_or("")),
                    ),
                    ("blueprint.host_version", S::Integer(call.version as i64)),
                ]),
                true,
            )?;
        }
        if let NodePropertyRef::LibraryCall(call) = node.property {
            sink.eligibility_slot()?;
            sink.property(
                "blueprint.library_error_mode",
                S::PropertyText(crate::library_error_authoring::error_mode_name(
                    call.error_mode,
                )),
                !schema_walk && self.eligible(),
            )?;
        }
        Ok(())
    }
}
