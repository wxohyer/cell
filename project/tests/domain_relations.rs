#![cfg(not(target_arch = "wasm32"))]

//! A small author domain: an owner selects a named member of a saved descriptor.
//! No production 3D format, renderer, or editor is involved in these project-boundary tests.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticRef, SemanticSnapshot, SemanticValue,
};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, AssetRevisionId, BlobId,
    BlobReference, ResourceCatalog,
};
use serde::{Deserialize, Serialize};

const DOMAIN: &str = "test.member_relation";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberReference {
    asset: AssetId,
    revision: Option<AssetRevisionId>,
    member: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema: u32,
    members: Vec<String>,
    reference: Option<MemberReference>,
    note: String,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            schema: 1,
            members: vec![],
            reference: None,
            note: String::new(),
        }
    }
}
impl Document {
    fn descriptor(members: &[&str]) -> Self {
        Self {
            members: members.iter().map(|v| (*v).into()).collect(),
            ..Default::default()
        }
    }
    fn owner(asset: AssetId, member: &str) -> Self {
        Self {
            reference: Some(MemberReference {
                asset,
                revision: None,
                member: member.into(),
            }),
            ..Default::default()
        }
    }
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn decode(bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        let document: Self = serde_json::from_slice(bytes).map_err(invalid)?;
        if !matches!(document.schema, 1 | 2)
            || document.members.iter().any(String::is_empty)
            || document.members.iter().collect::<BTreeSet<_>>().len() != document.members.len()
            || document
                .reference
                .as_ref()
                .is_some_and(|reference| reference.member.is_empty())
        {
            return Err(invalid("invalid local member identity"));
        }
        Ok(document)
    }
    fn references(&self) -> Vec<ProjectDomainAssetReference> {
        self.reference
            .iter()
            .map(|reference| ProjectDomainAssetReference {
                asset: reference.asset,
                expected_kind: Some(AssetKind::Binary),
                pinned_revision: reference.revision,
            })
            .collect()
    }
}

fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}

#[derive(Clone, Debug)]
struct Observation {
    owner: AssetId,
    dependency: AssetId,
    revision: AssetRevisionId,
    hash: BlobId,
}

#[derive(Default)]
struct MemberAdapter {
    observed: Mutex<Vec<Observation>>,
}
impl ProjectDomainAdapter for MemberAdapter {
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
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        let document = Document::decode(bytes)?;
        let Some(reference) = &document.reference else {
            return Ok(ProjectDomainRelationCheck::Complete);
        };
        let Some(descriptor) = descriptors.get(reference.asset, reference.revision) else {
            return Ok(ProjectDomainRelationCheck::Require(document.references()));
        };
        if descriptor.asset != reference.asset
            || descriptor.kind != AssetKind::Binary
            || reference
                .revision
                .is_some_and(|revision| revision != descriptor.revision)
            || BlobId::for_bytes(&descriptor.bytes) != descriptor.hash
        {
            return Err(invalid(
                "descriptor identity, kind, revision or content hash disagrees",
            ));
        }
        self.observed.lock().unwrap().push(Observation {
            owner: asset,
            dependency: descriptor.asset,
            revision: descriptor.revision,
            hash: descriptor.hash,
        });
        if !Document::decode(&descriptor.bytes)?
            .members
            .contains(&reference.member)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "selected member does not exist in the saved descriptor",
            ));
        }
        Ok(ProjectDomainRelationCheck::Complete)
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = Document::decode(bytes)?;
        if *context.kind != AssetKind::Binary
            || !context.blobs.is_empty()
            || context.bindings.keys().any(|slot| slot != "descriptor")
        {
            return Err(invalid("invalid synthetic import context"));
        }
        if let Some(binding) = context.bindings.get("descriptor") {
            let reference = document
                .reference
                .as_mut()
                .ok_or_else(|| invalid("missing member binding"))?;
            reference.asset = binding.asset;
            reference.revision = binding.revision;
        }
        Ok(document.bytes())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request
            .expected_revision
            .is_some_and(|expected| expected != revision)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "stale author revision",
            ));
        }
        let Some(SemanticValue::Text(value)) =
            request.arguments.get(&"test.document".parse().unwrap())
        else {
            return Err(invalid("missing replacement author document"));
        };
        let document = Document::decode(value.as_bytes())?;
        Ok(ProjectDomainApplyResult {
            bytes: document.bytes(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn duplicate_document(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        mapping: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = Document::decode(bytes)?;
        if let Some(reference) = &mut document.reference
            && let Some(target) = mapping.get(&reference.asset)
        {
            if reference.revision.is_some() {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::Unsupported,
                    "pinned copy needs revision mapping",
                ));
            }
            reference.asset = *target;
        }
        Ok(document.bytes())
    }
    fn migrate_document(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Option<ProjectDomainMigration>, ProjectCommandError> {
        let mut document = Document::decode(bytes)?;
        if document.schema == 2 {
            return Ok(None);
        }
        // The synthetic legacy label can name the member after migration. This
        // gives the integration test a locally valid conversion whose new cross-
        // resource target must be checked, independently of the old author image.
        if let Some(member) = document.note.strip_prefix("legacy-member:") {
            document
                .reference
                .as_mut()
                .ok_or_else(|| invalid("legacy member alias lacks a descriptor"))?
                .member = member.to_owned();
            document.note.clear();
        }
        document.schema = 2;
        Ok(Some(ProjectDomainMigration {
            from_schema: 1,
            to_schema: 2,
            bytes: document.bytes(),
            identity_map: BTreeMap::new(),
        }))
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: vec![],
        })
    }
    fn query_snapshot(
        &self,
        _: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        self.validate_document(bytes)?;
        Ok(SemanticSnapshot::new(self.domain(), revision))
    }
}

