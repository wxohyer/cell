//! Production CellEditor workbench and graph debugger on a private native project.
#![cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]

use cell_editor::CellEditor;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectCreateRequest, ProjectCreationTemplate,
    ProjectDocumentInitialState, ProjectLifecycleCommands, ProjectLocator, ProjectTemplateAsset,
};
use eui::{SemanticsAction, SemanticsActionRequest, SemanticsNode, SemanticsRole, Widget};
use eui_components::{SideBarHost, Workbench};
use eui_winit::EuiApplication;
use input::{UiInputCollector, UiInputKey, UiModifiers};
use math::Vec2;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIZE: Vec2 = Vec2::new(1440., 1000.);
const CHILD: &str = "CELL_MEMBER_PANELS_TEST_CHILD";
const PROFILE: &str = "cell.qa.blueprint-member-panels.v1";

#[path = "blueprint_member_panels/flows.rs"]
mod flows;

#[test]
fn blueprint_member_panels_use_the_production_workbench() {
    if std::env::var_os(CHILD).is_some() {
        check_workbench();
        return;
    }

    run_project(
        "blueprint_member_panels_use_the_production_workbench",
        variable_trial,
    );
}

fn run_project(test: &str, build: impl FnOnce(&[u8]) -> Vec<u8>) {
    let temporary = tempfile::tempdir().unwrap();
    let project = temporary.path().join("Panels.cell");
    let user_state = temporary.path().join("user-state");
    let provider = DesktopProjectStoreProvider::with_user_state_root(&user_state);
    cell_editor::session_api::configure_product_provider(&provider).unwrap();
    let asset = SystemIdGenerator.generate();
    let path = db::AssetPath::new("QA.bp").unwrap();
    let template = blueprint_editor::BlueprintCreationTemplate::new(
        PROFILE,
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: path.clone(),
            display_name: "QA".into(),
        }],
    )
    .unwrap();
    let session = pollster::block_on(
        ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
            ProjectCreateRequest {
                name: "Panels".into(),
                locator: Some(ProjectLocator::DesktopPath(project.clone())),
            },
            ProjectDocumentInitialState {
                main: Some(asset),
                assets: vec![db::AssetImport {
                    id: asset,
                    kind: db::AssetKind::Blueprint,
                    path,
                    display_name: "QA".into(),
                    tags: Default::default(),
                    message: "Blueprint panels".into(),
                    bytes: build(&template.create_document(0, asset).unwrap()),
                }],
            },
        ),
    )
    .unwrap();
    drop(session);
    drop(provider);

    // Editor startup reads its documented environment. Give only the child
    // these values so the test process never mutates shared process state.
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env(CHILD, "1")
        .env("CELL_PROJECT_PATH", project)
        .env("CELL_PROJECT_ACCESS", "writable")
        .env("CELL_USER_DATA_PATH", user_state)
        .output()
        .unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// Keep a real instance alive after the Ready invocation returns.
fn variable_trial(bytes: &[u8]) -> Vec<u8> {
    use blueprint_editor::{
        AuthorValue, ConnectionData, NodeData, NodeProperty, NodeTemplate, PinType,
        VariableDeclaration, author_signature, decode_program, encode_program,
    };
    let mut doc = decode_program(bytes).unwrap();
    let graph = doc.main_graph;
    let definition = doc.attachment.inline_definition_mut().unwrap();
    let variable = SystemIdGenerator.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "Counter".into(),
        data_type: PinType::Integer,
        default: AuthorValue::Integer(0),
    });
    let setter = SystemIdGenerator.generate();
    let source = SystemIdGenerator.generate();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let mut number = NodeData::new(source, NodeTemplate::Integer);
    number.property = NodeProperty::Integer(7);
    data.push_node(number, [60., 240.]);
    data.push_node(
        NodeData::new(setter, NodeTemplate::SetVariable),
        [330., 60.],
    );
    author_signature::configure_nodes(
        definition,
        &[(graph, setter, NodeProperty::Variable(Some(variable)))],
        &blueprint::builtin_operation_specs(),
    )
    .unwrap();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    let set = data.nodes.iter().find(|n| n.id == setter).unwrap();
    for (template, pin) in [
        (NodeTemplate::BeginPlay, 0),
        (
            NodeTemplate::Integer,
            set.dynamic_pins
                .iter()
                .position(|p| p.id == "value")
                .unwrap(),
        ),
    ] {
        let from = data.nodes.iter().find(|n| n.template == template).unwrap();
        data.connections.push(ConnectionData {
            from_node: from.id,
            from_pin: from.pins[0],
            to_node: setter,
            to_pin: set.pins[pin],
        });
    }
    encode_program(&doc).unwrap()
}

