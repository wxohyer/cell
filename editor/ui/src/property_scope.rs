//! Cached local closure of the existing UI property reducer. No Blueprint or
//! unedited descendant is materialized to price an ordinary property request.
use super::*;
type Scopes = PersistentAuthorMap<crate::UiNodeId, PropertyScope>;

pub(super) fn opening_upper(
    nodes: u64,
    body: u64,
) -> Result<cell_project::ProjectDomainTypedActionUpperBound, ProjectCommandError> {
    let count: usize = nodes.try_into().map_err(|_| overflow())?;
    let construction = Scopes::default()
        .insert_values_upper(count)
        .map_err(|_| overflow())?;
    let unit = Scopes::default()
        .insert_value_upper()
        .map_err(|_| overflow())?
        .retained_shallow_bytes;
    let retained = nodes
        .checked_mul(unit)
        .and_then(|n| n.checked_add(256))
        .ok_or_else(overflow)?;
    // Each current scope counts only native author fields and one persistent
    // map record. Static query contracts are generated on explicit reads.
    let work = body
        .checked_mul(4)
        .and_then(|n| n.checked_add(construction.staged_shallow_bytes))
        .and_then(|n| n.checked_add(nodes * size_of::<PropertyScope>() as u64 + 256))
        .ok_or_else(overflow)?;
    Ok(cell_project::ProjectDomainTypedActionUpperBound {
        work_units: work,
        staged_bytes: construction
            .staged_shallow_bytes
            .checked_add(256)
            .ok_or_else(overflow)?,
        resident_bytes: retained,
    })
}

#[derive(Clone, Copy)]
pub(super) struct PropertyScope {
    pub(super) node_bytes: u64,

    pub(super) local: bool,
}
impl PropertyScope {
    pub(super) fn new(
        node: &crate::layout_document::UiLayoutNode,
    ) -> Result<Self, ProjectCommandError> {
        Ok(Self {
            node_bytes: crate::author_codec::node_fields_bytes(node).map_err(adapter_error)? as u64,
            local: node_supported(node),
        })
    }
}
pub(super) fn build(document: &LayoutDocument) -> Result<Scopes, ProjectCommandError> {
    let mut scopes = Scopes::default();
    for node in document.nodes.values() {
        scopes = scopes.inserted(node.id, PropertyScope::measure(node)?).0;
    }
    Ok(scopes)
}

