//! 正式 Reference 导入复用原资源准备、review 与 Accepted 安装路径。
use super::*;
use crate::reference_format as refs;
use crate::{CandidateAssetKey, ImportAssetIdentity, ImportCandidateGraph, SealedImport};
use cell_storage::OperationContext;

pub(super) struct ReferenceImportInput {
    pub seal: Arc<SealedImport>,
    pub graph: ImportCandidateGraph,
    pub staged: BTreeMap<db::BlobId, u64>,
    pub bytes: BTreeMap<db::BlobId, Arc<[u8]>>,
}
pub(super) struct ImportPreparedProof {
    pub manifest: refs::ObjectRef,
    pub proof: super::reference_import_proof::ImportProof,
}
pub(crate) struct CapturedReferenceImport {
    pub task: super::reference_resource_prepare::ReferenceResourceTask,
    pub request: ProjectSessionEditRequest,
    pub control: ReferenceImportControl,
}
pub(crate) struct ReferenceImportControl {
    pub seal: Arc<SealedImport>,
    pub(super) source: super::reference_import_source::ReferenceImportSource,
    pub assets: BTreeMap<CandidateAssetKey, ImportAssetIdentity>,
    pub ticket: crate::ProjectPreparedOutcomeTicket,
    pub context: OperationContext,
}
pub(crate) struct PreparedReferenceImport<G = SystemIdGenerator> {
    pub plan: crate::ProjectPreparedSessionEdit<G>,
    pub control: ReferenceImportControl,
}