fn path(value: &str) -> VirtualPath {
    VirtualPath::new(StorageScheme::Project, value).unwrap()
}
fn object_path(hash: BlobId) -> VirtualPath {
    let hex = hash.hex();
    path(&format!(".cell/objects/{}/{hex}", &hex[..2]))
}

struct Snapshot {
    state: ProjectResourceState,
    revision: ProjectRevision,
    history: ProjectHistoryState,
    head: Vec<u8>,
}
struct Fixture {
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: PrincipalContext,
    restricted: PrincipalContext,
    commands: SequenceIdGenerator,
    owner: AssetId,
    descriptor: AssetId,
    adapter: Arc<MemberAdapter>,
}
impl Fixture {
    async fn new() -> Self {
        Self::seed("a", None, &["a", "b"], None).await
    }
    async fn seed(
        owner_saved: &str,
        owner_dirty: Option<&str>,
        descriptor_saved: &[&str],
        descriptor_dirty: Option<&[&str]>,
    ) -> Self {
        let mut ids = SequenceIdGenerator::new(1_340_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let restricted = PrincipalContext::new(ids.generate());
        let owner: AssetId = ids.generate();
        let descriptor: AssetId = ids.generate();
        let mut catalog = ResourceCatalog::new(project, "Saved member relations");
        for subject in [&principal, &restricted] {
            for capability in [
                "asset.view",
                "project.resource.import",
                "project.resource.reconcile",
                "project.resource.create",
                "project.resource.duplicate",
                "project.resource.delete",
                "project.resource.restore",
                "project.resource.rename",
                "project.domain.edit",
                "project.domain.commit",
                "project.checkpoint",
                "project.migrate",
            ] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(subject.principal()),
                        capability.parse().unwrap(),
                        db::project_scope(&catalog).unwrap(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
        }
        let storage = MemoryStorage::default();
        let now = chrono::Utc::now();
        for (asset, name, document) in [
            (owner, "owner.bin", Document::owner(descriptor, owner_saved)),
            (
                descriptor,
                "descriptor.bin",
                Document::descriptor(descriptor_saved),
            ),
        ] {
            let revision: AssetRevisionId = ids.generate();
            let bytes = document.bytes();
            let hash = BlobId::for_bytes(&bytes);
            storage
                .write_atomic(&object_path(hash), &bytes, &OperationContext::default())
                .unwrap();
            storage
                .write_atomic(
                    &path(&format!("Content/{name}")),
                    &bytes,
                    &OperationContext::default(),
                )
                .unwrap();
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(name).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: Some(revision),
                    created_at: now,
                    updated_at: now,
                },
            );
            catalog.revisions.insert(
                revision,
                AssetRevision {
                    id: revision,
                    asset_id: asset,
                    parent: None,
                    author: principal.principal(),
                    created_at: now,
                    message: "saved seed".into(),
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
        }
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(restricted.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&catalog, descriptor).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        // Deliberately no dependency index: existing projects may predate the relation protocol.
        assert!(catalog.dependencies.is_empty());
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        for (asset, document) in [
            (
                owner,
                owner_dirty.map(|member| Document::owner(descriptor, member)),
            ),
            (descriptor, descriptor_dirty.map(Document::descriptor)),
        ] {
            if let Some(document) = document {
                state.working_copies.insert(
                    asset,
                    ProjectWorkingCopy {
                        domain: DOMAIN.into(),
                        revision: 7,
                        bytes: document.bytes().into(),
                        dirty: true,
                    },
                );
            }
        }
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(1_350_000),
            Default::default(),
        )
        .await
        .unwrap();
        let adapter = Arc::new(MemberAdapter::default());
        session.register_domain_adapter(adapter.clone()).unwrap();
        Self {
            session,
            principal,
            restricted,
            commands: SequenceIdGenerator::new(1_360_000),
            owner,
            descriptor,
            adapter,
        }
    }
    fn root(&self) -> ProjectEntryRef {
        ProjectEntryRef::Project {
            id: self.session.state().catalog.project_id,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.commands.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "member relation regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn edit_command(&mut self, asset: AssetId, document: Document) -> ProjectCommand {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: self.commands.generate(),
                target: SemanticRef::persistent(DOMAIN.parse().unwrap(), asset.into_raw()),
                operation: "test.replace".parse().unwrap(),
                arguments: [(
                    "test.document".parse().unwrap(),
                    SemanticValue::Text(String::from_utf8(document.bytes()).unwrap()),
                )]
                .into(),
                expected_revision: self
                    .session
                    .state()
                    .working_copies
                    .get(&asset)
                    .map(|copy| copy.revision),
                dry_run: false,
            },
        }
    }
    async fn applied(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        result
    }
    async fn edit(&mut self, asset: AssetId, document: Document) {
        let command = self.edit_command(asset, document);
        self.applied(command).await;
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            state: self.session.state().clone(),
            revision: self.session.revision(),
            history: self.session.history_state(),
            head: self
                .session
                .storage()
                .read(&path(".cell/HEAD.json"), &OperationContext::default())
                .unwrap(),
        }
    }
    fn unchanged(&self, before: &Snapshot) {
        assert_eq!(self.session.state(), &before.state);
        assert_eq!(self.session.revision(), before.revision);
        assert_eq!(self.session.history_state(), before.history);
        assert_eq!(self.snapshot().head, before.head);
    }
    fn saved_blob(&self, asset: AssetId) -> BlobReference {
        let revision = self.session.state().catalog.assets[&asset]
            .current_revision
            .unwrap();
        self.session.state().catalog.revisions[&revision]
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .unwrap()
            .clone()
    }
    fn saved_document(&self, asset: AssetId) -> Document {
        let blob = self.saved_blob(asset);
        Document::decode(
            &self
                .session
                .storage()
                .read(&object_path(blob.blob), &OperationContext::default())
                .unwrap(),
        )
        .unwrap()
    }
    fn author_request(&self, asset: AssetId) -> ProjectAuthorDocumentRequest {
        ProjectAuthorDocumentRequest {
            project: self.session.state().catalog.project_id,
            asset,
            expected_project_revision: self.session.revision(),
            max_bytes: 4096,
        }
    }
    async fn read(&self, asset: AssetId) -> Result<ProjectAuthorDocument, ProjectSessionPortError> {
        self.session
            .read_author_document(
                &self.principal,
                &self.author_request(asset),
                &OperationContext::default(),
            )
            .await
    }
    async fn reopen(self) -> Self {
        let Self {
            session,
            principal,
            restricted,
            commands,
            owner,
            descriptor,
            adapter,
        } = self;
        let mut session = ProjectResourceSession::open(
            session.into_storage(),
            ProjectAccessMode::ReadOnly,
            SequenceIdGenerator::new(1_370_000),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        Self {
            session,
            principal,
            restricted,
            commands,
            owner,
            descriptor,
            adapter,
        }
    }
}

