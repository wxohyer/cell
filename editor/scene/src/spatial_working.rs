//! 普通 Scene／Prefab 的有界作者根；不借空 Blueprint 附件承载空间作品。
use super::*;
use cell_project::{ProjectDomainAdapter, ProjectDomainDeltaResult};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
#[cfg(test)]
#[path = "spatial_working_tests.rs"]
mod tests;

pub(crate) const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
const MAX_DELTA_BYTES: usize = 4 * 1024 * 1024;
const MAX_DIFF_BYTES: usize = 8 * 1024 * 1024;
const EFFECT_SCHEMA: &str = "cell.scene.spatial_effect";
const MAX_REQUEST_BYTES: usize = 1024 * 1024;

pub(crate) const SCENE_OPERATIONS: &[&str] = &[
    "scene.entity_create",
    "scene.entity_delete",
    "scene.entities_delete",
    "scene.entity_rename",
    "scene.entity_active_set",
    "scene.entity_reparent",
    "scene.entity_reorder",
    "scene.transform_set",
    "scene.component_add",
    "scene.component_remove",
    "scene.component_property_set",
    "scene.parametric_mesh_create",
    "scene.parametric_mesh_set",
    "scene.curve_create",
    "scene.curve_set",
    "scene.curve_make_editable",
    "scene.curve_closed_set",
    "scene.light_create",
    "scene.light_set",
    "scene.area_light_create",
    "scene.area_light_set",
    "scene.camera_create",
    "scene.camera_add",
    "scene.camera_set",
    "scene.controlled_camera_create",
    "scene.camera_main_set",
    "scene.camera_controller_add",
    "scene.camera_controller_set",
    "scene.camera_controller_replace",
    "scene.camera_controller_remove",
    "scene.section_plane_set",
];
pub(crate) const PREFAB_OPERATIONS: &[&str] = &[
    "prefab.entity_create",
    "prefab.entity_delete",
    "prefab.entities_delete",
    "prefab.entity_rename",
    "prefab.entity_active_set",
    "prefab.entity_reparent",
    "prefab.entity_reorder",
    "prefab.transform_set",
    "prefab.component_add",
    "prefab.component_remove",
    "prefab.component_property_set",
    "prefab.parametric_mesh_create",
    "prefab.parametric_mesh_set",
    "prefab.curve_create",
    "prefab.curve_set",
    "prefab.curve_make_editable",
    "prefab.curve_closed_set",
    "prefab.light_create",
    "prefab.light_set",
    "prefab.area_light_create",
    "prefab.area_light_set",
    "prefab.camera_create",
    "prefab.camera_add",
    "prefab.camera_set",
    "prefab.controlled_camera_create",
    "prefab.camera_controller_add",
    "prefab.camera_controller_set",
    "prefab.camera_controller_replace",
    "prefab.camera_controller_remove",
    "prefab.section_plane_set",
];

