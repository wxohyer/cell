//! 蓝图编辑控制器基础单元测试。

use super::*;
use cell_id::IdGeneratorExt;

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn blueprint_inspector_keeps_the_selected_resident_graph_through_move_and_save() {
    fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
            || controller.document_recovery.needs_poll()
            || controller.document_directory.needs_poll()
        {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                Instant::now() < deadline,
                "project operation did not settle"
            );
            std::thread::yield_now();
        }
    }
    let (_temp, mut controller) =
        super::super::tests::controller_fixture("InspectorSelectedNode");
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, created);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .expect("created Blueprint")
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, opened);
    let before = controller.blueprint_edit_context().expect("open graph");
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].clone();
    controller.blueprint_select_node(Some(node.id));
    let position = node.position + math::Vec2::new(24., 0.);
    let moved = controller.apply_blueprint_edit(BlueprintEditAction {
        context: before,
        kind: BlueprintEditKind::Move {
            node: node.id,
            position,
        },
    });
    settle(&mut controller, moved);
    assert_eq!(controller.blueprint_selected_node(), Some(node.id));
    let moved = controller.blueprint_snapshot().unwrap().clone();
    assert_eq!(moved.document.node(node.id).unwrap().position, position);
    assert_eq!(moved.document_revision, before.document_revision + 1);
    assert!(moved.dirty);
    let saved = controller.save_project();
    settle(&mut controller, saved);
    assert_eq!(controller.blueprint_selected_node(), Some(node.id));
    let saved = controller.blueprint_snapshot().unwrap();
    assert!(Arc::ptr_eq(&saved.document, &moved.document));
    assert_eq!(saved.document_revision, moved.document_revision);
    assert!(!saved.dirty);
}
#[test]
fn binding_shape_proof_accepts_only_matching_fixed_type_literals() {
    use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
    for (template, before, after) in [
        (T::Float, P::Float(0.5), P::Float(0.75)),
        (T::Integer, P::Integer(1), P::Integer(2)),
        (T::Boolean, P::Boolean(false), P::Boolean(true)),
        (T::String, P::Text("a".into()), P::Text("b".into())),
        (T::Color, P::Color([0.; 4]), P::Color([1.; 4])),
        (T::Vector, P::Vector([0.; 3]), P::Vector([1.; 3])),
    ] {
        assert!(literal_property_keeps_binding_shape(
            template, &before, &after
        ));
    }
    for (template, before, after) in [
        (T::Float, P::Float(0.5), P::Integer(1)),
        (T::Float, P::Float(0.5), P::Float(f64::NAN)),
        (
            T::FormatText,
            P::Text("{one}".into()),
            P::Text("{one}{two}".into()),
        ),
        (T::Object, P::Object("one".into()), P::Object("two".into())),
        (
            T::GetBinding,
            P::Binding(None),
            P::Binding(Some(cell_id::SystemIdGenerator.generate())),
        ),
        (
            T::GetVariable,
            P::Variable(None),
            P::Variable(Some(cell_id::SystemIdGenerator.generate())),
        ),
        (T::Color, P::Color([0.; 4]), P::Color([f32::INFINITY; 4])),
    ] {
        assert!(!literal_property_keeps_binding_shape(
            template, &before, &after
        ));
    }
}
#[test]
fn literal_alias_requires_one_exact_canonical_property_with_matching_mirror() {
    use blueprint_editor::{NodeProperty as P, NodeTemplate as T};
    let project = cell_id::SystemIdGenerator.generate();
    let asset: AssetId = cell_id::SystemIdGenerator.generate();
    let graph = GraphTarget::Definition {
        definition: cell_id::SystemIdGenerator.generate(),
        graph: cell_id::SystemIdGenerator.generate(),
    };
    let mut document = BlueprintEditor::new();
    let node = document.add_node(T::Float, math::Vec2::ZERO);
    document.node_mut(node).unwrap().property = P::Float(0.5);
    let baseline = BlueprintAuthorSnapshot {
        graph,
        project,
        asset,
        project_revision: ProjectRevision::new(1),
        document_revision: 4,
        document: Arc::new(document),
        attachment_slot: None,
        author_definition: None,
        library_bindings: None,
        effect_targets: Arc::default(),
        spatial_local_choices: Vec::new(),
        dirty: false,
    };
    let target = blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node);
    let canonical = SemanticChange::PropertyChanged {
        target: target.clone(),
        property: blueprint_name("behavior.node_property"),
        before: Some(SemanticValue::Text(
            serde_json::to_string(&P::Float(0.5)).unwrap(),
        )),
        after: Some(SemanticValue::Text(
            serde_json::to_string(&P::Float(0.75)).unwrap(),
        )),
    };
    let mirror = SemanticChange::PropertyChanged {
        target: target.clone(),
        property: blueprint_name("blueprint.value"),
        before: Some(SemanticValue::Number(0.5)),
        after: Some(SemanticValue::Number(0.75)),
    };
    let diff = cell_semantics::SemanticDiff {
        changes: vec![canonical.clone(), mirror.clone()],
    };
    assert!(library_binding_graph_diff_proof(&baseline, &diff));
    let verify = |changes| {
        library_binding_graph_diff_proof(&baseline, &cell_semantics::SemanticDiff { changes })
    };
    assert!(!verify(vec![mirror.clone()]));
    assert!(!verify(vec![
        canonical.clone(),
        canonical.clone(),
        mirror.clone()
    ]));
    let mut forged = mirror.clone();
    if let SemanticChange::PropertyChanged { after, .. } = &mut forged {
        *after = Some(SemanticValue::Number(99.));
    }
    assert!(!verify(vec![canonical.clone(), forged]));
    let mut foreign = mirror.clone();
    if let SemanticChange::PropertyChanged { target, .. } = &mut foreign {
        *target = blueprint_editor::node_semantic_ref(
            cell_id::SystemIdGenerator.generate::<AssetId>().into_raw(),
            graph,
            node,
        );
    }
    assert!(!verify(vec![canonical.clone(), foreign]));
    let mut unknown = mirror;
    if let SemanticChange::PropertyChanged { property, .. } = &mut unknown {
        *property = blueprint_name("blueprint.unknown_scalar");
    }
    assert!(!verify(vec![canonical, unknown]));
}
#[test]
fn enabled_alias_requires_full_node_or_pin_identity_and_one_exact_author_record() {
    let asset: AssetId = cell_id::SystemIdGenerator.generate();
    let graph = GraphTarget::Definition {
        definition: cell_id::SystemIdGenerator.generate(),
        graph: cell_id::SystemIdGenerator.generate(),
    };
    let mut document = BlueprintEditor::new();
    let node = document.add_node(blueprint_editor::NodeTemplate::Float, math::Vec2::ZERO);
    let pin = document.node(node).unwrap().pin_id(0).unwrap();
    let enabled = document.node(node).unwrap().enabled;
    let baseline = BlueprintAuthorSnapshot {
        graph,
        project: cell_id::SystemIdGenerator.generate(),
        asset,
        project_revision: ProjectRevision::new(1),
        document_revision: 4,
        document: Arc::new(document),
        attachment_slot: None,
        author_definition: None,
        library_bindings: None,
        effect_targets: Arc::default(),
        spatial_local_choices: Vec::new(),
        dirty: false,
    };
    let target = blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node);
    let canonical = SemanticChange::PropertyChanged {
        target: target.clone(),
        property: blueprint_name("behavior.node_enabled"),
        before: Some(SemanticValue::Text(
            serde_json::to_string(&enabled).unwrap(),
        )),
        after: Some(SemanticValue::Text(
            serde_json::to_string(&!enabled).unwrap(),
        )),
    };
    for target in [
        target,
        blueprint_editor::pin_semantic_ref(asset.into_raw(), graph, node, pin),
    ] {
        let mirror = SemanticChange::NodeEnabledChanged {
            target: target.clone(),
            before: enabled,
            after: !enabled,
        };
        let verify = |changes| {
            library_binding_graph_diff_proof(
                &baseline,
                &cell_semantics::SemanticDiff { changes },
            )
        };
        assert!(verify(vec![canonical.clone(), mirror.clone()]));
        if target.kind.as_str() == "blueprint.node" {
            let public = SemanticChange::PropertyChanged {
                target: target.clone(),
                property: blueprint_name("blueprint.enabled"),
                before: Some(SemanticValue::Bool(enabled)),
                after: Some(SemanticValue::Bool(!enabled)),
            };
            assert!(verify(vec![
                canonical.clone(),
                mirror.clone(),
                public.clone()
            ]));
            assert!(!verify(vec![
                canonical.clone(),
                mirror.clone(),
                public.clone(),
                public.clone()
            ]));
            let mut wrong_value = public;
            if let SemanticChange::PropertyChanged { after, .. } = &mut wrong_value {
                *after = Some(SemanticValue::Bool(enabled));
            }
            assert!(!verify(vec![
                canonical.clone(),
                mirror.clone(),
                wrong_value
            ]));
        }
        assert!(!verify(vec![mirror.clone()]));
        assert!(!verify(vec![
            canonical.clone(),
            canonical.clone(),
            mirror.clone()
        ]));
        assert!(!verify(vec![canonical.clone(), mirror.clone(), mirror]));
        assert!(!verify(vec![
            canonical.clone(),
            SemanticChange::NodeEnabledChanged {
                target: target.clone(),
                before: !enabled,
                after: enabled
            }
        ]));
        let mut wrong_kind = target.clone();
        wrong_kind.kind = blueprint_name("blueprint.wrong_kind");
        assert!(!verify(vec![
            canonical.clone(),
            SemanticChange::NodeEnabledChanged {
                target: wrong_kind,
                before: enabled,
                after: !enabled
            }
        ]));
        let mut foreign = target;
        let cell_semantics::SemanticIdentity::DocumentPath { document, .. } =
            &mut foreign.identity
        else {
            unreachable!()
        };
        *document = cell_id::SystemIdGenerator.generate::<AssetId>().into_raw();
        assert!(!verify(vec![
            canonical.clone(),
            SemanticChange::NodeEnabledChanged {
                target: foreign,
                before: enabled,
                after: !enabled
            }
        ]));
    }
}
#[test]
fn graph_selection_has_no_fabricated_identity_before_an_author_read() {
    let controller = ProjectController::new();
    assert_eq!(controller.blueprint_graph_target(), None);
    assert!(controller.blueprint_snapshot().is_none());
}
#[test]
fn completion_after_document_close_does_not_install_old_snapshot() {
    let mut controller = ProjectController::new();
    controller.workbench.active_document = None;
    let project: ProjectId = cell_id::SystemIdGenerator.generate();
    let asset: AssetId = cell_id::SystemIdGenerator.generate();
    let graph = GraphTarget::Definition {
        definition: cell_id::SystemIdGenerator.generate(),
        graph: cell_id::SystemIdGenerator.generate(),
    };
    let key = (project, asset, 4, Some(graph));
    controller.authoring.blueprint_author.attempted = Some(key);
    controller.apply_blueprint_event(BlueprintTaskEvent::Loaded {
        key,
        session: None,
        cursor: None,
        result: Ok(Arc::new(BlueprintAuthorSnapshot {
            graph,
            project,
            asset,
            project_revision: ProjectRevision::new(4),
            document_revision: 0,
            document: Arc::new(BlueprintEditor::new()),
            attachment_slot: None,
            author_definition: None,
            library_bindings: None,
            effect_targets: Arc::default(),
            spatial_local_choices: Vec::new(),
            dirty: false,
        })),
    });
    assert!(controller.authoring.blueprint_author.snapshot.is_none());
    assert!(controller.authoring.blueprint_author.attempted.is_none());
}
#[test]
fn unknown_node_cannot_become_active_selection_without_loaded_document() {
    let mut controller = ProjectController::new();
    controller.workbench.active_document = None;
    let node: NodeId = cell_id::SystemIdGenerator.generate();
    controller.blueprint_select_node(Some(node));
    assert_eq!(controller.authoring.blueprint_author.selected, None);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn blueprint_edit_queues_and_coalesces_while_disposable_read_drains() {
    fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
            || controller.document_recovery.needs_poll()
            || controller.document_directory.needs_poll()
        {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                Instant::now() < deadline,
                "project operation did not settle"
            );
            std::thread::yield_now();
        }
    }
    let (_temp, mut controller) =
        super::super::tests::controller_fixture("BlueprintQueuedDisposableRead");
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, created);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .expect("created Blueprint")
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, opened);
    let context = controller.blueprint_edit_context().expect("open graph");
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].clone();
    let first_pos = node.position + math::Vec2::new(16., 0.);
    let second_pos = node.position + math::Vec2::new(48., 12.);

    // Simulate an in-flight disposable read occupying the shared task slot.
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let key = SceneRequestKey {
        project: context.project,
        scene: context.asset,
        generation: context.project_revision.value(),
    };
    let mut read = ReadTaskControl::default();
    read.begin(cell_storage::OperationPriority::High);
    controller.scene.pending_read = Some((key, read));
    controller.scene.pending_payload = true;
    let dispatched = controller.dispatch_task(
        move || async move {
            let _ = rx.recv();
            ProjectTaskEvent::SceneSnapshotLoaded {
                key,
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Cancelled,
                    "scene_read",
                    "cancelled disposable read",
                )),
            }
        },
        "disposable read".into(),
    );
    assert!(dispatched.error_code.is_none(), "{dispatched:?}");

    // First edit queues cleanly instead of failing with Busy.
    let queued1 = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Move {
            node: node.id,
            position: first_pos,
        },
    });
    assert!(queued1.error_code.is_none(), "{queued1:?}");
    assert!(controller.blueprint_author_queued());

    // Second edit on the same node coalesces into the single slot.
    let queued2 = controller.apply_blueprint_edit(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Move {
            node: node.id,
            position: second_pos,
        },
    });
    assert!(queued2.error_code.is_none(), "{queued2:?}");
    assert!(controller.blueprint_author_queued());

    // Release the disposable read; the coalesced edit must drain and apply cleanly.
    let _ = tx.send(());
    settle(&mut controller, ProjectControllerOutcome::default());
    assert!(!controller.blueprint_author_queued());
    let after = controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document.node(node.id).unwrap().position, second_pos);
    assert_eq!(after.document_revision, context.document_revision + 1);
}

