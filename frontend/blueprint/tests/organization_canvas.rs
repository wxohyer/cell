//! 公开保留式 Widget 集成门禁，独立于无关库测试迁移。
use blueprint_editor::organization::{
    Alignment, OrganizationAxis, OrganizationOperation, apply_organization, new_presentation_id,
};
use blueprint_editor::{
    BlueprintEditor, CollapsedGroup, CommentBox, GraphTarget, NodeId, NodeProperty, NodeTemplate,
};
use blueprint_editor_frontend::blueprint_actions::{BlueprintEditContext, BlueprintEditKind};
use blueprint_editor_frontend::blueprint_paint::BlueprintPaint;
use blueprint_editor_frontend::blueprint_surface::BlueprintViews;
use cell_id::IdGeneratorExt;
use eui::{PointerButton, PointerEventKind, Widget};
use math::{Rect, Vec2};
use std::sync::Arc;

const SIZE: Vec2 = Vec2::new(1000., 700.);
#[path = "organization_canvas/properties.rs"]
mod properties;

#[cfg(not(target_arch = "wasm32"))]
mod formal_context {
    use super::*;
    use blueprint_editor::{NodeProperty, author_commands::BlueprintAuthorPlan};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCommand, ProjectEntryRef, ProjectSessionEditStatus,
        ProjectStoreProvider,
    };
    use cell_semantics::SemanticActionRequest;

    /// 组织画布集成测试的项目会话与资产身份夹具，不是生产项目模型。
    struct Project {
        source: cell_project::ProjectSessionHandle,
        asset: db::AssetId,
        directory: std::path::PathBuf,
    }
    impl Project {
        fn new() -> Self {
            let directory = std::env::temp_dir().join(format!(
                "org-command-{}",
                cell_id::SystemIdGenerator.generate::<db::AssetId>()
            ));
            std::fs::create_dir_all(&directory).unwrap();
            let source = pollster::block_on(
                DesktopProjectStoreProvider::with_user_state_root(directory.join("state"))
                    .create_project(cell_project::ProjectCreateRequest {
                        name: "Organization context".into(),
                        locator: Some(cell_project::ProjectLocator::DesktopPath(
                            directory.join("context.cell"),
                        )),
                    }),
            )
            .unwrap();
            source
                .register_domain_adapter(Arc::new(blueprint_editor::BlueprintProjectAdapter::new()))
                .unwrap();
            let revision = source.current_project_revision().unwrap();
            let created = pollster::block_on(source.accept_session_edit(
                cell_id::SystemIdGenerator.generate(),
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project {
                        id: source.manifest().project_id,
                    },
                    name: "Main".into(),
                    kind: db::AssetKind::Blueprint,
                },
                "Create formal test graph".into(),
                revision,
                source.edit_cursor().unwrap(),
            ))
            .unwrap();
            assert_eq!(created.status, ProjectSessionEditStatus::AcceptedInSession);
            let catalog = pollster::block_on(source.query_assets(
                cell_project::ProjectAssetQuery::new(source.manifest().project_id),
            ))
            .unwrap();
            Self {
                source,
                asset: catalog.assets[0].asset,
                directory,
            }
        }
        fn save_and_reopen(self) -> blueprint_editor::BlueprintProgramDocument {
            let cursor = self.source.edit_cursor().unwrap();
            let saved = pollster::block_on(self.source.save_all_session_edits(
                cell_id::SystemIdGenerator.generate(),
                "Publish extracted function".into(),
                self.source.current_project_revision().unwrap(),
                cursor,
            ))
            .unwrap();
            assert_eq!(
                saved.command.status,
                cell_project::ProjectCommandStatus::Applied,
                "{saved:?}"
            );
            assert_eq!(saved.saved_through, cursor);
            let project = self.source.manifest().project_id;
            drop(self.source);
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(self.directory.join("state"));
            provider
                .register_domain_adapters(vec![Arc::new(
                    blueprint_editor::BlueprintProjectAdapter::new(),
                )])
                .unwrap();
            let reopened = pollster::block_on(provider.open_project(
                cell_project::ProjectLocator::DesktopPath(self.directory.join("context.cell")),
                cell_project::ProjectAccessMode::ReadOnly,
            ))
            .unwrap();
            let author = pollster::block_on(reopened.read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project,
                    asset: self.asset,
                    expected_project_revision: reopened.current_project_revision().unwrap(),
                    max_bytes: 32 * 1024 * 1024,
                },
                Default::default(),
            ))
            .unwrap();
            drop(reopened);
            std::fs::remove_dir_all(self.directory).unwrap();
            blueprint_editor::decode_program(&author.document.bytes).unwrap()
        }
        fn read(
            &self,
        ) -> (
            BlueprintEditContext,
            BlueprintEditor,
            blueprint_editor::BlueprintProgramDocument,
        ) {
            let author = self
                .source
                .session_author_image(
                    self.source.manifest().project_id,
                    self.asset,
                    self.source.current_project_revision().unwrap(),
                    self.source.edit_cursor().unwrap(),
                    32 * 1024 * 1024,
                )
                .unwrap();
            let program = blueprint_editor::decode_program(
                author.document.bytes.materialize(32 * 1024 * 1024).unwrap(),
            )
            .unwrap();
            let definition = program.attachment.inline_definition().unwrap();
            let context = BlueprintEditContext {
                project: author.project,
                asset: self.asset,
                graph: GraphTarget::Definition {
                    definition: definition.id,
                    graph: program.main_graph,
                },
                project_revision: author.published_revision,
                document_revision: author.document.revision,
            };
            (
                context,
                BlueprintEditor::from_graph_data(definition.graph(program.main_graph).unwrap())
                    .unwrap(),
                program,
            )
        }
        fn apply(&self, action: blueprint_editor_frontend::blueprint_actions::BlueprintEditAction) {
            let (_, document, _) = self.read();
            let plan = BlueprintAuthorPlan::from_kind_for_graph(
                self.asset,
                action.context.graph,
                &document,
                action.kind,
            )
            .unwrap()
            .unwrap();
            let history = self.source.history_state().unwrap();
            let cursor = self.source.edit_cursor().unwrap();
            let prepared = pollster::block_on(self.source.prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                ProjectCommand::ApplySemanticAction {
                    asset: self.asset,
                    request: SemanticActionRequest {
                        request_id: cell_id::SystemIdGenerator.generate(),
                        target: plan.target,
                        operation: plan.operation.parse().unwrap(),
                        arguments: plan.arguments,
                        expected_revision: Some(action.context.document_revision),
                        dry_run: false,
                    },
                },
                "GUI organization intent".into(),
                action.context.project_revision,
                cursor,
            ))
            .unwrap();
            assert_eq!(self.source.edit_cursor().unwrap(), cursor);
            assert_eq!(self.source.history_state().unwrap(), history);
            let result =
                pollster::block_on(self.source.apply_prepared_session_edit(prepared)).unwrap();
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{result:?}"
            );
            assert_eq!(result.from, cursor);
            assert_eq!(result.to.seq, cursor.seq + 1);
            assert_eq!(result.history.undo_len, history.undo_len + 1);
        }
        fn kind(&self, kind: BlueprintEditKind) {
            let context = self.read().0;
            self.apply(
                blueprint_editor_frontend::blueprint_actions::BlueprintEditAction { context, kind },
            );
        }
        fn create(&self, at: Vec2) -> NodeId {
            let old = self
                .read()
                .1
                .nodes
                .into_iter()
                .map(|node| node.id)
                .collect::<Vec<_>>();
            self.kind(BlueprintEditKind::Create {
                template: NodeTemplate::PrintString,
                position: at,
            });
            self.read()
                .1
                .nodes
                .iter()
                .find(|node| !old.contains(&node.id))
                .unwrap()
                .id
        }
        fn history(&self, redo: bool) {
            let before = self.source.history_state().unwrap();
            let revision = self.source.current_project_revision().unwrap();
            let result = pollster::block_on(self.source.accept_session_edit(
                cell_id::SystemIdGenerator.generate(),
                if redo {
                    ProjectCommand::Redo
                } else {
                    ProjectCommand::Undo
                },
                "Formal history".into(),
                revision,
                self.source.edit_cursor().unwrap(),
            ))
            .unwrap();
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(
                result.history.undo_len,
                if redo {
                    before.undo_len + 1
                } else {
                    before.undo_len - 1
                }
            );
        }
    }

    #[test]
    fn gui_group_extract_and_scoped_layout_are_real_project_transactions() {
        let project = Project::new();
        let a = project.create(Vec2::new(40., 80.));
        let b = project.create(Vec2::new(420., 240.));
        let outside = project.create(Vec2::new(820., 480.));
        let graph = project.read().1;
        let begin = graph
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::BeginPlay)
            .unwrap()
            .id;
        for (from, to) in [(begin, a), (a, b), (b, outside)] {
            let graph = project.read().1;
            let from_node = graph.node(from).unwrap();
            let to_node = graph.node(to).unwrap();
            let from_index = (0..from_node.pin_count())
                .find(|index| {
                    from_node.pin(*index).is_some_and(|pin| {
                        pin.data_type == blueprint_editor::PinType::Flow
                            && pin.direction == blueprint_editor::PinDirection::Output
                    })
                })
                .unwrap();
            let to_index = (0..to_node.pin_count())
                .find(|index| {
                    to_node.pin(*index).is_some_and(|pin| {
                        pin.data_type == blueprint_editor::PinType::Flow
                            && pin.direction == blueprint_editor::PinDirection::Input
                    })
                })
                .unwrap();
            project.kind(BlueprintEditKind::Connect {
                from_node: from,
                from_pin: graph.node(from).unwrap().pin_id(from_index).unwrap(),
                to_node: to,
                to_pin: to_node.pin_id(to_index).unwrap(),
            });
        }
        let group = new_presentation_id();
        project.kind(BlueprintEditKind::Organize {
            operation: OrganizationOperation::Collapse {
                group: CollapsedGroup {
                    id: group,
                    title: "GroupedEffects".into(),
                    members: vec![a, b],
                    parent: None,
                    position: [40., 80.],
                    size: [240., 110.],
                },
            },
        });
        let (context, graph, _) = project.read();
        let before_layout = graph.to_graph_data().unwrap();
        let views = BlueprintViews::new();
        let graph = Arc::new(graph);
        views.sync_author_snapshot(graph.clone(), context, None, "formal source".into());
        views.set_edit_context(Some(context), false, false);
        let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
        scene.update(SIZE, Default::default());
        scene.render(SIZE);
        assert!(views.enter_organization_group(context, group));
        views.invalidate_changed_views(&mut scene);
        scene.update(SIZE, Default::default());
        scene.render(SIZE);
        // Open the node menu on the title, clear of Print String's inline text field.
        let title = graph.node(a).unwrap();
        let menu_point = graph_point(&views, title.position + Vec2::new(title.size.x * 0.5, 10.));
        let history = project.source.history_state().unwrap();
        assert!(click_menu(&views, &mut scene, menu_point, "预览整理整个图"));
        click(&views, &mut scene, "取消布局");
        assert!(views.take_edit_actions().is_empty());
        assert_eq!(project.source.history_state().unwrap(), history);
        assert!(click_menu(&views, &mut scene, menu_point, "预览整理整个图"));
        click(&views, &mut scene, "确认布局");
        let [action]: [_; 1] = views
            .take_edit_actions()
            .try_into()
            .expect("one layout command");
        project.apply(action);
        let after_layout = project.read().1.to_graph_data().unwrap();
        assert_eq!(
            after_layout.presentation.nodes[&outside],
            before_layout.presentation.nodes[&outside]
        );
        assert_eq!(
            after_layout.presentation.nodes[&begin],
            before_layout.presentation.nodes[&begin]
        );
        assert_eq!(after_layout.nodes, before_layout.nodes);
        assert_eq!(after_layout.connections, before_layout.connections);
        project.history(false);
        assert_eq!(project.read().1.to_graph_data().unwrap(), before_layout);
        project.history(true);
        let (context, graph, before_extract) = project.read();
        assert_eq!(graph.to_graph_data().unwrap(), after_layout);
        views.sync_author_snapshot(Arc::new(graph), context, None, "accepted layout".into());
        views.set_edit_context(Some(context), false, false);
        assert!(views.leave_organization_group(context));
        views.invalidate_changed_views(&mut scene);
        scene.update(SIZE, Default::default());
        scene.render(SIZE);
        assert!(click_menu(
            &views,
            &mut scene,
            grouped_card_center(&views),
            "抽取函数"
        ));
        let [action]: [_; 1] = views
            .take_edit_actions()
            .try_into()
            .expect("one extraction command");
        assert_eq!(action.context, context);
        assert!(
            matches!(&action.kind, BlueprintEditKind::ExtractFunction { nodes, .. } if nodes == &vec![a,b])
        );
        project.apply(action);
        let (_, caller, program) = project.read();
        let definition = program.attachment.inline_definition().unwrap();
        assert_eq!(definition.interfaces.len(), 1);
        assert_eq!(definition.graphs.len(), 2);
        assert!(caller.node(outside).is_some());
        assert!(caller.node(a).is_none() && caller.node(b).is_none());
        assert!(
            !caller
                .nodes
                .iter()
                .any(|node| matches!(node.property, NodeProperty::Float(_)))
        );
        project.history(false);
        assert_eq!(project.read().2, before_extract);
        project.history(true);
        assert_eq!(project.read().2, program);
        assert_eq!(project.save_and_reopen(), program);
    }
}
fn context() -> BlueprintEditContext {
    BlueprintEditContext {
        project: cell_id::SystemIdGenerator.generate(),
        asset: cell_id::SystemIdGenerator.generate(),
        graph: GraphTarget::Definition {
            definition: cell_id::SystemIdGenerator.generate(),
            graph: cell_id::SystemIdGenerator.generate(),
        },
        project_revision: cell_project::ProjectRevision::new(1),
        document_revision: 1,
    }
}
fn document() -> (BlueprintEditor, Vec<NodeId>) {
    let mut doc = BlueprintEditor::new();
    let a = doc.add_node(NodeTemplate::Float, Vec2::new(40., 80.));
    let b = doc.add_node(NodeTemplate::Add, Vec2::new(420., 240.));
    let c = doc.add_node(NodeTemplate::Float, Vec2::new(820., 480.));
    doc.connect(a, 0, b, 0).unwrap();
    (doc, vec![a, b, c])
}
fn fixture(
    doc: BlueprintEditor,
    selected: &[NodeId],
) -> (BlueprintViews, eui::UiScene, Arc<BlueprintEditor>) {
    let doc = Arc::new(doc);
    let views = BlueprintViews::new();
    let context = context();
    views.sync_author_snapshot(doc.clone(), context, selected.first().copied(), "QA".into());
    views.set_edit_context(Some(context), false, false);
    views.set_selections(selected, selected.first().copied());
    let mut scene = eui::UiScene::from_boxed(views.canvas_widget());
    scene.update(SIZE, Default::default());
    scene.render(SIZE);
    (views, scene, doc)
}
fn pointer(
    views: &BlueprintViews,
    scene: &mut eui::UiScene,
    point: Vec2,
    button: PointerButton,
    kind: PointerEventKind,
) {
    let frame = scene.update(
        SIZE,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: point,
                pressed: kind != PointerEventKind::Up,
                released: kind == PointerEventKind::Up,
            }),
            pointer_pressed: kind == PointerEventKind::Down && button == PointerButton::Primary,
            secondary_pointer_pressed: kind == PointerEventKind::Down
                && button == PointerButton::Secondary,
            secondary_pointer_released: kind == PointerEventKind::Up
                && button == PointerButton::Secondary,
            ..Default::default()
        },
    );
    for action in &frame.actions {
        views.handle_action(action);
    }
    views.invalidate_changed_views(scene);
}
fn control(widget: &dyn Widget, text: &str) -> Option<Rect> {
    if widget
        .as_any()
        .downcast_ref::<eui::Button>()
        .is_some_and(|button| button.label() == text)
        || widget.semantics().label.as_deref() == Some(text)
    {
        return Some(widget.bounds());
    }
    let mut result = None;
    widget.visit_children(&mut |child| {
        if result.is_none() {
            result = control(child, text);
        }
    });
    result
}
fn click_point(
    views: &BlueprintViews,
    scene: &mut eui::UiScene,
    point: Vec2,
    button: PointerButton,
) {
    pointer(views, scene, point, button, PointerEventKind::Down);
    pointer(views, scene, point, button, PointerEventKind::Up);
}

