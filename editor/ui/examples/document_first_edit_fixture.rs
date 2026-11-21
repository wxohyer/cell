//! Native QA fixture for the document-project picker. Input is a standalone
//! exported UI document. The unopened second UI is a witness for the range audit.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
        ProjectLifecycleCommands, ProjectLocator, ProjectStoreProvider,
    };
    use db::{AssetId, AssetImport, AssetKind, AssetPath};
    use std::{
        path::{Path, PathBuf},
        sync::Arc,
    };
    use ui_editor::{
        UiProjectAdapter,
        layout_document::{LayoutDocument, UiLayoutNode},
    };

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [source, owner, destination, user_state] = args.as_slice() else {
        return Err(
            "usage: document_first_edit_fixture INPUT.eui ASSET_ID NEW.cell USER_STATE".into(),
        );
    };
    let source = Path::new(source);
    let root = PathBuf::from(destination);
    if source.extension().and_then(|s| s.to_str()) != Some("eui")
        || !source.is_file()
        || std::fs::metadata(source)?.len() > 16 << 20
        || root.try_exists()?
    {
        return Err("expected bounded standalone EUI input and a new destination".into());
    }
    let selected: AssetId = owner.to_str().ok_or("invalid asset ID")?.parse()?;
    let other: AssetId = SystemIdGenerator.generate();
    let adapter = Arc::new(UiProjectAdapter::new());
    let witness = LayoutDocument::new("Unopened", UiLayoutNode::new("Label"));
    let make_asset = |id, name: &str, bytes| -> Result<_, db::ResourceError> {
        Ok(AssetImport {
            id,
            kind: AssetKind::Custom("ui".into()),
            path: AssetPath::new(format!("{name}.eui"))?,
            display_name: name.to_string(),
            tags: Default::default(),
            message: "Picker acceptance fixture".into(),
            bytes,
        })
    };
    let assets = vec![
        make_asset(selected, "Main", std::fs::read(source)?)?,
        make_asset(other, "Unopened", adapter.encode_layout(&witness)?)?,
    ];
    let provider = DesktopProjectStoreProvider::with_user_state_root(PathBuf::from(user_state));
    provider.register_domain_adapters(vec![adapter])?;
    let session = pollster::block_on(
        ProjectLifecycleCommands::trusted_local(&provider).create_document_project(
            ProjectCreateRequest {
                name: "Document picker acceptance".into(),
                locator: Some(ProjectLocator::DesktopPath(root)),
            },
            ProjectDocumentInitialState {
                main: Some(selected),
                assets,
            },
        ),
    )?;
    let saved = pollster::block_on(session.open_saved_document(selected))?;
    println!(
        "project={} main={} unopened={} saved_revision={}",
        session.manifest().project_id,
        selected,
        other,
        saved.baseline.document_revision()
    );
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
