#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::{asset::*, render_recipe::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandStatus, ProjectEntryRef, ProjectSessionCommandPort, ProjectSessionQueryPort,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::{RenderRecipeProjectAdapter, ThreeDResourceAdapter};
use std::{collections::BTreeMap, sync::Arc};

fn name(v: &str) -> SemanticName {
    if v.contains('.') {
        v.parse().unwrap()
    } else {
        format!("render_recipe.{v}").parse().unwrap()
    }
}
fn request(a: AssetId, rev: u64, intensity: f64) -> SemanticActionRequest {
    let mut settings = cell_3d::render_recipe::ProjectRecipeSettings::default();
    settings.trace.environment_intensity = intensity as f32;
    fn semantic(v: serde_json::Value) -> SemanticValue {
        use serde_json::Value as V;
        match v {
            V::Null => SemanticValue::Null,
            V::Bool(b) => SemanticValue::Bool(b),
            V::String(s) => SemanticValue::Text(s),
            V::Number(n) => n
                .as_i64()
                .map(SemanticValue::Integer)
                .unwrap_or_else(|| SemanticValue::Number(n.as_f64().unwrap())),
            V::Array(a) => SemanticValue::List(a.into_iter().map(semantic).collect()),
            V::Object(a) => SemanticValue::Object(
                a.into_iter()
                    .map(|(k, v)| (name(&format!("render_recipe.{k}")), semantic(v)))
                    .collect(),
            ),
        }
    }
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(998219).generate(),
        target: scene_editor::render_recipe_root_ref(a),
        operation: name("render_recipe.settings_set"),
        expected_revision: Some(rev),
        dry_run: false,
        arguments: BTreeMap::from([(
            name("render_recipe.settings"),
            semantic(serde_json::to_value(settings).unwrap()),
        )]),
    }
}
async fn author(s: &DesktopProjectSession, a: AssetId) -> cell_project::ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset: a,
            expected_project_revision: s.revision(),
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn open(root: &std::path::Path, mode: ProjectAccessMode) -> DesktopProjectSession {
    let s = DesktopProjectSession::open(root, mode).await.unwrap();
    s.register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
        .unwrap();
    s.register_domain_adapter(Arc::new(RenderRecipeProjectAdapter::new()))
        .unwrap();
    s
}
#[test]
fn recipe_project_prepare_cancel_noop_conflict_undo_redo_save_and_readonly_reopen() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("cell-render-recipe-actions-")
            .tempdir()
            .unwrap();
        let root = temporary.path().join("RenderRecipeActions.cell");
        let project = SequenceIdGenerator::new(819120).generate();
        let workspace = ProjectWorkspace::create(
            &root,
            ProjectManifest::new(project, "Render recipe actions"),
        )
        .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository = ResourceRepository::create(
            storage,
            SequenceIdGenerator::new(819120),
            "Render recipe actions",
        )
        .await
        .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let s = open(&root, ProjectAccessMode::Writable).await;
        let imported = s
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Studio.cellrenderrecipe".into(),
                    kind: scene_editor::render_recipe_asset_kind(),
                },
                "Create recipe",
            )
            .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        let a = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Studio.cellrenderrecipe").unwrap())
            .unwrap()
            .id;
        let before = author(&s, a).await;
        let history = s.history_state();
        let revision = s.revision();
        let noop = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 1.0),
            "No change".into(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert!(noop.is_none());
        assert_eq!(author(&s, a).await, before);
        assert_eq!(s.history_state(), history);
        let raw_noop = s
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, before.document.revision, 1.0),
                },
                "Raw no change",
            )
            .unwrap();
        assert_eq!(raw_noop.status, ProjectCommandStatus::Rejected);
        assert!(
            raw_noop
                .diagnostics
                .iter()
                .any(|d| d.message == RenderRecipeProjectAdapter::NO_CHANGE_MESSAGE)
        );
        assert_eq!(s.revision(), revision);
        assert_eq!(s.history_state(), history);
        assert_eq!(author(&s, a).await, before);
        let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(author(&s, a).await, before);
        assert_eq!(s.revision(), revision);
        assert_eq!(s.history_state(), history);
        drop(plan);
        assert_eq!(author(&s, a).await, before);
        let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let stale = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.8),
            "Stale recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let result = s.apply_prepared(plan).await.unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(s.history_state().undo_len, history.undo_len + 1);
        let changed = author(&s, a).await;
        assert!(changed.document.dirty);
        assert_eq!(changed.document.revision, before.document.revision + 1);
        let failure = s.apply_prepared(stale).await;
        assert!(
            failure.is_err()
                || failure
                    .as_ref()
                    .is_ok_and(|r| r.status != ProjectCommandStatus::Applied)
        );
        assert_eq!(author(&s, a).await, changed);
        for (command, expected) in [
            (ProjectCommand::Undo, &before.document),
            (ProjectCommand::Redo, &changed.document),
        ] {
            assert_eq!(
                s.execute_command(command, "History").unwrap().status,
                ProjectCommandStatus::Applied
            );
            let body = author(&s, a).await;
            assert_eq!(&body.document, expected);
        }
        assert_eq!(
            s.execute_command(ProjectCommand::Undo, "Undo for raw-equivalence")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let raw_baseline = author(&s, a).await;
        let raw = s
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: request(a, raw_baseline.document.revision, 0.9),
                },
                "Same recipe operation without preparation wrapper",
            )
            .unwrap();
        assert_eq!(raw.status, ProjectCommandStatus::Applied);
        let semantic = |r: &cell_project::ProjectCommandResult| {
            r.diff
                .changes
                .iter()
                .filter_map(|change| {
                    if let cell_project::ProjectChange::Semantic { diff, .. } = change {
                        Some(diff.clone())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(semantic(&raw), semantic(&result));
        assert_eq!(author(&s, a).await.document.bytes, changed.document.bytes);
        assert_eq!(
            s.execute_command(
                ProjectCommand::CommitWorkingCopy {
                    asset: a,
                    message: "Save recipe".into()
                },
                "Save"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&s, a).await;
        assert!(!saved.document.dirty);
        drop(s);
        let writer = open(&root, ProjectAccessMode::Writable).await;
        let writer_history = writer.history_state();
        let restored_writer = author(&writer, a).await;
        assert_eq!(restored_writer.document.bytes, saved.document.bytes);
        assert_eq!(writer.history_state(), writer_history);
        let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &writer,
            project,
            a,
            writer.revision(),
            request(a, restored_writer.document.revision, 0.3),
            "Edit reopened recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            writer.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            writer
                .execute_command(ProjectCommand::Undo, "Undo reopened edit")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            author(&writer, a).await.document.bytes,
            saved.document.bytes
        );
        drop(writer);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, a).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(restored.saved_revision, saved.saved_revision);
        assert!(!restored.document.dirty);
        let readonly_history = reopened.history_state();
        assert!(!readonly_history.can_undo && !readonly_history.can_redo);
        assert!(
            RenderRecipeProjectAdapter::prepare_render_recipe_action(
                &reopened,
                project,
                a,
                reopened.revision(),
                request(a, restored.document.revision, 0.3),
                "Read only".into(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert!(
            RenderRecipeProjectAdapter::prepare_render_recipe_action(
                &reopened,
                project,
                a,
                reopened.revision(),
                request(a, restored.document.revision, 0.9),
                "Read only no-op".into(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
        assert_eq!(author(&reopened, a).await, restored);
        assert_eq!(reopened.history_state(), readonly_history);
    });
}

async fn import_texture(s: &DesktopProjectSession, label: &str, format: PixelFormat) -> AssetRef {
    use cell_project::{
        CandidateAssetKey, ImportBudget, ImportCandidateAsset, ImportCandidateBlob,
        ImportCandidateGraph,
    };
    let context = OperationContext::default();
    let run = s
        .begin_import(ImportBudget::default(), s.revision(), context.clone())
        .await
        .unwrap();
    let raw = if format == PixelFormat::Rgba16Float {
        [0x00u8, 0x40, 0x00, 0x40, 0x00, 0x40, 0x00, 0x3c].repeat(4)
    } else {
        vec![255; 16]
    };
    let pixels = s
        .stage_import_blob(&run, &raw, context.clone())
        .await
        .unwrap();
    let texture = AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels/0".into(),
            blob: pixels.blob_id(),
            len: pixels.len(),
        }],
        mips: vec![TextureMip {
            width: 2,
            height: 2,
            chunks: vec![BlobSpan {
                role: "pixels/0".into(),
                offset: 0,
                len: raw.len() as u64,
            }],
        }],
    }));
    let key = CandidateAssetKey::new(label).unwrap();
    let candidate = ImportCandidateAsset {
        key: key.clone(),
        kind: db::AssetKind::Texture,
        path: AssetPath::new(format!("{label}.celltexture")).unwrap(),
        display_name: label.into(),
        tags: Default::default(),
        document: texture.encode().unwrap(),
        blobs: vec![ImportCandidateBlob {
            role: "pixels/0".into(),
            blob: pixels,
        }],
        bindings: BTreeMap::new(),
    };
    let seal = s.seal_import(&run, context.clone()).await.unwrap();
    let plan = s
        .prepare_import_graph(
            seal,
            ImportCandidateGraph {
                assets: vec![candidate],
                ..Default::default()
            },
            ProjectEntryRef::Project {
                id: s.manifest().project_id,
            },
            "Texture".into(),
            s.revision(),
            context,
        )
        .await
        .unwrap();
    let id = plan.preview().imported_assets[&key];
    assert_eq!(
        s.apply_prepared(plan).await.unwrap().status,
        ProjectCommandStatus::Applied
    );
    AssetRef {
        asset: id.asset,
        revision: id.revision,
    }
}

fn ref_request(
    a: AssetId,
    rev: u64,
    field: &str,
    value: serde_json::Value,
) -> SemanticActionRequest {
    fn semantic(v: serde_json::Value) -> SemanticValue {
        match v {
            serde_json::Value::Null => SemanticValue::Null,
            serde_json::Value::String(s) => SemanticValue::Text(s),
            serde_json::Value::Object(o) => SemanticValue::Object(
                o.into_iter()
                    .map(|(k, v)| (name(&format!("render_recipe.{k}")), semantic(v)))
                    .collect(),
            ),
            _ => panic!("reference-only fixture"),
        }
    }
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(772).generate(),
        target: scene_editor::render_recipe_root_ref(a),
        operation: name(&format!("render_recipe.{field}_set")),
        expected_revision: Some(rev),
        dry_run: false,
        arguments: BTreeMap::from([(name(&format!("render_recipe.{field}")), semantic(value))]),
    }
}
#[test]
fn recipe_project_exact_pins_wrong_kind_hdr_role_and_dependency_protection() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("recipe-refs-")
            .tempdir()
            .unwrap();
        let root = temporary.path().join("RecipeRefs.cell");
        let project = SequenceIdGenerator::new(773).generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Recipe references"))
                .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::new(773), "Recipe refs")
                .await
                .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let s = open(&root, ProjectAccessMode::Writable).await;
        assert_eq!(
            s.execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Studio.cellrenderrecipe".into(),
                    kind: scene_editor::render_recipe_asset_kind()
                },
                "Recipe"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let a = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Studio.cellrenderrecipe").unwrap())
            .unwrap()
            .id;
        let hdr = import_texture(&s, "HDR", PixelFormat::Rgba16Float).await;
        let rgba = import_texture(&s, "RGBA", PixelFormat::Rgba8Unorm).await;
        let model = AssetDocument::new(AssetData::Model(ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![],
            nodes: vec![ModelNode {
                id: LocalId::new("root").unwrap(),
                name: "Root".into(),
                parent: None,
                transform: Transform::default(),
                mesh: None,
            }],
            meshes: vec![],
            material_slots: vec![],
            lighting: None,
            skinning: None,
        }));
        assert_eq!(
            s.execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project { id: project },
                    files: vec![ProjectImportFile {
                        name: "Source.cellmodel".into(),
                        bytes: model.encode().unwrap()
                    }]
                },
                "Model"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let model_record = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Source.cellmodel").unwrap())
            .unwrap()
            .clone();
        let model_ref = AssetRef {
            asset: model_record.id,
            revision: model_record.current_revision,
        };
        // One complete form confirmation may change references and parameters
        // together. It must never become three independent writes/history entries.
        let original = author(&s, a).await;
        let initial_recipe = RenderRecipeAsset::decode(&original.document.bytes).unwrap();
        let mut definition = initial_recipe.definition();
        definition.source = RecipeSource::Model { model: model_ref };
        definition.environment = RecipeEnvironment::Texture {
            texture: hdr,
            mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
        };
        definition.settings.trace.environment_intensity = 3.;
        let source_arg = ref_request(
            a,
            original.document.revision,
            "source",
            serde_json::to_value(&definition.source).unwrap(),
        );
        let env_arg = ref_request(
            a,
            original.document.revision,
            "environment",
            serde_json::to_value(&definition.environment).unwrap(),
        );
        let settings_arg = request(a, original.document.revision, 3.);
        let whole = SemanticActionRequest {
            operation: name("render_recipe.definition_set"),
            arguments: BTreeMap::from([(
                name("render_recipe.definition"),
                SemanticValue::Object(BTreeMap::from([
                    (
                        name("render_recipe.source"),
                        source_arg.arguments[&name("render_recipe.source")].clone(),
                    ),
                    (
                        name("render_recipe.environment"),
                        env_arg.arguments[&name("render_recipe.environment")].clone(),
                    ),
                    (
                        name("render_recipe.settings"),
                        settings_arg.arguments[&name("render_recipe.settings")].clone(),
                    ),
                ])),
            )]),
            ..settings_arg
        };
        let history_before = s.history_state();
        let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
            &s,
            project,
            a,
            s.revision(),
            whole,
            "Apply entire recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(author(&s, a).await, original);
        assert_eq!(s.history_state(), history_before);
        assert_eq!(
            s.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(s.history_state().undo_len, history_before.undo_len + 1);
        assert_eq!(
            RenderRecipeAsset::decode(&author(&s, a).await.document.bytes)
                .unwrap()
                .definition(),
            definition
        );
        assert_eq!(
            s.execute_command(ProjectCommand::Undo, "Undo complete recipe")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(author(&s, a).await.document.bytes, original.document.bytes);
        assert_eq!(
            s.execute_command(ProjectCommand::Redo, "Redo complete recipe")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            RenderRecipeAsset::decode(&author(&s, a).await.document.bytes)
                .unwrap()
                .definition(),
            definition
        );
        assert_eq!(
            s.execute_command(
                ProjectCommand::Undo,
                "Restore for independent operation checks"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        for (field, value) in [
            (
                "source",
                serde_json::to_value(RecipeSource::Model { model: model_ref }).unwrap(),
            ),
            (
                "environment",
                serde_json::to_value(RecipeEnvironment::Texture {
                    texture: hdr,
                    mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
                })
                .unwrap(),
            ),
        ] {
            let baseline = author(&s, a).await;
            let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
                &s,
                project,
                a,
                s.revision(),
                ref_request(a, baseline.document.revision, field, value),
                "Bind".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                s.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        let baseline = author(&s, a).await;
        let history = s.history_state();
        let deleted = s
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: hdr.asset }],
                },
                "Reject dependent texture deletion",
            )
            .unwrap();
        assert_eq!(deleted.status, ProjectCommandStatus::Rejected);
        assert_eq!(author(&s, a).await, baseline);
        assert_eq!(s.history_state(), history);
        let mut ids = SequenceIdGenerator::new(775);
        for (field, value) in [
            (
                "source",
                serde_json::to_value(RecipeSource::Model { model: hdr }).unwrap(),
            ),
            (
                "environment",
                serde_json::to_value(RecipeEnvironment::Texture {
                    texture: rgba,
                    mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
                })
                .unwrap(),
            ),
            (
                "environment",
                serde_json::to_value(RecipeEnvironment::Texture {
                    texture: AssetRef {
                        asset: hdr.asset,
                        revision: model_ref.revision,
                    },
                    mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
                })
                .unwrap(),
            ),
            (
                "source",
                serde_json::to_value(RecipeSource::Model {
                    model: AssetRef {
                        asset: ids.generate(),
                        revision: None,
                    },
                })
                .unwrap(),
            ),
        ] {
            assert!(
                RenderRecipeProjectAdapter::prepare_render_recipe_action(
                    &s,
                    project,
                    a,
                    s.revision(),
                    ref_request(a, baseline.document.revision, field, value),
                    "Reject ref".into(),
                    OperationContext::default()
                )
                .await
                .is_err()
            );
            assert_eq!(author(&s, a).await, baseline);
            assert_eq!(s.history_state(), history);
        }
        assert_eq!(
            s.execute_command(
                ProjectCommand::CommitWorkingCopy {
                    asset: a,
                    message: "Save pinned recipe".into()
                },
                "Save"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&s, a).await;
        drop(s);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let got = RenderRecipeAsset::decode(&author(&reopened, a).await.document.bytes).unwrap();
        assert_eq!(got.source, RecipeSource::Model { model: model_ref });
        assert_eq!(
            got.environment,
            RecipeEnvironment::Texture {
                texture: hdr,
                mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
            }
        );
        assert_eq!(
            author(&reopened, a).await.document.bytes,
            saved.document.bytes
        );
    });
}

