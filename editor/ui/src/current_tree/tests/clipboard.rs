//! Exercise clipboard requests on the Project-owned root, including both typed
//! transitions and the independent reader of the published record diffs.
use super::*;
use crate::author_commands::UiAuthorCommandPlan;
use crate::owning_working::authoring_effect::record_test_mirror::replay;
use crate::project_adapter::prepared_test_adapter;
use crate::resource_instance::{
    RESOURCE_INSTANCE_TAG, UiPublicSlot, UiResourceInstance, UiSlotCardinality, UiSlotLayout,
};
use cell_project::{
    ProjectDomainAdapter, ProjectDomainPrepareContext, ProjectDomainVerifiedForwardCause,
    ProjectEditCursor, ProjectErrorCode,
};
use cell_semantics::SemanticValue as V;

fn context() -> ProjectDomainPrepareContext {
    let mut ids = SequenceIdGenerator::new(0x389710);
    ProjectDomainPrepareContext::new(
        ids.generate(),
        ids.generate(),
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 7,
        },
    )
}

fn add(doc: &mut LayoutDocument, parent: UiNodeId, tag: &str, name: &str) -> UiNodeId {
    let registry = cell_ui_eui::author_registry();
    let mut node = UiLayoutNode::new(tag);
    node.name = name.into();
    doc.add_node(
        parent,
        doc.nodes[&parent].children.len(),
        node,
        doc.default_slot(parent, &registry).unwrap(),
        &registry,
        LayoutBudget::default(),
    )
    .unwrap()
}

fn fragment(doc: &LayoutDocument, selection: &[UiNodeId]) -> V {
    let registry = cell_ui_eui::author_registry();
    let budget = LayoutBudget::default();
    V::Text(
        doc.copy_fragment(selection, &registry, budget)
            .unwrap()
            .encode(&registry, budget)
            .unwrap(),
    )
}

fn request(target: UiNodeId, operation: &str, args: Vec<(&str, V)>) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(0x389720).generate(),
        target: crate::widget_ref(context().asset(), target),
        operation: operation.parse().unwrap(),
        arguments: args
            .into_iter()
            .map(|(k, v)| (k.parse().unwrap(), v))
            .collect(),
        expected_revision: Some(3),
        dry_run: false,
    }
}

fn duplicate(plan: UiAuthorCommandPlan) -> SemanticActionRequest {
    SemanticActionRequest {
        arguments: plan.arguments,
        ..request(plan.target, plan.operation, vec![])
    }
}

