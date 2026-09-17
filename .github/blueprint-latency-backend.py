from pathlib import Path
root=Path('.')
p=root/'app/cell_editor/src/project_controller.rs';s=p.read_text()
start=s.index('                    self.document_metadata = snapshot\n')
end=s.index('                        .collect();',start)+len('                        .collect();')
old=s[start:end]
expr=old.replace('self.document_metadata =','').strip().removesuffix(';').replace('self\n                                .editor_registry','EditorRegistry::new()')
s=s[:start]+'                    self.document_metadata = document_metadata_from_snapshot(&snapshot);'+s[end:]
pos=s.index('fn snapshot_from_session_projection(')
s=s[:pos]+'''fn document_metadata_from_snapshot(
    snapshot: &ProjectExplorerSnapshot,
) -> Vec<(AssetId, String, EditorKind)> {
    '''+expr+'''\n}

'''+s[pos:]
p.write_text(s)
p=root/'app/cell_editor/src/project_controller/blueprint_author.rs';s=p.read_text()
s=s.replace('''        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
    },''','''        result: Result<cell_project::ProjectCommandResult, ProjectSessionPortError>,
        delivery: Option<Result<BlueprintEditDelivery, ProjectSessionPortError>>,
    },''',1)
start=s.index('                let result = async {\n                    let author = session')
end=s.index('                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Loaded',start)
old=s[start:end]
body=old[old.index('                    let author'):old.rindex('                }\n                .await;')]
body='\n'.join(line[16:] if line.startswith(' '*16) else line for line in body.split('\n'))
s=s[:start]+'                let result = read_blueprint_snapshot(session.as_ref(), key).await;\n'+s[end:]
pos=s.index('fn blueprint_name(')
s=s[:pos]+'''// A single worker receipt delivers both the accepted author graph and its UI projection.
// These are query results, not another author state or GUI-only write path.
pub(super) struct BlueprintEditDelivery {
    snapshot: Arc<BlueprintAuthorSnapshot>,
    model: ProjectExplorerModel,
    metadata: Vec<(AssetId, String, EditorKind)>,
    projection: BrowserProjection,
}
async fn read_blueprint_snapshot(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64),
) -> Result<Arc<BlueprintAuthorSnapshot>, ProjectSessionPortError> {
'''+body+'''
}
async fn read_blueprint_delivery(
    session: &dyn ProjectSessionPort,
    key: (ProjectId, AssetId, u64),
    projection: BrowserProjection,
) -> Result<BlueprintEditDelivery, ProjectSessionPortError> {
    let snapshot = read_blueprint_snapshot(session, key).await?;
    let explorer = session.current_explorer_snapshot()?;
    if explorer.project_id != key.0 || explorer.generation != key.2 {
        return Err(blueprint_failure(ProjectSessionErrorCode::RevisionConflict,
            "project changed before Blueprint presentation delivery"));
    }
    let metadata = document_metadata_from_snapshot(&explorer);
    let browser = if projection == BrowserProjection::Full { explorer }
        else { snapshot_from_session_projection(session, &projection)? };
    if browser.project_id != key.0 || browser.generation != key.2 {
        return Err(blueprint_failure(ProjectSessionErrorCode::RevisionConflict,
            "project changed during Blueprint presentation delivery"));
    }
    let model = model_from_project_snapshot(session, &browser)
        .map_err(|e| blueprint_failure(ProjectSessionErrorCode::Internal, e))?;
    Ok(BlueprintEditDelivery { snapshot, model, metadata, projection })
}

'''+s[pos:]
s=s.replace('''                label,
                result,
            } => {''','''                label,
                result,
                delivery,
            } => {''',1)
needle='''                self.blueprint_author.attempted = None;
                return match result {'''
s=s.replace(needle,'''                self.blueprint_author.attempted = None;
                if current
                    && result.as_ref().is_ok_and(|r| r.status == ProjectCommandStatus::Applied)
                    && let Some(Ok(delivery)) = delivery
                    && delivery.projection == self.browser_projection
                {
                    let revision = delivery.snapshot.project_revision;
                    self.document_revision = Some(revision);
                    self.document_metadata = delivery.metadata;
                    self.model = delivery.model;
                    self.invalidate_scene_snapshot();
                    let new_key = (key.0, key.1, revision.value());
                    self.apply_blueprint_event(BlueprintTaskEvent::Loaded {
                        key: new_key, result: Ok(delivery.snapshot),
                    });
                    self.blueprint_author.attempted = Some(new_key);
                    return ProjectControllerOutcome {
                        status: format!("{label} · Revision {}", revision.value()),
                        model_changed: true,
                        ..ProjectControllerOutcome::default()
                    };
                }
                // A failed/obsolete read must never erase an already Applied write. Fall
                // back to the ordinary completion and refresh/recovery path, without retrying it.
                return match result {''',1)
start=s.index('        let current = self\n            .session',s.index('    fn current_blueprint_author('))
end=s.index('        Ok(s)', start)
s=s[:start]+'''        // The immutable view supplies the baseline. Live revision/permission/Head checks
        // belong to prepare_command on the worker, not two synchronous full-tree UI reads.
'''+s[end:]
needle='''        let label = label.to_owned();
        self.blueprint_author.pending_edit = true;'''
s=s.replace(needle,'''        let label = label.to_owned();
        let projection = self.browser_projection.clone();
        self.blueprint_author.pending_edit = true;''',1)
needle='''                    let prepared = session
                        .prepare_command(command, label.clone(), revision)
                        .await?;
                    check()?;
                    session.apply_prepared(prepared).await'''
s=s.replace(needle,'''                    #[cfg(not(target_arch = "wasm32"))]
                    let started = Instant::now();
                    let prepared = session
                        .prepare_command(command, label.clone(), revision)
                        .await?;
                    #[cfg(not(target_arch = "wasm32"))]
                    let prepared_at = Instant::now();
                    check()?;
                    let result = session.apply_prepared(prepared).await;
                    #[cfg(not(target_arch = "wasm32"))]
                    log::debug!(target: "cell_editor::blueprint_latency",
                        "prepare_ms={:.3} apply_ms={:.3}",
                        prepared_at.duration_since(started).as_secs_f64() * 1000.,
                        prepared_at.elapsed().as_secs_f64() * 1000.);
                    result''',1)
needle='''                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Edited {
                    key,
                    generation,
                    label,
                    result,
                })'''
s=s.replace(needle,'''                let delivery = match &result {
                    Ok(result) if result.status == ProjectCommandStatus::Applied => Some(
                        read_blueprint_delivery(session.as_ref(),
                            (key.0, key.1, result.revision.value()), projection).await),
                    _ => None,
                };
                ProjectTaskEvent::Blueprint(BlueprintTaskEvent::Edited {
                    key,
                    generation,
                    label,
                    result,
                    delivery,
                })''',1)
p.write_text(s)
p=root/'app/cell_editor/src/editor_documents.rs';s=p.read_text().replace('''                Surface::Blueprint { views, .. } => {
                    let active''','''                Surface::Blueprint { views, .. } => {
                    let writable = controller.scene_write_access();
                    let active''',1);p.write_text(s)
