//! Authorized, revision-bound domain discovery. Internal diff snapshots never pass through paging.
use crate::*;
use cell_permission::PrincipalContext;
use cell_semantics::*;
use cell_storage::{AsyncStorage, OperationContext};
#[cfg(test)]
use cell_storage::{StorageScheme, VirtualPath};
use db::{AssetId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

mod projected;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod projected_tests;
pub use projected::{
    ProjectDomainProjectedNode, ProjectDomainProjectedView, ProjectDomainProjection,
    ProjectDomainProjectionCoverage,
};

pub const DOMAIN_QUERY_MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_DOCUMENT: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDomainOperation {
    /// SemanticRef kinds accepted by the dispatcher, not the node's presentation subtype.
    pub target_kinds: BTreeSet<SemanticName>,
    pub action: SemanticActionDescriptor,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDomainSchema {
    pub schema_version: u32,
    pub domain: SemanticName,
    pub operations: Vec<ProjectDomainOperation>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProjectDomainQuery {
    pub schema_version: u32,
    pub asset: AssetId,
    pub query: SemanticQuery,
}
impl ProjectDomainQuery {
    pub fn new(asset: AssetId) -> Self {
        Self {
            schema_version: SEMANTIC_SCHEMA_VERSION,
            asset,
            query: SemanticQuery::default(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDomainView {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub dirty: bool,
    pub read_only: bool,
    pub schema: ProjectDomainSchema,
    pub snapshot: SemanticSnapshot,
}
impl ProjectDomainView {
    pub(crate) fn mark_read_only(&mut self) {
        self.read_only = true;
        for node in &mut self.snapshot.nodes {
            node.state.read_only = true;
        }
    }
}
/// Bind a current page to the persistent author image when available. A local
/// non-reference session uses its immutable body identity instead.
#[derive(Clone, Copy, Default)]
pub(crate) struct QueryReadHead<'a> {
    pub published: Option<BlobId>,
    pub author_image: Option<cell_id::CellId>,
    pub pack_head: Option<&'a crate::reference_format::Head>,
}
impl From<Option<BlobId>> for QueryReadHead<'_> {
    fn from(published: Option<BlobId>) -> Self {
        Self {
            published,
            author_image: None,
            pack_head: None,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Cursor {
    binding: BlobId,
    offset: usize,
}
fn error(code: ProjectErrorCode, message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    error(ProjectErrorCode::InvalidRequest, message)
}
fn budget() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "domain query exceeds document, projection, or response budget",
    )
}

/// Helper for domain-owned declarative schemas. Caller supplies built-in names only.
pub fn domain_operation(
    operation: &str,
    targets: &[&str],
    description: &str,
    parameters: Vec<SemanticParameter>,
) -> ProjectDomainOperation {
    ProjectDomainOperation {
        target_kinds: targets
            .iter()
            .map(|name| name.parse().expect("built-in target kind"))
            .collect(),
        action: SemanticActionDescriptor {
            operation: operation.parse().expect("built-in operation"),
            label: operation.into(),
            description: Some(description.into()),
            parameters,
            permission: Some("project.domain.edit".parse().unwrap()),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    }
}
pub fn domain_parameter(
    name: &str,
    kind: Option<SemanticValueKind>,
    required: bool,
    description: &str,
) -> SemanticParameter {
    SemanticParameter {
        name: name.parse().expect("built-in parameter"),
        label: name.into(),
        description: Some(description.into()),
        schema: SemanticValueSchema {
            kind,
            required,
            ..Default::default()
        },
    }
}

/// Read the current document without creating or updating a working copy.
#[cfg(test)]
pub(crate) async fn read_document<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    read_document_with_context(
        storage,
        state,
        principal,
        adapters,
        asset_id,
        &OperationContext::default(),
        None,
    )
    .await
}

/// Authorized bounded image read without recursively validating its external
/// relations. Only the relation resolver calls this; it owns the complete
/// candidate graph, read budget and validation rounds.
pub(crate) async fn read_document_image_with_context<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
    context: &OperationContext,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    let mut job = crate::reference_format::Budget::cold();
    read_document_image_with_budget(
        storage, state, principal, adapters, asset_id, context, &mut job,
    )
    .await
}

pub(crate) async fn read_document_image_with_budget<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    fn storage_error(e: cell_storage::StorageError) -> ProjectCommandError {
        let code = match e {
            cell_storage::StorageError::Cancelled => ProjectErrorCode::Cancelled,
            cell_storage::StorageError::BudgetExceeded { .. }
            | cell_storage::StorageError::SizeLimitExceeded { .. } => {
                ProjectErrorCode::BudgetExceeded
            }
            _ => ProjectErrorCode::OperationFailed,
        };
        error(code, e.to_string())
    }
    let context = context.clone().with_budget(
        context
            .byte_budget
            .unwrap_or(MAX_DOCUMENT)
            .min(MAX_DOCUMENT),
    );
    context.check(0).map_err(storage_error)?;
    // Apply the same denial before looking up names or returning existence metadata.
    crate::external_plan::authorize(state, principal, "asset.view", Some(asset_id))?;
    let asset = state
        .catalog
        .assets
        .get(&asset_id)
        .ok_or_else(|| error(ProjectErrorCode::TargetNotFound, "domain asset not found"))?;
    let adapter = adapters
        .iter()
        .find(|adapter| adapter.supports(&asset.kind))
        .ok_or_else(|| {
            error(
                ProjectErrorCode::Unsupported,
                "asset has no domain query adapter",
            )
        })?;
    crate::domain_preparation::prepare_environment(adapter.as_ref(), job)?;
    let (bytes, document_revision, dirty) = if let Some(copy) = state.working_copies.get(&asset.id)
    {
        let bound = copy.bytes.size_upper_bound() as u64;
        if bound > MAX_DOCUMENT {
            return Err(budget());
        }
        context.check(bound).map_err(storage_error)?;
        let upper = bound
            .checked_mul(2)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(budget)?;
        job.work(upper)?;
        job.stage(upper)?;
        job.resident(upper)?;
        (
            copy.bytes.materialize(MAX_DOCUMENT as usize)?.to_vec(),
            copy.revision,
            copy.dirty,
        )
    } else if let Some(saved) = asset.current_revision {
        let blob = state
            .catalog
            .revisions
            .get(&saved)
            .and_then(|saved| saved.blobs.iter().find(|blob| blob.role == "content"))
            .ok_or_else(|| invalid("saved domain revision has no content"))?;
        if blob.len > MAX_DOCUMENT {
            return Err(budget());
        }
        context.check(blob.len).map_err(storage_error)?;
        let upper = blob
            .len
            .checked_mul(2)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(budget)?;
        job.work(upper)?;
        job.stage(upper)?;
        job.resident(upper)?;
        if !job.pack_is_bound() {
            job.io(blob.len)?;
        }
        let bytes = crate::domain_relations::read_object_in(
            storage,
            state.catalog.project_id,
            blob.blob,
            blob.len,
            &context,
            Some(job),
        )
        .await?;
        (bytes, 0, false)
    } else {
        let bound = adapter
            .initial_document_size_upper_bound()
            .map(|bound| bound as u64)
            .unwrap_or(MAX_DOCUMENT)
            .min(MAX_DOCUMENT);
        let upper = bound
            .checked_mul(2)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(budget)?;
        job.work(upper)?;
        job.stage(upper)?;
        job.resident(upper)?;
        (adapter.create_document(asset.id)?, 0, false)
    };
    if bytes.len() as u64 > MAX_DOCUMENT {
        return Err(budget());
    }
    context.check(bytes.len() as u64).map_err(storage_error)?;
    // 两个实际领域验证pass共享原read job；环境先于任何owned schema/catalog访问。
    let native = (bytes.len() as u64)
        .checked_mul(32)
        .and_then(|n| n.checked_add(65536))
        .ok_or_else(budget)?;
    job.work(native)?;
    job.stage(native)?;
    job.resident(native)?;
    adapter.validate_document(&bytes)?;
    crate::transaction::validate_domain_references(state, principal, adapter.as_ref(), &bytes)?;
    Ok(ProjectWorkingCopy {
        domain: adapter.domain().to_string(),
        revision: document_revision,
        bytes: bytes.into(),
        dirty,
    })
}

pub(crate) async fn read_document_with_context<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
    context: &OperationContext,
    pack_head: Option<&crate::reference_format::Head>,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    let mut job = crate::reference_format::Budget::cold();
    if let Some(head) = pack_head {
        job.bind_pack(head)?;
    }
    read_document_in_job(
        storage, state, principal, adapters, asset_id, context, &mut job,
    )
    .await
}

pub(crate) async fn read_document_in_job<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    if let Some((adapter, copy, _)) = working_query_source(state, principal, adapters, asset_id)? {
        context
            .check(copy.bytes.size_upper_bound() as u64)
            .map_err(|e| {
                error(
                    match e {
                        cell_storage::StorageError::Cancelled => ProjectErrorCode::Cancelled,
                        cell_storage::StorageError::BudgetExceeded { .. }
                        | cell_storage::StorageError::SizeLimitExceeded { .. } => {
                            ProjectErrorCode::BudgetExceeded
                        }
                        _ => ProjectErrorCode::OperationFailed,
                    },
                    e.to_string(),
                )
            })?;
        crate::domain_preparation::prepare_environment(adapter, job)?;
        // The explicit document caller may request the complete byte projection.
        // Preserve the original encoding allowance even if a typed GUI caller
        // only borrows the shared body.
        let upper = (copy.bytes.size_upper_bound() as u64) * 2 + 4096;
        job.work(upper)?;
        job.stage(upper)?;
        job.resident(upper)?;
        return Ok(copy.clone());
    }
    read_document_with_budget(storage, state, principal, adapters, asset_id, context, job).await
}

pub(crate) async fn read_document_with_budget<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    asset_id: AssetId,
    context: &OperationContext,
    job: &mut crate::reference_format::Budget,
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    let image = read_document_image_with_budget(
        storage, state, principal, adapters, asset_id, context, job,
    )
    .await?;
    let kind = &state
        .catalog
        .assets
        .get(&asset_id)
        .ok_or_else(|| invalid("authorized author asset disappeared"))?
        .kind;
    let _adapter = adapters
        .iter()
        .find(|adapter| adapter.supports(kind) && adapter.domain().to_string() == image.domain)
        .ok_or_else(|| invalid("authorized author image has no adapter"))?;
    let bytes = image.bytes.as_slice();
    let relations = crate::domain_relations::validate_document_with_budget(
        storage,
        state,
        principal,
        adapters,
        asset_id,
        bytes,
        &Default::default(),
        context,
        job,
    )
    .await?;
    crate::domain_relations::verify_stored_objects_with_budget(
        storage,
        state.catalog.project_id,
        &relations.objects,
        context,
        job,
    )
    .await?;
    context
        .check(0)
        .map_err(|e| error(ProjectErrorCode::Cancelled, e.to_string()))?;
    Ok(image)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn query<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
) -> Result<ProjectDomainView, ProjectCommandError> {
    query_in(
        storage,
        state,
        revision,
        mode,
        principal,
        adapters,
        request,
        false,
        QueryReadHead::default(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_at_head<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    source_head: QueryReadHead<'_>,
) -> Result<ProjectDomainView, ProjectCommandError> {
    query_in(
        storage,
        state,
        revision,
        mode,
        principal,
        adapters,
        request,
        false,
        source_head,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_saved<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    source_head: QueryReadHead<'_>,
) -> Result<ProjectDomainView, ProjectCommandError> {
    query_in(
        storage,
        state,
        revision,
        ProjectAccessMode::ReadOnly,
        principal,
        adapters,
        request,
        true,
        source_head,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn query_in<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    saved: bool,
    source_head: QueryReadHead<'_>,
) -> Result<ProjectDomainView, ProjectCommandError> {
    match query_in_mode(
        storage,
        state,
        revision,
        mode,
        principal,
        adapters,
        request,
        saved,
        source_head,
        None,
    )
    .await?
    {
        DomainQueryResult::Full(view) => Ok(view),
        DomainQueryResult::Projected(_) => unreachable!("full query selected"),
    }
}

pub(crate) enum DomainQueryResult {
    Full(ProjectDomainView),
    Projected(ProjectDomainProjectedView),
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_projected_at_head<'a, S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    source_head: impl Into<QueryReadHead<'a>>,
    saved: bool,
    projection: &ProjectDomainProjection,
) -> Result<ProjectDomainProjectedView, ProjectCommandError> {
    match query_in_mode(
        storage,
        state,
        revision,
        mode,
        principal,
        adapters,
        request,
        saved,
        source_head.into(),
        Some(projection),
    )
    .await?
    {
        DomainQueryResult::Projected(view) => Ok(view),
        DomainQueryResult::Full(_) => unreachable!("projected query selected"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn query_in_mode<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    saved: bool,
    source_head: QueryReadHead<'_>,
    projection: Option<&ProjectDomainProjection>,
) -> Result<DomainQueryResult, ProjectCommandError> {
    if let Some(projection) = projection {
        projection.validate(request)?;
    }
    if request.schema_version != SEMANTIC_SCHEMA_VERSION {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "unsupported semantic protocol version",
        ));
    }
    let mut job = crate::reference_format::Budget::cold();
    if let Some(head) = source_head.pack_head {
        job.bind_pack(head)?;
    }
    let context = OperationContext::default().with_budget(MAX_DOCUMENT);
    if !saved
        && let Some(view) = current_page(
            state,
            revision,
            mode,
            principal,
            adapters,
            request,
            source_head,
            projection,
            &mut job,
        )?
    {
        return Ok(view);
    }
    let document = read_document_with_budget(
        storage,
        state,
        principal,
        adapters,
        request.asset,
        &context,
        &mut job,
    )
    .await?;
    let asset = &state.catalog.assets[&request.asset];
    let adapter = adapters
        .iter()
        .find(|adapter| adapter.supports(&asset.kind))
        .expect("read_document validated the registered adapter");
    let ProjectWorkingCopy {
        bytes,
        revision: document_revision,
        dirty,
        ..
    } = document;
    let read_only = mode != ProjectAccessMode::Writable
        || crate::external_plan::authorize(state, principal, "project.domain.edit", Some(asset.id))
            .is_err();
    let schema = adapter.operation_schema()?;
    let metadata = || projected::ProjectedMetadata {
        project: state.catalog.project_id,
        asset: asset.id,
        project_revision: revision,
        document_revision,
        dirty,
        read_only,
    };
    if let Some(projection) = projection.filter(|projection| projection.schema_only) {
        let view = projected::projected_view(metadata(), schema, None, projection)?;
        projected::validate_projected_size(&view)?;
        return Ok(DomainQueryResult::Projected(view));
    }
    let sources = crate::domain_relations::resolve_query_sources_with_budget(
        storage,
        state,
        principal,
        adapters,
        crate::domain_relations::DomainSourceDocument {
            adapter: adapter.as_ref(),
            asset: asset.id,
            bytes: &bytes,
        },
        &context,
        &mut job,
    )
    .await?;
    let mut snapshot = adapter.query_snapshot_with_sources(
        state.catalog.project_id,
        asset.id,
        &bytes,
        document_revision,
        &sources,
    )?;
    if snapshot.nodes.len() > 100_000 {
        return Err(budget());
    }
    filter_domain_snapshot(&mut snapshot, &request.query)?;
    let scope = request.query.scope.as_ref();
    let mut filter = request.query.clone();
    filter.cursor = None;
    let binding_bytes = serde_json::to_vec(&(
        state.catalog.project_id,
        asset.id,
        saved,
        source_head.published,
        revision,
        document_revision,
        BlobId::for_bytes(&bytes),
        sources.query_fingerprint()?,
        principal,
        BlobId::for_bytes(&crate::history::bounded_json(
            &state.catalog.policies,
            4 * 1024 * 1024,
        )?),
        mode,
        &filter,
    ))
    .map_err(|e| invalid(e.to_string()))?;
    // Preserve the exact original cursor binding for full queries. Projection
    // options, including byte budget, are additionally bound on projected reads.
    let binding = if let Some(projection) = projection {
        BlobId::for_bytes(
            &serde_json::to_vec(&(
                BlobId::for_bytes(&binding_bytes),
                projection,
                BlobId::for_bytes(
                    &serde_json::to_vec(&schema).map_err(|e| invalid(e.to_string()))?,
                ),
            ))
            .map_err(|e| invalid(e.to_string()))?,
        )
    } else {
        BlobId::for_bytes(&binding_bytes)
    };
    let offset = if let Some(cursor) = &request.query.cursor {
        if cursor.len() > 1024 {
            return Err(invalid("cursor too long"));
        }
        let cursor: Cursor =
            serde_json::from_str(cursor).map_err(|_| invalid("invalid query cursor"))?;
        if cursor.binding != binding {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "cursor expired; query this asset again without a cursor",
            ));
        }
        cursor.offset
    } else {
        0
    };
    if offset > snapshot.nodes.len() {
        return Err(invalid("cursor offset out of range"));
    }
    let limit = request.query.limit.unwrap_or(256);
    if limit == 0 || limit > 4096 {
        return Err(invalid("query limit must be 1..=4096"));
    }
    if let Some(projection) = projection {
        let view =
            projected::projected_view(metadata(), schema.clone(), scope.cloned(), projection)?;
        return projected::projected_page(view, &schema, snapshot, binding, offset, limit)
            .map(DomainQueryResult::Projected);
    }
    let total = snapshot.nodes.len();
    snapshot.nodes = snapshot
        .nodes
        .into_iter()
        .skip(offset)
        .take(limit as usize)
        .collect();
    full_page(
        state.catalog.project_id,
        asset.id,
        revision,
        document_revision,
        dirty,
        read_only,
        schema,
        snapshot,
        scope,
        binding,
        offset,
        total,
    )
}

#[allow(clippy::too_many_arguments)]
fn full_page(
    project: ProjectId,
    asset: AssetId,
    revision: ProjectRevision,
    document_revision: u64,
    dirty: bool,
    read_only: bool,
    schema: ProjectDomainSchema,
    mut snapshot: SemanticSnapshot,
    scope: Option<&SemanticRef>,
    binding: BlobId,
    offset: usize,
    total: usize,
) -> Result<DomainQueryResult, ProjectCommandError> {
    let mut count = serde_json::to_vec(&schema)
        .map_err(|e| invalid(e.to_string()))?
        .len();
    let mut kept = 0;
    for node in &mut snapshot.nodes {
        node.state.read_only |= read_only;
        node.state.status = Some(
            if dirty {
                "project.dirty"
            } else {
                "project.clean"
            }
            .parse()
            .unwrap(),
        );
        node.affordances.retain(|action| {
            schema
                .operations
                .iter()
                .any(|op| op.action.operation == action.operation)
        });
        count += serde_json::to_vec(node)
            .map_err(|e| invalid(e.to_string()))?
            .len();
        if count > DOMAIN_QUERY_MAX_BYTES - 4096 {
            break;
        }
        kept += 1;
    }
    if kept == 0 && !snapshot.nodes.is_empty() {
        return Err(budget());
    }
    snapshot.nodes.truncate(kept);
    snapshot.scope = scope.cloned();
    snapshot.next_cursor = (offset + kept < total).then(|| {
        serde_json::to_string(&Cursor {
            binding,
            offset: offset + kept,
        })
        .expect("cursor serializes")
    });
    let view = ProjectDomainView {
        project: project,
        asset: asset,
        project_revision: revision,
        document_revision,
        dirty,
        read_only,
        schema,
        snapshot,
    };
    if serde_json::to_vec(&view)
        .map_err(|e| invalid(e.to_string()))?
        .len()
        > DOMAIN_QUERY_MAX_BYTES
    {
        return Err(budget());
    }
    Ok(DomainQueryResult::Full(view))
}

/// Validates the public envelope before a domain dispatcher evaluates state-dependent rules.
pub fn validate_domain_request(
    schema: &ProjectDomainSchema,
    request: &SemanticActionRequest,
) -> Result<(), ProjectCommandError> {
    if serde_json::to_vec(request)
        .map_err(|e| invalid(e.to_string()))?
        .len()
        > DOMAIN_QUERY_MAX_BYTES
    {
        return Err(budget());
    }
    let operation = schema
        .operations
        .iter()
        .find(|op| op.action.operation == request.operation)
        .ok_or_else(|| error(ProjectErrorCode::Unsupported, "unknown domain operation"))?;
    if !operation.target_kinds.contains(&request.target.kind) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "operation does not accept this target kind",
        ));
    }
    for parameter in &operation.action.parameters {
        let Some(value) = request.arguments.get(&parameter.name) else {
            if parameter.schema.required {
                return Err(invalid(format!("missing parameter {}", parameter.name)));
            }
            continue;
        };
        if parameter.schema.kind.is_some_and(|kind| {
            kind != value.kind()
                && !(kind == SemanticValueKind::Number
                    && value.kind() == SemanticValueKind::Integer)
        }) {
            return Err(invalid(format!("invalid type for {}", parameter.name)));
        }
        if !parameter.schema.allowed.is_empty() && !parameter.schema.allowed.contains(value) {
            return Err(invalid(format!("invalid choice for {}", parameter.name)));
        }
        let number = match value {
            SemanticValue::Integer(n) => Some(*n as f64),
            SemanticValue::Number(n) => Some(*n),
            _ => None,
        };
        if number.is_some_and(|n| {
            !n.is_finite()
                || parameter.schema.minimum.is_some_and(|min| n < min)
                || parameter.schema.maximum.is_some_and(|max| n > max)
        }) {
            return Err(invalid(format!("invalid range for {}", parameter.name)));
        }
    }
    if request.arguments.keys().any(|name| {
        !operation
            .action
            .parameters
            .iter()
            .any(|parameter| &parameter.name == name)
    }) {
        return Err(invalid("unknown domain parameter"));
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod document_read_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    use cell_storage::{MemoryStorage, Storage};

    struct Adapter;
    impl ProjectDomainAdapter for Adapter {
        fn domain(&self) -> SemanticName {
            "test.document".parse().unwrap()
        }
        fn supports(&self, kind: &db::AssetKind) -> bool {
            *kind == db::AssetKind::Binary
        }
        fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
            Ok(b"initial".to_vec())
        }
        fn apply_action(
            &self,
            _: AssetId,
            _: &[u8],
            _: u64,
            _: &SemanticActionRequest,
        ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
            Err(invalid("unused action"))
        }
        fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
            if bytes.is_empty() {
                Err(invalid("empty document"))
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn document_reads_preserve_source_priority_permissions_and_blob_budgets() {
        pollster::block_on(async {
            let mut ids = SequenceIdGenerator::new(91000);
            let principal = PrincipalContext::new(ids.generate());
            let storage = MemoryStorage::default();
            let mut repository = db::ResourceRepository::create(
                storage,
                SequenceIdGenerator::default(),
                "Read document",
            )
            .await
            .unwrap();
            let asset = repository
                .create_asset(
                    db::AssetKind::Binary,
                    db::AssetPath::new("Main.bin").unwrap(),
                    "Main",
                )
                .await
                .unwrap();
            let revision = repository
                .commit_revision(
                    asset,
                    b"saved",
                    principal.principal(),
                    "Saved",
                    &OperationContext::default(),
                )
                .await
                .unwrap();
            let mut catalog = repository.catalog().clone();
            let storage = repository.into_storage();
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    "asset.view".parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Adapter)];
            let blob = state.catalog.revisions[&revision].blobs[0].clone();
            let hex = blob.blob.hex();
            let path = VirtualPath::new(
                StorageScheme::Project,
                format!(".cell/objects/{}/{hex}", &hex[..2]),
            )
            .unwrap();
            storage
                .write_atomic(&path, b"saved", &OperationContext::default())
                .unwrap();
            let saved = read_document(&storage, &state, &principal, &adapters, asset)
                .await
                .unwrap();
            assert_eq!(saved.bytes.as_slice(), b"saved");
            assert_eq!(saved.revision, 0);
            assert!(!saved.dirty);
            assert!(state.working_copies.is_empty());
            let denied = PrincipalContext::new(ids.generate());
            assert_eq!(
                read_document(&storage, &state, &denied, &adapters, asset)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::PermissionDenied
            );

            storage
                .write_atomic(&path, b"wrong", &OperationContext::default())
                .unwrap();
            assert!(
                read_document(&storage, &state, &principal, &adapters, asset)
                    .await
                    .unwrap_err()
                    .message
                    .contains("integrity")
            );
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "test.document".into(),
                    bytes: b"draft".to_vec().into(),
                    revision: 7,
                    dirty: true,
                },
            );
            let draft = read_document(&storage, &state, &principal, &adapters, asset)
                .await
                .unwrap();
            assert_eq!(draft.bytes.as_slice(), b"draft");
            assert_eq!(draft.revision, 7);
            assert!(draft.dirty);
            state.working_copies.clear();
            storage.remove(&path).unwrap();
            assert!(
                read_document(&storage, &state, &principal, &adapters, asset)
                    .await
                    .is_err()
            );
            state.catalog.revisions.get_mut(&revision).unwrap().blobs[0].len = MAX_DOCUMENT + 1;
            assert_eq!(
                read_document(&storage, &state, &principal, &adapters, asset)
                    .await
                    .unwrap_err()
                    .code,
                ProjectErrorCode::BudgetExceeded
            );
            state
                .catalog
                .assets
                .get_mut(&asset)
                .unwrap()
                .current_revision = None;
            assert_eq!(
                read_document(&storage, &state, &principal, &adapters, asset)
                    .await
                    .unwrap()
                    .bytes
                    .as_slice(),
                b"initial"
            );
            assert!(state.working_copies.is_empty());
        });
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "source_query_tests.rs"]
mod source_query_tests;