fn open_blueprint() -> (CellEditor, UiInputCollector) {
    let mut app = CellEditor::new();
    app.set_host_waker(Arc::new(|| {}));
    let mut input = UiInputCollector::default();
    wait_for(&mut app, &mut input, "project browser asset", |app| {
        asset(app).is_some()
    });
    let target = asset(&app).unwrap().id;
    app.perform_accessibility_action_after_input(
        SemanticsActionRequest {
            target,
            action: SemanticsAction::Activate,
        },
        0,
    );
    wait_for(
        &mut app,
        &mut input,
        "Blueprint editor and right-hand views",
        |app| {
            secondary(app, |side| side.active_key() == Some("blueprint-variables"))
                && control(app, "调试当前图").is_some_and(|node| node.enabled)
        },
    );
    (app, input)
}

fn check_workbench() {
    let (mut app, mut input) = open_blueprint();
    secondary(&app, |side| {
        let key = "blueprint-variables";
        assert_eq!(side.view_keys(key).unwrap(), [key, "blueprint-functions"]);
        let variables = side.view_content_bounds(key, key).unwrap();
        let functions = side
            .view_content_bounds(key, "blueprint-functions")
            .unwrap();
        assert!(variables.height() > 0. && functions.height() > 0.);
        assert!(variables.max.y <= functions.min.y);
    });

    check_variable_tree(&mut app, &mut input);
    check_function_tree(&mut app, &mut input);
    check_variable_drop(&mut app, &mut input, "Rotation");

    for (command, key) in [
        ("view.blueprint-variables", "variable-declarations"),
        ("view.blueprint-functions", "function-declarations"),
    ] {
        assert!(app.handle_native_menu_command(command));
        wait_for(&mut app, &mut input, key, |app| {
            secondary(app, |side| side.active_key() == Some(key))
        });
    }

    click(&mut app, &mut input, "调试");
    wait_for(&mut app, &mut input, "offline debugger", |app| {
        secondary(app, |side| side.active_key() == Some("debugger"))
            && label(app, "未运行").is_some()
    });
    let stack = control(&app, "堆栈").expect("offline stack tab");
    for name in ["变量", "监视", "堆栈", "断点", "现场"] {
        let tab = find_semantic(&app, |node| {
            node.owner == stack.owner
                && node.semantics.role == SemanticsRole::Tab
                && node.semantics.label.as_deref() == Some(name)
        })
        .unwrap_or_else(|| panic!("missing debugger tab {name}"));
        assert_eq!(tab.semantics.selected, Some(name == "变量"), "{name}");
    }

    click(&mut app, &mut input, "调试当前图");
    wait_for(&mut app, &mut input, "real graph debug pause", |app| {
        control(app, "步过").is_some_and(|node| node.enabled)
            && secondary(app, |side| side.active_key() == Some("debugger"))
    });
    click(&mut app, &mut input, "步过");
    let counter = |app: &CellEditor, value: &str| {
        find_semantic(app, |node| {
            node.semantics.role == SemanticsRole::TreeItem
                && node.semantics.label.as_deref() == Some("Counter")
                && node
                    .semantics
                    .value
                    .as_ref()
                    .is_some_and(|v| v.ends_with(value))
        })
        .is_some()
    };
    wait_for(&mut app, &mut input, "before Set", |app| {
        counter(app, "当前值: 0") && control(app, "步过").is_some_and(|n| n.enabled)
    });
    click(&mut app, &mut input, "继续运行");
    wait_for(
        &mut app,
        &mut input,
        "Set completed and the instance still shows its changed value",
        |app| {
            control(app, "步过").is_some_and(|node| !node.enabled) && counter(app, "当前值: 0 → 7")
        },
    );
}

