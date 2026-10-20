//! Authorized metadata enumeration; no author document decoding or working-copy creation.
use super::*;
use db::{AssetId, AssetKind, AssetPath, AssetRevisionId, BlobId, ProjectId};
use serde::{Deserialize, Serialize};
use std::io::Write;

pub const ASSET_QUERY_SCHEMA_VERSION: u32 = 1;
pub const ASSET_QUERY_MAX_BYTES: usize = 2 * 1024 * 1024;
pub const ASSET_QUERY_MAX_LIMIT: u32 = 4096;
pub const ASSET_QUERY_MAX_SCANNED: usize = 100_000;
const MAX_KINDS: usize = 64;
const MAX_CURSOR_BYTES: usize = 1024;
const MAX_POLICY_CHECKS: usize = 4_000_000;
const MAX_POLICY_BYTES: usize = 4 * 1024 * 1024;
const MAX_METADATA_BATCH_ASSETS: usize = 4096;
const MAX_METADATA_BATCH_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectAssetQuery {
    pub schema_version: u32,
    pub project: ProjectId,
    pub expected_revision: Option<ProjectRevision>,
    pub kinds: Vec<AssetKind>,
    pub limit: u32,
    pub cursor: Option<String>,
}
impl ProjectAssetQuery {
    pub fn new(project: ProjectId) -> Self {
        Self {
            schema_version: ASSET_QUERY_SCHEMA_VERSION,
            project,
            expected_revision: None,
            kinds: Vec::new(),
            limit: 256,
            cursor: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorizedAssetEntry {
    pub asset: AssetId,
    pub kind: AssetKind,
    pub display_name: String,
    pub relative_path: AssetPath,
    pub saved_revision: Option<AssetRevisionId>,
}

/// No total, denied count, PolicySet, tombstones, or raw Catalog is disclosed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectAssetPage {
    pub schema_version: u32,
    pub project: ProjectId,
    pub project_revision: ProjectRevision,
    pub assets: Vec<AuthorizedAssetEntry>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    binding: BlobId,
    after: AssetId,
}

fn error(code: ProjectErrorCode, message: &str) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn budget() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "asset query budget exceeded",
    )
}

