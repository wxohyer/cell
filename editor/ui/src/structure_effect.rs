//! 普通 UI 结构编辑：复用原 reducer 的有界、可逆、精确作者前后像。
use super::*;
use cell_project::ProjectDomainAdapter;
use serde::{Deserialize, Serialize};

pub const UI_STRUCTURE_EFFECT_SCHEMA: &str = "cell.ui.structure_effect";
pub(crate) const UI_STRUCTURE_NOOP_SCHEMA: &str = "cell.ui.structure_noop";
pub const MAX_STRUCTURE_EFFECT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_STRUCTURE_DIFF_BYTES: usize = 8 * 1024 * 1024;
const MAX_NOOP_REQUEST_BYTES: usize = 256 * 1024;

pub(super) struct StructureNoopWitness {
    asset: AssetId,
    revision: u64,
    request: Vec<u8>,
    proof: serde_json::Value,
}

fn bounded_request(request: &SemanticActionRequest) -> Result<Vec<u8>, ProjectCommandError> {
    struct Buffer(Vec<u8>);
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_NOOP_REQUEST_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("UI no-op request budget"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut output = Buffer(Vec::new());
    serde_json::to_writer(&mut output, request)
        .map_err(|_| budget("UI no-op request exceeds 256 KiB"))?;
    Ok(output.0)
}

pub(crate) fn is_structure_operation(operation: &str) -> bool {
    matches!(
        operation,
        "ui.widget_create"
            | "ui.widget_replace_content"
            | "ui.widget_delete"
            | "ui.widget_reparent"
            | "ui.widget_reorder"
            | "ui.layout_set"
    )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StructureEffect {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    request: SemanticActionRequest,
    before: String,
    after: String,
}

fn decode(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<StructureEffect, ProjectCommandError> {
    if serde_json::to_vec(value).map_err(invalid)?.len() > MAX_STRUCTURE_EFFECT_BYTES {
        return Err(budget("UI structure effect exceeds 4 MiB"));
    }
    let effect: StructureEffect = serde_json::from_value(value.clone()).map_err(invalid)?;
    if effect.schema_id != UI_STRUCTURE_EFFECT_SCHEMA
        || effect.schema_version != 1
        || effect.asset != asset
        || !is_structure_operation(effect.request.operation.as_str())
        || effect.request.expected_revision.is_none()
        || effect.request.dry_run
    {
        return Err(invalid("UI structure effect identity or operation differs"));
    }
    let adapter = crate::UiProjectAdapter::new();
    for bytes in [effect.before.as_bytes(), effect.after.as_bytes()] {
        if adapter.canonical_image_bytes(asset, bytes)? != bytes {
            return Err(invalid("UI structure image is not canonical"));
        }
    }
    // 不以任意前后正文作为合法修改证明；始终执行同一个正式 reducer。
    let applied = adapter.apply_action(
        asset,
        effect.before.as_bytes(),
        effect.request.expected_revision.expect("checked revision"),
        &effect.request,
    )?;
    if applied.bytes != effect.after.as_bytes() {
        return Err(invalid(
            "UI structure after image differs from its original request",
        ));
    }
    if serde_json::to_vec(&(&applied.diff, &applied.reverse_diff))
        .map_err(invalid)?
        .len()
        > MAX_STRUCTURE_DIFF_BYTES
    {
        return Err(budget("UI structure paired Diff exceeds 8 MiB"));
    }
    Ok(effect)
}

pub(super) fn validate_persisted(
    asset: AssetId,
    value: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    let effect = decode(asset, value)?;
    if effect.before == effect.after {
        return Err(invalid(
            "unchanged UI structure cannot enter persistent history",
        ));
    }
    Ok(())
}

impl UiOwningWorking {
    pub(super) fn prepare_structure(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !is_structure_operation(request.operation.as_str()) {
            return Ok(None);
        }
        if asset != self.asset || request.dry_run {
            return Err(invalid(
                "UI structure requires exact owner and non-dry request",
            ));
        }
        if request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                cell_project::ProjectErrorCode::RevisionConflict,
                "UI structure requires exact author revision",
            ));
        }
        let before = self.encode();
        let adapter = crate::UiProjectAdapter::new();
        let applied = adapter.apply_action(asset, &before, revision, request)?;
        let effect = StructureEffect {
            schema_id: UI_STRUCTURE_EFFECT_SCHEMA.into(),
            schema_version: 1,
            asset,
            request: request.clone(),
            before: String::from_utf8(before).map_err(invalid)?,
            after: String::from_utf8(applied.bytes).map_err(invalid)?,
        };
        let value = serde_json::to_value(&effect).map_err(invalid)?;
        decode(asset, &value)?;
        if effect.before == effect.after {
            if !applied.diff.changes.is_empty() || !applied.reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged UI structure has nonempty Diff"));
            }
            let proof = serde_json::json!({
                "schema_id": UI_STRUCTURE_NOOP_SCHEMA, "schema_version": 1,
                "asset": asset, "revision": revision, "request_id": request.request_id,
                "target": request.target,
            });
            *self
                .structure_noop
                .lock()
                .map_err(|_| invalid("UI no-op witness unavailable"))? =
                Some(StructureNoopWitness {
                    asset,
                    revision,
                    request: bounded_request(request)?,
                    proof: proof.clone(),
                });
            return Ok(Some(ProjectDomainDeltaResult {
                delta: proof,
                diff: applied.diff,
                reverse_diff: applied.reverse_diff,
            }));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(effect).map_err(invalid)?,
            diff: applied.diff,
            reverse_diff: applied.reverse_diff,
        }))
    }

    pub(super) fn check_structure_noop(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if asset != self.asset
            || request.expected_revision != Some(revision)
            || request.dry_run
            || !prepared.diff.changes.is_empty()
            || !prepared.reverse_diff.changes.is_empty()
        {
            return Ok(false);
        }
        let witness = self
            .structure_noop
            .lock()
            .map_err(|_| invalid("UI no-op witness unavailable"))?;
        let Some(witness) = witness.as_ref() else {
            return Ok(false);
        };
        // 只比较私有已验证证明与小请求；这里禁止重编码作者正文或重跑 reducer。
        Ok(witness.asset == asset
            && witness.revision == revision
            && witness.request == bounded_request(request)?
            && witness.proof == prepared.delta)
    }

    pub(super) fn transition_structure(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let effect = decode(self.asset, value)?;
        if effect.before == effect.after {
            return Err(invalid("UI structure no-op cannot be replayed"));
        }
        let (before, after) = if reverse {
            (&effect.after, &effect.before)
        } else {
            (&effect.before, &effect.after)
        };
        if self.encode() != before.as_bytes() {
            return Err(invalid("UI structure previous owning image differs"));
        }
        let adapter = crate::UiProjectAdapter::new();
        let document = adapter.decode_layout(after.as_bytes())?;
        let references = adapter.referenced_assets(after.as_bytes())?;
        Self::open(self.asset, after.as_bytes(), document, references)
    }
}

#[cfg(test)]
#[path = "structure_effect_tests.rs"]
mod tests;
