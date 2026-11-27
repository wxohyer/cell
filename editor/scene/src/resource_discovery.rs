//! Read-only descriptor metadata. Project supplies authorization and query budgets.
use super::asset_error;
use cell_3d::asset::{AssetData, AssetDocument, LocalId};
use cell_project::{ProjectCommandError, ProjectErrorCode};
use cell_semantics::*;
use db::AssetId;
use std::collections::BTreeMap;
fn name(s: &str) -> SemanticName {
    s.parse().expect("resource metadata name")
}
// LocalId accepts arbitrary printable text; encode UTF-8 instead of treating it as a path.
fn segment(id: &LocalId) -> String {
    id.as_str()
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn reference(asset: AssetId, kind: &str, path: &str) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(format!("resource3d/{path}")).expect("bounded resource path"),
    )
}
fn node(asset: AssetId, kind: &str, path: &str, label: String) -> SemanticNode {
    SemanticNode {
        reference: reference(asset, kind, path),
        kind: name(kind),
        label,
        description: None,
        state: SemanticState {
            enabled: true,
            read_only: true,
            ..Default::default()
        },
        properties: BTreeMap::new(),
        relations: vec![],
        affordances: vec![],
        origin: None,
    }
}
fn put(n: &mut SemanticNode, key: &str, value: SemanticValue) {
    n.properties.insert(
        name(key),
        SemanticProperty {
            value,
            mutable: false,
            sensitive: false,
        },
    );
}
fn count(n: &mut SemanticNode, key: &str, value: usize) {
    put(n, key, SemanticValue::Integer(value as i64));
}
fn text(n: &mut SemanticNode, key: &str, value: &str) {
    put(n, key, SemanticValue::Text(value.into()));
}
fn link(n: &mut SemanticNode, kind: &str, target: SemanticRef) {
    n.relations.push(SemanticRelation {
        kind: name(kind),
        source: n.reference.clone(),
        target,
        label: None,
    });
}
fn numbers(v: &[f64]) -> SemanticValue {
    SemanticValue::List(v.iter().map(|v| SemanticValue::Number(*v)).collect())
}
pub(super) fn snapshot(
    asset: AssetId,
    bytes: &[u8],
    revision: u64,
) -> Result<SemanticSnapshot, ProjectCommandError> {
    let document = AssetDocument::decode(bytes).map_err(asset_error)?;
    let mut out = SemanticSnapshot::new(name("cell.resource3d"), revision);
    let mut root = node(asset, "resource3d.document", "root", "3D resource".into());
    put(
        &mut root,
        "resource.schema_version",
        SemanticValue::Integer(document.schema_version as i64),
    );
    let root_ref = root.reference.clone();
    match &document.data {
        AssetData::Animation(animation) => {
            text(&mut root, "resource.kind", "animation");
            text(&mut root, "animation.clip_name", &animation.clip.name);
            put(
                &mut root,
                "animation.duration_seconds",
                SemanticValue::Number(animation.clip.duration),
            );
            count(
                &mut root,
                "animation.track_count",
                animation.clip.tracks.len(),
            );
            root.description=Some("Clip time is seconds. Node IDs refer to the bound Model; no crank-angle/time mapping is implied.".into());
            for track in &animation.clip.tracks {
                let path = format!("tracks/{}", segment(&track.node));
                let mut n = node(asset, "animation.track", &path, track.node.as_str().into());
                text(&mut n, "animation.model_node_id", track.node.as_str());
                link(&mut n, "semantic.contained_by", root_ref.clone());
                for (property, channel) in [
                    ("translation", &track.translation),
                    ("rotation", &track.rotation),
                    ("scale", &track.scale),
                ] {
                    let Some(channel) = channel else { continue };
                    let mut c = node(
                        asset,
                        "animation.channel",
                        &format!("{path}/{property}"),
                        property.into(),
                    );
                    link(&mut c, "semantic.contained_by", n.reference.clone());
                    text(&mut c, "animation.property", property);
                    text(
                        &mut c,
                        "animation.interpolation",
                        match channel.interpolation {
                            cell_3d::animation::Interpolation::Step => "STEP",
                            cell_3d::animation::Interpolation::Linear => "LINEAR",
                            cell_3d::animation::Interpolation::CubicSpline => "CUBICSPLINE",
                        },
                    );
                    count(&mut c, "animation.key_count", channel.times.len());
                    count(&mut c, "animation.components", channel.components as usize);
                    put(
                        &mut c,
                        "animation.start_seconds",
                        SemanticValue::Number(channel.times[0]),
                    );
                    put(
                        &mut c,
                        "animation.end_seconds",
                        SemanticValue::Number(*channel.times.last().unwrap()),
                    );
                    out.nodes.push(c);
                }
                out.nodes.push(n);
            }
        }
        AssetData::Model(model) => {
            text(&mut root, "resource.kind", "model");
            count(&mut root, "model.node_count", model.nodes.len());
            count(&mut root, "model.mesh_count", model.meshes.len());
            count(
                &mut root,
                "model.mesh_node_count",
                model.nodes.iter().filter(|n| n.mesh.is_some()).count(),
            );
            put(
                &mut root,
                "model.skinned",
                SemanticValue::Bool(model.skinning.is_some()),
            );
            root.description=Some("Nodes and meshes belong to this Model. Animation clips and Animator component ownership are authored by Scene/Prefab bindings, not by this descriptor.".into());
            for item in &model.nodes {
                let mut n = node(
                    asset,
                    "model.node",
                    &format!("nodes/{}", segment(&item.id)),
                    item.name.clone(),
                );
                text(&mut n, "model.node_id", item.id.as_str());
                put(
                    &mut n,
                    "model.translation",
                    numbers(&item.transform.translation),
                );
                put(&mut n, "model.rotation", numbers(&item.transform.rotation));
                put(&mut n, "model.scale", numbers(&item.transform.scale));
                put(
                    &mut n,
                    "model.has_mesh",
                    SemanticValue::Bool(item.mesh.is_some()),
                );
                link(
                    &mut n,
                    "semantic.contained_by",
                    item.parent.as_ref().map_or_else(
                        || root_ref.clone(),
                        |id| reference(asset, "model.node", &format!("nodes/{}", segment(id))),
                    ),
                );
                if let Some(mesh) = &item.mesh {
                    link(
                        &mut n,
                        "model.mesh",
                        reference(asset, "model.mesh", &format!("meshes/{}", segment(mesh))),
                    );
                }
                out.nodes.push(n);
            }
            for mesh in &model.meshes {
                let path = format!("meshes/{}", segment(&mesh.id));
                let mut n = node(asset, "model.mesh", &path, mesh.id.as_str().into());
                text(&mut n, "model.mesh_id", mesh.id.as_str());
                count(&mut n, "model.primitive_count", mesh.primitives.len());
                link(&mut n, "semantic.contained_by", root_ref.clone());
                for primitive in &mesh.primitives {
                    let mut p = node(
                        asset,
                        "model.primitive",
                        &format!("{path}/primitives/{}", segment(&primitive.id)),
                        primitive.id.as_str().into(),
                    );
                    text(&mut p, "model.primitive_id", primitive.id.as_str());
                    link(&mut p, "semantic.contained_by", n.reference.clone());
                    put(&mut p, "model.bounds_min", numbers(&primitive.bounds.min));
                    put(&mut p, "model.bounds_max", numbers(&primitive.bounds.max));
                    if let Some(slot) = &primitive.material_slot {
                        link(
                            &mut p,
                            "model.material_slot",
                            reference(
                                asset,
                                "model.material_slot",
                                &format!("materials/{}", segment(slot)),
                            ),
                        );
                    }
                    out.nodes.push(p);
                }
                out.nodes.push(n);
            }
            for slot in &model.material_slots {
                let mut n = node(
                    asset,
                    "model.material_slot",
                    &format!("materials/{}", segment(&slot.id)),
                    slot.id.as_str().into(),
                );
                text(&mut n, "model.material_slot_id", slot.id.as_str());
                link(&mut n, "semantic.contained_by", root_ref.clone());
                if let Some(r) = slot.material {
                    text(&mut n, "resource.asset_id", &r.asset.to_string());
                    if let Some(rev) = r.revision {
                        text(&mut n, "resource.pinned_revision", &rev.to_string());
                    }
                }
                out.nodes.push(n);
            }
        }
        AssetData::Material(material) => {
            text(&mut root, "resource.kind", "material");
            count(&mut root, "material.texture_count", material.textures.len());
            put(
                &mut root,
                "material.double_sided",
                SemanticValue::Bool(material.double_sided),
            );
        }
        AssetData::Texture(texture) => {
            text(&mut root, "resource.kind", "texture");
            count(&mut root, "texture.mip_count", texture.mips.len());
            count(&mut root, "texture.width", texture.mips[0].width as usize);
            count(&mut root, "texture.height", texture.mips[0].height as usize);
        }
        AssetData::Effect(_) => {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "Effect metadata belongs to its registered Effect domain",
            ));
        }
    }
    out.nodes.push(root);
    out.canonicalize();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::animation::*;
    use cell_3d::asset::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    fn clip() -> AssetDocument {
        AssetDocument::new(AssetData::Animation(AnimationAsset {
            clip: AnimationClip {
                name: "Actual clip".into(),
                duration: 1.25,
                tracks: vec![NodeAnimationTrack {
                    node: LocalId::new("node/名字").unwrap(),
                    translation: Some(AnimationChannel {
                        interpolation: Interpolation::Linear,
                        components: 3,
                        times: vec![0., 1.25],
                        values: vec![0., 0., 0., 2., 0., 0.],
                        in_tangents: None,
                        out_tangents: None,
                    }),
                    rotation: None,
                    scale: None,
                }],
            },
        }))
    }
    #[test]
    fn metadata_is_stable_asset_scoped_and_contains_no_keyframe_payload() {
        let mut ids = SequenceIdGenerator::new(928843);
        let a = ids.generate();
        let b = ids.generate();
        let bytes = clip().encode().unwrap();
        let first = snapshot(a, &bytes, 7).unwrap();
        assert_eq!(first, snapshot(a, &bytes, 7).unwrap());
        assert_eq!(first.revision, 7);
        let second = snapshot(b, &bytes, 7).unwrap();
        assert!(first.nodes.iter().all(|n| {
            !second
                .nodes
                .iter()
                .any(|other| n.reference == other.reference)
        }));
        assert!(
            first
                .nodes
                .iter()
                .flat_map(|n| n.properties.keys())
                .all(|k| !k.as_str().contains("values") && !k.as_str().contains("times"))
        );
        assert!(first.nodes.iter().all(|n| n.state.read_only));
        let track = first
            .nodes
            .iter()
            .find(|n| n.kind.as_str() == "animation.track")
            .unwrap();
        let SemanticIdentity::DocumentPath { path, .. } = &track.reference.identity else {
            panic!("full document path required")
        };
        assert!(!path.as_str().contains("node/名字"));
        assert_eq!(
            track.properties[&name("animation.model_node_id")].value,
            SemanticValue::Text("node/名字".into())
        );
    }
    #[test]
    fn invalid_nonempty_invariants_and_descriptor_budget_fail_before_projection() {
        let mut ids = SequenceIdGenerator::new(928900);
        let asset = ids.generate();
        let mut invalid = clip();
        let AssetData::Animation(a) = &mut invalid.data else {
            unreachable!()
        };
        a.clip.tracks[0].translation.as_mut().unwrap().times.clear();
        assert!(snapshot(asset, &serde_json::to_vec(&invalid).unwrap(), 0).is_err());
        let invalid = AssetDocument::new(AssetData::Texture(TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![],
            mips: vec![],
        }));
        assert!(snapshot(asset, &serde_json::to_vec(&invalid).unwrap(), 0).is_err());
        let oversized = vec![b' '; MAX_ANIMATION_DESCRIPTOR_BYTES + 1];
        assert_eq!(
            snapshot(asset, &oversized, 0).unwrap_err().code,
            ProjectErrorCode::BudgetExceeded
        );
    }
}