fn click(views: &BlueprintViews, scene: &mut eui::UiScene, text: &str) {
    views.invalidate_changed_views(scene);
    scene.render(SIZE);
    let bounds =
        control(scene.root(), text).unwrap_or_else(|| panic!("reachable retained control {text}"));
    click_point(
        views,
        scene,
        (bounds.min + bounds.max) * 0.5,
        PointerButton::Primary,
    );
}

fn menu_item(widget: &dyn Widget, label: &str) -> Option<(Rect, bool)> {
    if let Some(menu) = widget.as_any().downcast_ref::<eui::ContextMenu>()
        && menu.is_visible()
    {
        return menu.items().iter().enumerate().find_map(|(index, item)| {
            (item.label == label)
                .then(|| Some((menu.item_bounds(index)?, item.enabled)))
                .flatten()
        });
    }
    let mut result = None;
    widget.visit_children(&mut |child| {
        if result.is_none() {
            result = menu_item(child, label);
        }
    });
    result
}

fn click_menu(views: &BlueprintViews, scene: &mut eui::UiScene, target: Vec2, label: &str) -> bool {
    click_point(views, scene, target, PointerButton::Secondary);
    scene.render(SIZE);
    let (bounds, enabled) = menu_item(scene.root(), label).unwrap_or_else(|| {
        panic!(
            "reachable menu item {label} at {target:?}, geometry {:?}",
            views.canvas_geometry()
        )
    });
    click_point(
        views,
        scene,
        (bounds.min + bounds.max) * 0.5,
        PointerButton::Primary,
    );
    enabled
}

