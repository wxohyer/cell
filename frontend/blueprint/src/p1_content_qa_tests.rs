//! Independent disposable-view content receipt gate, mounted under blueprint_surface.
use super::*;
use crate::content_receipt::{BlueprintContentNodePatch, BlueprintContentReceipt};
use crate::geometry_receipt::{BlueprintGeometryNodePatch, BlueprintGeometryReceipt};
use blueprint_editor::NodeProperty;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn context(graph: &BlueprintEditor) -> BlueprintEditContext {
    let mut ids = SequenceIdGenerator::new(985_100_000);
    BlueprintEditContext {
        graph: crate::test_support::current_graph(graph),
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 0,
    }
}
fn cursor(seq: u64) -> cell_project::ProjectEditCursor {
    cell_project::ProjectEditCursor {
        session: SequenceIdGenerator::new(985_100_100).generate(),
        seq,
    }
}
fn root(seq: u64) -> cell_project::ProjectDocumentRootId {
    SequenceIdGenerator::new(985_101_000 + u128::from(seq)).generate()
}
fn receipt(
    source: &Arc<BlueprintEditor>,
    before: BlueprintEditContext,
    from: u64,
    revision: u64,
    nodes: Vec<BlueprintContentNodePatch>,
) -> BlueprintContentReceipt {
    let mut after = before;
    after.document_revision = revision;
    BlueprintContentReceipt {
        before,
        after,
        nodes,
        before_source: Arc::downgrade(source),
        from: cursor(from),
        to: cursor(from + 1),
        root: root(from + 1),
    }
}
fn patch_source(source: &mut Arc<BlueprintEditor>, receipt: &BlueprintContentReceipt) {
    let source = Arc::make_mut(source);
    for patch in &receipt.nodes {
        patch.apply(source.node_mut(patch.id).unwrap());
    }
}
fn install(
    view: &BlueprintViews,
    source: &Arc<BlueprintEditor>,
    context: BlueprintEditContext,
    seq: u64,
) {
    view.set_edit_context(Some(context), false, false);
    view.sync_author_snapshot(source.clone(), context, None, String::new());
    view.bind_author_root_source(Some((cursor(seq), root(seq))));
}

