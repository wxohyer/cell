//! Native Core + legal test-domain regression over actual Fs/CAS.
//! The oracle follows an explicit role graph, not ledger facts/estimated weights.
//! These small exact unions do not prove the full 64MiB admission threshold.
use super::*;
use crate::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_semantics::{
    SemanticActionRequest, SemanticChange, SemanticDiff, SemanticPath, SemanticRef, SemanticValue,
};
use cell_storage::{DesktopFsStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, AssetPath, BlobId};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, path::PathBuf};

const PROFILE: &str = "qa.real-catalog.v1";
const DOMAIN: &str = "qa.catalog_scalar";
const WORKING: &str = "qa.catalog-scalar-working.v1";
const OP: &str = "scalar.set";
const SENTINEL: &str = "catalog-only-owner-must-not-be-traversed";
const MAX: u64 = 4096;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    schema: String,
    version: u32,
    owner: AssetId,
    value: u64,
    sentinel: String,
}
impl Body {
    fn initial(owner: AssetId) -> Self {
        Self {
            schema: DOMAIN.into(),
            version: 1,
            owner,
            value: 0,
            sentinel: SENTINEL.into(),
        }
    }
    fn checked(bytes: &[u8]) -> std::result::Result<Self, ProjectCommandError> {
        if bytes.len() > MAX as usize {
            return Err(bad());
        }
        let value: Self = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if value.schema != DOMAIN
            || value.version != 1
            || value.value > 1000
            || value.sentinel != SENTINEL
        {
            return Err(bad());
        }
        Ok(value)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    schema: String,
    version: u32,
    owner: AssetId,
    before: u64,
    after: u64,
}
fn bad() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::InvalidRequest,
        "strict catalog test-domain identity/value",
    )
}
fn target(owner: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        DOMAIN.parse().unwrap(),
        *owner.as_raw(),
        SemanticPath::new("value").unwrap(),
    )
}
fn diff(owner: AssetId, before: u64, after: u64) -> SemanticDiff {
    SemanticDiff {
        changes: vec![SemanticChange::PropertyChanged {
            target: target(owner),
            property: "scalar.value".parse().unwrap(),
            before: Some(SemanticValue::Integer(before as i64)),
            after: Some(SemanticValue::Integer(after as i64)),
        }],
    }
}
fn delta(
    owner: AssetId,
    value: &serde_json::Value,
) -> std::result::Result<Delta, ProjectCommandError> {
    let d: Delta = serde_json::from_value(value.clone()).map_err(|_| bad())?;
    if d.schema != WORKING
        || d.version != 1
        || d.owner != owner
        || d.before > 1000
        || d.after > 1000
    {
        return Err(bad());
    }
    Ok(d)
}
impl ProjectDomainWorkingState for Body {
    fn schema(&self) -> &str {
        WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if owner != self.owner
            || request.target != target(owner)
            || request.operation.as_str() != OP
            || request.expected_revision != Some(revision)
            || request.dry_run
            || request.arguments.len() != 2
        {
            return Err(bad());
        }
        let scalar = |key: &str| match request
            .arguments
            .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
        {
            Some(SemanticValue::Integer(n)) => u64::try_from(*n)
                .ok()
                .filter(|n| *n <= 1000)
                .ok_or_else(bad),
            _ => Err(bad()),
        };
        if scalar("scalar.before")? != self.value {
            return Err(bad());
        }
        let next = scalar("scalar.after")?;
        let d = Delta {
            schema: WORKING.into(),
            version: 1,
            owner,
            before: self.value,
            after: next,
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(d).unwrap(),
            diff: diff(owner, self.value, next),
            reverse_diff: diff(owner, next, self.value),
        }))
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> std::result::Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let d = delta(self.owner, value)?;
        let (from, to) = if reverse {
            (d.after, d.before)
        } else {
            (d.before, d.after)
        };
        if self.value != from {
            return Err(bad());
        }
        Ok(Arc::new(Self {
            value: to,
            ..self.clone()
        }))
    }
}
struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, owner: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Ok(Body::initial(owner).encode())
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Body::checked(bytes).map(|_| ())
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(body)))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        let prepared = body
            .prepare_action(owner, revision, request)?
            .ok_or_else(bad)?;
        Ok(ProjectDomainApplyResult {
            bytes: body.transition(&prepared.delta, false)?.encode(),
            diff: prepared.diff,
            reverse_diff: prepared.reverse_diff,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: DOMAIN,
            canonical_version: 1,
            working_schema: WORKING,
            delta_version: 1,
            operations: &[OP],
            max_body_bytes: MAX,
            max_delta_bytes: MAX,
            max_paired_diff_bytes: MAX,
        })
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        let b = Body::checked(bytes)?;
        if b.owner != owner {
            return Err(bad());
        }
        Ok(b.encode())
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> std::result::Result<(), ProjectCommandError> {
        if schema != WORKING {
            return Err(bad());
        }
        delta(owner, value)?;
        Ok(())
    }
}
struct Template;
impl ProjectCreationTemplate for Template {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        ["A", "B"]
            .into_iter()
            .map(|n| ProjectTemplateAsset {
                kind: AssetKind::Binary,
                path: AssetPath::new(format!("{n}.bin")).unwrap(),
                display_name: n.into(),
            })
            .collect()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(Adapter)]
    }
    fn create_document(
        &self,
        index: usize,
        owner: AssetId,
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        if index >= 2 {
            return Err(bad());
        }
        Adapter.create_document(owner)
    }
}

