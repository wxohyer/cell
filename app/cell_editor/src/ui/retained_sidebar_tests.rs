//! Exercise the real sidebar path with a resident surface. Checking the author
//! snapshot alone would not detect a Retainer replaying the previous mesh.
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::hierarchy_views::HierarchyKind;
use crate::project_controller::ProjectAssetTemplate;
use crate::ui::blueprint_tests::{create_asset, open};
use math::Rect;

fn click(app: &mut CellEditor, rect: Rect) {
    assert!(
        rect.width() > 0. && rect.height() > 0.,
        "unarranged control: {rect:?}"
    );
    let mut input = UiInputCollector::default();
    input.pointer_moved((rect.min + rect.max) * 0.5);
    for pressed in [true, false] {
        if pressed {
            input.primary_pressed();
        } else {
            input.primary_released();
        }
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
    settle(app, None);
}

fn surface(app: &CellEditor, owner: WidgetId) -> &eui::UiSurfacePlan {
    let scene = app.declarative.runtime().scene();
    scene
        .surface_plans()
        .iter()
        .find(|plan| plan.owner == owner)
        .unwrap_or_else(|| panic!("sidebar not captured: {:?}", scene.surface_fallbacks()))
}

fn warm(app: &mut CellEditor, owner: WidgetId) -> u64 {
    app.declarative
        .runtime_mut()
        .scene_mut()
        .set_surface_cache_enabled(true);
    settle(app, None);
    let plan = surface(app, owner);
    let (image, generation) = (plan.image, plan.generation);
    assert!(
        app.declarative
            .runtime_mut()
            .scene_mut()
            .set_surface_ready(image, generation, true)
    );
    settle(app, None);
    let warm = surface(app, owner);
    assert!(
        warm.sampled,
        "expected a resident sidebar before interaction"
    );
    warm.generation
}

fn painted(app: &CellEditor, owner: WidgetId, before: u64, labels: &[Rect]) {
    let plan = surface(app, owner);
    assert!(
        plan.generation > before,
        "stale sidebar generation {before}"
    );
    assert!(
        plan.mesh.glyphs.iter().any(|glyph| {
            let local = (glyph.min + glyph.max) * 0.5;
            if local.x < glyph.clip_min.x
                || local.x > glyph.clip_max.x
                || local.y < glyph.clip_min.y
                || local.y > glyph.clip_max.y
            {
                return false;
            }
            let center = local + plan.rect.min;
            labels.iter().any(|rect| {
                center.x > rect.min.x
                    && center.x < rect.max.x
                    && center.y > rect.min.y
                    && center.y < rect.max.y
            })
        }),
        "no painted text in the new rows: {labels:?}"
    );
}

fn hierarchy_row(app: &CellEditor, kind: HierarchyKind, key: &str) -> Rect {
    let tree = app.hierarchy_views.tree_id(kind).unwrap();
    app.declarative
        .runtime()
        .scene()
        .with_widget(tree, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui::TreeView>()
                .unwrap()
                .row_bounds_for_key(key)
                .unwrap_or_else(|| panic!("missing {kind:?} row {key}"))
        })
        .unwrap()
}

fn inspector_rows(app: &mut CellEditor, blueprint: bool) -> Vec<Rect> {
    let (rows, label) = if blueprint {
        (
            app.inspector_host.blueprint.outputs_mut(),
            "blueprint-row-label",
        )
    } else {
        (app.inspector_host.ui.outputs_mut(), "ui-row-label")
    };
    let scene = app.declarative.runtime().scene();
    rows.into_iter()
        .filter_map(|row| scene.with_widget(row.id(label)?, |widget| widget.bounds()))
        .filter(|rect| rect.width() > 0. && rect.height() > 0.)
        .collect()
}

