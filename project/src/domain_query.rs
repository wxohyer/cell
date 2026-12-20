//! Authorized, revision-bound domain discovery. Internal diff snapshots never pass through paging.
use crate::*;
use cell_semantics::*;
use db::{AssetId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod projected;
pub use projected::{
    ProjectDomainProjectedNode, ProjectDomainProjectedView, ProjectDomainProjection,
    ProjectDomainProjectionCoverage,
};

pub const DOMAIN_QUERY_MAX_BYTES: usize = 2 * 1024 * 1024;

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
    #[allow(dead_code)]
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
pub(crate) enum DomainQueryResult {
    Full(ProjectDomainView),
    Projected(ProjectDomainProjectedView),
}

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
        crate::budget::ColdDomainBudget::new().prepare_environment(adapter)?;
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
        &mut crate::budget::ColdDomainBudget::new(),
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
    job: &mut crate::budget::ColdDomainBudget,
    schema: impl FnOnce() -> Result<ProjectDomainSchema, ProjectCommandError>,
    bind: impl FnOnce(&ProjectDomainSchema, &SemanticQuery) -> Result<BlobId, ProjectCommandError>,
) -> Result<Option<DomainQueryResult>, ProjectCommandError> {
    job.prepare_environment(adapter)?;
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
        job,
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