fn graph_point(views: &BlueprintViews, position: Vec2) -> Vec2 {
    let geometry = views.canvas_geometry().unwrap();
    geometry.origin + position * geometry.scale
}

fn node_center(views: &BlueprintViews, source: &BlueprintEditor, id: NodeId) -> Vec2 {
    let node = source.node(id).unwrap();
    let center = BlueprintPaint::value_rect(node, node.position, Vec2::ZERO, 1.)
        .map(|r| (r.min + r.max) * 0.5)
        .unwrap_or(node.position + node.size * 0.5);
    graph_point(views, center)
}

#[test]
fn actual_align_menu_queues_one_typed_operation_without_writing_author_data() {
    let (doc, nodes) = document();
    let before = doc.to_graph_data().unwrap();
    let (views, mut scene, source) = fixture(doc, &nodes);
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "左对齐"
    ));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::Align {
                nodes,
                alignment: Alignment::Left
            }
        }
    );
    assert_eq!(before.nodes.len(), 3);
}

#[test]
fn actual_layout_buttons_preview_cancel_and_confirm_one_command() {
    let (doc, nodes) = document();
    let (views, mut scene, source) = fixture(doc, &nodes);
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "预览整理选区"
    ));
    assert!(views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    click(&views, &mut scene, "取消布局");
    assert!(!views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "预览整理选区"
    ));
    click(&views, &mut scene, "确认布局");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(matches!(
        &edits[0].kind,
        BlueprintEditKind::Organize {
            operation: OrganizationOperation::AutoArrange { .. }
        }
    ));
}