// Bound before allocation, including JSON escaping of long strings and policy claims.
pub(crate) fn bounded_json<T: Serialize>(
    value: &T,
    maximum: usize,
) -> Result<Vec<u8>, ProjectCommandError> {
    struct Buffer {
        bytes: Vec<u8>,
        maximum: usize,
        exceeded: bool,
    }
    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > self.maximum.saturating_sub(self.bytes.len()) {
                self.exceeded = true;
                return Err(std::io::Error::other("query encoding budget"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut buffer = Buffer {
        bytes: Vec::new(),
        maximum,
        exceeded: false,
    };
    if serde_json::to_writer(&mut buffer, value).is_err() {
        return Err(if buffer.exceeded {
            budget()
        } else {
            error(
                ProjectErrorCode::InvalidRequest,
                "asset query encoding failed",
            )
        });
    }
    Ok(buffer.bytes)
}

impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    /// Local-location metadata needs project.view, not permission to read the
    /// main entrypoint or any unrelated asset. The native provider owns the path.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) async fn authorize_local_location(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        expected_revision: ProjectRevision,
    ) -> Result<(), ProjectCommandError> {
        if project != self.state.catalog.project_id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "local location project mismatch",
            ));
        }
        self.authorize(principal, "project.view")?;
        if expected_revision != self.revision {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "local location revision changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "recover before local location query",
            ));
        }
        let (receipt, _) = self
            .authoritative_receipt(None)
            .await
            .map_err(|e| error(ProjectErrorCode::RevisionConflict, &e.to_string()))?;
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(&self.storage))
            .assert_head_storage_image(receipt.head_storage_image.ok_or_else(|| {
                error(
                    ProjectErrorCode::RevisionConflict,
                    "local location Head image missing",
                )
            })?)
            .await
            .map_err(|e| error(ProjectErrorCode::RevisionConflict, &e.to_string()))?;
        Ok(())
    }

    /// One authoritative catalog validation for the entire exact set. The
    /// final raw Head image check preserves rejection of concurrent publication;
    /// referenced CAS objects retain their existing immutable-object contract.
    pub async fn read_asset_metadata_batch(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<Vec<AuthorizedAssetEntry>, ProjectCommandError> {
        if project != self.state.catalog.project_id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "asset metadata project mismatch",
            ));
        }
        if assets.is_empty() {
            return Err(error(
                ProjectErrorCode::InvalidRequest,
                "asset metadata batch must not be empty",
            ));
        }
        if assets.len() > MAX_METADATA_BATCH_ASSETS {
            return Err(budget());
        }
        let unique: std::collections::BTreeSet<_> = assets.iter().copied().collect();
        if unique.len() != assets.len() {
            return Err(error(
                ProjectErrorCode::InvalidRequest,
                "asset metadata batch contains duplicate identities",
            ));
        }
        if assets
            .len()
            .checked_mul(self.state.catalog.policies.rules().count())
            .is_none_or(|n| n > MAX_POLICY_CHECKS)
        {
            return Err(budget());
        }
        bounded_json(&self.state.catalog.policies, MAX_POLICY_BYTES)?;
        for asset in assets {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(*asset))?;
        }
        if expected_revision != self.revision {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "asset metadata revision changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "recover before asset metadata read",
            ));
        }
        let mut result = Vec::with_capacity(assets.len());
        let mut retained_bytes = 0usize;
        for asset in assets {
            let record = self.state.catalog.assets.get(asset).ok_or_else(|| {
                error(
                    ProjectErrorCode::TargetNotFound,
                    "authorized asset not found",
                )
            })?;
            let kind_len = match &record.kind {
                AssetKind::Custom(name) => name.len(),
                _ => 32,
            };
            let bytes = record
                .display_name
                .len()
                .checked_add(record.path.as_str().len())
                .and_then(|n| n.checked_add(kind_len))
                .ok_or_else(budget)?;
            if bytes > ASSET_QUERY_MAX_BYTES {
                return Err(budget());
            }
            retained_bytes = retained_bytes
                .checked_add(
                    bytes
                        .checked_mul(6)
                        .and_then(|n| n.checked_add(512))
                        .ok_or_else(budget)?,
                )
                .ok_or_else(budget)?;
            if retained_bytes > MAX_METADATA_BATCH_BYTES {
                return Err(budget());
            }
            let entry = AuthorizedAssetEntry {
                asset: *asset,
                kind: record.kind.clone(),
                display_name: record.display_name.clone(),
                relative_path: record.path.clone(),
                saved_revision: record.current_revision,
            };
            bounded_json(&entry, ASSET_QUERY_MAX_BYTES)?;
            result.push(entry);
        }
        let (receipt, _) = self.authoritative_receipt(None).await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "asset metadata Head changed",
            )
        })?;
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(&self.storage))
            .assert_head_storage_image(receipt.head_storage_image.ok_or_else(|| {
                error(
                    ProjectErrorCode::RevisionConflict,
                    "asset metadata Head image missing",
                )
            })?)
            .await
            .map_err(|_| {
                error(
                    ProjectErrorCode::RevisionConflict,
                    "asset metadata Head changed",
                )
            })?;
        Ok(result)
    }
    /// Runtime preflight over current Project authority; deliberately no byte/Head I/O.
    pub fn authorize_asset_views(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), crate::ProjectSessionPortError> {
        self.authorize_asset_views_from(principal, project, assets, expected_revision, false, false)
    }

    /// Current-principal/policy project.view plus the same asset authorization as
    /// author views, with existence from this Session's last-published root.
    pub fn authorize_saved_publication_asset_views(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), crate::ProjectSessionPortError> {
        self.authorize_asset_views_from(principal, project, assets, expected_revision, true, true)
    }

    pub(crate) fn authorize_resource_package_asset_views(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
    ) -> Result<(), crate::ProjectSessionPortError> {
        self.authorize_asset_views_from(principal, project, assets, expected_revision, false, true)
    }

    fn authorize_asset_views_from(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        assets: &[AssetId],
        expected_revision: ProjectRevision,
        saved: bool,
        project_view: bool,
    ) -> Result<(), crate::ProjectSessionPortError> {
        use crate::{ProjectSessionErrorCode as Code, ProjectSessionPortError};
        let operation = if saved {
            "authorize saved publication asset views"
        } else if project_view {
            "authorize resource package asset views"
        } else {
            "authorize asset views"
        };
        let fail = |code, message| ProjectSessionPortError::new(code, operation, message);
        if project != self.state.catalog.project_id {
            return Err(fail(
                Code::InvalidTarget,
                "asset authorization project mismatch",
            ));
        }
        if expected_revision != self.revision {
            return Err(fail(
                Code::RevisionConflict,
                "asset authorization project revision changed",
            ));
        }
        if self.recovery_required {
            return Err(fail(
                Code::RecoveryRequired,
                "recover before asset authorization",
            ));
        }
        if assets.is_empty() {
            return Err(fail(
                Code::InvalidRequest,
                "asset authorization requires a nonempty group",
            ));
        }
        if assets.len() > 4096 {
            return Err(fail(
                Code::BudgetExceeded,
                "asset authorization group exceeds 4096 assets",
            ));
        }
        let assets = assets
            .iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>();
        let check_policy_budget = || {
            if assets
                .len()
                .checked_add(usize::from(project_view))
                .and_then(|checks| checks.checked_mul(self.state.catalog.policies.rules().count()))
                .is_none_or(|checks| checks > MAX_POLICY_CHECKS)
            {
                return Err(fail(
                    Code::BudgetExceeded,
                    "asset authorization policy evaluation exceeds budget",
                ));
            }
            Ok(())
        };
        if project_view {
            check_policy_budget()?;
            bounded_json(&self.state.catalog.policies, MAX_POLICY_BYTES).map_err(|error| {
                ProjectSessionPortError::from_command(operation, error.code, error.message)
            })?;
            // Both publication and resource exchange expose Project metadata.
            // Check current policy before disclosing source existence.
            crate::external_plan::authorize(&self.state, principal, "project.view", None).map_err(
                |error| ProjectSessionPortError::from_command(operation, error.code, error.message),
            )?;
        }
        let catalog = if saved {
            &self.saved_publication_state().catalog
        } else {
            &self.state.catalog
        };
        if assets
            .iter()
            .any(|asset| !catalog.assets.contains_key(asset))
        {
            return Err(fail(
                Code::NotFound,
                "asset authorization group contains an unknown or retired asset",
            ));
        }
        if !project_view {
            check_policy_budget()?;
        }
        for asset in assets {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(asset))
                .map_err(|error| {
                    ProjectSessionPortError::from_command(operation, error.code, error.message)
                })?;
        }
        Ok(())
    }
    pub async fn read_asset_metadata(
        &self,
        principal: &PrincipalContext,
        project: ProjectId,
        asset: AssetId,
        expected_revision: ProjectRevision,
    ) -> Result<AuthorizedAssetEntry, ProjectCommandError> {
        if project != self.state.catalog.project_id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "asset metadata project mismatch",
            ));
        }
        crate::external_plan::authorize(&self.state, principal, "asset.view", Some(asset))?;
        if expected_revision != self.revision {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "asset metadata revision changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "recover before asset metadata read",
            ));
        }
        self.authoritative_receipt(None).await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "asset metadata Head changed",
            )
        })?;
        let record = self.state.catalog.assets.get(&asset).ok_or_else(|| {
            error(
                ProjectErrorCode::TargetNotFound,
                "authorized asset not found",
            )
        })?;
        let kind_len = match &record.kind {
            AssetKind::Custom(kind) => kind.len(),
            _ => 32,
        };
        let size = record
            .display_name
            .len()
            .checked_add(record.path.as_str().len())
            .and_then(|n| n.checked_add(kind_len))
            .ok_or_else(budget)?;
        if size > ASSET_QUERY_MAX_BYTES {
            return Err(budget());
        }
        let result = AuthorizedAssetEntry {
            asset,
            kind: record.kind.clone(),
            display_name: record.display_name.clone(),
            relative_path: record.path.clone(),
            saved_revision: record.current_revision,
        };
        bounded_json(&result, ASSET_QUERY_MAX_BYTES)?;
        self.authoritative_receipt(None).await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "asset metadata Head changed",
            )
        })?;
        Ok(result)
    }

    pub async fn query_assets(
        &self,
        principal: &PrincipalContext,
        request: &ProjectAssetQuery,
    ) -> Result<ProjectAssetPage, ProjectCommandError> {
        self.query_assets_in(principal, request, false).await
    }

    /// Saved metadata with current permission filtering; never exposes the trusted Catalog.
    pub async fn query_saved_assets(
        &self,
        principal: &PrincipalContext,
        request: &ProjectAssetQuery,
    ) -> Result<ProjectAssetPage, ProjectCommandError> {
        self.query_assets_in(principal, request, true).await
    }

    async fn query_assets_in(
        &self,
        principal: &PrincipalContext,
        request: &ProjectAssetQuery,
        saved: bool,
    ) -> Result<ProjectAssetPage, ProjectCommandError> {
        if request.schema_version != ASSET_QUERY_SCHEMA_VERSION {
            return Err(error(
                ProjectErrorCode::Unsupported,
                "asset query protocol is unsupported",
            ));
        }
        if request.project != self.state.catalog.project_id {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "asset query project mismatch",
            ));
        }
        if request.limit == 0
            || request.limit > ASSET_QUERY_MAX_LIMIT
            || request.kinds.len() > MAX_KINDS
            || request
                .kinds
                .iter()
                .any(|kind| matches!(kind, AssetKind::Custom(name) if name.len() > 128))
            || request
                .cursor
                .as_ref()
                .is_some_and(|cursor| cursor.len() > MAX_CURSOR_BYTES)
        {
            return Err(budget());
        }
        if request
            .expected_revision
            .is_some_and(|revision| revision != self.revision)
        {
            return Err(error(
                ProjectErrorCode::RevisionConflict,
                "asset query revision changed",
            ));
        }
        if self.recovery_required {
            return Err(error(
                ProjectErrorCode::RecoveryRequired,
                "recover before asset query",
            ));
        }
        self.authoritative_receipt(None).await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "asset query Head changed",
            )
        })?;
        let result = self.asset_page(principal, request, saved)?;
        self.authoritative_receipt(None).await.map_err(|_| {
            error(
                ProjectErrorCode::RevisionConflict,
                "asset query Head changed",
            )
        })?;
        Ok(result)
    }

    fn asset_page(
        &self,
        principal: &PrincipalContext,
        request: &ProjectAssetQuery,
        saved: bool,
    ) -> Result<ProjectAssetPage, ProjectCommandError> {
        let metadata = if saved {
            self.saved_publication_state()
        } else {
            &self.state
        };
        let policy_bytes = bounded_json(&self.state.catalog.policies, MAX_POLICY_BYTES)?;
        let binding = BlobId::for_bytes(&bounded_json(
            &(
                ASSET_QUERY_SCHEMA_VERSION,
                saved,
                request.project,
                self.revision,
                self.last_publication
                    .as_ref()
                    .and_then(|receipt| receipt.paths.get(crate::publication::PROJECT_HEAD_PATH)),
                // A ReadOnly authority is fixed to its verified Head (including
                // a retained author root). Fresh process-local session IDs must
                // not invalidate a page from the same immutable source.
                (self.access_mode != ProjectAccessMode::ReadOnly)
                    .then_some((self.state_epoch, self.edit_session)),
                self.access_mode,
                principal,
                BlobId::for_bytes(&policy_bytes),
                &request.kinds,
                request.limit,
            ),
            16 * 1024,
        )?);
        let after = match &request.cursor {
            None => None,
            Some(value) => {
                let cursor: Cursor = serde_json::from_str(value).map_err(|_| {
                    error(
                        ProjectErrorCode::InvalidRequest,
                        "invalid asset query cursor",
                    )
                })?;
                if cursor.binding != binding {
                    return Err(error(
                        ProjectErrorCode::RevisionConflict,
                        "asset query cursor expired",
                    ));
                }
                Some(cursor.after)
            }
        };
        let mut page = ProjectAssetPage {
            schema_version: ASSET_QUERY_SCHEMA_VERSION,
            project: request.project,
            project_revision: self.revision,
            assets: Vec::new(),
            next_cursor: None,
        };
        let start = after.map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded);
        let mut scanned = 0usize;
        let mut policy_checks = 0usize;
        let rule_count = self.state.catalog.policies.rules().count().max(1);
        let mut bytes = 0usize;
        for (id, record) in metadata
            .catalog
            .assets
            .range((start, std::ops::Bound::Unbounded))
        {
            scanned += 1;
            policy_checks = policy_checks.checked_add(rule_count).ok_or_else(budget)?;
            if scanned > ASSET_QUERY_MAX_SCANNED || policy_checks > MAX_POLICY_CHECKS {
                return Err(budget());
            }
            // Nothing about denied resources enters the result, cursor, total, or error text.
            match crate::external_plan::authorize(&self.state, principal, "asset.view", Some(*id)) {
                Ok(()) => {}
                Err(error) if error.code == ProjectErrorCode::PermissionDenied => continue,
                Err(error) => return Err(error),
            }
            if !request.kinds.is_empty() && !request.kinds.contains(&record.kind) {
                continue;
            }
            if page.assets.len() == request.limit as usize {
                page.next_cursor = Some(cursor(binding, page.assets.last().unwrap().asset)?);
                break;
            }
            // Encode borrowed metadata before cloning it: a malicious huge name is bounded.
            #[derive(Serialize)]
            struct Entry<'a> {
                asset: AssetId,
                kind: &'a AssetKind,
                display_name: &'a str,
                relative_path: &'a AssetPath,
                saved_revision: Option<AssetRevisionId>,
            }
            let size = bounded_json(
                &Entry {
                    asset: *id,
                    kind: &record.kind,
                    display_name: &record.display_name,
                    relative_path: &record.path,
                    saved_revision: record.current_revision,
                },
                ASSET_QUERY_MAX_BYTES,
            )?
            .len();
            if bytes.saturating_add(size + 1) > ASSET_QUERY_MAX_BYTES - 2048 {
                let Some(last) = page.assets.last() else {
                    return Err(budget());
                };
                page.next_cursor = Some(cursor(binding, last.asset)?);
                break;
            }
            bytes += size + 1;
            page.assets.push(AuthorizedAssetEntry {
                asset: *id,
                kind: record.kind.clone(),
                display_name: record.display_name.clone(),
                relative_path: record.path.clone(),
                saved_revision: record.current_revision,
            });
        }
        bounded_json(&page, ASSET_QUERY_MAX_BYTES)?;
        Ok(page)
    }
}
fn cursor(binding: BlobId, after: AssetId) -> Result<String, ProjectCommandError> {
    String::from_utf8(bounded_json(&Cursor { binding, after }, MAX_CURSOR_BYTES)?).map_err(|_| {
        error(
            ProjectErrorCode::InvalidRequest,
            "asset cursor encoding failed",
        )
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "asset_view_authorization_tests.rs"]
mod authorization_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "asset_query_tests.rs"]
mod tests;
