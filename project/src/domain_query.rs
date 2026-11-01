//! Authorized, revision-bound domain discovery. Internal diff snapshots never pass through paging.
use crate::*;
use cell_permission::PrincipalContext;
use cell_semantics::*;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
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
        let hex = blob.blob.hex();
        let path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{hex}", &hex[..2]),
        )
        .map_err(|e| invalid(e.to_string()))?;
        let metadata = storage
            .metadata_async(&path)
            .await
            .map_err(|e| invalid(e.to_string()))?;
        context.check(metadata.len).map_err(storage_error)?;
        if metadata.is_directory || metadata.len != blob.len {
            return Err(invalid("saved domain metadata integrity mismatch"));
        }
        let upper = blob
            .len
            .checked_mul(2)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(budget)?;
        job.io(blob.len)?;
        job.work(upper)?;
        job.stage(upper)?;
        job.resident(upper)?;
        let bytes = storage
            .read_async(&path, &context.clone().with_budget(blob.len))
            .await
            .map_err(storage_error)?;
        context.check(bytes.len() as u64).map_err(storage_error)?;
        if bytes.len() as u64 != blob.len || BlobId::for_bytes(&bytes) != blob.blob {
            return Err(invalid("saved domain content integrity mismatch"));
        }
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
) -> Result<ProjectWorkingCopy, ProjectCommandError> {
    let mut job = crate::reference_format::Budget::cold();
    read_document_with_budget(
        storage, state, principal, adapters, asset_id, context, &mut job,
    )
    .await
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
        storage, state, revision, mode, principal, adapters, request, false, None,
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
    source_head: Option<BlobId>,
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
    source_head: Option<BlobId>,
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
    source_head: Option<BlobId>,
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

enum DomainQueryResult {
    Full(ProjectDomainView),
    Projected(ProjectDomainProjectedView),
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn query_projected_at_head<S: AsyncStorage>(
    storage: &S,
    state: &ProjectResourceState,
    revision: ProjectRevision,
    mode: ProjectAccessMode,
    principal: &PrincipalContext,
    adapters: &[Arc<dyn ProjectDomainAdapter>],
    request: &ProjectDomainQuery,
    source_head: Option<BlobId>,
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
        source_head,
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
    source_head: Option<BlobId>,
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
    let context = OperationContext::default().with_budget(MAX_DOCUMENT);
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
    snapshot.canonicalize();
    let scope = request.query.scope.as_ref();
    if scope.is_some_and(|scope| !snapshot.nodes.iter().any(|node| &node.reference == scope)) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "query scope is not in this document",
        ));
    }
    let mut included: BTreeSet<_> = scope.into_iter().cloned().collect();
    if request.query.include_descendants && scope.is_some() {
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
            && (request.query.kinds.is_empty() || request.query.kinds.contains(&node.kind))
    });
    let mut filter = request.query.clone();
    filter.cursor = None;
    let binding_bytes = serde_json::to_vec(&(
        state.catalog.project_id,
        asset.id,
        saved,
        source_head,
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
        project: state.catalog.project_id,
        asset: asset.id,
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