fn frame(app: &mut CellEditor, input: &mut UiInputCollector) {
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    app.observe_host_frame(Default::default());
}

fn wait_for(
    app: &mut CellEditor,
    input: &mut UiInputCollector,
    description: &str,
    predicate: impl Fn(&CellEditor) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        app.service_host_work();
        frame(app, input);
        if predicate(app) {
            return;
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out waiting for {description}\n{}",
                visible_labels(app)
            );
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

// Each member debug fixture performs one edit before launching the graph.
fn document_recovery_synced(app: &CellEditor) -> bool {
    visible_labels(app).starts_with("Workbench 文档恢复已同步 · ")
}

fn undo_node_edit(app: &mut CellEditor, input: &mut UiInputCollector) {
    // The hierarchy can reflect Accepted before the history command is available.
    wait_for(app, input, "node history ready", |app| {
        app.native_menu_groups()
            .into_iter()
            .flat_map(|group| group.items)
            .find(|item| item.command == "edit.undo")
            .map_or_else(|| document_recovery_synced(app), |item| item.enabled)
    });
    assert!(app.handle_native_menu_command("edit.undo"));
}

fn click(app: &mut CellEditor, input: &mut UiInputCollector, name: &str) {
    let node = control(app, name)
        .unwrap_or_else(|| panic!("missing control {name}\n{}", visible_labels(app)));
    assert!(node.enabled, "disabled control {name}");
    input.pointer_moved((node.bounds.min + node.bounds.max) * 0.5);
    input.primary_pressed();
    frame(app, input);
    input.primary_released();
    frame(app, input);
}

fn asset(app: &CellEditor) -> Option<SemanticsNode> {
    find_semantic(app, |node| {
        node.semantics.role == SemanticsRole::ListItem
            && matches!(node.semantics.label.as_deref(), Some("QA" | "QA.bp"))
    })
}

fn label(app: &CellEditor, name: &str) -> Option<SemanticsNode> {
    find_semantic(app, |node| node.semantics.label.as_deref() == Some(name))
}

fn control(app: &CellEditor, name: &str) -> Option<SemanticsNode> {
    find_semantic(app, |node| {
        node.semantics.label.as_deref() == Some(name)
            && matches!(
                node.semantics.role,
                SemanticsRole::Button | SemanticsRole::Tab | SemanticsRole::MenuItem
            )
    })
}

fn find_semantic(
    app: &CellEditor,
    predicate: impl Fn(&SemanticsNode) -> bool,
) -> Option<SemanticsNode> {
    fn visit(
        node: SemanticsNode,
        predicate: &impl Fn(&SemanticsNode) -> bool,
    ) -> Option<SemanticsNode> {
        if node.bounds.width() > 0. && node.bounds.height() > 0. && predicate(&node) {
            return Some(node);
        }
        node.children
            .into_iter()
            .find_map(|child| visit(child, predicate))
    }
    visit(app.accessibility_tree()?, &predicate)
}

fn secondary<T>(app: &CellEditor, read: impl FnOnce(&SideBarHost) -> T) -> T {
    fn find_workbench(widget: &dyn Widget) -> Option<eui::WidgetId> {
        if widget.as_any().is::<Workbench>() {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find_workbench(child);
            }
        });
        found
    }
    let scene = app.runtime().scene();
    let id = find_workbench(scene.root()).expect("production Workbench");
    scene
        .with_widget(id, |widget| {
            let workbench = widget.as_any().downcast_ref::<Workbench>().unwrap();
            let sidebar = workbench
                .secondary_side_bar()
                .as_any()
                .downcast_ref::<SideBarHost>()
                .unwrap();
            read(sidebar)
        })
        .unwrap()
}