fn candidate(name: &str, document: Document) -> ImportCandidateAsset {
    ImportCandidateAsset {
        key: CandidateAssetKey::new(name).unwrap(),
        kind: AssetKind::Binary,
        path: AssetPath::new(format!("{name}.bin")).unwrap(),
        display_name: name.into(),
        tags: Default::default(),
        document: document.bytes(),
        blobs: vec![],
        bindings: Default::default(),
    }
}

#[test]
fn candidate_graph_validates_members_in_new_objects_independent_of_order() {
    pollster::block_on(async {
        for reverse in [false, true] {
            let mut f = Fixture::new().await;
            let context = OperationContext::default();
            let run = f
                .session
                .begin_import(
                    &f.principal,
                    f.session.revision(),
                    ImportBudget::default(),
                    &context,
                )
                .await
                .unwrap();
            let seal = f
                .session
                .seal_import(&run, &f.principal, &context)
                .await
                .unwrap();
            let mut owner = candidate("new-owner", Document::owner(f.descriptor, "fresh"));
            owner.bindings.insert(
                "descriptor".into(),
                ImportAssetTarget::candidate(CandidateAssetKey::new("new-descriptor").unwrap()),
            );
            let descriptor = candidate("new-descriptor", Document::descriptor(&["fresh"]));
            let mut graph = ImportCandidateGraph {
                assets: vec![owner, descriptor],
                ..Default::default()
            };
            if reverse {
                graph.assets.reverse();
            }
            let request = f.request(ProjectCommand::ImportResourceGraph {
                destination: f.root(),
            });
            let before = f.snapshot();
            let prepared = f
                .session
                .prepare_import_graph(&request, seal, graph, &context)
                .await
                .unwrap();
            f.unchanged(&before);
            let identities = prepared.imported_assets();
            let imported_owner = identities[&CandidateAssetKey::new("new-owner").unwrap()].asset;
            let imported_descriptor =
                identities[&CandidateAssetKey::new("new-descriptor").unwrap()];
            let new_hash = BlobId::for_bytes(&Document::descriptor(&["fresh"]).bytes());
            assert!(
                f.session
                    .storage()
                    .metadata(&object_path(new_hash))
                    .is_err(),
                "preparation must validate unpublished candidate bytes without writing their CAS objects"
            );
            assert!(
                f.adapter
                    .observed
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|read| read.owner == imported_owner
                        && read.dependency == imported_descriptor.asset
                        && Some(read.revision) == imported_descriptor.revision
                        && read.hash == new_hash)
            );
            let result = f.session.apply_prepared(prepared).await;
            assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
            let document =
                Document::decode(&f.read(imported_owner).await.unwrap().document.bytes).unwrap();
            assert_eq!(document.reference.unwrap().asset, imported_descriptor.asset);
        }
    });
}