#[test]
fn whole_graph_layout_public_preview_keeps_source_immutable_until_confirm() {
    let (doc, _) = document();
    let (views, _, source) = fixture(doc, &[]);
    let context = views.canvas_geometry().unwrap().context;
    let before = source.to_graph_data().unwrap();
    assert!(views.preview_auto_arrange(context, vec![], OrganizationAxis::Horizontal));
    assert!(views.take_edit_actions().is_empty());
    assert_eq!(source.to_graph_data().unwrap(), before);
    assert!(views.confirm_organization_preview());
    assert_eq!(views.take_edit_actions().len(), 1);
}

#[test]
fn actual_group_drag_uses_draft_then_one_move_many_for_real_members() {
    let (mut doc, nodes) = document();
    let id = new_presentation_id();
    apply_organization(
        &mut doc,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "unit".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    let (views, mut scene, source) = fixture(doc, &[]);
    let g = views.canvas_geometry().unwrap();
    let point = g.origin + Vec2::new(80., 120.) * g.scale;
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        &views,
        &mut scene,
        point + Vec2::new(60., 20.),
        PointerButton::Primary,
        PointerEventKind::Move,
    );
    assert!(views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    pointer(
        &views,
        &mut scene,
        point + Vec2::new(60., 20.),
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::MoveMany { positions } if positions.len() == 2)
    );
    assert_eq!(source.node(nodes[0]).unwrap().position, Vec2::new(40., 80.));
}