fn visible_labels(app: &CellEditor) -> String {
    fn collect(node: &SemanticsNode, labels: &mut Vec<String>) {
        if let Some(label) = &node.semantics.label {
            labels.push(format!(
                "{:?} {label} {:?} [{}]",
                node.semantics.role, node.semantics.value, node.enabled
            ));
        }
        for child in &node.children {
            collect(child, labels);
        }
    }
    fn status(widget: &dyn Widget, labels: &mut Vec<String>) {
        if let Some(workbench) = widget.as_any().downcast_ref::<Workbench>() {
            labels.push(format!("Workbench {}", workbench.chrome().status_left));
        }
        widget.visit_all_children(&mut |child| status(child, labels));
    }
    let mut labels = vec![];
    status(app.runtime().scene().root(), &mut labels);
    if let Some(root) = app.accessibility_tree() {
        collect(&root, &mut labels);
    }
    labels.join(" | ")
}

fn check_variable_tree(app: &mut CellEditor, input: &mut UiInputCollector) {
    fn field(app: &CellEditor, name: &str) -> Option<SemanticsNode> {
        find_semantic(app, |node| {
            if name == "类型" {
                node.semantics.role == SemanticsRole::ComboBox
                    && app.runtime().scene().with_widget(node.id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::Select>()
                            .is_some_and(|select| {
                                select
                                    .options()
                                    .iter()
                                    .any(|option| option.label() == "Vector3")
                            })
                    }) == Some(true)
            } else {
                node.semantics.role == SemanticsRole::TextInput
                    && node.semantics.label.as_deref() == Some(name)
            }
        })
    }
    fn set(app: &mut CellEditor, input: &mut UiInputCollector, name: &str, value: &str) {
        wait_for(app, input, name, |app| {
            field(app, name).is_some_and(|node| node.enabled && !node.semantics.read_only)
        });
        let target = field(app, name).unwrap().id;
        // Select's accessibility value is its stable option key, not its label.
        let key = if name == "类型" {
            app.runtime()
                .scene()
                .with_widget(target, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .options()
                        .iter()
                        .find(|option| option.label() == value)
                        .expect("available variable type")
                        .value()
                        .to_owned()
                })
                .unwrap()
        } else {
            value.to_owned()
        };
        app.perform_accessibility_action_after_input(
            SemanticsActionRequest {
                target,
                action: SemanticsAction::SetValue(key),
            },
            0,
        );
        wait_for(app, input, name, |app| {
            field(app, name).is_some_and(|node| node.semantics.value.as_deref() == Some(value))
        });
    }
    fn row(app: &CellEditor, name: &str) -> Option<SemanticsNode> {
        find_semantic(app, |node| {
            node.semantics.role == SemanticsRole::TreeItem
                && node.semantics.label.as_deref() == Some(name)
                && node
                    .semantics
                    .value
                    .as_deref()
                    .is_some_and(|value| value.contains("类型: Vector3"))
        })
    }
    for create in ["新建变量", "新建局部变量"] {
        let ready = |app: &CellEditor| control(app, create).is_some_and(|node| node.enabled);
        wait_for(app, input, "variable commands ready", ready);
        click(app, input, create);
        set(app, input, "变量名", "Position");
        set(app, input, "类型", "Vector3");
        set(app, input, "默认值", "1, 2, 3");
        click(app, input, "创建");
        wait_for(app, input, "accepted Vector3 default", |app| {
            ready(app)
                && row(app, "Position").is_some_and(|node| {
                    node.semantics
                        .value
                        .unwrap_or_default()
                        .contains("默认值: (1, 2, 3)")
                })
        });
        let target = row(app, "Position").unwrap().id;
        app.perform_accessibility_action_after_input(
            SemanticsActionRequest {
                target,
                action: SemanticsAction::Activate,
            },
            0,
        );
        set(app, input, "变量名", "Offset");
        set(app, input, "默认值", "4, 5, 6");
        click(app, input, "确认");
        wait_for(app, input, "rename preserved variable identity", |app| {
            row(app, "Position").is_none()
                && row(app, "Offset").is_some_and(|node| {
                    node.id == target
                        && node
                            .semantics
                            .value
                            .unwrap_or_default()
                            .contains("默认值: (4, 5, 6)")
                })
                && control(app, "删除选中变量").is_some_and(|node| node.enabled)
        });
        if create == "新建局部变量" {
            check_variable_drop(app, input, "Offset");
            wait_for(app, input, "local row is editable after undo", |app| {
                control(app, "删除选中变量").is_some_and(|node| node.enabled)
            });
        }
        click(app, input, "删除选中变量");
        wait_for(app, input, "delete confirmation", |app| {
            control(app, "确认删除").is_some_and(|node| node.enabled)
        });
        click(app, input, "取消");
        wait_for(app, input, "cancel kept variable", |app| {
            row(app, "Offset").is_some_and(|node| node.id == target)
                && control(app, "确认删除").is_none()
        });
        click(app, input, "删除选中变量");
        wait_for(app, input, "delete re-confirmation", |app| {
            control(app, "确认删除").is_some_and(|node| node.enabled)
        });
        click(app, input, "确认删除");
        wait_for(app, input, "accepted variable deletion", |app| {
            ready(app)
                && row(app, "Offset").is_none()
                && control(app, "确认删除").is_none()
                && control(app, "删除选中变量").is_some_and(|node| !node.enabled)
        });
    }
    let ready = |app: &CellEditor| control(app, "新建变量").is_some_and(|node| node.enabled);
    // The document template supplies this nominal structure. Exercise the real
    // type picker and verify the accepted default uses the W component.
    click(app, input, "新建变量");
    set(app, input, "变量名", "Rotation");
    set(app, input, "类型", "Quaternion");
    click(app, input, "创建");
    wait_for(app, input, "accepted identity quaternion", |app| {
        ready(app)
            && find_semantic(app, |node| {
                node.semantics.role == SemanticsRole::TreeItem
                    && node.semantics.label.as_deref() == Some("Rotation")
                    && node.semantics.value.as_deref().is_some_and(|value| {
                        value.contains("类型: Quaternion") && value.contains("(0, 0, 0, 1)")
                    })
            })
            .is_some()
    });
}