pub(super) async fn prepare_import_proposal<S: AsyncStorage>(
    storage: &S,
    input: &mut super::reference_resource_prepare::ResourcePreparationInput,
    mut verified_sources: refs::ObjectBatch,
    witness: refs::FrozenResourceSource,
) -> Result<super::reference_resource_prepare::ResourceProposalOutput, ProjectCommandError> {
    let original = input
        .import
        .as_ref()
        .ok_or_else(|| refs::invalid("import original input missing"))?;
    let mut objects = refs::ObjectBatch::default();
    for bytes in original.bytes.values() {
        objects.raw(
            input.source.catalog.project_id,
            bytes.clone(),
            &mut input.budget,
        )?;
    }
    let planned = super::import_prepare::import_graph_plan::plan_import_graph(
        storage,
        &input.source,
        &input.domains,
        &input.request.command,
        original.seal.as_ref(),
        &original.graph,
        &original.staged,
        input.at,
        Some(input.change_id),
        &OperationContext::default(),
        Some((&objects, &mut input.budget)),
    )
    .await?;
    let (proof, manifest) = super::reference_import_proof::ImportProof::freeze(
        &input.source,
        &input.request,
        &original.graph,
        &original.seal,
        &original.staged,
        &planned.assets,
        &mut objects,
        &mut input.budget,
    )?;
    // 所有新正文与辅助块都进入同一个原准备批；没有持久写入或作者安装。
    for bytes in planned.change.new_objects().values() {
        objects.raw(
            input.source.catalog.project_id,
            Arc::from(bytes.as_slice()),
            &mut input.budget,
        )?;
    }
    let validated = super::reference_import_plan::finish(
        storage,
        &input.source,
        &input.domains,
        &input.request.command,
        planned,
        &objects,
        &mut input.budget,
    )
    .await?;
    let proposal = validated.proposal;
    let pinned_content = validated.pinned_content;
    verified_sources.merge_charged(&objects, &mut input.budget)?;
    Ok(super::reference_resource_prepare::ResourceProposalOutput {
        proposal: Some(proposal),
        domain: None,
        verified_sources,
        witness,
        allocation: Some(refs::ResourceAllocation::Import {
            manifest: manifest.clone(),
        }),
        copy: None,
        content_bytes: BTreeMap::new(),
        import: Some(ImportPreparedProof { manifest, proof }),
        pinned_content,
        resource_output_bound: None,
        prepared_canonical: None,
    })
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(crate) fn has_reference_authority(&self) -> bool {
        self.reference.is_some()
    }

    pub(crate) async fn capture_reference_import(
        &self,
        request: ProjectCommandRequest,
        seal: SealedImport,
        graph: ImportCandidateGraph,
        context: &OperationContext,
    ) -> Result<CapturedReferenceImport, ProjectCommandError> {
        self.validate_request(&request)?;
        let (source, staged, bytes) = self
            .reference_import_material(&seal, &request.principal, context)
            .await
            .map_err(super::import_prepare::import_error)?;
        refs::require(
            request.expected_revision == source.anchor().published_revision,
            "import original published revision",
        )?;
        refs::require(
            self.state
                .catalog
                .assets
                .len()
                .checked_add(graph.assets.len())
                .is_some_and(|count| count <= refs::MAX_ACTIVE_AUTHORS),
            "import complete active author inventory bound",
        )?;
        let request = ProjectSessionEditRequest {
            expected: source.anchor().cursor,
            command: request,
        };
        let mut task = self.capture_reference_resource_task(&request)?;
        let names = cell_id::NamespacedIdGenerator::new(*request.command.command_id.as_raw());
        let mut assets = BTreeMap::new();
        // 原准备作业负责映射分配；不能在未付费的host预览中先构造一份目录。
        super::reference_import_proof::reserve_graph(&graph, staged.len(), &mut task.input.budget)?;
        for asset in &graph.assets {
            let identity = ImportAssetIdentity {
                asset: names.derive(format!("import/asset/{}", asset.key.as_str())),
                revision: Some(names.derive(format!("import/revision/{}", asset.key.as_str()))),
            };
            refs::require(
                assets.insert(asset.key.clone(), identity).is_none(),
                "import duplicate candidate key",
            )?;
        }
        let seal = Arc::new(seal);
        task.input.import = Some(ReferenceImportInput {
            seal: seal.clone(),
            graph,
            staged,
            bytes,
        });
        let ticket = self
            .prepared_outcomes
            .ticket(self.state.catalog.project_id, &request.command);
        Ok(CapturedReferenceImport {
            task,
            request,
            control: ReferenceImportControl {
                seal,
                source,
                assets,
                ticket,
                context: context.clone(),
            },
        })
    }

    pub(crate) async fn accept_reference_import(
        &mut self,
        prepared: PreparedReferenceImport<G>,
    ) -> Result<ProjectSessionEditResult, ProjectCommandError> {
        let PreparedReferenceImport { plan, control } = prepared;
        let request = plan
            .reference_request()
            .ok_or_else(|| refs::invalid("import review is not Reference"))?
            .command
            .clone();
        let runtime = self
            .reference
            .as_ref()
            .ok_or_else(|| refs::invalid("import authority retired"))?;
        control.source.validate(
            runtime,
            self.revision,
            self.edit_cursor(),
            self.state_epoch,
            self.review_allocation_epoch,
            self.entrypoint_policy_generation,
        )?;
        self.reference_import_material(&control.seal, &request.principal, &control.context)
            .await
            .map_err(super::import_prepare::import_error)?;
        let result = self.apply_prepared_session_edit(plan).await;
        if result.status == ProjectSessionEditStatus::AcceptedInSession {
            self.mark_accepted_import_consumed(&control.seal);
            if let Some((_, _, binding)) = self.edit_receipts.get_mut(&result.command_id) {
                *binding = Some(control.ticket.clone());
            }
        }
        Ok(result)
    }
    pub(crate) async fn apply_reference_import(
        &mut self,
        prepared: PreparedReferenceImport<G>,
    ) -> Result<ProjectCommandResult, ProjectCommandError> {
        let result = self.accept_reference_import(prepared).await?;
        let status = match result.status {
            ProjectSessionEditStatus::AcceptedInSession => ProjectCommandStatus::AcceptedInSession,
            ProjectSessionEditStatus::ResultDetailsExpired => {
                ProjectCommandStatus::ResultDetailsExpired
            }
            ProjectSessionEditStatus::Rejected => ProjectCommandStatus::Rejected,
            ProjectSessionEditStatus::Conflict => ProjectCommandStatus::Conflict,
            ProjectSessionEditStatus::Unsupported => ProjectCommandStatus::Unsupported,
        };
        Ok(ProjectCommandResult {
            command_id: result.command_id,
            status,
            revision: result.published_revision,
            diff: crate::ProjectDiff {
                from_revision: result.published_revision,
                to_revision: result.published_revision,
                changes: result.changes,
                history: result.history.clone(),
            },
            history: result.history,
            diagnostics: result.diagnostics,
        })
    }
}
