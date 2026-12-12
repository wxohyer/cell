use crate::{
    geometry, material,
    source::{self, IdentityTable},
    types::*,
};
use cell_3d::{
    asset::{ResourceDraftData, ResourceImportDraft},
    document::PrefabImportDraft,
    provenance::{ImportFidelity, ImportLoss, ImportWarning, ImporterIdentity},
};
use cell_id::IdGenerator;
use db::BlobId;
use std::collections::{BTreeMap, BTreeSet};

/// Converts one immutable package snapshot into bounded blobs and import-local resource drafts.
/// Hosts resolve dependencies and stage sink output; only a ProjectSession may publish the draft.
/// Source identity conflicts are rejected before the first sink call.
pub async fn import_static_gltf<R: SourceResolver, S: BlobSink, G: IdGenerator>(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut R,
    sink: &mut S,
    ids: &mut G,
    control: &ImportControl<'_>,
) -> ImportResult<ImportDraft> {
    import_gltf(root, options, resolver, sink, ids, control, false).await
}

/// Converts a GLB containing node TRS animation clips. Geometry remains the same canonical
/// static Model profile; each decoded clip is emitted as a top-level Animation asset. Skinning
/// and morph targets remain rejected until their dedicated profile is added.
pub async fn import_animated_gltf<R: SourceResolver, S: BlobSink, G: IdGenerator>(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut R,
    sink: &mut S,
    ids: &mut G,
    control: &ImportControl<'_>,
) -> ImportResult<ImportDraft> {
    import_gltf(root, options, resolver, sink, ids, control, true).await
}