fn tree_rows(app: &CellEditor, label: &str) -> Vec<SemanticsNode> {
    let mut items = Vec::new();
    let mut nodes: Vec<_> = app.accessibility_tree().into_iter().collect();
    while let Some(mut node) = nodes.pop() {
        nodes.append(&mut node.children);
        if node.semantics.role == SemanticsRole::TreeItem
            && node.semantics.label.as_deref() == Some(label)
        {
            items.push(node);
        }
    }
    items
}
fn select_tree_row(app: &mut CellEditor, input: &mut UiInputCollector, name: &str) {
    let row = tree_rows(app, name).pop().unwrap();
    input.pointer_moved((row.bounds.min + row.bounds.max) * 0.5);
    input.primary_pressed();
    frame(app, input);
    input.primary_released();
    frame(app, input);
}

fn check_variable_drop(app: &mut CellEditor, input: &mut UiInputCollector, variable: &str) {
    fn row(app: &CellEditor, name: &str) -> Option<SemanticsNode> {
        find_semantic(app, |node| {
            node.semantics.role == SemanticsRole::TreeItem
                && node.semantics.label.as_deref() == Some(name)
        })
    }
    fn drag(
        app: &mut CellEditor,
        input: &mut UiInputCollector,
        variable: &str,
        target: Vec2,
        modifiers: UiModifiers,
    ) {
        let bounds = row(app, variable).expect("variable row").bounds;
        let from = Vec2::new(bounds.min.x + 52., (bounds.min.y + bounds.max.y) * 0.5);
        input.modifiers_input(modifiers);
        input.pointer_moved(from);
        input.primary_pressed();
        frame(app, input);
        input.pointer_moved((from + target) * 0.5);
        frame(app, input);
        input.pointer_moved(target);
        frame(app, input);
        input.primary_released();
        frame(app, input);
        input.modifiers_input(Default::default());
        frame(app, input);
    }
    let get = format!("Get {variable}");
    let set = format!("Set {variable}");
    let ready = |app: &CellEditor| control(app, "新建变量").is_some_and(|node| node.enabled);
    let clear = |app: &CellEditor| {
        ready(app)
            && control(app, get.as_str()).is_none()
            && row(app, get.as_str()).is_none()
            && row(app, set.as_str()).is_none()
            && row(app, variable).is_some()
    };
    wait_for(app, input, "ready to drag", clear);
    drag(
        app,
        input,
        variable,
        Vec2::new(180., 315.),
        UiModifiers::default(),
    );
    assert!(clear(app), "drop outside the canvas must cancel");
    let canvas = Vec2::new(695., 315.);
    drag(app, input, variable, canvas, UiModifiers::default());
    let menu = |app: &CellEditor| {
        control(app, get.as_str()).is_some_and(|node| node.enabled)
            && control(app, set.as_str()).is_some_and(|node| node.enabled)
    };
    wait_for(app, input, "variable access menu", menu);
    input.key_input(UiInputKey::Escape, true, false);
    input.key_input(UiInputKey::Escape, false, false);
    wait_for(app, input, "dismiss variable access menu", clear);

    for (name, modifiers) in [
        (get.as_str(), UiModifiers::default()),
        (
            set.as_str(),
            UiModifiers {
                alt: true,
                ..Default::default()
            },
        ),
        (
            get.as_str(),
            UiModifiers {
                control: true,
                ..Default::default()
            },
        ),
    ] {
        drag(app, input, variable, canvas, modifiers);
        if modifiers == UiModifiers::default() {
            wait_for(app, input, "reopen variable access menu", menu);
            click(app, input, name);
        }
        wait_for(app, input, name, |app| {
            ready(app)
                && row(app, name).is_some()
                && control(app, "撤销").is_some_and(|node| node.enabled)
        });
        if modifiers.control {
            select_tree_row(app, input, name);
            assert!(app.handle_native_menu_command("edit.duplicate"));
            wait_for(app, input, "two bound Get nodes", |app| {
                tree_rows(app, name).len() == 2
                    && control(app, "撤销").is_some_and(|node| node.enabled)
            });
            undo_node_edit(app, input);
            wait_for(app, input, "undo only the duplicate", |app| {
                tree_rows(app, name).len() == 1
            });
            // Selecting a node in the hierarchy opens its inspector.
            if control(app, "新建变量").is_none() {
                click(app, input, "变量");
            }
            wait_for(app, input, "variable panel restored", ready);
        }
        click(app, input, "撤销");
        wait_for(app, input, "one Undo removes only the new node", clear);
    }
}