fn roundtrip(doc: &LayoutDocument, request: &SemanticActionRequest) -> LayoutDocument {
    let adapter = prepared_test_adapter();
    let context = context();
    let asset = context.asset();
    let before = adapter.encode_layout(doc).unwrap();
    let state = adapter.open_working_state(asset, &before).unwrap().unwrap();
    let request_bytes = serde_json::to_vec(request).unwrap().len() as u64;
    reset_author_work_stats();
    adapter
        .typed_action_upper_bound(asset, state.as_ref(), 3, request, request_bytes)
        .unwrap()
        .expect("local prepare quote");
    let edit = state
        .prepare_action_with_context(asset, 3, request, Some(&context))
        .unwrap()
        .unwrap();
    assert_eq!(edit.delta["plan"]["kind"], "tree");
    adapter
        .validate_persisted_delta(asset, state.schema(), &edit.delta)
        .unwrap();
    let delta_bytes = serde_json::to_vec(&edit.delta).unwrap().len() as u64;
    state
        .transition_upper_bound(&edit.delta, false, delta_bytes)
        .unwrap()
        .expect("forward quote");
    let next = state.transition(&edit.delta, false).unwrap();
    let cause = ProjectDomainVerifiedForwardCause {
        request,
        context,
        before_revision: 3,
        after_revision: 4,
        source: state.as_ref(),
        result: next.as_ref(),
        delta: &edit.delta,
        request_bytes,
        delta_bytes,
    };
    let verified = adapter.verify_forward_cause(&cause).unwrap();
    assert_eq!(verified.forward, edit.diff);
    assert_eq!(verified.reverse, edit.reverse_diff);
    next.transition_upper_bound(&edit.delta, true, delta_bytes)
        .unwrap()
        .expect("reverse quote");
    let undone = next.transition(&edit.delta, true).unwrap();
    let redone = undone.transition(&edit.delta, false).unwrap();
    let stats = author_work_stats();
    stop_author_work_stats();
    assert_eq!(
        stats.materializations + stats.full_layout_clones + stats.full_encodes + stats.full_decodes,
        0,
        "{stats:?}"
    );
    let after = next.encode();
    assert_eq!(undone.encode(), before);
    assert_eq!(redone.encode(), after);
    let old: serde_json::Value = serde_json::from_slice(&before).unwrap();
    let new: serde_json::Value = serde_json::from_slice(&after).unwrap();
    assert_eq!(replay(old.clone(), &edit.diff), new);
    assert_eq!(replay(new, &edit.reverse_diff), old);

    let new_context = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        SequenceIdGenerator::new(0x389730).generate(),
        context.source_cursor(),
    );
    let mut forged = edit.delta.clone();
    forged["birth"]["command_id"] = serde_json::to_value(new_context.command_id()).unwrap();
    assert!(state.transition(&forged, false).is_err());
    assert!(next.transition(&forged, true).is_err());
    let result = adapter.decode_layout(&after).unwrap();
    let mut rows: BTreeSet<_> = result
        .nodes
        .keys()
        .copied()
        .filter(|id| !doc.nodes.contains_key(id))
        .collect();
    // Redo restores the original IDs. Confirming the same semantic request
    // under another Project command after Undo must allocate fresh ones.
    let fresh = undone
        .prepare_action_with_context(asset, 3, request, Some(&new_context))
        .unwrap()
        .unwrap();
    let fresh_rows = authoring_effect::changed_page_rows(asset, &fresh.delta).unwrap();
    assert!(rows.is_disjoint(&fresh_rows.widgets));
    assert_eq!(
        edit.diff.changes.len(),
        2 * rows.len(),
        "one node and one edge per birth"
    );
    rows.extend(
        doc.nodes
            .iter()
            .filter_map(|(id, node)| (result.nodes[id].children != node.children).then_some(*id)),
    );
    let changed = authoring_effect::changed_page_rows(asset, &edit.delta).unwrap();
    assert_eq!(changed.widgets, rows);
    assert_eq!(fresh_rows.widgets.len(), changed.widgets.len());
    assert!(!changed.shell && !changed.attachment);
    result
}

#[test]
fn widget_paste_appends_detached_forest_with_new_ids_names_styles_and_adapted_root_edges() {
    let mut source = LayoutDocument::new("Source", UiLayoutNode::new("OverlayPanel"));
    let parent = source.root;
    let group = add(&mut source, parent, "VBox", "group");
    let caption = add(&mut source, group, "Label", "caption");
    let tail = add(&mut source, parent, "Label", "tail");
    source.nodes.get_mut(&caption).unwrap().text = "剪贴板快照".into();
    source.stylesheet = "#caption { color: token(color.accent); font-size: 19; }".into();
    let payload = fragment(&source, &[tail, caption, group]);
    let inner_slot = *source.layout(caption).unwrap();
    drop(source);

    let mut doc = LayoutDocument::new("Destination", UiLayoutNode::new("GridPanel"));
    let root = doc.root;
    let existing = add(&mut doc, root, "Label", "caption_copy");
    let result = roundtrip(
        &doc,
        &request(root, "ui.widget_paste", vec![("ui.fragment", payload)]),
    );
    let [first, middle, last] = result.nodes[&root].children.as_slice() else {
        panic!("existing child and two pasted roots")
    };
    assert_eq!(first.child, existing);
    assert_eq!(middle.slot, StoredSlot::grid(1, 0));
    assert_eq!(last.slot, StoredSlot::grid(2, 0));
    assert_eq!(result.nodes[&middle.child].name, "group_copy");
    assert_eq!(result.nodes[&last.child].name, "tail_copy");
    let leaf = &result.nodes[&result.nodes[&middle.child].children[0].child];
    assert_eq!(result.layout(leaf.id), Some(&inner_slot));
    assert_eq!(leaf.name, "caption_copy_2");
    assert_eq!(leaf.text, "剪贴板快照");
    assert_eq!(leaf.attributes["color"], "token(color.accent)");
    assert_eq!(leaf.attributes["font-size"], "19");
    assert!(result.stylesheet.is_empty());
    assert_eq!(result.nodes.len(), 5);
    assert!(
        [group, caption, tail]
            .iter()
            .all(|id| !result.nodes.contains_key(id))
    );
}

