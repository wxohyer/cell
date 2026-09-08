#![cfg(target_arch = "wasm32")]

//! Real IndexedDB coverage for the generic saved-member relation contract.
//! The synthetic format and helpers are intentionally smaller than the native matrix.

use std::sync::Arc;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use cell_storage::{AsyncStorage, OperationContext, WebStorage};
use db::{AssetId, AssetKind, AssetPath, ResourceCatalog};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

const DOMAIN: &str = "test.web_member_relation";
type Session = ProjectResourceSession<WebStorage, SystemIdGenerator>;

// WebStorage has no public close operation. Observe only this file's random test
// database names, then explicitly close their real IDBDatabase connections. The
// interceptor is removed when the last tracker is released, including via Drop.
#[wasm_bindgen(inline_js = r#"
const watched = new Map();
let originalOpen;
let interceptedOpen;
export function trackRelationDatabase(name) {
    if (!name.startsWith('cell-test-domain-relations-') || watched.has(name)) {
        throw new Error('invalid or duplicate relation test database');
    }
    if (watched.size === 0) {
        originalOpen = IDBFactory.prototype.open;
        interceptedOpen = function(name, ...rest) {
            const request = Reflect.apply(originalOpen, this, [name, ...rest]);
            const scope = watched.get(String(name));
            if (scope) {
                request.addEventListener('success', () => scope.connections.add(request.result), { once: true });
            }
            return request;
        };
        IDBFactory.prototype.open = interceptedOpen;
    }
    const scope = { name, connections: new Set(), closed: false };
    watched.set(name, scope);
    return scope;
}
export function closeRelationDatabase(scope) {
    if (scope.closed) return 0;
    scope.closed = true;
    const count = scope.connections.size;
    for (const database of scope.connections) database.close();
    scope.connections.clear();
    watched.delete(scope.name);
    if (watched.size === 0 && IDBFactory.prototype.open === interceptedOpen) {
        IDBFactory.prototype.open = originalOpen;
    }
    return count;
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = trackRelationDatabase)]
    fn track_database(name: &str) -> JsValue;
    #[wasm_bindgen(js_name = closeRelationDatabase)]
    fn close_database(scope: &JsValue) -> u32;
}

struct ConnectionTracker(JsValue);
impl Drop for ConnectionTracker {
    fn drop(&mut self) {
        close_database(&self.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    #[serde(default = "v1")]
    schema_version: u32,
    members: Vec<String>,
    binding: Option<(AssetId, String)>,
}
fn v1() -> u32 {
    1
}
impl Default for Document {
    fn default() -> Self {
        Self {
            schema_version: 1,
            members: vec![],
            binding: None,
        }
    }
}
impl Document {
    fn descriptor(members: &[&str]) -> Self {
        Self {
            schema_version: 1,
            members: members.iter().map(|member| (*member).into()).collect(),
            binding: None,
        }
    }
    fn owner(asset: AssetId, member: &str) -> Self {
        Self {
            schema_version: 1,
            members: vec![],
            binding: Some((asset, member.into())),
        }
    }
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn decode(bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        serde_json::from_slice(bytes).map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
    }
    fn references(&self) -> Vec<ProjectDomainAssetReference> {
        self.binding
            .iter()
            .map(|(asset, _)| ProjectDomainAssetReference {
                asset: *asset,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: None,
            })
            .collect()
    }
}

struct MemberAdapter;
impl ProjectDomainAdapter for MemberAdapter {
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        Ok(if Document::decode(bytes)?.schema_version == 2 {
            5
        } else {
            2
        })
    }
    fn migrate_document(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        let mut document = Document::decode(bytes)?;
        if document.schema_version == 2 {
            return Ok(None);
        }
        document.schema_version = 2;
        Ok(Some(ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: document.bytes(),
            identity_map: Default::default(),
        }))
    }
    fn domain(&self) -> SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(Document::default().bytes())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        Document::decode(bytes).map(|_| ())
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(Document::decode(bytes)?.references())
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        _: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = Document::decode(bytes)?;
        let Some((asset, member)) = &document.binding else {
            return Ok(ProjectDomainRelationCheck::Complete);
        };
        let Some(descriptor) = descriptors.get(*asset, None) else {
            return Ok(ProjectDomainRelationCheck::Require(document.references()));
        };
        if !Document::decode(&descriptor.bytes)?
            .members
            .contains(member)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "member is absent from the saved browser descriptor",
            ));
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let Some(SemanticValue::Text(document)) =
            request.arguments.get(&"test.document".parse().unwrap())
        else {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "missing test document",
            ));
        };
        Ok(ProjectDomainApplyResult {
            bytes: Document::decode(document.as_bytes())?.bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}

async fn execute(
    session: &mut Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectCommandResult {
    let request = ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "browser member relation".into(),
        merge_key: None,
        dry_run: false,
        command,
    };
    session.execute(&request).await
}

async fn import(
    session: &mut Session,
    principal: &PrincipalContext,
    name: &str,
    document: Document,
) -> AssetId {
    let project = session.state().catalog.project_id;
    let result = execute(
        session,
        principal,
        ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project { id: project },
            files: vec![ProjectImportFile {
                name: name.into(),
                bytes: document.bytes(),
            }],
        },
    )
    .await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    session
        .state()
        .catalog
        .asset_by_path(&AssetPath::new(name).unwrap())
        .unwrap()
        .id
}