#[test]
fn actual_comment_drag_always_moves_members_without_a_toggle() {
    let (mut doc, nodes) = document();
    let id = new_presentation_id();
    apply_organization(
        &mut doc,
        &OrganizationOperation::PutComment {
            comment: CommentBox {
                id,
                title: "note".into(),
                position: [16., 36.],
                size: [400., 300.],
                color: [0.2, 0.4, 0.5, 0.2],
                members: nodes[..1].to_vec(),
            },
        },
    )
    .unwrap();
    let (views, mut scene, _) = fixture(doc, &[]);
    assert!(control(scene.root(), "注释带成员").is_none());
    scene.render(SIZE);
    let g = views.canvas_geometry().unwrap();
    let point = g.origin + Vec2::new(36., 46.) * g.scale;
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        &views,
        &mut scene,
        point + Vec2::new(40., 20.),
        PointerButton::Primary,
        PointerEventKind::Move,
    );
    assert!(views.take_edit_actions().is_empty());
    pointer(
        &views,
        &mut scene,
        point + Vec2::new(40., 20.),
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::Organize { operation: OrganizationOperation::TranslateComment { id: chosen, move_members: true, .. } } if *chosen == id)
    );
}

#[test]
fn actual_wire_double_click_adds_route_and_route_handle_drag_commits_once() {
    let (doc, _) = document();
    let (views, mut scene, source) = fixture(doc, &[]);
    let g = views.canvas_geometry().unwrap();
    let edge = source.connections[0];
    let from = source.node(edge.from_node).unwrap();
    let to = source.node(edge.to_node).unwrap();
    let a =
        BlueprintPaint::pin_screen_position(from, from.position, edge.from_pin, g.origin, g.scale)
            .unwrap();
    let b = BlueprintPaint::pin_screen_position(to, to.position, edge.to_pin, g.origin, g.scale)
        .unwrap();
    let path = BlueprintPaint::wire_points(a, b);
    let point = path[path.len() / 2];
    for _ in 0..2 {
        pointer(
            &views,
            &mut scene,
            point,
            PointerButton::Primary,
            PointerEventKind::Down,
        );
        pointer(
            &views,
            &mut scene,
            point,
            PointerButton::Primary,
            PointerEventKind::Up,
        );
    }
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutRoute { route },
    } = &edits[0].kind
    else {
        panic!("route operation required")
    };
    let mut author = (*source).clone();
    author.presentation.routes.insert(route.id, route.clone());
    let mut context = g.context;
    context.document_revision += 1;
    views.sync_author_snapshot(Arc::new(author), context, None, "QA".into());
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    let current = views.canvas_geometry().unwrap();
    let handle = current.origin + Vec2::new(route.points[0][0], route.points[0][1]) * current.scale;
    pointer(
        &views,
        &mut scene,
        handle,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        &views,
        &mut scene,
        handle + Vec2::new(30., 30.),
        PointerButton::Primary,
        PointerEventKind::Move,
    );
    assert!(views.take_edit_actions().is_empty());
    pointer(
        &views,
        &mut scene,
        handle + Vec2::new(30., 30.),
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    assert_eq!(views.take_edit_actions().len(), 1);
}