#[test]
fn dependencies_use_saved_descriptors_and_never_their_dirty_author_drafts() {
    pollster::block_on(async {
        let mut f = Fixture::seed("a", None, &["a"], Some(&["b"])).await;
        let before = f.snapshot();
        let saved_revision = f.session.state().catalog.assets[&f.descriptor]
            .current_revision
            .unwrap();
        let saved_hash = f.saved_blob(f.descriptor).blob;
        assert_eq!(
            Document::decode(&f.read(f.owner).await.unwrap().document.bytes)
                .unwrap()
                .reference
                .unwrap()
                .member,
            "a"
        );
        assert!(
            f.adapter
                .observed
                .lock()
                .unwrap()
                .iter()
                .any(|read| read.owner == f.owner
                    && read.revision == saved_revision
                    && read.hash == saved_hash)
        );
        f.unchanged(&before);
        let command = f.edit_command(f.owner, Document::owner(f.descriptor, "b"));
        let request = f.request(command);
        let error = f
            .session
            .prepare_command(&request)
            .await
            .err()
            .expect("unsaved member cannot authorize an owner binding");
        assert_eq!(error.code, ProjectErrorCode::InvalidTarget);
        f.unchanged(&before);
    });
}

#[test]
fn dependency_commit_rechecks_unchanged_saved_and_dirty_owners_without_an_index() {
    pollster::block_on(async {
        for remaining in ["a", "b"] {
            let mut f = Fixture::seed("a", Some("b"), &["a", "b"], None).await;
            assert!(f.session.state().catalog.dependencies.is_empty());
            f.edit(f.descriptor, Document::descriptor(&[remaining]))
                .await;
            assert!(f.session.state().catalog.dependencies.is_empty());
            let before = f.snapshot();
            let request = f.request(ProjectCommand::CommitWorkingCopy {
                asset: f.descriptor,
                message: "remove a member needed by an unchanged owner".into(),
            });
            let error = f
                .session
                .prepare_command(&request)
                .await
                .err()
                .expect("both saved owner and dirty owner must remain valid");
            assert_eq!(
                error.code,
                ProjectErrorCode::InvalidTarget,
                "remaining member {remaining}"
            );
            f.unchanged(&before);
            let mut preview = request.clone();
            preview.dry_run = true;
            let result = f.session.execute(&preview).await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
            f.unchanged(&before);
        }
    });
}

