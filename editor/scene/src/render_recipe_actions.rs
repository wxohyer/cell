//! Pure typed reducer and bounded shared preparation bridge.
use super::{invalid, recipe_error};
use cell_3d::render_recipe::*;
use cell_project::*;
use cell_semantics::*;
use db::AssetId;
use std::collections::BTreeMap;

pub(super) const NO_CHANGE: &str =
    "render_recipe.no_change: candidate equals the authorized author baseline";
const PREFIX: &str = "render_recipe.";
const MAX_NODES: usize = 8192;
const MAX_DEPTH: usize = 16;
pub(super) fn n(s: &str) -> SemanticName {
    s.parse().expect("built-in render recipe semantic name")
}
pub(super) fn root_ref(asset: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        n("render_recipe.document"),
        asset.into_raw(),
        SemanticPath::new("render_recipe/root").unwrap(),
    )
}
pub(super) fn schema() -> ProjectDomainSchema {
    ProjectDomainSchema { schema_version: SEMANTIC_SCHEMA_VERSION, domain: n(RENDER_RECIPE_SCHEMA), operations: [
        ("source", "Set an explicit unbound or stable Model source"),
        ("environment", "Set None, a fixed builtin profile, or a pinned HDR Texture mapping"),
        ("camera", "Set the complete fixed camera frame and optics"),
        ("settings", "Set all five shared parameter groups without prepared material indices"),
        ("definition", "Confirm source, environment and all settings in one atomic interaction"),
    ].into_iter().map(|(field, description)| domain_operation(&format!("render_recipe.{field}_set"), &["render_recipe.document"], description, vec![domain_parameter(&format!("render_recipe.{field}"), Some(SemanticValueKind::Object), true, "Complete typed object; every nested key has render_recipe. prefix; nullable fields are explicit")])).collect() }
}
fn budget_error() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        "render recipe action exceeds 256 KiB, 8192 nodes or 16 levels",
    )
}
struct ByteCounter(usize);
impl std::io::Write for ByteCounter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .filter(|v| *v <= MAX_RENDER_RECIPE_BYTES)
            .ok_or_else(|| std::io::Error::other("recipe byte budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn budget(request: &SemanticActionRequest) -> Result<(), ProjectCommandError> {
    if request.arguments.len() != 1 {
        return Err(invalid(
            "render recipe action requires one complete argument",
        ));
    }
    let mut stack: Vec<_> = request.arguments.values().map(|v| (v, 1)).collect();
    let mut nodes = 0usize;
    let mut strings = request
        .arguments
        .keys()
        .map(|k| k.as_str().len())
        .sum::<usize>();
    while let Some((v, depth)) = stack.pop() {
        nodes += 1;
        if nodes > MAX_NODES || depth > MAX_DEPTH || strings > MAX_RENDER_RECIPE_BYTES {
            return Err(budget_error());
        }
        let mut charge = |len: usize| -> Result<(), ProjectCommandError> {
            strings = strings
                .checked_add(len)
                .filter(|v| *v <= MAX_RENDER_RECIPE_BYTES)
                .ok_or_else(budget_error)?;
            Ok(())
        };
        match v {
            SemanticValue::Object(values) => {
                if values.len() > MAX_NODES.saturating_sub(nodes + stack.len()) {
                    return Err(budget_error());
                }
                for k in values.keys() {
                    charge(k.as_str().len())?;
                }
                stack.extend(values.values().map(|v| (v, depth + 1)));
            }
            SemanticValue::List(values) => {
                if values.len() > MAX_NODES.saturating_sub(nodes + stack.len()) {
                    return Err(budget_error());
                }
                stack.extend(values.iter().map(|v| (v, depth + 1)));
            }
            SemanticValue::Text(s) => charge(s.len())?,
            SemanticValue::Number(v) if !v.is_finite() => {
                return Err(invalid("render recipe number must be finite"));
            }
            SemanticValue::Integer(v) if (*v as f64) as i128 != *v as i128 => {
                return Err(invalid(
                    "recipe integer cannot be represented exactly as shared f64",
                ));
            }
            SemanticValue::Null
            | SemanticValue::Bool(_)
            | SemanticValue::Integer(_)
            | SemanticValue::Number(_) => {}
            _ => {
                return Err(invalid(
                    "render recipe argument contains unsupported semantic type",
                ));
            }
        }
    }
    // Count actual escaped bytes without allocating the request or converted JSON.
    serde_json::to_writer(ByteCounter(0), request).map_err(|_| budget_error())
}
fn json(value: &SemanticValue) -> Result<serde_json::Value, ProjectCommandError> {
    use serde_json::Value as J;
    Ok(match value {
        SemanticValue::Null => J::Null,
        SemanticValue::Bool(v) => J::Bool(*v),
        SemanticValue::Integer(v) => J::Number((*v).into()),
        SemanticValue::Number(v) => J::Number(
            serde_json::Number::from_f64(*v).ok_or_else(|| invalid("nonfinite recipe number"))?,
        ),
        SemanticValue::Text(v) => J::String(v.clone()),
        SemanticValue::List(v) => J::Array(v.iter().map(json).collect::<Result<_, _>>()?),
        SemanticValue::Object(v) => J::Object(
            v.iter()
                .map(|(k, v)| {
                    let key = k
                        .as_str()
                        .strip_prefix(PREFIX)
                        .filter(|s| !s.is_empty() && !s.contains('.'))
                        .ok_or_else(|| invalid("recipe field requires render_recipe. prefix"))?;
                    Ok((key.to_owned(), json(v)?))
                })
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
        _ => return Err(invalid("unsupported recipe semantic value")),
    })
}
pub(super) fn semantic(value: serde_json::Value) -> Result<SemanticValue, ProjectCommandError> {
    use serde_json::Value as J;
    Ok(match value {
        J::Null => SemanticValue::Null,
        J::Bool(v) => SemanticValue::Bool(v),
        J::String(v) => SemanticValue::Text(v),
        J::Number(v) => {
            if let Some(i) = v.as_i64() {
                SemanticValue::Integer(i)
            } else {
                SemanticValue::Number(
                    v.as_f64()
                        .ok_or_else(|| invalid("recipe number representation"))?,
                )
            }
        }
        J::Array(v) => SemanticValue::List(v.into_iter().map(semantic).collect::<Result<_, _>>()?),
        J::Object(v) => SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| Ok((n(&format!("{PREFIX}{k}")), semantic(v)?)))
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
    })
}
pub(super) fn candidate(
    asset: AssetId,
    bytes: &[u8],
    request: &SemanticActionRequest,
) -> Result<RenderRecipeAsset, ProjectCommandError> {
    // 外部请求先通过有界参数检查，再读取作者正文；typed root 路径无需正文 codec。
    budget(request)?;
    let document = RenderRecipeAsset::decode(bytes).map_err(recipe_error)?;
    candidate_from_document(asset, &document, request)
}
/// 在已验证的 owning root 上规约请求；no-op 校验不重新编码或解码作者正文。
pub(super) fn candidate_from_document(
    asset: AssetId,
    baseline: &RenderRecipeAsset,
    request: &SemanticActionRequest,
) -> Result<RenderRecipeAsset, ProjectCommandError> {
    budget(request)?;
    validate_domain_request(&schema(), request)?;
    if request.target != root_ref(asset) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::InvalidTarget,
            "render recipe target full identity mismatch",
        ));
    }
    if request.expected_revision.is_none() || request.dry_run {
        return Err(invalid(
            "render recipe requires expected author revision; dry-run belongs to Project",
        ));
    }
    let mut document = baseline.clone();
    let (key, value) = request.arguments.iter().next().unwrap();
    let value = json(value)?;
    match (request.operation.as_str(), key.as_str()) {
        ("render_recipe.definition_set", "render_recipe.definition") => {
            let definition: AuthorRecipeDefinition =
                serde_json::from_value(value).map_err(invalid)?;
            definition.validate().map_err(recipe_error)?;
            document.source = definition.source;
            document.environment = definition.environment;
            document.settings = definition.settings;
        }
        ("render_recipe.source_set", "render_recipe.source") => {
            document.source = serde_json::from_value(value).map_err(invalid)?
        }
        ("render_recipe.environment_set", "render_recipe.environment") => {
            document.environment = serde_json::from_value(value).map_err(invalid)?
        }
        ("render_recipe.camera_set", "render_recipe.camera") => {
            document.settings.camera = serde_json::from_value(value).map_err(invalid)?
        }
        ("render_recipe.settings_set", "render_recipe.settings") => {
            document.settings = serde_json::from_value(value).map_err(invalid)?
        }
        _ => return Err(invalid("render recipe operation/argument mismatch")),
    }
    document.validate().map_err(recipe_error)?;
    Ok(document)
}
/// 保持原配方 reducer 的同值合同，精确重基准原点另以 f64 位比较。
pub(super) fn same_author_candidate(a: &RenderRecipeAsset, b: &RenderRecipeAsset) -> bool {
    a == b
        && a.settings.camera.origin.map(f64::to_bits) == b.settings.camera.origin.map(f64::to_bits)
}
pub(super) fn snapshot(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let document = RenderRecipeAsset::decode(bytes).map_err(recipe_error)?;
    let mut properties = BTreeMap::new();
    for (key, value) in serde_json::to_value(document)
        .map_err(invalid)?
        .as_object()
        .unwrap()
    {
        properties.insert(
            n(&format!("{PREFIX}{key}")),
            SemanticProperty {
                value: semantic(value.clone())?,
                mutable: matches!(key.as_str(), "source" | "environment" | "settings"),
                sensitive: false,
            },
        );
    }
    let mut out = SemanticSnapshot::new(n(RENDER_RECIPE_SCHEMA), revision);
    out.nodes.push(SemanticNode {
        reference: root_ref(asset),
        kind: n("render_recipe.document"),
        label: "Render recipe".into(),
        description: Some("Stable project recipe; unbound source is valid author data".into()),
        state: SemanticState {
            enabled: true,
            ..Default::default()
        },
        properties,
        relations: vec![],
        affordances: schema().operations.into_iter().map(|o| o.action).collect(),
        origin: None,
    });
    Ok(out)
}
pub(super) fn apply(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    let candidate = candidate(asset, bytes, request)?;
    if request.expected_revision != Some(revision) {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::RevisionConflict,
            "render recipe author baseline changed",
        ));
    }
    let before_document = RenderRecipeAsset::decode(bytes).map_err(recipe_error)?;
    if same_author_candidate(&candidate, &before_document) {
        return Err(invalid(NO_CHANGE));
    }
    let next = revision
        .checked_add(1)
        .ok_or_else(|| invalid("render recipe author revision exhausted"))?;
    let encoded = candidate.encode().map_err(recipe_error)?;
    if RenderRecipeAsset::decode(&encoded).map_err(recipe_error)? != candidate {
        return Err(invalid("recipe encoding changed validated candidate"));
    }
    let before = snapshot(asset, bytes, revision)?;
    let after = snapshot(asset, &encoded, next)?;
    Ok(ProjectDomainApplyResult {
        bytes: encoded,
        diff: diff_complete_snapshots(&before, &after).map_err(invalid)?,
        reverse_diff: diff_complete_snapshots(&after, &before).map_err(invalid)?,
    })
}
#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare(
    port: &dyn ProjectSessionPort,
    project: db::ProjectId,
    asset: AssetId,
    expected_project_revision: ProjectRevision,
    request: SemanticActionRequest,
    label: String,
    context: cell_storage::OperationContext,
) -> Result<Option<ProjectPreparedCommand>, ProjectSessionPortError> {
    let failure =
        |code, msg| ProjectSessionPortError::new(code, "prepare RenderRecipe action", msg);
    let check = |bytes| {
        context.check(bytes).map_err(|e| {
            failure(
                if matches!(e, cell_storage::StorageError::Cancelled) {
                    ProjectSessionErrorCode::Cancelled
                } else {
                    ProjectSessionErrorCode::BudgetExceeded
                },
                e.to_string(),
            )
        })
    };
    check(0)?;
    if port.manifest().project_id != project {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "render recipe project mismatch".into(),
        ));
    }
    let author = port
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset,
                expected_project_revision,
                max_bytes: context
                    .byte_budget
                    .unwrap_or(MAX_RENDER_RECIPE_BYTES as u64)
                    .min(MAX_RENDER_RECIPE_BYTES as u64),
            },
            context.clone(),
        )
        .await?;
    if author.project != project
        || author.asset != asset
        || author.document.domain != RENDER_RECIPE_SCHEMA
        || port
            .current_catalog()?
            .assets
            .get(&asset)
            .is_none_or(|r| r.kind != super::render_recipe_asset_kind())
    {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "render recipe author identity/kind/domain changed".into(),
        ));
    }
    if request.expected_revision.is_none() {
        return Err(failure(
            ProjectSessionErrorCode::InvalidRequest,
            "render recipe requires expected author revision".into(),
        ));
    }
    if author.project_revision != expected_project_revision
        || request.expected_revision != Some(author.document.revision)
    {
        return Err(failure(
            ProjectSessionErrorCode::RevisionConflict,
            "render recipe frozen author baseline changed".into(),
        ));
    }
    check(author.document.bytes.len() as u64)?;
    let result = port
        .prepare_command(
            ProjectCommand::ApplySemanticAction { asset, request },
            label,
            expected_project_revision,
        )
        .await;
    check(author.document.bytes.len() as u64)?;
    match result {
        Ok(prepared)
            if prepared.is_verified_domain_noop() == Some(true)
                && prepared.preview().changes.is_empty() =>
        {
            // 只消费 Core 在完整授权/准备后给出的只读事实；不以空 Diff 自造成功。
            // 丢弃无写入的已验证准备，保留公开 helper 原来的 None 合同。
            Ok(None)
        }
        Err(e)
            if e.code() == ProjectSessionErrorCode::InvalidRequest
                && e.provider_message() == NO_CHANGE =>
        {
            Ok(None)
        }
        other => other.map(Some),
    }
}

#[cfg(test)]
#[path = "render_recipe_actions_tests.rs"]
mod tests;
