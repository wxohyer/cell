//! Cold, bounded closure validation. Disk ImageIds are lookup keys, never proof
//! of semantic equality. Real registered domain reducers rebuild the endpoints.
use super::closure::{RequiredCollector, VerifiedCoverage, VerifiedRequired};
use super::*;
#[cfg(test)]
#[path = "load_future_budget_tests.rs"]
mod future_budget_tests;
mod results_delta;
#[path = "load_save.rs"]
mod save;
use crate::{ProjectDocumentBytes, ProjectDomainAdapter, ProjectResourceState};
use cell_storage::AsyncStorage;
use db::{AssetId, BlobId};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone)]
struct ResolvedImage {
    record: Image,
    body: ProjectDocumentBytes,
}
#[derive(Clone)]
struct ResolvedSaved {
    selection: SavedOwner,
    reference: ObjectRef,
    body: ProjectDocumentBytes,
}
struct Images<'a, S> {
    storage: &'a S,
    project: db::ProjectId,
    state: &'a ProjectResourceState,
    domains: &'a [Arc<dyn ProjectDomainAdapter>],
    index: &'a Index,
    resolved: BTreeMap<ImageId, ResolvedImage>,
    saved: BTreeMap<(AssetId, db::AssetRevisionId), ResolvedSaved>,
    ledger: ObjectBatch,
}
impl<S: AsyncStorage> Images<'_, S> {
    async fn saved_content(
        &mut self,
        selection: &SavedOwner,
        b: &mut Budget,
    ) -> Result<ResolvedSaved> {
        let record = self
            .state
            .catalog
            .revisions
            .get(&selection.revision)
            .ok_or_else(|| invalid("Saved exact revision missing"))?;
        let reference = saved_content_reference(self.project, selection, record, b)?;
        if let Some(found) = self.saved.get(&(selection.owner, selection.revision)) {
            require(
                same_saved(&found.selection, selection) && found.reference == reference,
                "Saved anchor cache exact identity",
            )?;
            return Ok(found.clone());
        }
        // Image完整领域语义继续由原resolver验证；它不提供Saved字节地址。
        let image = self.get(selection.image, selection.owner, b).await?;
        let domain = runtime::adapter(self.state, selection.owner, self.domains)?;
        verify_saved_image(
            self.project,
            selection,
            &reference,
            &image.record,
            domain.as_ref(),
            b,
        )?;
        let metadata = (12 * std::mem::size_of::<((AssetId, db::AssetRevisionId), ResolvedSaved)>()
            + 128) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(
            reference
                .length
                .checked_add(metadata)
                .ok_or_else(|| budget("Saved anchor retained overflow"))?,
        )?;
        let bytes =
            codec::read_raw(self.storage, &reference, self.project, Role::RawBody, b).await?;
        // 完整RawBody哈希与已验证canonical语义digest相同，复用同一typed语义root；
        // baseline确切采用此revision的实际content，不重编码或借当前表示取地址。
        let body = image
            .body
            .working_state()
            .ok_or_else(|| invalid("Saved typed semantic root absent"))?
            .clone();
        let resolved = ResolvedSaved {
            selection: selection.clone(),
            reference: reference.clone(),
            body: ProjectDocumentBytes::with_baseline(body, bytes),
        };
        self.ledger.ledger_leaf(&reference);
        self.saved
            .insert((selection.owner, selection.revision), resolved.clone());
        Ok(resolved)
    }
    async fn get(&mut self, id: ImageId, owner: AssetId, b: &mut Budget) -> Result<ResolvedImage> {
        if let Some(found) = self.resolved.get(&id) {
            require(found.record.owner == owner, "image cache owner")?;
            return Ok(found.clone());
        }
        let mut at = id;
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        loop {
            require(
                seen.insert(at) && chain.len() < 4096,
                "image cycle/lineage budget",
            )?;
            if self.resolved.contains_key(&at) {
                break;
            }
            let reference = self
                .index
                .get(&at.to_string(), b)?
                .ok_or_else(|| invalid("missing image index entry"))?
                .clone();
            let image: Image =
                codec::read(self.storage, &reference, self.project, Role::Image, b).await?;
            self.ledger.ledger_image(&reference, &image);
            require(
                image.id == at && image.owner == owner,
                "image exact owner/key",
            )?;
            let adapter = runtime::adapter(self.state, owner, self.domains)?;
            descriptor_matches(&runtime::descriptor(adapter.as_ref())?, &image.codec)?;
            match &image.representation {
                Representation::Full {
                    body,
                    semantic_digest,
                } => {
                    let limits = adapter
                        .persistence_descriptor()
                        .ok_or_else(|| invalid("domain descriptor"))?;
                    require(
                        body.length <= limits.max_body_bytes,
                        "domain full body budget",
                    )?;
                    let bytes =
                        codec::read_raw(self.storage, body, self.project, Role::RawBody, b).await?;
                    adapter.validate_document(&bytes)?;
                    b.work(bytes.len() as u64)?;
                    let canonical = adapter.canonical_image_bytes(owner, &bytes)?;
                    require(
                        canonical.len() as u64 <= limits.max_body_bytes,
                        "canonical body budget",
                    )?;
                    b.work(canonical.len() as u64)?;
                    require(
                        BlobId::for_bytes(&canonical) == *semantic_digest,
                        "full semantic image digest",
                    )?;
                    let reducer = adapter
                        .open_working_state(owner, &bytes)?
                        .ok_or_else(|| invalid("persistent domain reducer missing"))?;
                    require(
                        reducer.schema() == image.codec.working_schema
                            && reducer.referenced_assets().is_empty(),
                        "unsupported typed source topology",
                    )?;
                    let found = ResolvedImage {
                        record: image,
                        body: ProjectDocumentBytes::with_baseline(reducer, bytes),
                    };
                    self.resolved.insert(at, found);
                    break;
                }
                Representation::Delta { base, .. } => {
                    let next = *base;
                    chain.push((at, image));
                    at = next;
                }
            }
        }
        while let Some((id, image)) = chain.pop() {
            let Representation::Delta {
                base,
                delta,
                reverse,
            } = &image.representation
            else {
                return Err(invalid("image chain tag"));
            };
            let base = self
                .resolved
                .get(base)
                .ok_or_else(|| invalid("image base unresolved"))?;
            require(base.record.owner == owner, "delta base owner")?;
            descriptor_matches(&base.record.codec, &image.codec)?;
            let adapter = runtime::adapter(self.state, owner, self.domains)?;
            let limits = adapter
                .persistence_descriptor()
                .ok_or_else(|| invalid("domain descriptor"))?;
            require(
                delta.length <= limits.max_delta_bytes + 1024,
                "delta envelope bound",
            )?;
            let value: serde_json::Value =
                codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
            adapter.validate_persisted_delta(owner, &image.codec.working_schema, &value)?;
            let reducer = base
                .body
                .working_state()
                .ok_or_else(|| invalid("image base reducer"))?;
            let next = reducer.transition(&value, *reverse)?;
            require(
                next.schema() == image.codec.working_schema
                    && next.referenced_assets() == reducer.referenced_assets(),
                "delta result codec/topology",
            )?;
            // No full-byte encoding for each delta. The actual deterministic
            // reducer's exact-old-value checks derive this endpoint from its
            // verified base; entry validation below independently re-prepares
            // the original action and checks its entire paired semantic Diff.
            self.resolved.insert(
                id,
                ResolvedImage {
                    record: image,
                    body: ProjectDocumentBytes::from_working_state(next),
                },
            );
        }
        let result = self
            .resolved
            .get(&id)
            .ok_or_else(|| invalid("image resolution incomplete"))?;
        require(result.record.owner == owner, "resolved image owner")?;
        Ok(result.clone())
    }
}

pub(crate) struct Loaded {
    pub state: ProjectResourceState,
    pub published: ProjectResourceState,
    pub revision: crate::ProjectRevision,
    pub settings: db::ProjectSettings,
    pub cursor: crate::ProjectEditCursor,
    pub saved_through: crate::ProjectEditCursor,
    pub history: db::OperationHistory<crate::ProjectChangeSet>,
    pub runtime: Runtime,
    pub receipts: Vec<(
        crate::ProjectSessionEditRequest,
        crate::ProjectSessionEditResult,
    )>,
}

