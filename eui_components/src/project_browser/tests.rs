use eui::WidgetSurface;
use super::*;
use crate::ProjectExplorerCapabilities;
use eui::{PointerState, UiInput, UiModifiers, UiScene};

#[test]
fn resource_creation_menu_uses_each_template_capability_and_retires_stale_action() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.layout(Vec2::ZERO, Vec2::new(900., 600.));
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: "assets".into(),
    };
    let states = ProjectBrowserAssetTemplate::ALL
        .into_iter()
        .map(|template| {
            (
                template,
                (template != ProjectBrowserAssetTemplate::Ui).then(|| "此类型尚未就绪".into()),
            )
        })
        .collect::<Vec<_>>();
    browser.set_creation_availability("project", states.clone());
    assert!(browser.creation_availability_matches("project", &states));
    browser.open_context_menu(target.clone(), Vec2::ZERO);
    assert!(browser.context.menu.is_visible());
    let create = browser
        .context.menu
        .items()
        .iter()
        .find(|item| item.id == browser.context.create)
        .unwrap();
    assert_eq!(create.children.len(), 7);
    assert!(create.children.iter().all(|item| item.icon.is_some()));
    assert_eq!(create.children[6].label, "创建目录");
    assert_eq!(
        create.children.iter().filter(|item| item.enabled).count(),
        2
    );
    assert!(create.children[4].label.starts_with("创建渲染配方"));
    assert!(create.children[5].label.starts_with("创建特效"));
    let menu = browser.context.menu.id();
    let action = |id| {
        UiAction::new(menu, UiActionKind::SelectionChanged).with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(id)),
        })
    };
    let disabled = action(browser.context.create_items[2]);
    assert!(browser.actions_from_ui(&disabled).is_empty());
    browser.open_context_menu(target.clone(), Vec2::ZERO);
    let enabled = action(browser.context.create_items[1]);
    assert_eq!(
        browser.actions_from_ui(&enabled),
        vec![ProjectBrowserAction::CreateAsset {
            destination: target.clone(),
            template: ProjectBrowserAssetTemplate::Ui
        }]
    );
    browser.open_context_menu(
        ProjectBrowserEntryRef {
            source_id: target.source_id.clone(),
            entry_key: "robot".into(),
        },
        Vec2::ZERO,
    );
    let directory = action(browser.context.create_folder);
    assert_eq!(
        browser.actions_from_ui(&directory),
        vec![ProjectBrowserAction::Explorer {
            source_id: target.source_id.clone(),
            action: ProjectExplorerAction::CreateFolder {
                parent_key: target.entry_key.clone()
            },
        }]
    );
    browser.open_context_menu(target, Vec2::ZERO);
    let old = action(browser.context.create_items[1]);
    browser.set_creation_availability("project", Vec::new());
    assert!(!browser.context.menu.is_visible());
    assert!(browser.actions_from_ui(&old).is_empty());
}

#[test]
fn file_manager_reveal_is_host_scoped_readonly_and_keeps_multiselection() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    let snapshot = model();
    let generation = snapshot.generation;
    browser.set_model(snapshot).unwrap();
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: key.into(),
    };
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(
        !browser
            .context.menu
            .items()
            .iter()
            .any(|item| item.id == browser.context.reveal)
    );
    browser.set_file_manager_host("project", Some("Show in Finder"), 7);
    let mut readonly = model();
    readonly.state = ProjectExplorerState::ReadOnly;
    for item in &mut readonly.items {
        item.capabilities.rename = false;
        item.capabilities.delete = false;
    }
    browser.set_model(readonly).unwrap();
    browser.model.state.selected_entry = Some(entry("robot"));
    browser.model.state.selected_entries = vec![entry("robot"), entry("materials")];
    let selection = browser.model.state.selected_entries.clone();
    for key in ["root", "assets", "robot"] {
        browser.open_context_menu(entry(key), Vec2::ZERO);
        assert!(
            browser
                .context.menu
                .items()
                .iter()
                .any(|item| item.id == browser.context.reveal
                    && item.enabled
                    && item.label == "Show in Finder")
        );
        let input = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(browser.context.reveal)),
            });
        assert_eq!(
            browser.actions_from_ui(&input),
            vec![ProjectBrowserAction::RevealInFileManager {
                target: entry(key),
                source_root: "root".into(),
                source_generation: generation,
                host_generation: 7
            }]
        );
        assert_eq!(browser.model.state.selected_entries, selection);
    }
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    let stale = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(browser.context.reveal)),
        });
    browser.set_file_manager_host("project", Some("Show in Finder"), 8);
    assert!(!browser.context.menu.is_visible());
    assert!(browser.actions_from_ui(&stale).is_empty());
    browser.set_file_manager_host("project", None, 9);
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(browser.actions_from_ui(&stale).is_empty());
}

#[test]
fn file_manager_reveal_retires_menu_after_source_generation_changes() {
    let mut browser = ProjectBrowser::new();
    let mut current = model();
    browser.set_model(current.clone()).unwrap();
    browser.set_file_manager_host("project", Some("Show in Finder"), 1);
    browser.open_context_menu(
        ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: "root".into(),
        },
        Vec2::ZERO,
    );
    let input = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(browser.context.reveal)),
        });
    current.generation += 1;
    browser.set_model(current).unwrap();
    assert!(!browser.context.menu.is_visible());
    assert!(browser.actions_from_ui(&input).is_empty());
}

fn icon_item_kinds() -> [ProjectExplorerItemKind; 19] {
    use ProjectExplorerItemKind::*;
    [
        ProjectRoot,
        Folder,
        Blueprint,
        UiDocument,
        Scene,
        Prefab,
        Code,
        Model,
        Material,
        Texture,
        Image,
        Font,
        Audio,
        Animation,
        Document,
        Binary,
        Custom("example".into()),
        Loading,
        Error,
    ]
}