/// Selects only the supplied state's own asset/root. A registered adapter must
/// prove that its query and relation contracts need no external descriptors.
/// Any source-dependent variant follows the original authorized resolver.
pub(crate) fn working_query_source<'a>(
    state: &'a ProjectResourceState,
    principal: &PrincipalContext,
    adapters: &'a [Arc<dyn ProjectDomainAdapter>],
    asset: AssetId,
) -> Result<
    Option<(
        &'a dyn ProjectDomainAdapter,
        &'a ProjectWorkingCopy,
        &'a dyn ProjectDomainWorkingState,
    )>,
    ProjectCommandError,
> {
    crate::external_plan::authorize(state, principal, "asset.view", Some(asset))?;
    let Some(copy) = state.working_copies.get(&asset) else {
        return Ok(None);
    };
    let Some(root) = copy.bytes.working_state() else {
        return Ok(None);
    };
    let Some(info) = state.catalog.assets.get(&asset) else {
        return Err(error(
            ProjectErrorCode::TargetNotFound,
            "domain asset not found",
        ));
    };
    let Some(adapter) = adapters.iter().find(|a| a.supports(&info.kind)) else {
        return Ok(None);
    };
    if !adapter.supports_independent_working_read(asset, root.as_ref())
        || !root.referenced_assets().is_empty()
        || adapter.working_state_schema() != Some(root.schema())
        || adapter.domain().as_str() != copy.domain
    {
        return Ok(None);
    }
    if copy.bytes.size_upper_bound() as u64 > MAX_DOCUMENT {
        return Err(budget());
    }
    Ok(Some((adapter.as_ref(), copy, root.as_ref())))
}
#[allow(clippy::too_many_arguments)]
fn current_page(
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    head: QueryReadHead<'_>,
    projection: Option<&ProjectDomainProjection>,
    job: &mut crate::reference_format::Budget,
) -> Result<Option<DomainQueryResult>, ProjectCommandError> {
    let Some((adapter, copy, root)) =
        working_query_source(state, principal, adapters, request.asset)?
    else {
        return Ok(None);
    };
    let asset = request.asset;
    let project = state.catalog.project_id;
    let read_only = mode != ProjectAccessMode::Writable
        || crate::external_plan::authorize(state, principal, "project.domain.edit", Some(asset))
            .is_err();
    let metadata = projected::ProjectedMetadata {
        project,
        asset,
        project_revision: revision,
        document_revision: copy.revision,
        dirty: copy.dirty,
        read_only,
    };
    render_working_page(
        adapter,
        root,
        metadata,
        request,
        projection,
        job,
        || adapter.operation_schema(),
        |schema, filter| {
            let schema_ref = BlobId::for_bytes(
                &serde_json::to_vec(&schema).map_err(|e| invalid(e.to_string()))?,
            );
            let policy = BlobId::for_bytes(&crate::history::bounded_json(
                &state.catalog.policies,
                4 * 1024 * 1024,
            )?);
            Ok(BlobId::for_bytes(
                &serde_json::to_vec(&(
                    "current-domain-page",
                    project,
                    asset,
                    revision,
                    copy.revision,
                    copy.dirty,
                    head.published,
                    head.author_image,
                    head.author_image
                        .is_none()
                        .then(|| copy.bytes.root_identity()),
                    principal,
                    policy,
                    mode,
                    filter,
                    projection,
                    schema_ref,
                    root.schema(),
                ))
                .map_err(|e| invalid(e.to_string()))?,
            ))
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn query_selected_document(
    adapter: &dyn ProjectDomainAdapter,
    root: &dyn ProjectDomainWorkingState,
    baseline: ProjectDocumentBaseline,
    source: BlobId,
    dirty: bool,
    read_only: bool,
    request: &ProjectDomainQuery,
    projection: Option<&ProjectDomainProjection>,
) -> Result<DomainQueryResult, ProjectCommandError> {
    if request.asset != baseline.asset() {
        return Err(invalid("query asset differs from the document scope"));
    }
    if request.schema_version != SEMANTIC_SCHEMA_VERSION {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "unsupported semantic protocol version",
        ));
    }
    if let Some(projection) = projection {
        projection.validate(request)?;
    }
    let metadata = projected::ProjectedMetadata {
        project: baseline.project(),
        asset: request.asset,
        project_revision: baseline.project_revision(),
        document_revision: baseline.document_revision(),
        dirty,
        read_only,
    };
    // The operation schema belongs to the adapter. No document rows or
    // referenced assets are read for a validated schema-only projection.
    if let Some(projection) = projection.filter(|p| p.schema_only) {
        crate::domain_preparation::prepare_environment(
            adapter,
            &mut crate::reference_format::Budget::cold(),
        )?;
        let schema = adapter.document_operation_schema()?;
        let view = projected::projected_view(metadata, schema, None, projection)?;
        projected::validate_projected_size(&view)?;
        return Ok(DomainQueryResult::Projected(view));
    }
    if !adapter.supports_independent_working_read(request.asset, root) {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "selected document requires a source-dependent query producer",
        ));
    }
    render_working_page(
        adapter,
        root,
        metadata,
        request,
        projection,
        &mut crate::reference_format::Budget::cold(),
        || adapter.document_operation_schema(),
        |schema, filter| {
            serde_json::to_vec(&(
                "selected-document-domain-page",
                baseline.project(),
                baseline.session(),
                baseline.view_id(),
                baseline.project_revision(),
                request.asset,
                baseline.document_revision(),
                source,
                read_only,
                filter,
                projection,
                schema,
            ))
            .map(|bytes| BlobId::for_bytes(&bytes))
            .map_err(|e| invalid(e.to_string()))
        },
    )?
    .ok_or_else(|| {
        error(
            ProjectErrorCode::Unsupported,
            "domain has no selected document query producer",
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn render_working_page(
    adapter: &dyn ProjectDomainAdapter,
    root: &dyn ProjectDomainWorkingState,
    metadata: projected::ProjectedMetadata,
    request: &ProjectDomainQuery,
    projection: Option<&ProjectDomainProjection>,
    job: &mut crate::reference_format::Budget,
    schema: impl FnOnce() -> Result<ProjectDomainSchema, ProjectCommandError>,
    bind: impl FnOnce(&ProjectDomainSchema, &SemanticQuery) -> Result<BlobId, ProjectCommandError>,
) -> Result<Option<DomainQueryResult>, ProjectCommandError> {
    crate::domain_preparation::prepare_environment(adapter, job)?;
    let query = &request.query;
    let limit = query.limit.unwrap_or(256);
    if !(1..=4096).contains(&limit) {
        return Err(invalid("query limit must be 1..=4096"));
    }
    let cursor = query
        .cursor
        .as_deref()
        .map(|raw| {
            if raw.len() > 1024 {
                return Err(invalid("cursor too long"));
            }
            serde_json::from_str::<Cursor>(raw).map_err(|_| invalid("invalid query cursor"))
        })
        .transpose()?;
    let offset = cursor.as_ref().map_or(0, |c| c.offset);
    let project = metadata.project;
    let asset = metadata.asset;
    let Some((mut snapshot, total)) = adapter.query_working_page(
        project,
        asset,
        metadata.document_revision,
        root,
        query,
        offset,
        limit as usize,
        projection,
        &mut crate::domain_preparation::Sink(job),
    )?
    else {
        return Ok(None);
    };
    if total > 100_000
        || snapshot.nodes.len() > limit as usize
        || snapshot.nodes.len() > total.saturating_sub(offset)
        || (snapshot.nodes.is_empty()
            && offset < total
            && !projection.is_some_and(|p| p.schema_only))
        || snapshot.revision != metadata.document_revision
        || snapshot.domain != adapter.domain()
        || snapshot.next_cursor.is_some()
        || snapshot.nodes.iter().any(|n| {
            !query.kinds.is_empty() && !query.kinds.contains(&n.kind)
                || !query.include_descendants
                    && query
                        .scope
                        .as_ref()
                        .is_some_and(|scope| scope != &n.reference)
        })
    {
        return Err(invalid("invalid current domain query page"));
    }
    snapshot.canonicalize_metadata();
    if !snapshot
        .nodes
        .windows(2)
        .all(|pair| pair[0].reference < pair[1].reference)
    {
        return Err(invalid("current query rows are not in canonical order"));
    }
    let schema = schema()?;
    if let Some(p) = projection.filter(|p| p.schema_only) {
        let view = projected::projected_view(metadata, schema, None, p)?;
        projected::validate_projected_size(&view)?;
        return Ok(Some(DomainQueryResult::Projected(view)));
    }
    let mut filter = query.clone();
    filter.cursor = None;
    let binding = bind(&schema, &filter)?;
    if cursor.is_some_and(|c| c.binding != binding) {
        return Err(error(
            ProjectErrorCode::RevisionConflict,
            "cursor expired; query this asset again without a cursor",
        ));
    }
    if offset > total {
        return Err(invalid("cursor offset out of range"));
    }
    if let Some(p) = projection {
        let view = projected::projected_view(metadata, schema.clone(), query.scope.clone(), p)?;
        return Ok(Some(DomainQueryResult::Projected(
            projected::projected_rows(
                view,
                &schema,
                snapshot.nodes.into_iter(),
                total,
                binding,
                offset,
                limit,
            )?,
        )));
    }
    full_page(
        project,
        asset,
        metadata.project_revision,
        metadata.document_revision,
        metadata.dirty,
        metadata.read_only,
        schema,
        snapshot,
        query.scope.as_ref(),
        binding,
        offset,
        total,
    )
    .map(Some)
}

/// Common canonical scope/kind filter for byte and typed snapshot providers.
pub fn filter_domain_snapshot(
    snapshot: &mut SemanticSnapshot,
    query: &SemanticQuery,
) -> Result<(), ProjectCommandError> {
    snapshot.canonicalize();
    let scope = query.scope.as_ref();
    if scope.is_some_and(|scope| !snapshot.nodes.iter().any(|node| &node.reference == scope)) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "query scope is not in this document",
        ));
    }
    let mut included: BTreeSet<_> = scope.into_iter().cloned().collect();
    if query.include_descendants && scope.is_some() {
        // Iterative adjacency walk, bounded by the complete projection.
        let mut children = std::collections::BTreeMap::<SemanticRef, Vec<SemanticRef>>::new();
        for node in &snapshot.nodes {
            for relation in &node.relations {
                if relation.kind.as_str() == "semantic.contained_by" {
                    children
                        .entry(relation.target.clone())
                        .or_default()
                        .push(node.reference.clone());
                }
            }
        }
        let mut pending: Vec<_> = included.iter().cloned().collect();
        while let Some(parent) = pending.pop() {
            if let Some(children) = children.get(&parent) {
                for child in children {
                    if included.insert(child.clone()) {
                        pending.push(child.clone());
                    }
                }
            }
        }
    }
    snapshot.nodes.retain(|node| {
        (scope.is_none() || included.contains(&node.reference))
            && (query.kinds.is_empty() || query.kinds.contains(&node.kind))
    });
    Ok(())
}