// Reads and identity checks are intentionally independent of reference_format's
// codec/ledger fact builders. Only the generic stored-object transport is shared.
struct Oracle<'a> {
    fs: &'a DesktopFsStorage,
    project: db::ProjectId,
    images: BTreeMap<String, ObjectRef>,
    own: BTreeMap<(Role, BlobId), u64>,
    full: BTreeSet<(Role, BlobId)>,
    virtuals: BTreeSet<(AssetId, ImageId)>,
    catalogs: BTreeMap<BlobId, ObjectRef>,
    catalog_modes: BTreeMap<BlobId, (u64, u64)>,
}
impl<'a> Oracle<'a> {
    fn bytes(&self, reference: &ObjectRef) -> Vec<u8> {
        assert_eq!(reference.project, self.project);
        assert_eq!(reference.version, VERSION);
        assert!(reference.length > 0 && reference.length <= reference.role.cap());
        let hex = reference.digest.hex();
        let path = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/objects/{}/{}", &hex[..2], hex),
        )
        .unwrap();
        let stored = self
            .fs
            .read(
                &path,
                &OperationContext::default().with_budget(reference.role.cap() + 4096),
            )
            .unwrap();
        let bytes =
            db::publication_object_codec::decode(stored, reference.digest, reference.role.cap())
                .unwrap();
        assert_eq!(bytes.len() as u64, reference.length);
        assert_eq!(BlobId::for_bytes(&bytes), reference.digest);
        bytes
    }
    fn read<T: DeserializeOwned>(&self, reference: &ObjectRef, role: Role) -> T {
        assert_eq!(reference.role, role);
        let env: Envelope<T> =
            codec::inspect_object(&self.bytes(reference), reference.role).unwrap();
        assert_eq!(env.role, role);
        assert_eq!(env.project, self.project);
        assert_eq!(env.version, VERSION);
        env.payload
    }
    fn index(&self, root: &IndexRoot) -> BTreeMap<String, ObjectRef> {
        let mut pending: Vec<_> = root.tree.iter().cloned().collect();
        let mut result = BTreeMap::new();
        let mut seen = BTreeSet::new();
        while let Some(r) = pending.pop() {
            assert!(seen.insert(r.digest));
            assert!(seen.len() <= 4096);
            match self.read::<IndexNode>(&r, Role::IndexNode) {
                IndexNode::Leaf { entries } => {
                    for (k, v) in entries {
                        assert!(result.insert(k, v).is_none());
                    }
                }
                IndexNode::Branch { left, right, .. } => {
                    pending.push(left);
                    pending.push(right);
                }
            }
        }
        assert_eq!(result.len() as u64, root.count);
        result
    }
    fn shallow(&mut self, reference: &ObjectRef) {
        if reference.role == Role::Catalog {
            self.catalogs.insert(reference.digest, reference.clone());
        }
        if reference.role == Role::RawBody {
            self.bytes(reference);
        } else {
            let _: serde_json::Value = self.read(reference, reference.role);
        }
        let key = (reference.role, reference.digest);
        if let Some(old) = self.own.insert(key, reference.length) {
            assert_eq!(old, reference.length);
        }
    }
    // Classify explicit incoming edges from independently decoded Effect fields.
    // Leaf content has no outgoing edges even when the incoming edge is full.
    fn proof_leaf(&mut self, reference: &ObjectRef) {
        assert_eq!(reference.role, Role::Catalog);
        self.shallow(reference);
        let modes = self.catalog_modes.entry(reference.digest).or_default();
        modes.0 += 1;
    }
    fn witness_catalog(&mut self, reference: &ObjectRef) {
        assert_eq!(reference.role, Role::Catalog);
        self.shallow(reference);
        let modes = self.catalog_modes.entry(reference.digest).or_default();
        modes.1 += 1;
    }
    fn image(&mut self, owner: AssetId, id: ImageId) {
        if !self.virtuals.insert((owner, id)) {
            return;
        }
        let r = self
            .images
            .get(&id.to_string())
            .expect("actual captured image index")
            .clone();
        let image: Image = self.read(&r, Role::Image);
        assert_eq!(image.owner, owner);
        assert_eq!(image.id, id);
        self.shallow(&r);
        match image.representation {
            Representation::Full { body, .. } => self.object(&body),
            Representation::Delta { base, delta, .. } => {
                self.image(owner, base);
                self.object(&delta);
            }
        }
    }
    fn source(&mut self, source: &FrozenResourceSource) {
        self.shallow(&source.source);
        for value in [
            &source.header.catalog,
            &source.header.selected_resource_catalog,
        ] {
            self.witness_catalog(value);
        }
        self.shallow(&source.header.settings);
        for value in [&source.header.archive, &source.header.selected_archive] {
            self.object(value);
        }
        for value in [
            source.header.folders.as_ref(),
            source.header.selected_folders.as_ref(),
            source.header.selected_settings.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            self.shallow(value);
        }
        for member in source
            .author
            .iter()
            .chain(&source.saved)
            .chain(&source.related_images)
        {
            for value in member.path.iter().chain(std::iter::once(&member.value)) {
                self.shallow(value);
            }
        }
    }
    fn object(&mut self, r: &ObjectRef) {
        self.shallow(r);
        if !self.full.insert((r.role, r.digest)) {
            return;
        }
        match r.role {
            Role::HistoryRoot => {
                let h: HistoryRoot = self.read(r, r.role);
                for n in [h.undo, h.redo].into_iter().flatten() {
                    self.object(&n);
                }
            }
            Role::HistoryNode => match self.read::<HistoryNode>(r, r.role) {
                HistoryNode::Leaf { entry } => self.object(&entry),
                HistoryNode::Branch { left, right, .. } => {
                    self.object(&left);
                    self.object(&right);
                }
            },
            Role::HistoryEntry => {
                let e: Entry = self.read(r, r.role);
                match e.origin {
                    Origin::Single { request } => self.object(&request),
                    _ => panic!("fixture must have exact original Single origin"),
                };
                self.object(&e.effect);
            }
            Role::Effect => match self.read::<Effect>(r, r.role) {
                Effect::ResourceTopology {
                    before,
                    after,
                    source,
                    images,
                    source_content,
                    output_content,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    for roots in [before, after] {
                        self.proof_leaf(&roots.catalog);
                        for value in [roots.folders, roots.archive, roots.settings] {
                            self.object(&value);
                        }
                    }
                    self.source(&source);
                    for proof in images {
                        let image: Image = self.read(&proof.reference, Role::Image);
                        assert_eq!(image.owner, proof.owner);
                        assert_eq!(image.id, proof.image);
                        self.object(&proof.reference);
                    }
                    for proof in source_content.into_iter().chain(output_content) {
                        self.object(&proof.content);
                    }
                    self.object(&forward_diff);
                    self.object(&reverse_diff);
                }
                Effect::Folders {
                    before_settings,
                    before_archive,
                    before_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                } => {
                    self.proof_leaf(&before_catalog);
                    self.object(&before_archive);
                    for value in [before_settings, before, after, forward_diff, reverse_diff] {
                        self.shallow(&value);
                    }
                }
                Effect::AssetPaths {
                    before_settings,
                    before_archive,
                    after_folders,
                    before_catalog,
                    after_catalog,
                    before_folders,
                    forward_diff,
                    reverse_diff,
                } => {
                    self.proof_leaf(&before_catalog);
                    self.proof_leaf(&after_catalog);
                    self.object(&before_archive);
                    for value in [
                        before_settings,
                        before_folders,
                        after_folders,
                        forward_diff,
                        reverse_diff,
                    ] {
                        self.shallow(&value);
                    }
                }
                Effect::Settings {
                    before_archive,
                    before_folders,
                    before_catalog,
                    after_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                } => {
                    self.proof_leaf(&before_catalog);
                    self.proof_leaf(&after_catalog);
                    self.object(&before_archive);
                    for r in [before_folders, before, after, forward_diff, reverse_diff] {
                        self.shallow(&r);
                    }
                }
                Effect::Domain {
                    owner,
                    before,
                    after,
                    saved_image_at_creation,
                    source,
                    delta,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    for id in [Some(before), Some(after), saved_image_at_creation]
                        .into_iter()
                        .flatten()
                    {
                        self.image(owner, id);
                    }
                    if let Some(source) = source {
                        self.source(&source);
                    }
                    for r in [delta, forward_diff, reverse_diff] {
                        self.object(&r);
                    }
                }
                Effect::DomainFull {
                    owner,
                    before,
                    after,
                    saved_image_at_creation,
                    source,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    self.source(&source);
                    self.shallow(&source.header.history);
                    let history: HistoryRoot = self.read(&source.header.history, Role::HistoryRoot);
                    self.shallow(&history.publication_context);
                    for image in [Some(before), Some(after), saved_image_at_creation]
                        .into_iter()
                        .flatten()
                    {
                        self.image(owner, image);
                    }
                    for object in [forward_diff, reverse_diff] {
                        self.object(&object);
                    }
                }
                Effect::SavedSelection {
                    owners,
                    witness,
                    settings,
                    folders,
                    resource_catalog,
                    archive,
                    ..
                } => {
                    if let Some(change) = resource_catalog {
                        self.proof_leaf(&change.before);
                        self.proof_leaf(&change.after);
                    }
                    self.witness_catalog(&witness.header.selected_resource_catalog);
                    for value in [&witness.header.archive, &witness.header.selected_archive] {
                        self.object(value);
                    }
                    if let Some(change) = archive {
                        self.object(&change.before);
                        self.object(&change.after);
                    }
                    self.shallow(&witness.header.history);
                    self.shallow(&witness.physical.publication);
                    self.witness_catalog(&witness.physical.catalog);
                    for proof in &witness.body_targets {
                        self.object(&proof.target.reference);
                        self.object(&proof.content.content);
                    }
                    if let Some(change) = folders {
                        self.shallow(&change.before);
                        self.shallow(&change.after);
                    }
                    for value in [&witness.header.folders, &witness.header.selected_folders]
                        .into_iter()
                        .flatten()
                    {
                        self.shallow(value);
                    }
                    if let Some(change) = settings {
                        self.shallow(&change.before);
                        self.shallow(&change.after);
                    }
                    self.shallow(&witness.header.settings);
                    self.shallow(
                        witness
                            .header
                            .selected_settings
                            .as_ref()
                            .unwrap_or(&witness.header.settings),
                    );
                    for change in owners {
                        for saved in change.before.into_iter().chain(change.after) {
                            self.image(change.owner, saved.image);
                        }
                    }
                    self.witness_catalog(&witness.header.catalog);
                    self.catalogs.insert(
                        witness.header.catalog.digest,
                        witness.header.catalog.clone(),
                    );
                    for m in witness
                        .author
                        .into_iter()
                        .chain(witness.saved)
                        .chain(witness.images)
                        .chain(witness.physical.owners)
                    {
                        for path in m.path {
                            self.shallow(&path);
                        }
                        self.shallow(&m.value);
                    }
                }
            },
            Role::ResourceArchive => {
                let archive: ResourceArchive = self.read(r, r.role);
                for entry in archive.entries {
                    for owner in entry.owners {
                        let image: Image = self.read(&owner.image, Role::Image);
                        assert_eq!(image.owner, owner.author.owner);
                        assert_eq!(image.id, owner.author.image);
                        assert_eq!(image.author_revision, owner.author.revision);
                        assert_eq!(image.codec, owner.codec);
                        assert_eq!(self.images[&image.id.to_string()], owner.image);
                        self.image(image.owner, image.id);
                    }
                }
            }
            Role::Image => {
                let image: Image = self.read(r, r.role);
                self.image(image.owner, image.id);
            }
            Role::Catalog
            | Role::Folders
            | Role::Settings
            | Role::RawBody
            | Role::Request
            | Role::Delta
            | Role::Diff => {}
            other => panic!("unexpected strong history role {other:?}"),
        }
    }
}
struct Capture {
    ledger: HistoryLedger,
    catalogs: BTreeMap<BlobId, ObjectRef>,
    history: ObjectRef,
    charged: u128,
    b_raw: ObjectRef,
}
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    fs: DesktopFsStorage,
    provider: ProjectStoreProviderHandle,
    session: ProjectSessionHandle,
    a: AssetId,
    b: AssetId,
    b_original: Vec<u8>,
}
async fn provider(root: &std::path::Path) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(root.join("user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(Adapter)]).unwrap();
    p.register_creation_template(Arc::new(Template)).unwrap();
    p
}
async fn body(session: &ProjectSessionHandle, owner: AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset: owner,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: MAX,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
}
impl Fixture {
    async fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("catalog.cell");
        let provider = provider(temp.path()).await;
        let outcome = ProjectLifecycleCommands::trusted_local(provider.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Real Catalog".into(),
                    locator: Some(ProjectLocator::DesktopPath(root.clone())),
                },
                PROFILE.into(),
            ))
            .await;
        let session = outcome
            .into_session()
            .expect("formal create with actual template");
        let catalog = session.current_catalog().unwrap();
        let find = |path: &str| {
            catalog
                .assets
                .values()
                .find(|a| a.path.as_str() == path)
                .unwrap()
                .id
        };
        let (a, b) = (find("A.bin"), find("B.bin"));
        assert_ne!(a, b);
        let b_original = body(&session, b).await.document.bytes.as_ref().to_vec();
        let fs = DesktopFsStorage::builder()
            .mount(StorageScheme::Project, &root)
            .build()
            .unwrap();
        Self {
            _temp: temp,
            root,
            fs,
            provider,
            session,
            a,
            b,
            b_original,
        }
    }
    async fn edit(&self, value: u64) {
        let before = body(&self.session, self.a).await;
        let old = Body::checked(before.document.bytes.as_ref()).unwrap();
        assert_ne!(old.value, value, "fixture requires a real scalar change");
        let cid = SystemIdGenerator.generate();
        let result = self
            .session
            .accept_session_edit(
                cid,
                ProjectCommand::ApplySemanticAction {
                    asset: self.a,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: target(self.a),
                        operation: OP.parse().unwrap(),
                        arguments: BTreeMap::from([
                            (
                                "scalar.before".parse().unwrap(),
                                SemanticValue::Integer(old.value as i64),
                            ),
                            (
                                "scalar.after".parse().unwrap(),
                                SemanticValue::Integer(value as i64),
                            ),
                        ]),
                        expected_revision: Some(before.document.revision),
                        dry_run: false,
                    },
                },
                "strict scalar edit".into(),
                self.session.current_project_revision().unwrap(),
                self.session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(result.command_id, cid);
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(
            Body::checked(body(&self.session, self.a).await.document.bytes.as_ref())
                .unwrap()
                .value,
            value
        );
        assert_eq!(
            body(&self.session, self.b).await.document.bytes.as_ref(),
            self.b_original.as_slice()
        );
    }
    async fn save(&self) {
        let cid = SystemIdGenerator.generate();
        let plan = self
            .session
            .prepare_session_save_scoped_with_history(
                cid,
                ProjectSessionSaveScope::Document(self.a),
                ProjectSessionSaveHistory::Checkpoint,
                "actual catalog checkpoint".into(),
                self.session.current_project_revision().unwrap(),
                self.session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        let result = self
            .session
            .apply_prepared_session_save(plan)
            .await
            .unwrap();
        assert_eq!(result.command.command_id, cid);
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
    }
    async fn capture(&self) -> Capture {
        self.session.flush_session_recovery().await.unwrap();
        let head = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        let before = self.fs.read(&head, &OperationContext::default()).unwrap();
        let domains: Vec<Arc<dyn ProjectDomainAdapter>> = vec![Arc::new(Adapter)];
        let loaded = crate::reference_format::load(
            &self.fs,
            ProjectAccessMode::ReadOnly,
            &domains,
            db::HistoryLimits::default(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            before,
            self.fs.read(&head, &OperationContext::default()).unwrap(),
            "readonly cold loader cannot publish"
        );
        let runtime = &loaded.runtime;
        let mut oracle = Oracle {
            fs: &self.fs,
            project: self.session.manifest().project_id,
            images: BTreeMap::new(),
            own: BTreeMap::new(),
            full: BTreeSet::new(),
            virtuals: BTreeSet::new(),
            catalogs: BTreeMap::new(),
            catalog_modes: BTreeMap::new(),
        };
        let state: StateRoot = oracle.read(&runtime.state_root, Role::StateRoot);
        oracle.images = oracle.index(&state.images);
        oracle.object(&state.history);
        let published: PublishedCommit = oracle.read(
            &runtime.head.head.root_view.published_commit,
            Role::PublishedCommit,
        );
        let physical_catalog: db::ResourceCatalog = oracle.read(&published.catalog, Role::Catalog);
        let physical = oracle.index(&published.owners);
        assert_eq!(physical.len(), 2);
        let mut baseline = BTreeSet::new();
        let mut b_raw = None;
        for r in physical.values() {
            let saved: SavedOwner = oracle.read(r, Role::SavedOwner);
            assert_eq!(
                physical_catalog.assets[&saved.owner].current_revision,
                Some(saved.revision)
            );
            let ir = oracle.images.get(&saved.image.to_string()).unwrap();
            let image: Image = oracle.read(ir, Role::Image);
            assert_eq!(image.owner, saved.owner);
            assert_eq!(image.id, saved.image);
            assert_eq!(image.author_revision, saved.author_revision);
            let Representation::Full { body, .. } = image.representation else {
                panic!("physical published pin must be full")
            };
            assert_eq!(body.role, Role::RawBody);
            oracle.bytes(&body);
            let pin = &physical_catalog.revisions[&saved.revision];
            assert_eq!(pin.asset_id, saved.owner);
            assert_eq!(pin.blobs.len(), 1);
            assert_eq!(pin.blobs[0].role, "content");
            assert_eq!(pin.blobs[0].blob, body.digest);
            assert_eq!(pin.blobs[0].len, body.length);
            baseline.insert((body.role, body.digest));
            if saved.owner == self.b {
                assert_eq!(oracle.bytes(&body), self.b_original);
                b_raw = Some(body);
            }
        }
        let expected: u128 = oracle
            .own
            .iter()
            .filter(|(key, _)| !baseline.contains(key))
            .map(|(_, n)| *n as u128)
            .sum();
        let b_raw = b_raw.unwrap();
        assert!(
            !oracle.own.contains_key(&(Role::RawBody, b_raw.digest)),
            "catalog-only B body cannot gain a history edge"
        );
        let b_value = runtime
            .history_ledger
            .map
            .get(&Key::Object(Role::RawBody, b_raw.digest))
            .expect("physical baseline B raw must have a ledger fact");
        assert_eq!(b_value.full, 0);
        assert_eq!(b_value.shallow, 0);
        for r in oracle.catalogs.values() {
            assert_eq!(oracle.own[&(Role::Catalog, r.digest)], r.length);
            assert!(!baseline.contains(&(Role::Catalog, r.digest)));
            let v = runtime
                .history_ledger
                .map
                .get(&Key::Object(Role::Catalog, r.digest))
                .unwrap();
            let (expected_full, expected_shallow) = oracle.catalog_modes[&r.digest];
            assert!(expected_full > 0 || expected_shallow > 0);
            assert_eq!(
                v.full, expected_full,
                "independent explicit full Catalog edges for {:?}",
                r.digest
            );
            assert_eq!(
                v.shallow, expected_shallow,
                "independent explicit shallow Catalog edges for {:?}",
                r.digest
            );
            assert_eq!(v.baseline, 0);
            assert_eq!(v.fact.reference.as_ref(), Some(r));
            assert!(
                v.fact.edges.is_empty(),
                "Catalog leaf has no body/owner children"
            );
            if expected_full > 0 {
                assert!(
                    v.fact.complete,
                    "full Catalog edge needs a complete leaf fact"
                );
            }
        }
        assert_eq!(
            runtime.history_ledger.logical_bytes(),
            expected,
            "actual cold ledger vs independent verified CAS union"
        );
        Capture {
            ledger: runtime.history_ledger.clone(),
            catalogs: oracle.catalogs,
            history: state.history,
            charged: expected,
            b_raw,
        }
    }
    async fn finish(self) {
        let last = self.capture().await;
        let catalog = serde_json::to_value(self.session.current_catalog().unwrap()).unwrap();
        let history = self.session.history_state().unwrap();
        let cursor = self.session.edit_cursor().unwrap();
        let revision = self.session.current_project_revision().unwrap();
        let a = body(&self.session, self.a).await;
        let b = body(&self.session, self.b).await;
        let Self {
            _temp,
            root,
            fs: _,
            provider: old_provider,
            session: old_session,
            a: aid,
            b: bid,
            b_original: _,
        } = self;
        drop(old_session);
        drop(old_provider);
        let p = provider(_temp.path()).await;
        let opened = p
            .open_project(
                ProjectLocator::DesktopPath(root.clone()),
                ProjectAccessMode::Writable,
            )
            .await
            .expect("fresh formal provider reopen");
        assert_eq!(
            serde_json::to_value(opened.current_catalog().unwrap()).unwrap(),
            catalog
        );
        assert_eq!(opened.history_state().unwrap(), history);
        assert_eq!(opened.edit_cursor().unwrap(), cursor);
        assert_eq!(opened.current_project_revision().unwrap(), revision);
        assert_eq!(body(&opened, aid).await, a);
        assert_eq!(body(&opened, bid).await, b);
        let reopened = Self {
            fs: DesktopFsStorage::builder()
                .mount(StorageScheme::Project, &root)
                .build()
                .unwrap(),
            _temp,
            root,
            provider: p,
            session: opened,
            a: aid,
            b: bid,
            b_original: b.document.bytes.as_ref().clone(),
        };
        let cold = reopened.capture().await;
        assert_eq!(cold.history, last.history);
        assert_eq!(cold.catalogs, last.catalogs);
        assert_eq!(cold.charged, last.charged);
        assert_eq!(cold.b_raw, last.b_raw);
    }
}
#[test]
fn formal_saved_entries_charge_distinct_actual_catalog_bytes() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        f.edit(1).await;
        f.save().await;
        let h1 = f.capture().await;
        assert_eq!(h1.catalogs.len(), 1);
        f.edit(2).await;
        let h2 = f.capture().await;
        assert_eq!(
            h1.catalogs.keys().collect::<Vec<_>>(),
            h2.catalogs.keys().collect::<Vec<_>>()
        );
        assert_ne!(h1.history, h2.history);
        f.save().await;
        let h3 = f.capture().await;
        assert_eq!(h3.catalogs.len(), 2);
        for key in h1.catalogs.keys() {
            assert!(h3.catalogs.contains_key(key));
        }
        assert_eq!(h1.ledger.logical_bytes(), h1.charged);
        assert_eq!(h2.ledger.logical_bytes(), h2.charged);
        f.finish().await;
    });
}
#[test]
fn shared_actual_history_catalog_is_shallow_and_account_local() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        f.edit(1).await;
        f.save().await;
        let h1 = f.capture().await;
        let retained = h1.ledger.clone();
        assert_eq!(h1.catalogs.len(), 1);
        f.edit(2).await;
        let h2 = f.capture().await;
        assert_eq!(h1.catalogs, h2.catalogs);
        assert_eq!(h1.b_raw, h2.b_raw);
        assert_eq!(retained.logical_bytes(), h1.charged);
        assert_eq!(h1.ledger.logical_bytes(), h1.charged);
        assert_eq!(h2.ledger.logical_bytes(), h2.charged);
        f.save().await;
        let h3 = f.capture().await;
        assert_eq!(h3.catalogs.len(), 2);
        assert_eq!(retained.logical_bytes(), h1.charged);
        f.finish().await;
    });
}