#[test]
fn every_browser_type_and_toolbar_icon_resolves_in_the_builtin_manifest() {
    assert!((0..9).all(|index| toolbar_icon(index).is_some()));
    let manifest: serde_json::Value =
        serde_json::from_str(include_str!("../../../icons/packs/cell/manifest.json")).unwrap();
    let keys: BTreeSet<_> = manifest["icons"]
        .as_array()
        .unwrap()
        .iter()
        .map(|icon| format!("cell/{}", icon["name"].as_str().unwrap()))
        .collect();
    for icon in icon_item_kinds()
        .iter()
        .map(item_kind_icon)
        .chain((0..9).filter_map(toolbar_icon))
        .chain([IconRef::from_static("cell/navigation/folder-open")])
    {
        assert!(
            keys.contains(icon.as_str()),
            "unregistered browser icon: {icon}"
        );
    }
}

#[test]
fn scene_prefab_and_model_keep_distinct_resource_icons() {
    assert_eq!(
        item_kind_icon(&ProjectExplorerItemKind::Prefab).as_str(),
        "cell/resources/prefab"
    );
    assert_eq!(
        item_kind_icon(&ProjectExplorerItemKind::Model).as_str(),
        "cell/resources/model"
    );
    assert_eq!(
        item_kind_icon(&ProjectExplorerItemKind::Scene).as_str(),
        "cell/resources/scene-3d"
    );
}

#[test]
fn source_tree_uses_folder_states_and_distinct_scene_resources() {
    let mut model = model();
    for (key, kind) in [
        ("blueprint", ProjectExplorerItemKind::Blueprint),
        ("ui", ProjectExplorerItemKind::UiDocument),
        ("scene", ProjectExplorerItemKind::Scene),
    ] {
        model.items.push(item(key, Some("root"), key, kind));
    }
    let mut browser = ProjectBrowser::new();
    browser.set_model(model).unwrap();
    browser.set_asset_view_visible(false);
    let children = &browser.source_tree().roots()[0].children;
    let folder = children.iter().find(|node| node.label == "Assets").unwrap();
    assert!(matches!(&folder.icon, Some(TreeNodeIcon::Ref(icon))
        if icon.as_str() == "cell/navigation/folder"));
    assert!(
        matches!(&folder.expanded_icon, Some(TreeNodeIcon::Ref(icon))
        if icon.as_str() == "cell/navigation/folder-open")
    );
    for (label, key) in [
        ("blueprint", "cell/resources/blueprint-scene"),
        ("ui", "cell/resources/ui-scene"),
        ("scene", "cell/resources/scene-3d"),
    ] {
        let node = children.iter().find(|node| node.label == label).unwrap();
        assert!(matches!(&node.icon, Some(TreeNodeIcon::Ref(icon)) if icon.as_str() == key));
    }
}

#[test]
fn asset_icon_requests_follow_the_visible_rows_in_both_modes() {
    let mut asset = ProjectAssetView::new(ProjectBrowserStyle::default());
    asset.set_items(
        [
            ProjectExplorerItemKind::Folder,
            ProjectExplorerItemKind::Blueprint,
            ProjectExplorerItemKind::UiDocument,
            ProjectExplorerItemKind::Scene,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, kind)| item(&index.to_string(), None, &index.to_string(), kind))
        .collect(),
    );
    for mode in [ProjectBrowserViewMode::List, ProjectBrowserViewMode::Tiles] {
        asset.set_mode(mode);
        asset.layout(Vec2::ZERO, Vec2::new(128.0, 600.0));
        for index in 0..4 {
            let bounds = asset.item_bounds(index).unwrap();
            let mut requests = IconRequestCollector::new(bounds, 2.0);
            asset.collect_icon_requests(&mut requests);
            assert_eq!(
                requests.len(),
                1,
                "only the visible item's icon is requested"
            );
            let icon = asset.icon_bounds(bounds);
            assert_eq!(
                icon.width(),
                if mode == ProjectBrowserViewMode::List {
                    16.0
                } else {
                    48.0
                }
            );
            assert!(icon.min.x >= bounds.min.x && icon.max.x <= bounds.max.x);
            assert!(icon.min.y >= bounds.min.y && icon.max.y <= bounds.max.y);
        }
        let mut hidden = IconRequestCollector::new(rect_xywh(200.0, 0.0, 50.0, 600.0), 1.0);
        asset.collect_icon_requests(&mut hidden);
        assert!(hidden.is_empty());
    }
}

#[test]
fn tile_type_icons_never_render_character_placeholders_even_without_a_registry() {
    let mut asset = ProjectAssetView::new(ProjectBrowserStyle::default());
    asset.set_items(
        icon_item_kinds()
            .into_iter()
            .enumerate()
            .map(|(index, kind)| item(&index.to_string(), None, "", kind))
            .collect(),
    );
    asset.layout(Vec2::ZERO, Vec2::new(1024.0, 600.0));
    let mut font = eui::FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    asset.render(&mut renderer);
    let mesh = renderer.into_mesh();
    assert!(
        mesh.glyphs.is_empty(),
        "empty labels leave only icon geometry"
    );
    assert!(
        !mesh.indices.is_empty(),
        "missing resources still have EUI geometry fallback"
    );
}

#[test]
fn decoding_browser_intent_does_not_mutate_state() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let before = browser.model.state.clone();
    let action = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    let intent = browser.intent_from_ui(&action).unwrap();
    assert_eq!(browser.model.state, before);
    let effects = browser.reduce_intent(intent);
    assert!(matches!(&effects[0], ProjectBrowserAction::Explorer {
        source_id, action: ProjectExplorerAction::Select { key },
    } if source_id == "project" && key == "robot"));
    assert_eq!(
        browser.model.state.selected_entry.as_ref().unwrap().entry_key,
        "robot"
    );
}