fn apply_function_action(
    app: &mut CellEditor,
    input: &mut UiInputCollector,
    node: SemanticsNode,
    action: SemanticsAction,
) {
    assert!(
        node.enabled,
        "disabled function control: {}",
        visible_labels(app)
    );
    app.perform_accessibility_action_after_input(
        SemanticsActionRequest {
            target: node.id,
            action,
        },
        0,
    );
    frame(app, input);
}

fn edit_function_text(
    app: &mut CellEditor,
    input: &mut UiInputCollector,
    initial: &str,
    text: &str,
) {
    let field = find_semantic(app, |node| {
        node.semantics.role == SemanticsRole::TextInput
            && !node.semantics.read_only
            && node.semantics.value.as_deref() == Some(initial)
            && (!initial.is_empty()
                || matches!(node.semantics.label.as_deref(), Some("函数名" | "名称")))
    })
    .unwrap_or_else(|| {
        panic!(
            "missing editable function field {initial:?}: {}",
            visible_labels(app)
        )
    });
    apply_function_action(app, input, field, SemanticsAction::SetValue(text.into()));
}

fn declaration_row(app: &CellEditor, name: &str, kind: &str) -> Option<SemanticsNode> {
    let expected = format!("类型: {kind}");
    find_semantic(app, |node| {
        node.semantics.role == SemanticsRole::TreeItem
            && node.semantics.label.as_deref() == Some(name)
            && node.semantics.value.as_deref() == Some(expected.as_str())
    })
}

fn function_row(app: &CellEditor, name: &str, kind: &str) -> bool {
    declaration_row(app, name, kind).is_some()
}