impl PropertyScope {
    pub(super) fn measure(
        node: &crate::layout_document::UiLayoutNode,
    ) -> Result<Self, ProjectCommandError> {
        Self::new(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectDomainAdapter, ProjectDomainPreparationBudget};
    fn document(count: usize) -> (db::AssetId, crate::UiNodeId, Vec<u8>) {
        let mut ids = SequenceIdGenerator::new(91_000);
        let asset = ids.generate();
        let mut root = crate::layout_document::UiLayoutNode::new_with_id("VBox", ids.generate());
        root.name = "container".into();
        root.attributes.insert("class".into(), "card".into());
        let mut child =
            crate::layout_document::UiLayoutNode::new_with_id("TextInput", ids.generate());
        child.name = "entry".into();
        child.attributes.insert("class".into(), "card".into());
        let target = child.id;
        root.children.push(crate::layout_document::ChildLink {
            public_slot: None,
            child: target,
            slot: crate::layout_document::StoredSlot::Linear {
                item: Default::default(),
                grow: 0.,
                cross_align: Default::default(),
            },
        });
        let mut doc = LayoutDocument::new("Local closure", root);
        doc.nodes.insert(child.id, child);
        doc.stylesheet = ".card { color: #123456; padding: 4; }".into();
        let mut definition = blueprint_definition::BlueprintDefinition::new(ids.generate());
        let graph = ids.generate();
        let mut data = blueprint_editor::GraphData::default();
        for index in 0..count {
            data.push_node(
                blueprint_editor::NodeData::new(
                    ids.generate(),
                    blueprint_editor::NodeTemplate::Float,
                ),
                [index as f32, 0.],
            );
        }
        definition.graphs.push(blueprint_editor::GraphDefinition {
            id: graph,
            name: "General".into(),
            locals: vec![],
            data,
        });
        definition.main_event_graph = Some(graph);
        doc.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
            ids.generate(),
            blueprint_definition::EmbeddedBehavior {
                definition,
                slot: Default::default(),
            },
        ));
        (
            asset,
            target,
            crate::UiProjectAdapter::new().encode_layout(&doc).unwrap(),
        )
    }
    fn edit_request(
        asset: db::AssetId,
        target: crate::UiNodeId,
        property: &str,
    ) -> SemanticActionRequest {
        let mut ids = SequenceIdGenerator::new(92_000);
        SemanticActionRequest {
            request_id: ids.generate(),
            target: crate::widget_ref(asset, target),
            operation: "ui.properties_set".parse().unwrap(),
            arguments: std::collections::BTreeMap::from([(
                "ui.edits".parse().unwrap(),
                SemanticValue::List(vec![SemanticValue::Object(
                    std::collections::BTreeMap::from([
                        (
                            "ui.node".parse().unwrap(),
                            SemanticValue::Reference(Box::new(crate::widget_ref(asset, target))),
                        ),
                        (
                            "ui.property_name".parse().unwrap(),
                            SemanticValue::Text(property.into()),
                        ),
                        (
                            "ui.property_value".parse().unwrap(),
                            SemanticValue::Text("changed".into()),
                        ),
                    ]),
                )]),
            )]),
            expected_revision: Some(0),
            dry_run: false,
        }
    }
    #[test]
    fn local_property_quote_is_independent_of_unchanged_inline_graph() {
        let adapter = crate::project_adapter::prepared_test_adapter();
        let (asset, target, small_bytes) = document(1);
        let (_, _, large_bytes) = document(128);
        assert!(large_bytes.len() > small_bytes.len() * 10);
        let small = adapter
            .open_working_state(asset, &small_bytes)
            .unwrap()
            .unwrap();
        let large = adapter
            .open_working_state(asset, &large_bytes)
            .unwrap()
            .unwrap();
        let request = edit_request(asset, target, "text");
        let input = serde_json::to_vec(&request).unwrap().len() as u64;
        let a = adapter
            .typed_action_upper_bound(asset, small.as_ref(), 0, &request, input)
            .unwrap()
            .unwrap();
        let b = adapter
            .typed_action_upper_bound(asset, large.as_ref(), 0, &request, input)
            .unwrap()
            .unwrap();
        println!(
            "UI_LOCAL_PROPERTY_COST small={} large={} upper={b:?}",
            small_bytes.len(),
            large_bytes.len()
        );
        assert_eq!(a, b);
        assert!(large.requires_prepare_input_budget_for(&request));
        assert!(large.supports_native_typed_source_validation_for(&request));
        assert!(large.supports_native_typed_cause_settlement_for(&request));
        let p = large.prepare_action(asset, 0, &request).unwrap().unwrap();
        assert_eq!(
            p.delta["schema_id"],
            crate::property_effect::UI_PROPERTY_RECORDS_SCHEMA
        );
        assert!(large.requires_transition_budget_for(&p.delta));
        let after = large.transition(&p.delta, false).unwrap();
        assert_eq!(
            after.transition(&p.delta, true).unwrap().encode(),
            large_bytes
        );
        let updated = after
            .as_any()
            .unwrap()
            .downcast_ref::<UiOwningWorking>()
            .unwrap();
        assert_eq!(updated.full_metadata().property_scopes.len(), 2);
        let unsafe_request = edit_request(asset, target, "attribute.bind-text");
        assert!(
            adapter
                .typed_action_upper_bound(asset, large.as_ref(), 0, &unsafe_request, input)
                .unwrap()
                .is_none()
        );
        assert!(large.prepare_action(asset, 0, &unsafe_request).is_err());
        let root = adapter.decode_layout(&large_bytes).unwrap().root;
        let root_name = edit_request(asset, root, "name");
        assert!(
            adapter
                .typed_action_upper_bound(asset, large.as_ref(), 0, &root_name, input)
                .unwrap()
                .is_some()
        );
        assert!(
            large
                .prepare_action(asset, 0, &root_name)
                .unwrap()
                .is_some()
        );
        let projected = crate::UiProjectAdapter::cached_widget_snapshot(
            asset,
            &adapter.decode_layout(&large_bytes).unwrap(),
        )
        .unwrap();
        assert!(
            projected
                .nodes
                .iter()
                .all(|row| !row.properties.contains_key("ui.attachment"))
        );
    }
    #[test]
    fn wide_open_prepays_new_numeric_scope_cache_before_the_legacy_none_lane() {
        #[derive(Default)]
        struct Sink(Vec<(u64, u64, u64)>);
        impl ProjectDomainPreparationBudget for Sink {
            fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
                self.0.push((w, s, r));
                Ok(())
            }
        }
        let (asset, _, bytes) = document(2);
        let mut sink = Sink::default();
        let adapter = crate::project_adapter::prepared_test_adapter();
        assert!(
            adapter
                .working_state_open_upper_bound(asset, &bytes, &mut sink)
                .unwrap()
                .is_some()
        );
        let expected = opening_upper(2, bytes.len() as u64).unwrap();
        assert!(sink.0.contains(&(
            expected.work_units,
            expected.staged_bytes,
            expected.resident_bytes
        )));
        struct Deny;
        impl ProjectDomainPreparationBudget for Deny {
            fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
                Err(ProjectCommandError::new(
                    ProjectErrorCode::BudgetExceeded,
                    "no original pool",
                ))
            }
        }
        assert!(
            crate::UiProjectAdapter::new()
                .working_state_open_upper_bound(asset, &bytes, &mut Deny)
                .is_err()
        );
    }
}