#[test]
fn reducer_rejects_stale_source_and_rename_targets() {
    use super::intents::{BrowserIntent, EntryGesture};
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let before = browser.model.state.clone();
    assert!(
        browser
            .reduce_intent(BrowserIntent::AssetEntry {
                entry: ProjectBrowserEntryRef {
                    source_id: "library".into(),
                    entry_key: "robot".into()
                },
                gesture: EntryGesture::Activated,
                selected: Vec::new(),
            })
            .is_empty()
    );
    assert_eq!(browser.model.state, before);
    let target = ProjectBrowserEntryRef {
        source_id: "project".into(),
        entry_key: "robot".into(),
    };
    assert!(browser.begin_rename(target.clone()));
    let action = UiAction::new(browser.rename_input_id(), UiActionKind::Submitted)
        .with_value(UiActionValue::Text("renamed.glb".into()));
    let intent = browser.intent_from_ui(&action).unwrap();
    browser.cancel_rename();
    assert!(browser.reduce_intent(intent).is_empty());
}

fn item(
    key: &str,
    parent_key: Option<&str>,
    label: &str,
    kind: ProjectExplorerItemKind,
) -> ProjectExplorerItem {
    ProjectExplorerItem {
        key: key.into(),
        parent_key: parent_key.map(str::to_owned),
        label: label.into(),
        secondary: None,
        tooltip: None,
        kind,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            create: true,
            rename: true,
            duplicate: true,
            delete: true,
            ..ProjectExplorerCapabilities::default()
        },
    }
}

fn model() -> ProjectExplorerModel {
    ProjectExplorerModel {
        generation: 1,
        state: ProjectExplorerState::Ready,
        title: "PROJECT".into(),
        message: String::new(),
        items: vec![
            item(
                "root",
                None,
                "Demo.cell",
                ProjectExplorerItemKind::ProjectRoot,
            ),
            item(
                "assets",
                Some("root"),
                "Assets",
                ProjectExplorerItemKind::Folder,
            ),
            item(
                "materials",
                Some("assets"),
                "Materials",
                ProjectExplorerItemKind::Folder,
            ),
            item(
                "robot",
                Some("assets"),
                "Robot.glb",
                ProjectExplorerItemKind::Model,
            ),
            item(
                "stone",
                Some("materials"),
                "Stone.cellmat",
                ProjectExplorerItemKind::Material,
            ),
        ],
        can_undo: true,
        can_redo: false,
    }
}

fn labels(nodes: &[TreeNode], output: &mut Vec<String>) {
    for node in nodes {
        output.push(node.label.clone());
        labels(&node.children, output);
    }
}

fn click_asset(
    scene: &mut UiScene,
    browser_id: WidgetId,
    key: &str,
    modifiers: UiModifiers,
) -> Vec<ProjectBrowserAction> {
    let size = Vec2::new(900.0, 320.0);
    scene.update(size, UiInput::default());
    let position = scene
        .with_widget(browser_id, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            let asset = browser.asset_view();
            let index = asset
                .items
                .iter()
                .position(|item| item.key == key)
                .expect("asset key must be visible");
            let bounds = asset.item_bounds(index).expect("asset bounds must exist");
            (bounds.min + bounds.max) * 0.5
        })
        .unwrap();
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            modifiers,
            ..UiInput::default()
        },
    );
    let frame = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            modifiers,
            ..UiInput::default()
        },
    );
    let mut output = Vec::new();
    for action in frame.actions {
        let actions = scene
            .with_widget_mut(browser_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .unwrap()
                    .actions_from_ui(&action)
            })
            .unwrap();
        output.extend(actions);
    }
    output
}

fn model_with_three_assets() -> ProjectExplorerModel {
    let mut model = model();
    model.items.push(item(
        "audio",
        Some("assets"),
        "Audio.wav",
        ProjectExplorerItemKind::Audio,
    ));
    model.items.push(item(
        "texture",
        Some("assets"),
        "Texture.png",
        ProjectExplorerItemKind::Texture,
    ));
    model
}

#[test]
fn source_tree_contains_only_directories_and_asset_view_only_direct_children() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let mut tree_labels = Vec::new();
    labels(browser.source_tree().roots(), &mut tree_labels);
    assert_eq!(tree_labels, vec!["Demo.cell", "Assets", "Materials"]);

    assert!(browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    }));
    assert_eq!(
        browser
            .asset_view()
            .items
            .iter()
            .map(|item| item.key.as_str())
            .collect::<Vec<_>>(),
        vec!["materials", "robot"]
    );
}

#[test]
fn source_tree_shows_resource_leaves_only_when_asset_view_is_hidden() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.set_asset_view_visible(false);
    let mut tree_labels = Vec::new();
    labels(browser.source_tree().roots(), &mut tree_labels);
    assert_eq!(
        tree_labels,
        vec![
            "Demo.cell",
            "Assets",
            "Materials",
            "Stone.cellmat",
            "Robot.glb",
        ]
    );
    browser.set_asset_view_visible(true);
    tree_labels.clear();
    labels(browser.source_tree().roots(), &mut tree_labels);
    assert_eq!(tree_labels, vec!["Demo.cell", "Assets", "Materials"]);
}

#[test]
fn selection_does_not_open_but_activation_opens_pinned() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    assert!(matches!(
        browser.actions_from_ui(&select).as_slice(),
        [ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::Select { key },
            ..
        }, ProjectBrowserAction::StateChanged] if key == "robot"
    ));

    let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    assert!(matches!(
        browser.actions_from_ui(&activate).as_slice(),
        [ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::OpenPinned { key },
            ..
        }, ProjectBrowserAction::StateChanged] if key == "robot"
    ));
}