#[test]
fn saving_a_dependency_draft_cannot_invalidate_an_unchanged_owner() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(f.descriptor, Document::descriptor(&["b"])).await;
        // The draft is editable; readers still use the saved descriptor containing a.
        f.read(f.owner).await.unwrap();
        let before = f.snapshot();
        let request = f.request(ProjectCommand::CommitWorkingCopy {
            asset: f.descriptor,
            message: "remove member".into(),
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
        f.unchanged(&before);
    });
}

#[test]
fn exact_revision_bindings_keep_their_saved_member_after_current_revision_changes() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let pinned = f.session.state().catalog.assets[&f.descriptor]
            .current_revision
            .unwrap();
        let mut document = Document::owner(f.descriptor, "a");
        document.reference.as_mut().unwrap().revision = Some(pinned);
        f.edit(f.owner, document).await;
        f.applied(ProjectCommand::CommitWorkingCopy {
            asset: f.owner,
            message: "pin descriptor".into(),
        })
        .await;
        f.edit(f.descriptor, Document::descriptor(&["b"])).await;
        f.applied(ProjectCommand::CommitWorkingCopy {
            asset: f.descriptor,
            message: "update current descriptor while preserving the old pin".into(),
        })
        .await;
        assert_ne!(
            f.session.state().catalog.assets[&f.descriptor].current_revision,
            Some(pinned)
        );
        f.adapter.observed.lock().unwrap().clear();
        f.read(f.owner).await.unwrap();
        assert!(
            f.adapter
                .observed
                .lock()
                .unwrap()
                .iter()
                .any(|read| read.owner == f.owner && read.revision == pinned)
        );
    });
}

