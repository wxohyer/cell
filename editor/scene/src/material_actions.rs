//! Pure material reducer and its existing ProjectSession preparation bridge.
use cell_3d::asset::{AssetData, AssetDocument, MAX_DESCRIPTOR_BYTES, MaterialModel};
use cell_project::{
    ProjectCommand, ProjectCommandError, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode, ProjectSessionErrorCode, ProjectSessionPortError,
};
use cell_semantics::*;
use db::AssetId;

const OPERATION: &str = "material.pbr_parameters_set";
const PARAMETER: &str = "material.parameters";
pub(super) const NO_CHANGE: &str =
    "material.no_change: parameters equal the authorized author baseline";

const MAX_ACTION_BYTES: usize = 16 * 1024;

fn budget_error() -> ProjectCommandError {
    error(
        ProjectErrorCode::BudgetExceeded,
        "material action exceeds its bounded layout or byte budget",
    )
}

// Count encoded bytes without allocating an encoded request. Escaping is charged
// by serde's actual writes, including control characters and structural overhead.
struct RequestBytes(usize);
impl std::io::Write for RequestBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_add(bytes.len())
            .filter(|n| *n <= MAX_ACTION_BYTES)
            .ok_or_else(|| std::io::Error::other("material request byte budget"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn charge_strings(total: &mut usize, bytes: usize) -> Result<(), ProjectCommandError> {
    *total = total
        .checked_add(bytes)
        .filter(|n| *n <= MAX_ACTION_BYTES)
        .ok_or_else(budget_error)?;
    Ok(())
}

fn name(value: &str) -> SemanticName {
    if value.contains('.') {
        value.parse().expect("built-in material semantic name")
    } else {
        format!("material.{value}")
            .parse()
            .expect("typed material field name")
    }
}
fn error(code: ProjectErrorCode, message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(code, message)
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    error(ProjectErrorCode::InvalidRequest, message)
}
pub(super) fn root_ref(asset: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        name("resource3d.document"),
        asset.into_raw(),
        SemanticPath::new("resource3d/root").unwrap(),
    )
}
pub(super) fn schema() -> ProjectDomainSchema {
    ProjectDomainSchema {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        domain: name("cell.resource3d"),
        operations: vec![cell_project::domain_operation(
            OPERATION,
            &["resource3d.document"],
            "Set six complete linear PBR parameters, preserving alpha and texture bindings",
            vec![cell_project::domain_parameter(
                PARAMETER,
                Some(SemanticValueKind::Object),
                true,
                "Exactly material.base_color (linear RGBA), material.metallic, material.roughness, material.emissive (linear HDR RGB), material.normal_scale and material.occlusion_strength; finite f64 values",
            )],
        )],
    }
}

fn request_budget(request: &SemanticActionRequest) -> Result<(), ProjectCommandError> {
    if request.arguments.len() > 1 {
        return Err(invalid("material action accepts only material.parameters"));
    }
    let mut stack = Vec::with_capacity(128);
    stack.extend(request.arguments.values().map(|v| (v, 1)));
    let (mut nodes, mut numbers) = (0, 0);
    let mut strings = 0;
    for key in request.arguments.keys() {
        charge_strings(&mut strings, key.as_str().len())?;
    }
    while let Some((value, depth)) = stack.pop() {
        nodes += 1;
        if nodes > 128 || depth > 4 {
            return Err(error(
                ProjectErrorCode::BudgetExceeded,
                "material argument layout budget",
            ));
        }
        match value {
            SemanticValue::Object(values) => {
                if values.len() > 128 - nodes - stack.len() {
                    return Err(error(
                        ProjectErrorCode::BudgetExceeded,
                        "material object budget",
                    ));
                }
                for key in values.keys() {
                    charge_strings(&mut strings, key.as_str().len())?;
                }
                stack.extend(values.values().map(|v| (v, depth + 1)));
            }
            SemanticValue::List(values) => {
                if values.len() > 128 - nodes - stack.len() {
                    return Err(error(
                        ProjectErrorCode::BudgetExceeded,
                        "material list budget",
                    ));
                }
                stack.extend(values.iter().map(|v| (v, depth + 1)));
            }
            SemanticValue::Number(_) | SemanticValue::Integer(_) => numbers += 1,
            SemanticValue::Text(value) => charge_strings(&mut strings, value.len())?,
            SemanticValue::Reference(_) => {
                return Err(invalid("PBR parameters do not accept semantic references"));
            }
            _ => {}
        }
        if numbers > 32 {
            return Err(error(
                ProjectErrorCode::BudgetExceeded,
                "material numeric budget",
            ));
        }
    }
    serde_json::to_writer(&mut RequestBytes(0), request).map_err(|_| budget_error())?;
    Ok(())
}
fn number(value: &SemanticValue) -> Result<f64, ProjectCommandError> {
    let value = match value {
        SemanticValue::Number(value) => *value,
        SemanticValue::Integer(value) => {
            let converted = *value as f64;
            if converted as i128 != *value as i128 {
                return Err(invalid(
                    "material integer is not exactly representable as f64",
                ));
            }
            converted
        }
        _ => return Err(invalid("material parameter requires a number")),
    };
    if !value.is_finite() {
        return Err(invalid("material parameter must be finite"));
    }
    Ok(value)
}
fn vector<const N: usize>(value: &SemanticValue) -> Result<[f64; N], ProjectCommandError> {
    let SemanticValue::List(values) = value else {
        return Err(invalid("material color requires a list"));
    };
    if values.len() != N {
        return Err(invalid("material color component count"));
    }
    let mut result = [0.; N];
    for (out, value) in result.iter_mut().zip(values) {
        *out = number(value)?;
    }
    Ok(result)
}
fn parameters(request: &SemanticActionRequest) -> Result<MaterialModel, ProjectCommandError> {
    if request.operation.as_str() != OPERATION {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "unknown material author operation",
        ));
    }
    if request
        .arguments
        .keys()
        .any(|key| key.as_str() != PARAMETER)
    {
        return Err(invalid("unknown material action argument"));
    }
    request_budget(request)?;
    cell_project::validate_domain_request(&schema(), request)?;
    let SemanticValue::Object(values) = &request.arguments[&name(PARAMETER)] else {
        unreachable!()
    };
    let keys = [
        "base_color",
        "metallic",
        "roughness",
        "emissive",
        "normal_scale",
        "occlusion_strength",
    ];
    if values.len() != keys.len() || keys.iter().any(|key| !values.contains_key(&name(key))) {
        return Err(invalid(
            "material.parameters requires exactly the six base PBR fields",
        ));
    }
    Ok(MaterialModel::Pbr {
        base_color: vector(&values[&name("base_color")])?,
        metallic: number(&values[&name("metallic")])?,
        roughness: number(&values[&name("roughness")])?,
        emissive: vector(&values[&name("emissive")])?,
        normal_scale: number(&values[&name("normal_scale")])?,
        occlusion_strength: number(&values[&name("occlusion_strength")])?,
    })
}
fn semantic_json(value: serde_json::Value) -> Result<SemanticValue, ProjectCommandError> {
    Ok(match value {
        serde_json::Value::Null => SemanticValue::Null,
        serde_json::Value::Bool(v) => SemanticValue::Bool(v),
        serde_json::Value::Number(v) => SemanticValue::Number(
            v.as_f64()
                .ok_or_else(|| invalid("material projection number"))?,
        ),
        serde_json::Value::String(v) => SemanticValue::Text(v),
        serde_json::Value::Array(v) => {
            SemanticValue::List(v.into_iter().map(semantic_json).collect::<Result<_, _>>()?)
        }
        serde_json::Value::Object(v) => SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| Ok((name(&k), semantic_json(v)?)))
                .collect::<Result<_, ProjectCommandError>>()?,
        ),
    })
}
pub(super) fn snapshot(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let document = AssetDocument::decode(bytes).map_err(super::asset_error)?;
    let mut out = super::discovery::snapshot(asset, bytes, revision)?;
    let AssetData::Material(material) = &document.data else {
        return Ok(out);
    };
    let root = out
        .nodes
        .iter_mut()
        .find(|n| n.reference == root_ref(asset))
        .expect("resource root");
    let pbr = matches!(material.model, MaterialModel::Pbr { .. });
    root.state.read_only = !pbr;
    if pbr {
        root.affordances = schema()
            .operations
            .into_iter()
            .map(|op| op.action)
            .collect();
    }
    let mut put =
        |key: &str, value: serde_json::Value, mutable: bool| -> Result<(), ProjectCommandError> {
            root.properties.insert(
                name(key),
                SemanticProperty {
                    value: semantic_json(value)?,
                    mutable,
                    sensitive: false,
                },
            );
            Ok(())
        };
    put(
        "resource.format_generation",
        serde_json::json!(document.format_generation),
        false,
    )?;
    put(
        "resource.schema_id",
        serde_json::json!(document.schema_id),
        false,
    )?;
    let model = serde_json::to_value(&material.model).map_err(|e| invalid(e.to_string()))?;
    let kind = model["kind"].as_str().expect("typed material model");
    put("material.model", serde_json::json!(kind), false)?;
    for (key, value) in model["value"].as_object().expect("typed model fields") {
        put(&format!("material.{kind}.{key}"), value.clone(), pbr)?;
    }
    put(
        "material.alpha",
        serde_json::to_value(&material.alpha).map_err(|e| invalid(e.to_string()))?,
        false,
    )?;
    // The ordered complete values include LocalId, exact AssetRef, usage, color/channels,
    // UV transform and sampler. No author state is omitted from the comparison.
    put(
        "material.textures",
        serde_json::to_value(&material.textures).map_err(|e| invalid(e.to_string()))?,
        false,
    )?;
    out.canonicalize();
    Ok(out)
}
pub(super) fn apply(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    if request.target != root_ref(asset) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material target identity does not match its owning asset",
        ));
    }
    let expected = request
        .expected_revision
        .ok_or_else(|| invalid("material action requires expected author revision"))?;
    if expected != revision {
        return Err(error(
            ProjectErrorCode::RevisionConflict,
            "material author revision changed",
        ));
    }
    if request.dry_run {
        return Err(invalid(
            "semantic dry-run must use ProjectCommandRequest.dry_run",
        ));
    }
    let model = parameters(request)?;
    let mut document = AssetDocument::decode(bytes).map_err(super::asset_error)?;
    let AssetData::Material(material) = &mut document.data else {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material action requires a Material asset",
        ));
    };
    if !matches!(material.model, MaterialModel::Pbr { .. }) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material action requires the Pbr model",
        ));
    }
    let unchanged = material.model == model;
    material.model = model;
    material.validate().map_err(super::asset_error)?;
    if unchanged {
        return Err(invalid(NO_CHANGE));
    }
    let next = revision.checked_add(1).ok_or_else(|| {
        error(
            ProjectErrorCode::RevisionOverflow,
            "material author revision overflow",
        )
    })?;
    let candidate = document.encode().map_err(super::asset_error)?;
    let before = snapshot(asset, bytes, revision)?;
    let after = snapshot(asset, &candidate, next)?;
    Ok(ProjectDomainApplyResult {
        bytes: candidate,
        diff: diff_complete_snapshots(&before, &after).map_err(|e| invalid(e.to_string()))?,
        reverse_diff: diff_complete_snapshots(&after, &before)
            .map_err(|e| invalid(e.to_string()))?,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare(
    port: &dyn cell_project::ProjectSessionPort,
    project: db::ProjectId,
    asset: AssetId,
    expected_project_revision: cell_project::ProjectRevision,
    request: SemanticActionRequest,
    label: String,
    context: cell_storage::OperationContext,
) -> Result<Option<cell_project::ProjectPreparedCommand>, ProjectSessionPortError> {
    use cell_project::ProjectAuthorDocumentRequest;
    const READ: &str = "prepare Material action";
    let failure = |code, msg| ProjectSessionPortError::new(code, READ, msg);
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
            "material belongs to another project".into(),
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
                    .unwrap_or(MAX_DESCRIPTOR_BYTES as u64)
                    .min(MAX_DESCRIPTOR_BYTES as u64),
            },
            context.clone(),
        )
        .await?;
    if author.project != project
        || author.asset != asset
        || author.document.domain != "cell.resource3d"
    {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "material author identity/domain changed".into(),
        ));
    }
    if !matches!(
        port.current_catalog()?
            .assets
            .get(&asset)
            .map(|record| &record.kind),
        Some(db::AssetKind::Material)
    ) {
        return Err(failure(
            ProjectSessionErrorCode::InvalidTarget,
            "material action requires a Catalog Material asset".into(),
        ));
    }
    if request.expected_revision.is_none() {
        return Err(failure(
            ProjectSessionErrorCode::InvalidRequest,
            "material action requires expected author revision".into(),
        ));
    }
    if author.project_revision != expected_project_revision
        || request.expected_revision != Some(author.document.revision)
    {
        return Err(failure(
            ProjectSessionErrorCode::RevisionConflict,
            "material author baseline changed".into(),
        ));
    }
    if author.document.bytes.len() > MAX_DESCRIPTOR_BYTES {
        return Err(failure(
            ProjectSessionErrorCode::BudgetExceeded,
            "material author descriptor exceeds 1 MiB".into(),
        ));
    }
    check(author.document.bytes.len() as u64)?;
    // Project preparation performs edit authorization even for no-change requests.
    let result = port
        .prepare_command(
            ProjectCommand::ApplySemanticAction { asset, request },
            label,
            expected_project_revision,
        )
        .await;
    check(author.document.bytes.len() as u64)?;
    match result {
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
#[path = "material_actions_tests.rs"]
mod tests;