#[test]
fn command_control_and_shift_selection_round_trip_through_browser_state() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model_with_three_assets()).unwrap();
    assert!(browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    }));
    let browser_id = browser.id();
    let mut scene = UiScene::new(browser);
    click_asset(&mut scene, browser_id, "audio", UiModifiers::default());
    click_asset(
        &mut scene,
        browser_id,
        "robot",
        UiModifiers {
            control: true,
            ..UiModifiers::default()
        },
    );
    click_asset(
        &mut scene,
        browser_id,
        "texture",
        UiModifiers {
            command: true,
            ..UiModifiers::default()
        },
    );
    let state = scene
        .with_widget(browser_id, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            assert_eq!(browser.selected_entries().len(), 3);
            browser.snapshot()
        })
        .unwrap();
    let mut restored = ProjectBrowser::new();
    restored.set_model(model_with_three_assets()).unwrap();
    restored.restore(&state);
    assert_eq!(restored.snapshot().selected_entries, state.selected_entries);
    assert_eq!(restored.asset_view().selected_keys.len(), 3);

    let mut ranged = ProjectBrowser::new();
    ranged.set_model(model_with_three_assets()).unwrap();
    ranged.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let ranged_id = ranged.id();
    let mut ranged_scene = UiScene::new(ranged);
    click_asset(
        &mut ranged_scene,
        ranged_id,
        "audio",
        UiModifiers::default(),
    );
    click_asset(
        &mut ranged_scene,
        ranged_id,
        "texture",
        UiModifiers {
            shift: true,
            ..UiModifiers::default()
        },
    );
    assert_eq!(
        ranged_scene.with_widget(ranged_id, |widget| widget
            .as_any()
            .downcast_ref::<ProjectBrowser>()
            .unwrap()
            .selected_entries()
            .len()),
        Some(3)
    );
}

#[test]
fn restore_rejects_hidden_cross_source_and_cross_directory_selection() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let mut state = browser.snapshot();
    state.current_location = Some(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    state.selected_entry = Some(ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "stone".into(),
    });
    state.selected_entries = vec![state.selected_entry.clone().unwrap()];
    browser.restore(&state);
    assert!(browser.selected_entry().is_none());
    assert!(browser.selected_entries().is_empty());
}

#[test]
fn collapsed_tree_state_restores_as_intentionally_empty() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let selected_key = browser.source_tree().state().selected_key;
    browser.source_tree_mut().restore_state(&TreeViewState {
        selected_key,
        expanded_keys: Vec::new(),
    });
    let state = browser.snapshot();
    assert!(state.expanded_source_locations.is_empty());

    let mut restored = ProjectBrowser::new();
    restored.set_model(model()).unwrap();
    restored.restore(&state);
    assert!(restored.source_tree().state().expanded_keys.is_empty());
}

#[test]
fn navigation_history_and_snapshot_restore_keep_presentation_state() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    });
    assert!(browser.go_back());
    assert_eq!(
        browser
            .current_location()
            .map(|location| location.entry_key.as_str()),
        Some("assets")
    );
    assert!(browser.go_forward());
    browser.set_source_tree_visible(false);
    browser.set_asset_view_visible(true);
    browser.set_view_mode(ProjectBrowserViewMode::List);
    browser.set_maximized(true);
    let state = browser.snapshot();

    let mut restored = ProjectBrowser::new();
    restored.set_model(model()).unwrap();
    restored.restore(&state);
    assert_eq!(restored.snapshot(), state);
    assert_eq!(restored.asset_view().mode, ProjectBrowserViewMode::List);
}

#[test]
fn library_source_can_open_but_cannot_mutate_or_import() {
    let mut browser = ProjectBrowser::new();
    let mut library_model = model();
    library_model.title = "System Library".into();
    browser
        .set_sources(vec![ProjectBrowserSourceModel {
            source: ProjectBrowserSource {
                id: "library:system".into(),
                label: "System Library".into(),
                origin: ProjectBrowserSourceOrigin::Library,
                capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
            },
            explorer: library_model,
        }])
        .unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: "library:system".into(),
        entry_key: "assets".into(),
    });
    let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    browser.actions_from_ui(&select);
    assert!(browser.begin_selected_rename_action().is_none());
    assert!(browser.selected_duplicate_action().is_none());
    assert!(browser.request_selected_delete_action().is_none());
    assert!(
        browser
            .import_files(vec![ProjectExplorerImportFile {
                name: "new.asset".into(),
                bytes: vec![1],
            }])
            .is_none()
    );

    let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    assert!(matches!(
        browser.actions_from_ui(&activate).first(),
        Some(ProjectBrowserAction::Explorer {
            source_id,
            action: ProjectExplorerAction::OpenPinned { key },
        }) if source_id == "library:system" && key == "robot"
    ));
}

#[test]
fn read_only_project_model_disables_source_mutation_and_import() {
    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    for item in &mut read_only.items {
        item.state = ProjectExplorerItemState::ReadOnly;
        item.capabilities.create = false;
        item.capabilities.rename = false;
        item.capabilities.duplicate = false;
        item.capabilities.delete = false;
    }
    let mut browser = ProjectBrowser::new();
    browser.set_model(read_only).unwrap();

    let source = browser.source(DEFAULT_SOURCE_ID).unwrap();
    assert!(source.capabilities.browse);
    assert!(!source.capabilities.mutate);
    assert!(!source.capabilities.import);
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    browser.model.state.selected_entry = Some(ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "robot".into(),
    });
    assert!(!browser.begin_drag());
    assert!(
        browser
            .import_files(vec![ProjectExplorerImportFile {
                name: "image.png".into(),
                bytes: vec![1, 2, 3],
            }])
            .is_none()
    );
}

#[test]
fn invalid_cycles_are_rejected_and_non_browsable_sources_cannot_be_entered() {
    let mut cyclic = model();
    cyclic
        .items
        .iter_mut()
        .find(|item| item.key == "root")
        .unwrap()
        .parent_key = Some("assets".into());
    assert_eq!(
        ProjectBrowser::new().set_model(cyclic),
        Err(ProjectBrowserModelError::Cycle("assets".into()))
    );

    let mut browser = ProjectBrowser::new();
    let mut capabilities = ProjectBrowserSourceCapabilities::read_only_library();
    capabilities.browse = false;
    browser
        .set_sources(vec![ProjectBrowserSourceModel {
            source: ProjectBrowserSource {
                id: "library:hidden".into(),
                label: "Hidden".into(),
                origin: ProjectBrowserSourceOrigin::Library,
                capabilities,
            },
            explorer: model(),
        }])
        .unwrap();
    assert!(browser.current_location().is_none());
    assert!(!browser.navigate_to(ProjectBrowserLocation {
        source_id: "library:hidden".into(),
        entry_key: "root".into(),
    }));
    assert_eq!(browser.visible_item_count(), 0);
}