async fn package_fixture(root: &std::path::Path, seed: u128) -> DesktopProjectSession {
    let project = SequenceIdGenerator::new(seed).generate();
    let workspace = ProjectWorkspace::create(
        root,
        ProjectManifest::new(project, "Recipe package fixture"),
    )
    .unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository =
        ResourceRepository::create(storage, SequenceIdGenerator::new(seed), "Recipe package")
            .await
            .unwrap();
    let catalog = repository.catalog().clone();
    drop(repository);
    current_project::initialize_current(root, catalog).await;
    open(root, ProjectAccessMode::Writable).await
}
async fn assert_saved_recipe_closure(
    s: &DesktopProjectSession,
    recipe: AssetId,
    old_model: AssetRef,
    old_texture: AssetRef,
) -> RenderRecipeAsset {
    let catalog = s.current_catalog();
    let body = author(s, recipe).await;
    assert!(!body.document.dirty);
    let doc = RenderRecipeAsset::decode(&body.document.bytes).unwrap();
    let RecipeSource::Model { model } = doc.source else {
        panic!("Model source")
    };
    let RecipeEnvironment::Texture { texture, mapping } = doc.environment else {
        panic!("Texture environment")
    };
    assert_eq!(
        mapping,
        RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance
    );
    assert_ne!(model.asset, old_model.asset);
    assert_ne!(texture.asset, old_texture.asset);
    assert_ne!(model.revision, old_model.revision);
    assert_ne!(texture.revision, old_texture.revision);
    assert_eq!(catalog.assets[&model.asset].kind, db::AssetKind::Model);
    assert_eq!(catalog.assets[&texture.asset].kind, db::AssetKind::Texture);
    for r in [model, texture] {
        let revision = r.revision.expect("exact imported pin");
        assert_eq!(catalog.revisions[&revision].asset_id, r.asset);
        assert_eq!(catalog.assets[&r.asset].current_revision, Some(revision));
    }
    let revision = texture.revision.unwrap();
    let content = s
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: catalog.project_id,
                asset: texture.asset,
                revision,
                role: "content".into(),
                max_bytes: 1024 * 1024,
                expected_project_revision: Some(s.revision()),
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let texture_doc = AssetDocument::decode(&content.bytes).unwrap();
    let AssetData::Texture(t) = &texture_doc.data else {
        panic!("canonical texture")
    };
    assert_eq!(t.format, PixelFormat::Rgba16Float);
    for block in &t.blocks {
        let read = s
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: catalog.project_id,
                    asset: texture.asset,
                    revision,
                    role: block.role.clone(),
                    max_bytes: block.len,
                    expected_project_revision: Some(s.revision()),
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(
            read.bytes.as_slice(),
            [0x00u8, 0x40, 0x00, 0x40, 0x00, 0x40, 0x00, 0x3c]
                .repeat(4)
                .as_slice()
        );
        texture_doc.validate_blob(&block.role, &read.bytes).unwrap();
    }
    let edges: Vec<_> = catalog
        .dependencies
        .iter()
        .filter(|edge| edge.source == recipe)
        .collect();
    assert_eq!(edges.len(), 2);
    assert!(
        edges
            .iter()
            .any(|edge| edge.target == model.asset && edge.pinned_revision == model.revision)
    );
    assert!(
        edges
            .iter()
            .any(|edge| edge.target == texture.asset && edge.pinned_revision == texture.revision)
    );
    doc
}
#[test]
fn recipe_project_copy_and_portable_package_map_both_real_pins_save_reopen() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("recipe-package-")
            .tempdir()
            .unwrap();
        let source_root = temporary.path().join("Source.cell");
        let target_root = temporary.path().join("Target.cell");
        let source = package_fixture(&source_root, 801).await;
        let project = source.manifest().project_id;
        let source_model = AssetDocument::new(AssetData::Model(ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![],
            nodes: vec![ModelNode {
                id: LocalId::new("root").unwrap(),
                name: "Root".into(),
                parent: None,
                transform: Transform::default(),
                mesh: None,
            }],
            meshes: vec![],
            material_slots: vec![],
            lighting: None,
            skinning: None,
        }));
        assert_eq!(
            source
                .execute_command(
                    ProjectCommand::ImportFiles {
                        destination: ProjectEntryRef::Project { id: project },
                        files: vec![ProjectImportFile {
                            name: "Source.cellmodel".into(),
                            bytes: source_model.encode().unwrap()
                        }]
                    },
                    "Model"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let record = source
            .current_catalog()
            .asset_by_path(&AssetPath::new("Source.cellmodel").unwrap())
            .unwrap()
            .clone();
        let model = AssetRef {
            asset: record.id,
            revision: record.current_revision,
        };
        let texture = import_texture(&source, "Radiance", PixelFormat::Rgba16Float).await;
        assert_eq!(
            source
                .execute_command(
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project { id: project },
                        name: "Studio.cellrenderrecipe".into(),
                        kind: scene_editor::render_recipe_asset_kind()
                    },
                    "Recipe"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let recipe = source
            .current_catalog()
            .asset_by_path(&AssetPath::new("Studio.cellrenderrecipe").unwrap())
            .unwrap()
            .id;
        for (field, value) in [
            (
                "source",
                serde_json::to_value(RecipeSource::Model { model }).unwrap(),
            ),
            (
                "environment",
                serde_json::to_value(RecipeEnvironment::Texture {
                    texture,
                    mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
                })
                .unwrap(),
            ),
        ] {
            let baseline = author(&source, recipe).await;
            let plan = RenderRecipeProjectAdapter::prepare_render_recipe_action(
                &source,
                project,
                recipe,
                source.revision(),
                ref_request(recipe, baseline.document.revision, field, value),
                "Bind exact source".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(
                source.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        assert_eq!(
            source
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset: recipe,
                        message: "Save recipe before packaging".into()
                    },
                    "Save"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let original = author(&source, recipe).await;
        assert_eq!(
            source
                .execute_command(
                    ProjectCommand::CreateFolder {
                        parent: ProjectEntryRef::Project { id: project },
                        name: "Copies".into()
                    },
                    "Copy folder"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let before = source.current_catalog();
        let history = source.history_state();
        let copied = source
            .execute_command(
                ProjectCommand::DuplicateAssets {
                    assets: vec![recipe, model.asset, texture.asset],
                    destination: ProjectEntryRef::Folder {
                        path: AssetPath::new("Copies").unwrap(),
                    },
                },
                "Copy complete recipe closure",
            )
            .unwrap();
        assert_eq!(copied.status, ProjectCommandStatus::Applied, "{copied:?}");
        assert_eq!(source.history_state().undo_len, history.undo_len + 1);
        let after = source.current_catalog();
        let new: Vec<_> = after
            .assets
            .values()
            .filter(|r| !before.assets.contains_key(&r.id))
            .collect();
        assert_eq!(new.len(), 3);
        let copied_recipe = new
            .iter()
            .find(|r| r.kind == scene_editor::render_recipe_asset_kind())
            .unwrap()
            .id;
        let copied_doc = assert_saved_recipe_closure(&source, copied_recipe, model, texture).await;
        let retained = author(&source, recipe).await;
        assert_eq!(retained.document, original.document);
        assert_eq!(retained.references, original.references);
        assert_eq!(retained.saved_revision, original.saved_revision);
        let package = export_resource_package(
            &source,
            &[ProjectEntryRef::Asset { id: recipe }],
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(package.asset_count, 3);
        let target = package_fixture(&target_root, 811).await;
        let target_history = target.history_state();
        let imported = import_resource_package(
            &target,
            &package.bytes,
            ProjectEntryRef::Project {
                id: target.manifest().project_id,
            },
            target.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        assert_eq!(target.history_state().undo_len, target_history.undo_len + 1);
        let target_catalog = target.current_catalog();
        assert_eq!(target_catalog.assets.len(), 3);
        assert!(
            target_catalog
                .assets
                .keys()
                .all(|id| !after.assets.contains_key(id))
        );
        let imported_recipe = target_catalog
            .assets
            .values()
            .find(|r| r.kind == scene_editor::render_recipe_asset_kind())
            .unwrap()
            .id;
        let imported_doc =
            assert_saved_recipe_closure(&target, imported_recipe, model, texture).await;
        let imported_bytes = author(&target, imported_recipe).await.document.bytes;
        assert_eq!(
            target
                .execute_command(ProjectCommand::Undo, "Undo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(target.current_catalog().assets.is_empty());
        assert_eq!(
            target
                .execute_command(ProjectCommand::Redo, "Redo package")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            assert_saved_recipe_closure(&target, imported_recipe, model, texture).await,
            imported_doc
        );
        assert_eq!(
            target
                .execute_command(ProjectCommand::SaveAll, "Save imported package")
                .unwrap()
                .status,
            ProjectCommandStatus::Validated
        );
        drop(target);
        let target = open(&target_root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            assert_saved_recipe_closure(&target, imported_recipe, model, texture).await,
            imported_doc
        );
        assert_eq!(
            author(&target, imported_recipe).await.document.bytes,
            imported_bytes
        );
        drop(source);
        let source = open(&source_root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            assert_saved_recipe_closure(&source, copied_recipe, model, texture).await,
            copied_doc
        );
        assert_eq!(
            author(&source, recipe).await.document.bytes,
            original.document.bytes
        );
    });
}
