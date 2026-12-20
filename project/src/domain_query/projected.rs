//! Explicit field coverage for authorized domain reads. Authoritative Diff snapshots stay full.
use super::*;
use std::collections::BTreeMap;

/// `None` explicitly requests all properties. The default requests no properties.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProjectDomainProjection {
    pub properties: Option<BTreeSet<SemanticName>>,
    pub include_schema: bool,
    pub schema_operation: Option<SemanticName>,
    pub include_affordances: bool,
    pub include_relations: bool,
    pub include_description: bool,
    pub include_origin: bool,
    pub max_bytes: u32,
    pub schema_only: bool,
}

impl Default for ProjectDomainProjection {
    fn default() -> Self {
        Self {
            properties: Some(BTreeSet::new()),
            include_schema: false,
            schema_operation: None,
            include_affordances: false,
            include_relations: false,
            include_description: false,
            include_origin: false,
            max_bytes: 32 * 1024,
            schema_only: false,
        }
    }
}

impl ProjectDomainProjection {
    /// Pure input validation, reusable before a frontend opens or contacts a provider.
    pub fn validate(&self, request: &ProjectDomainQuery) -> Result<(), ProjectCommandError> {
        if self.max_bytes == 0 || self.max_bytes as usize > DOMAIN_QUERY_MAX_BYTES {
            return Err(invalid(
                "projected query max_bytes must be 1..=DOMAIN_QUERY_MAX_BYTES",
            ));
        }
        if self
            .properties
            .as_ref()
            .is_some_and(|names| names.len() > 256)
        {
            return Err(budget());
        }
        let query = &request.query;
        if self.schema_only
            && (query.scope.is_some()
                || !query.kinds.is_empty()
                || query.include_descendants
                || query.cursor.is_some()
                || query.limit.is_some())
        {
            return Err(invalid(
                "schema_only does not accept scope, kinds, descendants, cursor or limit",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDomainProjectedNode {
    pub reference: SemanticRef,
    pub kind: SemanticName,
    pub label: String,
    pub state: SemanticState,
    /// Complete intersection of source snapshot properties and the requested whitelist.
    /// An absent key is absent from that snapshot, not proof about the author document.
    pub properties: BTreeMap<SemanticName, SemanticProperty>,
    /// Preserve source Adapter omission markers independently of the whitelist.
    /// Project transports these markers without interpreting domain body semantics.
    pub source_omissions: BTreeMap<SemanticName, SemanticProperty>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relations: Option<Vec<SemanticRelation>>,
    /// IDs only. Descriptors remain available from the corresponding schema.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub affordances: Option<Vec<SemanticName>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<SemanticOrigin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDomainProjectionCoverage {
    pub projection: ProjectDomainProjection,
    /// Number of authorized nodes matching the complete scope/kind filter.
    /// Unknown for a schema-only read, which never constructs a snapshot.
    pub matched_nodes: Option<usize>,
    pub page_start: usize,
    pub returned_nodes: usize,
    /// True only when this response covers the entire matching set from offset zero.
    pub nodes_complete: bool,
}

/// A projected page, deliberately distinct from the complete SemanticSnapshot contract.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectDomainProjectedView {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub dirty: bool,
    pub read_only: bool,
    pub domain: SemanticName,
    pub scope: Option<SemanticRef>,
    /// Fingerprint of the complete source Adapter schema, before Host public filtering.
    pub schema_ref: BlobId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<ProjectDomainSchema>,
    pub nodes: Vec<ProjectDomainProjectedNode>,
    pub next_cursor: Option<String>,
    pub coverage: ProjectDomainProjectionCoverage,
}

impl ProjectDomainProjectedView {
    #[allow(dead_code)]
    #[allow(dead_code)]
    pub(crate) fn mark_read_only(&mut self) {
        self.read_only = true;
        for node in &mut self.nodes {
            node.state.read_only = true;
        }
    }
}

pub(super) struct ProjectedMetadata {
    pub project: ProjectId,
    pub asset: AssetId,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
    pub dirty: bool,
    pub read_only: bool,
}

pub(super) fn projected_view(
    metadata: ProjectedMetadata,
    mut schema: ProjectDomainSchema,
    scope: Option<SemanticRef>,
    projection: &ProjectDomainProjection,
) -> Result<ProjectDomainProjectedView, ProjectCommandError> {
    let schema_ref =
        BlobId::for_bytes(&serde_json::to_vec(&schema).map_err(|e| invalid(e.to_string()))?);
    if let Some(operation) = &projection.schema_operation {
        schema
            .operations
            .retain(|candidate| &candidate.action.operation == operation);
        if schema.operations.is_empty() {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "unknown domain schema operation",
            ));
        }
    }
    Ok(ProjectDomainProjectedView {
        project: metadata.project,
        asset: metadata.asset,
        project_revision: metadata.project_revision,
        document_revision: metadata.document_revision,
        dirty: metadata.dirty,
        read_only: metadata.read_only,
        domain: schema.domain.clone(),
        scope,
        schema_ref,
        schema: projection.include_schema.then_some(schema),
        nodes: vec![],
        next_cursor: None,
        coverage: ProjectDomainProjectionCoverage {
            projection: projection.clone(),
            matched_nodes: None,
            page_start: 0,
            returned_nodes: 0,
            nodes_complete: false,
        },
    })
}

pub(super) fn validate_projected_size(
    view: &ProjectDomainProjectedView,
) -> Result<(), ProjectCommandError> {
    if serde_json::to_vec(view)
        .map_err(|e| invalid(e.to_string()))?
        .len()
        > view.coverage.projection.max_bytes as usize
    {
        return Err(budget());
    }
    Ok(())
}

/// Field projection occurs only after complete scope traversal/filtering and before paging.
#[allow(dead_code)]
pub(super) fn projected_page(
    view: ProjectDomainProjectedView,
    schema: &ProjectDomainSchema,
    snapshot: SemanticSnapshot,
    binding: BlobId,
    offset: usize,
    limit: u32,
) -> Result<ProjectDomainProjectedView, ProjectCommandError> {
    let total = snapshot.nodes.len();
    let rows = snapshot.nodes.into_iter().skip(offset).take(limit as usize);
    projected_rows(view, schema, rows, total, binding, offset, limit)
}

pub(super) fn projected_rows(
    mut view: ProjectDomainProjectedView,
    schema: &ProjectDomainSchema,
    rows: impl Iterator<Item = SemanticNode>,
    total: usize,
    binding: BlobId,
    offset: usize,
    limit: u32,
) -> Result<ProjectDomainProjectedView, ProjectCommandError> {
    view.coverage.matched_nodes = Some(total);
    view.coverage.page_start = offset;
    let projection = &view.coverage.projection;
    let nodes = rows.map(|mut node| {
        node.state.read_only |= view.read_only;
        node.state.status = Some(
            if view.dirty {
                "project.dirty"
            } else {
                "project.clean"
            }
            .parse()
            .unwrap(),
        );
        let source_omissions = node
            .properties
            .iter()
            .filter(|(name, _)| name.as_str().ends_with(".omitted"))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        node.properties.retain(|name, _| {
            projection
                .properties
                .as_ref()
                .is_none_or(|names| names.contains(name))
        });
        ProjectDomainProjectedNode {
            reference: node.reference,
            kind: node.kind,
            label: node.label,
            state: node.state,
            properties: node.properties,
            source_omissions,
            description: projection
                .include_description
                .then_some(node.description)
                .flatten(),
            relations: projection.include_relations.then_some(node.relations),
            affordances: projection.include_affordances.then(|| {
                node.affordances
                    .into_iter()
                    .filter(|action| {
                        schema
                            .operations
                            .iter()
                            .any(|op| op.action.operation == action.operation)
                    })
                    .map(|action| action.operation)
                    .collect()
            }),
            origin: projection.include_origin.then_some(node.origin).flatten(),
        }
    });
    // The cursor and all coverage/schema metadata are part of the requested byte limit.
    // Reserve their complete final shape while measuring candidates linearly.
    let cursor = |kept| {
        serde_json::to_string(&Cursor {
            binding,
            offset: offset + kept,
        })
        .expect("cursor serializes")
    };
    view.next_cursor = (offset < total).then(|| cursor(limit as usize));
    view.coverage.returned_nodes = limit as usize;
    let base_bytes = serde_json::to_vec(&view)
        .map_err(|e| invalid(e.to_string()))?
        .len();
    let mut bytes = base_bytes;
    let mut kept = 0;
    for node in nodes {
        let node_bytes = serde_json::to_vec(&node)
            .map_err(|e| invalid(e.to_string()))?
            .len();
        if bytes
            .saturating_add(node_bytes)
            .saturating_add(usize::from(kept > 0))
            > projection.max_bytes as usize
        {
            break;
        }
        bytes += node_bytes + usize::from(kept > 0);
        view.nodes.push(node);
        kept += 1;
    }
    if kept == 0 && offset < total {
        return Err(budget());
    }
    view.coverage.returned_nodes = kept;
    view.coverage.nodes_complete = offset == 0 && kept == total;
    view.next_cursor = (offset + kept < total).then(|| cursor(kept));
    validate_projected_size(&view)?;
    Ok(view)
}