#[test]
fn blueprint_hierarchy_and_inspector_paint_new_node_without_tab_switch() {
    let (_temporary, mut app, _) = fixture();
    click_secondary_tab(&mut app, "properties");
    let (left, right) = (app.ids.primary_side_bar, app.ids.secondary_side_bar);
    let before = warm(&mut app, left);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::PrintString,
            position: Vec2::new(320., 100.),
        },
    });
    settle(&mut app, None);
    let id = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
        .expect("new PrintString node")
        .id;
    let row = hierarchy_row(&app, HierarchyKind::Blueprint, &id.to_string());
    painted(&app, left, before, &[row]);
    let deselect = app.project_controller.blueprint_select_node(None);
    settle(&mut app, Some(deselect));
    let before = warm(&mut app, right);
    click(&mut app, row);
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(id));
    let labels = inspector_rows(&mut app, true);
    painted(&app, right, before, &labels);
}

#[test]
fn clicking_an_already_selected_blueprint_node_reveals_covered_properties() {
    let (_temporary, mut app, _) = fixture();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::PrintString,
            position: Vec2::new(320., 100.),
        },
    });
    settle(&mut app, None);
    let (node, position) = {
        let snapshot = app.project_controller.blueprint_snapshot().unwrap();
        let node = snapshot.document.nodes.iter()
            .find(|node| node.template == blueprint_editor::NodeTemplate::PrintString)
            .unwrap();
        (node.id, node.position)
    };
    click_secondary_tab(&mut app, "debugger");
    // A background projection/explicit controller update doesn't claim the tab.
    let outcome = app.project_controller.blueprint_select_node(Some(node));
    settle(&mut app, Some(outcome));
    assert_eq!(active_key(&app), "debugger");
    let author_before = author_state(&app);
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let point = geometry.origin + (position + Vec2::new(32., 10.)) * geometry.scale;
    assert!(app.blueprint_views.canvas_hit(point).is_some());
    let right = app.ids.secondary_side_bar;
    let before = warm(&mut app, right);
    click(&mut app, Rect::from_center_size(point, Vec2::splat(2.)));
    assert_eq!(active_key(&app), "properties");
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(node));
    assert_eq!(author_state(&app), author_before);
    let labels = inspector_rows(&mut app, true);
    painted(&app, right, before, &labels);
}

#[test]
fn ui_inspector_paints_selected_widget_without_tab_switch() {
    let (_temporary, mut app, _) = fixture();
    let ui = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, ui);
    let root = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .root;
    let create = app
        .project_controller
        .ui_create_widget("Button", Some(root));
    settle(&mut app, Some(create));
    let id = app
        .project_controller
        .ui_snapshot()
        .unwrap()
        .document
        .as_ref()
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let clear = app.project_controller.ui_clear_selection();
    settle(&mut app, Some(clear));
    assert_eq!(active_key(&app), "properties");
    let right = app.ids.secondary_side_bar;
    let before = warm(&mut app, right);
    let node = app
        .author_views
        .observe_preview_automation()
        .unwrap()
        .nodes
        .into_iter()
        .find(|node| node.source == id)
        .expect("button in actual UI preview");
    let (canvas, pan, zoom) = app.author_views.preview_canvas_transform();
    let button = Rect::from_min_max(
        canvas.min + pan + node.bounds.min * zoom,
        canvas.min + pan + node.bounds.max * zoom,
    );
    assert!(
        app.author_views
            .canvas_point_available((button.min + button.max) * 0.5)
    );
    click(&mut app, button);
    assert_eq!(app.project_controller.ui_selected_node(), Some(id));
    let labels = inspector_rows(&mut app, false);
    painted(&app, right, before, &labels);
}

fn variable_control(app: &mut CellEditor, key: &str) -> WidgetId {
    app.variable_tree
        .as_mut()
        .unwrap()
        .outputs_mut()
        .into_iter()
        .find_map(|output| output.id(key))
        .unwrap_or_else(|| panic!("not mounted: {key}"))
}