#[test]
fn project_moved_blueprint_succeeds_with_library_bindings_and_keeps_definition_arc() {
    let project: ProjectId = cell_id::SystemIdGenerator.generate();
    let asset: AssetId = cell_id::SystemIdGenerator.generate();
    let def_id = cell_id::SystemIdGenerator.generate();
    let graph_id = cell_id::SystemIdGenerator.generate();
    let graph = GraphTarget::Definition {
        definition: def_id,
        graph: graph_id,
    };
    let mut document = BlueprintEditor::new();
    let node = document.add_node(blueprint_editor::NodeTemplate::Float, math::Vec2::new(10., 20.));
    let mut definition = blueprint_editor::BlueprintDefinition::new(def_id);
    definition.main_event_graph = Some(graph_id);
    definition.graphs.push(blueprint_editor::GraphDefinition {
        id: graph_id,
        name: "main".into(),
        locals: Vec::new(),
        data: document.to_graph_data().unwrap(),
    });
    let definition = Arc::new(definition);
    let library_bindings = blueprint_editor::inspector_schema::LibraryBindingContext {
        host_kind: blueprint_editor::LibraryHostKind::Ui,
        bindings: BTreeMap::new(),
        public_ui_imports: Default::default(),
    };
    let baseline = BlueprintAuthorSnapshot {
        graph,
        project,
        asset,
        project_revision: ProjectRevision::new(1),
        document_revision: 4,
        document: Arc::new(document),
        attachment_slot: None,
        author_definition: Some(Arc::clone(&definition)),
        library_bindings: Some(library_bindings.clone()),
        effect_targets: Arc::default(),
        spatial_local_choices: Vec::new(),
        dirty: false,
    };
    let target = blueprint_ref(asset, "blueprint.node", graph.node_path(node));
    let result = cell_project::ProjectCommandResult {
        command_id: cell_id::SystemIdGenerator.generate(),
        revision: ProjectRevision::new(2),
        status: ProjectCommandStatus::Applied,
        history: cell_project::ProjectHistoryState::default(),
        diff: cell_project::ProjectDiff {
            from_revision: ProjectRevision::new(1),
            to_revision: ProjectRevision::new(2),
            history: cell_project::ProjectHistoryState::default(),
            changes: vec![
                cell_project::ProjectChange::Semantic {
                    asset,
                    diff: cell_semantics::SemanticDiff {
                        changes: vec![
                            SemanticChange::PropertyChanged {
                                target: target.clone(),
                                property: blueprint_name("blueprint.position_x"),
                                before: Some(SemanticValue::Number(10.)),
                                after: Some(SemanticValue::Number(42.)),
                            },
                            SemanticChange::PropertyChanged {
                                target,
                                property: blueprint_name("blueprint.position_y"),
                                before: Some(SemanticValue::Number(20.)),
                                after: Some(SemanticValue::Number(56.)),
                            },
                        ],
                    },
                    before_author_revision: Some(4),
                    after_author_revision: Some(5),
                },
                cell_project::ProjectChange::WorkingCopyChanged { asset, dirty: true },
            ],
        },
        diagnostics: Vec::new(),
    };
    let projected =
        project_moved_blueprint(&baseline, &result).expect("move with library_bindings must stay local");
    assert_eq!(projected.document_revision, 5);
    assert_eq!(projected.project_revision, ProjectRevision::new(2));
    assert_eq!(
        projected.document.node(node).unwrap().position,
        math::Vec2::new(42., 56.)
    );
    assert!(Arc::ptr_eq(
        projected.author_definition.as_ref().unwrap(),
        &definition
    ));
    assert_eq!(projected.library_bindings.as_ref(), Some(&library_bindings));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn blueprint_move_preserves_structure_revision_and_capabilities_ready() {
    fn settle(controller: &mut ProjectController, initial: ProjectControllerOutcome) {
        assert!(initial.error_code.is_none(), "{initial:?}");
        let deadline = Instant::now() + Duration::from_secs(10);
        while controller.has_pending_operation()
            || controller.has_pending_publication()
            || controller.author_read_requested()
            || controller.background_read_in_flight()
            || controller.document_recovery.needs_poll()
            || controller.document_directory.needs_poll()
        {
            if let Some(result) = controller.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                Instant::now() < deadline,
                "project operation did not settle"
            );
            std::thread::yield_now();
        }
    }
    let (_temp, mut controller) =
        super::super::tests::controller_fixture("BlueprintMoveZeroFlicker");
    let created = controller.create_asset(None, ProjectAssetTemplate::Blueprint);
    settle(&mut controller, created);
    let asset = controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(_, _, kind)| *kind == EditorKind::Blueprint)
        .expect("created Blueprint")
        .0;
    let opened = controller.open_document(controller.current_project_id().unwrap(), asset);
    settle(&mut controller, opened);

    // 预热 capability 查询并等待就绪。
    let _ = controller.blueprint_operation_availability();
    settle(&mut controller, ProjectControllerOutcome::default());
    let before_avail = controller.blueprint_operation_availability();
    assert!(!before_avail.pending);

    let before_ctx = controller.blueprint_edit_context().expect("open graph");
    let before_struct_rev = controller.blueprint_structure_revision();
    let before_def = controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .clone();
    let node = controller.blueprint_snapshot().unwrap().document.nodes[0].clone();
    let target_pos = node.position + math::Vec2::new(64., 32.);

    let moved = controller.apply_blueprint_edit(BlueprintEditAction {
        context: before_ctx,
        kind: BlueprintEditKind::Move {
            node: node.id,
            position: target_pos,
        },
    });
    settle(&mut controller, moved);

    assert_eq!(controller.blueprint_structure_revision(), before_struct_rev);
    let after_avail = controller.blueprint_operation_availability();
    assert!(
        !after_avail.pending,
        "after_avail={after_avail:?}, before_avail={before_avail:?}, key={:?}",
        controller.blueprint_edit_context()
    );
    assert_eq!(after_avail.context, controller.blueprint_edit_context());
    if let (Some(before_def), Some(after_def)) = (
        before_def.as_ref(),
        controller
            .blueprint_snapshot()
            .unwrap()
            .author_definition
            .as_ref(),
    ) {
        assert!(Arc::ptr_eq(before_def, after_def));
    }
}
