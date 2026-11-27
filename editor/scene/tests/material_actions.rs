#![cfg(not(target_arch = "wasm32"))]
#[path = "support/current_project.rs"]
mod current_project;
use cell_3d::asset::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand,
    ProjectCommandStatus, ProjectEntryRef, ProjectSessionCommandPort, ProjectSessionQueryPort,
};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
use db::{AssetId, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use scene_editor::ThreeDResourceAdapter;
use std::{collections::BTreeMap, sync::Arc};

fn name(v: &str) -> SemanticName {
    if v.contains('.') {
        v.parse().unwrap()
    } else {
        format!("material.{v}").parse().unwrap()
    }
}
fn doc() -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.11, 0.2, 0.3, 0.4],
            metallic: 0.2,
            roughness: 0.6,
            emissive: [4., 0., 0.],
            normal_scale: 2.,
            occlusion_strength: 0.7,
            extensions: PbrExtensions {
                sheen: Default::default(),
                ior: 0.,
                specular_weight: 0.4,
                specular_color: [2., 0.3, 1.],
                transmission: Default::default(),
                clearcoat: Default::default(),
                volume: Default::default(),
                anisotropy: Default::default(),
                subsurface: Default::default(),
            },
        },
        alpha: AlphaMode::Blend,
        double_sided: true,
        textures: vec![],
    }))
}
fn request(a: AssetId, rev: u64, metallic: f64) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(998219).generate(),
        target: ThreeDResourceAdapter::material_root_ref(a),
        operation: name("material.pbr_parameters_set"),
        expected_revision: Some(rev),
        dry_run: false,
        arguments: BTreeMap::from([(
            name("material.parameters"),
            SemanticValue::Object(BTreeMap::from([
                (
                    name("base_color"),
                    SemanticValue::List([0.11, 0.2, 0.3, 0.4].map(SemanticValue::Number).to_vec()),
                ),
                (name("metallic"), SemanticValue::Number(metallic)),
                (name("roughness"), SemanticValue::Number(0.6)),
                (
                    name("emissive"),
                    SemanticValue::List([4., 0., 0.].map(SemanticValue::Number).to_vec()),
                ),
                (name("normal_scale"), SemanticValue::Number(2.)),
                (name("occlusion_strength"), SemanticValue::Number(0.7)),
            ])),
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
    s
}
#[test]
fn project_prepare_cancel_noop_conflict_undo_redo_save_and_readonly_reopen() {
    exercise_parameter_project(request);
}
#[test]
fn extension_operation_prepare_raw_equivalence_conflict_history_save_and_feature_off_reopen() {
    exercise_parameter_project(extension_request);
}
fn extension_request(asset: AssetId, revision: u64, value: f64) -> SemanticActionRequest {
    extension_value_request(
        asset,
        revision,
        PbrExtensions {
            sheen: Default::default(),
            ior: 0.,
            specular_weight: 0.4,
            specular_color: [value * 10., 0.3, 1.],
            transmission: Default::default(),
            clearcoat: Default::default(),
            volume: Default::default(),
            anisotropy: Default::default(),
            subsurface: Default::default(),
        },
    )
}
fn extension_value_request(
    asset: AssetId,
    revision: u64,
    value: PbrExtensions,
) -> SemanticActionRequest {
    let mut request = request(asset, revision, 0.2);
    request.operation = name("material.pbr_extensions_set");
    request.arguments = BTreeMap::from([(
        name("material.extensions"),
        SemanticValue::Object(BTreeMap::from([
            (name("ior"), SemanticValue::Number(value.ior)),
            (
                name("specular_weight"),
                SemanticValue::Number(value.specular_weight),
            ),
            (
                name("specular_color"),
                SemanticValue::List(value.specular_color.map(SemanticValue::Number).to_vec()),
            ),
        ])),
    )]);
    request
}
fn exercise_parameter_project(request: fn(AssetId, u64, f64) -> SemanticActionRequest) {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("cell-material-actions-")
            .tempdir()
            .unwrap();
        let root = temporary.path().join("MaterialActions.cell");
        let project = SequenceIdGenerator::new(819120).generate();
        let workspace =
            ProjectWorkspace::create(&root, ProjectManifest::new(project, "Material actions"))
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
            "Material actions",
        )
        .await
        .unwrap();
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root, catalog).await;
        let s = open(&root, ProjectAccessMode::Writable).await;
        let imported = s
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project { id: project },
                    files: vec![cell_project::ProjectImportFile {
                        name: "Paint.cellmaterial".into(),
                        bytes: doc().encode().unwrap(),
                    }],
                },
                "Import material",
            )
            .unwrap();
        assert_eq!(
            imported.status,
            ProjectCommandStatus::Applied,
            "{imported:?}"
        );
        let a = s
            .current_catalog()
            .asset_by_path(&AssetPath::new("Paint.cellmaterial").unwrap())
            .unwrap()
            .id;
        let before = author(&s, a).await;
        let history = s.history_state();
        let revision = s.revision();
        let noop = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.2),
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
                    request: request(a, before.document.revision, 0.2),
                },
                "Raw no change",
            )
            .unwrap();
        assert_eq!(raw_noop.status, ProjectCommandStatus::Rejected);
        assert!(
            raw_noop
                .diagnostics
                .iter()
                .any(|d| d.message == ThreeDResourceAdapter::MATERIAL_NO_CHANGE_MESSAGE)
        );
        assert_eq!(s.revision(), revision);
        assert_eq!(s.history_state(), history);
        assert_eq!(author(&s, a).await, before);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change PBR".into(),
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
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.9),
            "Change PBR".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let stale = ThreeDResourceAdapter::prepare_material_action(
            &s,
            project,
            a,
            revision,
            request(a, before.document.revision, 0.8),
            "Stale PBR".into(),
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
                "Same PBR operation without preparation wrapper",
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
                    message: "Save PBR".into()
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
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &writer,
            project,
            a,
            writer.revision(),
            request(a, restored_writer.document.revision, 0.3),
            "Edit reopened Material".into(),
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
            ThreeDResourceAdapter::prepare_material_action(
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
        assert_eq!(author(&reopened, a).await, restored);
        assert_eq!(reopened.history_state(), readonly_history);
    });
}