impl<S: AsyncStorage> Images<'_, S> {
    async fn entry(
        &mut self,
        reference: &ObjectRef,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let entry: Entry =
            codec::read(self.storage, reference, self.project, Role::HistoryEntry, b).await?;
        require(
            entry.label.len() <= 4096 && entry.charge > 0 && entry.charge <= HISTORY_BYTES,
            "history entry bounds",
        )?;
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid(
                "unproven composite origin is outside scalar profile",
            ));
        };
        let request_data: RequestData =
            codec::read(self.storage, request, self.project, Role::Request, b).await?;
        let effect: Effect =
            codec::read(self.storage, &entry.effect, self.project, Role::Effect, b).await?;
        self.ledger.ledger_entry(reference, &entry, &effect);
        if matches!(effect, Effect::SavedSelection { .. }) {
            return self
                .saved_entry(reference, entry, effect, request_data, b)
                .await;
        }
        let RequestData::Author { value: original } = request_data else {
            return Err(invalid("expected original author request"));
        };
        require(
            !original.command.dry_run && original.command.merge_key.is_none(),
            "entry original command flags",
        )?;
        let mut path_catalogs = None;
        let mut change = match &effect {
            Effect::Domain {
                owner,
                before,
                after,
                before_revision,
                after_revision,
                saved_image_at_creation,
                codec,
                delta,
                forward_diff,
                reverse_diff,
            } => {
                let crate::ProjectCommand::ApplySemanticAction {
                    asset,
                    request: action,
                } = &original.command.command
                else {
                    return Err(invalid("effect original command kind"));
                };
                require(
                    asset == owner
                        && before != after
                        && after_revision.checked_sub(1) == Some(*before_revision),
                    "entry endpoints/revision/owner",
                )?;
                let adapter = runtime::adapter(self.state, *owner, self.domains)?.clone();
                let limits = adapter
                    .persistence_descriptor()
                    .ok_or_else(|| invalid("domain descriptor"))?;
                require(
                    limits.operations.contains(&action.operation.as_str())
                        && action.expected_revision == Some(*before_revision)
                        && !action.dry_run,
                    "entry action profile/source revision",
                )?;
                descriptor_matches(&runtime::descriptor(adapter.as_ref())?, codec)?;
                crate::external_plan::authorize(
                    self.state,
                    &original.command.principal,
                    "project.domain.edit",
                    Some(*owner),
                )?;
                let binding = author_binding(&original, b)?;
                require(
                    *after
                        == derive_image(self.project, &original.command, binding, *owner, *before)
                        && entry.logical_id
                            == derive_change(
                                self.project,
                                &original.command,
                                binding,
                                *owner,
                                *before,
                            ),
                    "entry deterministic original binding/image identity",
                )?;
                let old = self.get(*before, *owner, b).await?;
                let new = self.get(*after, *owner, b).await?;
                self.get(*saved_image_at_creation, *owner, b).await?;
                let value: serde_json::Value =
                    codec::read(self.storage, delta, self.project, Role::Delta, b).await?;
                adapter.validate_persisted_delta(*owner, &codec.working_schema, &value)?;
                let body = old
                    .body
                    .working_state()
                    .ok_or_else(|| invalid("entry before reducer"))?;
                let prepared = body
                    .prepare_action(*owner, *before_revision, action)?
                    .ok_or_else(|| invalid("entry original action unsupported"))?;
                codec::expected_reference(self.project, Role::Delta, &prepared.delta, delta, b)?;
                require(
                    !crate::domain::verified_noop_action(
                        body.as_ref(),
                        *owner,
                        *before_revision,
                        action,
                        &prepared,
                    )?,
                    "no-op cannot mint history entry",
                )?;
                let next = body.transition(&value, false)?;
                match &new.record.representation {
                    Representation::Delta {
                        base,
                        delta: actual,
                        reverse,
                    } => require(
                        *base == *before && actual == delta && !*reverse,
                        "entry derived endpoint representation",
                    )?,
                    Representation::Full {
                        semantic_digest, ..
                    } => {
                        let encoded = next.encode();
                        b.work(encoded.len() as u64)?;
                        require(
                            encoded.len() as u64 <= limits.max_body_bytes,
                            "reanchored endpoint body budget",
                        )?;
                        let canonical = adapter.canonical_image_bytes(*owner, &encoded)?;
                        b.work(canonical.len() as u64)?;
                        require(
                            BlobId::for_bytes(&canonical) == *semantic_digest,
                            "verified reanchored semantic endpoint",
                        )?;
                    }
                }
                let old_meta = crate::session_recovery::RecoveryCopyMeta {
                    domain: codec.domain.clone(),
                    revision: *before_revision,
                    dirty: before != saved_image_at_creation,
                };
                let new_meta = crate::session_recovery::RecoveryCopyMeta {
                    domain: codec.domain.clone(),
                    revision: *after_revision,
                    dirty: after != saved_image_at_creation,
                };
                let change = crate::ProjectChangeSet::from_domain_delta(
                    entry.logical_id,
                    &entry.label,
                    &self.state.catalog,
                    crate::ProjectResourceOperation::ApplyDomainDelta {
                        asset: *owner,
                        schema: codec.working_schema.clone(),
                        before: old_meta,
                        after: new_meta,
                        delta: value,
                        reversed: false,
                    },
                    *owner,
                    prepared,
                );
                // Original bytes are authenticated before expected re-encoding.
                // PartialEq on Value/f64 would incorrectly equate +0 and -0.
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )?;
                change
            }
            Effect::Folders {
                before_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                require(
                    crate::history::reference_folders::capability(&original.command.command)
                        .is_some()
                        && before != after
                        && entry.label == original.command.label,
                    "Folders effect original command/endpoints/label",
                )?;
                let original_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&original_catalog).map_err(io)?;
                verify_settings_catalog_source(&original_catalog, &self.state.catalog)?;
                let (old, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before),
                    &original_catalog,
                    b,
                )
                .await?;
                let (new, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(after),
                    &original_catalog,
                    b,
                )
                .await?;
                crate::history::reference_settings::reserve_catalog_copy(&original_catalog, 1, b)?;
                let source = ProjectResourceState {
                    catalog: original_catalog,
                    folders: old.folders,
                    tombstones: old.tombstones,
                    entrypoints: self.state.entrypoints.clone(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                let id = crate::history::reference_folders::logical_id(
                    self.project,
                    &original,
                    before,
                    b,
                )?;
                require(entry.logical_id == id, "Folders original identity")?;
                let mut change = crate::history::reference_folders::change(
                    &source,
                    &original.command.command,
                    id,
                    &entry.label,
                    b,
                )?;
                // 原 reducer 必须解释完整目标集合；单个 leaf Diff 正确不能授权隐藏目录变更。
                let mut candidate = source;
                change.apply(&mut candidate).map_err(io)?;
                require(
                    candidate.folders == new.folders && candidate.tombstones == new.tombstones,
                    "Folders exact original active/trash candidate",
                )?;
                authorize_entry(&candidate, &original.command.principal, &change, false)?;
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )?;
                change
            }
            Effect::AssetPaths {
                before_catalog,
                after_catalog,
                before_folders,
                forward_diff,
                reverse_diff,
            } => {
                require(
                    crate::history::reference_asset_paths::is_asset_path_command(
                        &original.command.command,
                    ),
                    "AssetPaths original command kind",
                )?;
                let old_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                let new_catalog: db::ResourceCatalog =
                    codec::read(self.storage, after_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&old_catalog).map_err(io)?;
                db::validate_catalog(&new_catalog).map_err(io)?;
                verify_settings_catalog_source(&old_catalog, &self.state.catalog)?;
                require(
                    !crate::history::reference_asset_paths::same_paths(&old_catalog, &new_catalog),
                    "AssetPaths nonempty semantic candidate",
                )?;
                let (directories, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before_folders),
                    &old_catalog,
                    b,
                )
                .await?;
                crate::history::reference_settings::reserve_catalog_copy(&old_catalog, 1, b)?;
                let old_value = Arc::new(old_catalog.clone());
                let source = ProjectResourceState {
                    catalog: old_catalog,
                    folders: directories.folders,
                    tombstones: directories.tombstones,
                    entrypoints: self.state.entrypoints.clone(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                let id = crate::history::reference_asset_paths::logical_id(
                    self.project,
                    &original,
                    before_catalog,
                    b,
                )?;
                require(
                    entry.logical_id == id && entry.label == original.command.label,
                    "AssetPaths original identity/label",
                )?;
                let mut change = crate::history::reference_asset_paths::change(
                    &source,
                    &original.command.command,
                    id,
                    &entry.label,
                    b,
                )?;
                let mut candidate = source;
                change.apply(&mut candidate).map_err(io)?;
                require(
                    candidate.catalog == new_catalog,
                    "AssetPaths exact original full candidate",
                )?;
                path_catalogs = Some((
                    (before_catalog.clone(), old_value),
                    (after_catalog.clone(), Arc::new(new_catalog)),
                ));
                authorize_entry(&candidate, &original.command.principal, &change, false)?;
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )?;
                change
            }
            Effect::Settings {
                before_catalog,
                before_folders,
                after_catalog,
                before,
                after,
                forward_diff,
                reverse_diff,
            } => {
                let crate::ProjectCommand::UpdateProjectSettings {
                    settings,
                    expected_manifest,
                } = &original.command.command
                else {
                    return Err(invalid("Settings effect original command kind"));
                };
                let old_catalog: db::ResourceCatalog =
                    codec::read(self.storage, before_catalog, self.project, Role::Catalog, b)
                        .await?;
                db::validate_catalog(&old_catalog).map_err(io)?;
                let old: db::ProjectSettings =
                    codec::read(self.storage, before, self.project, Role::Settings, b).await?;
                old.validate().map_err(io)?;
                let new: db::ProjectSettings =
                    codec::read(self.storage, after, self.project, Role::Settings, b).await?;
                new.validate().map_err(io)?;
                let actual_catalog: db::ResourceCatalog =
                    codec::read(self.storage, after_catalog, self.project, Role::Catalog, b)
                        .await?;
                require(
                    old_catalog.project_id == self.project
                        && old_catalog.assets.len() <= 2
                        && old_catalog.retired_assets.is_empty()
                        && old_catalog.dependencies.is_empty()
                        && old.name == old_catalog.project_name
                        && old_catalog.project_metadata.as_ref() == Some(&old.metadata())
                        && *expected_manifest == before.digest
                        && settings == &new
                        && old != new,
                    "Settings exact original source/candidate",
                )?;
                charge_settings_candidate(before_catalog, b)?;
                verify_settings_catalog_source(&old_catalog, &self.state.catalog)?;
                crate::history::reference_settings::require_fields(&old, &new)?;
                // 历史source目录由原effect证明，不能使用后来的当前目录猜测。
                let (original_directories, _) = read_folders(
                    self.storage,
                    self.project,
                    Some(before_folders),
                    &old_catalog,
                    b,
                )
                .await?;
                let source = ProjectResourceState {
                    catalog: old_catalog,
                    folders: original_directories.folders,
                    tombstones: original_directories.tombstones,
                    entrypoints: old.main.map(|id| ("main".into(), id)).into_iter().collect(),
                    working_copies: BTreeMap::new(),
                };
                source.validate().map_err(io)?;
                // 两次完整候选分别复制目录与墓碑；读取费用不能抵扣后续clone。
                crate::history::reference_folders::reserve_state(&source, 2, b)?;
                let candidate = crate::settings::settings_candidate(&source, &new)?;
                require(
                    candidate.catalog == actual_catalog
                        && candidate.folders == source.folders
                        && candidate.tombstones == source.tombstones,
                    "Settings effect changes only project metadata",
                )?;
                let id = crate::history::reference_settings::logical_id(
                    self.project,
                    &original,
                    before,
                    b,
                )?;
                require(
                    entry.logical_id == id && entry.label == original.command.label,
                    "Settings original identity/label",
                )?;
                let change = crate::settings::settings_change(&source, &new, id, &entry.label)?;
                authorize_entry(&source, &original.command.principal, &change, false)?;
                // 正反Diff必须真实存在且通过原CAS读取校验；期望重编码不提供存储字节证明。
                codec::read_raw(self.storage, forward_diff, self.project, Role::Diff, b).await?;
                codec::read_raw(self.storage, reverse_diff, self.project, Role::Diff, b).await?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.forward_changes(),
                    forward_diff,
                    b,
                )?;
                codec::expected_reference(
                    self.project,
                    Role::Diff,
                    &change.reverse_changes(),
                    reverse_diff,
                    b,
                )?;
                // Actual reads above prove every endpoint; ledger supplies closure edges, never byte proof.
                change
            }
            Effect::SavedSelection { .. } => {
                return Err(invalid("saved selection effect decoder not installed"));
            }
        };
        require(
            change.authorization_requirements(false) == entry.forward_requirements
                && change.authorization_requirements(true) == entry.reverse_requirements,
            "entry exact typed authorization requirements",
        )?;
        require(
            change.estimated_bytes() as u64 == entry.charge,
            "entry verified charge",
        )?;
        let producer = crate::entry_origin::EntryProducer::from_validated_request(
            self.project,
            &original.command,
            crate::entry_origin::ProducerKind::SessionCommand,
            Some(original.expected.into()),
        );
        change = change.with_fresh_entry_producer(producer)?;
        let change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        if let Some((before, after)) = path_catalogs {
            change.with_asset_path_catalogs(before, after, b)
        } else {
            Ok(change)
        }
    }
}

async fn load_history<S: AsyncStorage>(
    images: &mut Images<'_, S>,
    reference: &ObjectRef,
    publication: &ObjectRef,
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<db::OperationHistory<crate::ProjectChangeSet>> {
    use std::{future::Future, pin::Pin};
    let root: HistoryRoot = codec::read(
        images.storage,
        reference,
        images.project,
        Role::HistoryRoot,
        b,
    )
    .await?;
    require(
        root.publication_context == *publication,
        "history current physical publication context",
    )?;
    images.ledger.ledger_history_root(reference, &root);
    let count = root
        .undo_count
        .checked_add(root.redo_count)
        .ok_or_else(|| budget("history count overflow"))?;
    require(
        count <= HISTORY_COUNT && root.charged_bytes <= HISTORY_BYTES,
        "history combined budget",
    )?;
    require(
        root.undo.is_some() == (root.undo_count > 0)
            && root.redo.is_some() == (root.redo_count > 0),
        "history exact empty heads",
    )?;
    let mut seen_nodes = BTreeSet::new();
    let mut seen_entries = BTreeSet::new();
    fn walk<'a, 's, S: AsyncStorage + 'a>(
        images: &'a mut Images<'s, S>,
        r: ObjectRef,
        depth: u32,
        b: &'a mut Budget,
        nodes: &'a mut BTreeSet<BlobId>,
        entries: &'a mut BTreeSet<BlobId>,
        out: &'a mut Vec<crate::ProjectChangeSet>,
    ) -> Pin<
        Box<
            dyn Future<
                    Output = Result<(
                        u64,
                        u64,
                        u32,
                        Option<db::operation_history::HistoryTree<crate::ProjectChangeSet>>,
                    )>,
                > + 'a,
        >,
    >
    where
        's: 'a,
    {
        Box::pin(async move {
            require(
                depth <= 32 && nodes.insert(r.digest),
                "history node cycle/repeated child/depth",
            )?;
            let node: HistoryNode =
                codec::read(images.storage, &r, images.project, Role::HistoryNode, b).await?;
            images.ledger.ledger_history_node(&r, &node);
            match node {
                HistoryNode::Leaf { entry } => {
                    require(
                        entries.insert(entry.digest) && entries.len() <= HISTORY_COUNT as usize,
                        "duplicate active immutable entry",
                    )?;
                    let operation = images.entry(&entry, b).await?;
                    let charge = db::ReversibleOperation::<ProjectResourceState>::estimated_bytes(
                        &operation,
                    ) as u64;
                    let tree =
                        db::operation_history::HistoryTree::leaf::<ProjectResourceState>(operation);
                    Ok((1, charge, 1, Some(tree)))
                }
                HistoryNode::Branch {
                    left,
                    right,
                    count,
                    charge,
                    height,
                } => {
                    let a = walk(images, left, depth + 1, b, nodes, entries, out).await?;
                    let c = walk(images, right, depth + 1, b, nodes, entries, out).await?;
                    require(
                        a.2.abs_diff(c.2) <= 1 && height == 1 + a.2.max(c.2) && height <= 32,
                        "history AVL heights",
                    )?;
                    require(
                        a.0.checked_add(c.0) == Some(count)
                            && count <= HISTORY_COUNT
                            && a.1.checked_add(c.1) == Some(charge)
                            && charge <= HISTORY_BYTES,
                        "history subtree count/charge",
                    )?;
                    let tree = db::operation_history::HistoryTree::branch(
                        a.3.ok_or_else(|| invalid("empty left history child"))?,
                        c.3.ok_or_else(|| invalid("empty right history child"))?,
                    )
                    .map_err(io)?;
                    Ok((count, charge, height, Some(tree)))
                }
            }
        })
    }
    let mut undo = Vec::new();
    let mut redo = Vec::new();
    let a = if let Some(r) = root.undo {
        walk(
            images,
            r,
            0,
            b,
            &mut seen_nodes,
            &mut seen_entries,
            &mut undo,
        )
        .await?
    } else {
        (0, 0, 0, None)
    };
    let c = if let Some(r) = root.redo {
        walk(
            images,
            r,
            0,
            b,
            &mut seen_nodes,
            &mut seen_entries,
            &mut redo,
        )
        .await?
    } else {
        (0, 0, 0, None)
    };
    require(
        a.0 == root.undo_count
            && c.0 == root.redo_count
            && a.1.checked_add(c.1) == Some(root.charged_bytes),
        "history exact root totals",
    )?;
    require(
        count <= limits.max_operations() as u64 && root.charged_bytes <= limits.max_bytes() as u64,
        "caller history limits cannot silently trim recovered root",
    )?;
    db::OperationHistory::from_trees::<ProjectResourceState>(a.3, c.3, limits).map_err(io)
}

type AuthorReceipt = (
    crate::ProjectSessionEditRequest,
    crate::ProjectSessionEditResult,
);
type SavedReceipts = BTreeMap<crate::ProjectCommandId, (BlobId, SavedReceipt)>;
struct ValidatedState {
    required: VerifiedRequired,
    coverage: Option<VerifiedCoverage>,
    // 同一次cold open内的验证来源；不是新的作者revision或持久事实。
    reference: ObjectRef,
    publication: ObjectRef,
    generation: u64,
    root: StateRoot,
    // Exact decoded raw Catalog bound to root.catalog, before logical Saved pin
    // interpretation. This cache is never an independent author source.
    catalog_value: Arc<db::ResourceCatalog>,
    selected_asset_catalog_ref: ObjectRef,
    selected_asset_catalog_value: Arc<db::ResourceCatalog>,
    state: ProjectResourceState,
    settings: db::ProjectSettings,
    // effective 地址包含旧 seed 的计算身份；只有原始 Some ref 可记为 CAS 已验证叶子。
    folders: ObjectRef,
    selected_folders: ObjectRef,
    author: Index,
    saved: Index,
    images: Index,
    results: Index,
    result_ledger: QuotaSet,
    result_fact_ledger: QuotaSet,
    result_facts: Vec<Arc<TerminalResult>>,
    history_ledger: HistoryLedger,
    history_baseline: BTreeMap<AssetId, ObjectRef>,
    owners: BTreeMap<AssetId, AuthorOwner>,
    selections: BTreeMap<AssetId, SavedOwner>,
    history: db::OperationHistory<crate::ProjectChangeSet>,
    save_receipts: Arc<SavedReceipts>,
    receipts: Vec<Arc<AuthorReceipt>>,
}
/// 冷验证 future 的受控容器；先核固定上限并从原预算收费，再构造/分配一次。
/// 容器只改变持有位置，不改变 validator、实际读取、来源或错误语义。
fn boxed_cold_state_future<'a, F: std::future::Future>(
    b: &'a mut Budget,
    create: impl FnOnce(&'a mut Budget) -> F,
) -> Result<std::pin::Pin<Box<F>>> {
    const MAX_BYTES: u64 = 32 * 1024;
    let bytes = (std::mem::size_of::<F>() as u64)
        .checked_add(std::mem::size_of::<std::pin::Pin<Box<F>>>() as u64)
        .ok_or_else(|| budget("cold state future container size"))?;
    if bytes > MAX_BYTES {
        return Err(budget("cold state future container limit"));
    }
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)?;
    Ok(Box::pin(create(b)))
}

