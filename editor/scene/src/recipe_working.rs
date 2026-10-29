//! 普通配方的有界 owning root；Project 仍独占作者事务、历史和保存。
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(super) const SCHEMA: &str = "cell.render_recipe.working";
const DELTA_SCHEMA: &str = "cell.render_recipe.edit";
const NOOP_SCHEMA: &str = "cell.render_recipe.noop";
pub(super) const OPERATIONS: &[&str] = &[
    "render_recipe.camera_set",
    "render_recipe.settings_set",
    "render_recipe.environment_set",
    "render_recipe.definition_set",
];
pub(super) const MAX_DELTA: usize = 1024 * 1024;
pub(super) const MAX_DIFF: usize = 2 * 1024 * 1024;

#[derive(Clone)]
struct Working {
    asset: AssetId,
    document: RenderRecipeAsset,
    bytes: Arc<[u8]>,
    references: Vec<ProjectDomainAssetReference>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delta {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    request: SemanticActionRequest,
    before: String,
    after: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Noop {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    request: SemanticActionRequest,
}

fn bounded_json<T: Serialize>(value: &T, limit: usize) -> Result<(), ProjectCommandError> {
    struct Count {
        used: usize,
        limit: usize,
    }
    impl std::io::Write for Count {
        fn write(&mut self, value: &[u8]) -> std::io::Result<usize> {
            self.used = self
                .used
                .checked_add(value.len())
                .filter(|v| *v <= self.limit)
                .ok_or_else(|| std::io::Error::other("recipe delta budget"))?;
            Ok(value.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Count { used: 0, limit }, value).map_err(|_| {
        ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "render recipe persistent delta/Diff budget exceeded",
        )
    })
}

fn request_scope(
    asset: AssetId,
    request: &SemanticActionRequest,
) -> Result<u64, ProjectCommandError> {
    if request.target != actions::root_ref(asset) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "recipe delta owner/target differs",
        ));
    }
    if !OPERATIONS.contains(&request.operation.as_str()) || request.dry_run {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "recipe action has no ordinary persistent producer",
        ));
    }
    validate_domain_request(&actions::schema(), request)?;
    request
        .expected_revision
        .ok_or_else(|| invalid("recipe delta requires original author revision"))
}

fn canonical(bytes: &[u8]) -> Result<(RenderRecipeAsset, Vec<u8>), ProjectCommandError> {
    let document = RenderRecipeAsset::decode(bytes).map_err(recipe_error)?;
    let canonical = document.encode().map_err(recipe_error)?;
    Ok((document, canonical))
}

impl Delta {
    fn validate(&self, asset: AssetId) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        bounded_json(self, MAX_DELTA)?;
        if self.schema_id != DELTA_SCHEMA || self.schema_version != 1 || self.asset != asset {
            return Err(invalid("recipe persistent delta schema/owner differs"));
        }
        let revision = request_scope(asset, &self.request)?;
        let (before, before_bytes) = canonical(self.before.as_bytes())?;
        let (after, after_bytes) = canonical(self.after.as_bytes())?;
        if before_bytes != self.before.as_bytes() || after_bytes != self.after.as_bytes() {
            return Err(invalid("recipe delta requires canonical complete images"));
        }
        if before.references() != after.references() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::Unsupported,
                "ordinary recipe edit cannot change asset dependencies",
            ));
        }
        // 冷准入、正向与 Undo 均执行同一个完整领域 reducer，不能只接受任意前后字节。
        let applied = actions::apply(asset, &before_bytes, revision, &self.request)?;
        if applied.bytes != after_bytes {
            return Err(invalid("recipe delta differs from formal reducer"));
        }
        bounded_json(&(&applied.diff, &applied.reverse_diff), MAX_DIFF)?;
        Ok(applied)
    }
}

pub(super) fn validate_persisted(
    asset: AssetId,
    schema: &str,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if schema != SCHEMA {
        return Err(invalid("recipe working schema differs"));
    }
    bounded_json(value, MAX_DELTA)?;
    let delta: Delta = serde_json::from_value(value.clone()).map_err(invalid)?;
    delta.validate(asset).map(|_| ())
}

pub(super) fn open(
    asset: AssetId,
    bytes: &[u8],
) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
    let (document, bytes) = canonical(bytes)?;
    Ok(Arc::new(Working {
        asset,
        references: refs(&document),
        document,
        bytes: bytes.into(),
    }))
}

impl Working {
    fn check_request(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        if asset != self.asset {
            return Err(invalid("recipe working owner differs"));
        }
        if request_scope(asset, request)? != revision {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "recipe working author revision changed",
            ));
        }
        Ok(())
    }
    fn noop(&self, request: &SemanticActionRequest) -> Noop {
        Noop {
            schema_id: NOOP_SCHEMA.into(),
            schema_version: 1,
            asset: self.asset,
            request: request.clone(),
        }
    }
}

impl ProjectDomainWorkingState for Working {
    fn schema(&self) -> &str {
        SCHEMA
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes.to_vec()
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !OPERATIONS.contains(&request.operation.as_str()) {
            return Ok(None);
        }
        self.check_request(asset, revision, request)?;
        let candidate = actions::candidate_from_document(asset, &self.document, request)?;
        // 旧完整 Adapter 仍处理引用变更；Reference 不会把 None 当作通配的全文写入。
        if candidate.references() != self.document.references() {
            return Ok(None);
        }
        if actions::same_author_candidate(&candidate, &self.document) {
            return Ok(Some(ProjectDomainDeltaResult {
                delta: serde_json::to_value(self.noop(request)).map_err(invalid)?,
                diff: SemanticDiff::default(),
                reverse_diff: SemanticDiff::default(),
            }));
        }
        let applied = actions::apply(asset, &self.bytes, revision, request)?;
        let delta = Delta {
            schema_id: DELTA_SCHEMA.into(),
            schema_version: 1,
            asset,
            request: request.clone(),
            before: std::str::from_utf8(&self.bytes).map_err(invalid)?.into(),
            after: std::str::from_utf8(&applied.bytes).map_err(invalid)?.into(),
        };
        delta.validate(asset)?;
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(delta).map_err(invalid)?,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        }))
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        self.check_request(asset, revision, request)?;
        let candidate = actions::candidate_from_document(asset, &self.document, request)?;
        bounded_json(&prepared.delta, MAX_DELTA)?;
        if !prepared.diff.changes.is_empty()
            || !prepared.reverse_diff.changes.is_empty()
            || prepared.delta != serde_json::to_value(self.noop(request)).map_err(invalid)?
        {
            return Ok(false);
        }
        // 只验证有界参数和已解码 typed root；这里不调用正文 codec。
        Ok(actions::same_author_candidate(&candidate, &self.document))
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        bounded_json(value, MAX_DELTA)?;
        let delta: Delta = serde_json::from_value(value.clone()).map_err(invalid)?;
        delta.validate(self.asset)?;
        let (before, after) = if reverse {
            (&delta.after, &delta.before)
        } else {
            (&delta.before, &delta.after)
        };
        if self.bytes.as_ref() != before.as_bytes() {
            return Err(invalid("recipe delta exact previous image differs"));
        }
        open(self.asset, after.as_bytes())
    }
}

#[cfg(test)]
#[path = "recipe_working_tests.rs"]
mod tests;