async fn material_project(root: &std::path::Path) -> (DesktopProjectSession, AssetId) {
    let project = SequenceIdGenerator::new(829120).generate();
    let workspace =
        ProjectWorkspace::create(root, ProjectManifest::new(project, "Texture actions")).unwrap();
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .unwrap();
    let repository =
        ResourceRepository::create(storage, SequenceIdGenerator::new(829120), "Texture actions")
            .await
            .unwrap();
    let catalog = repository.catalog().clone();
    drop(repository);
    current_project::initialize_current(root, catalog).await;
    let s = open(root, ProjectAccessMode::Writable).await;
    assert_eq!(
        s.execute_command(
            ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: vec![cell_project::ProjectImportFile {
                    name: "Paint.cellmaterial".into(),
                    bytes: doc().encode().unwrap()
                }]
            },
            "Material"
        )
        .unwrap()
        .status,
        ProjectCommandStatus::Applied
    );
    let asset = s
        .current_catalog()
        .asset_by_path(&AssetPath::new("Paint.cellmaterial").unwrap())
        .unwrap()
        .id;
    (s, asset)
}
async fn import_texture(s: &DesktopProjectSession, label: &str) -> AssetRef {
    use cell_project::{
        CandidateAssetKey, ImportBudget, ImportCandidateAsset, ImportCandidateBlob,
        ImportCandidateGraph,
    };
    let context = OperationContext::default();
    let run = s
        .begin_import(ImportBudget::default(), s.revision(), context.clone())
        .await
        .unwrap();
    let pixels = s
        .stage_import_blob(&run, &[255; 16], context.clone())
        .await
        .unwrap();
    let texture = AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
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
                len: 16,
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
fn binding(texture: AssetRef, usage: TextureUsage) -> TextureBinding {
    let (color_space, channels) = match usage {
        TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
        TextureUsage::MetallicRoughness => (
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
        TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
        TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
        TextureUsage::SpecularColor | TextureUsage::Emissive => {
            (ColorSpace::Srgb, TextureChannels::Rgb)
        }
        TextureUsage::MatCap => unreachable!(),
    };
    TextureBinding {
        id: LocalId::new("ignored-client-template").unwrap(),
        texture,
        usage,
        color_space,
        channels,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}
fn texture_request(
    asset: AssetId,
    revision: u64,
    operation: &str,
    binding: &TextureBinding,
) -> SemanticActionRequest {
    let value = match operation {
        "add" => Some(ThreeDResourceAdapter::material_texture_binding_add_value(binding).unwrap()),
        "set" => Some(ThreeDResourceAdapter::material_texture_binding_set_value(binding).unwrap()),
        "remove" => None,
        _ => unreachable!(),
    };
    SemanticActionRequest {
        request_id: SequenceIdGenerator::new(89301).generate(),
        target: if operation == "add" {
            ThreeDResourceAdapter::material_root_ref(asset)
        } else {
            ThreeDResourceAdapter::material_texture_binding_ref(asset, &binding.id)
        },
        operation: name(&format!("material.texture_binding_{operation}")),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: value
            .map(|v| BTreeMap::from([(name("binding"), v)]))
            .unwrap_or_default(),
    }
}
fn bindings(author: &cell_project::ProjectAuthorDocument) -> Vec<TextureBinding> {
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!("material")
    };
    material.textures
}
async fn prepare_texture(
    s: &DesktopProjectSession,
    asset: AssetId,
    operation: &str,
    binding: &TextureBinding,
) -> Option<cell_project::ProjectPreparedCommand> {
    let revision = author(s, asset).await.document.revision;
    ThreeDResourceAdapter::prepare_material_action(
        s,
        s.manifest().project_id,
        asset,
        s.revision(),
        texture_request(asset, revision, operation, binding),
        "Texture action".into(),
        OperationContext::default(),
    )
    .await
    .unwrap()
}
async fn reject_texture(s: &DesktopProjectSession, asset: AssetId, request: SemanticActionRequest) {
    let before = author(s, asset).await;
    let revision = s.revision();
    let history = s.history_state();
    let result = s
        .execute_command(
            ProjectCommand::ApplySemanticAction { asset, request },
            "Invalid binding",
        )
        .unwrap();
    assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
    assert_eq!(author(s, asset).await, before);
    assert_eq!(s.revision(), revision);
    assert_eq!(s.history_state(), history);
}
#[test]
fn project_texture_actions_use_saved_sources_complete_diffs_and_persistent_server_identity() {
    pollster::block_on(async {
        let temp = tempfile::Builder::new()
            .prefix("cell-texture-actions-")
            .tempdir()
            .unwrap();
        let root = temp.path().join("TextureActions.cell");
        let (s, asset) = material_project(&root).await;
        let texture = import_texture(&s, "Pixels").await;
        let other = import_texture(&s, "Other").await;
        assert!(texture.revision.is_some());
        let template = binding(texture, TextureUsage::BaseColor);
        let initial = author(&s, asset).await;
        let initial_history = s.history_state();
        let cancelled = prepare_texture(&s, asset, "add", &template).await.unwrap();
        assert_eq!(author(&s, asset).await, initial);
        assert_eq!(s.history_state(), initial_history);
        drop(cancelled);
        let plan = prepare_texture(&s, asset, "add", &template).await.unwrap();
        let stale = prepare_texture(&s, asset, "add", &template).await.unwrap();
        let changes = plan
            .preview()
            .changes
            .iter()
            .filter_map(|c| {
                if let cell_project::ProjectChange::Semantic { diff, .. } = c {
                    Some(diff)
                } else {
                    None
                }
            })
            .flat_map(|d| &d.changes)
            .collect::<Vec<_>>();
        assert!(
            changes
                .iter()
                .any(|c| matches!(c, cell_semantics::SemanticChange::NodeAdded { .. }))
        );
        assert!(
            changes
                .iter()
                .any(|c| matches!(c, cell_semantics::SemanticChange::NodeAdded { node } if node.relations.len() == 3))
        );
        assert!(changes.iter().any(|c| matches!(c, cell_semantics::SemanticChange::PropertyChanged { property, .. } if *property == name("texture_order"))));
        assert_eq!(
            s.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(s.history_state().undo_len, initial_history.undo_len + 1);
        let added = author(&s, asset).await;
        let base = bindings(&added)[0].clone();
        assert_ne!(base.id, template.id);
        assert_eq!(base.id.as_str().len(), 119);
        let stale_result = s.apply_prepared(stale).await;
        assert!(
            stale_result.is_err()
                || stale_result.is_ok_and(|r| r.status != ProjectCommandStatus::Applied)
        );
        assert_eq!(author(&s, asset).await, added);
        for (command, expected) in [
            (ProjectCommand::Undo, &initial.document),
            (ProjectCommand::Redo, &added.document),
        ] {
            assert_eq!(
                s.execute_command(command, "Texture history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&s, asset).await.document, expected);
        }
        reject_texture(
            &s,
            asset,
            texture_request(asset, added.document.revision, "add", &template),
        )
        .await;
        for usage in [
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ] {
            let mut b = binding(texture, usage);
            if usage == TextureUsage::Normal {
                b.texture.revision = None;
            }
            let plan = prepare_texture(&s, asset, "add", &b).await.unwrap();
            assert_eq!(
                s.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        let seven = author(&s, asset).await;
        let original_bindings = bindings(&seven);
        assert_eq!(original_bindings.len(), 7);
        let mut changed = original_bindings[2].clone();
        changed.texture = other;
        changed.uv_set = 3;
        changed.transform = TextureTransform {
            offset: [-2., 8.],
            scale: [0., -3.],
            rotation: -9.,
        };
        changed.sampler = Sampler {
            wrap_u: WrapMode::ClampToEdge,
            wrap_v: WrapMode::MirroredRepeat,
            min: FilterMode::Nearest,
            mag: FilterMode::Nearest,
            mip: Some(FilterMode::Linear),
        };
        let plan = prepare_texture(&s, asset, "set", &changed).await.unwrap();
        assert_eq!(
            s.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let set = author(&s, asset).await;
        for (command, expected) in [
            (ProjectCommand::Undo, &seven.document),
            (ProjectCommand::Redo, &set.document),
        ] {
            assert_eq!(
                s.execute_command(command, "Set binding history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&s, asset).await.document, expected);
        }
        let mut expected = original_bindings.clone();
        expected[2] = changed.clone();
        assert_eq!(bindings(&set), expected);
        let history = s.history_state();
        let revision = s.revision();
        assert!(prepare_texture(&s, asset, "set", &changed).await.is_none());
        reject_texture(
            &s,
            asset,
            texture_request(asset, set.document.revision, "set", &changed),
        )
        .await;
        assert_eq!(s.history_state(), history);
        assert_eq!(s.revision(), revision);
        let mut wrong_pin = changed.clone();
        wrong_pin.texture.revision = texture.revision;
        reject_texture(
            &s,
            asset,
            texture_request(asset, set.document.revision, "set", &wrong_pin),
        )
        .await;
        let mut wrong_kind = changed.clone();
        wrong_kind.texture = AssetRef {
            asset,
            revision: None,
        };
        reject_texture(
            &s,
            asset,
            texture_request(asset, set.document.revision, "set", &wrong_kind),
        )
        .await;
        let mut dry = texture_request(asset, set.document.revision, "remove", &changed);
        dry.dry_run = true;
        reject_texture(&s, asset, dry).await;
        let remove = prepare_texture(&s, asset, "remove", &base).await.unwrap();
        assert_eq!(
            s.apply_prepared(remove).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let removed = author(&s, asset).await;
        for (command, expected) in [
            (ProjectCommand::Undo, &set.document),
            (ProjectCommand::Redo, &removed.document),
        ] {
            assert_eq!(
                s.execute_command(command, "Remove binding history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&s, asset).await.document, expected);
        }
        let mut stolen = texture_request(asset, removed.document.revision, "add", &base);
        stolen.arguments.insert(
            name("binding"),
            ThreeDResourceAdapter::material_texture_binding_set_value(&base).unwrap(),
        );
        reject_texture(&s, asset, stolen).await;
        reject_texture(
            &s,
            asset,
            texture_request(asset, removed.document.revision, "set", &base),
        )
        .await;
        let add = prepare_texture(&s, asset, "add", &template).await.unwrap();
        assert_eq!(
            s.apply_prepared(add).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let reborn = bindings(&author(&s, asset).await).last().unwrap().clone();
        assert_ne!(reborn.id, base.id);
        assert_eq!(
            s.execute_command(ProjectCommand::Undo, "Undo new binding")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let add = prepare_texture(&s, asset, "add", &template).await.unwrap();
        assert_eq!(
            s.apply_prepared(add).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let after_branch = author(&s, asset).await;
        let branch_id = bindings(&after_branch).last().unwrap().id.clone();
        assert_ne!(branch_id, reborn.id);
        assert_ne!(branch_id, base.id);
        assert_eq!(
            s.execute_command(
                ProjectCommand::CommitWorkingCopy {
                    asset,
                    message: "Save textures".into()
                },
                "Save"
            )
            .unwrap()
            .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&s, asset).await;
        assert!(!saved.document.dirty);
        let deleted = s
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: texture.asset }],
                },
                "Delete referenced texture",
            )
            .unwrap();
        assert_eq!(deleted.status, ProjectCommandStatus::Rejected);
        drop(s);
        let writer = open(&root, ProjectAccessMode::Writable).await;
        assert_eq!(
            author(&writer, asset).await.document.bytes,
            saved.document.bytes
        );
        let plan = prepare_texture(&writer, asset, "remove", bindings(&saved).last().unwrap())
            .await
            .unwrap();
        assert_eq!(
            writer.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let plan = prepare_texture(&writer, asset, "add", &template)
            .await
            .unwrap();
        assert_eq!(
            writer.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_ne!(
            bindings(&author(&writer, asset).await).last().unwrap().id,
            branch_id
        );
        for _ in 0..2 {
            assert_eq!(
                writer
                    .execute_command(ProjectCommand::Undo, "Restore saved binding state")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
        }
        assert_eq!(
            author(&writer, asset).await.document.bytes,
            saved.document.bytes
        );
        drop(writer);
        let readonly = open(&root, ProjectAccessMode::ReadOnly).await;
        assert_eq!(
            author(&readonly, asset).await.document.bytes,
            saved.document.bytes
        );
        let read = author(&readonly, asset).await;
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &readonly,
                readonly.manifest().project_id,
                asset,
                readonly.revision(),
                texture_request(asset, read.document.revision, "set", &bindings(&saved)[0]),
                "Readonly".into(),
                OperationContext::default()
            )
            .await
            .is_err()
        );
    });
}

#[test]
fn project_texture_sources_require_asset_view_actual_texture_body_and_exact_owned_pin() {
    exercise_texture_source_permissions(false);
}
#[test]
fn definition_sources_require_asset_view_actual_texture_body_and_exact_owned_pin() {
    exercise_texture_source_permissions(true);
}
fn exercise_texture_source_permissions(aggregate: bool) {
    use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
    use cell_project::{
        ProjectCommandRequest, ProjectResourceSession, ProjectResourceState, ProjectWorkingCopy,
    };
    use cell_storage::{MemoryStorage, Storage, VirtualPath};
    use db::{AssetKind, BlobId, HistoryLimits, ResourceCatalog};
    pollster::block_on(async {
        for case in [
            "allowed",
            "denied-view",
            "denied-edit",
            "wrong-body",
            "missing-source",
            "wrong-owner",
            "old-pin",
        ] {
            let mut ids = SequenceIdGenerator::new(890120);
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = ResourceCatalog::new(ids.generate(), "Source validation");
            let material: AssetId = ids.generate();
            let texture: AssetId = ids.generate();
            let old_pin = ids.generate();
            let texture_pin = ids.generate();
            let material_pin = ids.generate();
            let storage = MemoryStorage::default();
            let now = chrono::Utc::now();
            let pixel_hash = BlobId::for_bytes(&[255; 16]);
            let valid_texture = AssetDocument::new(AssetData::Texture(TextureAsset {
                encoding: cell_3d::asset::TextureEncoding::Raw,
                format: PixelFormat::Rgba8Unorm,
                origin: PixelOrigin::TopLeft,
                blocks: vec![DataBlock {
                    role: "pixels/0".into(),
                    blob: pixel_hash,
                    len: 16,
                }],
                mips: vec![TextureMip {
                    width: 2,
                    height: 2,
                    chunks: vec![BlobSpan {
                        role: "pixels/0".into(),
                        offset: 0,
                        len: 16,
                    }],
                }],
            }))
            .encode()
            .unwrap();
            for (asset, kind, pin, path) in [
                (
                    material,
                    AssetKind::Material,
                    material_pin,
                    "Paint.cellmaterial",
                ),
                (
                    texture,
                    AssetKind::Texture,
                    texture_pin,
                    "Pixels.celltexture",
                ),
            ] {
                catalog.assets.insert(
                    asset,
                    db::AssetRecord {
                        id: asset,
                        kind,
                        path: AssetPath::new(path).unwrap(),
                        display_name: path.into(),
                        tags: Default::default(),
                        current_revision: Some(pin),
                        created_at: now,
                        updated_at: now,
                    },
                );
            }
            for (asset, pin, bytes, parent) in [
                (material, material_pin, doc().encode().unwrap(), None),
                (texture, old_pin, valid_texture.clone(), None),
                (
                    texture,
                    texture_pin,
                    if case == "wrong-body" || case == "old-pin" {
                        doc().encode().unwrap()
                    } else {
                        valid_texture
                    },
                    Some(old_pin),
                ),
            ] {
                let hash = BlobId::for_bytes(&bytes);
                let hex = hash.hex();
                storage
                    .write_atomic(
                        &VirtualPath::new(
                            StorageScheme::Project,
                            format!(".cell/objects/{}/{hex}", &hex[..2]),
                        )
                        .unwrap(),
                        &bytes,
                        &OperationContext::default(),
                    )
                    .unwrap();
                catalog.revisions.insert(
                    pin,
                    db::AssetRevision {
                        id: pin,
                        asset_id: asset,
                        parent,
                        author: principal.principal(),
                        created_at: now,
                        message: "Source fixture".into(),
                        blobs: vec![db::BlobReference {
                            role: "content".into(),
                            blob: hash,
                            len: bytes.len() as u64,
                        }],
                    },
                );
            }
            for capability in ["asset.view", "project.domain.edit"] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            if case == "denied-view" || case == "denied-edit" {
                let (capability, asset) = if case == "denied-view" {
                    ("asset.view", texture)
                } else {
                    ("project.domain.edit", material)
                };
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        db::asset_scope(&catalog, asset).unwrap(),
                        Effect::Deny,
                    ))
                    .unwrap();
            }
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            state.working_copies.insert(
                material,
                ProjectWorkingCopy {
                    domain: "cell.resource3d".into(),
                    revision: 7,
                    bytes: doc().encode().unwrap().into(),
                    dirty: false,
                },
            );
            let mut session = ProjectResourceSession::create(
                storage,
                state,
                ProjectAccessMode::Writable,
                ids.clone(),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
                .unwrap();
            let reference = AssetRef {
                asset: if case == "missing-source" {
                    ids.generate()
                } else {
                    texture
                },
                revision: Some(if case == "wrong-owner" {
                    material_pin
                } else if case == "old-pin" {
                    old_pin
                } else {
                    texture_pin
                }),
            };
            let request = ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Source test".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: material,
                    request: if aggregate {
                        let AssetData::Material(baseline) = doc().data else {
                            unreachable!()
                        };
                        let mut edit =
                            scene_editor::MaterialDefinitionEdit::from_material(&baseline).unwrap();
                        let mut new_binding = scene_editor::MaterialTextureBindingEdit::from(
                            &binding(reference, TextureUsage::BaseColor),
                        );
                        new_binding.existing_id = None;
                        edit.textures.push(new_binding);
                        edit.semantic_request(material, 7, ids.generate()).unwrap()
                    } else {
                        texture_request(
                            material,
                            7,
                            "add",
                            &binding(reference, TextureUsage::BaseColor),
                        )
                    },
                },
            };
            let before = session.state().clone();
            let history = session.history_state();
            let revision = session.revision();
            let result = session.prepare_command(&request).await;
            if case == "allowed" || case == "old-pin" {
                let prepared = result.unwrap_or_else(|error| panic!("{case}: {error:?}"));
                assert_eq!(session.state(), &before);
                assert_eq!(
                    session.apply_prepared(prepared).await.status,
                    ProjectCommandStatus::Applied
                );
                let body = &session.state().working_copies[&material].bytes;
                let AssetData::Material(value) = AssetDocument::decode(body).unwrap().data else {
                    panic!("material")
                };
                assert_eq!(value.textures[0].texture, reference);
            } else {
                assert!(result.is_err(), "{case} accepted");
                let error = result.err().unwrap();
                if case.starts_with("denied-") {
                    assert_eq!(
                        error.code,
                        cell_project::ProjectErrorCode::PermissionDenied,
                        "{case}: {error:?}"
                    );
                }
                assert_eq!(session.state(), &before);
                assert_eq!(session.history_state(), history);
                assert_eq!(session.revision(), revision);
            }
        }
    });
}

#[path = "support/material_definition_actions.rs"]
mod definition_actions;

#[test]
fn extension_operation_preserves_all_seven_authorized_pins_through_save_and_reopen() {
    pollster::block_on(async {
        let temporary = tempfile::Builder::new()
            .prefix("cell-pbr-extensions-")
            .tempdir()
            .unwrap();
        let root = temporary.path().join("PbrExtensions.cell");
        let (session, asset) = material_project(&root).await;
        let roles = [
            TextureUsage::BaseColor,
            TextureUsage::MetallicRoughness,
            TextureUsage::Normal,
            TextureUsage::Occlusion,
            TextureUsage::Emissive,
            TextureUsage::SpecularWeight,
            TextureUsage::SpecularColor,
        ];
        let mut references = Vec::new();
        for (index, usage) in roles.into_iter().enumerate() {
            let texture = import_texture(&session, &format!("Role{index}")).await;
            references.push(texture);
            let plan = prepare_texture(&session, asset, "add", &binding(texture, usage))
                .await
                .unwrap();
            assert_eq!(
                session.apply_prepared(plan).await.unwrap().status,
                ProjectCommandStatus::Applied
            );
        }
        let before = author(&session, asset).await;
        let before_document = AssetDocument::decode(&before.document.bytes).unwrap();
        assert_eq!(before_document.references().len(), 7);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            session.revision(),
            extension_request(asset, before.document.revision, 0.9),
            "Set specular parameters".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        let history = session.history_state();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        let after = author(&session, asset).await;
        let after_document = AssetDocument::decode(&after.document.bytes).unwrap();
        assert_eq!(after_document.references(), before_document.references());
        assert_eq!(bindings(&after), bindings(&before));
        let (AssetData::Material(old), AssetData::Material(new)) =
            (&before_document.data, &after_document.data)
        else {
            panic!()
        };
        assert_eq!(old.model.base_parameters(), new.model.base_parameters());
        for (command, expected) in [
            (ProjectCommand::Undo, &before.document),
            (ProjectCommand::Redo, &after.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "Extension history")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        let current = author(&session, asset).await;
        let neutral =
            extension_value_request(asset, current.document.revision, PbrExtensions::NEUTRAL);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::ApplySemanticAction {
                        asset,
                        request: neutral
                    },
                    "Reset extensions"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let neutral = author(&session, asset).await;
        let neutral_history = session.history_state();
        let neutral_revision = session.revision();
        let request =
            extension_value_request(asset, neutral.document.revision, PbrExtensions::NEUTRAL);
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &session,
                session.manifest().project_id,
                asset,
                neutral_revision,
                request.clone(),
                "Neutral no change".into(),
                OperationContext::default()
            )
            .await
            .unwrap()
            .is_none()
        );
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::ApplySemanticAction { asset, request },
                    "Raw neutral no change"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Rejected
        );
        assert_eq!(session.history_state(), neutral_history);
        assert_eq!(session.revision(), neutral_revision);
        assert_eq!(author(&session, asset).await, neutral);
        assert_eq!(
            session
                .execute_command(ProjectCommand::Undo, "Restore nonneutral author values")
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(author(&session, asset).await.document, after.document);
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "Save extensions".into()
                    },
                    "Save"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await;
        let delete = session
            .execute_command(
                ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset {
                        id: references[6].asset,
                    }],
                },
                "Delete specular color dependency",
            )
            .unwrap();
        assert_eq!(delete.status, ProjectCommandStatus::Rejected);
        assert_eq!(author(&session, asset).await, saved);
        drop(session);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, asset).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(
            AssetDocument::decode(&restored.document.bytes)
                .unwrap()
                .references(),
            before_document.references()
        );
    });
}

#[test]
fn clearcoat_definition_cancel_single_transaction_undo_save_and_feature_off_reopen() {
    use scene_editor::MaterialDefinitionEdit;
    pollster::block_on(async {
        let temp = tempfile::Builder::new()
            .prefix("clearcoat-author-")
            .tempdir()
            .unwrap();
        let root = temp.path().join("Clearcoat.cell");
        let (session, asset) = material_project(&root).await;
        let before = author(&session, asset).await;
        let history = session.history_state();
        let revision = session.revision();
        let AssetData::Material(material) =
            AssetDocument::decode(&before.document.bytes).unwrap().data
        else {
            panic!()
        };
        let mut edit = MaterialDefinitionEdit::from_material(&material).unwrap();
        edit.extensions.clearcoat = PbrClearcoat {
            weight: 0.,
            roughness: 0.123456789012345,
            ior: 0.,
            tint: [0.25, 0.5, 0.75],
        };
        let build = |author_revision| {
            edit.semantic_request(
                asset,
                author_revision,
                SequenceIdGenerator::new(6837821).generate(),
            )
            .unwrap()
        };
        let cancelled = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            revision,
            build(before.document.revision),
            "清漆草稿".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        drop(cancelled);
        assert_eq!(author(&session, asset).await, before);
        assert_eq!(session.history_state(), history);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            revision,
            build(before.document.revision),
            "保存清漆参数".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        let changed = author(&session, asset).await;
        assert!(changed.document.dirty);
        let AssetData::Material(changed_material) =
            AssetDocument::decode(&changed.document.bytes).unwrap().data
        else {
            panic!()
        };
        assert_eq!(
            MaterialDefinitionEdit::from_material(&changed_material).unwrap(),
            edit
        );
        // The old three-field request must be a no-op rather than wiping the coat.
        let legacy = extension_value_request(asset, changed.document.revision, edit.extensions);
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &session,
                session.manifest().project_id,
                asset,
                session.revision(),
                legacy,
                "旧高光操作".into(),
                OperationContext::default()
            )
            .await
            .unwrap()
            .is_none()
        );
        for (command, expected) in [
            (ProjectCommand::Undo, &before.document),
            (ProjectCommand::Redo, &changed.document),
        ] {
            assert_eq!(
                session.execute_command(command, "清漆历史").unwrap().status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "保存清漆作者值".into()
                    },
                    "Save"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await;
        assert!(!saved.document.dirty);
        drop(session);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, asset).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(restored.saved_revision, saved.saved_revision);
        let AssetData::Material(material) = AssetDocument::decode(&restored.document.bytes)
            .unwrap()
            .data
        else {
            panic!()
        };
        assert_eq!(
            MaterialDefinitionEdit::from_material(&material)
                .unwrap()
                .extensions
                .clearcoat,
            edit.extensions.clearcoat
        );
    });
}

#[test]
fn anisotropy_operation_prepare_raw_equivalence_conflict_history_save_and_reopen() {
    exercise_parameter_project(|asset, revision, value| {
        let mut action = request(asset, revision, 0.2);
        action.operation = name("material.pbr_anisotropy_set");
        action.arguments = BTreeMap::from([(
            name("material.anisotropy"),
            SemanticValue::Object(BTreeMap::from([
                (name("strength"), SemanticValue::Number(value - 0.2)),
                (name("rotation"), SemanticValue::Number((value - 0.2) * 2.)),
            ])),
        )]);
        action
    });
}

#[test]
fn sheen_definition_cancel_single_transaction_undo_save_and_feature_off_reopen() {
    use scene_editor::MaterialDefinitionEdit;
    pollster::block_on(async {
        let temp = tempfile::Builder::new()
            .prefix("sheen-author-")
            .tempdir()
            .unwrap();
        let root = temp.path().join("Sheen.cell");
        let (session, asset) = material_project(&root).await;
        let before = author(&session, asset).await;
        let history = session.history_state();
        let revision = session.revision();
        let AssetData::Material(material) =
            AssetDocument::decode(&before.document.bytes).unwrap().data
        else {
            panic!()
        };
        let mut edit = MaterialDefinitionEdit::from_material(&material).unwrap();
        edit.extensions.sheen = cell_3d::asset::PbrSheen {
            weight: 0.,
            roughness: 0.123456789012345,
            tint: [0.25, 0.5, 0.75],
        };
        let build = |author_revision| {
            edit.semantic_request(
                asset,
                author_revision,
                SequenceIdGenerator::new(6837831).generate(),
            )
            .unwrap()
        };
        let cancelled = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            revision,
            build(before.document.revision),
            "布料光泽草稿".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        drop(cancelled);
        assert_eq!(author(&session, asset).await, before);
        assert_eq!(session.history_state(), history);
        let plan = ThreeDResourceAdapter::prepare_material_action(
            &session,
            session.manifest().project_id,
            asset,
            revision,
            build(before.document.revision),
            "保存布料光泽参数".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(session.history_state().undo_len, history.undo_len + 1);
        let changed = author(&session, asset).await;
        assert!(changed.document.dirty);
        let AssetData::Material(changed_material) =
            AssetDocument::decode(&changed.document.bytes).unwrap().data
        else {
            panic!()
        };
        assert_eq!(
            MaterialDefinitionEdit::from_material(&changed_material).unwrap(),
            edit
        );
        // The old three-field request must be a no-op rather than wiping the coat.
        let legacy = extension_value_request(asset, changed.document.revision, edit.extensions);
        assert!(
            ThreeDResourceAdapter::prepare_material_action(
                &session,
                session.manifest().project_id,
                asset,
                session.revision(),
                legacy,
                "旧高光操作".into(),
                OperationContext::default()
            )
            .await
            .unwrap()
            .is_none()
        );
        for (command, expected) in [
            (ProjectCommand::Undo, &before.document),
            (ProjectCommand::Redo, &changed.document),
        ] {
            assert_eq!(
                session
                    .execute_command(command, "布料光泽历史")
                    .unwrap()
                    .status,
                ProjectCommandStatus::Applied
            );
            assert_eq!(&author(&session, asset).await.document, expected);
        }
        assert_eq!(
            session
                .execute_command(
                    ProjectCommand::CommitWorkingCopy {
                        asset,
                        message: "保存布料光泽作者值".into()
                    },
                    "Save"
                )
                .unwrap()
                .status,
            ProjectCommandStatus::Applied
        );
        let saved = author(&session, asset).await;
        assert!(!saved.document.dirty);
        drop(session);
        let reopened = open(&root, ProjectAccessMode::ReadOnly).await;
        let restored = author(&reopened, asset).await;
        assert_eq!(restored.document.bytes, saved.document.bytes);
        assert_eq!(restored.saved_revision, saved.saved_revision);
        let AssetData::Material(material) = AssetDocument::decode(&restored.document.bytes)
            .unwrap()
            .data
        else {
            panic!()
        };
        assert_eq!(
            MaterialDefinitionEdit::from_material(&material)
                .unwrap()
                .extensions
                .sheen,
            edit.extensions.sheen
        );
    });
}