#[test]
fn instance_variable_confirmation_paints_selected_grid_row_without_tab_switch() {
    let (_temporary, mut app, _) = fixture();
    assert_member_trees(&app);
    let right = app.ids.secondary_side_bar;
    let before = warm(&mut app, right);
    let grid = variable_control(&mut app, "member-grid");
    let add = variable_control(&mut app, "member-add");
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(add, |w| w.bounds())
        .unwrap();
    click(&mut app, bounds);
    for (key, value) in [("member-name", "Boost"), ("member-initial", "4")] {
        let target = variable_control(&mut app, key);
        app.declarative
            .runtime_mut()
            .perform_semantics_action_after_input(
                eui::SemanticsActionRequest {
                    target,
                    action: eui::SemanticsAction::SetValue(value.into()),
                },
                0,
            );
        settle(&mut app, None);
    }
    let apply = variable_control(&mut app, "member-apply");
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .with_widget(apply, |w| w.bounds())
        .unwrap();
    click(&mut app, bounds);
    await_accepted_declaration(&mut app);
    settle(&mut app, None);
    let definition = author_state(&app).definition.unwrap();
    assert!(definition.variables.iter().any(|v| v.name == "Boost"));
    assert_eq!(variable_control(&mut app, "member-grid"), grid);
    let row = app
        .declarative
        .runtime()
        .scene()
        .with_widget(grid, |widget| {
            let grid = widget.as_any().downcast_ref::<eui::TreeGrid>().unwrap();
            assert!(
                grid.paint_stats().visited_rows > 0,
                "TreeGrid paint was skipped"
            );
            grid.row_bounds(grid.selected().expect("accepted variable selected"))
                .unwrap()
        })
        .unwrap();
    painted(&app, right, before, &[row]);
}

#[test]
fn inline_member_creation_cancel_and_confirm_use_real_history_once() {
    use input::UiInputKey;
    for function in [false, true] {
        let (_temporary, mut app, asset) = fixture();
        // v3 routes Blueprint commands and Undo to the open document's history.
        // The project history in author_state tracks a different command stream.
        let session = app.project_controller.automation_session().unwrap();
        let documents = session.document_session().unwrap();
        let history = |app: &CellEditor| {
            assert_eq!(app.project_controller.active_document().unwrap().0, asset);
            let document = documents.current_open_document(asset).unwrap();
            documents.document_history(document.baseline).unwrap()
        };
        let initial_history = history(&app);
        assert_member_trees(&app);
        let control = |app: &mut CellEditor, key: &str| {
            if function {
                app.function_tree
                    .as_mut()
                    .unwrap()
                    .outputs_mut()
                    .into_iter()
                    .find_map(|output| output.id(key))
                    .unwrap()
            } else {
                variable_control(app, key)
            }
        };
        let before = author_state(&app);
        let mut input = UiInputCollector::default();
        let frame = |app: &mut CellEditor, input: &mut UiInputCollector| {
            let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            app.process_frame(frame, SIZE);
        };
        for cancel in [true, false] {
            let add = control(
                &mut app,
                if function {
                    "function-add"
                } else {
                    "member-add"
                },
            );
            let rect = app
                .declarative
                .runtime()
                .scene()
                .with_widget(add, |w| w.bounds())
                .unwrap();
            click(&mut app, rect);
            let name = control(&mut app, "member-name");
            let scene = app.declarative.runtime().scene();
            assert_eq!(scene.focused_widget(), Some(name));
            assert_eq!(scene.navigation_modal_scope(), None);
            input.insert_text("InlineCounter");
            frame(&mut app, &mut input);
            assert_eq!(
                app.declarative
                    .runtime()
                    .scene()
                    .with_widget(name, |w| w
                        .as_any()
                        .downcast_ref::<eui::TextInput>()
                        .unwrap()
                        .text()
                        .to_owned())
                    .unwrap(),
                "InlineCounter"
            );
            assert_eq!(author_state(&app), before);
            assert_eq!(history(&app), initial_history);
            let key = if cancel {
                UiInputKey::Escape
            } else {
                UiInputKey::Enter
            };
            input.key_input(key.clone(), true, false);
            input.key_input(key, false, false);
            frame(&mut app, &mut input);
            if cancel {
                settle(&mut app, None);
                assert_eq!(author_state(&app), before);
                assert_eq!(history(&app), initial_history);
                assert!(app.blueprint_member_submission.is_none());
            }
        }
        await_accepted_declaration(&mut app);
        settle(&mut app, None);
        let after = author_state(&app);
        assert_eq!(after.history, before.history);
        assert_eq!(history(&app).undo_len, initial_history.undo_len + 1);
        assert!(app.project_controller.can_undo());
        assert_eq!(after.document_revision, before.document_revision + 1);
        let definition = after.definition.unwrap();
        if function {
            assert!(
                definition
                    .interfaces
                    .iter()
                    .any(|item| item.name == "InlineCounter")
            );
        } else {
            assert!(
                definition
                    .variables
                    .iter()
                    .any(|item| item.name == "InlineCounter")
            );
        }
        app.handle_blueprint_command("blueprint-undo");
        settle(&mut app, None);
        let undone = author_state(&app);
        assert_eq!(history(&app).undo_len, initial_history.undo_len);
        assert_eq!(history(&app).redo_len, 1);
        assert!(app.project_controller.can_redo());
        assert_eq!(undone.definition, before.definition);
    }
}