#[test]
fn actual_extraction_menu_emits_shared_contract() {
    let (doc, nodes) = document();
    let (views, mut scene, source) = fixture(doc, &nodes);
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "抽取函数"
    ));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::ExtractFunction { nodes: chosen, task: false, pure: false, .. } if chosen == &nodes)
    );
}

fn grouped_document() -> (
    BlueprintEditor,
    Vec<NodeId>,
    blueprint_editor::PresentationId,
) {
    let (mut doc, nodes) = document();
    let id = new_presentation_id();
    apply_organization(
        &mut doc,
        &OrganizationOperation::Collapse {
            group: CollapsedGroup {
                id,
                title: "Selected group".into(),
                members: nodes[..2].to_vec(),
                parent: None,
                position: [40., 80.],
                size: [240., 110.],
            },
        },
    )
    .unwrap();
    (doc, nodes, id)
}

fn grouped_card_center(views: &BlueprintViews) -> Vec2 {
    graph_point(views, Vec2::new(90., 110.))
}

#[test]
fn selected_group_extract_menu_uses_real_members_without_reselection() {
    let (doc, nodes, _) = grouped_document();
    let (views, mut scene, source) = fixture(doc, &[]);
    let before = source.to_graph_data().unwrap();
    assert!(click_menu(
        &views,
        &mut scene,
        grouped_card_center(&views),
        "抽取函数"
    ));
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    assert!(
        matches!(&edits[0].kind, BlueprintEditKind::ExtractFunction { nodes: selected, .. } if selected == &nodes[..2])
    );
    assert_eq!(source.to_graph_data().unwrap(), before);
}