#[test]
fn joint_copy_validates_saved_and_dirty_members_against_the_copied_descriptor() {
    pollster::block_on(async {
        let mut f = Fixture::seed("a", Some("b"), &["a", "b"], None).await;
        let source = f.snapshot();
        let request = f.request(ProjectCommand::DuplicateAssets {
            assets: vec![f.owner, f.descriptor],
            destination: f.root(),
        });
        let prepared = f.session.prepare_command(&request).await.unwrap();
        let copied = prepared.affected_assets().to_vec();
        f.unchanged(&source);
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        let copied_owner = *copied
            .iter()
            .find(|asset| f.saved_document(**asset).reference.is_some())
            .unwrap();
        let copied_descriptor = *copied
            .iter()
            .find(|asset| f.saved_document(**asset).reference.is_none())
            .unwrap();
        for (document, member) in [
            (f.saved_document(copied_owner), "a"),
            (
                Document::decode(&f.session.state().working_copies[&copied_owner].bytes).unwrap(),
                "b",
            ),
        ] {
            let reference = document.reference.unwrap();
            assert_eq!(reference.asset, copied_descriptor);
            assert_eq!(reference.member, member);
            assert!(
                f.saved_document(copied_descriptor)
                    .members
                    .contains(&reference.member)
            );
        }
        assert_eq!(
            f.session.state().working_copies[&f.owner],
            source.state.working_copies[&f.owner]
        );
        assert_eq!(
            f.session.state().catalog.assets[&f.owner],
            source.state.catalog.assets[&f.owner]
        );
        f.applied(ProjectCommand::Undo).await;
        assert!(
            copied
                .iter()
                .all(|asset| !f.session.state().catalog.assets.contains_key(asset))
        );
        f.applied(ProjectCommand::Redo).await;
        f.read(copied_owner).await.unwrap();
        assert_eq!(
            f.saved_document(copied_owner).reference.unwrap().asset,
            copied_descriptor
        );
    });
}

#[test]
fn undo_and_redo_recheck_dependency_objects_even_in_dry_run_without_moving_history() {
    pollster::block_on(async {
        for command in [ProjectCommand::Undo, ProjectCommand::Redo] {
            let mut f = Fixture::new().await;
            f.edit(f.owner, Document::owner(f.descriptor, "b")).await;
            if command == ProjectCommand::Redo {
                f.applied(ProjectCommand::Undo).await;
            }
            let blob = f.saved_blob(f.descriptor);
            let original = f
                .session
                .storage()
                .read(&object_path(blob.blob), &OperationContext::default())
                .unwrap();
            let before = f.snapshot();
            f.session
                .storage()
                .write_atomic(
                    &object_path(blob.blob),
                    &vec![b'x'; original.len()],
                    &OperationContext::default(),
                )
                .unwrap();
            for dry_run in [true, false] {
                let mut request = f.request(command.clone());
                request.dry_run = dry_run;
                let result = f.session.execute(&request).await;
                assert!(
                    !matches!(
                        result.status,
                        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
                    ),
                    "{command:?} dry_run={dry_run} accepted corrupt relation input: {result:?}"
                );
                f.unchanged(&before);
            }
            f.session
                .storage()
                .write_atomic(
                    &object_path(blob.blob),
                    &original,
                    &OperationContext::default(),
                )
                .unwrap();
            f.applied(command).await;
            f.read(f.owner).await.unwrap();
        }
    });
}

#[test]
fn prepared_command_rejects_changed_dependency_content_before_publication() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let command = f.edit_command(f.owner, Document::owner(f.descriptor, "b"));
        let request = f.request(command);
        let prepared = f.session.prepare_command(&request).await.unwrap();
        let before = f.snapshot();
        let blob = f.saved_blob(f.descriptor);
        let original = f
            .session
            .storage()
            .read(&object_path(blob.blob), &OperationContext::default())
            .unwrap();
        f.session
            .storage()
            .write_atomic(
                &object_path(blob.blob),
                &vec![b'x'; original.len()],
                &OperationContext::default(),
            )
            .unwrap();
        let result = f.session.apply_prepared(prepared).await;
        assert!(
            !matches!(
                result.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
            ),
            "{result:?}"
        );
        f.unchanged(&before);
        f.session
            .storage()
            .write_atomic(
                &object_path(blob.blob),
                &original,
                &OperationContext::default(),
            )
            .unwrap();
        // Validation failure must not poison a session whose previously saved objects are restored.
        f.edit(f.owner, Document::owner(f.descriptor, "b")).await;
        f.read(f.owner).await.unwrap();
    });
}