#[derive(Debug, PartialEq)]
struct Image {
    state: ProjectResourceState,
    revision: ProjectRevision,
    history: ProjectHistoryState,
    head: Vec<u8>,
}

struct Fixture {
    // Fields drop in declaration order: release the session before closing its DB.
    session: Session,
    principal: PrincipalContext,
    owner: AssetId,
    dependency: AssetId,
    database_name: String,
    tracker: ConnectionTracker,
}
impl Fixture {
    async fn new() -> Self {
        let project = SystemIdGenerator.generate();
        let database_name = format!("cell-test-domain-relations-{project}");
        let tracker = ConnectionTracker(track_database(&database_name));
        let storage = WebStorage::open(&database_name).await.unwrap();
        let principal = PrincipalContext::new(SystemIdGenerator.generate());
        let mut catalog = ResourceCatalog::new(project, "IndexedDB member relations");
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.domain.edit",
            "project.domain.commit",
            "project.migrate",
            "project.checkpoint",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    SystemIdGenerator.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = ProjectResourceSession::create(
            storage,
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SystemIdGenerator,
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(MemberAdapter))
            .unwrap();
        let dependency = import(
            &mut session,
            &principal,
            "descriptor.bin",
            Document::descriptor(&["a", "b"]),
        )
        .await;
        let owner = import(
            &mut session,
            &principal,
            "owner.bin",
            Document::owner(dependency, "a"),
        )
        .await;
        Self {
            session,
            principal,
            owner,
            dependency,
            database_name,
            tracker,
        }
    }
    async fn edit(&mut self, asset: AssetId, document: Document) -> ProjectCommandResult {
        execute(
            &mut self.session,
            &self.principal,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: SemanticRef::persistent(DOMAIN.parse().unwrap(), asset.into_raw()),
                    operation: "test.replace".parse().unwrap(),
                    arguments: [(
                        "test.document".parse().unwrap(),
                        SemanticValue::Text(String::from_utf8(document.bytes()).unwrap()),
                    )]
                    .into(),
                    expected_revision: None,
                    dry_run: false,
                },
            },
        )
        .await
    }
    async fn read(&self, asset: AssetId) -> ProjectAuthorDocument {
        self.session
            .read_author_document(
                &self.principal,
                &ProjectAuthorDocumentRequest {
                    project: self.session.state().catalog.project_id,
                    asset,
                    expected_project_revision: self.session.revision(),
                    max_bytes: 4096,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap()
    }
    async fn image(&self) -> Image {
        Image {
            state: self.session.state().clone(),
            revision: self.session.revision(),
            history: self.session.history_state(),
            head: self
                .session
                .storage()
                .read_async(
                    &"project://.cell/HEAD.json".parse().unwrap(),
                    &OperationContext::default(),
                )
                .await
                .unwrap(),
        }
    }
    async fn close_and_reopen(self) -> Self {
        let Self {
            session,
            principal,
            owner,
            dependency,
            database_name,
            tracker,
        } = self;
        drop(session);
        assert!(
            close_database(&tracker.0) > 0,
            "at least one actual IndexedDB connection must be explicitly closed"
        );
        drop(tracker);
        let tracker = ConnectionTracker(track_database(&database_name));
        let mut session = ProjectResourceSession::open(
            WebStorage::open(&database_name).await.unwrap(),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(MemberAdapter))
            .unwrap();
        Self {
            session,
            principal,
            owner,
            dependency,
            database_name,
            tracker,
        }
    }
}

#[wasm_bindgen_test(async)]
async fn indexeddb_owner_bindings_use_saved_members_instead_of_dirty_dependency_members() {
    let mut f = Fixture::new().await;
    let edited = f
        .edit(f.dependency, Document::descriptor(&["unsaved"]))
        .await;
    assert_eq!(edited.status, ProjectCommandStatus::Applied, "{edited:?}");
    let before = f.image().await;
    let owner = f.read(f.owner).await;
    assert_eq!(
        Document::decode(&owner.document.bytes).unwrap(),
        Document::owner(f.dependency, "a")
    );
    assert_eq!(
        f.image().await,
        before,
        "reading must not modify the IndexedDB session"
    );
    let result = f
        .edit(f.owner, Document::owner(f.dependency, "unsaved"))
        .await;
    assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
    assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
    assert_eq!(f.image().await, before);
    let f = f.close_and_reopen().await;
    assert_eq!(f.read(f.owner).await, owner);
    assert_eq!(f.session.state(), &before.state);
    assert_eq!(f.image().await.head, before.head);
}

#[wasm_bindgen_test(async)]
async fn indexeddb_rejected_dependency_save_preserves_both_owner_images_after_real_reconnect() {
    let mut f = Fixture::new().await;
    let edited = f.edit(f.owner, Document::owner(f.dependency, "b")).await;
    assert_eq!(edited.status, ProjectCommandStatus::Applied, "{edited:?}");
    let edited = f.edit(f.dependency, Document::descriptor(&["b"])).await;
    assert_eq!(edited.status, ProjectCommandStatus::Applied, "{edited:?}");
    let owner = f.read(f.owner).await;
    let dependency = f.read(f.dependency).await;
    let before = f.image().await;
    let result = execute(
        &mut f.session,
        &f.principal,
        ProjectCommand::CommitWorkingCopy {
            asset: f.dependency,
            message: "remove saved owner's member a".into(),
        },
    )
    .await;
    assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
    assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
    assert_eq!(f.image().await, before);
    let f = f.close_and_reopen().await;
    assert_eq!(f.session.access_mode(), ProjectAccessMode::ReadOnly);
    assert_eq!(f.session.state(), &before.state);
    assert_eq!(f.session.revision(), before.revision);
    assert_eq!(f.image().await.head, before.head);
    assert_eq!(f.read(f.owner).await, owner);
    assert_eq!(f.read(f.dependency).await, dependency);
}

#[wasm_bindgen_test(async)]
async fn indexeddb_epoch_five_migrates_both_images_and_survives_real_reconnect() {
    let mut f = Fixture::new().await;
    assert_eq!(
        f.edit(f.owner, Document::owner(f.dependency, "b"))
            .await
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        f.edit(f.dependency, Document::descriptor(&["b"]))
            .await
            .status,
        ProjectCommandStatus::Applied
    );
    let before = f.image().await;
    let saved_owner = f.session.state().catalog.assets[&f.owner]
        .current_revision
        .unwrap();
    let saved_dependency = f.session.state().catalog.assets[&f.dependency]
        .current_revision
        .unwrap();
    let mut newer = Document::owner(f.dependency, "b");
    newer.schema_version = 2;
    let rejected = f.edit(f.owner, newer).await;
    assert_eq!(rejected.status, ProjectCommandStatus::Unsupported);
    assert_eq!(rejected.diagnostics[0].code, ProjectErrorCode::Unsupported);
    assert_eq!(f.image().await, before);

    let plan = f
        .session
        .prepare_domain_migration(f.principal.clone(), &[f.owner, f.dependency])
        .await
        .unwrap();
    assert_eq!(plan.target_epoch(), 5);
    assert!(plan.needs_migration());
    assert_eq!(f.image().await, before, "preparing a barrier has no writes");
    assert_eq!(
        f.session.apply_domain_migration(plan).await.status,
        ProjectCommandStatus::Applied
    );
    let after = f.image().await;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&after.head).unwrap()["schema_version"],
        5
    );
    assert_eq!(
        after.state.catalog.project_id,
        before.state.catalog.project_id
    );
    for (asset, prior) in [(f.owner, saved_owner), (f.dependency, saved_dependency)] {
        let record = &after.state.catalog.assets[&asset];
        assert_eq!(record.id, asset);
        let revision = record.current_revision.unwrap();
        assert_eq!(after.state.catalog.revisions[&revision].parent, Some(prior));
    }
    let intent = f
        .session
        .storage()
        .read_async(
            &"project://.cell/domain-migrations/active.json"
                .parse()
                .unwrap(),
            &OperationContext::default(),
        )
        .await
        .unwrap();
    let intent: serde_json::Value = serde_json::from_slice(&intent).unwrap();
    assert_eq!(intent["schema"], 3);
    assert_eq!(intent["target_epoch"], 5);
    assert_eq!(intent["complete"], true);
    let repeated = f
        .session
        .prepare_domain_migration(f.principal.clone(), &[f.owner, f.dependency])
        .await
        .unwrap();
    assert!(!repeated.needs_migration());
    assert_eq!(
        f.session.apply_domain_migration(repeated).await.status,
        ProjectCommandStatus::Validated
    );
    assert_eq!(f.image().await, after);

    let f = f.close_and_reopen().await;
    assert_eq!(f.session.state(), &after.state);
    assert_eq!(f.session.revision(), after.revision);
    assert_eq!(f.image().await.head, after.head);
    for (asset, expected_saved, expected_draft) in [
        (
            f.owner,
            Document::owner(f.dependency, "a"),
            Document::owner(f.dependency, "b"),
        ),
        (
            f.dependency,
            Document::descriptor(&["a", "b"]),
            Document::descriptor(&["b"]),
        ),
    ] {
        let mut expected_saved = expected_saved;
        let mut expected_draft = expected_draft;
        expected_saved.schema_version = 2;
        expected_draft.schema_version = 2;
        let author = f.read(asset).await;
        assert_eq!(
            Document::decode(&author.document.bytes).unwrap(),
            expected_draft
        );
        let saved = f
            .session
            .read_resource_blob(
                &f.principal,
                &ProjectResourceBlobRequest {
                    project: after.state.catalog.project_id,
                    asset,
                    revision: after.state.catalog.assets[&asset].current_revision.unwrap(),
                    role: "content".into(),
                    max_bytes: 4096,
                    expected_project_revision: Some(after.revision),
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(Document::decode(&saved.bytes).unwrap(), expected_saved);
    }
    assert_eq!(
        f.session.state(),
        &after.state,
        "read-only reconnect must not rewrite either image"
    );
    assert_eq!(f.image().await.head, after.head);
}