async fn import_gltf<R: SourceResolver, S: BlobSink, G: IdGenerator>(
    root: &[u8],
    options: &ImportOptions,
    resolver: &mut R,
    sink: &mut S,
    ids: &mut G,
    control: &ImportControl<'_>,
    allow_node_animation: bool,
) -> ImportResult<ImportDraft> {
    control.check()?;
    if options.limits.max_assets < 2 {
        return Err(ImportError::Budget("output assets"));
    }
    let mut meter = Meter::new(&options.limits, root.len())?;
    let parsed = source::parse_root(root, &options.limits, allow_node_animation)?;
    meter.reserve(
        (parsed.json_bytes as u64)
            .checked_mul(32)
            .ok_or(ImportError::Budget("source JSON working bytes"))?,
    )?;
    let inventory =
        source::load_sources(root, &parsed, options, resolver, &mut meter, control).await?;
    geometry::preflight(&parsed, &inventory, &options.limits, control)?;
    let selected = geometry::select(&parsed, options, control)?;
    let table = IdentityTable::new(&parsed, &inventory, options, ids)?;
    // Validate selected lighting before the first output block; invalid light data never produces a partial graph.
    let lighting = crate::lighting::convert(&parsed, &selected, &table)?;
    let has_lights = lighting.is_some();
    let snapshot_digest = table.sidecar.snapshot_digest;
    let model_key = table.key(&format!("scene/{}", selected.scene))?;
    let mut assets = Vec::new();
    let mut materials = BTreeMap::new();
    let mut images = BTreeSet::new();
    for index in &selected.materials {
        let conversion = material::convert_material(&parsed, *index, &table)?;
        images.extend(conversion.images.iter().copied());
        materials.insert(*index, conversion);
    }
    if images.len() + materials.len() + 2 > options.limits.max_assets {
        return Err(ImportError::Budget("output assets"));
    }
    // A material's requested UV set must exist in every primitive to which it is attached.
    for mesh in parsed
        .document
        .meshes()
        .filter(|mesh| selected.meshes.contains(&mesh.index()))
    {
        for primitive in mesh.primitives() {
            if let Some(material) = primitive
                .material()
                .index()
                .and_then(|index| materials.get(&index))
            {
                for set in &material.uv_sets {
                    require(
                        primitive
                            .get(&gltf::mesh::Semantic::TexCoords(*set as u32))
                            .is_some(),
                        "material references missing primitive UV set",
                    )?;
                }
            }
        }
    }
    // Transform validation precedes any sink write, including image conversion and source retention.
    for (index, _) in &selected.nodes {
        crate::transform::node_transform(&parsed.raw["nodes"][*index])?;
    }
    let scene = parsed
        .document
        .scenes()
        .nth(selected.scene)
        .ok_or_else(|| invalid("selected scene index out of bounds"))?;
    let prefab_name = crate::transform::name(scene.name(), "Imported Prefab");
    let prefab_locator = format!("generated/prefab/scene/{}", selected.scene);
    let mut prefab = ImportedPrefab {
        key: table.key(&prefab_locator)?,
        name: prefab_name.clone(),
        document: PrefabImportDraft::new(prefab_name.clone()),
        model_key: model_key.clone(),
        animation_keys: Vec::new(),
    };
    let mut mappings = Vec::new();
    let mut outcomes = Vec::new();
    let mut warnings = Vec::new();
    let mut selected_losses = Vec::new();
    if let Some(extensions) = parsed.raw.get("extensionsUsed").and_then(|v| v.as_array()) {
        for extension in extensions {
            let name = extension
                .as_str()
                .ok_or_else(|| invalid("invalid extensionsUsed entry"))?;
            if !source::supported_extension(name) {
                require(check_text(name, 256), "invalid extension name")?;
                selected_losses.push(loss(name,"Optional extension semantics are retained in the source snapshot and omitted from this static profile."));
            }
        }
    }
    for image in &images {
        assets.push(
            material::convert_texture(
                &parsed, &inventory, *image, &table, sink, &mut meter, control,
            )
            .await?,
        );
        mapped(
            &table,
            &format!("image/{image}"),
            &table.key(&format!("image/{image}"))?,
            None,
            Vec::new(),
            &mut mappings,
            &mut outcomes,
        )?;
    }
    for (index, converted) in materials {
        let key = converted.asset.key.clone();
        mapped(
            &table,
            &format!("material/{index}"),
            &key,
            None,
            converted.losses,
            &mut mappings,
            &mut outcomes,
        )?;
        for (locator, losses) in converted.binding_locators {
            mapped(
                &table,
                &locator,
                &key,
                Some(table.key(&locator)?),
                losses,
                &mut mappings,
                &mut outcomes,
            )?;
        }
        mapped(
            &table,
            &format!("slot/material/{index}"),
            &model_key,
            Some(table.key(&format!("slot/material/{index}"))?),
            Vec::new(),
            &mut mappings,
            &mut outcomes,
        )?;
        assets.push(converted.asset);
    }
    let (mut model, bindings) = geometry::convert(
        &parsed, &inventory, &selected, &table, sink, &mut meter, control,
    )
    .await?;
    if allow_node_animation && parsed.document.skins().len() > 0 {
        let buffer_views: Vec<&[u8]> = inventory
            .buffers
            .iter()
            .map(|location| inventory.bytes(*location))
            .collect();
        let mut skins = crate::animation::decode_skins_with_buffers(root, &buffer_views)?;
        if skins.len() != 1 {
            return Err(ImportError::Unsupported(
                "animated import currently supports one Skin per Model".into(),
            ));
        }
        let (mut skeleton, mut binding) = skins
            .pop()
            .ok_or_else(|| ImportError::Invalid("missing decoded skin".into()))?;
        let skin_index = skeleton
            .id
            .as_str()
            .strip_prefix("skin/")
            .and_then(|value| value.strip_suffix("/skeleton"))
            .ok_or_else(|| ImportError::Invalid("skin identity".into()))?;
        skeleton.id = table.local(&format!("skin/{skin_index}/skeleton"))?;
        for node in &mut skeleton.joints {
            let index = node
                .as_str()
                .strip_prefix("node/")
                .ok_or_else(|| ImportError::Invalid("skin joint identity".into()))?;
            *node = table.local(&format!("node/{index}"))?;
        }
        binding.skeleton = skeleton.id.clone();
        for node in &mut binding.joint_nodes {
            let index = node
                .as_str()
                .strip_prefix("node/")
                .ok_or_else(|| ImportError::Invalid("skin joint identity".into()))?;
            *node = table.local(&format!("node/{index}"))?;
        }
        model.skinning = Some(cell_3d::skinning::SkinnedModel {
            skeleton,
            bindings: vec![binding],
        });
    }
    model.lighting = lighting;
    let selected_lights = crate::lighting::selected(&parsed, &selected);
    for light in parsed.document.lights().into_iter().flatten() {
        let locator = format!("light/{}", light.index());
        if selected_lights.contains(&light.index()) {
            mapped(
                &table,
                &locator,
                &model_key,
                Some(table.key(&locator)?),
                Vec::new(),
                &mut mappings,
                &mut outcomes,
            )?;
        } else {
            preserved(
                &table,
                &locator,
                "scene_selection",
                "Light is outside the selected scene; source retained.",
                &mut outcomes,
            )?;
        }
    }
    for (index, _) in &selected.nodes {
        let node = parsed
            .document
            .nodes()
            .nth(*index)
            .ok_or_else(|| invalid("selected node index out of bounds"))?;
        let mut losses = Vec::new();
        if node.camera().is_some() {
            losses.push(loss("camera","Camera data is retained in the source; this Model profile contains static geometry only."));
        }
        if parsed.raw["nodes"][*index].get("matrix").is_some() {
            losses.push(loss("matrix_to_trs","The f64 affine matrix was decomposed to TRS with a maximum per-column relative reconstruction error of 1e-9."));
        }
        mapped(
            &table,
            &format!("node/{index}"),
            &model_key,
            Some(table.key(&format!("node/{index}"))?),
            losses,
            &mut mappings,
            &mut outcomes,
        )?;
    }
    for index in &selected.meshes {
        mapped(
            &table,
            &format!("mesh/{index}"),
            &model_key,
            Some(table.key(&format!("mesh/{index}"))?),
            Vec::new(),
            &mut mappings,
            &mut outcomes,
        )?;
        let mesh = parsed
            .document
            .meshes()
            .nth(*index)
            .ok_or_else(|| invalid("selected mesh index out of bounds"))?;
        for primitive in mesh.primitives() {
            let locator = format!("primitive/{index}/{}", primitive.index());
            mapped(
                &table,
                &locator,
                &model_key,
                Some(table.key(&locator)?),
                Vec::new(),
                &mut mappings,
                &mut outcomes,
            )?;
        }
    }
    if outcomes
        .iter()
        .any(|outcome| outcome.fidelity == ImportFidelity::Approximate)
    {
        selected_losses.push(loss("contained_object_conversion","One or more selected objects require the explicit conversions described in their individual outcomes."));
    }
    mapped(
        &table,
        &format!("scene/{}", selected.scene),
        &model_key,
        None,
        selected_losses,
        &mut mappings,
        &mut outcomes,
    )?;
    mapped(
        &table,
        &prefab_locator,
        &prefab.key,
        None,
        Vec::new(),
        &mut mappings,
        &mut outcomes,
    )?;
    let document = ResourceImportDraft::new(ResourceDraftData::Model(model));
    document
        .encode()
        .map_err(|error| invalid(format!("Model descriptor: {error}")))?;
    assets.push(ImportedAsset {
        key: model_key,
        name: crate::transform::name(scene.name(), "Imported Model"),
        document,
        bindings,
    });
    if allow_node_animation {
        let buffer_views: Vec<&[u8]> = inventory
            .buffers
            .iter()
            .map(|location| inventory.bytes(*location))
            .collect();
        let clips = crate::animation::decode_animations_with_buffers(root, &buffer_views)?;
        if assets.len().saturating_add(clips.len()) + 1 > options.limits.max_assets {
            return Err(ImportError::Budget("output assets"));
        }
        for (index, mut clip) in clips.into_iter().enumerate() {
            for track in &mut clip.tracks {
                let source_node = track
                    .node
                    .as_str()
                    .strip_prefix("node/")
                    .ok_or_else(|| ImportError::Invalid("animation target identity".into()))?;
                let locator = format!("node/{source_node}");
                track.node = table.local(&locator)?;
            }
            let locator = format!("animation/{index}");
            let key = table.key(&locator)?;
            mapped(
                &table,
                &locator,
                &key,
                None,
                Vec::new(),
                &mut mappings,
                &mut outcomes,
            )?;
            let name = clip.name.clone();
            let document = ResourceImportDraft::new(ResourceDraftData::Animation(
                cell_3d::animation::AnimationAsset { clip },
            ));
            document
                .encode()
                .map_err(|error| invalid(format!("Animation {index} descriptor: {error}")))?;
            assets.push(ImportedAsset {
                key: key.clone(),
                name,
                document,
                bindings: BTreeMap::new(),
            });
            prefab.animation_keys.push(key);
        }
        prefab.document =
            PrefabImportDraft::new_animated(prefab_name, prefab.animation_keys.len())?;
    }
    // Sources outside the selected scene are retained and explicitly distinguished from converted assets.
    let selected_nodes: BTreeSet<_> = selected.nodes.iter().map(|(index, _)| *index).collect();
    for scene in parsed
        .document
        .scenes()
        .filter(|scene| scene.index() != selected.scene)
    {
        preserved(
            &table,
            &format!("scene/{}", scene.index()),
            "scene_selection",
            "Scene was not selected; its original source is retained.",
            &mut outcomes,
        )?;
    }
    for node in parsed
        .document
        .nodes()
        .filter(|node| !selected_nodes.contains(&node.index()))
    {
        preserved(
            &table,
            &format!("node/{}", node.index()),
            "scene_selection",
            "Node is outside the selected hierarchy; its original source is retained.",
            &mut outcomes,
        )?;
    }
    for mesh in parsed
        .document
        .meshes()
        .filter(|mesh| !selected.meshes.contains(&mesh.index()))
    {
        preserved(
            &table,
            &format!("mesh/{}", mesh.index()),
            "scene_selection",
            "Mesh is unused by the selected hierarchy; its original source is retained.",
            &mut outcomes,
        )?;
        for primitive in mesh.primitives() {
            preserved(
                &table,
                &format!("primitive/{}/{}", mesh.index(), primitive.index()),
                "scene_selection",
                "Primitive belongs to an unselected mesh; its original source is retained.",
                &mut outcomes,
            )?;
        }
    }
    for material in parsed.document.materials() {
        let Some(material_index) = material.index() else {
            continue;
        };
        if selected.materials.contains(&material_index) {
            continue;
        }
        preserved(
            &table,
            &format!("material/{material_index}"),
            "scene_selection",
            "Material is unused by selected meshes; its original source is retained.",
            &mut outcomes,
        )?;
    }
    for image in parsed
        .document
        .images()
        .filter(|image| !images.contains(&image.index()))
    {
        preserved(
            &table,
            &format!("image/{}", image.index()),
            "scene_selection",
            "Image is unused by selected materials; its original source is retained.",
            &mut outcomes,
        )?;
    }
    let mut files = inventory
        .retain(
            &table,
            options.retain_source_bytes,
            sink,
            &mut meter,
            control,
        )
        .await?;
    let sidecar_bytes = serde_json::to_vec(&table.sidecar)?;
    let sidecar_chunks = if options.retain_source_bytes {
        source::retain_bytes(&sidecar_bytes, sink, &mut meter, control).await?
    } else {
        Vec::new()
    };
    files.push(SourceFile {
        source: table.source("generated/sidecar")?,
        path: "@generated/sidecar.json".into(),
        kind: SourceFileKind::Sidecar,
        digest: BlobId::for_bytes(&sidecar_bytes),
        len: sidecar_bytes.len() as u64,
        chunks: sidecar_chunks,
    });
    for file in &inventory.files {
        preserved(
            &table,
            &format!("file/{}", file.path),
            "source_snapshot",
            "Original bytes are retained for source inspection and repeat conversion.",
            &mut outcomes,
        )?;
    }
    preserved(
        &table,
        "generated/sidecar",
        "identity_sidecar",
        "Opaque source identities are retained with the exact package snapshot.",
        &mut outcomes,
    )?;
    for outcome in outcomes
        .iter()
        .filter(|outcome| !outcome.losses.is_empty() && outcome.target.is_some())
    {
        warnings.push(ImportWarning {
            code: "static_profile_conversion".into(),
            message: outcome
                .losses
                .iter()
                .map(|loss| loss.description.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            source: Some(outcome.source.clone()),
        });
    }
    if outcomes.iter().any(|outcome| {
        outcome
            .losses
            .iter()
            .any(|loss| loss.feature == "scene_selection")
    }) {
        warnings.push(ImportWarning{code:"unselected_source_retained".into(),message:"Only the selected scene was converted; unselected source objects remain in the retained package snapshot.".into(),source:Some(table.source(&format!("scene/{}",selected.scene))?)});
    }
    if warnings.len() > 4096
        || mappings.len() > options.limits.max_objects
        || outcomes.len() > options.limits.max_objects
    {
        return Err(ImportError::Budget("provenance objects"));
    }
    let prefab_descriptor_bytes = prefab.document.encode()?.len() as u64;
    let descriptor_bytes = assets
        .iter()
        .try_fold(prefab_descriptor_bytes, |total, asset| {
            add(
                total,
                asset.document.encode()?.len() as u64,
                16 * 1024 * 1024,
                "aggregate resource descriptors",
            )
        })?;
    let _ = descriptor_bytes;
    let retained_source_bytes = files.iter().try_fold(0u64, |total, file| {
        file.chunks
            .iter()
            .try_fold(total, |acc, chunk| acc.checked_add(chunk.len))
            .ok_or(ImportError::Budget("retained source bytes"))
    })?;
    meter.stats.input_objects = table.sidecar.entries.len() as u64;
    meter.stats.output_assets = assets.len() as u64 + 1;
    control.check()?;
    Ok(ImportDraft {
        assets,
        prefab,
        files,
        snapshot_digest,
        sidecar: table.sidecar,
        mappings,
        outcomes,
        warnings,
        statistics: meter.stats,
        importer: ImporterIdentity {
            name: "cell.gltf".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            profile: if allow_node_animation {
                if has_lights {
                    "cell.gltf-animated-punctual-v1"
                } else {
                    "cell.gltf-animated-v1"
                }
            } else if has_lights {
                "cell.gltf-punctual-v1"
            } else {
                "cell.static-gltf-v2"
            }
            .into(),
        },
        selected_scene: selected.scene as u32,
        retained_source_bytes,
    })
}
fn loss(feature: &str, description: &str) -> ImportLoss {
    ImportLoss {
        feature: feature.into(),
        description: description.into(),
    }
}
fn mapped(
    table: &IdentityTable,
    locator: &str,
    key: &str,
    local_id: Option<String>,
    losses: Vec<ImportLoss>,
    mappings: &mut Vec<GeneratedMapping>,
    outcomes: &mut Vec<GeneratedOutcome>,
) -> ImportResult<()> {
    let source = table.source(locator)?;
    let target = GeneratedTarget {
        key: key.into(),
        local_id,
    };
    mappings.push(GeneratedMapping {
        source: source.clone(),
        target: target.clone(),
    });
    outcomes.push(GeneratedOutcome {
        source,
        target: Some(target),
        fidelity: if losses.is_empty() {
            ImportFidelity::Exact
        } else {
            ImportFidelity::Approximate
        },
        losses,
        required_action: None,
    });
    Ok(())
}
fn preserved(
    table: &IdentityTable,
    locator: &str,
    feature: &str,
    description: &str,
    outcomes: &mut Vec<GeneratedOutcome>,
) -> ImportResult<()> {
    outcomes.push(GeneratedOutcome {
        source: table.source(locator)?,
        target: None,
        fidelity: ImportFidelity::PreservedOnly,
        losses: vec![loss(feature, description)],
        required_action: None,
    });
    Ok(())
}