#[test]
fn active_group_empty_selection_layout_has_draft_cancel_and_scoped_confirmation() {
    let (doc, nodes, group) = grouped_document();
    let (views, mut scene, source) = fixture(doc, &[]);
    let context = views.canvas_geometry().unwrap().context;
    assert!(views.enter_organization_group(context, group));
    views.invalidate_changed_views(&mut scene);
    scene.update(SIZE, Default::default());
    scene.render(SIZE);
    assert!(views.navigate_canvas(&mut scene, SIZE * 0.5, Vec2::new(26., 16.), 1.1, false));
    scene.update(SIZE, Default::default());
    scene.render(SIZE);
    let camera = views.canvas_geometry().unwrap();
    let before = source.to_graph_data().unwrap();
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "预览整理整个图"
    ));
    assert!(views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    scene.update(SIZE, Default::default());
    scene.render(SIZE);
    scene.request_focus(camera.widget);
    assert!(views.cancel_presented_layout(&mut scene));
    assert!(!views.cancel_presented_layout(&mut scene));
    scene.update(SIZE, Default::default());
    scene.render(SIZE);
    let restored = views.canvas_geometry().unwrap();
    assert_eq!(camera.origin, restored.origin);
    assert_eq!(camera.scale, restored.scale);
    assert!(!views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    assert!(click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "预览整理整个图"
    ));
    click(&views, &mut scene, "确认布局");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize { operation } = &edits[0].kind else {
        panic!("typed operation required")
    };
    assert!(
        matches!(operation, OrganizationOperation::AutoArrange { nodes: selected, .. } if selected == &nodes[..2])
    );
    let mut candidate = (*source).clone();
    apply_organization(&mut candidate, operation).unwrap();
    assert_eq!(
        candidate.node(nodes[2]).unwrap().position,
        source.node(nodes[2]).unwrap().position
    );
    assert_eq!(candidate.to_graph_data().unwrap().nodes, before.nodes);
    assert_eq!(candidate.connections, source.connections);
    assert_eq!(source.to_graph_data().unwrap(), before);
}