async fn state<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    b: &mut Budget,
) -> Result<ValidatedState> {
    // 初始checkpoint及独立Save证明没有可继承的已验证来源账本。
    boxed_cold_state_future(b, |b| {
        state_with_prior(
            storage,
            project,
            reference,
            publication,
            generation,
            domains,
            limits,
            None,
            b,
        )
    })?
    .await
}
async fn state_with_prior<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: &ObjectRef,
    publication: &ObjectRef,
    generation: u64,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    prior: Option<(&ValidatedState, &WalFrame)>,
    b: &mut Budget,
) -> Result<ValidatedState> {
    let root: StateRoot = codec::read(storage, reference, project, Role::StateRoot, b).await?;
    require(
        root.cursor.session == root.saved_through.session
            && root.saved_through.seq <= root.cursor.seq,
        "state cursor/saved-through",
    )?;
    let catalog: db::ResourceCatalog =
        codec::read(storage, &root.catalog, project, Role::Catalog, b).await?;
    require(
        catalog.project_id == project
            && catalog.assets.len() <= 2
            && catalog.retired_assets.is_empty()
            && catalog.dependencies.is_empty(),
        "unsupported catalog topology/project",
    )?;
    db::validate_catalog(&catalog).map_err(io)?;
    let settings: db::ProjectSettings =
        codec::read(storage, &root.settings, project, Role::Settings, b).await?;
    settings.validate().map_err(io)?;
    require(
        settings.name == catalog.project_name
            && catalog.project_metadata.as_ref() == Some(&settings.metadata()),
        "settings/catalog complete metadata",
    )?;
    let entrypoints = settings
        .main
        .map(|owner| ("main".to_string(), owner))
        .into_iter()
        .collect();
    let catalog_value = if let Some((before, _)) =
        prior.filter(|(before, _)| before.root.catalog == root.catalog)
    {
        let bytes = std::mem::size_of::<Arc<db::ResourceCatalog>>() as u64;
        b.work(bytes)?;
        b.stage(bytes)?;
        b.resident(bytes)?;
        before.catalog_value.clone()
    } else {
        let upper = root
            .catalog
            .length
            .checked_mul(16)
            .and_then(|n| n.checked_add(4096))
            .ok_or_else(|| budget("cold raw Catalog cache size"))?;
        b.work(upper)?;
        b.stage(upper)?;
        b.resident(upper)?;
        Arc::new(catalog.clone())
    };
    let selected_asset_catalog_ref = selected_asset_catalog(&root).clone();
    let selected_asset_catalog_value = if selected_asset_catalog_ref == root.catalog {
        catalog_value.clone()
    } else {
        let selected: db::ResourceCatalog = codec::read(
            storage,
            &selected_asset_catalog_ref,
            project,
            Role::Catalog,
            b,
        )
        .await?;
        db::validate_catalog(&selected).map_err(io)?;
        verify_settings_catalog_source(&selected, &catalog)?;
        crate::history::reference_settings::reserve_catalog_copy(&selected, 1, b)?;
        Arc::new(selected)
    };
    require(
        root.folders.is_some() == root.selected_folders.is_some(),
        "Folders author/selected explicit shape",
    )?;
    let (author_folders, folders) =
        read_folders(storage, project, root.folders.as_ref(), &catalog, b).await?;
    let (_, selected_folders) = read_folders(
        storage,
        project,
        root.selected_folders.as_ref(),
        selected_asset_catalog_value.as_ref(),
        b,
    )
    .await?;
    let mut author_state = ProjectResourceState {
        catalog,
        folders: author_folders.folders,
        tombstones: author_folders.tombstones,
        entrypoints,
        working_copies: BTreeMap::new(),
    };
    author_state.validate().map_err(io)?;
    // 先验证原source/context；不能用D的浅层byte库存给索引复用资格。
    if let Some((before, frame)) = prior {
        b.work(128)?;
        b.stage(128)?;
        b.resident(128)?;
        require(
            before.reference == frame.source
                && *reference == frame.state
                && before.reference.project == project
                && before.publication == *publication
                && before.generation == generation
                && !matches!(frame.kind, WalKind::Save)
                && frame.save.is_none()
                && frame.from == before.root.cursor
                && frame.to == root.cursor
                && frame.epoch == root.cursor.session
                && before.root.cursor.session == root.cursor.session
                && before.root.cursor.seq <= root.cursor.seq
                && before.root.expired_result_snapshots_through
                    == root.expired_result_snapshots_through,
            "ordinary validation cache exact source/context",
        )?;
    }
    let source_inventory = if let Some((before, _)) = prior {
        Some(
            before
                .coverage
                .as_ref()
                .ok_or_else(|| invalid("ordinary verified source inventory missing"))?
                .refs(),
        )
    } else {
        None
    };
    let mut required = RequiredCollector::new(project, source_inventory, b)?;
    required.record_verified(reference, b)?;
    required.record_verified(&root.catalog, b)?;
    required.record_verified(&root.settings, b)?;
    required.record_verified(&selected_asset_catalog_ref, b)?;
    if selected_settings(&root) != &root.settings {
        let selected: db::ProjectSettings = codec::read(
            storage,
            selected_settings(&root),
            project,
            Role::Settings,
            b,
        )
        .await?;
        selected.validate().map_err(io)?;
        crate::history::reference_settings::require_fields(&settings, &selected)?;
    }
    required.record_verified(selected_settings(&root), b)?;
    for reference in [&root.folders, &root.selected_folders]
        .into_iter()
        .flatten()
    {
        required.record_verified(reference, b)?;
    }
    // 同列完整tree ObjectRef和count都相同，才共享本次已验证的不可变索引。
    let author = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.author, &root.author))
    {
        before.author.clone()
    } else {
        Index::load_collect(storage, &root.author, project, &mut required, b).await?
    };
    let saved = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.saved, &root.saved))
    {
        before.saved.clone()
    } else {
        Index::load_collect(storage, &root.saved, project, &mut required, b).await?
    };
    let image_index = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.images, &root.images))
    {
        before.images.clone()
    } else {
        Index::load_collect(storage, &root.images, project, &mut required, b).await?
    };
    let results = if let Some((before, _)) =
        prior.filter(|(before, _)| same_index(&before.root.results, &root.results))
    {
        before.results.clone()
    } else {
        Index::load_collect(storage, &root.results, project, &mut required, b).await?
    };
    if let Some((before, frame)) = prior {
        require(
            Some(before.result_facts.len()) == usize::try_from(before.results.len()).ok(),
            "verified receipt carrier coverage",
        )?;
        results_delta::verify_result_append(
            &before.results,
            &results,
            &frame.command_id.to_string(),
            &frame.terminal,
            b,
        )?;
    }
    require(
        author.len() == author_state.catalog.assets.len() as u64 && saved.len() == author.len(),
        "exact author/saved owner sets",
    )?;
    let mut owners = BTreeMap::new();
    let mut selections = BTreeMap::new();
    for (key, r) in author.entries(b)? {
        let owner: AuthorOwner = codec::read(storage, r, project, Role::AuthorOwner, b).await?;
        require(
            key == owner.owner.to_string()
                && author_state.catalog.assets.contains_key(&owner.owner),
            "author index owner",
        )?;
        require(
            owners.insert(owner.owner, owner).is_none(),
            "duplicate author owner",
        )?;
    }
    for (key, r) in saved.entries(b)? {
        let selection: SavedOwner = codec::read(storage, r, project, Role::SavedOwner, b).await?;
        require(
            key == selection.owner.to_string() && owners.contains_key(&selection.owner),
            "saved index owner",
        )?;
        require(
            selections.insert(selection.owner, selection).is_none(),
            "duplicate saved owner",
        )?;
    }
    crate::history::reference_folders::reserve_state(&author_state, 1, b)?;
    let domain_catalog = author_state.clone();
    let mut images = Images {
        storage,
        project,
        state: &domain_catalog,
        domains,
        index: &image_index,
        resolved: BTreeMap::new(),
        saved: BTreeMap::new(),
        ledger: ObjectBatch::default(),
    };
    for (&owner, slot) in &owners {
        let selected = &selections[&owner];
        // These are explicitly selection-derived publication fields. The
        // metadata base may name a later physical pin; never mistake it for
        // the current interpreted Saved selection after Undo/Redo Save.
        let interpreted = author_state
            .catalog
            .assets
            .get_mut(&owner)
            .ok_or_else(|| invalid("selected asset missing"))?;
        interpreted.current_revision = Some(selected.revision);
        interpreted.updated_at = selected.updated_at;
        let image = images.get(slot.image, owner, b).await?;
        require(
            image.record.author_revision == slot.revision,
            "author image revision binding",
        )?;
        images.saved_content(selected, b).await?;
        author_state.working_copies.insert(
            owner,
            crate::ProjectWorkingCopy {
                domain: image.record.codec.domain,
                revision: slot.revision,
                bytes: image.body,
                dirty: slot.image != selected.image,
            },
        );
    }
    let history = load_history(&mut images, &root.history, publication, limits, b).await?;
    // Every declared image is part of this bounded, verified closure; extra
    // unresolved declarations cannot hide malformed ownership or over-budget IO.
    for (key, reference) in image_index.entries(b)? {
        let id: ImageId = key.parse().map_err(io)?;
        let image: Image = codec::read(storage, reference, project, Role::Image, b).await?;
        require(
            image.id == id && owners.contains_key(&image.owner),
            "image index identity/owner",
        )?;
        images.get(id, image.owner, b).await?;
    }
    let publication_record: PublishedCommit =
        codec::read(storage, publication, project, Role::PublishedCommit, b).await?;
    required.record_verified(publication, b)?;
    if root.selected_settings.is_none() {
        require(
            root.settings == publication_record.settings
                && history.iter_undo().chain(history.iter_redo()).all(|entry| {
                    entry.reference_entry().is_some_and(|stored| {
                        matches!(
                            &stored.effect,
                            Effect::Domain { .. }
                                | Effect::AssetPaths { .. }
                                | Effect::Folders { .. }
                                | Effect::SavedSelection { settings: None, .. }
                        )
                    })
                }),
            "legacy Settings fallback cannot erase independent selection",
        )?;
    }
    if root.folders.is_none() {
        require(
            publication_record.folders.is_none()
                && history.iter_undo().chain(history.iter_redo()).all(|entry| {
                    entry.reference_entry().is_some_and(|stored| {
                        !matches!(&stored.effect, Effect::Folders { .. })
                            && !matches!(
                                &stored.effect,
                                Effect::SavedSelection {
                                    folders: Some(_),
                                    ..
                                }
                            )
                    })
                }),
            "legacy Folders fallback cannot erase explicit directory history/publication",
        )?;
    }
    if root.selected_asset_catalog.is_none() {
        require(
            history.iter_undo().chain(history.iter_redo()).all(|entry| {
                entry.reference_entry().is_some_and(|stored| {
                    !matches!(
                        &stored.effect,
                        Effect::AssetPaths { .. }
                            | Effect::SavedSelection {
                                asset_paths: Some(_),
                                ..
                            }
                    )
                })
            }),
            "legacy paths fallback cannot erase explicit history selection",
        )?;
    }
    // 物理publication元数据是明确验证依赖，不递归parent或Catalog所有revision正文。
    let physical_catalog = if publication_record.catalog != root.catalog {
        let physical_catalog: db::ResourceCatalog = codec::read(
            storage,
            &publication_record.catalog,
            project,
            Role::Catalog,
            b,
        )
        .await?;
        db::validate_catalog(&physical_catalog).map_err(io)?;
        require(
            physical_catalog.project_id == project,
            "physical closure catalog project",
        )?;
        required.record_verified(&publication_record.catalog, b)?;
        Some(physical_catalog)
    } else {
        None
    };
    read_folders(
        storage,
        project,
        publication_record.folders.as_ref(),
        physical_catalog.as_ref().unwrap_or(catalog_value.as_ref()),
        b,
    )
    .await?;
    if let Some(reference) = &publication_record.folders {
        required.record_verified(reference, b)?;
    }
    if publication_record.settings != root.settings {
        let physical_settings: db::ProjectSettings = codec::read(
            storage,
            &publication_record.settings,
            project,
            Role::Settings,
            b,
        )
        .await?;
        physical_settings.validate().map_err(io)?;
        required.record_verified(&publication_record.settings, b)?;
    }
    let physical_slots = Index::load_collect(
        storage,
        &publication_record.owners,
        project,
        &mut required,
        b,
    )
    .await?;
    require(
        physical_slots.len() == owners.len() as u64,
        "history baseline physical owner set",
    )?;
    let mut history_baseline = BTreeMap::new();
    for (key, reference) in physical_slots.entries(b)? {
        let slot: SavedOwner =
            codec::read(storage, reference, project, Role::SavedOwner, b).await?;
        require(
            key == slot.owner.to_string() && owners.contains_key(&slot.owner),
            "history baseline physical owner",
        )?;
        let saved_content = images.saved_content(&slot, b).await?;
        history_baseline.insert(slot.owner, saved_content.reference);
    }
    // 完整当前图与领域事实已在上方重新验证。普通相接WAL只复用前一份
    // 已验证账本的不可变map；相同fact不再path-copy，新的root闭包仍精确增减。
    let empty_history = HistoryLedger::default();
    let history_ledger = prior
        .map(|(before, _)| &before.history_ledger)
        .unwrap_or(&empty_history)
        .transition(
            project,
            images.ledger.ledger_plan(b)?,
            root.history.clone(),
            &history_baseline.values().cloned().collect::<Vec<_>>(),
            b,
        )?;
    require(results.len() <= 4096, "terminal detail retention budget")?;
    // 旧payload通过Arc共享；每一state只复制有界指针容器，不重解码旧正文。
    let count = usize::try_from(results.len()).map_err(|_| budget("receipt carrier count"))?;
    let metadata = (count as u64)
        .checked_mul(std::mem::size_of::<Arc<AuthorReceipt>>() as u64)
        .and_then(|n| {
            n.checked_add(
                (std::mem::size_of::<Vec<Arc<AuthorReceipt>>>()
                    + std::mem::size_of::<SavedReceipts>()
                    + 8 * std::mem::size_of::<usize>()
                    + 128) as u64,
            )
        })
        .ok_or_else(|| budget("receipt carrier overflow"))?;
    b.work(
        metadata
            .checked_mul(2)
            .ok_or_else(|| budget("receipt carrier work"))?,
    )?;
    b.stage(metadata)?;
    b.resident(metadata)?;
    let mut receipts = Vec::with_capacity(count);
    let mut save_receipts = if let Some((before, _)) = prior {
        receipts.extend(before.receipts.iter().cloned());
        before.save_receipts.clone()
    } else {
        Arc::new(BTreeMap::new())
    };
    let mut result_ledger = prior.map_or_else(QuotaSet::default, |(before, _)| {
        before.result_ledger.clone()
    });
    let mut result_fact_ledger = prior.map_or_else(QuotaSet::default, |(before, _)| {
        before.result_fact_ledger.clone()
    });
    let fact_count = prior.map_or(0, |(before, _)| before.result_facts.len());
    let fact_metadata = (fact_count as u64)
        .checked_mul(std::mem::size_of::<Arc<TerminalResult>>() as u64)
        .ok_or_else(|| budget("result fact cache metadata"))?;
    b.work(fact_metadata)?;
    b.stage(fact_metadata)?;
    b.resident(fact_metadata)?;
    let mut result_facts = prior.map_or_else(Vec::new, |(before, _)| before.result_facts.clone());
    require(results.len() <= 4096, "retained result fact count")?;
    let new_key = prior.map(|(_, frame)| frame.command_id.to_string());
    let entries = if let Some((_, frame)) = prior {
        b.stage(32)?;
        vec![(
            new_key
                .as_deref()
                .ok_or_else(|| invalid("ordinary result key missing"))?,
            &frame.terminal,
        )]
    } else {
        results.entries(b)?
    };
    for (key, reference) in entries {
        let terminal: TerminalResult =
            codec::read(storage, reference, project, Role::TerminalResult, b).await?;
        require(
            key == terminal.command_id.to_string()
                && terminal.from.session == root.cursor.session
                && terminal.to.session == root.cursor.session
                && terminal.to.seq <= root.cursor.seq
                && terminal.published_revision.value() <= generation,
            "terminal exact identity/cursors",
        )?;
        require(
            terminal.wal_sequence > 0 && terminal.from.seq <= terminal.to.seq,
            "settled fact ordinal/cursor bounds",
        )?;
        terminal.request.check(project, Role::Request)?;
        terminal.actual_diff.check(project, Role::Diff)?;
        terminal.snapshot_catalog.check(project, Role::Catalog)?;
        terminal.snapshot_settings.check(project, Role::Settings)?;
        if let Some(reference) = &terminal.snapshot_selected_asset_catalog {
            reference.check(project, Role::Catalog)?;
            require(
                root.selected_asset_catalog.is_some(),
                "settled paths explicit shape continuity",
            )?;
        }

        require(
            terminal.snapshot_folders.is_some() == terminal.snapshot_selected_folders.is_some()
                && (terminal.snapshot_folders.is_none() || root.folders.is_some()),
            "settled fact Folders explicit shape/continuity",
        )?;
        for reference in [
            &terminal.snapshot_folders,
            &terminal.snapshot_selected_folders,
        ]
        .into_iter()
        .flatten()
        {
            reference.check(project, Role::Folders)?;
        }
        require(
            terminal.snapshot_owners.len() <= 2
                && terminal.snapshot_saved.len() <= 2
                && terminal.changed_images.len() <= 2,
            "settled fact metadata bounds",
        )?;
        match terminal.outcome {
            TerminalOutcome::Author {
                status: crate::ProjectSessionEditStatus::AcceptedInSession,
            } => {}
            TerminalOutcome::Publication {
                status: crate::ProjectCommandStatus::Applied,
                saved_through,
            } => {
                require(
                    saved_through.session == terminal.from.session
                        && saved_through.seq <= terminal.from.seq
                        && terminal.from == terminal.to,
                    "publication settled fact cursors",
                )?;
            }
            _ => return Err(invalid("settled fact outcome")),
        }
        required.record_verified(reference, b)?;
        result_fact_ledger =
            admit_result_facts(&result_fact_ledger, project, &[reference.clone()], b)?;
        let metadata = reference
            .length
            .checked_add(128)
            .ok_or_else(|| budget("fact cache metadata"))?;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        result_facts.push(Arc::new(terminal.clone()));
        // The exact Terminal remains in ResultIndex. Its Request/Diff fields now
        // act only as commitments for retired result details. Other history,
        // uncovered WAL and latest Save proof readers keep their own dependencies.
        if terminal.wal_sequence < root.expired_result_snapshots_through {
            continue;
        }
        let request: RequestData =
            codec::read(storage, &terminal.request, project, Role::Request, b).await?;
        let changes: Vec<crate::ProjectChange> =
            codec::read(storage, &terminal.actual_diff, project, Role::Diff, b).await?;
        required.record_verified(&terminal.request, b)?;
        required.record_verified(&terminal.actual_diff, b)?;
        result_ledger = admit_result_details(
            &result_ledger,
            project,
            &[terminal.actual_diff.clone(), terminal.request.clone()],
            b,
        )?;
        match (request, terminal.outcome) {
            (
                RequestData::Author { value: original },
                TerminalOutcome::Author {
                    status: crate::ProjectSessionEditStatus::AcceptedInSession,
                },
            ) => {
                require(
                    original.command.command_id == terminal.command_id
                        && !original.command.dry_run
                        && original.expected == terminal.from
                        && author_binding(&original, b)? == terminal.binding,
                    "author terminal full original binding",
                )?;
                let row_bytes = (std::mem::size_of::<AuthorReceipt>()
                    + 4 * std::mem::size_of::<usize>()) as u64;
                b.work(row_bytes)?;
                b.stage(row_bytes)?;
                b.resident(row_bytes)?;
                let key = original.command.command_id;
                let position = receipts
                    .binary_search_by_key(&key, |row: &Arc<AuthorReceipt>| row.0.command.command_id)
                    .map_or_else(
                        |position| Ok(position),
                        |_| Err(invalid("duplicate verified author receipt")),
                    )?;
                receipts.insert(
                    position,
                    Arc::new((
                        original,
                        crate::ProjectSessionEditResult {
                            command_id: terminal.command_id,
                            status: crate::ProjectSessionEditStatus::AcceptedInSession,
                            published_revision: terminal.published_revision,
                            from: terminal.from,
                            to: terminal.to,
                            changes,
                            history: terminal.history_summary,
                            diagnostics: Vec::new(),
                        },
                    )),
                );
            }
            (
                RequestData::Save {
                    value: original,
                    expected,
                    history,
                },
                TerminalOutcome::Publication {
                    status: crate::ProjectCommandStatus::Applied,
                    saved_through,
                },
            ) => {
                require(prior.is_none(), "ordinary result must be author outcome")?;
                require(
                    original.command_id == terminal.command_id
                        && !original.dry_run
                        && original.merge_key.is_none()
                        && (expected == saved_through
                            || (matches!(
                                original.command,
                                crate::ProjectCommand::SaveSettings
                                    | crate::ProjectCommand::CommitWorkingCopy { .. }
                            ) && saved_through.session == expected.session
                                && saved_through.seq <= expected.seq))
                        && expected.session == terminal.from.session
                        && expected.seq <= terminal.from.seq
                        && terminal.from == terminal.to
                        && save_binding(&original, expected, history, b)? == terminal.binding,
                    "publication terminal frozen original/completion source",
                )?;
                let map_bytes = (12
                    * std::mem::size_of::<(crate::ProjectCommandId, (BlobId, SavedReceipt))>()
                    + 128) as u64;
                b.work(map_bytes)?;
                b.stage(map_bytes)?;
                b.resident(map_bytes)?;
                let principal_bytes =
                    encode(&original.principal, Role::Request.cap(), b)?.len() as u64;
                b.work(principal_bytes)?;
                b.stage(principal_bytes)?;
                b.resident(principal_bytes)?;
                let principal = Arc::new(original.principal);
                Arc::get_mut(&mut save_receipts)
                    .ok_or_else(|| invalid("fresh Save receipts unexpectedly shared"))?
                    .insert(
                        terminal.command_id,
                        (
                            terminal.binding,
                            SavedReceipt {
                                saved_through,
                                principal: Some(principal),
                                command: crate::ProjectCommandResult {
                                    command_id: terminal.command_id,
                                    status: crate::ProjectCommandStatus::Applied,
                                    revision: terminal.published_revision,
                                    diff: crate::ProjectDiff {
                                        from_revision: original.expected_revision,
                                        to_revision: terminal.published_revision,
                                        changes,
                                        history: terminal.history_summary.clone(),
                                    },
                                    history: terminal.history_summary,
                                    diagnostics: Vec::new(),
                                },
                            },
                        ),
                    );
            }
            _ => return Err(invalid("terminal request/outcome kind mismatch")),
        }
    }
    // Changed列在原load pass登记全部node/value；不变列从同列完整prior闭包继承。
    for (_, fact) in &images.ledger.ledger_facts {
        if let Some(reference) = &fact.reference {
            required.record_verified(reference, b)?;
        }
    }
    let required = required.finish(b)?;
    let binding_bytes = (2 * std::mem::size_of::<ObjectRef>() + std::mem::size_of::<u64>()) as u64;
    b.work(binding_bytes)?;
    b.stage(binding_bytes)?;
    b.resident(binding_bytes)?;
    Ok(ValidatedState {
        required,
        coverage: None,
        reference: reference.clone(),
        publication: publication.clone(),
        generation,
        root,
        catalog_value,
        selected_asset_catalog_ref,
        selected_asset_catalog_value,
        state: author_state,
        settings,
        folders,
        selected_folders,
        author,
        saved,
        images: image_index,
        results,
        result_ledger,
        result_fact_ledger,
        result_facts,
        history_ledger,
        history_baseline,
        owners,
        selections,
        history,
        save_receipts,
        receipts,
    })
}