pub(crate) fn allowed(prefab: bool, operation: &str) -> bool {
    if prefab {
        PREFAB_OPERATIONS
    } else {
        SCENE_OPERATIONS
    }
    .contains(&operation)
}
fn budget(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, message)
}
fn json_len<T: serde::Serialize>(value: &T) -> Result<usize, ProjectCommandError> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(bytes.len())
                .filter(|n| *n <= MAX_DIFF_BYTES)
                .ok_or_else(|| std::io::Error::other("spatial JSON budget"))?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    // 先计数，拒绝前不分配整个越界 JSON；也用于成对 Diff 的合计检查。
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value)
        .map_err(|_| budget("spatial JSON exceeds bounded serialization budget"))?;
    Ok(count.0)
}
fn bounded_request(request: &SemanticActionRequest) -> Result<Vec<u8>, ProjectCommandError> {
    struct Output(Vec<u8>);
    impl std::io::Write for Output {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let length = self
                .0
                .len()
                .checked_add(bytes.len())
                .filter(|n| *n <= MAX_REQUEST_BYTES)
                .ok_or_else(|| std::io::Error::other("spatial request budget"))?;
            if self.0.capacity() < length {
                let capacity = self
                    .0
                    .capacity()
                    .saturating_mul(2)
                    .max(256)
                    .max(length)
                    .min(MAX_REQUEST_BYTES);
                self.0
                    .try_reserve_exact(capacity - self.0.len())
                    .map_err(std::io::Error::other)?;
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut output = Output(Vec::new());
    serde_json::to_writer(&mut output, request)
        .map_err(|_| budget("spatial request exceeds 1 MiB"))?;
    Ok(output.0)
}
pub(crate) fn canonical(prefab: bool, bytes: &[u8]) -> Result<Vec<u8>, ProjectCommandError> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err(budget("spatial body exceeds 64 MiB"));
    }
    let bytes = if prefab {
        let adapter = crate::PrefabProjectAdapter::new();
        adapter.encode(&adapter.decode(bytes)?)?
    } else {
        let adapter = crate::SceneProjectAdapter::new();
        adapter.encode(&adapter.decode(bytes)?)?
    };
    if bytes.len() > MAX_BODY_BYTES {
        return Err(budget("canonical spatial body exceeds 64 MiB"));
    }
    Ok(bytes)
}
fn references(
    prefab: bool,
    bytes: &[u8],
) -> Result<Vec<cell_project::ProjectDomainAssetReference>, ProjectCommandError> {
    if prefab {
        crate::PrefabProjectAdapter::new().referenced_assets(bytes)
    } else {
        crate::SceneProjectAdapter::new().referenced_assets(bytes)
    }
}
fn apply(
    prefab: bool,
    asset: AssetId,
    before: &[u8],
    request: &SemanticActionRequest,
) -> Result<cell_project::ProjectDomainApplyResult, ProjectCommandError> {
    let revision = request
        .expected_revision
        .ok_or_else(|| invalid("spatial action requires author revision"))?;
    if request.dry_run || !allowed(prefab, request.operation.as_str()) {
        return Err(invalid(
            "spatial action is outside the bounded author profile",
        ));
    }
    if prefab {
        crate::PrefabProjectAdapter::new().apply_action(asset, before, revision, request)
    } else {
        crate::SceneProjectAdapter::new().apply_action(asset, before, revision, request)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SpatialDelta {
    schema_id: String,
    schema_version: u32,
    asset: AssetId,
    prefab: bool,
    request: SemanticActionRequest,
    before: String,
    after: String,
}
impl SpatialDelta {
    fn validate(&self, asset: AssetId, prefab: bool) -> Result<(), ProjectCommandError> {
        if self.schema_id != EFFECT_SCHEMA
            || self.schema_version != 1
            || self.asset != asset
            || self.prefab != prefab
        {
            return Err(invalid("spatial effect schema/owner/kind differs"));
        }
        if self.request.expected_revision.is_none()
            || self.request.dry_run
            || !allowed(prefab, self.request.operation.as_str())
        {
            return Err(invalid(
                "spatial effect request is outside the author profile",
            ));
        }
        if json_len(self)? > MAX_DELTA_BYTES {
            return Err(budget("spatial delta exceeds 4 MiB"));
        }
        if canonical(prefab, self.before.as_bytes())? != self.before.as_bytes()
            || canonical(prefab, self.after.as_bytes())? != self.after.as_bytes()
        {
            return Err(invalid(
                "spatial effect endpoints must be canonical owning documents",
            ));
        }
        // 实际正式 reducer 同时验证完整 Ref、参数与 Prefab 单根规则；冷准入不是任意前后像通行证。
        let replay = apply(prefab, asset, self.before.as_bytes(), &self.request)?;
        if replay.bytes != self.after.as_bytes() {
            return Err(invalid("spatial effect differs from its formal reducer"));
        }
        if references(prefab, self.before.as_bytes())? != references(prefab, self.after.as_bytes())?
        {
            return Err(invalid(
                "spatial effect cannot change resource dependencies",
            ));
        }
        if json_len(&replay.diff)? + json_len(&replay.reverse_diff)? > MAX_DIFF_BYTES {
            return Err(budget("spatial paired Diff exceeds 8 MiB"));
        }
        if self.before == self.after {
            return Err(invalid("unchanged spatial effects cannot enter history"));
        }
        Ok(())
    }
}
pub(crate) fn is_delta(value: &Value) -> bool {
    value.get("schema_id").and_then(Value::as_str) == Some(EFFECT_SCHEMA)
}
pub(crate) fn validate_persisted(
    asset: AssetId,
    prefab: bool,
    value: &Value,
) -> Result<(), ProjectCommandError> {
    if value.get("spatial_noop").is_some() {
        return Err(invalid("spatial no-op proof cannot enter history"));
    }
    if json_len(value)? > MAX_DELTA_BYTES {
        return Err(budget("spatial delta exceeds 4 MiB"));
    }
    let delta: SpatialDelta = serde_json::from_value(value.clone()).map_err(invalid)?;
    delta.validate(asset, prefab)
}

/// 唯一 ProjectWorkingCopy 持有该 immutable root。原有内嵌 Blueprint root 按原合同委派。
struct SpatialWorking {
    asset: AssetId,
    prefab: bool,
    bytes: Arc<[u8]>,
    document: Option<Arc<HostDocument>>,
    inner: Option<Arc<dyn ProjectDomainWorkingState>>,
    references: Vec<cell_project::ProjectDomainAssetReference>,
    /// 单槽派生验证缓存，不是作者状态；hook只比metadata，绝不重新编码正文。
    noop: Mutex<Option<NoopWitness>>,
}
struct NoopWitness {
    revision: u64,
    request: Vec<u8>,
    proof: Value,
}
pub(super) fn open(
    asset: AssetId,
    bytes: &[u8],
    document: HostDocument,
) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err(budget("spatial body exceeds 64 MiB"));
    }
    let prefab = document.prefab();
    let references = crate::discovery::referenced_assets(document.scene());
    let embedded = document
        .scene()
        .attachment
        .as_ref()
        .is_some_and(|a| a.inline_definition().is_some());
    let (inner, document, backing) = if embedded {
        // 已有 embedded root 已拥有完整 Host；不再复制一份 Host 或原始正文。
        (
            Some(
                super::open_host_embedded(asset, bytes, document)?
                    .ok_or_else(|| invalid("embedded spatial host missing"))?,
            ),
            None,
            Arc::<[u8]>::from([]),
        )
    } else {
        (None, Some(Arc::new(document)), Arc::from(bytes))
    };
    Ok(Some(Arc::new(SpatialWorking {
        asset,
        prefab,
        bytes: backing,
        document,
        inner,
        references,
        noop: Mutex::new(None),
    })))
}
impl SpatialWorking {
    fn reopen(
        &self,
        bytes: &[u8],
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let document = if self.prefab {
            HostDocument::Prefab(crate::PrefabProjectAdapter::new().decode(bytes)?)
        } else {
            HostDocument::Scene(crate::SceneProjectAdapter::new().decode(bytes)?)
        };
        open(self.asset, bytes, document)?.ok_or_else(|| invalid("spatial owning state missing"))
    }
}
impl ProjectDomainWorkingState for SpatialWorking {
    fn schema(&self) -> &str {
        if self.prefab {
            PREFAB_EMBEDDED_BLUEPRINT_SCHEMA
        } else {
            SCENE_EMBEDDED_BLUEPRINT_SCHEMA
        }
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn component(&self, schema: &str) -> Option<&dyn std::any::Any> {
        if let Some(inner) = &self.inner {
            return inner.component(schema);
        }
        if schema != self.schema() {
            return None;
        }
        match self.document.as_ref()?.as_ref() {
            HostDocument::Scene(scene) => Some(scene),
            HostDocument::Prefab(prefab) => Some(prefab),
        }
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.inner
            .as_ref()
            .map_or(self.bytes.len(), |inner| inner.encoded_size_upper_bound())
    }
    fn encode(&self) -> Vec<u8> {
        self.inner
            .as_ref()
            .map_or_else(|| self.bytes.to_vec(), |inner| inner.encode())
    }
    fn referenced_assets(&self) -> &[cell_project::ProjectDomainAssetReference] {
        self.inner
            .as_ref()
            .map_or(&self.references, |inner| inner.referenced_assets())
    }
    fn prepare_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !allowed(self.prefab, request.operation.as_str()) {
            return self.inner.as_ref().map_or(Ok(None), |inner| {
                inner.prepare_action(asset, revision, request)
            });
        }
        // 原有带来源作品继续走原 Host 的 sources-aware full 路径；此 profile 不猜测依赖描述符。
        if !self.referenced_assets().is_empty() {
            return Ok(None);
        }
        if asset != self.asset || request.expected_revision != Some(revision) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "spatial action owner or author revision changed",
            ));
        }
        let request_bytes = bounded_request(request)?;
        let before = canonical(self.prefab, &self.encode())?;
        let next = apply(self.prefab, asset, &before, request)?;
        if self.referenced_assets() != references(self.prefab, &next.bytes)?.as_slice() {
            return Err(invalid(
                "this spatial author profile cannot change resource dependencies",
            ));
        }
        if before == next.bytes {
            if !next.diff.changes.is_empty() || !next.reverse_diff.changes.is_empty() {
                return Err(invalid("unchanged spatial image has nonempty Diff"));
            }
            let proof = serde_json::json!({"spatial_noop": {"schema_version":1,"asset":asset,"prefab":self.prefab}});
            *self
                .noop
                .lock()
                .map_err(|_| invalid("spatial no-op verification cache unavailable"))? =
                Some(NoopWitness {
                    revision,
                    request: request_bytes,
                    proof: proof.clone(),
                });
            return Ok(Some(ProjectDomainDeltaResult {
                delta: proof,
                diff: next.diff,
                reverse_diff: next.reverse_diff,
            }));
        }
        let delta = SpatialDelta {
            schema_id: EFFECT_SCHEMA.into(),
            schema_version: 1,
            asset,
            prefab: self.prefab,
            request: request.clone(),
            before: String::from_utf8(before).map_err(invalid)?,
            after: String::from_utf8(next.bytes).map_err(invalid)?,
        };
        delta.validate(asset, self.prefab)?;
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(delta).map_err(invalid)?,
            diff: next.diff,
            reverse_diff: next.reverse_diff,
        }))
    }
    fn is_noop_action(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        prepared: &ProjectDomainDeltaResult,
    ) -> Result<bool, ProjectCommandError> {
        if allowed(self.prefab, request.operation.as_str()) {
            if asset != self.asset
                || request.expected_revision != Some(revision)
                || !prepared.diff.changes.is_empty()
                || !prepared.reverse_diff.changes.is_empty()
            {
                return Ok(false);
            }
            let encoded = bounded_request(request)?;
            return Ok(self
                .noop
                .lock()
                .map_err(|_| invalid("spatial no-op verification cache unavailable"))?
                .as_ref()
                .is_some_and(|witness| {
                    witness.revision == revision
                        && witness.request == encoded
                        && witness.proof == prepared.delta
                }));
        }
        self.inner.as_ref().map_or(Ok(false), |inner| {
            inner.is_noop_action(asset, revision, request, prepared)
        })
    }
    fn transition(
        &self,
        value: &Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        if value.get("spatial_noop").is_some() {
            return Err(invalid("spatial no-op proof cannot replay"));
        }
        if !is_delta(value) {
            let inner = self
                .inner
                .as_ref()
                .ok_or_else(|| {
                    invalid("non-spatial delta requires an existing embedded Blueprint")
                })?
                .transition(value, reverse)?;
            return Ok(Arc::new(Self {
                asset: self.asset,
                prefab: self.prefab,
                bytes: self.bytes.clone(),
                document: self.document.clone(),
                references: self.references.clone(),
                inner: Some(inner),
                noop: Mutex::new(None),
            }));
        }
        if json_len(value)? > MAX_DELTA_BYTES {
            return Err(budget("spatial delta exceeds 4 MiB"));
        }
        let delta: SpatialDelta = serde_json::from_value(value.clone()).map_err(invalid)?;
        delta.validate(self.asset, self.prefab)?;
        let (expected, next) = if reverse {
            (&delta.after, &delta.before)
        } else {
            (&delta.before, &delta.after)
        };
        if canonical(self.prefab, &self.encode())? != expected.as_bytes() {
            return Err(invalid("spatial effect previous author image differs"));
        }
        self.reopen(next.as_bytes())
    }
}
