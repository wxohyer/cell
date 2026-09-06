//! Compile this unchanged example against a historical checkout to exercise its actual open path.
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let mode = args
        .get(1)
        .expect("usage: compatibility_probe <seed|open> <path>")
        .to_string_lossy();
    let root = std::path::PathBuf::from(args.get(2).unwrap());
    if mode == "seed" {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::default();
        let workspace = db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(ids.generate(), "Legacy compatibility fixture"),
        )
        .unwrap();
        let storage = cell_storage::DesktopFsStorage::builder()
            .mount(
                cell_storage::StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        pollster::block_on(db::ResourceRepository::create(
            storage,
            SequenceIdGenerator::default(),
            "Legacy compatibility fixture",
        ))
        .unwrap();
    } else {
        let result = pollster::block_on(cell_project::DesktopProjectSession::open(
            &root,
            cell_project::ProjectAccessMode::Writable,
        ));
        let value = match result {
            Ok(_) => serde_json::json!({"accepted":true}),
            Err(error) => {
                serde_json::json!({"accepted":false,"error":error.to_string(),"detail":format!("{error:?}")})
            }
        };
        println!("{value}");
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {}