// Some 经实际 CAS 读取，None 仅产生规范的旧 seed 地址。
// 调用方只能将 Some 分支加入已验证字节库存。
pub(super) async fn read_folders<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    reference: Option<&ObjectRef>,
    catalog: &db::ResourceCatalog,
    b: &mut Budget,
) -> Result<(
    crate::history::reference_folders::DecodedFolderState,
    ObjectRef,
)> {
    let value = match reference {
        Some(reference) => codec::read(storage, reference, project, Role::Folders, b).await?,
        None => crate::history::reference_folders::seed(catalog, b)?,
    };
    let state = crate::history::reference_folders::validate_state(&value, catalog, b)?;
    let effective = match reference {
        Some(reference) => reference.clone(),
        None => crate::history::reference_folders::computed_ref(project, &value, b)?,
    };
    Ok((state, effective))
}

// Legacy roots had a single immutable Settings identity. New roots always carry
// an explicit logical selection; callers additionally enforce chain continuity.
fn selected_asset_catalog(root: &StateRoot) -> &ObjectRef {
    root.selected_asset_catalog
        .as_ref()
        .unwrap_or(&root.catalog)
}
fn selected_settings(root: &StateRoot) -> &ObjectRef {
    root.selected_settings.as_ref().unwrap_or(&root.settings)
}
// Historical Settings sources retain all immutable project structure. Save can
// only append revisions and change selected pins/times; it cannot license an old
// effect to invent permissions, owners, paths, or rewrite existing revision data.
fn verify_settings_catalog_source(
    old: &db::ResourceCatalog,
    current: &db::ResourceCatalog,
) -> Result<()> {
    require(
        old.schema_version == current.schema_version
            && old.project_id == current.project_id
            && old.project_manifest_hash == current.project_manifest_hash
            && old.created_at == current.created_at
            && old.updated_at <= current.updated_at
            && old.retired_assets == current.retired_assets
            && old.dependencies == current.dependencies
            && old.checkpoints == current.checkpoints
            && old.policies == current.policies
            && old.assets.len() == current.assets.len()
            && old
                .revisions
                .iter()
                .all(|(id, value)| current.revisions.get(id) == Some(value)),
        "Settings original catalog immutable structure/revision lineage",
    )?;
    for (id, value) in &old.assets {
        let actual = current
            .assets
            .get(id)
            .ok_or_else(|| invalid("Settings source owner removed"))?;
        let mut normalized = value.clone();
        normalized.path.clone_from(&actual.path);
        normalized.display_name.clone_from(&actual.display_name);
        normalized.current_revision = actual.current_revision;
        normalized.updated_at = actual.updated_at;
        require(
            normalized == *actual,
            "Settings original owner immutable metadata",
        )?;
    }
    Ok(())
}
fn charge_settings_candidate(catalog: &ObjectRef, b: &mut Budget) -> Result<()> {
    let bytes = catalog
        .length
        .checked_mul(4)
        .ok_or_else(|| budget("Settings candidate size"))?;
    b.work(bytes)?;
    b.stage(bytes)?;
    b.resident(bytes)
}
fn authorize_entry(
    state: &ProjectResourceState,
    principal: &cell_permission::PrincipalContext,
    entry: &crate::ProjectChangeSet,
    undo: bool,
) -> Result<()> {
    for required in entry.authorization_requirements(undo) {
        require(
            state
                .catalog
                .policies
                .authorize(cell_permission::AuthorizationRequest::new(
                    principal,
                    &required.capability,
                    &required.scope,
                ))
                .is_allowed(),
            "Settings/history authorization",
        )?;
    }
    Ok(())
}