fn check_function_tree(app: &mut CellEditor, input: &mut UiInputCollector) {
    let editable = |app: &CellEditor| control(app, "编辑函数").is_some_and(|node| node.enabled);
    wait_for(app, input, "create function capability", |app| {
        control(app, "新建函数").is_some_and(|node| node.enabled)
    });
    click(app, input, "新建函数");
    wait_for(app, input, "new function form", |app| {
        control(app, "创建").is_some()
    });
    edit_function_text(app, input, "", "MoveDistance");
    click(app, input, "创建");
    wait_for(app, input, "new private function projection", |app| {
        function_row(app, "MoveDistance", "非纯函数") && editable(app)
    });

    // The default new port is Int. Drive the real Select via its stable option key.
    for (operation, name, kind) in [
        ("添加输入参数", "Speed", "Float"),
        ("添加输出参数", "Distance", "Float"),
    ] {
        click(app, input, operation);
        wait_for(app, input, "new parameter form", |app| {
            control(app, "确认修改").is_some()
        });
        edit_function_text(app, input, "value1", name);
        let combo = find_semantic(app, |node| {
            node.semantics.role == SemanticsRole::ComboBox
                && node.semantics.value.as_deref() == Some("Int")
        })
        .unwrap_or_else(|| panic!("missing parameter type: {}", visible_labels(app)));
        let index = blueprint_editor_frontend::author_members::PANEL_TYPES
            .iter()
            .position(|(title, _)| *title == kind)
            .unwrap();
        apply_function_action(
            app,
            input,
            combo,
            SemanticsAction::SetValue(index.to_string()),
        );
        click(app, input, "确认修改");
        wait_for(app, input, name, |app| {
            function_row(app, name, kind) && editable(app)
        });
    }

    let toggle = find_semantic(app, |node| {
        node.semantics.role == SemanticsRole::CheckBox
            && node.semantics.label.as_deref() == Some("纯函数")
    })
    .expect("purity control");
    apply_function_action(app, input, toggle, SemanticsAction::Activate);
    wait_for(
        app,
        input,
        "pure function with both parameter identities",
        |app| {
            function_row(app, "MoveDistance", "纯函数")
                && function_row(app, "Speed", "Float")
                && function_row(app, "Distance", "Float")
                && editable(app)
        },
    );

    // Removing a row in the signature form remains a draft until confirmation.
    click(app, input, "编辑函数");
    wait_for(app, input, "signature editor", |app| {
        control(app, "移除参数").is_some()
    });
    click(app, input, "移除参数");
    click(app, input, "取消");
    wait_for(app, input, "discarded parameter edit", |app| {
        function_row(app, "Speed", "Float")
            && function_row(app, "Distance", "Float")
            && editable(app)
    });
    click(app, input, "编辑函数");
    wait_for(app, input, "signature editor", |app| {
        control(app, "移除参数").is_some()
    });
    click(app, input, "移除参数");
    click(app, input, "确认修改");
    wait_for(app, input, "remove input parameter", |app| {
        !function_row(app, "Speed", "Float")
            && function_row(app, "Distance", "Float")
            && editable(app)
    });
    click(app, input, "删除选中函数");
    wait_for(app, input, "delete function confirmation", |app| {
        control(app, "确认删除").is_some()
    });
    click(app, input, "确认删除");
    wait_for(app, input, "function removed", |app| {
        label(app, "函数  0").is_some()
            && !function_row(app, "MoveDistance", "纯函数")
            && control(app, "新建函数").is_some_and(|node| node.enabled)
    });
}

