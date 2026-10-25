//! Generation publication kernel. Callers own the write lease and domain validation.
#[path = "prepared_publication_outcome.rs"]
mod prepared_outcome;
pub(crate) use prepared_outcome::PreparedPublicationOutcome;

use crate::{ProjectCommitError, ProjectCommitId};
use cell_storage::{
    AsyncStorage, OperationContext, StorageError, StorageMutation, StorageScheme, VirtualPath,
};
use db::BlobId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const PROJECT_HEAD_PATH: &str = ".cell/HEAD.json";

/// Human-readable storage bytes, separate from canonical encodings used by identity checks.
pub(crate) fn readable_json_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, ProjectCommitError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(crate) fn head_storage_bytes(head: &ProjectHead) -> Result<Vec<u8>, ProjectCommitError> {
    readable_json_bytes(head)
}
const JOURNAL: &str = ".cell/publication/journal";
const ARCHIVE: &str = ".cell/publication/archive";
const OBJECTS: &str = ".cell/publication/objects";
pub const HEAD_SCHEMA_VERSION: u32 = 1;
const SCHEMA: u32 = 1;
pub(crate) const MAX_IMPORTED_OBJECT_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectHead {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_capabilities: Option<Vec<String>>,
    pub generation: u64,
    pub commit_id: ProjectCommitId,
    pub parent_hash: Option<BlobId>,
    pub catalog_hash: BlobId,
    pub session_hash: BlobId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Prepared,
    Applying,
    Applied,
    Aborted,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Target {
    #[serde(with = "virtual_path_serde")]
    path: VirtualPath,
    before: Option<BlobId>,
    after: Option<BlobId>,
    /// Only canonical, content-addressed resource blocks may bypass the mutable batch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    immutable_bytes: Option<u64>,
    /// Retained blocks are read-only dependencies, never reconstructed from staging CAS.
    #[serde(default, skip_serializing_if = "is_false")]
    existing_only: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    schema_version: u32,
    before: Option<ProjectHead>,
    after: ProjectHead,
    phase: Phase,
    targets: Vec<Target>,
}

/// Prepared handle carries identity only; the durable journal is authoritative.
#[derive(Clone, Copy, Debug)]
pub struct PreparedPublication(pub ProjectCommitId);

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct PublicationCompactionReport {
    pub objects: u64,
    pub rewritten_objects: u64,
    pub before_bytes: u64,
    pub after_bytes: u64,
}

pub struct ProjectPublisher<S> {
    storage: S,
    head_read_admission: Option<crate::ProjectReadAdmissionHandle>,
}
impl<S: AsyncStorage> ProjectPublisher<S> {
    pub fn new(storage: S) -> Self {
        Self {
            storage,
            head_read_admission: None,
        }
    }
    pub(crate) fn with_head_read_admission(
        storage: S,
        admission: Option<crate::ProjectReadAdmissionHandle>,
    ) -> Self {
        Self {
            storage,
            head_read_admission: admission,
        }
    }
    pub fn storage(&self) -> &S {
        &self.storage
    }
    /// Re-encode private publication objects without changing any logical bytes,
    /// IDs, roots or history. The caller must hold the existing writer lease and
    /// provide its health/ownership check; run on a backed-up candidate first.
    /// A failure may leave a mixture of raw and compressed, equally valid objects.
    pub async fn compact_objects(
        &self,
        expected: &ProjectHead,
        mut check_writer: impl FnMut() -> Result<(), ProjectCommitError>,
    ) -> Result<PublicationCompactionReport, ProjectCommitError> {
        check_writer()?;
        self.ensure_settled(None).await?;
        if self.head().await?.as_ref() != Some(expected) {
            return Err(conflict("Head changed before compaction"));
        }
        let entries = self.storage.list_async(&path(OBJECTS)?).await?;
        if entries.len() > 100_000 {
            return Err(conflict("compaction entry budget exceeded"));
        }
        let mut report = PublicationCompactionReport::default();
        for entry in entries {
            check_writer()?;
            if entry.is_directory {
                return Err(conflict("unexpected publication object directory"));
            }
            let name = entry.path.path().rsplit('/').next().unwrap_or("");
            let hash: BlobId = format!("blob:{name}")
                .parse()
                .map_err(|_| conflict("invalid publication object name"))?;
            if entry.len > crate::object_codec::MAX_OBJECT_BYTES {
                return Err(conflict("compaction object budget exceeded"));
            }
            let context =
                OperationContext::default().with_budget(crate::object_codec::MAX_OBJECT_BYTES);
            let original = self.storage.read_async(&entry.path, &context).await?;
            let original_len = original.len();
            let logical =
                crate::object_codec::decode(original, hash, crate::object_codec::MAX_OBJECT_BYTES)?;
            let encoded = crate::object_codec::encode(&logical)?;
            report.objects += 1;
            report.before_bytes += original_len as u64;
            if encoded.len() < original_len {
                check_writer()?;
                if self.head().await?.as_ref() != Some(expected) {
                    return Err(conflict("Head changed during compaction"));
                }
                crate::diagnostics::write_atomic(&self.storage, &entry.path, &encoded, &context)
                    .await?;
                // Verify the installed representation before continuing.
                if self.object(hash).await? != logical {
                    return Err(conflict("compaction readback mismatch"));
                }
                report.rewritten_objects += 1;
                report.after_bytes += encoded.len() as u64;
            } else {
                report.after_bytes += original_len as u64;
            }
        }
        self.storage
            .flush_async(cell_storage::StorageScheme::Project)
            .await?;
        check_writer()?;
        self.ensure_settled(None).await?;
        if self.head().await?.as_ref() != Some(expected) {
            return Err(conflict("Head changed after compaction"));
        }
        Ok(report)
    }

    pub fn into_storage(self) -> S {
        self.storage
    }

    pub async fn head(&self) -> Result<Option<ProjectHead>, ProjectCommitError> {
        Ok(self.head_with_image().await?.map(|(head, _)| head))
    }

    /// Finish an already validated immutable-object metadata read without
    /// reloading its catalog/session. Preserve the journal settlement gate and
    /// compare the actual Head storage image, including valid pretty encoding.
    pub(crate) async fn assert_head_storage_image(
        &self,
        expected: BlobId,
    ) -> Result<(), ProjectCommitError> {
        self.ensure_settled(None).await?;
        let Some((_, bytes)) = self.head_with_image().await? else {
            return Err(conflict("managed Head disappeared during metadata read"));
        };
        if BlobId::for_bytes(&bytes) != expected {
            return Err(conflict("managed Head changed during metadata read"));
        }
        Ok(())
    }

    async fn head_with_image(&self) -> Result<Option<(ProjectHead, Vec<u8>)>, ProjectCommitError> {
        let head_path = path(PROJECT_HEAD_PATH)?;
        let bytes = if let Some(admission) = &self.head_read_admission {
            let metadata = match self.storage.metadata_async(&head_path).await {
                Ok(meta) => meta,
                Err(StorageError::NotFound(_)) => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            if metadata.is_directory || metadata.len > 64 * 1024 {
                return Err(conflict("Head byte budget exceeded"));
            }
            let upper = metadata
                .len
                .checked_add(std::mem::size_of::<Vec<u8>>() as u64)
                .ok_or(crate::ProjectReadAdmissionError::Overflow)?;
            admission.reserve_known_layout(crate::ProjectReadAdmissionPhase::HeadBytes, upper)?;
            // Preserve the original Storage path/symlink/cancellation authority.
            // The fd length can never allocate more than the admitted metadata
            // length; async/backend/JSON heaps remain explicitly outside this.
            self.storage
                .read_async(
                    &head_path,
                    &OperationContext::default().with_budget(metadata.len),
                )
                .await?
        } else {
            let Some(bytes) = self.optional(&head_path).await? else {
                return Ok(None);
            };
            bytes
        };
        if bytes.len() > 64 * 1024 {
            return Err(conflict("Head byte budget exceeded"));
        }
        let head: ProjectHead = serde_json::from_slice(&bytes)?;
        self.validate_head(&head)?;
        Ok(Some((head, bytes)))
    }

    pub async fn load_state(
        &self,
    ) -> Result<Option<(ProjectHead, Vec<u8>, Vec<u8>)>, ProjectCommitError> {
        Ok(self
            .load_state_with_head_image()
            .await?
            .map(|(head, _, catalog, session)| (head, catalog, session)))
    }

    pub(crate) async fn load_state_with_head_image(
        &self,
    ) -> Result<Option<(ProjectHead, Vec<u8>, Vec<u8>, Vec<u8>)>, ProjectCommitError> {
        self.load_state_with_migration_admission(None).await
    }

    pub(crate) async fn load_state_for_migration(
        &self,
        admission: &crate::format_migration::MigrationJournalAdmission,
    ) -> Result<Option<(ProjectHead, Vec<u8>, Vec<u8>, Vec<u8>)>, ProjectCommitError> {
        self.load_state_with_migration_admission(Some(admission))
            .await
    }

    async fn load_state_with_migration_admission(
        &self,
        admission: Option<&crate::format_migration::MigrationJournalAdmission>,
    ) -> Result<Option<(ProjectHead, Vec<u8>, Vec<u8>, Vec<u8>)>, ProjectCommitError> {
        self.ensure_settled_with_migration_admission(None, admission)
            .await?;
        let Some((head, head_bytes)) = self.head_with_image().await? else {
            return Ok(None);
        };
        let catalog = self.object(head.catalog_hash).await?;
        let session = self.object(head.session_hash).await?;
        Ok(Some((head, head_bytes, catalog, session)))
    }

    pub async fn prepare(
        &self,
        id: ProjectCommitId,
        expected: Option<&ProjectHead>,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
    ) -> Result<PreparedPublication, ProjectCommitError> {
        self.prepare_checked(
            id,
            expected,
            generation,
            catalog,
            session,
            mutations,
            &std::collections::BTreeMap::new(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_checked(
        &self,
        id: ProjectCommitId,
        expected: Option<&ProjectHead>,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
        expectations: &std::collections::BTreeMap<VirtualPath, Option<BlobId>>,
    ) -> Result<PreparedPublication, ProjectCommitError> {
        self.prepare_checked_with_objects(
            id,
            expected,
            generation,
            catalog,
            session,
            mutations,
            expectations,
            &BTreeMap::new(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_checked_with_objects(
        &self,
        id: ProjectCommitId,
        expected: Option<&ProjectHead>,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
        expectations: &BTreeMap<VirtualPath, Option<BlobId>>,
        objects: &BTreeMap<BlobId, u64>,
    ) -> Result<PreparedPublication, ProjectCommitError> {
        self.prepare_checked_with_object_dependencies(
            id,
            expected,
            generation,
            catalog,
            session,
            mutations,
            expectations,
            objects,
            &BTreeMap::new(),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_checked_with_object_dependencies(
        &self,
        id: ProjectCommitId,
        expected: Option<&ProjectHead>,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
        expectations: &BTreeMap<VirtualPath, Option<BlobId>>,
        objects: &BTreeMap<BlobId, u64>,
        retained: &BTreeMap<BlobId, u64>,
    ) -> Result<PreparedPublication, ProjectCommitError> {
        self.prepare_checked_current(
            id,
            expected,
            generation,
            catalog,
            session,
            mutations,
            expectations,
            objects,
            retained,
            false,
        )
        .await
    }

    /// Project-owned metadata publication. Generic domain targets remain Content/CAS only.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn prepare_checked_with_project_manifest(
        &self,
        id: ProjectCommitId,
        expected: &ProjectHead,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
        expectations: &BTreeMap<VirtualPath, Option<BlobId>>,
        objects: &BTreeMap<BlobId, u64>,
        retained: &BTreeMap<BlobId, u64>,
        manifest: Option<(Vec<u8>, BlobId)>,
    ) -> Result<PreparedPublication, ProjectCommitError> {
        let mut targets = mutations.to_vec();
        let mut expectations = expectations.clone();
        let has_manifest = manifest.is_some();
        if let Some((bytes, before)) = manifest {
            validate_manifest_image(catalog, session, &bytes, expected)?;
            let target = path("project.json")?;
            expectations.insert(target.clone(), Some(before));
            targets.push(StorageMutation::Write {
                path: target,
                bytes,
            });
        }
        self.prepare_checked_current(
            id,
            Some(expected),
            generation,
            catalog,
            session,
            &targets,
            &expectations,
            objects,
            retained,
            has_manifest,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn prepare_checked_current(
        &self,
        id: ProjectCommitId,
        expected: Option<&ProjectHead>,
        generation: u64,
        catalog: &[u8],
        session: &[u8],
        mutations: &[StorageMutation],
        expectations: &BTreeMap<VirtualPath, Option<BlobId>>,
        objects: &BTreeMap<BlobId, u64>,
        retained: &BTreeMap<BlobId, u64>,
        project_manifest: bool,
    ) -> Result<PreparedPublication, ProjectCommitError> {
        if objects.len() > 4096 || objects.values().any(|len| *len > MAX_IMPORTED_OBJECT_BYTES) {
            return Err(conflict("imported object budget exceeded"));
        }
        if retained.len() > 100_000 {
            return Err(conflict("retained object dependency budget exceeded"));
        }
        self.ensure_settled(None).await?;
        let current = self.head().await?;
        if current.as_ref() != expected {
            return Err(conflict("Head changed before preparation"));
        }
        if expected.is_some_and(|head| head.generation.checked_add(1) != Some(generation)) {
            return Err(conflict("generation must advance exactly once"));
        }
        if self.has_journal(id).await? {
            return Err(conflict("commit ID already exists"));
        }
        let parent_hash = if let Some(head) = expected {
            Some(self.store_object(&serde_json::to_vec(head)?).await?)
        } else {
            None
        };
        let after = ProjectHead {
            schema_version: expected.map_or(HEAD_SCHEMA_VERSION, |head| head.schema_version),
            required_capabilities: expected.and_then(|head| head.required_capabilities.clone()),
            generation,
            commit_id: id,
            parent_hash,
            catalog_hash: self.store_object(catalog).await?,
            session_hash: self.store_object(session).await?,
        };
        let mut targets = Vec::new();
        let mut unique = BTreeSet::new();
        for mutation in mutations {
            let target = mutation.path();
            // Publication metadata can only be written by this kernel. Domain callers publish Content/objects.
            if !(valid_target(target) || (project_manifest && target == &path("project.json")?))
                || !unique.insert(target.clone())
            {
                return Err(conflict("invalid or duplicate publication target"));
            }
            let before = match self.optional(target).await? {
                Some(bytes) => Some(self.store_object(&bytes).await?),
                None => None,
            };
            if expectations
                .get(target)
                .is_some_and(|expected| *expected != before)
            {
                return Err(ProjectCommitError::PreconditionConflict {
                    path: target.to_string(),
                });
            }
            let after = match mutation {
                StorageMutation::Write { bytes, .. } => Some(self.store_object(bytes).await?),
                StorageMutation::Remove { .. } => None,
            };
            targets.push(Target {
                path: target.clone(),
                before,
                after,
                immutable_bytes: None,
                existing_only: false,
            });
        }
        for (&hash, &len) in objects {
            let target_path = resource_object_path(hash)?;
            if !unique.insert(target_path.clone()) {
                return Err(conflict("duplicate imported object target"));
            }
            self.object_bounded(hash, len, &OperationContext::default())
                .await?;
            let mut target = Target {
                path: target_path,
                before: None,
                after: Some(hash),
                immutable_bytes: Some(len),
                existing_only: false,
            };
            target.before = self.target_current(&target).await?;
            if target.before.is_some_and(|before| before != hash) {
                return Err(conflict("existing imported object differs"));
            }
            if expectations
                .get(&target.path)
                .is_some_and(|expected| *expected != target.before)
            {
                return Err(ProjectCommitError::PreconditionConflict {
                    path: target.path.to_string(),
                });
            }
            targets.push(target);
        }
        for (&hash, &len) in retained {
            let target = Target {
                path: resource_object_path(hash)?,
                before: Some(hash),
                after: Some(hash),
                immutable_bytes: Some(len),
                existing_only: true,
            };
            if !unique.insert(target.path.clone()) {
                return Err(conflict("duplicate retained object target"));
            }
            self.verify_target(&target).await?;
            targets.push(target);
        }
        let journal = Journal {
            schema_version: SCHEMA,
            before: current,
            after,
            phase: Phase::Prepared,
            targets,
        };
        self.write_journal(&journal)
            .await
            .map_err(|error| incomplete(id, error))?;
        Ok(PreparedPublication(id))
    }

    pub async fn publish(
        &self,
        prepared: PreparedPublication,
    ) -> Result<ProjectHead, ProjectCommitError> {
        self.ensure_settled(Some(prepared.0)).await?;
        let mut journal = self.journal(prepared.0).await?;
        if journal.phase == Phase::Aborted {
            return Err(conflict("prepared publication was aborted"));
        }
        if self.includes(&journal.after).await? {
            self.verify_state_objects(&journal.after).await?;
            self.verify_installed_objects(&journal).await?;
            if journal.phase != Phase::Applied {
                journal.phase = Phase::Applied;
                self.write_journal(&journal).await?;
            }
            self.archive(&journal).await?;
            return Ok(journal.after);
        }
        if journal.phase == Phase::Applied {
            return Err(conflict("applied journal is absent from Head chain"));
        }
        if self.head().await? != journal.before {
            return Err(conflict("publication forks the current Head"));
        }
        self.verify_targets(&journal).await?;
        // Validate every immutable input before recording the commitment to publish.
        self.object(journal.after.catalog_hash).await?;
        self.object(journal.after.session_hash).await?;
        for target in &journal.targets {
            if target.after.is_some() {
                self.target_after_bytes(target).await?;
            }
        }
        journal.phase = Phase::Applying;
        self.write_journal(&journal)
            .await
            .map_err(|error| incomplete(prepared.0, error))?;
        self.finish(journal)
            .await
            .map_err(|error| incomplete(prepared.0, error))
    }

    /// Read-only gate: callers must recover pending intent while holding a write lease.
    async fn ensure_settled(
        &self,
        except: Option<ProjectCommitId>,
    ) -> Result<(), ProjectCommitError> {
        self.ensure_settled_with_migration_admission(except, None)
            .await
    }

    async fn ensure_settled_with_migration_admission(
        &self,
        except: Option<ProjectCommitId>,
        admission: Option<&crate::format_migration::MigrationJournalAdmission>,
    ) -> Result<(), ProjectCommitError> {
        for journal in self.journals_with_migration_admission(admission).await? {
            if Some(journal.after.commit_id) != except
                && matches!(journal.phase, Phase::Applying | Phase::Applied)
                && !self.includes(&journal.after).await?
            {
                return Err(conflict(
                    "unresolved publication intent requires writer recovery",
                ));
            }
        }
        Ok(())
    }

    async fn journals(&self) -> Result<Vec<Journal>, ProjectCommitError> {
        self.journals_with_migration_admission(None).await
    }
    async fn journals_with_migration_admission(
        &self,
        admission: Option<&crate::format_migration::MigrationJournalAdmission>,
    ) -> Result<Vec<Journal>, ProjectCommitError> {
        let entries = match self.storage.list_async(&path(JOURNAL)?).await {
            Ok(entries) => entries,
            Err(StorageError::NotFound(_)) if admission.is_none() => return Ok(Vec::new()),
            Err(StorageError::NotFound(_)) => {
                return Err(conflict("admitted migration journal disappeared"));
            }
            Err(error) => return Err(error.into()),
        };
        if entries.len() > 100_000 {
            return Err(conflict("publication journal limit exceeded"));
        }
        let mut journals = Vec::new();
        let mut admitted_migration = false;
        for entry in entries {
            if entry.is_directory {
                return Err(conflict("unexpected journal directory"));
            }
            let bytes = self
                .storage
                .read_async(&entry.path, &OperationContext::default())
                .await?;
            if crate::format_migration::is_migration_journal(entry.path.path(), &bytes)? {
                if admission.is_some_and(|admission| admission.allows(entry.path.path(), &bytes)) {
                    admitted_migration = true;
                    continue;
                }
                return Err(conflict(
                    "explicit migration recovery required before publication",
                ));
            }
            let journal: Journal = serde_json::from_slice(&bytes)?;
            if journal_path(journal.after.commit_id)? != entry.path {
                return Err(conflict("journal identity mismatch"));
            }
            self.validate_journal(&journal)?;
            journals.push(journal);
        }
        if admission.is_some() && !admitted_migration {
            return Err(conflict("admitted migration journal disappeared"));
        }
        Ok(journals)
    }

    /// Read-only rejection gate, called before acquiring a write lease and before recovery.
    pub(crate) async fn preflight(&self) -> Result<(), ProjectCommitError> {
        self.preflight_with_migration_admission(None).await
    }
    pub(crate) async fn preflight_for_migration(
        &self,
        admission: &crate::format_migration::MigrationJournalAdmission,
    ) -> Result<(), ProjectCommitError> {
        self.preflight_with_migration_admission(Some(admission))
            .await
    }
    async fn preflight_with_migration_admission(
        &self,
        admission: Option<&crate::format_migration::MigrationJournalAdmission>,
    ) -> Result<(), ProjectCommitError> {
        let head = self
            .head()
            .await?
            .ok_or_else(|| conflict("current project Head missing"))?;
        self.validate_current_state_headers(&head).await?;
        // A current header cannot wrap an old ancestor chain.
        let mut ancestor = head.clone();
        let mut seen = BTreeSet::new();
        while let Some(hash) = ancestor.parent_hash {
            if seen.len() >= 100_000 || !seen.insert(hash) {
                return Err(conflict("Head ancestry budget/cycle"));
            }
            let previous: ProjectHead = serde_json::from_slice(&self.object(hash).await?)?;
            self.validate_head(&previous)?;
            if previous.generation.checked_add(1) != Some(ancestor.generation) {
                return Err(conflict("non-contiguous Head ancestry"));
            }
            ancestor = previous;
        }
        for journal in self.journals_with_migration_admission(admission).await? {
            self.validate_current_state_headers(&journal.after).await?;
            if let Some(before) = journal.before {
                self.validate_current_state_headers(&before).await?;
            }
        }
        Ok(())
    }
    async fn validate_current_state_headers(
        &self,
        head: &ProjectHead,
    ) -> Result<(), ProjectCommitError> {
        let catalog: db::ResourceCatalog =
            serde_json::from_slice(&self.header_object(head.catalog_hash).await?)?;
        db::validate_catalog(&catalog).map_err(|e| conflict(&e.to_string()))?;
        #[derive(Deserialize)]
        struct SessionHeader {
            schema_version: u32,
            revision: u64,
        }
        let session: SessionHeader =
            serde_json::from_slice(&self.header_object(head.session_hash).await?)?;
        if session.schema_version != 1 || session.revision != head.generation {
            return Err(conflict("unsupported Session or generation mismatch"));
        }
        Ok(())
    }
    async fn header_object(&self, hash: BlobId) -> Result<Vec<u8>, ProjectCommitError> {
        let metadata = self.storage.metadata_async(&object_path(hash)?).await?;
        if metadata.is_directory || metadata.len > 64 * 1024 * 1024 {
            return Err(conflict("project metadata byte budget exceeded"));
        }
        self.read_object_with_limit(hash, 64 * 1024 * 1024, &OperationContext::default())
            .await
    }
    pub async fn recover(&self) -> Result<(), ProjectCommitError> {
        if let Some(head) = self.head().await? {
            self.verify_state_objects(&head).await?;
        }
        let mut journals = self.journals().await?;
        // Detect ambiguous intent before applying any target. Prepared alternatives have
        // no durable intent and may be safely abandoned, but two Applying children may not.
        let mut committed_generations = std::collections::BTreeMap::new();
        for journal in &journals {
            if matches!(journal.phase, Phase::Applying | Phase::Applied)
                && committed_generations
                    .insert(journal.after.generation, &journal.after)
                    .is_some()
            {
                return Err(conflict("multiple committed intents for one generation"));
            }
        }
        journals.sort_by_key(|j| j.after.generation);
        for mut journal in journals {
            if journal.phase == Phase::Aborted {
                self.archive(&journal).await?;
                continue;
            }
            if self.includes(&journal.after).await? {
                self.verify_state_objects(&journal.after).await?;
                self.verify_installed_objects(&journal).await?;
                if journal.phase != Phase::Applied {
                    journal.phase = Phase::Applied;
                    self.write_journal(&journal).await?;
                }
                self.archive(&journal).await?;
                continue;
            }
            if journal.phase == Phase::Prepared {
                // Prepared never mutates targets. Abandon even when another commit won.
                journal.phase = Phase::Aborted;
                self.write_journal(&journal).await?;
                self.archive(&journal).await?;
                continue;
            }
            if self.head().await? != journal.before {
                return Err(conflict("journal does not extend the committed chain"));
            }
            match journal.phase {
                Phase::Prepared => {
                    journal.phase = Phase::Aborted;
                    self.write_journal(&journal).await?;
                }
                Phase::Applying => {
                    self.finish(journal).await?;
                }
                Phase::Applied => {
                    return Err(conflict("applied journal is absent from committed chain"));
                }
                Phase::Aborted => {}
            }
        }
        Ok(())
    }

    async fn finish(&self, mut journal: Journal) -> Result<ProjectHead, ProjectCommitError> {
        if self.includes(&journal.after).await? {
            self.verify_state_objects(&journal.after).await?;
            self.verify_installed_objects(&journal).await?;
            journal.phase = Phase::Applied;
            self.write_journal(&journal).await?;
            self.archive(&journal).await?;
            return Ok(journal.after);
        }
        if self.head().await? != journal.before {
            return Err(conflict("Head changed during recovery"));
        }
        self.verify_targets(&journal).await?;
        self.object(journal.after.catalog_hash).await?;
        self.object(journal.after.session_hash).await?;
        // Install immutable blocks one at a time. Only descriptors and mutable Content
        // enter the final atomic batch; a failed install cannot expose a new Head.
        for target in &journal.targets {
            if target.existing_only {
                self.verify_target(target).await?;
                continue;
            }
            if let Some(len) = target.immutable_bytes {
                let bytes = self.target_after_bytes(target).await?;
                self.verify_target(target).await?;
                if self.target_current(target).await? != target.after {
                    crate::diagnostics::write_atomic(
                        &self.storage,
                        &target.path,
                        &bytes,
                        &OperationContext::default().with_budget(len),
                    )
                    .await?;
                }
            }
        }
        if journal
            .targets
            .iter()
            .any(|target| target.immutable_bytes.is_some())
        {
            self.storage.flush_async(StorageScheme::Project).await?;
        }
        let mut mutations = Vec::new();
        for target in journal
            .targets
            .iter()
            .filter(|target| target.immutable_bytes.is_none())
        {
            mutations.push(match target.after {
                Some(hash) => StorageMutation::Write {
                    path: target.path.clone(),
                    bytes: self.object(hash).await?,
                },
                None => StorageMutation::Remove {
                    path: target.path.clone(),
                },
            });
        }
        self.store_object(&serde_json::to_vec(&journal.after)?)
            .await?;
        let head_write = StorageMutation::Write {
            path: path(PROJECT_HEAD_PATH)?,
            bytes: head_storage_bytes(&journal.after)?,
        };
        self.verify_installed_objects(&journal).await?;
        self.verify_targets(&journal).await?;
        if self.head().await? != journal.before {
            return Err(conflict("Head changed while installing immutable objects"));
        }
        if self
            .storage
            .capabilities_async(StorageScheme::Project)
            .await?
            .atomic_batch
        {
            mutations.push(head_write);
            journal.phase = Phase::Applied;
            mutations.push(StorageMutation::Write {
                path: journal_path(journal.after.commit_id)?,
                bytes: serde_json::to_vec(&journal)?,
            });
            self.storage
                .apply_batch_atomic_async(&mutations, &OperationContext::default())
                .await?;
            if crate::diagnostics::project_performance_enabled() {
                let mut work = crate::diagnostics::ProjectPerformanceWork::default();
                for mutation in &mutations {
                    if let StorageMutation::Write { bytes, .. } = mutation {
                        work.items += 1;
                        work.physical_bytes =
                            work.physical_bytes.saturating_add(bytes.len() as u64);
                    }
                }
                crate::diagnostics::ProjectPerformanceSpan::record(
                    crate::diagnostics::ProjectPerformanceStage::PhysicalWrite,
                    None,
                    work,
                );
            }
        } else {
            for (mutation, target) in mutations.iter().zip(
                journal
                    .targets
                    .iter()
                    .filter(|target| target.immutable_bytes.is_none()),
            ) {
                self.verify_target(target).await?;
                self.apply(mutation).await?;
            }
            self.storage.flush_async(StorageScheme::Project).await?;
            // A writer may edit an earlier target while later targets are being installed.
            // Never publish a Head for images already known to disagree with this transaction.
            for target in &journal.targets {
                let current = self.target_current(target).await?;
                if current != target.after {
                    return Err(conflict(&format!(
                        "content changed during publication at {}",
                        target.path
                    )));
                }
            }
            self.apply(&head_write).await?;
            journal.phase = Phase::Applied;
            self.write_journal(&journal).await?;
        }
        self.archive(&journal).await?;
        Ok(journal.after)
    }

    async fn includes(&self, wanted: &ProjectHead) -> Result<bool, ProjectCommitError> {
        let Some(mut current) = self.head().await? else {
            return Ok(false);
        };
        let mut seen = BTreeSet::new();
        for _ in 0..100_000 {
            if current.generation < wanted.generation {
                return Ok(false);
            }
            if current.generation == wanted.generation {
                return Ok(current == *wanted);
            }
            let Some(parent) = current.parent_hash else {
                return Err(conflict("broken Head ancestry"));
            };
            if !seen.insert(parent) {
                return Err(conflict("cyclic Head ancestry"));
            }
            let previous: ProjectHead = serde_json::from_slice(&self.object(parent).await?)?;
            self.validate_head(&previous)?;
            if previous.generation.checked_add(1) != Some(current.generation) {
                return Err(conflict("non-contiguous Head ancestry"));
            }
            current = previous;
        }
        Err(conflict("Head ancestry traversal limit exceeded"))
    }

    fn validate_head(&self, head: &ProjectHead) -> Result<(), ProjectCommitError> {
        db::project_layout::validate_envelope_capabilities(
            head.schema_version,
            head.required_capabilities.as_deref(),
        )
        .map_err(|error| conflict(&error))?;
        Ok(())
    }
    fn validate_journal(&self, journal: &Journal) -> Result<(), ProjectCommitError> {
        if journal.schema_version != SCHEMA {
            return Err(conflict("unsupported publication journal"));
        }
        self.validate_head(&journal.after)?;
        if let Some(before) = &journal.before {
            self.validate_head(before)?;
            if before.schema_version != journal.after.schema_version
                || before.required_capabilities != journal.after.required_capabilities
                || before.generation.checked_add(1) != Some(journal.after.generation)
                || journal.after.parent_hash
                    != Some(BlobId::for_bytes(&serde_json::to_vec(before)?))
            {
                return Err(conflict("journal ancestry mismatch"));
            }
        } else if journal.after.parent_hash.is_some() {
            return Err(conflict("initial Head has a parent"));
        }
        let mut paths = BTreeSet::new();
        for target in &journal.targets {
            if !(valid_target(&target.path)
                || (target.path == path("project.json")?
                    && target.after.is_some()
                    && target.immutable_bytes.is_none()
                    && !target.existing_only))
                || !paths.insert(&target.path)
            {
                return Err(conflict("invalid journal target"));
            }
            if target.existing_only && target.immutable_bytes.is_none() {
                return Err(conflict("retained object lacks its length"));
            }
            if let Some(len) = target.immutable_bytes {
                let Some(hash) = target.after else {
                    return Err(conflict("immutable target cannot remove an object"));
                };
                if (!target.existing_only && len > MAX_IMPORTED_OBJECT_BYTES)
                    || target.path != resource_object_path(hash)?
                    || target.before.is_some_and(|before| before != hash)
                    || (target.existing_only && target.before != Some(hash))
                {
                    return Err(conflict("invalid immutable journal target"));
                }
            }
        }
        if journal
            .targets
            .iter()
            .filter(|target| target.immutable_bytes.is_some() && !target.existing_only)
            .count()
            > 4096
        {
            return Err(conflict("imported object count exceeded"));
        }
        if journal
            .targets
            .iter()
            .filter(|target| target.existing_only)
            .count()
            > 100_000
        {
            return Err(conflict("retained object dependency budget exceeded"));
        }
        Ok(())
    }
    async fn verify_state_objects(&self, head: &ProjectHead) -> Result<(), ProjectCommitError> {
        self.object(head.catalog_hash).await?;
        self.object(head.session_hash).await?;
        Ok(())
    }
    async fn verify_targets(&self, journal: &Journal) -> Result<(), ProjectCommitError> {
        for target in &journal.targets {
            if target.path == path("project.json")? {
                validate_manifest_image(
                    &self.object(journal.after.catalog_hash).await?,
                    &self.object(journal.after.session_hash).await?,
                    &self.target_after_bytes(target).await?,
                    &journal.after,
                )?;
            }
            self.verify_target(target).await?;
        }
        Ok(())
    }
    async fn verify_target(&self, target: &Target) -> Result<(), ProjectCommitError> {
        let current = self.target_current(target).await?;
        if current != target.before && current != target.after {
            return Err(conflict(&format!(
                "external content changed at {}",
                target.path
            )));
        }
        Ok(())
    }
    async fn target_after_bytes(&self, target: &Target) -> Result<Vec<u8>, ProjectCommitError> {
        let hash = target
            .after
            .ok_or_else(|| conflict("target has no after image"))?;
        if target.existing_only {
            let len = target
                .immutable_bytes
                .ok_or_else(|| conflict("retained length missing"))?;
            let bytes = self
                .storage
                .read_async(&target.path, &OperationContext::default().with_budget(len))
                .await?;
            if bytes.len() as u64 != len || BlobId::for_bytes(&bytes) != hash {
                return Err(conflict("retained object changed"));
            }
            return Ok(bytes);
        }
        match target.immutable_bytes {
            Some(len) => {
                self.object_bounded(hash, len, &OperationContext::default())
                    .await
            }
            None => self.object(hash).await,
        }
    }

    async fn target_current(&self, target: &Target) -> Result<Option<BlobId>, ProjectCommitError> {
        let Some(len) = target.immutable_bytes else {
            return Ok(self
                .optional(&target.path)
                .await?
                .map(|bytes| BlobId::for_bytes(&bytes)));
        };
        let metadata = match self.storage.metadata_async(&target.path).await {
            Ok(metadata) => metadata,
            Err(StorageError::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if metadata.is_directory || metadata.len != len {
            return Err(conflict("installed immutable object length mismatch"));
        }
        let bytes = self
            .storage
            .read_async(&target.path, &OperationContext::default().with_budget(len))
            .await?;
        if bytes.len() as u64 != len {
            return Err(conflict("installed immutable object length mismatch"));
        }
        Ok(Some(BlobId::for_bytes(&bytes)))
    }

    async fn verify_installed_objects(&self, journal: &Journal) -> Result<(), ProjectCommitError> {
        for target in journal
            .targets
            .iter()
            .filter(|target| target.immutable_bytes.is_some())
        {
            if self.target_current(target).await? != target.after {
                return Err(conflict("committed immutable object is missing or changed"));
            }
        }
        Ok(())
    }

    async fn journal(&self, id: ProjectCommitId) -> Result<Journal, ProjectCommitError> {
        let bytes = match self.optional(&journal_path(id)?).await? {
            Some(bytes) => bytes,
            None => {
                self.storage
                    .read_async(&archive_path(id)?, &OperationContext::default())
                    .await?
            }
        };
        let journal: Journal = serde_json::from_slice(&bytes)?;
        self.validate_journal(&journal)?;
        if journal.after.commit_id != id {
            return Err(conflict("journal commit ID mismatch"));
        }
        Ok(journal)
    }
    async fn has_journal(&self, id: ProjectCommitId) -> Result<bool, ProjectCommitError> {
        Ok(self.optional(&journal_path(id)?).await?.is_some()
            || self.optional(&archive_path(id)?).await?.is_some())
    }
    // Head/terminal phase must be durable before removing the recovery record. Copy, flush,
    // remove, flush is restartable even on backends without atomic rename/batches.
    async fn archive(&self, journal: &Journal) -> Result<(), ProjectCommitError> {
        if !matches!(journal.phase, Phase::Applied | Phase::Aborted) {
            return Err(conflict("cannot archive pending publication"));
        }
        if self
            .optional(&journal_path(journal.after.commit_id)?)
            .await?
            .is_none()
        {
            return Ok(());
        }
        self.storage.flush_async(StorageScheme::Project).await?;
        let destination = archive_path(journal.after.commit_id)?;
        let bytes = serde_json::to_vec(journal)?;
        match self.optional(&destination).await? {
            Some(existing) if existing != bytes => {
                return Err(conflict("archived journal differs"));
            }
            Some(_) => {}
            None => {
                crate::diagnostics::write_atomic(
                    &self.storage,
                    &destination,
                    &bytes,
                    &OperationContext::default(),
                )
                .await?
            }
        }
        self.storage.flush_async(StorageScheme::Project).await?;
        self.storage
            .remove_async(&journal_path(journal.after.commit_id)?)
            .await?;
        self.storage.flush_async(StorageScheme::Project).await?;
        Ok(())
    }
    async fn write_journal(&self, journal: &Journal) -> Result<(), ProjectCommitError> {
        crate::diagnostics::write_atomic(
            &self.storage,
            &journal_path(journal.after.commit_id)?,
            &serde_json::to_vec(journal)?,
            &OperationContext::default(),
        )
        .await?;
        Ok(())
    }
    async fn optional(&self, path: &VirtualPath) -> Result<Option<Vec<u8>>, ProjectCommitError> {
        match self
            .storage
            .read_async(path, &OperationContext::default())
            .await
        {
            Ok(bytes) => Ok(Some(bytes)),
            Err(StorageError::NotFound(_)) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    pub(crate) async fn store_object(&self, bytes: &[u8]) -> Result<BlobId, ProjectCommitError> {
        self.store_object_bounded(bytes, &OperationContext::default())
            .await
    }

    pub(crate) async fn store_object_bounded(
        &self,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<BlobId, ProjectCommitError> {
        crate::diagnostics::ProjectPerformanceSpan::record(
            crate::diagnostics::ProjectPerformanceStage::ObjectStoreRequest,
            None,
            crate::diagnostics::ProjectPerformanceWork {
                items: 1,
                logical_bytes: bytes.len() as u64,
                physical_bytes: 0,
            },
        );
        context.check(bytes.len() as u64)?;
        let hash = BlobId::for_bytes(bytes);
        let target = object_path(hash)?;
        match self.storage.metadata_async(&target).await {
            Ok(_) => {
                if self
                    .object_bounded(hash, bytes.len() as u64, context)
                    .await?
                    != bytes
                {
                    return Err(conflict("immutable object changed"));
                }
            }
            Err(StorageError::NotFound(_)) => {
                let encoded = crate::object_codec::encode(bytes)?;
                crate::diagnostics::write_atomic(&self.storage, &target, &encoded, context).await?;
            }
            Err(error) => return Err(error.into()),
        }
        Ok(hash)
    }

    /// Same immutable-store contract, in the formal resource CAS namespace.
    pub(crate) async fn store_resource_object_bounded(
        &self,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<BlobId, ProjectCommitError> {
        crate::diagnostics::ProjectPerformanceSpan::record(
            crate::diagnostics::ProjectPerformanceStage::ObjectStoreRequest,
            None,
            crate::diagnostics::ProjectPerformanceWork {
                items: 1,
                logical_bytes: bytes.len() as u64,
                physical_bytes: 0,
            },
        );
        context.check(bytes.len() as u64)?;
        let hash = BlobId::for_bytes(bytes);
        self.store_immutable_at(resource_object_path(hash)?, bytes, context)
            .await?;
        Ok(hash)
    }

    async fn store_immutable_at(
        &self,
        target: VirtualPath,
        bytes: &[u8],
        context: &OperationContext,
    ) -> Result<(), ProjectCommitError> {
        match self.storage.metadata_async(&target).await {
            Ok(metadata) => {
                if metadata.is_directory || metadata.len != bytes.len() as u64 {
                    return Err(conflict("immutable object changed"));
                }
                let bounded = context.clone().with_budget(bytes.len() as u64);
                if self.storage.read_async(&target, &bounded).await? != bytes {
                    return Err(conflict("immutable object changed"));
                }
            }
            Err(StorageError::NotFound(_)) => {
                crate::diagnostics::write_atomic(&self.storage, &target, bytes, context).await?;
            }
            Err(error) => return Err(error.into()),
        }
        context.check(bytes.len() as u64)?;
        Ok(())
    }

    pub(crate) async fn object_bounded(
        &self,
        hash: BlobId,
        len: u64,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ProjectCommitError> {
        context.check(len)?;
        let bytes = self.read_object_with_limit(hash, len, context).await?;
        if bytes.len() as u64 != len {
            return Err(conflict("immutable object length mismatch"));
        }
        Ok(bytes)
    }
    async fn read_object_with_limit(
        &self,
        hash: BlobId,
        limit: u64,
        context: &OperationContext,
    ) -> Result<Vec<u8>, ProjectCommitError> {
        let target = object_path(hash)?;
        let metadata = self.storage.metadata_async(&target).await?;
        if metadata.is_directory || metadata.len > limit.min(crate::object_codec::MAX_OBJECT_BYTES)
        {
            return Err(conflict("publication object byte budget exceeded"));
        }
        let bytes = self
            .storage
            .read_async(&target, &context.clone().with_budget(metadata.len))
            .await?;
        let decoded = crate::object_codec::decode(bytes, hash, limit)?;
        context.check(decoded.len() as u64)?;
        Ok(decoded)
    }
    pub(crate) async fn object(&self, hash: BlobId) -> Result<Vec<u8>, ProjectCommitError> {
        self.read_object_with_limit(
            hash,
            crate::object_codec::MAX_OBJECT_BYTES,
            &OperationContext::default(),
        )
        .await
    }
    async fn apply(&self, mutation: &StorageMutation) -> Result<(), ProjectCommitError> {
        match mutation {
            StorageMutation::Write { path, bytes } => {
                crate::diagnostics::write_atomic(
                    &self.storage,
                    path,
                    bytes,
                    &OperationContext::default(),
                )
                .await?
            }
            StorageMutation::Remove { path } => match self.storage.remove_async(path).await {
                Ok(()) | Err(StorageError::NotFound(_)) => {}
                Err(error) => return Err(error.into()),
            },
        }
        Ok(())
    }
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn path(value: &str) -> Result<VirtualPath, StorageError> {
    VirtualPath::new(StorageScheme::Project, value)
}
pub(crate) fn object_path(hash: BlobId) -> Result<VirtualPath, StorageError> {
    path(&format!("{OBJECTS}/{}", hash.hex()))
}
pub(crate) fn resource_object_path(hash: BlobId) -> Result<VirtualPath, StorageError> {
    let hex = hash.hex();
    path(&format!(".cell/objects/{}/{}", &hex[..2], hex))
}
fn archive_path(id: ProjectCommitId) -> Result<VirtualPath, StorageError> {
    path(&format!("{ARCHIVE}/{}.json", id.as_raw()))
}
fn journal_path(id: ProjectCommitId) -> Result<VirtualPath, StorageError> {
    path(&format!("{JOURNAL}/{}.json", id.as_raw()))
}
fn conflict(message: &str) -> ProjectCommitError {
    ProjectCommitError::RecoveryRequired {
        path: PROJECT_HEAD_PATH.into(),
        message: message.into(),
    }
}
fn incomplete(id: ProjectCommitId, error: ProjectCommitError) -> ProjectCommitError {
    ProjectCommitError::PublishIncomplete {
        id,
        message: error.to_string(),
    }
}

fn valid_target(path: &VirtualPath) -> bool {
    path.scheme() == StorageScheme::Project
        && (path.path().starts_with("Content/") || path.path().starts_with(".cell/objects/"))
}

fn validate_manifest_image(
    catalog: &[u8],
    session: &[u8],
    bytes: &[u8],
    expected_envelope: &ProjectHead,
) -> Result<(), ProjectCommitError> {
    if bytes.len() > 64 * 1024 {
        return Err(conflict("project manifest exceeds budget"));
    }
    let catalog: db::ResourceCatalog = serde_json::from_slice(catalog)?;
    let manifest: db::ProjectManifest = serde_json::from_slice(bytes)?;
    manifest
        .validate()
        .map_err(|error| conflict(&error.to_string()))?;
    let session: serde_json::Value = serde_json::from_slice(session)?;
    let entries: BTreeMap<String, db::AssetId> =
        serde_json::from_value(session["entrypoints"].clone())?;
    if manifest.format_version != expected_envelope.schema_version
        || manifest.required_capabilities != expected_envelope.required_capabilities
        || manifest.project_id != catalog.project_id
        || manifest.name != catalog.project_name
        || manifest.settings().metadata() != catalog.project_metadata.unwrap_or_default()
        || manifest.entrypoints != entries
        || catalog.project_manifest_hash != Some(BlobId::for_bytes(bytes))
    {
        return Err(conflict(
            "project manifest differs from the candidate authority",
        ));
    }
    Ok(())
}
mod virtual_path_serde {
    use super::*;
    pub fn serialize<S: serde::Serializer>(
        path: &VirtualPath,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&path.to_string())
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<VirtualPath, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_storage::{MemoryStorage, Storage};
    use std::sync::atomic::Ordering;

    use crate::test_support::CrashStorage;
    include!("publication_import_tests.rs");
    fn content(bytes: &[u8]) -> Vec<StorageMutation> {
        vec![StorageMutation::Write {
            path: path("Content/test.cellui").unwrap(),
            bytes: bytes.to_vec(),
        }]
    }
    async fn initial<S: AsyncStorage>(
        publisher: &ProjectPublisher<S>,
        ids: &mut SequenceIdGenerator,
    ) -> ProjectHead {
        let prepared = publisher
            .prepare(
                ids.generate(),
                None,
                0,
                b"catalog0",
                b"session0",
                &content(b"zero"),
            )
            .await
            .unwrap();
        publisher.publish(prepared).await.unwrap()
    }

    #[test]
    fn checked_capture_and_post_install_validation_preserve_external_writes() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(crate::test_support::CrashStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let target = path("Content/test.cellui").unwrap();
            let expectations = std::collections::BTreeMap::from([(
                target.clone(),
                Some(BlobId::for_bytes(b"reviewed")),
            )]);
            assert!(
                p.prepare_checked(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"c1",
                    b"s1",
                    &content(b"one"),
                    &expectations
                )
                .await
                .is_err()
            );
            assert_eq!(p.head().await.unwrap(), Some(base.clone()));
            let ready = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"c1",
                    b"s1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            *p.storage().after_write.lock().unwrap() = Some((
                target.clone(),
                target.clone(),
                b"external after target write".to_vec(),
            ));
            assert!(p.publish(ready).await.is_err());
            assert_eq!(p.head().await.unwrap(), Some(base));
            assert_eq!(
                p.optional(&target).await.unwrap().unwrap(),
                b"external after target write"
            );
            assert!(p.recover().await.is_err());
            assert_eq!(
                p.optional(&target).await.unwrap().unwrap(),
                b"external after target write"
            );
        });
    }

    #[test]
    fn abort_prepared_preserves_content_even_after_competing_commit() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let abandoned = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"wrong",
                    b"wrong",
                    &content(b"wrong"),
                )
                .await
                .unwrap();
            let accepted = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            p.publish(accepted).await.unwrap();
            p.recover().await.unwrap();
            assert_eq!(p.journal(abandoned.0).await.unwrap().phase, Phase::Aborted);
            assert_eq!(
                p.optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap(),
                b"one"
            );
        });
    }
    #[test]
    fn every_desktop_persistence_failure_reopens_a_coherent_generation() {
        pollster::block_on(async {
            // Probe actual boundary count instead of an assumed number of writes.
            let mut total = 1;
            let mut fault = 0;
            while fault <= total {
                let p = ProjectPublisher::new(CrashStorage::default());
                let mut ids = SequenceIdGenerator::default();
                let base = initial(&p, &mut ids).await;
                p.storage.writes.store(0, Ordering::SeqCst);
                p.storage.fail_at.store(fault, Ordering::SeqCst);
                let outcome = async {
                    let ready = p
                        .prepare(
                            ids.generate(),
                            Some(&base),
                            1,
                            b"catalog1",
                            b"session1",
                            &content(b"one"),
                        )
                        .await?;
                    p.publish(ready).await
                }
                .await;
                if fault == 0 {
                    total = p.storage.writes.load(Ordering::SeqCst);
                    assert!(total > 5);
                    assert!(outcome.is_ok());
                } else {
                    assert!(outcome.is_err(), "fault {fault}");
                }
                p.storage.fail_at.store(0, Ordering::SeqCst);
                p.recover().await.unwrap();
                let (head, catalog, session) = p.load_state().await.unwrap().unwrap();
                let bytes = p
                    .optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap();
                match head.generation {
                    0 => {
                        assert_eq!(catalog, b"catalog0");
                        assert_eq!(session, b"session0");
                        assert_eq!(bytes, b"zero");
                    }
                    1 => {
                        assert_eq!(catalog, b"catalog1");
                        assert_eq!(session, b"session1");
                        assert_eq!(bytes, b"one");
                    }
                    _ => panic!("unexpected generation"),
                }
                p.recover().await.unwrap();
                assert_eq!(p.head().await.unwrap(), Some(head));
                fault += 1;
            }
        });
    }
    #[test]
    fn stale_applying_journal_does_not_roll_back_a_later_head() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let mut old = p.journal(base.commit_id).await.unwrap();
            let next = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            p.publish(next).await.unwrap();
            old.phase = Phase::Applying;
            p.write_journal(&old).await.unwrap();
            p.recover().await.unwrap();
            assert_eq!(
                p.optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap(),
                b"one"
            );
        });
    }
    #[test]
    fn forks_and_corruption_fail_before_modifying_content() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let a = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            let b = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog2",
                    b"session2",
                    &content(b"two"),
                )
                .await
                .unwrap();
            for ready in [a, b] {
                let mut journal = p.journal(ready.0).await.unwrap();
                journal.phase = Phase::Applying;
                p.write_journal(&journal).await.unwrap();
            }
            assert!(p.recover().await.is_err());
            assert_eq!(p.head().await.unwrap(), Some(base));
            assert_eq!(
                p.optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap(),
                b"zero"
            );
        });
    }
    #[test]
    fn external_edit_and_corrupt_object_are_never_overwritten() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let ready = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            p.storage
                .write_atomic(
                    &path("Content/test.cellui").unwrap(),
                    b"external",
                    &OperationContext::default(),
                )
                .unwrap();
            assert!(p.publish(ready).await.is_err());
            assert_eq!(
                p.optional(&path("Content/test.cellui").unwrap())
                    .await
                    .unwrap()
                    .unwrap(),
                b"external"
            );
            p.storage
                .write_atomic(
                    &object_path(base.catalog_hash).unwrap(),
                    b"tampered",
                    &OperationContext::default(),
                )
                .unwrap();
            assert!(p.load_state().await.is_err());
            assert!(p.recover().await.is_err());
        });
    }
    #[test]
    fn unresolved_intent_blocks_readers_and_competing_writers_without_mutation() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            let base = initial(&p, &mut ids).await;
            let ready = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog1",
                    b"session1",
                    &content(b"one"),
                )
                .await
                .unwrap();
            let competing = p
                .prepare(
                    ids.generate(),
                    Some(&base),
                    1,
                    b"catalog2",
                    b"session2",
                    &content(b"two"),
                )
                .await
                .unwrap();
            let mut pending = p.journal(ready.0).await.unwrap();
            pending.phase = Phase::Applying;
            p.write_journal(&pending).await.unwrap();
            assert!(p.load_state().await.is_err());
            assert!(p.publish(competing).await.is_err());
            assert!(
                p.prepare(ids.generate(), Some(&base), 1, b"c", b"s", &[])
                    .await
                    .is_err()
            );
            assert_eq!(p.journal(ready.0).await.unwrap(), pending);
            p.recover().await.unwrap();
            assert_eq!(p.load_state().await.unwrap().unwrap().0.generation, 1);
        });
    }
    #[test]
    fn publication_metadata_and_ancestors_are_not_domain_targets() {
        pollster::block_on(async {
            let p = ProjectPublisher::new(MemoryStorage::default());
            let mut ids = SequenceIdGenerator::default();
            for value in [
                "",
                ".cell",
                ".cell/publication",
                ".cell/publication/objects/x",
                ".cell/HEAD.json",
                "Content",
                "project.json",
            ] {
                let mutation = StorageMutation::Remove {
                    path: path(value).unwrap(),
                };
                assert!(
                    p.prepare(ids.generate(), None, 0, b"c", b"s", &[mutation])
                        .await
                        .is_err(),
                    "{value}"
                );
            }
            let invalid = r#"{"path":"project://Content/../HEAD.json","before":null,"after":null}"#;
            assert!(serde_json::from_str::<Target>(invalid).is_err());
        });
    }
}
