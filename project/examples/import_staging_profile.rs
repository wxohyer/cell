//! Native working-set probe for explicit import staging (no graph publication).
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
    use cell_project::{
        ImportBudget, ProjectAccessMode, ProjectResourceSession, ProjectResourceState,
        ProjectRevision,
    };
    use cell_storage::{DesktopFsStorage, OperationContext, StorageScheme};
    use db::{HistoryLimits, ProjectId, ResourceCatalog};
    let chunks: usize = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "64".into())
        .parse()?;
    if !(1..=4096).contains(&chunks) {
        return Err("expected 1..=4096 chunks of 4 MiB".into());
    }
    let directory = tempfile::tempdir()?;
    let storage = DesktopFsStorage::builder()
        .mount(StorageScheme::Project, directory.path())
        .build()?;
    let mut ids = SequenceIdGenerator::new(700_000);
    let project: ProjectId = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Staging profile");
    catalog.policies.insert(PolicyRule::new(
        ids.generate(),
        SubjectSelector::Principal(principal.principal()),
        "project.resource.import".parse()?,
        "project".parse::<ScopePath>()?.child(project.to_string())?,
        Effect::Allow,
    ))?;
    let state = ProjectResourceState::new(catalog, Default::default())?;
    pollster::block_on(async move {
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            HistoryLimits::default(),
        )
        .await?;
        let context = OperationContext::default();
        let mut bytes = vec![0; 4 * 1024 * 1024];
        let budget = ImportBudget {
            total_bytes: bytes.len() as u64 * chunks as u64,
            ..ImportBudget::default()
        };
        let started = std::time::Instant::now();
        let run = session
            .begin_import(&principal, ProjectRevision::INITIAL, budget, &context)
            .await?;
        for index in 0..chunks {
            bytes[..8].copy_from_slice(&(index as u64).to_le_bytes());
            session
                .stage_import_blob(&run, &principal, &bytes, &context)
                .await?;
        }
        let staged_ms = started.elapsed().as_millis();
        let sealed = session.seal_import(&run, &principal, &context).await?;
        println!(
            "{}",
            serde_json::json!({
                "stats": sealed.stats(), "stage_ms": staged_ms, "stage_and_seal_ms": started.elapsed().as_millis(),
                "project_revision": session.revision().value(), "published_assets": session.state().catalog.assets.len(),
                "working_copies": session.state().working_copies.len(),
                "scope": "native staging and seal only; no candidate graph, publication or GPU upload"
            })
        );
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    Ok(())
}
#[cfg(target_arch = "wasm32")]
fn main() {}