#[test]
fn async_task_panel_uses_document_history() {
    if std::env::var_os(CHILD).is_none() {
        return run_project("async_task_panel_uses_document_history", variable_trial);
    }
    let (mut app, mut input) = open_blueprint();
    let enabled = |app: &CellEditor, name| control(app, name).is_some_and(|node| node.enabled);
    let task =
        |app: &CellEditor, name| function_row(app, name, "异步任务") && enabled(app, "编辑任务");
    wait_for(&mut app, &mut input, "task creation", |app| {
        enabled(app, "新建任务")
    });
    click(&mut app, &mut input, "新建任务");
    wait_for(&mut app, &mut input, "task form", |app| {
        control(app, "创建").is_some()
    });
    edit_function_text(&mut app, &mut input, "", "WaitForTarget");
    click(&mut app, &mut input, "创建");
    wait_for(&mut app, &mut input, "task row", |app| {
        task(app, "WaitForTarget")
    });
    assert!(
        find_semantic(&app, |node| {
            node.semantics.role == SemanticsRole::CheckBox
                && node.semantics.label.as_deref() == Some("纯函数")
                && node.enabled
        })
        .is_none()
    );
    for (action, name) in [("添加输入参数", "Target"), ("添加输出参数", "Result")] {
        click(&mut app, &mut input, action);
        wait_for(&mut app, &mut input, "task parameter", |app| {
            control(app, "确认修改").is_some()
        });
        edit_function_text(&mut app, &mut input, "value1", name);
        click(&mut app, &mut input, "确认修改");
        wait_for(&mut app, &mut input, name, |app| {
            task(app, "WaitForTarget") && function_row(app, name, "Int")
        });
    }
    for confirm in [false, true] {
        click(&mut app, &mut input, "编辑任务");
        wait_for(&mut app, &mut input, "task signature", |app| {
            enabled(app, "确认修改")
        });
        edit_function_text(&mut app, &mut input, "WaitForTarget", "WaitForHit");
        click(
            &mut app,
            &mut input,
            if confirm { "确认修改" } else { "取消" },
        );
        wait_for(&mut app, &mut input, "task rename", |app| {
            task(
                app,
                if confirm {
                    "WaitForHit"
                } else {
                    "WaitForTarget"
                },
            ) && control(app, "确认修改").is_none()
        });
    }
    click(&mut app, &mut input, "删除选中任务");
    wait_for(&mut app, &mut input, "delete task", |app| {
        enabled(app, "确认删除")
    });
    click(&mut app, &mut input, "确认删除");
    let removed =
        |app: &CellEditor| !function_row(app, "WaitForHit", "异步任务") && enabled(app, "新建任务");
    wait_for(&mut app, &mut input, "task removed", removed);
    click(&mut app, &mut input, "撤销");
    wait_for(&mut app, &mut input, "task signature restored", |app| {
        task(app, "WaitForHit")
            && function_row(app, "Target", "Int")
            && function_row(app, "Result", "Int")
    });
    click(&mut app, &mut input, "重做");
    wait_for(&mut app, &mut input, "task removed again", removed);
}

#[test]
fn node_copy_paste_and_duplicate_use_workbench_commands() {
    if std::env::var_os(CHILD).is_none() {
        return run_project(
            "node_copy_paste_and_duplicate_use_workbench_commands",
            variable_trial,
        );
    }
    // Use the real clipboard request/response path with an isolated in-memory host.
    fn clipboard(
        app: &mut CellEditor,
        input: &mut UiInputCollector,
        command: &str,
        text: Option<String>,
    ) -> Option<String> {
        assert!(
            app.handle_native_menu_command(command),
            "{command}: {}",
            visible_labels(app)
        );
        for _ in 0..8 {
            let mut frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
            let request = frame.clipboard_requests.pop();
            app.process_frame(frame, SIZE);
            app.observe_host_frame(Default::default());
            if let Some(request) = request {
                app.complete_clipboard(request.completion(Ok(text)));
                return request.text;
            }
        }
        panic!(
            "no clipboard request for {command}: {}",
            visible_labels(app)
        );
    }
    let (mut app, mut input) = open_blueprint();
    let count = |app: &CellEditor, n| tree_rows(app, "整数常量").len() == n;
    wait_for(&mut app, &mut input, "source integer", |app| count(app, 1));
    select_tree_row(&mut app, &mut input, "整数常量");
    let fragment = clipboard(&mut app, &mut input, "edit.copy", None).expect("copied fragment");
    frame(&mut app, &mut input);
    assert!(count(&app, 1));
    clipboard(&mut app, &mut input, "edit.paste", Some(fragment));
    wait_for(&mut app, &mut input, "pasted integer", |app| count(app, 2));
    undo_node_edit(&mut app, &mut input);
    wait_for(&mut app, &mut input, "undo paste", |app| count(app, 1));
    select_tree_row(&mut app, &mut input, "整数常量");
    assert!(app.handle_native_menu_command("edit.duplicate"));
    wait_for(&mut app, &mut input, "duplicated integer", |app| {
        count(app, 2)
    });
    undo_node_edit(&mut app, &mut input);
    wait_for(&mut app, &mut input, "undo duplicate", |app| count(app, 1));
}