#[test]
fn independent_content_k_patch_undo_redo_two_views_stale_leases_and_geometry() {
    const ENV: &str = "CELL_P1_CONTENT_QA_CHILD";
    const MARK: &str = "CELL_P1_CONTENT_QA_COMPLETE";
    #[cfg(not(target_arch = "wasm32"))]
    {
        let exact = std::thread::current().name().unwrap().to_owned();
        if std::env::var(ENV).ok().as_deref() != Some(exact.as_str()) {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", &exact, "--nocapture", "--test-threads=1"])
                .env(ENV, &exact)
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success() && stdout.contains("1 passed") && stdout.contains(MARK),
                "exact isolated content gate: {stdout}\n{stderr}"
            );
            return;
        }
    }
    let mut graph = BlueprintEditor::new();
    let title_node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(40., 40.));
    let enabled_node = graph.add_node(
        blueprint_editor::NodeTemplate::Integer,
        Vec2::new(140., 40.),
    );
    let value_node = graph.add_node(blueprint_editor::NodeTemplate::Float, Vec2::new(240., 40.));
    let original_title = graph.node(title_node).unwrap().title.clone();
    let original_enabled = graph.node(enabled_node).unwrap().enabled;
    let original_value = graph.node(value_node).unwrap().property.clone();
    let mut source = Arc::new(graph);
    let mut current = context(&source);
    let views = [BlueprintViews::new(), BlueprintViews::new()];
    for view in &views {
        install(view, &source, current, 0);
    }
    let capture = blueprint_editor::BlueprintCodecWorkCapture::start();
    for step in 0..3 {
        let undo = step == 1;
        let patches = vec![
            BlueprintContentNodePatch {
                id: title_node,
                title: Some(if undo {
                    ("accepted title".into(), original_title.clone())
                } else {
                    (original_title.clone(), "accepted title".into())
                }),
                enabled: None,
                property: None,
            },
            BlueprintContentNodePatch {
                id: enabled_node,
                title: None,
                enabled: Some(if undo {
                    (!original_enabled, original_enabled)
                } else {
                    (original_enabled, !original_enabled)
                }),
                property: None,
            },
            BlueprintContentNodePatch {
                id: value_node,
                title: None,
                enabled: None,
                property: Some(if undo {
                    (NodeProperty::Float(42.25), original_value.clone())
                } else {
                    (original_value.clone(), NodeProperty::Float(42.25))
                }),
            },
        ];
        let change = receipt(&source, current, step, if undo { 0 } else { 1 }, patches);
        patch_source(&mut source, &change);
        for view in &views {
            view.set_edit_context(Some(change.after), false, false);
            assert!(view.apply_author_content_receipt(&change, &source));
            let state = view.state.borrow();
            let shown = state.document.as_ref().unwrap();
            for patch in &change.nodes {
                assert!(patch.matches_after(shown.node(patch.id).unwrap()));
            }
            assert_eq!(state.author_cursor, Some(change.to));
            assert_eq!(state.author_root, Some(change.root));
        }
        assert!(
            views[0].apply_author_content_receipt(&change, &source),
            "exact duplicate is idempotent"
        );
        let mut false_root = change.clone();
        false_root.root = root(900);
        assert!(
            !views[0].apply_author_content_receipt(&false_root, &source),
            "duplicate cannot claim a different root"
        );
        current = change.after;
    }
    // Public geometry receipt changes position without replacing the content image.
    let node = source.node(title_node).unwrap();
    let mut after = current;
    after.document_revision += 1;
    let geometry = BlueprintGeometryReceipt {
        before: current,
        after,
        nodes: vec![BlueprintGeometryNodePatch {
            id: title_node,
            before_position: node.position,
            before_size: node.size,
            before_presentation: source.presentation.nodes.get(&title_node).cloned(),
            after_position: Vec2::new(333., 222.),
            after_size: node.size,
            after_presentation: Some(blueprint_editor::NodePresentation {
                position: [333., 222.],
                size: [node.size.x, node.size.y],
            }),
        }],
        groups: vec![],
        before_source: Arc::downgrade(&source),
        from: cursor(3),
        to: cursor(4),
        root: root(4),
    };
    {
        let graph = Arc::make_mut(&mut source);
        graph.node_mut(title_node).unwrap().position = geometry.nodes[0].after_position;
        graph.presentation.nodes.insert(
            title_node,
            geometry.nodes[0].after_presentation.clone().unwrap(),
        );
    }
    for view in &views {
        view.set_edit_context(Some(after), false, false);
        assert!(view.apply_author_geometry_receipt(&geometry, &source));
    }
    let content = receipt(
        &source,
        after,
        4,
        3,
        vec![BlueprintContentNodePatch {
            id: title_node,
            title: Some(("accepted title".into(), "after geometry".into())),
            enabled: None,
            property: None,
        }],
    );
    patch_source(&mut source, &content);
    for view in &views {
        view.set_edit_context(Some(content.after), false, false);
        assert!(view.apply_author_content_receipt(&content, &source));
        let state = view.state.borrow();
        let shown = state.document.as_ref().unwrap();
        assert_eq!(
            shown.node(title_node).unwrap().position,
            Vec2::new(333., 222.)
        );
        assert_eq!(shown.node(title_node).unwrap().title, "after geometry");
        assert_eq!(
            shown.presentation.nodes.get(&title_node),
            source.presentation.nodes.get(&title_node)
        );
    }
    capture.stop();
    let work = capture.snapshot();
    assert_eq!(
        (
            work.graph_projection_clones,
            work.graph_projection_clone_nodes,
            work.graph_projection_clone_edges
        ),
        (0, 0, 0),
        "two-view accepted patches must not clone whole graphs: {work:?}"
    );
    assert_eq!(
        (
            work.document_decodes,
            work.document_encodes,
            work.typed_decode_attempts,
            work.typed_encode_attempts
        ),
        (0, 0, 0, 0),
        "{work:?}"
    );

    // A strong old display reader prevents mutation; the old image stays exact.
    let before = content.after;
    let retained = views[0].state.borrow().document.as_ref().unwrap().clone();
    let next = receipt(
        &source,
        before,
        5,
        4,
        vec![BlueprintContentNodePatch {
            id: title_node,
            title: Some(("after geometry".into(), "new image".into())),
            enabled: None,
            property: None,
        }],
    );
    patch_source(&mut source, &next);
    views[0].set_edit_context(Some(next.after), false, false);
    assert!(!views[0].apply_author_content_receipt(&next, &source));
    assert_eq!(retained.node(title_node).unwrap().title, "after geometry");
    assert_eq!(
        views[0]
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .node(title_node)
            .unwrap()
            .title,
        "after geometry"
    );
    drop(retained);
    let mut wrong_cursor = next.clone();
    wrong_cursor.from = cursor(800);
    assert!(!views[0].apply_author_content_receipt(&wrong_cursor, &source));
    let mut wrong_source = next.clone();
    let unrelated = Arc::new(BlueprintEditor::new());
    wrong_source.before_source = Arc::downgrade(&unrelated);
    assert!(!views[0].apply_author_content_receipt(&wrong_source, &source));
    assert_eq!(views[0].state.borrow().author_cursor, Some(cursor(5)));
    assert_eq!(views[0].state.borrow().author_root, Some(root(5)));
    assert!(
        views[0].apply_author_content_receipt(&next, &source),
        "valid edge remains consumable after stale failures"
    );
    assert_eq!(
        views[0]
            .state
            .borrow()
            .document
            .as_ref()
            .unwrap()
            .node(title_node)
            .unwrap()
            .title,
        "new image"
    );
    println!("{MARK}");
}
