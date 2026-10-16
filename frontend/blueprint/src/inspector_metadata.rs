//! Authorized author declarations and actual Host signatures, projected by the
//! composition root. This is immutable Inspector input, never an author store.
use crate::blueprint_actions::BlueprintEditContext;
use blueprint::HostOperationSpec;
use blueprint_editor::{BlueprintDefinition, DefinitionLimits, GraphTarget};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct BlueprintInspectorMetadata {
    pub context: BlueprintEditContext,
    pub definition: Arc<BlueprintDefinition>,
    pub host_specs: Vec<HostOperationSpec>,
    pub library_bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
}

impl BlueprintInspectorMetadata {
    pub(crate) fn declaration_context(
        &self,
    ) -> blueprint_editor::inspector_schema::InspectorContext {
        blueprint_editor::inspector_schema::InspectorContext {
            document: self.context.asset.into_raw(),
            graph: self.context.graph,
            definition: self.definition.clone(),
            host_specs: self.host_specs.clone(),
            library_bindings: self.library_bindings.clone(),
        }
    }

    pub fn with_library_bindings(
        mut self,
        bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
    ) -> Result<Self, String> {
        if let Some(bindings) = &bindings {
            bindings.validate(&self.definition)?;
        }
        self.library_bindings = bindings;
        Ok(self)
    }