async fn validate_stack_endpoints<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    value: &ValidatedState,
    b: &mut Budget,
) -> Result<()> {
    let token = crate::history::reference_asset_paths::path_token(value.catalog_value.as_ref(), b)?;
    let mut paths = AssetPathsReplay::new(token, value.selected_asset_catalog_ref.clone());
    paths.register(&value.root.catalog, value.catalog_value.as_ref(), b)?;
    paths.register(
        &value.selected_asset_catalog_ref,
        value.selected_asset_catalog_value.as_ref(),
        b,
    )?;
    for entry in value.history.iter_undo().chain(value.history.iter_redo()) {
        paths
            .read_effect(
                storage,
                &ObjectBatch::default(),
                project,
                &entry
                    .reference_entry()
                    .ok_or_else(|| invalid("history path effect missing"))?
                    .effect,
                b,
            )
            .await?;
    }
    fn walk<'a>(
        mut owners: BTreeMap<AssetId, AuthorOwner>,
        mut settings: ObjectRef,
        mut folders: ObjectRef,
        paths: &AssetPathsReplay,
        mut path_token: BlobId,
        entries: impl Iterator<Item = &'a crate::ProjectChangeSet>,
        undo: bool,
    ) -> Result<()> {
        for entry in entries {
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("history semantic evidence missing"))?
                .effect;
            match effect {
                Effect::AssetPaths {
                    before_catalog,
                    after_catalog,
                    before_folders,
                    ..
                } => {
                    require(
                        folders == *before_folders,
                        "AssetPaths history original folder context",
                    )?;
                    let (source, target) = if undo {
                        (after_catalog, before_catalog)
                    } else {
                        (before_catalog, after_catalog)
                    };
                    require(
                        path_token == paths.token(source)?,
                        "AssetPaths history semantic source",
                    )?;
                    path_token = paths.token(target)?;
                }
                Effect::Folders {
                    before,
                    after,
                    before_catalog,
                    ..
                } => {
                    require(
                        path_token == paths.token(before_catalog)?,
                        "Folders history original asset path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        folders == *source,
                        "Folders history exact semantic endpoint",
                    )?;
                    folders = target.clone();
                }
                Effect::Settings {
                    before,
                    after,
                    before_catalog,
                    before_folders,
                    ..
                } => {
                    require(
                        folders == *before_folders && path_token == paths.token(before_catalog)?,
                        "Settings history original folder/path context",
                    )?;
                    let (source, target) = if undo {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    require(
                        settings == *source,
                        "Settings history exact semantic endpoint",
                    )?;
                    settings = target.clone();
                }
                Effect::Domain {
                    owner,
                    before,
                    after,
                    before_revision,
                    after_revision,
                    ..
                } => {
                    let (source, target, source_revision, target_revision) = if undo {
                        (after, before, after_revision, before_revision)
                    } else {
                        (before, after, before_revision, after_revision)
                    };
                    let slot = owners
                        .get_mut(owner)
                        .ok_or_else(|| invalid("history endpoint owner"))?;
                    require(
                        slot.image == *source && slot.revision == *source_revision,
                        "history path does not reach current semantic endpoint",
                    )?;
                    slot.image = *target;
                    slot.revision = *target_revision;
                }
                Effect::SavedSelection {
                    owners: selected,
                    settings: settings_edge,
                    folders: folders_edge,
                    asset_paths: paths_edge,
                    ..
                } => {
                    if let Some(edge) = paths_edge {
                        require(
                            path_token == paths.token(&edge.after)?,
                            "Saved history path endpoint",
                        )?;
                    }
                    if let Some(edge) = folders_edge {
                        require(
                            folders == edge.after,
                            "Folders Saved history semantic endpoint",
                        )?;
                    }
                    if let Some(edge) = settings_edge {
                        require(
                            settings == edge.after,
                            "Settings Saved history semantic endpoint",
                        )?;
                    }
                    for edge in selected {
                        require(
                            owners.get(&edge.owner).is_some_and(|owner| {
                                owner.image == edge.after.image
                                    && owner.revision == edge.after.author_revision
                            }),
                            "Saved history path semantic endpoint",
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        &paths,
        token,
        value.history.iter_undo().rev(),
        true,
    )?;
    walk(
        value.owners.clone(),
        value.root.settings.clone(),
        value.folders.clone(),
        &paths,
        token,
        value.history.iter_redo().rev(),
        false,
    )
}
fn history_entry_ids(
    history: &db::OperationHistory<crate::ProjectChangeSet>,
    undo: bool,
) -> Result<Vec<BlobId>> {
    let entries = if undo {
        history.iter_undo()
    } else {
        history.iter_redo()
    };
    entries
        .map(|e| {
            e.reference_entry()
                .map(|r| r.reference.digest)
                .ok_or_else(|| invalid("history projection source missing"))
        })
        .collect()
}
fn same_owner(a: &AuthorOwner, b: &AuthorOwner) -> bool {
    a.owner == b.owner && a.image == b.image && a.revision == b.revision
}
fn same_index(a: &IndexRoot, b: &IndexRoot) -> bool {
    a.tree == b.tree && a.count == b.count
}
fn same_saved(a: &SavedOwner, b: &SavedOwner) -> bool {
    a.owner == b.owner
        && a.image == b.image
        && a.author_revision == b.author_revision
        && a.revision == b.revision
        && a.updated_at == b.updated_at
}
async fn verify_frame<S: AsyncStorage>(
    storage: &S,
    project: db::ProjectId,
    frame_ref: &ObjectRef,
    frame: &WalFrame,
    before: &ValidatedState,
    after: &ValidatedState,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    b: &mut Budget,
) -> Result<Option<VerifiedCoverage>> {
    if matches!(frame.kind, WalKind::Save) {
        require(
            frame.from == before.root.cursor && frame.to == after.root.cursor,
            "Save WAL current cursor",
        )?;
        return Box::pin(save::verify(
            storage,
            project,
            frame_ref,
            frame,
            after,
            domains,
            before.history.limits(),
            b,
        ))
        .await
        .map(Some);
    }
    require(frame.save.is_none(), "ordinary WAL carries Save proof")?;
    require(
        frame.from == before.root.cursor && frame.to == after.root.cursor,
        "WAL author cursor continuity",
    )?;
    require(
        frame.from.session == frame.epoch && frame.to.session == frame.epoch,
        "WAL author session",
    )?;
    require(
        before.root.selected_settings.is_none() || after.root.selected_settings.is_some(),
        "ordinary WAL cannot remove explicit Settings selection",
    )?;
    require(
        (before.root.folders.is_none() || after.root.folders.is_some())
            && (before.root.selected_folders.is_none() || after.root.selected_folders.is_some()),
        "ordinary WAL cannot remove explicit Folders roots",
    )?;
    require(
        before.root.selected_asset_catalog.is_none() || after.root.selected_asset_catalog.is_some(),
        "ordinary WAL cannot remove explicit path selection",
    )?;
    let terminal: TerminalResult =
        codec::read(storage, &frame.terminal, project, Role::TerminalResult, b).await?;
    require(
        terminal.command_id == frame.command_id
            && terminal.binding == frame.binding
            && terminal.from == frame.from
            && terminal.to == frame.to
            && terminal.snapshot_catalog == after.root.catalog
            && terminal.snapshot_settings == after.root.settings
            && terminal.snapshot_folders == after.root.folders
            && terminal.snapshot_selected_folders == after.root.selected_folders
            && terminal.snapshot_selected_asset_catalog == after.root.selected_asset_catalog
            && terminal.snapshot_owners.len() == after.owners.len()
            && terminal.snapshot_saved.len() == after.selections.len()
            && terminal.snapshot_owners.iter().all(|value| {
                after
                    .owners
                    .get(&value.owner)
                    .is_some_and(|actual| same_owner(value, actual))
            })
            && terminal.snapshot_saved.iter().all(|value| {
                after
                    .selections
                    .get(&value.owner)
                    .is_some_and(|actual| same_saved(value, actual))
            })
            && terminal
                .snapshot_owners
                .windows(2)
                .all(|w| w[0].owner < w[1].owner)
            && terminal
                .snapshot_saved
                .windows(2)
                .all(|w| w[0].owner < w[1].owner),
        "WAL terminal binding/cursors/actual snapshots",
    )?;
    let request_data: RequestData =
        codec::read(storage, &terminal.request, project, Role::Request, b).await?;
    let RequestData::Author { value: original } = request_data else {
        return Err(invalid("expected original author request"));
    };
    require(
        original.command.command_id == frame.command_id && original.expected == frame.from,
        "WAL original request",
    )?;
    b.work(128)?;
    b.stage(128)?;
    b.resident(128)?;
    results_delta::verify_result_append(
        &before.results,
        &after.results,
        &frame.command_id.to_string(),
        &frame.terminal,
        b,
    )?;
    let changes: Vec<crate::ProjectChange> =
        codec::read(storage, &terminal.actual_diff, project, Role::Diff, b).await?;
    let old_undo = history_entry_ids(&before.history, true)?;
    let old_redo = history_entry_ids(&before.history, false)?;
    let new_undo = history_entry_ids(&after.history, true)?;
    let new_redo = history_entry_ids(&after.history, false)?;
    match frame.kind {
        WalKind::ResultOnly => {
            require(
                frame.from == frame.to
                    && before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_asset_catalog == after.root.selected_asset_catalog
                    && before.root.folders == after.root.folders
                    && before.root.selected_folders == after.root.selected_folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones
                    && same_index(&before.root.saved, &after.root.saved)
                    && same_index(&before.root.author, &after.root.author)
                    && same_index(&before.root.images, &after.root.images)
                    && before.root.history == after.root.history
                    && changes.is_empty(),
                "no-op changed author/history",
            )?;
            if let crate::ProjectCommand::UpdateProjectSettings {
                settings,
                expected_manifest,
            } = &original.command.command
            {
                require(
                    *expected_manifest == before.root.settings.digest
                        && settings == &before.settings
                        && !original.command.dry_run
                        && original.command.merge_key.is_none(),
                    "Settings exact no-op source",
                )?;
                charge_settings_candidate(&before.root.catalog, b)?;
                crate::history::reference_folders::reserve_state(&before.state, 1, b)?;
                let change = crate::settings::settings_change(
                    &before.state,
                    settings,
                    crate::history::reference_settings::logical_id(
                        project,
                        &original,
                        &before.root.settings,
                        b,
                    )?,
                    &original.command.label,
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_asset_paths::is_asset_path_command(
                &original.command.command,
            ) {
                let change = crate::history::reference_asset_paths::change(
                    &before.state,
                    &original.command.command,
                    crate::history::reference_asset_paths::logical_id(
                        project,
                        &original,
                        &before.root.catalog,
                        b,
                    )?,
                    &original.command.label,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "asset paths exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            if crate::history::reference_folders::capability(&original.command.command).is_some() {
                require(
                    !original.command.dry_run && original.command.merge_key.is_none(),
                    "Folders no-op original input",
                )?;
                let change = crate::history::reference_folders::change(
                    &before.state,
                    &original.command.command,
                    crate::history::reference_folders::logical_id(
                        project,
                        &original,
                        &before.folders,
                        b,
                    )?,
                    &original.command.label,
                    b,
                )?;
                require(
                    change.operations().is_empty()
                        && change.forward_changes().is_empty()
                        && change.reverse_changes().is_empty(),
                    "Folders exact no-op candidate",
                )?;
                authorize_entry(&before.state, &original.command.principal, &change, false)?;
                return Ok(None);
            }
            let crate::ProjectCommand::ApplySemanticAction { asset, request } =
                &original.command.command
            else {
                return Err(invalid("result-only command profile"));
            };
            let adapter = runtime::adapter(&before.state, *asset, domains)?;
            crate::external_plan::authorize(
                &before.state,
                &original.command.principal,
                "project.domain.edit",
                Some(*asset),
            )?;
            let copy = before
                .state
                .working_copies
                .get(asset)
                .ok_or_else(|| invalid("no-op owner"))?;
            let reducer = copy
                .bytes
                .working_state()
                .ok_or_else(|| invalid("no-op reducer"))?;
            require(
                adapter.supports_noop_action(request),
                "domain did not opt in to no-op proof",
            )?;
            let prepared = reducer
                .prepare_action(*asset, copy.revision, request)?
                .ok_or_else(|| invalid("no-op action unsupported"))?;
            require(
                crate::domain::verified_noop_action(
                    reducer.as_ref(),
                    *asset,
                    copy.revision,
                    request,
                    &prepared,
                )?,
                "disk no-op proof failed",
            )?;
        }
        WalKind::Execute | WalKind::Undo | WalKind::Redo => {
            require(
                frame.from.seq.checked_add(1) == Some(frame.to.seq),
                "mutation cursor step",
            )?;
            let (entry, undo) = match frame.kind {
                WalKind::Execute => {
                    let step = after
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("execute has no new entry"))?;
                    let stored = step
                        .reference_entry()
                        .ok_or_else(|| invalid("execute immutable entry"))?;
                    require(
                        stored.request == terminal.request,
                        "execute creator original request",
                    )?;
                    require(
                        new_redo.is_empty() && !new_undo.is_empty(),
                        "execute stack transition",
                    )?;
                    let retained = &new_undo[..new_undo.len() - 1];
                    require(
                        retained.len() <= old_undo.len()
                            && retained == &old_undo[old_undo.len() - retained.len()..],
                        "execute may only trim oldest undo prefix",
                    )?;
                    (step, false)
                }
                WalKind::Undo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Undo),
                        "undo request kind",
                    )?;
                    let step = before
                        .history
                        .next_undo()
                        .ok_or_else(|| invalid("undo source top"))?;
                    require(
                        !old_undo.is_empty()
                            && new_undo == old_undo[..old_undo.len() - 1]
                            && new_redo.len() == old_redo.len() + 1
                            && new_redo[..old_redo.len()] == old_redo
                            && new_redo.last() == old_undo.last(),
                        "undo moves exact original immutable entry",
                    )?;
                    (step, true)
                }
                WalKind::Redo => {
                    require(
                        matches!(original.command.command, crate::ProjectCommand::Redo),
                        "redo request kind",
                    )?;
                    let step = before
                        .history
                        .next_redo()
                        .ok_or_else(|| invalid("redo source top"))?;
                    require(
                        !old_redo.is_empty()
                            && new_redo == old_redo[..old_redo.len() - 1]
                            && new_undo.len() == old_undo.len() + 1
                            && new_undo[..old_undo.len()] == old_undo
                            && new_undo.last() == old_redo.last(),
                        "redo moves exact original immutable entry",
                    )?;
                    (step, false)
                }
                _ => return Err(invalid("WAL dispatch")),
            };
            require(
                frame.entry.as_ref() == entry.reference_entry().map(|e| &e.reference),
                "WAL exact entry/move reference",
            )?;
            let effect = &entry
                .reference_entry()
                .ok_or_else(|| invalid("entry source proof"))?
                .effect;
            authorize_entry(&before.state, &original.command.principal, entry, undo)?;
            if let Effect::Folders {
                before_catalog,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    crate::history::reference_asset_paths::same_paths(
                        before.catalog_value.as_ref(),
                        &original_paths,
                    ) && (!matches!(frame.kind, WalKind::Execute)
                        || *before_catalog == before.root.catalog),
                    "Folders WAL original raw source and path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.folders == *source
                        && after.root.folders.as_ref() == Some(target)
                        && after.root.selected_folders.is_some()
                        && before.selected_folders == after.selected_folders
                        && before.root.selected_asset_catalog == after.root.selected_asset_catalog
                        && before.root.catalog == after.root.catalog
                        && before.root.settings == after.root.settings
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Folders WAL exact endpoints and unchanged metadata/owner selections",
                )?;
                // 只有首个目录命令可以把旧 seed 物化为显式根。
                require(
                    before.root.selected_folders == after.root.selected_folders
                        || (before.root.folders.is_none()
                            && before.root.selected_folders.is_none()
                            && matches!(frame.kind, WalKind::Execute)
                            && after.root.selected_folders.as_ref()
                                == Some(&before.selected_folders)),
                    "Folders WAL exact selected root shape",
                )?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(
                    project,
                    Role::Diff,
                    &expected,
                    &terminal.actual_diff,
                    b,
                )?;
                return Ok(None);
            }
            if let Effect::AssetPaths {
                before_catalog,
                after_catalog,
                before_folders,
                ..
            } = effect
            {
                require(
                    before.folders == *before_folders
                        && (!matches!(frame.kind, WalKind::Execute)
                            || *before_catalog == before.root.catalog),
                    "AssetPaths WAL original raw source/folder context",
                )?;
                let (source_ref, target_ref) = if undo {
                    (after_catalog, before_catalog)
                } else {
                    (before_catalog, after_catalog)
                };
                let source_paths: db::ResourceCatalog =
                    codec::read(storage, source_ref, project, Role::Catalog, b).await?;
                let target_paths: db::ResourceCatalog =
                    codec::read(storage, target_ref, project, Role::Catalog, b).await?;
                require(
                    crate::history::reference_asset_paths::same_paths(
                        before.catalog_value.as_ref(),
                        &source_paths,
                    ) && crate::history::reference_asset_paths::same_paths(
                        after.catalog_value.as_ref(),
                        &target_paths,
                    ) && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images)
                        && before.root.settings == after.root.settings
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && before.root.folders == after.root.folders
                        && before.root.selected_folders == after.root.selected_folders
                        && before.state.folders == after.state.folders
                        && before.state.tombstones == after.state.tombstones
                        && after.root.selected_asset_catalog.is_some()
                        && ((before.root.selected_asset_catalog
                            == after.root.selected_asset_catalog)
                            || (before.root.selected_asset_catalog.is_none()
                                && matches!(frame.kind, WalKind::Execute)
                                && after.root.selected_asset_catalog.as_ref()
                                    == Some(&before.root.catalog))),
                    "AssetPaths WAL exact endpoints/unchanged owner and selection",
                )?;
                let expected_catalog =
                    crate::history::reference_asset_paths::project_catalog_paths(
                        before.catalog_value.as_ref(),
                        &target_paths,
                        b,
                    )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    expected_catalog.as_ref(),
                    &after.root.catalog,
                    b,
                )?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(
                    project,
                    Role::Diff,
                    &expected,
                    &terminal.actual_diff,
                    b,
                )?;
                return Ok(None);
            }
            if let Effect::Settings {
                before_catalog,
                before_folders,
                before: old,
                after: new,
                ..
            } = effect
            {
                let original_paths: db::ResourceCatalog =
                    codec::read(storage, before_catalog, project, Role::Catalog, b).await?;
                require(
                    before.folders == *before_folders
                        && crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &original_paths,
                        )
                        && (!matches!(frame.kind, WalKind::Execute)
                            || *before_catalog == before.root.catalog),
                    "Settings WAL original raw source/folder/path context",
                )?;
                let (source, target) = if undo { (new, old) } else { (old, new) };
                require(
                    before.root.settings == *source
                        && after.root.settings == *target
                        && after.root.selected_settings.is_some()
                        && selected_settings(&before.root) == selected_settings(&after.root)
                        && before.root.folders == after.root.folders
                        && before.root.selected_folders == after.root.selected_folders
                        && before.root.selected_asset_catalog == after.root.selected_asset_catalog
                        && before.state.folders == after.state.folders
                        && before.state.tombstones == after.state.tombstones
                        && same_index(&before.root.author, &after.root.author)
                        && same_index(&before.root.saved, &after.root.saved)
                        && same_index(&before.root.images, &after.root.images),
                    "Settings WAL exact endpoints and unchanged owner selections",
                )?;
                // UndoSave reifies logical pins only in state. The immutable
                // Settings effect and WAL Catalog retain the exact raw pins;
                // apply metadata over the verified raw source, never over the
                // interpreted logical Catalog or an older effect endpoint.
                let candidate = crate::history::reference_settings::project_catalog_metadata(
                    before.catalog_value.as_ref(),
                    &after.state,
                    b,
                )?;
                codec::expected_reference(
                    project,
                    Role::Catalog,
                    candidate.as_ref(),
                    &after.root.catalog,
                    b,
                )?;
                let expected = if undo {
                    entry.reverse_changes()
                } else {
                    entry.forward_changes()
                };
                codec::expected_reference(
                    project,
                    Role::Diff,
                    &expected,
                    &terminal.actual_diff,
                    b,
                )?;
                return Ok(None);
            }
            require(
                before.root.catalog == after.root.catalog
                    && before.root.settings == after.root.settings,
                "non-Settings ordinary WAL cannot change project metadata",
            )?;
            require(
                before.root.folders == after.root.folders
                    && before.state.folders == after.state.folders
                    && before.state.tombstones == after.state.tombstones,
                "non-Folders ordinary WAL changed author active/trash directories",
            )?;
            if let Effect::SavedSelection {
                owners: selected,
                settings: settings_edge,
                folders: folders_edge,
                asset_paths: paths_edge,
                ..
            } = effect
            {
                require(
                    !matches!(frame.kind, WalKind::Execute),
                    "Saved checkpoint is created by Save, never an author Execute",
                )?;
                require(
                    same_index(&before.root.images, &after.root.images)
                        && same_index(&before.root.author, &after.root.author),
                    "Saved replay changed author images",
                )?;
                let mut expected = Vec::new();
                for edge in selected {
                    let target = if undo { &edge.before } else { &edge.after };
                    require(
                        before.owners.get(&edge.owner).is_some_and(|v| {
                            v.image == edge.after.image && v.revision == edge.after.author_revision
                        }) && after.owners.get(&edge.owner).is_some_and(|v| {
                            v.image == edge.after.image && v.revision == edge.after.author_revision
                        }),
                        "Saved replay frozen author endpoint",
                    )?;
                    let selected = after
                        .selections
                        .get(&edge.owner)
                        .ok_or_else(|| invalid("Saved replay target absent"))?;
                    require(
                        selected.owner == target.owner
                            && selected.image == target.image
                            && selected.author_revision == target.author_revision
                            && selected.revision == target.revision
                            && selected.updated_at == target.updated_at,
                        "Saved replay exact K interpretation",
                    )?;
                    let old = before.state.catalog.assets[&edge.owner].current_revision;
                    if old != Some(target.revision) {
                        expected.push(crate::ProjectChange::AssetRevisionChanged {
                            asset: edge.owner,
                            before: old,
                            after: Some(target.revision),
                        });
                    }
                    let dirty = after.owners[&edge.owner].image != target.image;
                    if before.state.working_copies[&edge.owner].dirty != dirty {
                        expected.push(crate::ProjectChange::WorkingCopyChanged {
                            asset: edge.owner,
                            dirty,
                        });
                    }
                }
                for (owner, old) in &before.selections {
                    if !selected.iter().any(|edge| edge.owner == *owner) {
                        let new = after
                            .selections
                            .get(owner)
                            .ok_or_else(|| invalid("unselected Saved owner removed"))?;
                        require(
                            old.owner == new.owner
                                && old.image == new.image
                                && old.author_revision == new.author_revision
                                && old.revision == new.revision
                                && old.updated_at == new.updated_at,
                            "Saved replay changed unselected metadata",
                        )?;
                    }
                }
                if let Some(edge) = settings_edge {
                    let target = if undo { &edge.before } else { &edge.after };
                    require(
                        before.root.settings == edge.after
                            && after.root.selected_settings.as_ref() == Some(target),
                        "Settings Saved replay exact endpoint/selection",
                    )?;
                    if selected_settings(&before.root) != target {
                        expected.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                            before: selected_settings(&before.root).digest,
                            after: target.digest,
                        });
                    }
                } else {
                    require(
                        selected_settings(&before.root) == selected_settings(&after.root),
                        "owner Saved replay changed Settings selection",
                    )?;
                }
                if let Some(edge) = folders_edge {
                    let target = if undo { &edge.before } else { &edge.after };
                    require(
                        before.folders == edge.after
                            && after.root.selected_folders.as_ref() == Some(target),
                        "Folders Saved replay exact endpoint/selection",
                    )?;
                    if before.selected_folders != *target {
                        expected.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                            before: before.selected_folders.digest,
                            after: target.digest,
                        });
                    }
                } else {
                    require(
                        before.root.selected_folders == after.root.selected_folders,
                        "non-Folders Saved replay changed directory selection",
                    )?;
                }
                if let Some(edge) = paths_edge {
                    let target = if undo { &edge.before } else { &edge.after };
                    let endpoint: db::ResourceCatalog =
                        codec::read(storage, &edge.after, project, Role::Catalog, b).await?;
                    require(
                        crate::history::reference_asset_paths::same_paths(
                            before.catalog_value.as_ref(),
                            &endpoint,
                        ) && after.root.selected_asset_catalog.as_ref() == Some(target),
                        "paths Saved replay exact author endpoint/selection",
                    )?;
                    let old = crate::history::reference_asset_paths::path_token(
                        before.selected_asset_catalog_value.as_ref(),
                        b,
                    )?;
                    let new = crate::history::reference_asset_paths::path_token(
                        after.selected_asset_catalog_value.as_ref(),
                        b,
                    )?;
                    if old != new {
                        expected.push(crate::ProjectChange::AssetPathsSavedSelectionChanged {
                            before: old,
                            after: new,
                        });
                    }
                } else {
                    require(
                        before.root.selected_asset_catalog == after.root.selected_asset_catalog,
                        "non-path Saved replay changed path selection",
                    )?;
                }
                codec::expected_reference(
                    project,
                    Role::Diff,
                    &expected,
                    &terminal.actual_diff,
                    b,
                )?;
                return Ok(None);
            }
            require(
                same_index(&before.root.saved, &after.root.saved)
                    && selected_settings(&before.root) == selected_settings(&after.root)
                    && before.root.selected_folders == after.root.selected_folders
                    && before.root.selected_asset_catalog == after.root.selected_asset_catalog,
                "domain replay changed Saved interpretation",
            )?;
            let Effect::Domain {
                owner,
                before: old_image,
                after: new_image,
                before_revision,
                after_revision,
                ..
            } = effect
            else {
                return Err(invalid("selection replay verifier not installed"));
            };
            let (source, target, source_rev, target_rev) = if undo {
                (new_image, old_image, after_revision, before_revision)
            } else {
                (old_image, new_image, before_revision, after_revision)
            };
            require(
                before
                    .owners
                    .get(owner)
                    .is_some_and(|o| o.image == *source && o.revision == *source_rev)
                    && after
                        .owners
                        .get(owner)
                        .is_some_and(|o| o.image == *target && o.revision == *target_rev),
                "WAL exact semantic endpoints",
            )?;
            for (id, slot) in &before.owners {
                if id != owner {
                    require(
                        after.owners.get(id).is_some_and(|v| same_owner(slot, v)),
                        "WAL changed unrelated owner",
                    )?;
                }
            }
            for required in entry.authorization_requirements(undo) {
                require(
                    before
                        .state
                        .catalog
                        .policies
                        .authorize(cell_permission::AuthorizationRequest::new(
                            &original.command.principal,
                            &required.capability,
                            &required.scope,
                        ))
                        .is_allowed(),
                    "WAL mover authorization",
                )?;
            }
            let mut expected = if undo {
                entry.reverse_changes().to_vec()
            } else {
                entry.forward_changes().to_vec()
            };
            let dirty = *target
                != after
                    .selections
                    .get(owner)
                    .ok_or_else(|| invalid("selection owner"))?
                    .image;
            for c in &mut expected {
                if let crate::ProjectChange::WorkingCopyChanged { asset, dirty: flag } = c {
                    if asset == owner {
                        *flag = dirty;
                    }
                }
            }
            codec::expected_reference(project, Role::Diff, &expected, &terminal.actual_diff, b)?;
            if matches!(frame.kind, WalKind::Execute) {
                b.work(128)?;
                b.stage(128)?;
                b.resident(128)?;
                let key = new_image.to_string();
                let added = after
                    .images
                    .get(&key, b)?
                    .ok_or_else(|| invalid("execute new image missing"))?;
                added.check(project, Role::Image)?;
                results_delta::verify_image_append(&before.images, &after.images, &key, added, b)?;
            } else {
                require(
                    same_index(&before.root.images, &after.root.images),
                    "move changed image representations",
                )?;
            }
        }
        WalKind::Save => return Err(invalid("Save dispatched before ordinary WAL decoder")),
    }
    Ok(None)
}

