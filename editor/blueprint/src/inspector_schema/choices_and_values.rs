//! 蓝图检查器引用候选项枚举、作用域符号过滤与强类型字段值读写。

use super::*;

pub fn choices(node: &BlueprintNode, field: Field, ctx: &InspectorContext) -> Vec<ReferenceChoice> {
    choice_values(node, field, &ctx.into())
}
/// The owning author reducer borrows the same eligible choices as Inspector.
/// This grants no source/command permission and never clones a Definition.
pub(crate) fn signature_choices(
    node: &BlueprintNode,
    field: Field,
    document: cell_id::CellId,
    graph: crate::GraphTarget,
    definition: &crate::BlueprintDefinition,
    host_specs: &[blueprint::HostOperationSpec],
) -> Vec<ReferenceChoice> {
    choice_values(
        node,
        field,
        &ChoiceContext {
            document,
            graph,
            definition,
            host_specs,
            library_bindings: None,
            current: None,
            current_graph: None,
        },
    )
}
pub(crate) fn current_signature_choices(
    node: &BlueprintNode,
    field: Field,
    definition: &crate::BlueprintDefinition,
    host_specs: &[blueprint::HostOperationSpec],
    lease: &crate::BlueprintWorkingDefinition,
    graph: &crate::BlueprintWorkingGraph,
) -> Vec<ReferenceChoice> {
    choice_values(
        node,
        field,
        &ChoiceContext {
            document: lease.asset().into_raw(),
            graph: graph.target(),
            definition,
            host_specs,
            library_bindings: None,
            current: Some(lease),
            current_graph: Some(graph),
        },
    )
}

#[derive(Clone, Copy)]
pub(crate) enum SymbolChoiceFamily {
    Import,
    Parameter,
    Scoped(ScopedSymbolKind),
}

#[derive(Clone, Copy)]
pub(crate) enum ScopedSymbolKind {
    Local,
    Variable,
    Binding,
    Event,
    Export,
}

pub(crate) fn symbol_choice_family(property: &crate::NodeProperty) -> Option<SymbolChoiceFamily> {
    use crate::NodeProperty;
    Some(match property {
        NodeProperty::PublicInterface(_) => SymbolChoiceFamily::Import,
        NodeProperty::Parameter(_) => SymbolChoiceFamily::Parameter,
        NodeProperty::Local(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Local),
        NodeProperty::Variable(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Variable),
        NodeProperty::Binding(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Binding),
        NodeProperty::Event(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Event),
        NodeProperty::Export(_) => SymbolChoiceFamily::Scoped(ScopedSymbolKind::Export),
        _ => return None,
    })
}

impl ScopedSymbolKind {
    pub(super) fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Local => ("blueprint.local", "locals"),
            Self::Variable => ("blueprint.variable", "variables"),
            Self::Binding => ("blueprint.binding", "bindings"),
            Self::Event => ("blueprint.event", "events"),
            Self::Export => ("blueprint.interface", "interfaces"),
        }
    }

    pub(super) fn with_path<T>(
        self,
        target: crate::GraphTarget,
        id: &dyn std::fmt::Display,
        use_path: impl FnOnce(std::fmt::Arguments<'_>) -> T,
    ) -> T {
        let crate::GraphTarget::Definition { definition, graph } = target;
        let (_, group) = self.names();
        if matches!(self, Self::Local) {
            use_path(format_args!(
                "behavior/{definition}/graphs/{graph}/{group}/{id}"
            ))
        } else {
            use_path(format_args!("behavior/{definition}/{group}/{id}"))
        }
    }
}

