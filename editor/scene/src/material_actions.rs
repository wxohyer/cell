//! Pure material reducer and its existing ProjectSession preparation bridge.
use cell_3d::asset::{
    AssetData, AssetDocument, MAX_DESCRIPTOR_BYTES, MaterialModel, PbrAnisotropy,
    PbrBaseParameters, PbrExtensions,
};
use cell_project::{
    ProjectCommand, ProjectCommandError, ProjectDomainApplyResult, ProjectDomainSchema,
    ProjectErrorCode, ProjectSessionErrorCode, ProjectSessionPortError,
};
use cell_semantics::*;
use db::AssetId;

#[path = "material_definition_actions.rs"]
mod definition;
#[path = "material_texture_actions.rs"]
mod textures;
pub use definition::{MaterialDefinitionEdit, MaterialTextureBindingEdit};

const OPERATION: &str = "material.pbr_parameters_set";
const PARAMETER: &str = "material.parameters";
const EXTENSIONS_OPERATION: &str = "material.pbr_extensions_set";
const EXTENSIONS_PARAMETER: &str = "material.extensions";
const ANISOTROPY_OPERATION: &str = "material.pbr_anisotropy_set";
const ANISOTROPY_PARAMETER: &str = "material.anisotropy";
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
    let mut operations = vec![cell_project::domain_operation(
        OPERATION,
        &["resource3d.document"],
        "Set six complete linear PBR parameters, preserving alpha and texture bindings",
        vec![cell_project::domain_parameter(
            PARAMETER,
            Some(SemanticValueKind::Object),
            true,
            "Exactly material.base_color (linear RGBA), material.metallic, material.roughness, material.emissive (linear HDR RGB), material.normal_scale and material.occlusion_strength; finite f64 values",
        )],
    )];
    operations.push(cell_project::domain_operation(
        EXTENSIONS_OPERATION,
        &["resource3d.document"],
        "Set complete PBR IOR/specular author parameters, preserving base fields and all texture references",
        vec![cell_project::domain_parameter(
            EXTENSIONS_PARAMETER,
            Some(SemanticValueKind::Object),
            true,
            "Exactly material.ior (0 or >=1), material.specular_weight (0..1), material.specular_color (nonnegative linear RGB); finite f64 values, no implicit defaults",
        )],
    ));
    operations.push(cell_project::domain_operation(
        ANISOTROPY_OPERATION,
        &["resource3d.document"],
        "Set complete PBR anisotropy author parameters, preserving all other material fields",
        vec![cell_project::domain_parameter(
            ANISOTROPY_PARAMETER,
            Some(SemanticValueKind::Object),
            true,
            "Exactly material.strength (0..1) and material.rotation (radians -PI..PI); finite f64 values, no implicit defaults",
        )],
    ));
    for (operation, target, summary, argument) in [
        (
            textures::ADD,
            "resource3d.document",
            "Append a PBR texture binding with a Project-allocated fresh identity",
            Some("Complete nonidentity binding fields; id is forbidden and allocated by Project"),
        ),
        (
            textures::SET,
            "material.texture_binding",
            "Replace a complete binding, preserving LocalId, usage and position",
            Some("Complete binding fields including its existing id"),
        ),
        (
            textures::REMOVE,
            "material.texture_binding",
            "Remove exactly this binding while retaining all other binding order",
            None,
        ),
    ] {
        operations.push(cell_project::domain_operation(
            operation,
            &[target],
            summary,
            argument
                .map(|description| {
                    vec![cell_project::domain_parameter(
                        textures::ARGUMENT,
                        Some(SemanticValueKind::Object),
                        true,
                        description,
                    )]
                })
                .unwrap_or_default(),
        ));
    }
    operations.push(cell_project::domain_operation(
        definition::OPERATION,
        &["resource3d.document"],
        "Set a complete PBR definition atomically, preserving retained binding identities and order",
        vec![cell_project::domain_parameter(definition::ARGUMENT, Some(SemanticValueKind::Object), true,
            "Complete base, extensions, alpha, double_sided and at most seven texture binding candidates; null id allocates a fresh Project identity")],
    ));
    ProjectDomainSchema {
        schema_version: SEMANTIC_SCHEMA_VERSION,
        domain: name("cell.resource3d"),
        operations,
    }
}

