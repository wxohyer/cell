#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
#[cfg(not(target_arch = "wasm32"))]
use cell_storage::{DesktopFsStorage, StorageScheme};
#[cfg(not(target_arch = "wasm32"))]
use db::{AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let root = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: cargo run -p cell_project --example create_project_fixture -- <path.cell>");
    let mut ids = SequenceIdGenerator::default();
    let project_id = ids.generate();
    let workspace =
        ProjectWorkspace::create(&root, ProjectManifest::new(project_id, "Explorer Demo"))
            .expect("failed to create project workspace");
    let storage = DesktopFsStorage::builder()
        .mount(
            StorageScheme::Project,
            workspace.layout().resource_storage_root(),
        )
        .build()
        .expect("failed to mount project storage");
    let mut repository = pollster::block_on(ResourceRepository::create(
        storage,
        SequenceIdGenerator::default(),
        "Explorer Demo",
    ))
    .expect("failed to create resource catalog");
    for (kind, path, label) in [
        (
            AssetKind::Blueprint,
            "Blueprints/PlayerController.blueprint",
            "PlayerController",
        ),
        (
            AssetKind::Custom("ui".into()),
            "UI/LoginPanel.eui",
            "LoginPanel",
        ),
        (AssetKind::Scene, "Scenes/Main.scene", "Main"),
        (AssetKind::Prefab, "Prefabs/Robot.prefab", "Robot"),
        (AssetKind::Model, "Assets/Models/Robot.glb", "Robot Model"),
        (
            AssetKind::Material,
            "Assets/Materials/Robot.material",
            "Robot Material",
        ),
        (
            AssetKind::Texture,
            "Assets/Textures/RobotAlbedo.png",
            "Robot Albedo",
        ),
        (
            AssetKind::Animation,
            "Assets/Animations/RobotIdle.animation",
            "Robot Idle",
        ),
        (AssetKind::Audio, "Assets/Audio/Robot.wav", "Robot Audio"),
        (AssetKind::Image, "Assets/Images/Logo.png", "Logo"),
    ] {
        pollster::block_on(repository.create_asset(
            kind,
            AssetPath::new(path).expect("fixture path must be valid"),
            label,
        ))
        .expect("failed to create fixture asset");
    }
    println!("{}", root.display());
}

#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("create_project_fixture is a Desktop-only diagnostic example");
}