#[test]
fn group_layout_revision_change_and_leave_retire_old_preview() {
    let (doc, _, group) = grouped_document();
    let (views, mut scene, source) = fixture(doc, &[]);
    let context = views.canvas_geometry().unwrap().context;
    assert!(views.enter_organization_group(context, group));
    assert!(views.preview_auto_arrange(context, vec![], OrganizationAxis::Horizontal));
    assert!(views.leave_organization_group(context));
    assert!(!views.confirm_organization_preview());
    assert!(views.enter_organization_group(context, group));
    assert!(views.preview_auto_arrange(context, vec![], OrganizationAxis::Horizontal));
    let next = BlueprintEditContext {
        document_revision: context.document_revision + 1,
        ..context
    };
    views.sync_author_snapshot(source, next, None, "new author source".into());
    views.set_edit_context(Some(next), false, false);
    views.invalidate_changed_views(&mut scene);
    assert!(!views.confirm_organization_preview());
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn readonly_controls_cannot_queue_author_edits() {
    let (doc, nodes) = document();
    let (views, mut scene, source) = fixture(doc, &nodes);
    let context = views.canvas_geometry().unwrap().context;
    views.set_edit_context(Some(context), true, false);
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    assert!(!click_menu(
        &views,
        &mut scene,
        node_center(&views, &source, nodes[0]),
        "左对齐"
    ));
    assert!(views.take_edit_actions().is_empty());
}

#[test]
fn scalar_delivery_preserves_two_hundred_cached_nodes_and_wire_geometry() {
    let mut doc = BlueprintEditor::new();
    for i in 0..100 {
        let source = doc.add_node(
            NodeTemplate::Float,
            Vec2::new((i % 10) as f32 * 520., (i / 10) as f32 * 260.),
        );
        let target = doc.add_node(
            NodeTemplate::PrintString,
            Vec2::new((i % 10) as f32 * 520. + 260., (i / 10) as f32 * 260.),
        );
        doc.connect(source, 0, target, 1).unwrap();
    }
    let (views, mut scene, source) = fixture(doc, &[]);
    let before = views.canvas_cache_stats(&scene).unwrap();
    let mut updated = (*source).clone();
    updated.nodes[0].property = NodeProperty::Float(2.);
    let mut context = views.canvas_geometry().unwrap().context;
    context.document_revision += 1;
    views.sync_author_snapshot(Arc::new(updated), context, None, "QA".into());
    views.set_edit_context(Some(context), false, false);
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    let after = views.canvas_cache_stats(&scene).unwrap();
    assert_eq!(after.0 - before.0, 1);
    assert_eq!(after.1, before.1);
    assert_eq!(after.2, before.2);
}

#[test]
fn fifteen_hundred_node_viewport_culls_before_text_layout() {
    let mut doc = BlueprintEditor::new();
    let mut focus = None;
    for i in 0..1500 {
        let id = doc.add_node(NodeTemplate::Float, Vec2::new(40., i as f32 * 1000.));
        if i == 750 {
            focus = Some(id);
        }
    }
    let (views, mut scene, source) = fixture(doc, &[]);
    assert!(views.set_zoom_factor(1.));
    views.invalidate_changed_views(&mut scene);
    scene.render(SIZE);
    assert!(views.focus_node(&mut scene, focus.unwrap()));
    views.invalidate_changed_views(&mut scene);
    let mesh = scene.render(SIZE);
    assert!(
        mesh.glyphs.len() < 200,
        "viewport must not lay out all 1500 node labels"
    );
    let geometry = views.canvas_geometry().unwrap();
    let node = source.node(focus.unwrap()).unwrap();
    let center = geometry.origin + (node.position + node.size * 0.5) * geometry.scale;
    assert!(
        center.x >= geometry.bounds.min.x
            && center.x <= geometry.bounds.max.x
            && center.y >= geometry.bounds.min.y
            && center.y <= geometry.bounds.max.y
    );
}

#[test]
fn actual_named_tunnel_references_the_original_real_connection() {
    let (doc, _) = document();
    let (views, mut scene, source) = fixture(doc, &[]);
    let geometry = views.canvas_geometry().unwrap();
    let edge = source.connections[0];
    let from = source.node(edge.from_node).unwrap();
    let to = source.node(edge.to_node).unwrap();
    let a = BlueprintPaint::pin_screen_position(
        from,
        from.position,
        edge.from_pin,
        geometry.origin,
        geometry.scale,
    )
    .unwrap();
    let b = BlueprintPaint::pin_screen_position(
        to,
        to.position,
        edge.to_pin,
        geometry.origin,
        geometry.scale,
    )
    .unwrap();
    let path = BlueprintPaint::wire_points(a, b);
    let point = path[path.len() / 2];
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Down,
    );
    pointer(
        &views,
        &mut scene,
        point,
        PointerButton::Primary,
        PointerEventKind::Up,
    );
    assert!(click_menu(&views, &mut scene, point, "命名连线"));
    assert!(views.has_unconfirmed_draft(&scene));
    assert!(views.take_edit_actions().is_empty());
    properties::replace_field(&views, &mut scene, "", "Signal");
    click(&views, &mut scene, "确认属性");
    let edits = views.take_edit_actions();
    assert_eq!(edits.len(), 1);
    let BlueprintEditKind::Organize {
        operation: OrganizationOperation::PutRoute { route },
    } = &edits[0].kind
    else {
        panic!("named route required")
    };
    assert_eq!(route.name.as_deref(), Some("Signal"));
    assert_eq!(route.connection.from_node, edge.from_node);
    assert_eq!(route.connection.to_node, edge.to_node);
    assert_eq!(source.connections.len(), 1);
    assert_eq!(source.nodes.len(), 3);
}
