//! Source image classification belongs to the shared import command. These tests intentionally
//! use opaque bytes: decoding is a disposable preview concern, never Project's format authority.
#![cfg(not(target_arch = "wasm32"))]

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::{
    ProjectAccessMode, ProjectChange, ProjectCommand, ProjectCommandRequest, ProjectCommandResult,
    ProjectCommandStatus, ProjectEntryRef, ProjectImportFile, ProjectResourceBlobRequest,
    ProjectResourceSession, ProjectResourceState,
};
use cell_storage::{MemoryStorage, OperationContext, Storage};
use db::{AssetKind, AssetPath, HistoryLimits, ProjectId, ResourceCatalog};

struct Fixture {
    project: ProjectId,
    principal: PrincipalContext,
    commands: SequenceIdGenerator,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(1_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let scope: ScopePath = format!("project/{project}").parse().unwrap();
        let mut catalog = ResourceCatalog::new(project, "Image import commands");
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(10_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        Self {
            project,
            principal,
            commands: SequenceIdGenerator::new(100_000),
            session,
        }
    }

    async fn execute(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = ProjectCommandRequest {
            command_id: self.commands.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "Image import regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        self.session.execute(&request).await
    }

    async fn import(&mut self, files: Vec<ProjectImportFile>) -> ProjectCommandResult {
        self.execute(ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project { id: self.project },
            files,
        })
        .await
    }
}

fn file(name: &str) -> ProjectImportFile {
    ProjectImportFile {
        name: name.into(),
        bytes: format!("unchanged source bytes of {name}").into_bytes(),
    }
}

fn applied(result: &ProjectCommandResult) {
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.diagnostics
    );
}

#[test]
fn source_formats_share_one_import_history_and_reopen_preserves_explicit_asset_kinds() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        // Explicitly created Texture resources retain their authored kind during source import.
        let result = fixture
            .execute(ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: fixture.project,
                },
                name: "explicit-texture.tga".into(),
                kind: AssetKind::Texture,
            })
            .await;
        applied(&result);
        let explicit_texture = fixture
            .session
            .state()
            .catalog
            .assets
            .values()
            .next()
            .unwrap()
            .id;
        let names = [
            "a.png", "b.JPG", "c.jpeg", "d.bmp", "e.TGA", "f.webp", "g.gif", "h.tif", "i.TIFF",
            "j.hdr", "k.EXR", "l.dds", "m.KTX", "n.ktx2",
        ];
        let before_revision = fixture.session.revision();
        let before_history = fixture.session.history_state().undo_len;
        let result = fixture
            .import(names.iter().map(|name| file(name)).collect())
            .await;
        applied(&result);
        assert_eq!(
            fixture.session.revision().value(),
            before_revision.value() + 1
        );
        assert_eq!(fixture.session.history_state().undo_len, before_history + 1);
        assert_eq!(
            result
                .diff
                .changes
                .iter()
                .filter(|change| matches!(change, ProjectChange::EntryCreated { .. }))
                .count(),
            names.len()
        );
        let identities: Vec<_> = names
            .iter()
            .map(|name| {
                let asset = fixture
                    .session
                    .state()
                    .catalog
                    .asset_by_path(&AssetPath::new(*name).unwrap())
                    .unwrap();
                assert_eq!(asset.kind, AssetKind::Image, "{name}");
                assert_eq!(
                    fixture.session.state().working_copies[&asset.id]
                        .bytes
                        .as_slice(),
                    file(name).bytes
                );
                assert!(!fixture.session.state().working_copies[&asset.id].dirty);
                (*name, asset.id, asset.current_revision.unwrap())
            })
            .collect();
        applied(&fixture.execute(ProjectCommand::Undo).await);
        assert_eq!(fixture.session.state().catalog.assets.len(), 1);
        assert_eq!(
            fixture.session.state().catalog.assets[&explicit_texture].kind,
            AssetKind::Texture
        );
        applied(&fixture.execute(ProjectCommand::Redo).await);
        for (_, asset, revision) in &identities {
            assert_eq!(
                fixture.session.state().catalog.assets[asset].current_revision,
                Some(*revision)
            );
        }
        applied(
            &fixture
                .execute(ProjectCommand::CreateCheckpoint {
                    message: "Save imported image sources".into(),
                })
                .await,
        );
        let expected = fixture.session.state().clone();
        let expected_revision = fixture.session.revision();
        let reopened = ProjectResourceSession::open(
            fixture.session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(900_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state(), &expected);
        assert_eq!(reopened.revision(), expected_revision);
        assert_eq!(
            reopened.state().catalog.assets[&explicit_texture].kind,
            AssetKind::Texture
        );
        for (name, asset, revision) in identities {
            let blob = reopened
                .read_resource_blob(
                    &fixture.principal,
                    &ProjectResourceBlobRequest {
                        project: fixture.project,
                        asset,
                        revision,
                        role: "content".into(),
                        max_bytes: 128,
                        expected_project_revision: Some(expected_revision),
                    },
                    &OperationContext::default().with_budget(128),
                )
                .await
                .unwrap();
            assert_eq!(blob.bytes, file(name).bytes);
        }
        assert_eq!(
            reopened.state(),
            &expected,
            "preview reads never change author state"
        );
        assert!(!reopened.history_state().can_undo);
    });
}

#[test]
fn repeated_new_format_name_rejects_entire_batch_and_preserves_confirmed_sources() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        applied(&fixture.import(vec![file("confirmed.exr")]).await);
        let before = fixture.session.state().clone();
        let revision = fixture.session.revision();
        let history = fixture.session.history_state();
        let result = fixture
            .import(vec![
                file("first.webp"),
                file("duplicate.ktx2"),
                file("duplicate.ktx2"),
            ])
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.revision(), revision);
        assert_eq!(fixture.session.history_state(), history);
        assert!(result.diff.changes.is_empty());
        assert!(
            fixture
                .session
                .storage()
                .metadata(&"project://Content/first.webp".parse().unwrap())
                .is_err()
        );
        assert!(
            fixture
                .session
                .storage()
                .metadata(&"project://Content/duplicate.ktx2".parse().unwrap())
                .is_err()
        );
        let reopened = ProjectResourceSession::open(
            fixture.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(900_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(reopened.state(), &before);
        assert_eq!(reopened.revision(), revision);
        assert_eq!(
            reopened
                .storage()
                .read(
                    &"project://Content/confirmed.exr".parse().unwrap(),
                    &OperationContext::default()
                )
                .unwrap(),
            file("confirmed.exr").bytes,
        );
    });
}

#[test]
fn celltexture_still_requires_its_domain_adapter_and_cannot_partially_import_a_batch() {
    pollster::block_on(async {
        let mut fixture = Fixture::new().await;
        let before = fixture.session.state().clone();
        let revision = fixture.session.revision();
        let result = fixture
            .import(vec![file("raw.dds"), file("authored.celltexture")])
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Unsupported);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == cell_project::ProjectErrorCode::Unsupported)
        );
        assert!(result.diff.changes.is_empty());
        assert_eq!(fixture.session.state(), &before);
        assert_eq!(fixture.session.revision(), revision);
        assert!(!fixture.session.history_state().can_undo);
    });
}
