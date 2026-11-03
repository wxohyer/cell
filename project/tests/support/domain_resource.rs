//! Neutral dependency-edit contract, shared by formal Native and Web providers.
#![allow(dead_code)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetRevisionId};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
pub const DOMAIN: &str = "test.resource_edit";
const SCHEMA: &str = "test.resource_edit.root.v1";
const MAX: u64 = 65536;
fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}
pub fn kind() -> AssetKind {
    AssetKind::Custom("neutral-reference-owner".into())
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub owner: AssetId,
    pub value: u64,
    pub target: Option<(AssetId, AssetRevisionId)>,
}
impl Body {
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
}
struct Root {
    encoded_len: usize,
    body: Body,
    references: Vec<ProjectDomainAssetReference>,
}
impl Root {
    fn open(owner: AssetId, bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        let body: Body = serde_json::from_slice(bytes).map_err(invalid)?;
        if body.owner != owner || body.value > 1000 {
            return Err(invalid("neutral complete identity/value"));
        }
        let references = body
            .target
            .iter()
            .map(|(asset, revision)| ProjectDomainAssetReference {
                asset: *asset,
                pinned_revision: Some(*revision),
                expected_kind: Some(kind()),
            })
            .collect();
        Ok(Self {
            encoded_len: bytes.len(),
            body,
            references,
        })
    }
}
fn target(owner: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        DOMAIN.parse().unwrap(),
        *owner.as_raw(),
        SemanticPath::new("body").unwrap(),
    )
}
fn diff(before: &Body, after: &Body) -> SemanticDiff {
    SemanticDiff {
        changes: vec![SemanticChange::PropertyChanged {
            target: target(before.owner),
            property: "body.state".parse().unwrap(),
            before: Some(SemanticValue::Text(
                String::from_utf8(before.bytes()).unwrap(),
            )),
            after: Some(SemanticValue::Text(
                String::from_utf8(after.bytes()).unwrap(),
            )),
        }],
    }
}
fn next(
    owner: AssetId,
    revision: u64,
    action: &SemanticActionRequest,
) -> Result<Body, ProjectCommandError> {
    if action.target != target(owner)
        || action.expected_revision != Some(revision)
        || action.dry_run
        || action.arguments.len() != 1
    {
        return Err(invalid("neutral exact action"));
    }
    let Some(SemanticValue::Text(json)) = action.arguments.get(
        &"body.after"
            .parse::<cell_semantics::SemanticName>()
            .unwrap(),
    ) else {
        return Err(invalid("neutral action body"));
    };
    Ok(Root::open(owner, json.as_bytes())?.body)
}
impl ProjectDomainWorkingState for Root {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.encoded_len
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
    fn encode(&self) -> Vec<u8> {
        self.body.bytes()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        action: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if action.operation.as_str() != "body.scalar" {
            return Err(invalid("resource action entered typed reducer"));
        }
        let after = next(owner, revision, action)?;
        if after.target != self.body.target {
            return Err(invalid("scalar cannot change references"));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::json!({"before":self.body,"after":after}),
            diff: diff(&self.body, &after),
            reverse_diff: diff(&after, &self.body),
        }))
    }
    fn transition(
        &self,
        delta: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let (before, after) = if reverse {
            (&delta["after"], &delta["before"])
        } else {
            (&delta["before"], &delta["after"])
        };
        let before: Body = serde_json::from_value(before.clone()).map_err(invalid)?;
        let after: Body = serde_json::from_value(after.clone()).map_err(invalid)?;
        if before != self.body || before.target != after.target {
            return Err(invalid("neutral typed exact source"));
        }
        Ok(Arc::new(Root::open(self.body.owner, &after.bytes())?))
    }
}
pub struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if *context.kind != kind()
            || !context.bindings.is_empty()
            || context.blobs.iter().any(|b| b.role != "attachment")
        {
            return Err(invalid("neutral import kind/roles/bindings"));
        }
        let mut body: Body = serde_json::from_slice(bytes).map_err(invalid)?;
        body.owner = context.identity.asset;
        Ok(Root::open(body.owner, &body.bytes())?.body.bytes())
    }
    fn validate_import_blob(
        &self,
        kind_value: &AssetKind,
        _: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if *kind_value != kind() || role != "attachment" || bytes != [42u8; 64] {
            return Err(invalid("neutral exact attachment layout"));
        }
        Ok(())
    }
    fn domain(&self) -> SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, k: &AssetKind) -> bool {
        *k == kind()
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(SCHEMA)
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(512)
    }
    fn canonical_document_size_upper_bound(
        &self,
        bytes: &[u8],
        _: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        Ok(Some(bytes.len()))
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(Body {
            owner,
            value: 0,
            target: None,
        }
        .bytes())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let body: Body = serde_json::from_slice(bytes).map_err(invalid)?;
        Root::open(body.owner, bytes).map(|_| ())
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(Root::open(owner, bytes)?.body.bytes())
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        Ok(Some(Arc::new(Root::open(owner, bytes)?)))
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        let body: Body = serde_json::from_slice(bytes).map_err(invalid)?;
        Ok(Root::open(body.owner, bytes)?.references)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: DOMAIN,
            canonical_version: 1,
            working_schema: SCHEMA,
            delta_version: 1,
            operations: &["body.bind", "body.scalar"],
            max_body_bytes: MAX,
            max_delta_bytes: MAX,
            max_paired_diff_bytes: MAX,
        })
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        delta: &serde_json::Value,
    ) -> Result<&'static [&'static str], ProjectCommandError> {
        if schema != SCHEMA {
            return Err(invalid("neutral persisted schema"));
        }
        for field in ["before", "after"] {
            Root::open(owner, &serde_json::to_vec(&delta[field]).map_err(invalid)?)?;
        }
        Ok(&[])
    }
    fn supports_resource_action(&self, r: &SemanticActionRequest) -> bool {
        r.operation.as_str() == "body.bind"
    }
    fn resource_action_upper_bound(
        &self,
        _: &dyn ProjectDomainWorkingState,
        _: &SemanticActionRequest,
        request_bytes: u64,
    ) -> Result<Option<ProjectDomainFullActionUpperBound>, ProjectCommandError> {
        Ok(Some(ProjectDomainFullActionUpperBound {
            admission_work_units: request_bytes * 16 + 4096,
            admission_staged_bytes: 8192,
            admission_resident_bytes: 8192,
            output_bytes: 1024,
            paired_diff_bytes: 8192,
            work_units: 1 << 20,
            staged_bytes: 1 << 20,
            resident_bytes: 1 << 20,
        }))
    }
    fn resource_action_sources(
        &self,
        _: &dyn ProjectDomainWorkingState,
        request: &SemanticActionRequest,
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        let Some(SemanticValue::Text(json)) = request.arguments.get(
            &"body.after"
                .parse::<cell_semantics::SemanticName>()
                .unwrap(),
        ) else {
            return Err(invalid("neutral source plan"));
        };
        self.referenced_assets(json.as_bytes())
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let before = Root::open(owner, bytes)?.body;
        let after = next(owner, revision, request)?;
        Ok(ProjectDomainApplyResult {
            bytes: after.bytes(),
            diff: diff(&before, &after),
            reverse_diff: diff(&after, &before),
        })
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        owner: AssetId,
        bytes: &[u8],
        sources: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let root = Root::open(owner, bytes)?;
        for reference in &root.references {
            if sources
                .get(reference.asset, reference.pinned_revision)
                .is_none()
            {
                return Ok(ProjectDomainRelationCheck::Require(root.references));
            }
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
}
pub fn adapter() -> Arc<dyn ProjectDomainAdapter> {
    Arc::new(Adapter)
}
pub async fn read(session: &ProjectSessionHandle, asset: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: MAX,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
pub async fn edit(
    session: &ProjectSessionHandle,
    command: ProjectCommand,
) -> ProjectSessionEditResult {
    let before = session.edit_cursor().unwrap();
    let result = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "neutral body and dependencies".into(),
            session.current_project_revision().unwrap(),
            before,
        )
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.to.seq, before.seq + 1);
    result
}
pub async fn save(session: &ProjectSessionHandle) {
    let prepared = session
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "neutral save".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let result = session.apply_prepared_session_save(prepared).await.unwrap();
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    assert_eq!(
        session.flush_session_recovery().await.unwrap(),
        session.edit_cursor().unwrap().seq
    );
}
pub async fn action(
    session: &ProjectSessionHandle,
    asset: AssetId,
    after: Body,
    op: &str,
) -> ProjectCommand {
    let author = read(session, asset).await;
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: target(asset),
            operation: op.parse().unwrap(),
            expected_revision: Some(author.document.revision),
            arguments: BTreeMap::from([(
                "body.after".parse().unwrap(),
                SemanticValue::Text(String::from_utf8(after.bytes()).unwrap()),
            )]),
            dry_run: false,
        },
    }
}
pub async fn exercise(session: &ProjectSessionHandle) -> (AssetId, Body, Vec<db::DependencyEdge>) {
    edit(
        session,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            name: "A.neutral".into(),
            kind: kind(),
        },
    )
    .await;
    // B has an actual saved descriptor and an independent binary role.
    let context = OperationContext::default();
    let run = session
        .begin_import(
            ImportBudget::default(),
            session.current_project_revision().unwrap(),
            context.clone(),
        )
        .await
        .unwrap();
    let blob = session
        .stage_import_blob(&run, &[42u8; 64], context.clone())
        .await
        .unwrap();
    let seal = session.seal_import(&run, context.clone()).await.unwrap();
    let candidate = ImportCandidateAsset {
        key: CandidateAssetKey::new("source").unwrap(),
        kind: kind(),
        path: db::AssetPath::new("B.neutral").unwrap(),
        display_name: "B.neutral".into(),
        tags: Default::default(),
        document: Body {
            owner: SystemIdGenerator.generate(),
            value: 0,
            target: None,
        }
        .bytes(),
        blobs: vec![ImportCandidateBlob {
            role: "attachment".into(),
            blob,
        }],
        bindings: BTreeMap::new(),
    };
    let plan = session
        .prepare_import_graph(
            seal,
            ImportCandidateGraph {
                assets: vec![candidate],
                ..Default::default()
            },
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            "neutral exact multirole source".into(),
            session.current_project_revision().unwrap(),
            context,
        )
        .await
        .unwrap();
    let before = session.edit_cursor().unwrap();
    let accepted = session
        .accept_prepared_session_edit(plan, before)
        .await
        .unwrap();
    assert_eq!(
        accepted.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{accepted:?}"
    );
    assert_eq!(accepted.to.seq, before.seq + 1);
    save(session).await;
    let catalog = session.current_catalog().unwrap();
    let a = catalog
        .assets
        .values()
        .find(|a| a.path.as_str().ends_with("A.neutral"))
        .unwrap()
        .id;
    let b = catalog
        .assets
        .values()
        .find(|a| a.path.as_str().ends_with("B.neutral"))
        .unwrap()
        .id;
    let r1 = catalog.assets[&b].current_revision.unwrap();
    assert!(
        catalog.revisions[&r1]
            .blobs
            .iter()
            .any(|blob| blob.role == "attachment")
    );
    let bound = Body {
        owner: a,
        value: 1,
        target: Some((b, r1)),
    };
    let command = action(session, a, bound.clone(), "body.bind").await;
    let result = edit(session, command).await;
    assert!(
        result
            .changes
            .iter()
            .any(|c| matches!(c,ProjectChange::AssetDependenciesChanged{asset,..} if *asset==a))
    );
    assert_eq!(
        read(session, a).await.references[0].pinned_revision,
        Some(r1)
    );
    let command = action(
        session,
        b,
        Body {
            owner: b,
            value: 2,
            target: None,
        },
        "body.scalar",
    )
    .await;
    edit(session, command).await;
    save(session).await;
    let r2 = session.current_catalog().unwrap().assets[&b]
        .current_revision
        .unwrap();
    assert_ne!(r1, r2);
    assert!(
        session.current_catalog().unwrap().revisions[&r2]
            .blobs
            .iter()
            .any(|blob| blob.role == "attachment")
    );
    assert_eq!(
        read(session, a).await.references[0].pinned_revision,
        Some(r1)
    );
    let rebound = Body {
        owner: a,
        value: 3,
        target: Some((b, r2)),
    };
    let command = action(session, a, rebound.clone(), "body.bind").await;
    edit(session, command).await;
    edit(session, ProjectCommand::Undo).await;
    assert_eq!(
        read(session, a).await.references[0].pinned_revision,
        Some(r1)
    );
    edit(session, ProjectCommand::Redo).await;
    assert_eq!(
        read(session, a).await.references[0].pinned_revision,
        Some(r2)
    );
    let removed = Body {
        owner: a,
        value: 4,
        target: None,
    };
    let command = action(session, a, removed, "body.bind").await;
    edit(session, command).await;
    assert!(read(session, a).await.references.is_empty());
    edit(session, ProjectCommand::Undo).await;
    let before_cursor = session.edit_cursor().unwrap();
    let before = read(session, a).await;
    let command = action(
        session,
        a,
        Body {
            owner: a,
            value: 5,
            target: Some((b, SystemIdGenerator.generate())),
        },
        "body.bind",
    )
    .await;
    let rejected = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "missing exact source".into(),
            session.current_project_revision().unwrap(),
            before_cursor,
        )
        .await
        .unwrap();
    assert_ne!(rejected.status, ProjectSessionEditStatus::AcceptedInSession);
    assert_eq!(session.edit_cursor().unwrap(), before_cursor);
    assert_eq!(read(session, a).await.document, before.document);
    save(session).await;
    (a, rebound, session.current_catalog().unwrap().dependencies)
}
pub async fn assert_reopened(
    session: &ProjectSessionHandle,
    asset: AssetId,
    expected: &Body,
    deps: &[db::DependencyEdge],
) {
    let author = read(session, asset).await;
    let body: Body =
        serde_json::from_slice(author.document.bytes.materialize(MAX as usize).unwrap()).unwrap();
    assert_eq!(&body, expected);
    assert_eq!(session.current_catalog().unwrap().dependencies, deps);
}