pub(super) fn scoped_symbols(
    kind: ScopedSymbolKind,
    template: crate::NodeTemplate,
    ctx: &ChoiceContext<'_>,
    mut accept: impl FnMut(&str, &dyn std::fmt::Display) -> bool,
) -> bool {
    use crate::NodeTemplate as T;
    let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
    match kind {
        ScopedSymbolKind::Local => ctx
            .current_graph
            .into_iter()
            .flat_map(|g| g.locals_iter())
            .chain(
                ctx.current
                    .is_none()
                    .then(|| ctx.definition.graphs.iter().find(|g| g.id == graph))
                    .flatten()
                    .into_iter()
                    .flat_map(|g| g.locals.iter()),
            )
            .any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Variable => ctx.variables().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Binding => ctx.bindings().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Event => ctx.events().any(|row| accept(&row.name, &row.id)),
        ScopedSymbolKind::Export => ctx
            .interfaces()
            .filter(|row| match template {
                T::CallFunction => matches!(
                    row.kind,
                    crate::InterfaceKind::Function | crate::InterfaceKind::Command
                ),
                T::CallTask => row.kind == crate::InterfaceKind::Task,
                T::Return => row.graph == Some(graph),
                _ => false,
            })
            .any(|row| accept(&row.name, &row.id)),
    }
}

/// Author confirmation walks the same eligible declarations as Inspector.
/// Compare the canonical full identity directly against the supplied bytes.
pub(crate) fn current_scoped_symbol_matches(
    kind: ScopedSymbolKind,
    template: crate::NodeTemplate,
    definition: &crate::BlueprintDefinition,
    lease: &crate::BlueprintWorkingDefinition,
    graph: &crate::BlueprintWorkingGraph,
    value: &cell_semantics::SemanticValue,
) -> bool {
    use cell_semantics::{SemanticIdentity, SemanticValue};
    use std::fmt;

    struct ExactPath<'a>(&'a str);
    impl fmt::Write for ExactPath<'_> {
        fn write_str(&mut self, expected: &str) -> fmt::Result {
            self.0 = self.0.strip_prefix(expected).ok_or(fmt::Error)?;
            Ok(())
        }
    }

    let ctx = ChoiceContext {
        document: lease.asset().into_raw(),
        graph: graph.target(),
        definition,
        host_specs: &[],
        library_bindings: None,
        current: Some(lease),
        current_graph: Some(graph),
    };
    if !choice_context_valid(&ctx) {
        return false;
    }
    let reference = match value {
        SemanticValue::Null => return true,
        SemanticValue::Reference(reference) => reference,
        _ => return false,
    };
    let SemanticIdentity::DocumentPath { document, path } = &reference.identity else {
        return false;
    };
    if *document != ctx.document || reference.kind.as_str() != kind.names().0 {
        return false;
    }
    scoped_symbols(kind, template, &ctx, |_, id| {
        let mut compare = ExactPath(path.as_str());
        kind.with_path(ctx.graph, id, |args| fmt::write(&mut compare, args))
            .is_ok()
            && compare.0.is_empty()
    })
}