#[test]
fn read_only_reopen_and_all_author_read_entries_share_relation_validation() {
    pollster::block_on(async {
        for valid in [false, true] {
            let members = if valid { &["a"][..] } else { &["b"][..] };
            let f = Fixture::seed("a", None, members, None).await.reopen().await;
            assert_eq!(f.session.access_mode(), ProjectAccessMode::ReadOnly);
            let before = f.snapshot();
            let author = f.read(f.owner).await;
            let trusted = f.session.read_domain_document(&f.principal, f.owner).await;
            let query = f
                .session
                .query_domain(&f.principal, &ProjectDomainQuery::new(f.owner))
                .await;
            if valid {
                assert_eq!(
                    Document::decode(&author.unwrap().document.bytes)
                        .unwrap()
                        .reference
                        .unwrap()
                        .member,
                    "a"
                );
                trusted.unwrap();
                query.unwrap();
            } else {
                assert_eq!(
                    author.unwrap_err().code(),
                    ProjectSessionErrorCode::InvalidTarget
                );
                assert_eq!(trusted.unwrap_err().code, ProjectErrorCode::InvalidTarget);
                assert_eq!(query.unwrap_err().code, ProjectErrorCode::InvalidTarget);
            }
            f.unchanged(&before);
            assert!(f.session.state().working_copies.is_empty());
        }
    });
}

#[test]
fn dependency_read_permission_is_required_even_when_the_owner_is_readable() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let before = f.snapshot();
        f.adapter.observed.lock().unwrap().clear();
        let error = f
            .session
            .read_author_document(
                &f.restricted,
                &f.author_request(f.owner),
                &OperationContext::default(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::PermissionDenied);
        assert!(
            f.adapter.observed.lock().unwrap().is_empty(),
            "the adapter must not receive the denied descriptor"
        );
        let command = f.edit_command(f.owner, Document::owner(f.descriptor, "b"));
        let mut request = f.request(command);
        request.principal = f.restricted.clone();
        let error = f
            .session
            .prepare_command(&request)
            .await
            .err()
            .expect("dependency authorization must also protect writes");
        assert_eq!(error.code, ProjectErrorCode::PermissionDenied);
        f.unchanged(&before);
    });
}

#[test]
fn ordinary_import_rejects_an_owner_with_a_missing_member_before_any_publication() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let before = f.snapshot();
        let request = f.request(ProjectCommand::ImportFiles {
            destination: f.root(),
            files: vec![ProjectImportFile {
                name: "invalid-owner.bin".into(),
                bytes: Document::owner(f.descriptor, "missing").bytes(),
            }],
        });
        let result = f.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
        f.unchanged(&before);
        assert!(
            f.session
                .storage()
                .metadata(&path("Content/invalid-owner.bin"))
                .is_err()
        );
    });
}

#[test]
fn external_descriptor_acceptance_cannot_break_an_unchanged_owner() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let external = Document::descriptor(&["b"]).bytes();
        f.session
            .storage()
            .write_atomic(
                &path("Content/descriptor.bin"),
                &external,
                &OperationContext::default(),
            )
            .unwrap();
        let before = f.snapshot();
        let plan = f
            .session
            .prepare_external_changes(f.principal.clone(), &["Content/descriptor.bin".into()])
            .await
            .unwrap();
        let result = f
            .session
            .apply_external_changes(
                plan,
                &BTreeMap::from([(
                    "Content/descriptor.bin".into(),
                    ExternalChangeResolution::AcceptExternal,
                )]),
            )
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
        f.unchanged(&before);
        assert_eq!(
            f.session
                .storage()
                .read(
                    &path("Content/descriptor.bin"),
                    &OperationContext::default()
                )
                .unwrap(),
            external,
            "rejecting acceptance must not overwrite the user's external file"
        );
        assert_eq!(f.saved_document(f.descriptor).members, vec!["a", "b"]);
    });
}

#[test]
fn migration_preparation_validates_the_converted_member_and_preserves_old_images() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let mut legacy = Document::owner(f.descriptor, "a");
        legacy.note = "legacy-member:missing".into();
        f.edit(f.owner, legacy.clone()).await;
        assert_eq!(
            Document::decode(&f.read(f.owner).await.unwrap().document.bytes).unwrap(),
            legacy
        );
        let before = f.snapshot();
        let error = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.owner])
            .await
            .err()
            .expect("converted member must be validated before a migration plan is returned");
        assert_eq!(error.code, ProjectErrorCode::InvalidTarget);
        f.unchanged(&before);
        assert_eq!(f.saved_document(f.owner).schema, 1);
        assert_eq!(
            Document::decode(&f.session.state().working_copies[&f.owner].bytes).unwrap(),
            legacy
        );
    });
}

