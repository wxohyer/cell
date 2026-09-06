//! Read-only object retention inventory; no project open, lease mutation, or deletion.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or("usage: retention_report <existing-project-directory>")?;
    let root = std::path::PathBuf::from(root).canonicalize()?;
    if !root.is_dir() {
        return Err("expected an existing project directory".into());
    }
    let storage = cell_storage::DesktopFsStorage::builder()
        .mount(cell_storage::StorageScheme::Project, root)
        .build()?;
    let report = pollster::block_on(cell_project::retention::project_retention_report(
        &storage,
        &[],
    ))?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {}