#[test]
fn widget_duplicate_normalizes_selection_in_document_order_and_allocates_distinct_grid_cells() {
    let mut doc = LayoutDocument::new("Grid", UiLayoutNode::new("GridPanel"));
    let root = doc.root;
    let group = add(&mut doc, root, "VBox", "group");
    let child = add(&mut doc, group, "Label", "child");
    let tail = add(&mut doc, root, "Label", "tail");
    let plan = UiAuthorCommandPlan::duplicate_nodes(
        Some(context().asset()),
        Some(root),
        vec![tail, child, group],
    )
    .unwrap();
    let result = roundtrip(&doc, &duplicate(plan));
    let links = &result.nodes[&root].children;
    assert_eq!(result.nodes.len(), 7);
    assert_eq!(links.len(), 4);
    assert_eq!(links[0], doc.nodes[&root].children[0]);
    assert_eq!(links[2], doc.nodes[&root].children[1]);
    assert_eq!(links[1].slot, StoredSlot::grid(2, 0));
    assert_eq!(links[3].slot, StoredSlot::grid(3, 0));
    assert_eq!(result.nodes[&links[3].child].name, "tail_copy");
    let copied = &result.nodes[&links[1].child];
    assert_eq!(copied.name, "group_copy");
    assert_eq!(copied.children.len(), 1);
    assert_eq!(result.nodes[&copied.children[0].child].name, "child_copy");
    assert_eq!(copied.children[0].slot, *doc.layout(child).unwrap());
}

#[test]
fn widget_duplicate_applies_per_source_slots_while_live_source_paste_resets_placement() {
    let mut doc = LayoutDocument::new("Canvas", UiLayoutNode::new("Canvas"));
    let root = doc.root;
    let a = add(&mut doc, root, "Canvas", "a");
    let child = add(&mut doc, a, "Label", "child");
    let b = add(&mut doc, root, "Label", "b");
    let canvas = |x| StoredSlot::Canvas {
        x,
        y: 30.,
        width: cell_ui::StoredLength::Pixels(100.),
        height: cell_ui::StoredLength::Pixels(40.),
        z_index: 2,
    };
    doc.nodes.get_mut(&root).unwrap().children[0].slot = canvas(20.);
    let asset = context().asset();
    let plan = UiAuthorCommandPlan::duplicate_nodes_with_slots(
        Some(asset),
        Some(root),
        vec![(b, canvas(160.)), (child, canvas(80.)), (a, canvas(60.))],
    )
    .unwrap();
    let result = roundtrip(&doc, &duplicate(plan));
    let links = &result.nodes[&root].children;
    assert_eq!(links.len(), 4);
    assert_eq!(links[0], doc.nodes[&root].children[0]);
    assert_eq!(links[2], doc.nodes[&root].children[1]);
    assert_eq!(links[1].slot, canvas(60.));
    assert_eq!(links[3].slot, canvas(160.));
    let nested = &result.nodes[&links[1].child].children;
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].slot, *doc.layout(child).unwrap());

    let source = V::Reference(Box::new(crate::widget_ref(asset, a)));
    let result = roundtrip(
        &doc,
        &request(root, "ui.widget_paste", vec![("ui.source", source)]),
    );
    let links = &result.nodes[&root].children;
    assert_eq!(links.len(), 3);
    assert_eq!(links[..2], doc.nodes[&root].children);
    assert_eq!(
        links[2].slot,
        doc.default_slot(root, &cell_ui_eui::author_registry())
            .unwrap()
    );
    assert_eq!(result.nodes[&links[2].child].name, "a_copy");
}

fn reject(doc: &LayoutDocument, requests: &[SemanticActionRequest], expected: ProjectErrorCode) {
    let adapter = prepared_test_adapter();
    let context = context();
    let asset = context.asset();
    let bytes = adapter.encode_layout(doc).unwrap();
    let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    for request in requests {
        let error = state
            .prepare_action_with_context(asset, 3, request, Some(&context))
            .err()
            .expect("invalid request must be rejected during preparation");
        assert_eq!(error.code, expected, "{request:?} {error}");
        assert_eq!(state.encode(), bytes);
    }
}