pub(super) fn choice_values(
    node: &BlueprintNode,
    field: Field,
    ctx: &ChoiceContext<'_>,
) -> Vec<ReferenceChoice> {
    use crate::{NodeProperty as P, NodeTemplate as T};
    use cell_semantics::SemanticValue as V;
    if !choice_context_valid(ctx) {
        return Vec::new();
    }
    let d = &ctx.definition;
    let member = |group: &str, id: &dyn std::fmt::Display| {
        V::Reference(Box::new(crate::behavior::member_ref(
            ctx.document,
            d.id,
            group,
            id,
        )))
    };
    let mut result = Vec::new();
    if matches!(
        field,
        Field::Symbol | Field::ReceiverEvent | Field::HostOperation
    ) {
        result.push(ReferenceChoice {
            label: "未绑定".into(),
            value: V::Null,
        });
    }
    match field {
        Field::InputKey if ctx.input_event(node).is_some() => {
            result.extend(
                crate::BlueprintInput::ALL
                    .iter()
                    .map(|input| ReferenceChoice {
                        label: input.label().into(),
                        value: V::Text(input.id().into()),
                    }),
            );
        }
        Field::LibraryContext => {
            if library_choice_context(node, ctx)
                .is_ok_and(|(_, _, spec, _)| spec.host_context.is_some())
            {
                let (_, _, spec, _) =
                    library_choice_context(node, ctx).expect("validated library context");
                let context = spec.host_context.expect("context callable");
                let Some(expected) = context.bound_object_kind() else {
                    result.push(ReferenceChoice {
                        label: "未配置公开属性".into(),
                        value: V::Null,
                    });
                    for (index, import) in d.imports.iter().enumerate() {
                        if !ctx
                            .library_bindings
                            .as_ref()
                            .is_some_and(|source| source.public_ui_imports.contains(&import.id))
                        {
                            continue;
                        }
                        let mut candidate = match &node.property {
                            P::LibraryCall(call) => call.clone(),
                            _ => continue,
                        };
                        candidate.context_target = Some(
                            blueprint_definition::LibraryContextTarget::PublicInterface {
                                import: import.id,
                            },
                        );
                        if d.validate_library_context_target(&candidate).is_ok() {
                            result.push(ReferenceChoice {
                                label: format!("{}. {}", index + 1, import.name),
                                value: crate::function_library::public_context_value(import.id),
                            });
                        }
                    }
                    return result;
                };
                let supported = expected != blueprint_definition::ObjectKind::Animator
                    || ctx.library_bindings.as_ref().is_some_and(|source| {
                        source.host_kind == blueprint_definition::LibraryHostKind::Scene
                    });
                let eligible = ctx
                    .bindings()
                    .filter(|binding| {
                        binding.kind == crate::BindingKind::LocalTarget
                            && supported
                            && ctx.library_bindings.as_ref().map_or(
                                expected == blueprint_definition::ObjectKind::UiWidget,
                                |source| source.bindings.get(&binding.id) == Some(&expected),
                            )
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                result.extend(library_context_choices(&eligible));
            }
        }
        Field::LibraryErrorMode => {
            if library_choice_context(node, ctx).is_ok_and(|(_, _, spec, reference)| {
                crate::library_error_authoring::capture_business_eligible(spec, reference)
            }) {
                result.extend([
                    ReferenceChoice {
                        label: "传播错误（默认）".into(),
                        value: V::Text("propagate".into()),
                    },
                    ReferenceChoice {
                        label: "捕获业务错误".into(),
                        value: V::Text("capture_business".into()),
                    },
                ]);
            }
        }
        Field::ReceiverEvent => {
            if let P::PublicInterface(ref p) = node.property
                && let Some(import) = d.imports.iter().find(|i| Some(i.id) == p.import)
            {
                result.extend(
                    ctx.events()
                        .filter(|e| {
                            e.parameters.len() == import.signature.inputs.len()
                                && e.parameters
                                    .iter()
                                    .zip(&import.signature.inputs)
                                    .all(|(a, b)| a.name == b.name && a.data_type == b.data_type)
                        })
                        .map(|e| ReferenceChoice {
                            label: e.name.clone(),
                            value: member("events", &e.id),
                        }),
                );
            }
        }
        Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => {
            result.push(ReferenceChoice {
                label: "未选择".into(),
                value: V::Null,
            });
            let P::Collection(p) = &node.property else {
                return result;
            };
            if field == Field::CollectionType {
                let accepts = |body: &crate::TypeDeclarationKind| match node.template {
                    T::ArrayMake | T::ArrayGet | T::ArraySet | T::ForEach => {
                        matches!(body, crate::TypeDeclarationKind::Array { .. })
                    }
                    T::StructMake | T::StructGet | T::StructSet => {
                        matches!(body, crate::TypeDeclarationKind::Struct { .. })
                    }
                    _ => matches!(body, crate::TypeDeclarationKind::Enum { .. }),
                };
                result.extend(d.types.iter().filter(|t| accepts(&t.body)).map(|t| {
                    ReferenceChoice {
                        label: t.name.clone(),
                        value: crate::public_interface::pin_type_semantic(
                            crate::PinType::NamedType(t.id),
                        ),
                    }
                }));
                for import in &d.library_imports {
                    result.extend(
                        import
                            .library
                            .types
                            .iter()
                            .filter(|t| accepts(&t.body))
                            .map(|t| ReferenceChoice {
                                label: format!("{} / {}", import.library.name, t.name),
                                value: crate::public_interface::pin_type_semantic(
                                    crate::PinType::LibraryType {
                                        import: import.id,
                                        type_id: t.id,
                                    },
                                ),
                            }),
                    );
                }
                for import in &d.imports {
                    result.extend(
                        import
                            .signature
                            .required_types
                            .iter()
                            .filter(|t| accepts(&t.body))
                            .map(|t| ReferenceChoice {
                                label: format!("{} / {}", import.name, t.name),
                                value: crate::public_interface::pin_type_semantic(
                                    crate::PinType::ImportedType {
                                        import: import.id,
                                        type_id: t.id,
                                    },
                                ),
                            }),
                    );
                    for library in &import.signature.required_library_types {
                        result.extend(
                            library
                                .library
                                .types
                                .iter()
                                .filter(|t| accepts(&t.body))
                                .map(|t| ReferenceChoice {
                                    label: format!(
                                        "{} / {} / {}",
                                        import.name, library.library.name, t.name
                                    ),
                                    value: crate::public_interface::pin_type_semantic(
                                        crate::PinType::ImportedLibraryType {
                                            import: import.id,
                                            library: library.id,
                                            type_id: t.id,
                                        },
                                    ),
                                }),
                        );
                    }
                }
            } else if field == Field::CollectionBody {
                if let Some(ty) = p.ty
                    && let Ok(crate::TypeDeclaration {
                        body: crate::TypeDeclarationKind::Array { element, .. },
                        ..
                    }) = d.type_declaration(ty)
                {
                    let element = blueprint_definition::qualify_child(*element, ty);
                    result.extend(
                        ctx.interfaces()
                            .filter(|e| {
                                matches!(
                                    e.kind,
                                    crate::InterfaceKind::Function | crate::InterfaceKind::Task
                                ) && e.inputs.len() == 2
                                    && e.outputs.is_empty()
                                    && e.inputs[0].name == "item"
                                    && e.inputs[0].data_type == element
                                    && e.inputs[1].name == "index"
                                    && e.inputs[1].data_type == crate::PinType::Integer
                            })
                            .map(|e| ReferenceChoice {
                                label: e.name.clone(),
                                value: member("interfaces", &e.id),
                            }),
                    );
                }
            } else if let Some(ty) = p.ty
                && let Ok(declaration) = d.type_declaration(ty)
            {
                match (&declaration.body, field) {
                    (crate::TypeDeclarationKind::Struct { fields }, Field::CollectionField) => {
                        result.extend(fields.iter().map(|f| {
                            ReferenceChoice {
                                label: f.name.clone(),
                                value: V::Reference(Box::new(
                                    crate::type_authoring::resolved_member_ref(
                                        ctx.document,
                                        d,
                                        ty,
                                        "fields",
                                        f.id,
                                    )
                                    .expect("validated selected declaration"),
                                )),
                            }
                        }))
                    }
                    (crate::TypeDeclarationKind::Enum { variants }, Field::CollectionVariant) => {
                        result.extend(variants.iter().map(|v| {
                            ReferenceChoice {
                                label: v.name.clone(),
                                value: V::Reference(Box::new(
                                    crate::type_authoring::resolved_member_ref(
                                        ctx.document,
                                        d,
                                        ty,
                                        "variants",
                                        v.id,
                                    )
                                    .expect("validated selected declaration"),
                                )),
                            }
                        }))
                    }
                    _ => {}
                }
            }
        }
        Field::Symbol => match symbol_choice_family(&node.property) {
            Some(SymbolChoiceFamily::Import) => result.extend(
                d.imports
                    .iter()
                    .filter(|i| match node.template {
                        T::PublicCall => matches!(
                            i.signature.kind,
                            crate::InterfaceKind::Command
                                | crate::InterfaceKind::Function
                                | crate::InterfaceKind::Task
                        ),
                        T::GetPublicProperty => i.signature.kind == crate::InterfaceKind::Property,
                        T::SetPublicProperty => {
                            i.signature.kind == crate::InterfaceKind::Property
                                && i.signature.inputs.len() == 1
                        }
                        T::SubscribePublicSignal => i.signature.kind == crate::InterfaceKind::Event,
                        _ => false,
                    })
                    .map(|i| ReferenceChoice {
                        label: i.name.clone(),
                        value: member("imports", &i.id),
                    }),
            ),
            Some(SymbolChoiceFamily::Scoped(kind)) => {
                scoped_symbols(kind, node.template, ctx, |label, id| {
                    let path = kind.with_path(ctx.graph, id, |args| args.to_string());
                    result.push(ReferenceChoice {
                        label: label.to_owned(),
                        value: V::Reference(Box::new(cell_semantics::SemanticRef::document_path(
                            kind.names().0.parse().expect("typed Symbol kind"),
                            ctx.document,
                            cell_semantics::SemanticPath::new(path).expect("typed Symbol path"),
                        ))),
                    });
                    false
                });
            }
            Some(SymbolChoiceFamily::Parameter) => {
                let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
                for h in ctx.handlers().filter(|h| h.graph == graph) {
                    if let Some(event) = ctx.events().find(|e| e.id == h.event) {
                        for p in &event.parameters {
                            result.push(ReferenceChoice {
                                label: format!("{} / {}", event.name, p.name),
                                value: choice_port_ref(ctx, "events", event.id, p.id),
                            });
                        }
                    }
                }
                for export in ctx.interfaces().filter(|e| e.graph == Some(graph)) {
                    for p in &export.inputs {
                        result.push(ReferenceChoice {
                            label: format!("{} / {}", export.name, p.name),
                            value: choice_port_ref(ctx, "interfaces", export.id, p.id),
                        });
                    }
                }
            }
            None => {}
        },
        Field::HostOperation => result.extend(
            ctx.host_specs
                .iter()
                .filter(|s| !s.operation.is_legacy_effect_audio())
                .filter(|s| match node.template {
                    T::HostQuery => s.kind == crate::HostOperationKind::Query,
                    T::HostCommand => s.kind == crate::HostOperationKind::Command,
                    T::HostTask => s.kind == crate::HostOperationKind::Task,
                    _ => false,
                })
                .map(|s| ReferenceChoice {
                    label: format!("{} v{}", s.operation.identifier(), s.version),
                    value: V::Object(std::collections::BTreeMap::from([
                        (
                            "blueprint.host_operation".parse().unwrap(),
                            V::Text(s.operation.identifier().into()),
                        ),
                        (
                            "blueprint.host_version".parse().unwrap(),
                            V::Integer(s.version as i64),
                        ),
                    ])),
                }),
        ),
        Field::HostVersion => {}
        Field::ConversionType => result.extend(
            [
                crate::PinType::Boolean,
                crate::PinType::Integer,
                crate::PinType::Number,
                crate::PinType::String,
                crate::PinType::Text,
                crate::PinType::Name,
                crate::PinType::Color,
                crate::PinType::Vector,
                crate::PinType::Object,
                crate::PinType::Any,
            ]
            .into_iter()
            .map(|ty| ReferenceChoice {
                label: ty.label().into(),
                value: V::Text(crate::behavior::data_type_name(ty).into()),
            }),
        ),
        Field::Comparison => result.extend(
            [
                ("equal", "相等"),
                ("not_equal", "不等"),
                ("less", "小于"),
                ("less_equal", "小于等于"),
                ("greater", "大于"),
                ("greater_equal", "大于等于"),
            ]
            .into_iter()
            .map(|(v, label)| ReferenceChoice {
                label: label.into(),
                value: V::Text(v.into()),
            }),
        ),
        _ => {}
    }
    result
}
pub fn field_value(
    node: &BlueprintNode,
    field: Field,
    ctx: &InspectorContext,
) -> Option<cell_semantics::SemanticValue> {
    use crate::NodeProperty as P;
    use cell_semantics::SemanticValue as V;
    if !context_valid(ctx) {
        return None;
    }
    match field {
        Field::InputKey => ChoiceContext::from(ctx)
            .input_event(node)
            .map(|binding| V::Text(binding.input.id().into())),
        Field::LibraryContext => library_context(node, ctx).ok().map(|(call, _, _, _)| {
            call.context_target
                .map(|target| match target {
                    blueprint_definition::LibraryContextTarget::Binding { binding } => {
                        crate::function_library::context_value(binding)
                    }
                    blueprint_definition::LibraryContextTarget::PublicInterface { import } => {
                        crate::function_library::public_context_value(import)
                    }
                })
                .unwrap_or(V::Null)
        }),
        Field::LibraryErrorMode => library_context(node, ctx).ok().map(|(call, _, _, _)| {
            V::Text(crate::library_error_authoring::error_mode_name(call.error_mode).into())
        }),
        Field::Symbol => {
            if let P::Local(local) = node.property {
                return Some(
                    local
                        .map(|id| {
                            let crate::GraphTarget::Definition { definition, graph } = ctx.graph;
                            V::Reference(Box::new(crate::local_authoring::local_ref(
                                ctx.document,
                                definition,
                                graph,
                                id,
                            )))
                        })
                        .unwrap_or(V::Null),
                );
            }
            let group_id:Option<(&str,String)>=match &node.property{P::PublicInterface(p) if p.import.is_some()=>Some(("imports",p.import.unwrap().to_string())),P::Variable(Some(id))=>Some(("variables",id.to_string())),P::Event(Some(id))=>Some(("events",id.to_string())),P::Binding(Some(id))=>Some(("bindings",id.to_string())),P::Export(Some(id))=>Some(("interfaces",id.to_string())),P::Parameter(Some(id))=>return choices(node,field,ctx).into_iter().find(|c|match &c.value{V::Reference(r)=>matches!(&r.identity,cell_semantics::SemanticIdentity::DocumentPath{path,..} if path.as_str().ends_with(&format!("/ports/{id}"))),_=>false}).map(|c|c.value),_=>None};
            Some(
                group_id
                    .map(|(group, id)| {
                        V::Reference(Box::new(crate::behavior::member_ref(
                            ctx.document,
                            ctx.definition.id,
                            group,
                            id,
                        )))
                    })
                    .unwrap_or(V::Null),
            )
        }
        Field::CollectionType
        | Field::CollectionField
        | Field::CollectionVariant
        | Field::CollectionBody => {
            let P::Collection(p) = &node.property else {
                return None;
            };
            if field == Field::CollectionType {
                return Some(
                    p.ty.map(crate::public_interface::pin_type_semantic)
                        .unwrap_or(V::Null),
                );
            }
            let id = match field {
                Field::CollectionField => p.field.map(|id| id.to_string()),
                Field::CollectionVariant => p.variant.map(|id| id.to_string()),
                _ => p.body.map(|id| id.to_string()),
            };
            Some(id.and_then(|id|choices(node,field,ctx).into_iter().find(|c|matches!(&c.value,V::Reference(r) if matches!(&r.identity,cell_semantics::SemanticIdentity::DocumentPath{path,..} if path.as_str().ends_with(&format!("/{id}"))))).map(|c|c.value)).unwrap_or(V::Null))
        }
        Field::CollectionCount => {
            if let P::Collection(p) = &node.property {
                Some(V::Integer(p.count as i64))
            } else {
                None
            }
        }
        Field::ReceiverEvent => {
            if let P::PublicInterface(p) = &node.property {
                Some(
                    p.event
                        .map(|id| {
                            V::Reference(Box::new(crate::behavior::member_ref(
                                ctx.document,
                                ctx.definition.id,
                                "events",
                                id,
                            )))
                        })
                        .unwrap_or(V::Null),
                )
            } else {
                None
            }
        }
        Field::HostOperation => {
            if let P::HostCall(call) = &node.property {
                Some(
                    call.operation
                        .map(|op| {
                            V::Object(std::collections::BTreeMap::from([
                                (
                                    "blueprint.host_operation".parse().unwrap(),
                                    V::Text(op.identifier().into()),
                                ),
                                (
                                    "blueprint.host_version".parse().unwrap(),
                                    V::Integer(call.version as i64),
                                ),
                            ]))
                        })
                        .unwrap_or(V::Null),
                )
            } else {
                None
            }
        }
        Field::HostVersion => {
            if let P::HostCall(call) = &node.property {
                Some(V::Integer(call.version as i64))
            } else {
                None
            }
        }
        Field::ConversionType => {
            if let P::Type(ty) = node.property {
                Some(V::Text(crate::behavior::data_type_name(ty).into()))
            } else {
                None
            }
        }
        Field::Comparison => {
            if let P::Comparison(mode) = node.property {
                Some(V::Text(serde_json::to_value(mode).ok()?.as_str()?.into()))
            } else {
                None
            }
        }
        _ => None,
    }
}
pub fn parse_typed_field(
    node: &BlueprintNode,
    field: Field,
    value: &cell_semantics::SemanticValue,
    ctx: &InspectorContext,
) -> Result<BlueprintEditKind, String> {
    if !choices(node, field, ctx).iter().any(|c| &c.value == value) {
        return Err("选项已失效或属于另一份定义".into());
    }
    if let (Field::InputKey, cell_semantics::SemanticValue::Text(input)) = (field, value) {
        return Ok(BlueprintEditKind::SetKeyEventInput {
            node: node.id,
            input: crate::BlueprintInput::from_id(input).ok_or("未知键鼠输入")?,
        });
    }
    if field == Field::LibraryContext {
        let (call, _, _, _) = library_context(node, ctx)?;
        let mut candidate =
            crate::NodeProperty::LibraryCall(blueprint_definition::LibraryCallProperty {
                import: call.import,
                function_id: call.function_id.clone(),
                error_mode: call.error_mode,
                context_target: call.context_target,
                input_overrides: Default::default(),
                parameter_overrides: Default::default(),
            });
        crate::function_library::apply_context(&ctx.definition, &mut candidate, value)
            .map_err(|error| error.to_string())?;
        return Ok(BlueprintEditKind::SetProperty {
            node: node.id,
            name: "blueprint.library_context".into(),
            value: value.clone(),
        });
    }
    if field == Field::LibraryErrorMode {
        // The preview uses the same actual topology and reducer as the Command.
        // Its candidate is discarded; the original Arc and lease remain unchanged.
        library_context(node, ctx)?;
        let mode = crate::library_error_authoring::parse_error_mode(value)
            .map_err(|error| error.to_string())?;
        let crate::GraphTarget::Definition { graph, .. } = ctx.graph;
        let data = ctx.definition.graph(graph).ok_or("当前图已退休")?;
        let author = data
            .nodes
            .iter()
            .find(|author| author.id == node.id)
            .ok_or("当前节点已退休")?;
        crate::library_error_authoring::mode_candidate(
            &ctx.definition,
            graph,
            author,
            data.presentation.nodes.get(&node.id),
            mode,
            None,
        )
        .map_err(|error| error.to_string())?;
        return Ok(BlueprintEditKind::SetLibraryErrorMode {
            node: node.id,
            mode,
        });
    }
    let name = match field {
        Field::Symbol => "blueprint.symbol",
        Field::ReceiverEvent => "blueprint.receiver_event",
        Field::HostOperation => "blueprint.host_signature",
        Field::ConversionType => "blueprint.conversion_type",
        Field::Comparison => "blueprint.comparison",
        Field::CollectionType => "blueprint.collection_type",
        Field::CollectionField => "blueprint.collection_field",
        Field::CollectionVariant => "blueprint.collection_variant",
        Field::CollectionBody => "blueprint.collection_body",
        _ => return Err("字段不支持类型化选择".into()),
    };
    Ok(BlueprintEditKind::SetProperty {
        node: node.id,
        name: name.into(),
        value: value.clone(),
    })
}