#[test]
fn migration_apply_rechecks_dependency_content_before_changing_head_or_history() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(f.owner, Document::owner(f.descriptor, "b")).await;
        let before = f.snapshot();
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.owner])
            .await
            .unwrap();
        assert_eq!(
            plan.entries().len(),
            2,
            "saved and dirty author images both migrate"
        );
        f.unchanged(&before);
        let blob = f.saved_blob(f.descriptor);
        let original = f
            .session
            .storage()
            .read(&object_path(blob.blob), &OperationContext::default())
            .unwrap();
        f.session
            .storage()
            .write_atomic(
                &object_path(blob.blob),
                &vec![b'x'; original.len()],
                &OperationContext::default(),
            )
            .unwrap();
        let result = f.session.apply_domain_migration(plan).await;
        assert!(
            !matches!(
                result.status,
                ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
            ),
            "{result:?}"
        );
        f.unchanged(&before);
        assert!(
            f.session
                .storage()
                .metadata(&path(".cell/domain-migrations/active.json"))
                .is_err(),
            "failed pre-publication relation validation must not install a migration intent"
        );
        f.session
            .storage()
            .write_atomic(
                &object_path(blob.blob),
                &original,
                &OperationContext::default(),
            )
            .unwrap();
        f.read(f.owner).await.unwrap();
    });
}

#[test]
fn successful_migration_preserves_saved_and_dirty_relations_after_read_only_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.edit(f.owner, Document::owner(f.descriptor, "b")).await;
        let before = f.snapshot();
        assert!(before.history.can_undo);
        let old_saved = f.session.state().catalog.assets[&f.owner].current_revision;
        let plan = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.owner])
            .await
            .unwrap();
        assert!(
            plan.entries().iter().all(|entry| entry.asset == f.owner
                && entry.from_schema == 1
                && entry.to_schema == 2)
        );
        let checkpoint = plan.checkpoint();
        f.unchanged(&before);
        let result = f.session.apply_domain_migration(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        let intent: serde_json::Value = serde_json::from_slice(
            &f.session
                .storage()
                .read(
                    &path(".cell/domain-migrations/active.json"),
                    &OperationContext::default(),
                )
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            intent["schema"], 2,
            "old recovery must reject an intent with relation guards"
        );
        assert!(
            intent["relation_objects"]
                .as_object()
                .unwrap()
                .contains_key(&f.saved_blob(f.descriptor).blob.to_string())
        );
        assert!(
            f.session
                .state()
                .catalog
                .checkpoints
                .contains_key(&checkpoint)
        );
        assert_ne!(
            f.session.state().catalog.assets[&f.owner].current_revision,
            old_saved
        );
        assert!(
            !f.session.history_state().can_undo,
            "old-format history remains behind the migration barrier"
        );
        assert_eq!(
            f.saved_document(f.descriptor).schema,
            1,
            "migrating the owner does not silently migrate its saved dependency"
        );
        let saved = f.saved_document(f.owner);
        assert_eq!(saved.schema, 2);
        assert_eq!(saved.reference.unwrap().member, "a");
        let draft = f.read(f.owner).await.unwrap().document;
        assert!(draft.dirty);
        assert_eq!(Document::decode(&draft.bytes).unwrap().schema, 2);
        assert_eq!(
            Document::decode(&draft.bytes)
                .unwrap()
                .reference
                .unwrap()
                .member,
            "b"
        );
        let repeated = f
            .session
            .prepare_domain_migration(f.principal.clone(), &[f.owner])
            .await
            .unwrap();
        assert!(repeated.entries().is_empty());
        assert!(!repeated.needs_migration());
        let f = f.reopen().await;
        let reopened = f.snapshot();
        assert_eq!(f.read(f.owner).await.unwrap().document, draft);
        assert_eq!(f.saved_document(f.owner).schema, 2);
        f.unchanged(&reopened);
    });
}
