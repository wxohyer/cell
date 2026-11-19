//! Preparation for a single atomic domain extraction. Source saved bytes stay
//! unchanged; the new artifact and confirmed source are one reversible candidate.
use super::*;
use cell_storage::OperationContext;
use db::{
    AssetId, AssetRecord, AssetRevision, AssetRevisionId, BlobId, BlobReference, ChangeSetId,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_IMAGE: usize = 32 * 1024 * 1024;
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) async fn prepare_domain_extraction(
        &self,
        request: &ProjectCommandRequest,
        ids: &mut G,
    ) -> Result<ProjectChangeSet, ProjectCommandError> {
        let ProjectCommand::ExtractDomainArtifact {
            asset,
            request: action,
            destination,
            name,
            pin_new_reference,
        } = &request.command
        else {
            return Err(invalid("expected domain extraction command"));
        };
        if request.merge_key.is_some() || action.dry_run {
            return Err(invalid(
                "extraction does not merge history or execute dry runs",
            ));
        }
        self.authorize_requirement(
            &request.principal,
            &crate::AuthorizationRequirement::asset(
                &self.state.catalog,
                "project.domain.edit",
                *asset,
            ),
        )?;
        self.authorize_requirement(
            &request.principal,
            &crate::AuthorizationRequirement::asset(&self.state.catalog, "asset.view", *asset),
        )?;
        self.authorize(&request.principal, "project.resource.create")?;
        let path = crate::transaction::child_path(&self.state, destination, name)?;
        if !self.state.path_is_available(&path) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PathConflict,
                "extraction artifact path already exists",
            ));
        }
        let adapter = self.adapter_for(*asset)?;
        let current = crate::domain_query::read_document_with_context(
            &self.storage,
            &self.state,
            &request.principal,
            &self.domain_adapters,
            *asset,
            &OperationContext::default().with_budget(MAX_IMAGE as u64),
            self.reference_runtime().map(|runtime| &runtime.head.head),
        )
        .await?;
        if action.expected_revision != Some(current.revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "extraction requires the original complete source author revision",
            ));
        }
        let saved = if let Some(revision) = self.state.catalog.current_revision(*asset) {
            let content: Vec<_> = revision
                .blobs
                .iter()
                .filter(|blob| blob.role == "content")
                .collect();
            if content.len() != 1 || revision.blobs.len() != 1 || content[0].len > MAX_IMAGE as u64
            {
                return Err(invalid(
                    "extraction source must have one bounded author content image",
                ));
            }
            let blob = content[0];
            let bytes = crate::domain_relations::read_object(
                &self.storage,
                blob.blob,
                blob.len,
                &OperationContext::default().with_budget(MAX_IMAGE as u64),
            )
            .await?;
            Some(bytes)
        } else {
            None
        };
        let new_asset: AssetId = ids.generate();
        let new_revision: AssetRevisionId = ids.generate();
        let context = crate::ProjectDomainExtractionContext {
            project: self.state.catalog.project_id,
            owner: *asset,
            new_asset,
            new_revision,
            expected_project_revision: request.expected_revision,
            expected_owner_revision: current.revision,
            pin_new_reference: *pin_new_reference,
        };
        let descriptors = crate::domain_relations::resolve_action_sources(
            &self.storage,
            &self.state,
            &request.principal,
            &self.domain_adapters,
            crate::domain_relations::DomainSourceDocument {
                adapter: adapter.as_ref(),
                asset: *asset,
                bytes: &current.bytes,
            },
            action,
            &OperationContext::default().with_budget(64 * 1024 * 1024),
        )
        .await?;
        let result = adapter.prepare_extraction(
            &context,
            crate::ProjectDomainExtractionInput {
                current: &current.bytes,
                saved: saved.as_deref(),
                request: action,
            },
            &descriptors,
        )?;
        if result.artifact.asset != new_asset || result.owner_saved.as_deref() != saved.as_deref() {
            return Err(invalid(
                "extraction changed allocated artifact identity or saved source baseline",
            ));
        }
        if result.owner_current == *current.bytes
            || result.owner_current.len() > MAX_IMAGE
            || result.artifact.current.len() > MAX_IMAGE
        {
            return Err(invalid(
                "extraction needs a changed source and bounded images",
            ));
        }
        // This operation publishes the selected definition as the new artifact's
        // initial immutable version. It cannot smuggle a divergent saved mirror.
        if result.artifact.saved.as_ref() != Some(&result.artifact.current) {
            return Err(invalid(
                "new extraction artifact must initially publish its exact confirmed image",
            ));
        }
        let target_adapter = self
            .domain_adapters
            .iter()
            .find(|a| {
                a.supports(&result.artifact.kind) && a.domain().as_str() == result.artifact.domain
            })
            .ok_or_else(|| invalid("artifact domain/kind has no exact registered adapter"))?;
        target_adapter
            .validate_content_only_commit(&result.artifact.kind, &result.artifact.current)?;
        adapter.validate_content_only_commit(
            &self.state.catalog.assets[asset].kind,
            &result.owner_current,
        )?;
        let owner_references = adapter.referenced_assets(&result.owner_current)?;
        if result.references.len() > 16_384
            || result.semantic_mapping.len() > 100_000
            || result
                .references
                .iter()
                .any(|reference| !owner_references.contains(reference))
        {
            return Err(invalid(
                "extraction reference declarations do not match the actual source candidate",
            ));
        }
        for (before, after) in &result.semantic_mapping {
            if before.kind != after.kind
                || !matches!((&before.identity, &after.identity),
                (cell_semantics::SemanticIdentity::DocumentPath { document: old, path: old_path },
                 cell_semantics::SemanticIdentity::DocumentPath { document: new, path: new_path })
                    if *old == asset.into_raw() && *new == new_asset.into_raw() && old_path == new_path)
            {
                return Err(invalid(
                    "extraction mapping must retain declaration identity within the allocated artifact namespace",
                ));
            }
        }
        let next_author_revision = current
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("source author revision exhausted"))?;
        let now = chrono::Utc::now();
        let new_record = AssetRecord {
            id: new_asset,
            kind: result.artifact.kind,
            path,
            display_name: name.clone(),
            tags: BTreeSet::new(),
            current_revision: Some(new_revision),
            created_at: now,
            updated_at: now,
        };
        let hash = BlobId::for_bytes(&result.artifact.current);
        let mut after = self.state.clone();
        after.catalog.assets.insert(new_asset, new_record.clone());
        after.catalog.revisions.insert(
            new_revision,
            AssetRevision {
                id: new_revision,
                asset_id: new_asset,
                parent: None,
                author: request.principal.principal(),
                created_at: now,
                message: request.label.clone(),
                blobs: vec![BlobReference {
                    role: "content".into(),
                    blob: hash,
                    len: result.artifact.current.len() as u64,
                }],
            },
        );
        after.working_copies.insert(
            new_asset,
            crate::ProjectWorkingCopy {
                domain: result.artifact.domain,
                revision: 0,
                bytes: result.artifact.current.clone().into(),
                dirty: false,
            },
        );
        after.working_copies.insert(
            *asset,
            crate::ProjectWorkingCopy {
                domain: current.domain,
                revision: next_author_revision,
                bytes: result.owner_current.into(),
                dirty: true,
            },
        );
        for changed in [*asset, new_asset] {
            let image = &after.working_copies[&changed];
            let active_adapter = self
                .domain_adapters
                .iter()
                .find(|a| {
                    a.domain().as_str() == image.domain
                        && a.supports(&after.catalog.assets[&changed].kind)
                })
                .ok_or_else(|| invalid("extraction candidate lost its domain adapter"))?;
            let references = active_adapter.referenced_assets(&image.bytes)?;
            let role = format!("domain:{}", active_adapter.domain());
            after
                .catalog
                .dependencies
                .retain(|edge| !(edge.source == changed && edge.role == role));
            after
                .catalog
                .dependencies
                .extend(references.into_iter().map(|reference| db::DependencyEdge {
                    source: changed,
                    target: reference.asset,
                    role: role.clone(),
                    pinned_revision: reference.pinned_revision,
                }));
        }
        after.catalog.updated_at = now;
        after
            .validate()
            .map_err(|error| invalid(error.to_string()))?;
        let forward = vec![
            ProjectChange::EntryCreated {
                entry: Box::new(crate::transaction::asset_snapshot(
                    after.catalog.project_id,
                    &new_record,
                )),
            },
            ProjectChange::AssetRevisionChanged {
                asset: new_asset,
                before: None,
                after: Some(new_revision),
            },
            ProjectChange::WorkingCopyChanged {
                asset: new_asset,
                dirty: false,
            },
            ProjectChange::Semantic {
                asset: *asset,
                diff: result.owner_diff,
                before_author_revision: Some(current.revision),
                after_author_revision: Some(next_author_revision),
            },
            ProjectChange::WorkingCopyChanged {
                asset: *asset,
                dirty: true,
            },
        ];
        let reverse = vec![
            ProjectChange::Semantic {
                asset: *asset,
                diff: result.owner_reverse_diff,
                before_author_revision: Some(next_author_revision),
                after_author_revision: Some(current.revision),
            },
            ProjectChange::WorkingCopyChanged {
                asset: *asset,
                dirty: current.dirty,
            },
            ProjectChange::AssetRevisionChanged {
                asset: new_asset,
                before: Some(new_revision),
                after: None,
            },
            ProjectChange::EntryRemoved {
                target: crate::ProjectEntryRef::Asset { id: new_asset },
            },
        ];
        Ok(ProjectChangeSet::from_states(
            ids.generate::<ChangeSetId>(),
            &request.label,
            None,
            &self.state,
            &after,
            forward,
            reverse,
            "project.domain.edit",
            crate::ProjectDependencyImpact {
                affected_assets: vec![*asset, new_asset],
                blocking_dependents: vec![],
            },
        )
        .with_new_objects(BTreeMap::from([(hash, result.artifact.current)]))
        .with_semantic_mapping(result.semantic_mapping)
        .with_source_reads(
            &self.state.catalog,
            descriptors.asset_ids().into_iter().chain([*asset]),
        )
        .with_additional_requirements(vec![crate::AuthorizationRequirement::project(
            &self.state.catalog,
            "project.resource.create",
        )]))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "extraction_tests.rs"]
mod tests;