#[test]
fn widget_clipboard_rejects_foreign_nested_refs_stale_ambiguous_and_invalid_batches() {
    let mut doc = LayoutDocument::new("Grid", UiLayoutNode::new("GridPanel"));
    let root = doc.root;
    let a = add(&mut doc, root, "Label", "first");
    let b = add(&mut doc, root, "Label", "second");
    let asset = context().asset();
    let foreign = SequenceIdGenerator::new(0x389740).generate();
    let reference = |owner, node| V::Reference(Box::new(crate::widget_ref(owner, node)));
    let edits = |owner, pairs| {
        duplicate(
            UiAuthorCommandPlan::duplicate_nodes_with_slots(Some(owner), Some(root), pairs)
                .unwrap(),
        )
    };
    let mut foreign_edit = edits(foreign, vec![(a, StoredSlot::grid(2, 0))]);
    foreign_edit.target = crate::widget_ref(asset, a);
    let mut both = edits(asset, vec![(a, StoredSlot::grid(2, 0))]);
    both.arguments.insert(
        "ui.nodes".parse().unwrap(),
        V::List(vec![reference(asset, a)]),
    );
    let mut stale = request(a, "ui.widget_duplicate", vec![]);
    stale.expected_revision = Some(2);
    let mut wrong_target = request(
        root,
        "ui.widget_paste",
        vec![("ui.fragment", fragment(&doc, &[a]))],
    );
    wrong_target.target = crate::widget_ref(foreign, root);
    reject(
        &doc,
        &[
            stale,
            wrong_target,
            foreign_edit,
            both,
            request(
                root,
                "ui.widget_paste",
                vec![("ui.source", reference(foreign, a))],
            ),
            request(
                root,
                "ui.widget_paste",
                vec![
                    ("ui.source", reference(asset, a)),
                    ("ui.fragment", fragment(&doc, &[a])),
                ],
            ),
            request(
                a,
                "ui.widget_duplicate",
                vec![(
                    "ui.nodes",
                    V::List(vec![reference(asset, a), reference(foreign, b)]),
                )],
            ),
            request(root, "ui.widget_duplicate", vec![]),
            edits(
                asset,
                vec![(a, StoredSlot::grid(2, 0)), (a, StoredSlot::grid(3, 0))],
            ),
            edits(
                asset,
                vec![(a, StoredSlot::grid(2, 0)), (b, StoredSlot::grid(2, 0))],
            ),
        ],
        ProjectErrorCode::InvalidRequest,
    );
}

#[test]
fn widget_paste_rejects_a_broken_forest_and_destination_only_styles() {
    let mut doc = LayoutDocument::new("Destination", UiLayoutNode::new("OverlayPanel"));
    let root = doc.root;
    let label = add(&mut doc, root, "Label", "caption");
    let V::Text(valid) = fragment(&doc, &[label]) else {
        unreachable!()
    };
    let mut broken: serde_json::Value = serde_json::from_str(&valid).unwrap();
    broken["roots"][0]["child"] = serde_json::to_value(root).unwrap();
    let paste = |text| {
        request(
            root,
            "ui.widget_paste",
            vec![("ui.fragment", V::Text(text))],
        )
    };
    reject(
        &doc,
        &[paste(broken.to_string())],
        ProjectErrorCode::AdapterFailure,
    );
    doc.stylesheet = "#caption_copy { font-size: 22; }".into();
    reject(&doc, &[paste(valid)], ProjectErrorCode::AdapterFailure);
}

#[test]
fn widget_paste_rejects_public_slot_and_resource_instance_fragments_without_losing_metadata() {
    let mut ids = SequenceIdGenerator::new(0x389750);
    let mut source = LayoutDocument::new("Component", UiLayoutNode::new("OverlayPanel"));
    let root = source.root;
    let panel = add(&mut source, root, "OverlayPanel", "panel");
    let slot = UiPublicSlot {
        id: ids.generate(),
        name: "body".into(),
        target: panel,
        layout: UiSlotLayout::Overlay,
        cardinality: UiSlotCardinality::Multiple,
    };
    source.public_slots.insert(slot.id, slot);
    let mut instance = UiLayoutNode::new(RESOURCE_INSTANCE_TAG);
    instance.resource_instance = Some(UiResourceInstance {
        instance: ids.generate(),
        resource: ProjectDomainAssetReference {
            asset: ids.generate(),
            expected_kind: Some(db::AssetKind::Custom("ui".into())),
            pinned_revision: Some(ids.generate()),
        },
        properties: BTreeMap::new(),
    });
    let registry = cell_ui_eui::author_registry();
    let instance = source
        .add_node(
            root,
            1,
            instance,
            source.default_slot(root, &registry).unwrap(),
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
    let doc = LayoutDocument::new("Destination", UiLayoutNode::new("OverlayPanel"));
    reject(
        &doc,
        &[panel, instance].map(|id| {
            request(
                doc.root,
                "ui.widget_paste",
                vec![("ui.fragment", fragment(&source, &[id]))],
            )
        }),
        ProjectErrorCode::Unsupported,
    );
}