#[test]
fn reserved_project_identity_and_tree_keys_cannot_cross_sources() {
    let library_as_project = ProjectBrowserSourceModel {
        source: ProjectBrowserSource {
            id: DEFAULT_SOURCE_ID.into(),
            label: "Not Project".into(),
            origin: ProjectBrowserSourceOrigin::Library,
            capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
        },
        explorer: model(),
    };
    assert_eq!(
        ProjectBrowser::new().set_sources(vec![library_as_project]),
        Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
            DEFAULT_SOURCE_ID.into()
        ))
    );

    let project_with_custom_id = ProjectBrowserSourceModel {
        source: ProjectBrowserSource {
            id: "other".into(),
            label: "Project".into(),
            origin: ProjectBrowserSourceOrigin::Project,
            capabilities: ProjectBrowserSourceCapabilities::project(),
        },
        explorer: model(),
    };
    assert_eq!(
        ProjectBrowser::new().set_sources(vec![project_with_custom_id]),
        Err(ProjectBrowserModelError::InvalidProjectSourceIdentity(
            "other".into()
        ))
    );

    let root_model = |key: &str, label: &str| ProjectExplorerModel {
        items: vec![item(key, None, label, ProjectExplorerItemKind::ProjectRoot)],
        state: ProjectExplorerState::Ready,
        ..ProjectExplorerModel::default()
    };
    let mut browser = ProjectBrowser::new();
    browser
        .set_sources(vec![
            ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "a".into(),
                    label: "One".into(),
                    origin: ProjectBrowserSourceOrigin::Custom("test".into()),
                    capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                },
                explorer: root_model("b\u{1f}c", "One"),
            },
            ProjectBrowserSourceModel {
                source: ProjectBrowserSource {
                    id: "a\u{1f}b".into(),
                    label: "Two".into(),
                    origin: ProjectBrowserSourceOrigin::Custom("test".into()),
                    capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
                },
                explorer: root_model("c", "Two"),
            },
        ])
        .unwrap();
    assert_eq!(browser.model.tree_entries.len(), 2);
    assert_eq!(
        browser
            .source_tree()
            .roots()
            .iter()
            .map(|root| root.key.as_str())
            .collect::<BTreeSet<_>>()
            .len(),
        2
    );
}

#[test]
fn asset_activation_makes_the_activated_entry_primary_and_selected() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let mut state = browser.snapshot();
    state.current_location = Some(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let materials = ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    };
    state.selected_entry = Some(materials.clone());
    state.selected_entries = vec![materials.clone()];
    browser.restore(&state);

    let activate = UiAction::new(browser.asset_view_id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    assert!(matches!(
        browser.actions_from_ui(&activate).first(),
        Some(ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::OpenPinned { key },
            ..
        }) if key == "robot"
    ));
    assert_eq!(
        browser
            .selected_entry()
            .map(|entry| entry.entry_key.as_str()),
        Some("robot")
    );
    assert!(browser.selected_entries().contains(&materials));
    assert!(
        browser
            .selected_entries()
            .iter()
            .any(|entry| entry.entry_key == "robot")
    );
    assert_eq!(browser.asset_view().selected_key.as_deref(), Some("robot"));
    assert_eq!(
        browser.asset_view().selected_keys,
        browser
            .selected_entries()
            .iter()
            .map(|entry| entry.entry_key.clone())
            .collect::<BTreeSet<_>>()
    );
}

#[test]
fn project_updates_preserve_mounted_library_and_library_drag_is_not_an_internal_move() {
    let mut browser = ProjectBrowser::new();
    browser
        .set_sources(vec![ProjectBrowserSourceModel {
            source: ProjectBrowserSource {
                id: "library:system".into(),
                label: "System Library".into(),
                origin: ProjectBrowserSourceOrigin::Library,
                capabilities: ProjectBrowserSourceCapabilities::read_only_library(),
            },
            explorer: model(),
        }])
        .unwrap();
    browser.set_model(model()).unwrap();
    assert!(browser.source(DEFAULT_SOURCE_ID).is_some());
    assert!(browser.source("library:system").is_some());

    browser.navigate_to(ProjectBrowserLocation {
        source_id: "library:system".into(),
        entry_key: "assets".into(),
    });
    let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    browser.actions_from_ui(&select);
    assert!(browser.begin_drag());
    assert_eq!(browser.drag_payload()[0].source_id, "library:system");
    let source = browser.drag_source().unwrap();
    assert_eq!(source.origin, ProjectBrowserSourceOrigin::Library);
    assert!(!source.capabilities.mutate);
    assert!(source.capabilities.instantiate);
    assert!(browser.drop_on("materials", false).is_none());
    assert_eq!(browser.drag_payload()[0].source_id, "library:system");
}

