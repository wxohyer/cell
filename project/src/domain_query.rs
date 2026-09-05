//! Authorized, revision-bound domain discovery. Internal diff snapshots never pass through paging.
use crate::*;
use cell_permission::PrincipalContext;
use cell_semantics::*;
use cell_storage::{AsyncStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::Arc};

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
    if request.schema_version != SEMANTIC_SCHEMA_VERSION {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "unsupported semantic protocol version",
        ));
    }
    // Apply the same denial before looking up names or returning existence metadata.
    crate::external_plan::authorize(state, principal, "asset.view", Some(request.asset))?;
    let asset = state
        .catalog
        .assets
        .get(&request.asset)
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
    let (bytes, document_revision, dirty) = if let Some(copy) = state.working_copies.get(&asset.id)
    {
        if copy.bytes.len() as u64 > MAX_DOCUMENT {
            return Err(budget());
        }
        (copy.bytes.clone(), copy.revision, copy.dirty)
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
        if metadata.len > MAX_DOCUMENT {
            return Err(budget());
        }
        let bytes = storage
            .read_async(&path, &OperationContext::default())
            .await
            .map_err(|e| invalid(e.to_string()))?;
        if bytes.len() as u64 != blob.len || BlobId::for_bytes(&bytes) != blob.blob {
            return Err(invalid("saved domain content integrity mismatch"));
        }
        (bytes, 0, false)
    } else {
        (adapter.create_document(asset.id)?, 0, false)
    };
    if bytes.len() as u64 > MAX_DOCUMENT {
        return Err(budget());
    }
    for referenced in adapter.referenced_assets(&bytes)? {
        crate::external_plan::authorize(state, principal, "asset.view", Some(referenced))?;
    }
    let read_only = mode != ProjectAccessMode::Writable
        || crate::external_plan::authorize(state, principal, "project.domain.edit", Some(asset.id))
            .is_err();
    let schema = adapter.operation_schema()?;
    let mut snapshot = adapter.query_snapshot(asset.id, &bytes, document_revision)?;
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
    let binding = BlobId::for_bytes(
        &serde_json::to_vec(&(
            state.catalog.project_id,
            asset.id,
            revision,
            document_revision,
            BlobId::for_bytes(&bytes),
            principal,
            mode,
            &filter,
        ))
        .map_err(|e| invalid(e.to_string()))?,
    );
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
        node.state.read_only = read_only;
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
    Ok(view)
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