fn request_budget(request: &SemanticActionRequest) -> Result<(), ProjectCommandError> {
    if request.arguments.len() > 1 {
        return Err(invalid(
            "material action accepts at most one complete argument",
        ));
    }
    let (max_nodes, max_depth, max_numbers) = if request.operation.as_str() == definition::OPERATION
    {
        (512, 7, 128)
    } else {
        (128, 4, 32)
    };
    let mut stack = Vec::with_capacity(max_nodes);
    stack.extend(request.arguments.values().map(|v| (v, 1)));
    let (mut nodes, mut numbers) = (0, 0);
    let mut strings = 0;
    for key in request.arguments.keys() {
        charge_strings(&mut strings, key.as_str().len())?;
    }
    while let Some((value, depth)) = stack.pop() {
        nodes += 1;
        if nodes > max_nodes || depth > max_depth {
            return Err(error(
                ProjectErrorCode::BudgetExceeded,
                "material argument layout budget",
            ));
        }
        match value {
            SemanticValue::Object(values) => {
                if values.len() > max_nodes - nodes - stack.len() {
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
                if values.len() > max_nodes - nodes - stack.len() {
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
                return Err(invalid(
                    "material values do not accept untyped semantic references",
                ));
            }
            _ => {}
        }
        if numbers > max_numbers {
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
fn parameters(request: &SemanticActionRequest) -> Result<PbrBaseParameters, ProjectCommandError> {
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
    Ok(PbrBaseParameters {
        base_color: vector(&values[&name("base_color")])?,
        metallic: number(&values[&name("metallic")])?,
        roughness: number(&values[&name("roughness")])?,
        emissive: vector(&values[&name("emissive")])?,
        normal_scale: number(&values[&name("normal_scale")])?,
        occlusion_strength: number(&values[&name("occlusion_strength")])?,
    })
}
fn extensions(request: &SemanticActionRequest) -> Result<PbrExtensions, ProjectCommandError> {
    if request
        .arguments
        .keys()
        .any(|key| key.as_str() != EXTENSIONS_PARAMETER)
    {
        return Err(invalid("unknown material extension argument"));
    }
    cell_project::validate_domain_request(&schema(), request)?;
    let SemanticValue::Object(values) = &request.arguments[&name(EXTENSIONS_PARAMETER)] else {
        unreachable!()
    };
    let keys = ["ior", "specular_weight", "specular_color"];
    if values.len() != keys.len() || keys.iter().any(|key| !values.contains_key(&name(key))) {
        return Err(invalid(
            "material.extensions requires exactly the three PBR extension fields",
        ));
    }
    let result = PbrExtensions {
        ior: number(&values[&name("ior")])?,
        specular_weight: number(&values[&name("specular_weight")])?,
        specular_color: vector(&values[&name("specular_color")])?,
        transmission: Default::default(),
        clearcoat: Default::default(),
        volume: Default::default(),
        anisotropy: Default::default(),
        sheen: Default::default(),
        subsurface: Default::default(),
    };
    result.validate().map_err(super::asset_error)?;
    Ok(result)
}
fn anisotropy_fields(value: &SemanticValue) -> Result<PbrAnisotropy, ProjectCommandError> {
    let values = textures::object(value, &["strength", "rotation"])?;
    let result = PbrAnisotropy {
        strength: number(&values[&name("strength")])?,
        rotation: number(&values[&name("rotation")])?,
    };
    result.validate().map_err(super::asset_error)?;
    Ok(result)
}
fn anisotropy(request: &SemanticActionRequest) -> Result<PbrAnisotropy, ProjectCommandError> {
    cell_project::validate_domain_request(&schema(), request)?;
    anisotropy_fields(&request.arguments[&name(ANISOTROPY_PARAMETER)])
}
fn anisotropy_value(value: &PbrAnisotropy) -> SemanticValue {
    SemanticValue::Object(std::collections::BTreeMap::from([
        (name("strength"), SemanticValue::Number(value.strength)),
        (name("rotation"), SemanticValue::Number(value.rotation)),
    ]))
}
fn extension_value(value: &PbrExtensions) -> SemanticValue {
    SemanticValue::Object(std::collections::BTreeMap::from([
        (name("ior"), SemanticValue::Number(value.ior)),
        (name("anisotropy"), anisotropy_value(&value.anisotropy)),
        (
            name("specular_weight"),
            SemanticValue::Number(value.specular_weight),
        ),
        (
            name("specular_color"),
            SemanticValue::List(value.specular_color.map(SemanticValue::Number).to_vec()),
        ),
        (
            name("transmission"),
            SemanticValue::Object(std::collections::BTreeMap::from([
                (
                    name("profile"),
                    SemanticValue::Text(
                        match value.transmission.profile {
                            cell_3d::asset::PbrTransmissionProfile::ThinSheet => "thin_sheet",
                            cell_3d::asset::PbrTransmissionProfile::Solid => "solid",
                        }
                        .into(),
                    ),
                ),
                (
                    name("factor"),
                    SemanticValue::Number(value.transmission.factor),
                ),
            ])),
        ),
        (
            name("clearcoat"),
            SemanticValue::Object(std::collections::BTreeMap::from([
                (
                    name("weight"),
                    SemanticValue::Number(value.clearcoat.weight),
                ),
                (
                    name("roughness"),
                    SemanticValue::Number(value.clearcoat.roughness),
                ),
                (name("ior"), SemanticValue::Number(value.clearcoat.ior)),
                (
                    name("tint"),
                    SemanticValue::List(value.clearcoat.tint.map(SemanticValue::Number).to_vec()),
                ),
            ])),
        ),
        (
            name("sheen"),
            SemanticValue::Object(std::collections::BTreeMap::from([
                (name("weight"), SemanticValue::Number(value.sheen.weight)),
                (
                    name("roughness"),
                    SemanticValue::Number(value.sheen.roughness),
                ),
                (
                    name("tint"),
                    SemanticValue::List(value.sheen.tint.map(SemanticValue::Number).to_vec()),
                ),
            ])),
        ),
        (
            name("subsurface"),
            SemanticValue::Object(std::collections::BTreeMap::from([
                (
                    name("weight"),
                    SemanticValue::Number(value.subsurface.weight),
                ),
                (
                    name("radius"),
                    SemanticValue::List(
                        value.subsurface.radius.map(SemanticValue::Number).to_vec(),
                    ),
                ),
                (name("scale"), SemanticValue::Number(value.subsurface.scale)),
                (
                    name("anisotropy"),
                    SemanticValue::Number(value.subsurface.anisotropy),
                ),
            ])),
        ),
        (
            name("volume"),
            SemanticValue::Object(std::collections::BTreeMap::from([
                (
                    name("attenuation_color"),
                    SemanticValue::List(
                        value
                            .volume
                            .attenuation_color
                            .map(SemanticValue::Number)
                            .to_vec(),
                    ),
                ),
                (
                    name("attenuation_distance"),
                    SemanticValue::Number(value.volume.attenuation_distance),
                ),
            ])),
        ),
    ]))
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
            .filter(|op| op.target_kinds.contains(&name("resource3d.document")))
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
        pbr,
    )?;
    // The ordered complete values include LocalId, exact AssetRef, usage, color/channels,
    // UV transform and sampler. No author state is omitted from the comparison.
    put(
        "material.textures",
        serde_json::to_value(&material.textures).map_err(|e| invalid(e.to_string()))?,
        pbr,
    )?;
    if let Some(property) = root.properties.get_mut(&name("material.double_sided")) {
        property.mutable = pbr;
    }
    // Discovery exposes effective defaults even when canonical neutral storage omits the block.
    // A parameter edit then changes one complete property, not its descriptor topology.
    if let MaterialModel::Pbr { extensions, .. } = &material.model {
        root.properties.insert(
            name("material.pbr.extensions"),
            SemanticProperty {
                value: extension_value(extensions),
                mutable: true,
                sensitive: false,
            },
        );
    }
    textures::append_snapshot(asset, material, pbr, &mut out)?;
    out.canonicalize();
    Ok(out)
}
enum Edit {
    Parameters(PbrBaseParameters),
    Extensions(PbrExtensions),
    Anisotropy(PbrAnisotropy),
    Texture(textures::Edit),
    Definition(MaterialDefinitionEdit),
}
fn parsed(
    asset: AssetId,
    bytes: &[u8],
    revision: Option<u64>,
    request: &SemanticActionRequest,
) -> Result<(AssetDocument, Edit), ProjectCommandError> {
    if !matches!(
        request.operation.as_str(),
        OPERATION
            | EXTENSIONS_OPERATION
            | ANISOTROPY_OPERATION
            | textures::ADD
            | textures::SET
            | textures::REMOVE
            | definition::OPERATION
    ) {
        return Err(error(
            ProjectErrorCode::Unsupported,
            "unknown material author operation",
        ));
    }
    let expected = request
        .expected_revision
        .ok_or_else(|| invalid("material action requires expected author revision"))?;
    if revision.is_some_and(|revision| revision != expected) {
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
    if matches!(
        request.operation.as_str(),
        OPERATION
            | EXTENSIONS_OPERATION
            | ANISOTROPY_OPERATION
            | textures::ADD
            | definition::OPERATION
    ) && request.target != root_ref(asset)
    {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material target identity does not match its owning asset",
        ));
    }
    request_budget(request)?;
    let document = AssetDocument::decode(bytes).map_err(super::asset_error)?;
    let AssetData::Material(material) = &document.data else {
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
    let edit = if request.operation.as_str() == OPERATION {
        Edit::Parameters(parameters(request)?)
    } else if request.operation.as_str() == EXTENSIONS_OPERATION {
        Edit::Extensions(extensions(request)?)
    } else if request.operation.as_str() == ANISOTROPY_OPERATION {
        Edit::Anisotropy(anisotropy(request)?)
    } else if request.operation.as_str() == definition::OPERATION {
        Edit::Definition(definition::parse(material, request)?)
    } else {
        Edit::Texture(textures::parse(asset, material, request)?)
    };
    Ok((document, edit))
}
fn references_after(document: &AssetDocument, edit: &Edit) -> Vec<cell_3d::asset::AssetRef> {
    let AssetData::Material(material) = &document.data else {
        unreachable!()
    };
    match edit {
        Edit::Parameters(_) | Edit::Extensions(_) | Edit::Anisotropy(_) => material
            .textures
            .iter()
            .map(|binding| binding.texture)
            .collect(),
        Edit::Texture(edit) => edit.references(material),
        Edit::Definition(edit) => edit
            .textures
            .iter()
            .map(|binding| binding.texture)
            .collect(),
    }
}
pub(super) fn source_requirements(
    asset: AssetId,
    bytes: &[u8],
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let (document, edit) = parsed(asset, bytes, None, request)?;
    textures::requirements(references_after(&document, &edit), descriptors)
}
pub(super) fn relations(
    bytes: &[u8],
    descriptors: &cell_project::ProjectDomainDescriptors,
) -> Result<cell_project::ProjectDomainRelationCheck, ProjectCommandError> {
    let document = AssetDocument::decode(bytes).map_err(super::asset_error)?;
    let AssetData::Material(material) = document.data else {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "Material relation owner must contain a Material descriptor",
        ));
    };
    textures::requirements(
        material.textures.into_iter().map(|binding| binding.texture),
        descriptors,
    )
}
pub(super) fn allocates_identity(request: &SemanticActionRequest) -> bool {
    matches!(
        request.operation.as_str(),
        textures::ADD | definition::OPERATION
    )
}

/// Source-free pure parameter reducer retained for existing direct consumers.
/// Texture actions require the authorized Project source/context dispatch.
pub(super) fn apply(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    if !matches!(
        request.operation.as_str(),
        OPERATION | EXTENSIONS_OPERATION | ANISOTROPY_OPERATION
    ) {
        return Err(invalid(
            "texture binding actions require Project source/context dispatch",
        ));
    }
    reduce(asset, bytes, revision, request, None, None)
}
pub(super) fn apply_with_context(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: &cell_project::ProjectDomainDescriptors,
    context: &cell_project::ProjectDomainActionContext<'_>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    if context.asset() != asset || *context.asset_kind() != db::AssetKind::Material {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material action requires its trusted Catalog Material owner",
        ));
    }
    if descriptors.project() != Some(context.project()) {
        return Err(error(
            ProjectErrorCode::InvalidTarget,
            "material source proof belongs to another Project",
        ));
    }
    reduce(
        asset,
        bytes,
        revision,
        request,
        Some(descriptors),
        Some(context),
    )
}
fn reduce(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
    request: &SemanticActionRequest,
    descriptors: Option<&cell_project::ProjectDomainDescriptors>,
    context: Option<&cell_project::ProjectDomainActionContext<'_>>,
) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
    let (mut document, edit) = parsed(asset, bytes, Some(revision), request)?;
    if let Some(descriptors) = descriptors {
        if !matches!(
            textures::requirements(references_after(&document, &edit), descriptors)?,
            cell_project::ProjectDomainRelationCheck::Complete
        ) {
            return Err(error(
                ProjectErrorCode::InvalidTarget,
                "material action lacks authorized Texture descriptors",
            ));
        }
    }
    let AssetData::Material(material) = &mut document.data else {
        unreachable!()
    };
    let changed = match edit {
        Edit::Parameters(model) => material
            .model
            .apply_base_parameters(model)
            .map_err(super::asset_error)?,
        Edit::Extensions(value) => {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                unreachable!()
            };
            // The legacy exact-three-key operation edits only those three
            // fields. It must not erase newer author parameters.
            let candidate = PbrExtensions {
                transmission: extensions.transmission,
                clearcoat: extensions.clearcoat,
                volume: extensions.volume,
                anisotropy: extensions.anisotropy,
                sheen: extensions.sheen,
                subsurface: extensions.subsurface,
                ..value
            };
            let changed = *extensions != candidate;
            *extensions = candidate;
            changed
        }
        Edit::Anisotropy(value) => {
            let MaterialModel::Pbr { extensions, .. } = &mut material.model else {
                unreachable!()
            };
            let changed = extensions.anisotropy != value;
            extensions.anisotropy = value;
            changed
        }
        Edit::Texture(edit) => edit.apply(material, asset, context)?,
        Edit::Definition(edit) => edit.apply(material, asset, context)?,
    };
    material.validate().map_err(super::asset_error)?;
    if !changed {
        return Err(invalid(NO_CHANGE));
    }
    let next = revision.checked_add(1).ok_or_else(|| {
        error(
            ProjectErrorCode::RevisionOverflow,
            "material author revision overflow",
        )
    })?;
    let candidate = document.encode().map_err(super::asset_error)?;
    if AssetDocument::decode(&candidate).map_err(super::asset_error)? != document {
        return Err(invalid(
            "material encoding changed the validated author candidate",
        ));
    }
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
