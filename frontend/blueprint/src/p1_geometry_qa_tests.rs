use super::*;
use crate::geometry_receipt::{BlueprintGeometryNodePatch, BlueprintGeometryReceipt};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
fn context(graph: &BlueprintEditor) -> BlueprintEditContext {
    let mut ids = SequenceIdGenerator::new(983_900_000);
    BlueprintEditContext {
        graph: crate::test_support::current_graph(graph),
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 0,
    }
}
fn receipt(
    source: &Arc<BlueprintEditor>,
    node: NodeId,
    before: BlueprintEditContext,
    position: Vec2,
    presentation: Option<blueprint_editor::NodePresentation>,
) -> BlueprintGeometryReceipt {
    let current = source.node(node).unwrap();
    let mut after = before;
    after.document_revision += 1;
    BlueprintGeometryReceipt {
        before,
        after,
        nodes: vec![BlueprintGeometryNodePatch {
            id: node,
            before_position: current.position,
            before_size: current.size,
            before_presentation: source.presentation.nodes.get(&node).cloned(),
            after_position: position,
            after_size: current.size,
            after_presentation: presentation,
        }],
        groups: vec![],
        before_source: Arc::downgrade(source),
        from: cell_project::ProjectEditCursor {
            session: SequenceIdGenerator::new(983_900_100).generate(),
            seq: before.document_revision,
        },
        to: cell_project::ProjectEditCursor {
            session: SequenceIdGenerator::new(983_900_100).generate(),
            seq: before.document_revision + 1,
        },
        root: SequenceIdGenerator::new(983_900_200 + u128::from(before.document_revision))
            .generate(),
    }
}
fn patch_host(source: &mut Arc<BlueprintEditor>, receipt: &BlueprintGeometryReceipt) {
    let graph = Arc::make_mut(source);
    for patch in &receipt.nodes {
        graph.node_mut(patch.id).unwrap().position = patch.after_position;
        graph.node_mut(patch.id).unwrap().size = patch.after_size;
        if let Some(value) = &patch.after_presentation {
            graph.presentation.nodes.insert(patch.id, value.clone());
        } else {
            graph.presentation.nodes.remove(&patch.id);
        }
    }
}
#[test]
fn independent_geometry_move_undo_redo_preserves_two_owned_caches_and_exact_optional_overrides() {
    #[cfg(not(target_arch = "wasm32"))]
    if std::env::var_os("CELL_P1_GEOMETRY_CAPTURE_CHILD").is_none() {
        let output=std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact","blueprint_surface::p1_independent_qa::independent_geometry_move_undo_redo_preserves_two_owned_caches_and_exact_optional_overrides","--nocapture"]).env("CELL_P1_GEOMETRY_CAPTURE_CHILD","1").output().unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stderr)
                    .contains("CELL_P1_GEOMETRY_CAPTURE_COMPLETED"),
            "isolated graph-clone window failed: {}\n{}\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    graph.presentation.nodes.remove(&node);
    let mut source = Arc::new(graph);
    let mut current = context(&source);
    let views = [BlueprintViews::new(), BlueprintViews::new()];
    for view in &views {
        view.set_edit_context(Some(current), false, false);
        view.sync_author_snapshot(source.clone(), current, Some(node), String::new());
    }
    let baseline = source.node(node).unwrap().clone();
    let capture = blueprint_editor::BlueprintCodecWorkCapture::start();
    for step in 0..3 {
        let (position, presentation) = if step == 1 {
            (baseline.position, None)
        } else {
            (
                Vec2::new(104., 60.),
                Some(blueprint_editor::NodePresentation {
                    position: [104., 60.],
                    size: [baseline.size.x, baseline.size.y],
                }),
            )
        };
        let mut change = receipt(&source, node, current, position, presentation);
        change.from.seq = step;
        change.to.seq = step + 1;
        if step == 1 {
            change.after.document_revision = current.document_revision - 1;
        }
        patch_host(&mut source, &change);
        for view in &views {
            view.set_edit_context(Some(change.after), false, false);
            assert!(view.apply_author_geometry_receipt(&change, &source));
            let state = view.state.borrow();
            let shown = state.document.as_ref().unwrap();
            assert_eq!(shown.node(node).unwrap().position, position);
            assert_eq!(
                shown.presentation.nodes.get(&node),
                source.presentation.nodes.get(&node)
            );
        }
        assert!(
            views[0].apply_author_geometry_receipt(&change, &source),
            "exact duplicate receipt is idempotent"
        );
        current = change.after;
    }
    // UI-only owner revisions while the Blueprint surface is hidden retain the
    // same immutable graph allocation. Returning requalifies its context only.
    for _ in 0..2 {
        current.document_revision += 1;
        for view in &views {
            view.set_edit_context(Some(current), false, false);
        }
    }
    current.project_revision = cell_project::ProjectRevision::new(2);
    for view in &views {
        view.set_edit_context(Some(current), false, false);
        view.sync_author_snapshot(source.clone(), current, Some(node), String::new());
        assert_eq!(view.state.borrow().author_context, Some(current));
        assert_eq!(
            view.state
                .borrow()
                .document
                .as_ref()
                .unwrap()
                .node(node)
                .unwrap()
                .position,
            source.node(node).unwrap().position
        );
    }
    capture.stop();
    let work = capture.snapshot();
    println!("geometry_work={}", serde_json::to_string(&work).unwrap());
    assert_eq!(
        work.graph_projection_clones, 0,
        "warm two-view geometry must not clone a complete BlueprintEditor"
    );
    assert_eq!(work.graph_projection_clone_nodes, 0);
    assert_eq!(work.graph_projection_clone_edges, 0);
    assert_eq!(
        work.document_decodes
            + work.document_encodes
            + work.typed_decode_attempts
            + work.typed_encode_attempts,
        0
    );
    eprintln!("CELL_P1_GEOMETRY_CAPTURE_COMPLETED");
}
#[test]
fn retained_old_display_and_stale_owner_receipts_are_rejected_without_mutation() {
    let mut graph = BlueprintEditor::new();
    let node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let mut source = Arc::new(graph);
    let before = context(&source);
    let view = BlueprintViews::new();
    view.set_edit_context(Some(before), false, false);
    view.sync_author_snapshot(source.clone(), before, Some(node), String::new());
    let old = view.state.borrow().document.as_ref().unwrap().clone();
    let old_position = old.node(node).unwrap().position;
    let change = receipt(&source, node, before, Vec2::new(99., 88.), None);
    patch_host(&mut source, &change);
    view.set_edit_context(Some(change.after), false, false);
    assert!(
        !view.apply_author_geometry_receipt(&change, &source),
        "strong old display lease prevents in-place patch"
    );
    assert_eq!(old.node(node).unwrap().position, old_position);
    assert_eq!(
        view.state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .node(node)
            .unwrap()
            .position,
        old_position
    );
    drop(old);
    let mut wrong = change.clone();
    wrong.before.asset = cell_id::SystemIdGenerator.generate();
    assert!(!view.apply_author_geometry_receipt(&wrong, &source));
    assert_eq!(
        view.state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .node(node)
            .unwrap()
            .position,
        old_position
    );
}
