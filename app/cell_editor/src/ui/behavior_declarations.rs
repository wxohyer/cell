//! Authorized Library definition reads do not require a graph projection.
use super::*;
use crate::project_controller::DeclarationLease;
use blueprint_editor_frontend::author_members::DeclarationContext;
#[derive(Clone, Debug, PartialEq, Eq)]
struct ReadLease {
    project: db::ProjectId,
    asset: db::AssetId,
    revision: cell_project::ProjectRevision,
    generation: u64,
    cursor: Option<cell_project::ProjectEditCursor>,
}
type Reply = (
    ReadLease,
    Result<cell_project::ProjectAuthorDocument, cell_project::ProjectSessionPortError>,
);
#[derive(Default)]
pub(super) struct DeclarationReader {
    tasks: cell_project::task_host::ProjectTaskHost<Reply>,
    active: Option<ReadLease>,
    pending: Option<Reply>,
    snapshot: Option<(DeclarationLease, blueprint_editor::BlueprintDefinition)>,
    failed: Option<ReadLease>,
    retries: u8,
}
impl DeclarationReader {
    pub(super) fn needs_frame(&self) -> bool {
        self.tasks.is_pending() || self.pending.is_some()
    }
    pub(super) fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
}
impl CellEditor {
    fn declaration_read_lease(&self) -> Result<ReadLease, String> {
        let (session, revision, generation) = self.behavior_read_source()?;
        let (asset, kind) = self
            .project_controller
            .active_document()
            .ok_or("没有活动作者资源")?;
        if kind != EditorKind::Blueprint {
            return Err("当前不是蓝图库作者资源".into());
        }
        Ok(ReadLease {
            project: session.manifest().project_id,
            asset,
            revision,
            generation,
            cursor: session.author_cursor().map_err(|e| e.to_string())?,
        })
    }
    fn dispatch_declaration_read(&self, lease: ReadLease) -> Result<(), String> {
        let (session, revision, generation) = self.behavior_read_source()?;
        if session.manifest().project_id != lease.project
            || revision != lease.revision
            || generation != lease.generation
            || session.author_cursor().map_err(|e| e.to_string())? != lease.cursor
        {
            return Err("声明读取的会话租约已过期".into());
        }
        session
            .authorize_asset_views(lease.project, &[lease.asset], lease.revision)
            .map_err(|e| e.to_string())?;
        self.behavior_reuse
            .declarations
            .tasks
            .dispatch(move || async move {
                let result = session
                    .read_author_document(
                        cell_project::ProjectAuthorDocumentRequest {
                            project: lease.project,
                            asset: lease.asset,
                            expected_project_revision: lease.revision,
                            max_bytes: 32 * 1024 * 1024,
                        },
                        Default::default(),
                    )
                    .await;
                (lease, result)
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    pub(super) fn library_declaration_projection(
        &mut self,
        refresh: bool,
    ) -> Result<Option<(DeclarationContext, blueprint_editor::BlueprintDefinition)>, String> {
        let lease = self.declaration_read_lease()?;
        let (session, _, _) = self.behavior_read_source()?;
        session
            .authorize_asset_views(lease.project, &[lease.asset], lease.revision)
            .map_err(|e| e.to_string())?;
        if refresh {
            self.behavior_reuse.declarations.failed = None;
        }
        if let Some((proof, definition)) = &self.behavior_reuse.declarations.snapshot {
            if proof.context.project == lease.project
                && proof.context.asset == lease.asset
                && proof.context.project_revision == lease.revision
                && proof.session_generation == lease.generation
                && proof.cursor == lease.cursor
            {
                let mut context = proof.context;
                if let Some(graph) = self
                    .project_controller
                    .blueprint_edit_context()
                    .filter(|g| g.asset == context.asset)
                    .and_then(|g| match g.graph {
                        blueprint_editor::GraphTarget::Definition {
                            definition: id,
                            graph,
                        } if id == context.definition && definition.graph(graph).is_some() => {
                            Some(graph)
                        }
                        _ => None,
                    })
                {
                    context.graph = Some(graph);
                }
                return Ok(Some((context, definition.clone())));
            }
        }
        if self.behavior_reuse.declarations.active.as_ref() != Some(&lease)
            && !self.behavior_reuse.declarations.tasks.is_pending()
            && self.behavior_reuse.declarations.failed.as_ref() != Some(&lease)
        {
            self.behavior_reuse.declarations.active = Some(lease.clone());
            self.behavior_reuse.declarations.retries = 0;
            self.behavior_reuse.declarations.pending = None;
            if let Err(error) = self.dispatch_declaration_read(lease.clone()) {
                self.behavior_reuse.declarations.active = None;
                self.behavior_reuse.declarations.failed = Some(lease);
                return Err(format!("{error}；重新打开声明页可重试。"));
            }
        }
        Ok(None)
    }
    pub(super) fn poll_library_declarations(&mut self) {
        let event = if let Some(reply) = self.behavior_reuse.declarations.pending.take() {
            Some(Ok(reply))
        } else {
            self.behavior_reuse.declarations.tasks.poll()
        };
        let Some(event) = event else {
            return;
        };
        let result = (|| -> Result<(), String> {
            let (lease, reply) = event.map_err(|e| e.to_string())?;
            if self.behavior_reuse.declarations.active.as_ref() != Some(&lease) {
                return Ok(());
            }
            match self.behavior_read_epoch(
                lease.project,
                lease.asset,
                lease.revision,
                lease.generation,
                lease.cursor,
            ) {
                Err(error)
                    if error.code() == cell_project::ProjectSessionErrorCode::Busy
                        && self.behavior_reuse.declarations.retries < 8 =>
                {
                    self.behavior_reuse.declarations.retries += 1;
                    self.behavior_reuse.declarations.pending = Some((lease, reply));
                    return Ok(());
                }
                Err(error) => return Err(error.to_string()),
                Ok(false) => return Err("蓝图库声明来源已变化".into()),
                Ok(true) => {}
            }
            if let Err(error) = &reply {
                if error.code() == cell_project::ProjectSessionErrorCode::Busy
                    && self.behavior_reuse.declarations.retries < 8
                {
                    self.behavior_reuse.declarations.retries += 1;
                    return self.dispatch_declaration_read(lease);
                }
            }
            let document = reply.map_err(|e| e.to_string())?;
            if document.project != lease.project
                || document.asset != lease.asset
                || document.project_revision != lease.revision
                || document.document.domain != "cell.blueprint_library"
            {
                return Err("声明读取的身份或领域不一致".into());
            }
            let definition =
                blueprint_editor::library_document::decode_library(&document.document.bytes)
                    .map_err(|e| e.to_string())?
                    .definition;
            let context = DeclarationContext {
                project: lease.project,
                asset: lease.asset,
                definition: definition.id,
                graph: definition.graphs.first().map(|g| g.id),
                project_revision: lease.revision,
                document_revision: document.document.revision,
            };
            self.behavior_reuse.declarations.snapshot = Some((
                DeclarationLease {
                    context,
                    session_generation: lease.generation,
                    cursor: lease.cursor,
                },
                definition,
            ));
            self.behavior_reuse.declarations.active = None;
            self.behavior_reuse.declarations.failed = None;
            Ok(())
        })();
        if let Err(error) = result {
            self.behavior_reuse.declarations.failed =
                self.behavior_reuse.declarations.active.take();
            self.behavior_reuse.declarations.pending = None;
            self.behavior_reuse.status = format!("{error}；重新打开声明页可重试。");
        }
    }
    pub(super) fn is_library_declaration(&self, context: DeclarationContext) -> bool {
        self.behavior_reuse
            .declarations
            .snapshot
            .as_ref()
            .is_some_and(|(lease, _)| {
                lease.context.asset == context.asset && lease.context.project == context.project
            })
    }
    pub(super) fn library_declaration_lease(
        &self,
        context: DeclarationContext,
    ) -> Result<Option<DeclarationLease>, String> {
        let Some((lease, definition)) = self.behavior_reuse.declarations.snapshot.as_ref() else {
            return Ok(None);
        };
        if context.project != lease.context.project
            || context.asset != lease.context.asset
            || context.definition != lease.context.definition
            || context.project_revision != lease.context.project_revision
            || context.document_revision != lease.context.document_revision
            || context
                .graph
                .is_some_and(|graph| definition.graph(graph).is_none())
        {
            return Ok(None);
        }
        if self
            .behavior_read_epoch(
                context.project,
                context.asset,
                context.project_revision,
                lease.session_generation,
                lease.cursor,
            )
            .map_err(|error| error.to_string())?
            != true
        {
            return Ok(None);
        }
        let (session, revision, generation) = self.behavior_read_source()?;
        if revision != context.project_revision || generation != lease.session_generation {
            return Ok(None);
        }
        session
            .authorize_asset_views(context.project, &[context.asset], context.project_revision)
            .map_err(|e| e.to_string())?;
        Ok(Some(DeclarationLease {
            context,
            ..lease.clone()
        }))
    }
}