#[test]
fn rename_context_menu_and_immediate_delete_emit_complete_actions() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let select = UiAction::new(browser.asset_view_id(), UiActionKind::SelectionChanged).with_value(
        UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        },
    );
    browser.actions_from_ui(&select);

    assert!(matches!(
        browser.begin_selected_rename_action(),
        Some(ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::BeginRename { ref key },
            ..
        }) if key == "robot"
    ));
    let submit = UiAction::new(browser.rename_input_id(), UiActionKind::Submitted)
        .with_value(UiActionValue::Text("Robot-v2.glb".into()));
    assert!(matches!(
        browser.actions_from_ui(&submit).first(),
        Some(ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::CommitRename { key, name },
            ..
        }) if key == "robot" && name == "Robot-v2.glb"
    ));
    assert!(browser.rename_target().is_some());
    browser.finish_rename();
    assert!(browser.rename_target().is_none());

    assert!(matches!(
        browser.request_selected_delete_action(),
        Some(ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::DeleteConfirmed { .. },
            ..
        })
    ));
    assert!(matches!(
        browser.request_selected_delete_action(),
        Some(ProjectBrowserAction::Explorer {
            action: ProjectExplorerAction::DeleteConfirmed { .. },
            ..
        })
    ));

    browser.context.pointer = Some(Vec2::new(80.0, 80.0));
    let context = UiAction::new(browser.asset_view_id(), UiActionKind::ContextRequested)
        .with_value(UiActionValue::Selection {
            index: 1,
            key: Some(UiSelectionKey::Text("robot".into())),
        });
    browser.actions_from_ui(&context);
    assert!(browser.context.menu.is_visible());
    assert_eq!(
        browser
            .context.target
            .as_ref()
            .map(|entry| entry.entry_key.as_str()),
        Some("robot")
    );
}

#[test]
fn folder_context_import_captures_exact_target_and_rejects_other_entries() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    let folder = ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    };
    let context = UiAction::new(browser.source_tree_id(), UiActionKind::ContextRequested)
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(tree_ui_key(
                DEFAULT_SOURCE_ID,
                "materials",
            ))),
        });
    browser.actions_from_ui(&context);
    assert_eq!(browser.context.target, Some(folder.clone()));
    assert!(
        browser
            .context.menu
            .items()
            .iter()
            .any(|item| { item.id == browser.context.import_3d && item.enabled })
    );
    let import = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(browser.context.import_3d)),
        });
    assert_eq!(
        browser.actions_from_ui(&import),
        vec![ProjectBrowserAction::Import3d {
            destination: folder.clone()
        }]
    );

    let model_entry = ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "robot".into(),
    };
    browser.open_context_menu(model_entry, Vec2::new(80.0, 80.0));
    assert!(
        !browser
            .context.menu
            .items()
            .iter()
            .any(|item| item.id == browser.context.import_3d)
    );
    assert!(browser.actions_from_ui(&import).is_empty());

    browser.open_context_menu(folder, Vec2::new(80.0, 80.0));
    let mut stale = model();
    stale
        .items
        .retain(|item| item.key != "materials" && item.key != "stone");
    stale.generation += 1;
    browser.set_model(stale).unwrap();
    assert!(browser.actions_from_ui(&import).is_empty());

    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.open_context_menu(
        ProjectBrowserEntryRef {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "materials".into(),
        },
        Vec2::new(80.0, 80.0),
    );
    assert!(
        !browser
            .context.menu
            .items()
            .iter()
            .any(|item| item.id == browser.context.import_3d)
    );
}

#[test]
fn package_menu_import_resolves_parent_and_read_only_export_remains_available() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    };
    let menu_action = |browser: &ProjectBrowser, id| {
        UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(id)),
            },
        )
    };
    for (key, destination) in [
        ("robot", "assets"),
        ("materials", "materials"),
        ("root", "root"),
    ] {
        browser.open_context_menu(entry(key), Vec2::ZERO);
        let import = menu_action(&browser, browser.context.import_package);
        assert_eq!(
            browser.actions_from_ui(&import),
            vec![ProjectBrowserAction::ImportPackage {
                destination: entry(destination),
            }]
        );
    }
    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(
        !browser
            .context.menu
            .items()
            .iter()
            .find(|item| item.id == browser.context.import_package)
            .unwrap()
            .enabled
    );
    assert!(
        browser
            .context.menu
            .items()
            .iter()
            .find(|item| item.id == browser.context.export_package)
            .unwrap()
            .enabled
    );
    let import = menu_action(&browser, browser.context.import_package);
    assert!(browser.actions_from_ui(&import).is_empty());
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    let export = menu_action(&browser, browser.context.export_package);
    assert_eq!(
        browser.actions_from_ui(&export),
        vec![ProjectBrowserAction::ExportPackage {
            entries: vec![entry("robot")]
        }]
    );
    assert!(
        browser.actions_from_ui(&export).is_empty(),
        "consumed menu cannot export twice"
    );
}

#[test]
fn effect_menu_import_resolves_parent_and_rejects_read_only() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    };
    let menu_action = |browser: &ProjectBrowser, id| {
        UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(id)),
            },
        )
    };
    for (key, destination) in [
        ("robot", "assets"),
        ("materials", "materials"),
        ("root", "root"),
    ] {
        browser.open_context_menu(entry(key), Vec2::ZERO);
        let import = menu_action(&browser, browser.context.import_effect);
        assert_eq!(
            browser.actions_from_ui(&import),
            vec![ProjectBrowserAction::ImportEffect {
                destination: entry(destination),
            }]
        );
    }
    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(
        !browser
            .context
            .menu
            .items()
            .iter()
            .find(|item| item.id == browser.context.import_effect)
            .unwrap()
            .enabled
    );
    let import = menu_action(&browser, browser.context.import_effect);
    assert!(browser.actions_from_ui(&import).is_empty());
}

#[test]
fn audio_menu_import_resolves_parent_and_rejects_read_only() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    };
    let menu_action = |browser: &ProjectBrowser, id| {
        UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(id)),
            },
        )
    };
    for (key, destination) in [
        ("robot", "assets"),
        ("materials", "materials"),
        ("root", "root"),
    ] {
        browser.open_context_menu(entry(key), Vec2::ZERO);
        let import = menu_action(&browser, browser.context.import_audio);
        assert_eq!(
            browser.actions_from_ui(&import),
            vec![ProjectBrowserAction::ImportAudio {
                destination: entry(destination),
            }]
        );
    }
    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(
        !browser
            .context
            .menu
            .items()
            .iter()
            .find(|item| item.id == browser.context.import_audio)
            .unwrap()
            .enabled
    );
    let import = menu_action(&browser, browser.context.import_audio);
    assert!(browser.actions_from_ui(&import).is_empty());
}