    /// The Host must obtain this definition through the authorized owner read
    /// at the supplied revision.
    pub fn new(
        context: BlueprintEditContext,
        definition: Arc<BlueprintDefinition>,
        host_specs: Vec<HostOperationSpec>,
    ) -> Result<Self, String> {
        let GraphTarget::Definition {
            definition: owner,
            graph,
        } = context.graph;
        if definition.id != owner || !definition.graphs.iter().any(|value| value.id == graph) {
            return Err("声明上下文不属于当前蓝图定义和图".into());
        }
        definition
            .validate(DefinitionLimits::default())
            .map_err(|error| error.to_string())?;
        if host_specs.len() > 256 {
            return Err("宿主操作目录超出属性面板预算".into());
        }
        for (index, spec) in host_specs.iter().enumerate() {
            spec.validate()?;
            if host_specs[..index]
                .iter()
                .any(|other| other.operation == spec.operation && other.version == spec.version)
            {
                return Err("宿主操作目录包含重复版本".into());
            }
        }
        Ok(Self {
            context,
            definition,
            host_specs,
            library_bindings: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blueprint_surface::BlueprintViews;
    use blueprint_editor::{GraphData, GraphDefinition};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> (
        BlueprintEditContext,
        Arc<BlueprintDefinition>,
        blueprint_editor::GraphId,
    ) {
        let mut ids = SequenceIdGenerator::new(830_000);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let first = ids.generate();
        let second = ids.generate();
        definition.graphs = vec![
            GraphDefinition {
                locals: Vec::new(),
                id: first,
                name: "first".into(),
                data: GraphData::default(),
            },
            GraphDefinition {
                locals: Vec::new(),
                id: second,
                name: "second".into(),
                data: GraphData::default(),
            },
        ];
        let context = BlueprintEditContext {
            project: ids.generate(),
            asset: ids.generate(),
            graph: GraphTarget::Definition {
                definition: definition.id,
                graph: first,
            },
            project_revision: cell_project::ProjectRevision::new(4),
            document_revision: 9,
        };
        (context, Arc::new(definition), second)
    }

    #[test]
    fn foreign_declarations_cannot_supply_reference_choices() {
        let (context, definition, _) = fixture();
        assert!(BlueprintInspectorMetadata::new(context, definition.clone(), vec![]).is_ok());
        let mut foreign = context;
        let GraphTarget::Definition { graph, .. } = context.graph;
        foreign.graph = GraphTarget::Definition {
            definition: SequenceIdGenerator::new(840_000).generate(),
            graph,
        };
        assert!(BlueprintInspectorMetadata::new(foreign, definition, vec![]).is_err());
    }

    #[test]
    fn metadata_leases_include_owner_graph_and_author_revision() {
        let (context, definition, second) = fixture();
        let views = BlueprintViews::new();
        views.set_edit_context(Some(context), false, false);
        let metadata =
            BlueprintInspectorMetadata::new(context, definition.clone(), vec![]).unwrap();
        assert!(views.set_author_metadata(Some(metadata.clone())).unwrap());
        let mut next = context;
        next.graph = GraphTarget::Definition {
            definition: definition.id,
            graph: second,
        };
        views.set_edit_context(Some(next), false, false);
        assert!(!views.set_author_metadata(Some(metadata.clone())).unwrap());
        let current = BlueprintInspectorMetadata::new(next, definition.clone(), vec![]).unwrap();
        assert!(views.set_author_metadata(Some(current.clone())).unwrap());
        next.document_revision += 1;
        views.set_edit_context(Some(next), false, false);
        assert!(!views.set_author_metadata(Some(current)).unwrap());
        let current = BlueprintInspectorMetadata::new(next, definition, vec![]).unwrap();
        let mut different_asset = next;
        different_asset.asset = SequenceIdGenerator::new(850_000).generate();
        views.set_edit_context(Some(different_asset), false, false);
        assert!(!views.set_author_metadata(Some(current)).unwrap());
    }
}

#[cfg(test)]
mod choice_tests {
    use super::*;
    use crate::blueprint_surface::BlueprintViews;
    use blueprint_editor::inspector_schema::{Field, FieldEditorKind};
    use blueprint_editor::{
        AuthorValue, BlueprintEditor, NodeData, NodeTemplate, PinType, VariableDeclaration,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use math::Vec2;

    fn fixture() -> (
        BlueprintViews,
        BlueprintEditContext,
        Arc<BlueprintDefinition>,
        blueprint_editor::NodeId,
    ) {
        let mut ids = SequenceIdGenerator::new(860_000);
        let node = ids.generate();
        let graph = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.variables = vec![VariableDeclaration {
            id: ids.generate(),
            name: "count".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        }];
        definition.graphs = vec![blueprint_editor::GraphDefinition {
            locals: Vec::new(),
            id: graph,
            name: "main".into(),
            data: {
                let mut data = blueprint_editor::GraphData::default();
                data.push_node(NodeData::new(node, NodeTemplate::GetVariable), [20., 30.]);
                data
            },
        }];
        let context = BlueprintEditContext {
            project: ids.generate(),
            asset: ids.generate(),
            graph: GraphTarget::Definition {
                definition: definition.id,
                graph,
            },
            project_revision: cell_project::ProjectRevision::new(4),
            document_revision: 7,
        };
        let views = BlueprintViews::new();
        views.set_edit_context(Some(context), false, false);
        let document =
            Arc::new(BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap());
        views.sync_author_snapshot(document, context, Some(node), String::new());
        (views, context, Arc::new(definition), node)
    }

    #[test]
    fn typed_reference_selection_queues_one_formal_intent_without_editing_author_projection() {
        let (views, context, definition, node) = fixture();
        let unavailable = views.inspector_snapshot().unwrap();
        assert_eq!(
            unavailable
                .fields
                .iter()
                .find(|field| field.field == Field::Symbol)
                .unwrap()
                .editor,
            FieldEditorKind::ReadOnly
        );
        assert!(
            views
                .submit_inspector_field(
                    context,
                    node,
                    Field::Symbol,
                    definition.variables[0].id.to_string()
                )
                .is_err()
        );
        assert!(views.take_edit_actions().is_empty());
        views
            .set_author_metadata(Some(
                BlueprintInspectorMetadata::new(context, definition.clone(), vec![]).unwrap(),
            ))
            .unwrap();
        let snapshot = views.inspector_snapshot().unwrap();
        let choices = &snapshot
            .choices
            .iter()
            .find(|(field, _)| *field == Field::Symbol)
            .unwrap()
            .1;
        assert_eq!(choices.len(), 2);
        let choice = choices
            .iter()
            .find(|choice| choice.label == "count")
            .unwrap();
        assert!(
            !views
                .submit_inspector_choice(context, node, Field::Symbol, "count".into())
                .unwrap()
        );
        assert!(
            views
                .submit_inspector_choice(context, node, Field::Symbol, choice.key.clone())
                .unwrap()
        );
        let actions = views.take_edit_actions();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].context, context);
        let blueprint_editor::BlueprintEditKind::SetProperty {
            node: target,
            name,
            value,
        } = &actions[0].kind
        else {
            panic!("typed property intent required")
        };
        assert_eq!(*target, node);
        assert_eq!(name, "blueprint.symbol");
        assert_eq!(value, &choice.value);
        let author = BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap();
        let plan = blueprint_editor::author_commands::BlueprintAuthorPlan::from_kind_for_graph(
            context.asset,
            context.graph,
            &author,
            actions[0].kind.clone(),
        )
        .unwrap()
        .unwrap();
        assert!(
            plan.target.identity.clone()
                == blueprint_editor::node_semantic_ref(
                    context.asset.into_raw(),
                    context.graph,
                    node
                )
                .identity
        );
        // The projected graph still has its original unbound property; only the Host's
        // Project Command can apply the queued value.
        assert_eq!(
            views
                .inspector_snapshot()
                .unwrap()
                .pending
                .as_ref()
                .unwrap()
                .0,
            Field::Symbol
        );
        assert_eq!(
            views
                .inspector_snapshot()
                .unwrap()
                .fields
                .iter()
                .find(|field| field.field == Field::Symbol)
                .unwrap()
                .value,
            choices
                .iter()
                .find(|choice| choice.label == "未绑定")
                .unwrap()
                .key
        );
        let again = BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap();
        assert_eq!(again.node(node).unwrap().position, Vec2::new(20., 30.));
        assert!(matches!(
            again.node(node).unwrap().property,
            blueprint_editor::NodeProperty::Variable(None)
        ));
    }

    #[test]
    fn retained_metadata_pointer_keeps_choices_but_invalid_new_allocation_is_rejected() {
        let (views, context, definition, _) = fixture();
        let metadata = BlueprintInspectorMetadata {
            context,
            definition: definition.clone(),
            host_specs: vec![],
            library_bindings: None,
        };
        assert!(views.set_author_metadata(Some(metadata.clone())).unwrap());
        let first = views
            .inspector_snapshot()
            .unwrap()
            .choices
            .into_iter()
            .flat_map(|(_, choices)| choices.into_iter().map(|choice| choice.key))
            .collect::<Vec<_>>();
        assert!(views.set_author_metadata(Some(metadata)).unwrap());
        let second = views
            .inspector_snapshot()
            .unwrap()
            .choices
            .into_iter()
            .flat_map(|(_, choices)| choices.into_iter().map(|choice| choice.key))
            .collect::<Vec<_>>();
        assert_eq!(
            first, second,
            "ordinary frames must not retire selector leases"
        );
        let mut invalid = (*definition).clone();
        let node = invalid.graphs[0].data.nodes[0].id;
        invalid.graphs[0]
            .data
            .presentation
            .nodes
            .get_mut(&node)
            .unwrap()
            .size[1] = -1.;
        assert!(
            views
                .set_author_metadata(Some(BlueprintInspectorMetadata {
                    context,
                    definition: Arc::new(invalid),
                    host_specs: vec![],
                    library_bindings: None,
                }))
                .is_err()
        );
        let after = views
            .inspector_snapshot()
            .unwrap()
            .choices
            .into_iter()
            .flat_map(|(_, choices)| choices.into_iter().map(|choice| choice.key))
            .collect::<Vec<_>>();
        assert_eq!(
            after, first,
            "invalid metadata must preserve accepted choices"
        );
    }

    #[test]
    fn stale_choice_keys_retire_with_metadata_and_reselected_values_do_not_queue_writes() {
        let (views, context, definition, node) = fixture();
        let mut definition = (*definition).clone();
        let variable = definition.variables[0].id;
        let graph = definition.graphs[0].id;
        blueprint_editor::author_signature::configure_node(
            &mut definition,
            graph,
            node,
            blueprint_editor::NodeProperty::Variable(Some(variable)),
            &[],
        )
        .unwrap();
        let definition = Arc::new(definition);
        views.sync_author_snapshot(
            Arc::new(BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap()),
            context,
            Some(node),
            String::new(),
        );
        views
            .set_author_metadata(Some(
                BlueprintInspectorMetadata::new(context, definition.clone(), vec![]).unwrap(),
            ))
            .unwrap();
        let snapshot = views.inspector_snapshot().unwrap();
        let choice = snapshot
            .choices
            .iter()
            .find(|(field, _)| *field == Field::Symbol)
            .unwrap()
            .1
            .iter()
            .find(|choice| choice.label == "count")
            .unwrap()
            .clone();
        assert_eq!(
            snapshot
                .fields
                .iter()
                .find(|field| field.field == Field::Symbol)
                .unwrap()
                .value,
            choice.key
        );
        assert!(
            views
                .submit_inspector_choice(context, node, Field::Symbol, choice.key.clone())
                .unwrap()
        );
        assert!(views.take_edit_actions().is_empty());
        views.set_author_metadata(None).unwrap();
        views
            .set_author_metadata(Some(
                BlueprintInspectorMetadata::new(context, definition, vec![]).unwrap(),
            ))
            .unwrap();
        assert!(
            !views
                .submit_inspector_choice(context, node, Field::Symbol, choice.key)
                .unwrap()
        );
        assert!(views.take_edit_actions().is_empty());
        let snapshot = views.inspector_snapshot().unwrap();
        let clear = snapshot
            .choices
            .iter()
            .find(|(field, _)| *field == Field::Symbol)
            .unwrap()
            .1
            .iter()
            .find(|choice| choice.value == cell_semantics::SemanticValue::Null)
            .unwrap();
        assert_eq!(clear.label, "未绑定");
        assert!(
            views
                .submit_inspector_choice(context, node, Field::Symbol, clear.key.clone())
                .unwrap()
        );
        assert!(
            matches!(views.take_edit_actions().as_slice(),[action] if matches!(&action.kind,blueprint_editor::BlueprintEditKind::SetProperty{value:cell_semantics::SemanticValue::Null,..}))
        );
    }
}

#[cfg(test)]
mod public_import_tests {
    use super::*;
    use crate::blueprint_surface::BlueprintViews;
    use blueprint_editor::inspector_schema::{Field, FieldEditorKind};
    use blueprint_editor::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn public_nodes_use_only_declared_import_choices_and_never_uuid_text_fields() {
        for template in [
            NodeTemplate::PublicCall,
            NodeTemplate::GetPublicProperty,
            NodeTemplate::SetPublicProperty,
            NodeTemplate::SubscribePublicSignal,
        ] {
            let mut ids = SequenceIdGenerator::new(18_000_000);
            let mut definition = BlueprintDefinition::new(ids.generate());
            let graph = ids.generate();
            let node = ids.generate();
            let binding = ids.generate();
            definition.bindings.push(BindingDeclaration {
                id: binding,
                name: "target resource".into(),
                kind: BindingKind::Resource,
            });
            let kind = match template {
                NodeTemplate::PublicCall => InterfaceKind::Command,
                NodeTemplate::SubscribePublicSignal => InterfaceKind::Event,
                _ => InterfaceKind::Property,
            };
            let imported = ids.generate();
            let input = PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: PinType::Number,
            };
            let output = PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: PinType::Number,
            };
            definition.imports.push(InterfaceImport {
                id: imported,
                name: "Declared public member".into(),
                binding,
                signature: PublicInterfaceSignature {
                    declaration_source: None,
                    required_types: Vec::new(),
                    required_import_types: Vec::new(),
                    required_library_types: Vec::new(),
                    qualified: QualifiedInterface {
                        project: ids.generate::<db::ProjectId>().into_raw(),
                        owner_asset: ids.generate::<db::AssetId>().into_raw(),
                        definition: ids.generate(),
                        export: ids.generate(),
                    },
                    kind,
                    inputs: if kind == InterfaceKind::Command {
                        vec![]
                    } else {
                        vec![input]
                    },
                    outputs: if kind == InterfaceKind::Property {
                        vec![output]
                    } else {
                        vec![]
                    },
                },
            });
            definition.graphs.push(GraphDefinition {
                locals: Vec::new(),
                id: graph,
                name: "caller".into(),
                data: {
                    let mut data = GraphData::default();
                    data.push_node(NodeData::new(node, template), [0., 0.]);
                    data
                },
            });
            let context = BlueprintEditContext {
                project: ids.generate(),
                asset: ids.generate(),
                graph: GraphTarget::Definition {
                    definition: definition.id,
                    graph,
                },
                project_revision: cell_project::ProjectRevision::new(5),
                document_revision: 2,
            };
            let views = BlueprintViews::new();
            views.set_edit_context(Some(context), false, false);
            views.sync_author_snapshot(
                Arc::new(BlueprintEditor::from_graph_data(&definition.graphs[0].data).unwrap()),
                context,
                Some(node),
                String::new(),
            );
            views
                .set_author_metadata(Some(
                    BlueprintInspectorMetadata::new(context, Arc::new(definition), vec![]).unwrap(),
                ))
                .unwrap();
            let snapshot = views.inspector_snapshot().unwrap();
            assert_eq!(
                snapshot
                    .fields
                    .iter()
                    .find(|field| field.field == Field::Symbol)
                    .unwrap()
                    .editor,
                FieldEditorKind::Reference
            );
            let choices = &snapshot
                .choices
                .iter()
                .find(|(field, _)| *field == Field::Symbol)
                .unwrap()
                .1;
            let choice = choices
                .iter()
                .find(|choice| choice.label == "Declared public member")
                .unwrap();
            assert!(
                views
                    .submit_inspector_field(context, node, Field::Symbol, imported.to_string())
                    .is_err()
            );
            assert!(views.take_edit_actions().is_empty());
            assert!(
                views
                    .submit_inspector_choice(context, node, Field::Symbol, choice.key.clone())
                    .unwrap()
            );
            assert_eq!(views.take_edit_actions().len(), 1);
        }
    }
}