#[test]
fn variable_navigation_round_trip_keeps_sidebar_and_author_state() {
    use blueprint_editor::{NodeTemplate, behavior::member_ref};
    let (_temporary, mut app, asset) = fixture();
    open_from_menu(&mut app, VARIABLES);
    for (key, value) in [("member-name", "Counter"), ("member-initial", "42")] {
        declaration_action(
            &mut app,
            VARIABLES,
            key,
            UiActionKind::ValueChanged,
            UiActionValue::Text(value.into()),
        );
    }
    declaration_action(
        &mut app,
        VARIABLES,
        "member-apply",
        UiActionKind::Activated,
        UiActionValue::None,
    );
    await_accepted_declaration(&mut app);
    let definition = author_state(&app).definition.unwrap();
    let id = definition
        .variables
        .iter()
        .find(|v| v.name == "Counter")
        .unwrap()
        .id;
    let variable = member_ref(asset.into_raw(), definition.id, "variables", id);
    for (template, x) in [
        (NodeTemplate::GetVariable, 200.),
        (NodeTemplate::SetVariable, 440.),
    ] {
        app.apply_blueprint_action(BlueprintEditAction {
            context: app.project_controller.blueprint_edit_context().unwrap(),
            kind: BlueprintEditKind::CreateVariableAccess {
                template,
                variable: variable.clone(),
                position: Vec2::new(x, 250.),
            },
        });
        settle(&mut app, None);
    }
    let before = author_state(&app);
    let document = &app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document;
    let get = document
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::GetVariable)
        .unwrap();
    let set = document
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::SetVariable)
        .unwrap()
        .id;
    let geometry = app.blueprint_views.canvas_geometry().unwrap();
    let point =
        geometry.origin + (get.position + Vec2::new(get.size.x - 40., 14.)) * geometry.scale;
    let get = get.id;
    assert!(app.blueprint_views.canvas_hit(point).is_some());
    let mut input = UiInputCollector::default();
    input.pointer_moved(point);
    for pressed in [true, false, true, false] {
        if pressed {
            input.primary_pressed();
        } else {
            input.primary_released();
        }
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
    settle(&mut app, None);
    assert_eq!(app.project_controller.blueprint_selected_node(), Some(get));
    assert_eq!(active_key(&app), MEMBERS);
    for expected in [set, get] {
        let references = variable_control(&mut app, "member-references");
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .with_widget(references, |w| w.bounds())
            .unwrap();
        click(&mut app, bounds);
        assert_eq!(
            app.project_controller.blueprint_selected_node(),
            Some(expected)
        );
        assert_eq!(active_key(&app), MEMBERS);
        assert_eq!(author_state(&app), before);
    }
}
