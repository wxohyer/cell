use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{PrincipalContext, PrincipalId};
use cell_project::{
    ProjectCommand, ProjectCommandId, ProjectCommandRequest, ProjectEntryKind, ProjectEntryRef,
    ProjectEntrySnapshot, ProjectEntryState, ProjectHistoryState, ProjectRevision,
    ProjectSessionState, ProjectSnapshot,
};
use db::{AssetId, AssetKind, AssetPath, ProjectId};

#[test]
fn command_and_snapshot_json_roundtrip() {
    let mut ids = SequenceIdGenerator::default();
    let project: ProjectId = ids.generate();
    let asset: AssetId = ids.generate();
    let principal: PrincipalId = ids.generate();
    let command_id: ProjectCommandId = ids.generate();
    let request = ProjectCommandRequest {
        command_id,
        expected_revision: ProjectRevision::new(7),
        principal: PrincipalContext::new(principal),
        label: "Rename".into(),
        merge_key: Some("rename".into()),
        dry_run: false,
        command: ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: asset },
            name: "Main".into(),
        },
    };
    let json = serde_json::to_string(&request).unwrap();
    assert_eq!(
        serde_json::from_str::<ProjectCommandRequest>(&json).unwrap(),
        request
    );

    let snapshot = ProjectSnapshot::new(
        project,
        "Demo",
        ProjectRevision::new(7),
        ProjectSessionState::ReadOnly,
        ProjectHistoryState::default(),
        vec![
            ProjectEntrySnapshot {
                key: ProjectEntryRef::Asset { id: asset },
                parent: Some(ProjectEntryRef::Folder {
                    path: AssetPath::new("Blueprints").unwrap(),
                }),
                display_name: "Main".into(),
                relative_path: Some(AssetPath::new("Blueprints/Main.blueprint").unwrap()),
                kind: ProjectEntryKind::Asset {
                    asset_kind: AssetKind::Blueprint,
                },
                state: ProjectEntryState::Clean,
            },
            ProjectEntrySnapshot {
                key: ProjectEntryRef::Folder {
                    path: AssetPath::new("Blueprints").unwrap(),
                },
                parent: Some(ProjectEntryRef::Project { id: project }),
                display_name: "Blueprints".into(),
                relative_path: Some(AssetPath::new("Blueprints").unwrap()),
                kind: ProjectEntryKind::Folder,
                state: ProjectEntryState::Clean,
            },
        ],
    );
    assert!(matches!(snapshot.entries[0].kind, ProjectEntryKind::Folder));
    let json = serde_json::to_string(&snapshot).unwrap();
    assert_eq!(
        serde_json::from_str::<ProjectSnapshot>(&json).unwrap(),
        snapshot
    );
}