#[test]
fn external_file_drop_target_uses_directory_and_empty_asset_pane_not_selection() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    };
    let folder = entry("assets");
    let bounds = browser.entry_bounds(&folder).expect("visible folder");
    let folder_point = (bounds.min + bounds.max) * 0.5;
    assert_eq!(
        browser.file_import_destination_at(folder_point),
        Some(folder),
    );
    let blank = browser.panes.asset_scroll().viewport_rect().max - Vec2::splat(8.0);
    assert!(browser.asset_view().item_at(blank + browser.panes.asset_scroll().scroll_offset()).is_none());
    let current = browser.current_location().unwrap();
    assert_eq!(
        browser.file_import_destination_at(blank),
        Some(entry(&current.entry_key)),
    );
    assert_eq!(browser.file_import_destination_at(Vec2::new(-3., -3.)), None);

    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    assert_eq!(browser.file_import_destination_at(blank), None);
}

#[test]
fn package_export_freezes_selection_and_rejects_stale_or_mixed_sources() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    let entry = |key: &str| ProjectBrowserEntryRef {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: key.into(),
    };
    let export = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
        .with_value(UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::StableId(browser.context.export_package)),
        });
    let entries = vec![entry("robot"), entry("materials")];
    browser.model.state.selected_entries = entries.clone();
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    browser.model.state.selected_entries = vec![entry("stone")];
    assert_eq!(
        browser.actions_from_ui(&export),
        vec![ProjectBrowserAction::ExportPackage {
            entries: entries.clone()
        }]
    );

    browser.model.state.selected_entries = entries;
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    browser
        .model.sources
        .get_mut(DEFAULT_SOURCE_ID)
        .unwrap()
        .items
        .remove("materials");
    assert!(browser.actions_from_ui(&export).is_empty());

    browser.model.state.selected_entries = vec![
        entry("robot"),
        ProjectBrowserEntryRef {
            source_id: "library".into(),
            entry_key: "robot".into(),
        },
    ];
    browser.open_context_menu(entry("robot"), Vec2::ZERO);
    assert!(browser.actions_from_ui(&export).is_empty());
}

#[test]
fn maximize_action_preserves_widget_and_browser_state() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    let id = browser.id();
    let ui_action = browser.activate_toolbar(7).unwrap();
    assert_eq!(browser.id(), id);
    assert!(browser.is_maximized());
    assert_eq!(
        browser.actions_from_ui(&ui_action),
        vec![ProjectBrowserAction::MaximizeRequested { maximized: true }]
    );
}

#[test]
fn current_location_is_creation_destination_without_an_asset_selection() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    });
    assert_eq!(
        browser.selected_creation_parent_key().as_deref(),
        Some("materials")
    );
}

#[test]
fn scene_routes_pointer_selection_to_the_asset_view() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "assets".into(),
    });
    let browser_id = browser.id();
    let asset_id = browser.asset_view_id();
    let mut scene = eui::UiScene::new(browser);
    let size = Vec2::new(900.0, 320.0);
    scene.update(size, eui::UiInput::default());
    let (center, asset_bounds, asset_viewport) = scene
        .with_widget(browser_id, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            let bounds = browser
                .asset_view()
                .item_bounds(0)
                .expect("first asset bounds must exist");
            (
                (bounds.min + bounds.max) * 0.5,
                browser.asset_view().bounds(),
                browser.panes.asset_scroll().viewport_rect(),
            )
        })
        .unwrap();
    assert!(rect_contains(asset_bounds, center));
    assert!(rect_contains(asset_viewport, center));
    scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: center,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..eui::UiInput::default()
        },
    );
    assert_eq!(scene.focused_widget(), Some(asset_id));
    let released = scene.update(
        size,
        eui::UiInput {
            pointer: Some(eui::PointerState {
                position: center,
                pressed: false,
                released: true,
            }),
            ..eui::UiInput::default()
        },
    );
    assert!(
        released.actions.iter().any(|action| {
            action.source == asset_id && action.kind == UiActionKind::SelectionChanged
        }),
        "asset actions: {:?}",
        released.actions
    );
}

#[test]
fn large_asset_views_compute_only_a_small_visible_range() {
    let style = ProjectBrowserStyle::default();
    let mut asset = ProjectAssetView::new(style);
    asset.set_mode(ProjectBrowserViewMode::List);
    asset.set_items(
        (0..100_000)
            .map(|index| {
                item(
                    &format!("asset-{index}"),
                    Some("root"),
                    &format!("Asset {index}"),
                    ProjectExplorerItemKind::Image,
                )
            })
            .collect(),
    );
    let content_height = asset
        .measure(LayoutConstraints::loose(Vec2::new(800.0, f32::MAX)))
        .y;
    asset.layout(Vec2::ZERO, Vec2::new(800.0, content_height));

    let clip = rect_xywh(0.0, 50_000.0, 800.0, 320.0);
    let visible = asset.visible_range(clip, 1);
    assert!(visible.start > 1_000);
    assert!(visible.end <= asset.items.len());
    assert!(visible.len() < 20, "visible range was {visible:?}");
    assert_eq!(asset.item_at(Vec2::new(20.0, 50_010.0)), Some(1786));
}

#[test]
fn tile_hit_testing_rejects_spacing_between_virtual_items() {
    let mut asset = ProjectAssetView::new(ProjectBrowserStyle::default());
    asset.set_items(vec![
        item("one", Some("root"), "One", ProjectExplorerItemKind::Image),
        item("two", Some("root"), "Two", ProjectExplorerItemKind::Image),
    ]);
    asset.layout(Vec2::ZERO, Vec2::new(800.0, 300.0));
    let first = asset.item_bounds(0).unwrap();
    assert_eq!(asset.item_at((first.min + first.max) * 0.5), Some(0));
    assert_eq!(
        asset.item_at(Vec2::new(
            first.max.x + asset.style.gap * 0.5,
            first.min.y + 10.0
        )),
        None
    );
}

