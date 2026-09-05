#![cfg(not(target_arch = "wasm32"))]

use cell_project::{
    DesktopProjectSession, DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand,
    ProjectCommandStatus, ProjectCreateRequest, ProjectEntryKind, ProjectEntryRef,
    ProjectEntryState, ProjectLocator, ProjectStoreProvider,
};
use db::{AssetKind, AssetPath};
use eui::{TreeViewState, UiAction, UiActionKind, UiActionValue, UiSelectionKey};
use eui_components::{ProjectExplorer, ProjectExplorerAction, ProjectExplorerItemState};
use eui_project::{ProjectExplorerHarness, entry_key};
use std::sync::Arc;

#[test]
fn readonly_reopen_keeps_real_assets_browsable_without_mutation_actions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Browse.cell");
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user"));
    drop(
        pollster::block_on(provider.create_project(ProjectCreateRequest {
            name: "Browse".into(),
            locator: Some(ProjectLocator::DesktopPath(root.clone())),
        }))
        .unwrap(),
    );
    let folder = ProjectEntryRef::Folder {
        path: AssetPath::new("BrowseFixture").unwrap(),
    };
    {
        let writable = pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::Writable,
        ))
        .unwrap();
        for command in [
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: writable.manifest().project_id,
                },
                name: "BrowseFixture".into(),
            },
            ProjectCommand::CreateAsset {
                parent: folder.clone(),
                name: "Lesson.document".into(),
                kind: AssetKind::Document,
            },
        ] {
            assert_eq!(
                writable
                    .execute_command(command, "Seed browsing fixture")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied,
            );
        }
    }

    let readonly = Arc::new(
        pollster::block_on(DesktopProjectSession::open(
            &root,
            ProjectAccessMode::ReadOnly,
        ))
        .unwrap(),
    );
    let snapshot = readonly.current_explorer_snapshot();
    let asset = snapshot
        .entries
        .iter()
        .find(|entry| {
            entry.relative_path.as_ref().map(AssetPath::as_str)
                == Some("BrowseFixture/Lesson.document")
        })
        .expect("the persisted asset must survive readonly reopening");
    assert!(matches!(asset.kind, ProjectEntryKind::Asset { .. }));
    assert_eq!(asset.parent.as_ref(), Some(&folder));
    assert_eq!(asset.state, ProjectEntryState::ReadOnly);
    let asset_key = entry_key(&asset.key);
    let folder_key = entry_key(&folder);
    let harness = ProjectExplorerHarness::from_session(readonly.clone(), None);
    let mut explorer = ProjectExplorer::new();
    explorer.set_model(harness.model().clone()).unwrap();

    for item in &harness.model().items {
        assert_eq!(item.state, ProjectExplorerItemState::ReadOnly);
        assert!(
            item.capabilities.select,
            "{} must remain selectable",
            item.key
        );
        assert!(!item.capabilities.create, "{} cannot create", item.key);
        assert!(!item.capabilities.rename, "{} cannot rename", item.key);
        assert!(
            !item.capabilities.duplicate,
            "{} cannot duplicate",
            item.key
        );
        assert!(!item.capabilities.delete, "{} cannot delete", item.key);
        explorer.restore_tree_state(&TreeViewState {
            selected_key: Some(item.key.clone()),
            expanded_keys: Vec::new(),
        });
        assert_eq!(explorer.selected_keys(), vec![item.key.clone()]);
        assert!(explorer.begin_selected_rename_action().is_none());
        assert!(explorer.selected_duplicate_action().is_none());
        assert!(explorer.request_selected_delete_action().is_none());
    }

    for (key, openable) in [(&asset_key, true), (&folder_key, false)] {
        let index = harness
            .model()
            .items
            .iter()
            .position(|item| &item.key == key)
            .unwrap();
        assert_eq!(harness.model().items[index].capabilities.open, openable);
        let selection = UiAction::new(explorer.tree_id(), UiActionKind::SelectionChanged)
            .with_value(UiActionValue::Selection {
                index,
                key: Some(UiSelectionKey::Text(key.clone())),
            });
        let expected = if openable {
            vec![
                ProjectExplorerAction::Select { key: key.clone() },
                ProjectExplorerAction::OpenPreview { key: key.clone() },
            ]
        } else {
            vec![ProjectExplorerAction::Select { key: key.clone() }]
        };
        assert_eq!(explorer.actions_from_ui(&selection), expected);
        let activation = UiAction::new(explorer.tree_id(), UiActionKind::Activated)
            .with_value(selection.value.clone());
        let expected = if openable {
            vec![ProjectExplorerAction::OpenPinned { key: key.clone() }]
        } else {
            Vec::new()
        };
        assert_eq!(explorer.actions_from_ui(&activation), expected);
    }
    assert_eq!(readonly.current_explorer_snapshot(), snapshot);
}