#[test]
fn actual_path_settings_folder_proofs_and_path_selection_have_exact_shallow_union() {
    pollster::block_on(async {
        async fn accept(session: &ProjectSessionHandle, command: ProjectCommand) {
            let result = session
                .accept_session_edit(
                    SystemIdGenerator.generate(),
                    command,
                    "actual path proof edges".into(),
                    session.current_project_revision().unwrap(),
                    session.edit_cursor().unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        }
        let f = Fixture::new().await;
        let original = f.session.current_catalog().unwrap();
        accept(
            &f.session,
            ProjectCommand::CreateFolder {
                parent: ProjectEntryRef::Project {
                    id: original.project_id,
                },
                name: "Destination".into(),
            },
        )
        .await;
        let settings = f
            .session
            .query_project_settings_source(ProjectSettingsSourceQuery {
                project: original.project_id,
                expected_revision: f.session.current_project_revision().unwrap(),
                expected_cursor: f.session.edit_cursor().unwrap(),
                source: ProjectSettingsSource::Author,
            })
            .await
            .unwrap();
        let mut changed = settings.settings;
        changed.description = "actual shallow proof union".into();
        accept(
            &f.session,
            ProjectCommand::UpdateProjectSettings {
                settings: changed,
                expected_manifest: settings.source_token,
            },
        )
        .await;
        accept(
            &f.session,
            ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: f.a },
                name: "Renamed.bin".into(),
            },
        )
        .await;
        accept(
            &f.session,
            ProjectCommand::MoveEntries {
                targets: vec![ProjectEntryRef::Asset { id: f.a }],
                destination: ProjectEntryRef::Folder {
                    path: AssetPath::new("Destination").unwrap(),
                },
            },
        )
        .await;
        let cid = SystemIdGenerator.generate();
        let result = f
            .session
            .save_all_session_edits(
                cid,
                "actual path selection".into(),
                f.session.current_project_revision().unwrap(),
                f.session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(result.command.command_id, cid);
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(
            f.session.current_catalog().unwrap().revisions,
            original.revisions,
            "path/settings-only save cannot create content revisions"
        );
        let captured = f.capture().await;
        assert_eq!(
            captured.catalogs.len(),
            4,
            "original Catalog, Settings candidate and two path candidates; exact shared refs deduplicate"
        );
        assert_eq!(captured.ledger.logical_bytes(), captured.charged);
        f.finish().await;
    });
}