#[test]
fn breadcrumb_routes_through_scene_and_preserves_navigation_history() {
    let mut browser = ProjectBrowser::new();
    browser.set_model(model()).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    });
    browser.set_source_tree_visible(false);
    let id = browser.id();
    let breadcrumb_id = browser.panes.breadcrumb.id();
    let mut scene = UiScene::new(browser);
    let size = Vec2::new(900.0, 320.0);
    scene.update(size, UiInput::default());
    let bounds = scene
        .with_widget(id, |widget| {
            let browser = widget.as_any().downcast_ref::<ProjectBrowser>().unwrap();
            browser.panes.breadcrumb.item_bounds(1).unwrap()
        })
        .unwrap();
    let position = (bounds.min + bounds.max) * 0.5;
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            pointer_pressed: true,
            ..UiInput::default()
        },
    );
    let frame = scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );
    let actions: Vec<_> = frame
        .actions
        .iter()
        .filter(|action| action.source == breadcrumb_id && action.kind == UiActionKind::Activated)
        .collect();
    assert_eq!(
        actions.len(),
        1,
        "a breadcrumb is routed once as a child widget"
    );
    scene.with_widget_mut(id, |widget| {
        let browser = widget.as_any_mut().downcast_mut::<ProjectBrowser>().unwrap();
        let effects = browser.actions_from_ui(actions[0]);
        assert!(matches!(&effects[..], [ProjectBrowserAction::Explorer { source_id, action: ProjectExplorerAction::Select { key } }, ProjectBrowserAction::StateChanged] if source_id == "project" && key == "assets"));
        assert_eq!(browser.current_location().unwrap().entry_key, "assets");
        assert!(browser.go_back());
        assert_eq!(browser.current_location().unwrap().entry_key, "materials");
        assert!(browser.go_forward());
        assert_eq!(browser.current_location().unwrap().entry_key, "assets");
    }).unwrap();
}

#[test]
fn breadcrumb_rejects_stale_path_keys_and_ignores_action_index() {
    let mut browser = ProjectBrowser::new();
    let mut read_only = model();
    read_only.state = ProjectExplorerState::ReadOnly;
    browser.set_model(read_only).unwrap();
    browser.navigate_to(ProjectBrowserLocation {
        source_id: DEFAULT_SOURCE_ID.into(),
        entry_key: "materials".into(),
    });
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 320.0));
    let action = |entry: &str| {
        UiAction::new(browser.panes.breadcrumb.id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: usize::MAX,
                key: Some(UiSelectionKey::Text(tree_ui_key("project", entry))),
            },
        )
    };
    let parent = action("assets");
    let stale = action("materials");
    assert_eq!(browser.actions_from_ui(&parent).len(), 2);
    assert_eq!(browser.current_location().unwrap().entry_key, "assets");
    let before = browser.snapshot();
    assert!(browser.actions_from_ui(&stale).is_empty());
    assert_eq!(browser.snapshot(), before);
    let foreign = UiAction::new(browser.panes.breadcrumb.id(), UiActionKind::Activated).with_value(
        UiActionValue::Selection {
            index: 0,
            key: Some(UiSelectionKey::Text(tree_ui_key("library", "root"))),
        },
    );
    assert!(browser.actions_from_ui(&foreign).is_empty());
    assert_eq!(browser.snapshot(), before);
}

#[test]
fn rendered_browser_does_not_relayout_on_unrelated_pointer_motion() {
    fn assert_clean(widget: &dyn Widget) {
        assert_eq!(
            widget.invalidation(),
            WidgetInvalidation::Clean,
            "{} retained invalidation after rendering",
            widget.type_name()
        );
        widget.visit_children(&mut assert_clean);
    }
    let mut browser = ProjectBrowser::new();
    browser.set_model(model_with_three_assets()).unwrap();
    let mut scene = UiScene::new(browser);
    let size = Vec2::new(900., 360.);
    scene.update(size, UiInput::default());
    assert_clean(scene.root());
    for step in 0..12 {
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position: size + Vec2::new(20. + step as f32, 20.),
                    pressed: false,
                    released: false,
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            frame.timings.layout_passes, 0,
            "browser must not relayout while another canvas moves"
        );
        assert_clean(scene.root());
    }
}

#[test]
fn delete_context_menu_is_immediate_for_assets_and_folders_and_rejects_readonly() {
    let mut browser = ProjectBrowser::new();
    browser.layout(Vec2::ZERO, Vec2::new(900.0, 600.0));
    browser.set_model(model()).unwrap();
    for key in ["robot", "assets"] {
        let target = ProjectBrowserEntryRef {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: key.into(),
        };
        browser.open_context_menu(target, Vec2::ZERO);
        let input = UiAction::new(browser.context.menu.id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::StableId(browser.context.delete)),
            });
        let actions = browser.actions_from_ui(&input);
        assert_eq!(
            actions,
            vec![
                ProjectBrowserAction::Explorer {
                    source_id: DEFAULT_SOURCE_ID.into(),
                    action: ProjectExplorerAction::DeleteConfirmed { key: key.into() },
                },
                ProjectBrowserAction::StateChanged,
            ]
        );
        assert!(!browser.context.menu.is_visible());
        assert!(
            browser.actions_from_ui(&input).is_empty(),
            "closed menu cannot replay deletion"
        );
    }
    let mut readonly = model();
    readonly.state = ProjectExplorerState::ReadOnly;
    for item in &mut readonly.items {
        item.capabilities.delete = false;
    }
    browser.set_model(readonly).unwrap();
    browser.open_context_menu(
        ProjectBrowserEntryRef {
            source_id: DEFAULT_SOURCE_ID.into(),
            entry_key: "robot".into(),
        },
        Vec2::ZERO,
    );
    assert!(
        !browser
            .context.menu
            .items()
            .iter()
            .find(|item| item.id == browser.context.delete)
            .unwrap()
            .enabled
    );
    assert!(browser.request_selected_delete_action().is_none());
}