pub(crate) async fn open<S: AsyncStorage>(
    storage: &S,
    access: crate::ProjectAccessMode,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    fence: Option<PublicationFence>,
) -> Result<Loaded> {
    let mut budget = Budget::cold();
    open_with_budget(storage, access, domains, limits, fence, None, &mut budget).await
}
pub(crate) async fn open_with_budget<S: AsyncStorage>(
    storage: &S,
    access: crate::ProjectAccessMode,
    domains: &[Arc<dyn ProjectDomainAdapter>],
    limits: db::HistoryLimits,
    fence: Option<PublicationFence>,
    expected_head: Option<BlobId>,
    mut b: &mut Budget,
) -> Result<Loaded> {
    use cell_storage::{OperationContext, StorageScheme, VirtualPath};
    let bootstrap_path = VirtualPath::new(StorageScheme::Project, "project.json").map_err(io)?;
    let meta = storage.metadata_async(&bootstrap_path).await.map_err(io)?;
    require(
        !meta.is_directory && meta.len <= CONTROL_BYTES,
        "project bootstrap bytes",
    )?;
    let bytes = storage
        .read_async(
            &bootstrap_path,
            &OperationContext::default().with_budget(CONTROL_BYTES),
        )
        .await
        .map_err(io)?;
    let bootstrap: Bootstrap = decode(&bytes, Role::PublicationPlan, &mut b)?;
    require(
        bootstrap.format == FORMAT && bootstrap.version == VERSION,
        "unsupported project format; no legacy fallback",
    )?;
    let project = bootstrap.project;
    if access == crate::ProjectAccessMode::Writable {
        fence
            .as_ref()
            .ok_or_else(|| invalid("writable open requires owning guard"))?
            .check(project)?;
    }
    let original_head = codec::head_bytes(storage)
        .await?
        .ok_or_else(|| invalid("missing project HEAD"))?;
    if expected_head.is_some_and(|expected| BlobId::for_bytes(&original_head) != expected) {
        return Err(crate::ProjectCommandError::new(
            crate::ProjectErrorCode::RevisionConflict,
            "confirmed creation HEAD changed; no other publication is recovered",
        ));
    }
    let observed: Head = decode(&original_head, Role::PublicationPlan, &mut b)?;
    observed.validate()?;
    require(
        observed.project == project,
        "bootstrap/HEAD project identity",
    )?;
    let restart = if observed.phase == Phase::Intent {
        require(
            access == crate::ProjectAccessMode::Writable,
            "pending publication requires original writer reconciliation",
        )?;
        Some(
            publication::RestartIntent::read(storage, &observed, original_head.clone(), &mut b)
                .await?,
        )
    } else {
        None
    };
    let head = restart
        .as_ref()
        .map_or_else(|| observed.clone(), |r| r.candidate.clone());
    let published: PublishedCommit = codec::read(
        storage,
        &head.root_view.published_commit,
        project,
        Role::PublishedCommit,
        &mut b,
    )
    .await?;
    require(published.publication_generation > 0, "published generation")?;
    let checkpoint: Checkpoint = codec::read(
        storage,
        &head.root_view.checkpoint,
        project,
        Role::Checkpoint,
        &mut b,
    )
    .await?;
    require(
        checkpoint.epoch == head.root_view.wal_epoch
            && checkpoint.covered_sequence == head.root_view.covered_sequence
            && checkpoint.covered_frame_id == head.root_view.covered_frame_id,
        "checkpoint exact HEAD boundary",
    )?;
    let mut current = state(
        storage,
        project,
        &checkpoint.state,
        &head.root_view.published_commit,
        published.publication_generation,
        domains,
        limits,
        &mut b,
    )
    .await?;
    require(
        current.root.expired_result_snapshots_through <= checkpoint.covered_sequence,
        "checkpoint result expiry beyond covered ordinal",
    )?;
    require(
        current
            .result_facts
            .iter()
            .all(|fact| fact.wal_sequence <= checkpoint.covered_sequence),
        "checkpoint result fact beyond covered ordinal",
    )?;
    validate_stack_endpoints(storage, project, &current, &mut b).await?;
    current.coverage = Some(VerifiedCoverage::baseline(
        project,
        checkpoint.state.clone(),
        checkpoint.epoch,
        checkpoint.covered_sequence,
        &current.required,
        &mut b,
    )?);
    if let Some(reference) = &checkpoint.save_proof {
        let frame: WalFrame =
            codec::read(storage, reference, project, Role::WalFrame, &mut b).await?;
        require(
            current.root.expired_result_snapshots_through == frame.sequence
                && frame.sequence <= checkpoint.covered_sequence
                && frame.epoch == checkpoint.epoch
                && frame
                    .save
                    .as_ref()
                    .is_some_and(|v| v.published_commit == head.root_view.published_commit),
            "checkpoint exact latest physical Save proof",
        )?;
        let proof_state = state(
            storage,
            project,
            &frame.state,
            &head.root_view.published_commit,
            published.publication_generation,
            domains,
            limits,
            &mut b,
        )
        .await?;
        // Save proof future 的union布局也会抬高初始冷开的调用栈；
        // 沿原固定容器上限，先在同预算付费，再构造和轮询该验证器。
        let verified_save = boxed_cold_state_future(&mut b, |b| {
            save::verify(
                storage,
                project,
                reference,
                &frame,
                &proof_state,
                domains,
                limits,
                b,
            )
        })?
        .await?;
        require(
            proof_state.root.selected_asset_catalog.is_none()
                || current.root.selected_asset_catalog.is_some(),
            "Save proof cannot erase explicit path selection",
        )?;
        require(
            proof_state.root.selected_settings.is_none()
                || current.root.selected_settings.is_some(),
            "checkpoint cannot erase explicit Settings selection established by Save",
        )?;
        require(
            (proof_state.root.folders.is_none() || current.root.folders.is_some())
                && (proof_state.root.selected_folders.is_none()
                    || current.root.selected_folders.is_some()),
            "checkpoint cannot erase explicit Folders roots established by Save",
        )?;
        current
            .coverage
            .as_mut()
            .ok_or_else(|| invalid("checkpoint coverage missing"))?
            .include_verified(verified_save.refs(), &mut b)?;
        // Ordinary checkpointing changes representation, never an already
        // accepted operation fact. Snapshot expiry does not retire this CID /
        // terminal commitment; a future detail-retirement relation must prove
        // it explicitly instead of trusting an expiry label.
        require(
            current.results.get(&frame.command_id.to_string(), &mut b)? == Some(&frame.terminal),
            "checkpoint changed verified Save terminal commitment",
        )?;
        for (key, original) in proof_state.results.entries(&mut b)? {
            require(
                current.results.get(key, &mut b)? == Some(original),
                "checkpoint changed verified result prefix",
            )?;
        }
        if frame.sequence == checkpoint.covered_sequence {
            require(
                reference.digest
                    == checkpoint
                        .covered_frame_id
                        .ok_or_else(|| invalid("Save covered digest missing"))?
                    && frame.state == checkpoint.state,
                "checkpoint cannot bypass covered Save proof",
            )?;
        }
    } else {
        require(
            published.parent.is_none() && current.root.expired_result_snapshots_through == 0,
            "noninitial publication missing Save proof or unproven result expiry",
        )?;
    }
    require(
        current.root.cursor.session == checkpoint.epoch,
        "checkpoint author epoch",
    )?;
    let mut frames = Vec::new();
    let mut sequence = head.root_view.last_sequence;
    let mut next = head.root_view.wal_tip.clone();
    let mut seen = BTreeSet::new();
    let mut wal_bytes = 0u64;
    let mut wal_ledger = QuotaSet::default();
    while sequence > checkpoint.covered_sequence {
        require(frames.len() < 256, "uncovered WAL frame budget")?;
        let reference = next.take().ok_or_else(|| invalid("WAL prefix truncated"))?;
        require(seen.insert(reference.digest), "WAL digest cycle")?;
        wal_bytes = wal_bytes
            .checked_add(reference.length)
            .ok_or_else(|| budget("WAL bytes overflow"))?;
        require(wal_bytes <= 64 << 20, "uncovered WAL byte budget")?;
        let frame: WalFrame =
            codec::read(storage, &reference, project, Role::WalFrame, &mut b).await?;
        if !matches!(frame.kind, WalKind::Save) {
            require(frame.new_objects.len() <= 512, "WAL new-object fanout")?;
        }
        require(
            frame.sequence == sequence && frame.epoch == checkpoint.epoch,
            "WAL contiguous sequence/epoch",
        )?;
        if sequence == checkpoint.covered_sequence + 1 {
            require(
                frame.previous == checkpoint.covered_frame_id,
                "WAL exact checkpoint digest boundary",
            )?;
        } else {
            let digest = frame
                .previous
                .ok_or_else(|| invalid("WAL previous digest missing"))?;
            let path = crate::publication::resource_object_path(digest).map_err(io)?;
            let meta = storage.metadata_async(&path).await.map_err(io)?;
            require(
                !meta.is_directory && meta.len > 0 && meta.len <= CONTROL_BYTES,
                "previous WAL frame length",
            )?;
            next = Some(ObjectRef {
                role: Role::WalFrame,
                version: VERSION,
                project,
                digest,
                length: meta.len,
            });
        }
        frames.push((reference, frame));
        sequence -= 1;
    }
    frames.reverse();
    let mut state_ref = checkpoint.state.clone();
    let mut declared_cache = ByteVerifiedCache::default();
    for (frame_ref, frame) in &frames {
        require(frame.source == state_ref, "WAL exact source StateRoot")?;
        let prior = match frame.kind {
            WalKind::Execute | WalKind::Undo | WalKind::Redo | WalKind::ResultOnly => {
                Some((&current, frame))
            }
            WalKind::Save => None,
        };
        let mut after = state_with_prior(
            storage,
            project,
            &frame.state,
            &head.root_view.published_commit,
            published.publication_generation,
            domains,
            limits,
            prior,
            &mut b,
        )
        .await?;
        require(
            after.root.expired_result_snapshots_through <= frame.sequence
                && after
                    .result_facts
                    .iter()
                    .all(|fact| fact.wal_sequence <= frame.sequence),
            "WAL result expiry/fact ordinal",
        )?;
        validate_stack_endpoints(storage, project, &after, &mut b).await?;
        let saved_coverage = verify_frame(
            storage, project, frame_ref, frame, &current, &after, domains, &mut b,
        )
        .await?;
        let source = current
            .coverage
            .as_ref()
            .ok_or_else(|| invalid("WAL source coverage missing"))?;
        let observed = match &saved_coverage {
            Some(value) => value.refs().clone(),
            None => source.observed_for(&after.required, &mut b)?,
        };
        let declared = verify_declared(
            storage,
            project,
            &frame.new_objects,
            &observed,
            &mut declared_cache,
            &mut b,
        )
        .await?;
        let coverage = match saved_coverage {
            Some(value) => value,
            None => source.audit_frame(frame_ref, frame, &after.required, &declared, &mut b)?,
        };
        for refs in declared.refs().chunks(1024) {
            wal_ledger = admit_wal_refs(&wal_ledger, project, refs.iter().cloned(), &mut b)?;
        }
        wal_ledger = admit_wal_refs(&wal_ledger, project, [frame_ref.clone()], &mut b)?;
        after.coverage = Some(coverage);
        state_ref = frame.state.clone();
        current = after;
    }
    let physical_catalog: db::ResourceCatalog =
        codec::read(storage, &published.catalog, project, Role::Catalog, &mut b).await?;
    let physical_settings: db::ProjectSettings = codec::read(
        storage,
        &published.settings,
        project,
        Role::Settings,
        &mut b,
    )
    .await?;
    require(
        physical_catalog.project_id == project
            && physical_settings.name == physical_catalog.project_name,
        "published content identity",
    )?;
    let physical_owners = Index::load(storage, &published.owners, project, &mut b).await?;
    require(
        physical_owners.len() == physical_catalog.assets.len() as u64,
        "published owner count",
    )?;
    let physical_entrypoints = physical_settings
        .main
        .map(|id| ("main".into(), id))
        .into_iter()
        .collect();
    let (physical_folders, _) = read_folders(
        storage,
        project,
        published.folders.as_ref(),
        &physical_catalog,
        &mut b,
    )
    .await?;
    let mut physical = ProjectResourceState {
        catalog: physical_catalog,
        folders: physical_folders.folders,
        tombstones: physical_folders.tombstones,
        entrypoints: physical_entrypoints,
        working_copies: BTreeMap::new(),
    };
    physical.validate().map_err(io)?;
    crate::history::reference_folders::reserve_state(&physical, 1, &mut b)?;
    let image_catalog = physical.clone();
    let mut images = Images {
        storage,
        project,
        state: &image_catalog,
        domains,
        index: &current.images,
        resolved: BTreeMap::new(),
        saved: BTreeMap::new(),
        ledger: ObjectBatch::default(),
    };
    let mut physical_selections = BTreeMap::new();
    for (key, reference) in physical_owners.entries(&mut b)? {
        let slot: SavedOwner =
            codec::read(storage, reference, project, Role::SavedOwner, &mut b).await?;
        physical_selections.insert(slot.owner, slot.clone());
        require(
            key == slot.owner.to_string()
                && physical.catalog.assets.get(&slot.owner).is_some_and(|a| {
                    a.current_revision == Some(slot.revision) && a.updated_at == slot.updated_at
                }),
            "published saved owner metadata",
        )?;
        let saved_content = images.saved_content(&slot, &mut b).await?;
        let domain = runtime::adapter(&image_catalog, slot.owner, domains)?;
        physical.working_copies.insert(
            slot.owner,
            crate::ProjectWorkingCopy {
                domain: domain.domain().to_string(),
                revision: slot.author_revision,
                bytes: saved_content.body,
                dirty: false,
            },
        );
    }
    physical.validate().map_err(io)?;
    let receipt_bytes = (current.receipts.len() as u64)
        .checked_mul(std::mem::size_of::<AuthorReceipt>() as u64)
        .ok_or_else(|| budget("final receipt vector overflow"))?;
    b.work(receipt_bytes)?;
    b.stage(receipt_bytes)?;
    b.resident(receipt_bytes)?;
    let mut receipts = Vec::with_capacity(current.receipts.len());
    // 每轮previous State已经释放，最终按原CID字典序唯一move，不隐式深clone。
    for row in current.receipts {
        receipts.push(
            Arc::try_unwrap(row).map_err(|_| invalid("verified author receipt still shared"))?,
        );
    }
    let saved_results = Arc::try_unwrap(current.save_receipts)
        .map_err(|_| invalid("verified Save receipts still shared"))?;
    let confirmed = if let Some(intent) = restart {
        intent
            .finish_restart(
                storage,
                fence
                    .as_ref()
                    .ok_or_else(|| invalid("restart writer guard"))?,
                &state_ref,
            )
            .await?
    } else {
        require(
            codec::head_bytes(storage).await?.as_deref() == Some(original_head.as_slice()),
            "HEAD changed during cold validation",
        )?;
        publication::ConfirmedHead {
            head: head.clone(),
            bytes: Arc::from(original_head),
        }
    };
    let mut projection = history::HistoryProjection::default();
    let mut projection_objects = ObjectBatch::default();
    // Explicit cold projection warms exact process-local node keys. Native and
    // Web use this same bounded walk; subsequent edits reuse unchanged paths.
    let projected_history = projection.project(
        &current.history,
        project,
        head.root_view.published_commit.clone(),
        &mut projection_objects,
        &mut b,
    )?;
    require(
        projected_history == current.root.history,
        "cold history must preserve exact stored sequence shape",
    )?;
    projection.confirm_verified_graph(&projection_objects)?;
    let control_reservation = ControlReservation::for_head(&confirmed, &state_ref, &mut b)?;
    let fact_map_bytes = (current.result_facts.len() as u64)
        .checked_mul(128)
        .ok_or_else(|| budget("final fact map metadata"))?;
    b.work(fact_map_bytes)?;
    b.stage(fact_map_bytes)?;
    b.resident(fact_map_bytes)?;
    let result_facts = current
        .result_facts
        .into_iter()
        .map(|fact| (fact.command_id, fact))
        .collect();
    let runtime = Runtime {
        control_reservation,
        maintenance_requested: false,
        creation_publication: None,
        project,
        head: confirmed,
        fence,
        author: current.author,
        saved: current.saved,
        images: current.images,
        results: current.results,
        result_ledger: current.result_ledger,
        result_fact_ledger: current.result_fact_ledger,
        result_facts,
        history_ledger: current.history_ledger,
        wal_ledger,
        pending_reservations: PendingReservations::default(),
        history_baseline: current.history_baseline,
        saved_results,
        owners: current.owners,
        selections: current.selections,
        physical_selections,
        expired_result_snapshots_through: current.root.expired_result_snapshots_through,
        lane: Arc::new(std::sync::Mutex::new(super::flush::Lane::default())),
        catalog: current.root.catalog.clone(),
        catalog_value: current.catalog_value,
        settings: current.root.settings.clone(),
        selected_settings: selected_settings(&current.root).clone(),
        selected_asset_catalog: current.root.selected_asset_catalog.clone(),
        selected_asset_catalog_ref: current.selected_asset_catalog_ref,
        selected_asset_catalog_value: current.selected_asset_catalog_value,
        folders: current.root.folders.clone(),
        selected_folders: current.root.selected_folders.clone(),
        folders_ref: current.folders,
        selected_folders_ref: current.selected_folders,
        sequence: head.root_view.last_sequence,
        saved_through: current.root.saved_through,
        latest_frame: head.root_view.wal_tip.clone(),
        pending: ObjectBatch::default(),
        pending_count: 0,
        pending_bytes: 0,
        source_history: projection,
        state_root: state_ref,
        unknown: None,
    };
    Ok(Loaded {
        state: current.state,
        published: physical,
        revision: crate::ProjectRevision::new(published.publication_generation),
        settings: current.settings,
        cursor: current.root.cursor,
        saved_through: current.root.saved_through,
        history: current.history,
        runtime,
        receipts,
    })
}

