//! Fresh native acceptance project. Both imports use production GLB commands.
use super::*;
use std::path::{Path, PathBuf};

const QA_SIZE: Vec2 = Vec2::new(1440., 1000.);

fn editor(path: &Path) -> CellEditor {
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(std::path::PathBuf::from("/Volumes/App/codex/r1-paging-audit/intake/user-state"));
    app
}

pub(in crate::ui) fn pump(app: &mut CellEditor) {
    if let Some(outcome) = app.project_controller.poll_async_without_publication() {
        assert!(outcome.error_code.is_none(), "{outcome:?}");
        app.apply_project_outcome(outcome);
    }
    let frame = app.update(&Default::default(), QA_SIZE);
    app.process_frame(frame, QA_SIZE);
}

pub(in crate::ui) fn save(app: &mut CellEditor) {
    settle(app, None);
    let outcome = app.project_controller.save_project();
    settle(app, Some(outcome));
    assert!(!app.project_controller.has_pending_publication());
}

fn open_effect(app: &mut CellEditor, effect: db::AssetId) {
    let opened = app.project_controller.handle(
        "project",
        ProjectExplorerAction::OpenPinned {
            key: effect.to_string(),
        },
    );
    settle(app, Some(opened));
    app.inspector_owner = InspectorOwner::Editor;
    pump(app);
    assert_eq!(
        app.project_controller.active_document(),
        Some((effect, crate::editor_registry::EditorKind::Effect))
    );
}

pub(in crate::ui) fn reopen_effect_project(path: &Path, effect: db::AssetId) -> CellEditor {
    let mut app = editor(path);
    let opened = app.project_controller.open_project_path_with_access(
        path,
        "FX QA",
        cell_project::ProjectAccessMode::Writable,
    );
    settle(&mut app, Some(opened));
    open_effect(&mut app, effect);
    app
}

fn import(
    app: &mut CellEditor,
    bytes: Vec<u8>,
    name: String,
    kind: db::AssetKind,
) -> (db::AssetId, db::AssetId) {
    // Give the two drag subjects their own visible browser folder. The GLB
    // importer still publishes all dependencies together with their original IDs.
    use cell_id::IdGeneratorExt;
    use cell_project::ProjectCommand;
    let controller = &mut app.project_controller;
    let source = controller.automation_session().unwrap();
    let project = source.manifest().project_id;
    let session = source.document_session().unwrap();
    let command = cell_id::SystemIdGenerator.generate();
    let baseline = session.current_revision().unwrap();
    let converted = pollster::block_on(scene_editor::prepare_document_glb_import(
        &bytes,
        &name,
        scene_editor::DocumentGltfImportTarget {
            project,
            command,
            directory: None,
        },
        cell_storage::OperationContext::default(),
    ))
    .unwrap();
    let ProjectCommand::ImportDocumentResources { mut resources } = converted.command else {
        panic!("missing GLB resources")
    };
    let entry = resources.iter_mut().find(|r| r.asset.kind == kind).unwrap();
    entry.asset.path = db::AssetPath::new(if kind == db::AssetKind::Model {
        "FX/Engine"
    } else {
        "FX/Checker"
    })
    .unwrap();
    let id = entry.asset.id;
    let receipt = pollster::block_on(session.execute_project_command(
        baseline,
        command,
        ProjectCommand::ImportDocumentResources { resources },
    ))
    .unwrap();
    assert_eq!(
        receipt.status,
        cell_project::ProjectCommandStatus::Applied,
        "{receipt:?}"
    );
    let imported =
        controller.consume_automation_result(project, controller.automation_generation(), receipt);
    settle(app, Some(imported));
    (id, converted.prefab)
}

pub(in crate::ui) fn fresh_effect_project()
-> (PathBuf, CellEditor, db::AssetId, db::AssetId, db::AssetId) {
    let (path, app, model, texture, effect, _) = fresh_effect_project_with_prefab();
    (path, app, model, texture, effect)
}

pub(in crate::ui) fn fresh_effect_project_with_prefab() -> (
    PathBuf,
    CellEditor,
    db::AssetId,
    db::AssetId,
    db::AssetId,
    db::AssetId,
) {
    let source = PathBuf::from(
        std::env::var_os("CELL_FX_QA_GLB").expect("set CELL_FX_QA_GLB to the engine GLB"),
    );
    let dir = std::env::temp_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let root = tempfile::Builder::new()
        .prefix("fx-")
        .tempdir_in(dir)
        .unwrap()
        .keep();
    let path = root.join("EngineFX.cell");
    eprintln!("FX QA project: {}", path.display());
    let mut app = editor(&path);
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            path.to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let (model, prefab) = import(
        &mut app,
        std::fs::read(&source).unwrap(),
        source.file_name().unwrap().to_string_lossy().into_owned(),
        db::AssetKind::Model,
    );
    let (texture, _) = import(
        &mut app,
        checker_glb(),
        "FX-checker.glb".into(),
        db::AssetKind::Texture,
    );
    let effect =
        crate::ui::blueprint_tests::create_asset(&mut app, ProjectAssetTemplate::ParticleSystem);
    save(&mut app);
    open_effect(&mut app, effect);
    (path, app, model, texture, effect, prefab)
}

// Generate a distinctive new checker image, embedded on a triangle so the normal
// importer creates a Texture dependency (a loose PNG would create an Image).
fn checker_glb() -> Vec<u8> {
    let checker = image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba(if ((x / 8) ^ (y / 8)) & 1 == 0 {
            [18, 190, 230, 255]
        } else {
            [253, 133, 52, 255]
        })
    });
    let mut png = std::io::Cursor::new(Vec::new());
    checker.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let mut json=serde_json::to_vec(&serde_json::json!({
        "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "materials":[{"name":"FX QA","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "textures":[{"source":0}],"images":[{"name":"FX Checker","bufferView":2,"mimeType":"image/png"}],
        "buffers":[{"byteLength":60+png.len()}],"bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24},{"buffer":0,"byteOffset":60,"byteLength":png.len()}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}]
    })).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bin: Vec<_> = [
        0_f32, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1.,
    ]
    .into_iter()
    .flat_map(f32::to_le_bytes)
    .collect();
    bin.extend(png);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    for (tag, chunk) in [(b"JSON", json), (b"BIN\0", bin)] {
        bytes.extend((chunk.len() as u32).to_le_bytes());
        bytes.extend(tag);
        bytes.extend(chunk);
    }
    bytes
}