impl<S: AsyncStorage> Images<'_, S> {
    async fn saved_entry(
        &mut self,
        reference: &ObjectRef,
        entry: Entry,
        effect: Effect,
        request: RequestData,
        b: &mut Budget,
    ) -> Result<crate::ProjectChangeSet> {
        use db::ReversibleOperation;
        let RequestData::Save {
            value: original,
            expected,
            history: SavePolicy::Checkpoint,
        } = request
        else {
            return Err(invalid(
                "Saved checkpoint requires original Checkpoint Save request",
            ));
        };
        require(
            !original.dry_run && original.merge_key.is_none() && entry.label == original.label,
            "Saved checkpoint creator flags/label",
        )?;
        let settings_only = matches!(original.command, crate::ProjectCommand::SaveSettings);
        let settings_scope = matches!(
            original.command,
            crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings
        );
        let scope = match original.command {
            crate::ProjectCommand::SaveAll | crate::ProjectCommand::SaveSettings => None,
            crate::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(asset),
            _ => return Err(invalid("Saved checkpoint producer kind")),
        };
        let Effect::SavedSelection {
            owners,
            settings: settings_edge,
            folders: folders_edge,
            asset_paths: paths_edge,
            frozen_owners,
            frozen_saved,
            witness,
        } = &effect
        else {
            return Err(invalid("Saved effect kind"));
        };
        let (witnessed_owners, witnessed_saved, frozen_folders, frozen_selected_folders) =
            save_witness::verify(self.storage, self.project, witness, b).await?;
        require(
            witness.header.cursor == expected
                && frozen_owners.len() == witnessed_owners.len()
                && frozen_saved.len() == witnessed_saved.len()
                && frozen_owners.iter().all(|a| {
                    witnessed_owners
                        .get(&a.owner)
                        .is_some_and(|v| same_owner(a, v))
                })
                && frozen_saved.iter().all(|a| {
                    witnessed_saved
                        .get(&a.owner)
                        .is_some_and(|v| same_saved(a, v))
                }),
            "Saved entry exact N header/owner evidence",
        )?;
        require(
            (!owners.is_empty()
                || settings_edge.is_some()
                || folders_edge.is_some()
                || paths_edge.is_some())
                && owners.len() <= 2
                && frozen_owners.len() <= 2
                && frozen_owners.len() == frozen_saved.len()
                && owners.windows(2).all(|w| w[0].owner < w[1].owner)
                && frozen_owners.windows(2).all(|w| w[0].owner < w[1].owner)
                && frozen_saved.windows(2).all(|w| w[0].owner < w[1].owner),
            "Saved checkpoint complete bounded owner sets",
        )?;
        let frozen: BTreeMap<_, _> = frozen_owners.iter().map(|v| (v.owner, v)).collect();
        let saved: BTreeMap<_, _> = frozen_saved.iter().map(|v| (v.owner, v)).collect();
        require(
            frozen.keys().eq(saved.keys())
                && frozen
                    .keys()
                    .all(|id| self.state.catalog.assets.contains_key(id)),
            "Saved checkpoint frozen owner identities",
        )?;
        if let Some(owner) = scope {
            require(frozen.contains_key(&owner), "Saved scope target missing")?;
        }
        let selected: Vec<_> = frozen_owners
            .iter()
            .filter(|v| !settings_only && scope.is_none_or(|id| id == v.owner))
            .collect();
        let mut requirements = BTreeSet::new();
        crate::external_plan::authorize(self.state, &original.principal, "project.view", None)?;
        for owner in &selected {
            for capability in ["asset.view", "project.domain.commit"] {
                crate::external_plan::authorize(
                    self.state,
                    &original.principal,
                    capability,
                    Some(owner.owner),
                )?;
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    capability,
                    owner.owner,
                ));
            }
        }
        let expected_settings =
            settings_scope && selected_settings(&witness.header) != &witness.header.settings;
        require(
            settings_edge.is_some() == expected_settings,
            "Saved checkpoint exact Settings scope/dirty selection",
        )?;
        if let Some(edge) = settings_edge {
            require(
                edge.before == *selected_settings(&witness.header)
                    && edge.after == witness.header.settings
                    && edge.before != edge.after
                    && witness.header.selected_settings.is_some(),
                "Saved checkpoint frozen Settings endpoints",
            )?;
            crate::external_plan::authorize(
                self.state,
                &original.principal,
                "project.settings.edit",
                None,
            )?;
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.settings.edit",
            ));
            let settings: db::ProjectSettings =
                codec::read(self.storage, &edge.after, self.project, Role::Settings, b).await?;
            if let Some(asset) = settings.main {
                crate::external_plan::authorize(
                    self.state,
                    &original.principal,
                    "asset.view",
                    Some(asset),
                )?;
                requirements.insert(crate::AuthorizationRequirement::asset(
                    &self.state.catalog,
                    "asset.view",
                    asset,
                ));
            }
        }
        let expected_folders = matches!(original.command, crate::ProjectCommand::SaveAll)
            && frozen_folders != frozen_selected_folders;
        require(
            folders_edge.is_some() == expected_folders,
            "Saved checkpoint exact Folders scope/dirty selection",
        )?;
        if let Some(edge) = folders_edge {
            require(
                edge.before == frozen_selected_folders
                    && edge.after == frozen_folders
                    && edge.before != edge.after
                    && witness.header.folders.is_some()
                    && witness.header.selected_folders.is_some(),
                "Saved checkpoint frozen Folders endpoints",
            )?;
            crate::external_plan::authorize(
                self.state,
                &original.principal,
                "project.domain.commit",
                None,
            )?;
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        let frozen_catalog: db::ResourceCatalog = codec::read(
            self.storage,
            &witness.header.catalog,
            self.project,
            Role::Catalog,
            b,
        )
        .await?;
        let frozen_selected_catalog: db::ResourceCatalog = codec::read(
            self.storage,
            selected_asset_catalog(&witness.header),
            self.project,
            Role::Catalog,
            b,
        )
        .await?;
        let expected_paths = matches!(original.command, crate::ProjectCommand::SaveAll)
            && !crate::history::reference_asset_paths::same_paths(
                &frozen_catalog,
                &frozen_selected_catalog,
            );
        require(
            paths_edge.is_some() == expected_paths,
            "Saved checkpoint exact paths scope/dirty selection",
        )?;
        if let Some(edge) = paths_edge {
            require(
                edge.before == *selected_asset_catalog(&witness.header)
                    && edge.after == witness.header.catalog
                    && witness.header.selected_asset_catalog.is_some(),
                "Saved checkpoint frozen path endpoints",
            )?;
            crate::external_plan::authorize(
                self.state,
                &original.principal,
                "project.domain.commit",
                None,
            )?;
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.domain.commit",
            ));
            requirements.insert(crate::AuthorizationRequirement::project(
                &self.state.catalog,
                "project.view",
            ));
        }
        let changed: Vec<_> = selected
            .iter()
            .filter(|v| saved.get(&v.owner).is_some_and(|s| s.image != v.image))
            .map(|v| v.owner)
            .collect();
        require(
            changed == owners.iter().map(|v| v.owner).collect::<Vec<_>>(),
            "Saved checkpoint exact K from original scope",
        )?;
        let binding = save_binding(&original, expected, SavePolicy::Checkpoint, b)?;
        let binding = frozen_save_binding(binding, &witness.source, &changed, b)?;

        let namespace = cell_id::NamespacedIdGenerator::new(self.project.into_raw());
        require(
            entry.logical_id
                == namespace.derive::<db::ChangeSetId>(format!(
                    "reference-save-checkpoint/1/{}/{binding}",
                    original.command_id
                )),
            "Saved checkpoint logical original binding",
        )?;
        for edge in owners {
            let author = frozen
                .get(&edge.owner)
                .ok_or_else(|| invalid("frozen selected author missing"))?;
            let before = saved
                .get(&edge.owner)
                .ok_or_else(|| invalid("frozen selected Saved missing"))?;
            require(
                edge.before.owner == edge.owner
                    && edge.after.owner == edge.owner
                    && edge.before.image == before.image
                    && edge.before.author_revision == before.author_revision
                    && edge.before.revision == before.revision
                    && edge.before.updated_at == before.updated_at
                    && edge.after.image == author.image
                    && edge.after.author_revision == author.revision,
                "Saved checkpoint exact per-owner evidence",
            )?;
            require(
                edge.after.revision
                    == namespace.derive::<db::AssetRevisionId>(format!(
                        "reference-saved-revision/1/{}/{binding}/{}/{}",
                        original.command_id, edge.owner, edge.after.image
                    )),
                "Saved revision original binding",
            )?;
            for slot in [&edge.before, &edge.after] {
                self.saved_content(slot, b).await?;
            }
            let record = self
                .state
                .catalog
                .revisions
                .get(&edge.after.revision)
                .ok_or_else(|| invalid("Saved after record missing"))?;
            let message = match &original.command {
                crate::ProjectCommand::CommitWorkingCopy { message, .. } => message.as_str(),
                _ => original.label.as_str(),
            };
            require(
                record.parent == Some(edge.before.revision)
                    && record.author == original.principal.principal()
                    && record.created_at == edge.after.updated_at
                    && record.message == message,
                "Saved selected metadata producer fields",
            )?;
        }
        let mut forward: Vec<crate::ProjectChange> = owners
            .iter()
            .flat_map(|edge| {
                [
                    crate::ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: Some(edge.before.revision),
                        after: Some(edge.after.revision),
                    },
                    crate::ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: false,
                    },
                ]
            })
            .collect();
        let mut reverse: Vec<crate::ProjectChange> = owners
            .iter()
            .rev()
            .flat_map(|edge| {
                [
                    crate::ProjectChange::AssetRevisionChanged {
                        asset: edge.owner,
                        before: Some(edge.after.revision),
                        after: Some(edge.before.revision),
                    },
                    crate::ProjectChange::WorkingCopyChanged {
                        asset: edge.owner,
                        dirty: edge.after.image != edge.before.image,
                    },
                ]
            })
            .collect();
        if let Some(edge) = settings_edge {
            forward.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::SettingsSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if let Some(edge) = folders_edge {
            forward.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.before.digest,
                after: edge.after.digest,
            });
            reverse.push(crate::ProjectChange::FoldersSavedSelectionChanged {
                before: edge.after.digest,
                after: edge.before.digest,
            });
        }
        if paths_edge.is_some() {
            let before =
                crate::history::reference_asset_paths::path_token(&frozen_selected_catalog, b)?;
            let after = crate::history::reference_asset_paths::path_token(&frozen_catalog, b)?;
            forward.push(crate::ProjectChange::AssetPathsSavedSelectionChanged { before, after });
            reverse.push(crate::ProjectChange::AssetPathsSavedSelectionChanged {
                before: after,
                after: before,
            });
        }
        let requirements: Vec<_> = requirements.into_iter().collect();
        require(
            entry.forward_requirements == requirements
                && entry.reverse_requirements == requirements,
            "Saved exact typed authorization requirements",
        )?;
        let mut change = crate::ProjectChangeSet::from_reference_selection(
            entry.logical_id,
            &entry.label,
            owners.iter().map(|v| v.owner).collect(),
            forward,
            reverse,
            requirements,
        );
        require(
            change.estimated_bytes() as u64 == entry.charge,
            "Saved checkpoint verified charge",
        )?;
        let producer = crate::entry_origin::EntryProducer::from_validated_request(
            self.project,
            &original,
            crate::entry_origin::ProducerKind::ExplicitSaveCheckpoint,
            Some(expected.into()),
        );
        change = change.with_fresh_entry_producer(producer)?;
        let Origin::Single { request } = &entry.origin else {
            return Err(invalid("Saved original request reference"));
        };
        let path_catalogs = paths_edge.as_ref().map(|edge| {
            (
                (edge.before.clone(), Arc::new(frozen_selected_catalog)),
                (edge.after.clone(), Arc::new(frozen_catalog)),
            )
        });
        let change = change.with_reference_entry(history::StoredEntry {
            reference: reference.clone(),
            effect,
            request: request.clone(),
        });
        if let Some((before, after)) = path_catalogs {
            change.with_asset_path_catalogs(before, after, b)
        } else {
            Ok(change)
        }
    }
}
