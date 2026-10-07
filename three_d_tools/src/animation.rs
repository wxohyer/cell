//! glTF animation accessor conversion into the shared `cell_3d` clip model.

use cell_3d::{
    animation::{AnimationChannel, AnimationClip, Interpolation, NodeAnimationTrack},
    asset::LocalId,
    document::SceneTransform,
    skinning::{Skeleton, SkinBinding},
};
use std::collections::BTreeMap;

use crate::{ImportError, ImportResult};

/// Decode node TRS animation channels from an embedded GLB.
pub fn decode_glb_animations(bytes: &[u8]) -> ImportResult<Vec<AnimationClip>> {
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|error| ImportError::Invalid(format!("invalid animated GLB: {error}")))?;
    let blob = gltf.blob.as_deref().ok_or_else(|| {
        ImportError::Unsupported(
            "animated glTF requires an embedded GLB buffer in this profile".into(),
        )
    })?;
    decode_document_animations(&gltf, &[blob])
}

/// Decode node TRS animations from either a GLB or a JSON glTF whose buffer payloads have
/// already been authorized and loaded by the Host resolver.
pub fn decode_animations_with_buffers(
    bytes: &[u8],
    buffers: &[&[u8]],
) -> ImportResult<Vec<AnimationClip>> {
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|error| ImportError::Invalid(format!("invalid animated glTF: {error}")))?;
    decode_document_animations(&gltf, buffers)
}

/// Decode glTF skin joint order, complete-node parent links and inverse-bind matrices from an
/// authorized buffer set. Mesh JOINTS/WEIGHTS conversion is kept separate so invalid geometry
/// cannot be silently accepted as a skeletal mesh.
pub fn decode_skins_with_buffers(
    bytes: &[u8],
    buffers: &[&[u8]],
) -> ImportResult<Vec<(Skeleton, SkinBinding)>> {
    let gltf = gltf::Gltf::from_slice(bytes)
        .map_err(|error| ImportError::Invalid(format!("invalid skinned glTF: {error}")))?;
    let mut parent_by_node = std::collections::BTreeMap::new();
    for parent in gltf.nodes() {
        for child in parent.children() {
            parent_by_node.insert(child.index(), parent.index());
        }
    }
    let identity = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ];
    let mut result = Vec::new();
    for skin in gltf.skins() {
        let joints: Vec<_> = skin
            .joints()
            .map(|node| LocalId::new(format!("node/{}", node.index())))
            .collect::<Result<_, _>>()
            .map_err(|_| ImportError::Invalid("skin joint identity".into()))?;
        let joint_indices: Vec<_> = skin.joints().map(|node| node.index()).collect();
        let joint_set: std::collections::BTreeMap<_, _> = joint_indices
            .iter()
            .enumerate()
            .map(|(index, node)| (*node, index))
            .collect();
        let parents = joint_indices
            .iter()
            .map(|node| {
                parent_by_node
                    .get(node)
                    .and_then(|parent| joint_set.get(parent).copied())
                    .and_then(|index| u16::try_from(index).ok())
            })
            .collect();
        let rest_pose = skin
            .joints()
            .map(|node| {
                let (translation, rotation, scale) = node.transform().decomposed();
                SceneTransform {
                    translation: translation.map(f64::from),
                    rotation: rotation.map(f64::from),
                    scale: scale.map(f64::from),
                }
            })
            .collect();
        let inverse_bind = if let Some(reader) = skin
            .reader(|buffer| buffers.get(buffer.index()).copied())
            .read_inverse_bind_matrices()
        {
            reader
                .map(|matrix| matrix.map(|column| column.map(f64::from)))
                .collect()
        } else {
            vec![identity; joints.len()]
        };
        let skeleton = Skeleton {
            id: LocalId::new(format!("skin/{}/skeleton", skin.index())).unwrap(),
            joints: joints.clone(),
            parents,
            rest_pose,
        };
        let binding = SkinBinding {
            skeleton: skeleton.id.clone(),
            joint_nodes: joints,
            inverse_bind,
        };
        skeleton
            .validate()
            .map_err(|error| ImportError::Invalid(error.to_string()))?;
        binding
            .validate(&skeleton)
            .map_err(|error| ImportError::Invalid(error.to_string()))?;
        result.push((skeleton, binding));
    }
    Ok(result)
}

fn decode_document_animations(
    gltf: &gltf::Gltf,
    buffers: &[&[u8]],
) -> ImportResult<Vec<AnimationClip>> {
    let mut clips = Vec::new();
    for animation in gltf.animations() {
        let mut tracks: BTreeMap<usize, NodeAnimationTrack> = BTreeMap::new();
        let mut duration: f64 = 0.;
        for channel in animation.channels() {
            let target = channel.target();
            let node_index = target.node().index();
            let node = LocalId::new(format!("node/{node_index}"))
                .map_err(|_| ImportError::Invalid("animated node identity".into()))?;
            let reader = channel.reader(|buffer| buffers.get(buffer.index()).copied());
            let times: Vec<f64> = reader
                .read_inputs()
                .ok_or_else(|| ImportError::Invalid("animation input accessor unavailable".into()))?
                .map(f64::from)
                .collect();
            if times.is_empty()
                || times.iter().any(|time| !time.is_finite() || *time < 0.)
                || times.windows(2).any(|window| window[0] >= window[1])
            {
                return Err(ImportError::Invalid(
                    "animation times must be finite and strictly increasing".into(),
                ));
            }
            duration = duration.max(*times.last().unwrap());
            let interpolation = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Step => Interpolation::Step,
                gltf::animation::Interpolation::Linear => Interpolation::Linear,
                gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
            };
            let output = reader.read_outputs().ok_or_else(|| {
                ImportError::Invalid("animation output accessor unavailable".into())
            })?;
            let (components, parts) = match (target.property(), output) {
                (
                    gltf::animation::Property::Translation,
                    gltf::animation::util::ReadOutputs::Translations(values),
                ) => {
                    let values: Vec<_> = values.map(|v| v.map(f64::from)).collect();
                    (3, split_values(interpolation, values, times.len())?)
                }
                (
                    gltf::animation::Property::Scale,
                    gltf::animation::util::ReadOutputs::Scales(values),
                ) => {
                    let values: Vec<_> = values.map(|v| v.map(f64::from)).collect();
                    (3, split_values(interpolation, values, times.len())?)
                }
                (
                    gltf::animation::Property::Rotation,
                    gltf::animation::util::ReadOutputs::Rotations(values),
                ) => {
                    let values: Vec<_> = values.into_f32().map(|v| v.map(f64::from)).collect();
                    (4, split_values(interpolation, values, times.len())?)
                }
                (_, gltf::animation::util::ReadOutputs::MorphTargetWeights(_)) => {
                    return Err(ImportError::Unsupported(
                        "morph animation is outside the node TRS profile".into(),
                    ));
                }
                _ => {
                    return Err(ImportError::Invalid(
                        "animation property/output dimension mismatch".into(),
                    ));
                }
            };
            let (values, in_tangents, out_tangents) = parts;
            let channel = AnimationChannel {
                interpolation,
                components,
                times,
                values,
                in_tangents,
                out_tangents,
            };
            channel
                .validate()
                .map_err(|error| ImportError::Invalid(error.to_string()))?;
            let track = tracks
                .entry(node_index)
                .or_insert_with(|| NodeAnimationTrack {
                    node,
                    translation: None,
                    rotation: None,
                    scale: None,
                });
            match target.property() {
                gltf::animation::Property::Translation => track.translation = Some(channel),
                gltf::animation::Property::Rotation => track.rotation = Some(channel),
                gltf::animation::Property::Scale => track.scale = Some(channel),
                gltf::animation::Property::MorphTargetWeights => unreachable!(),
            }
        }
        let clip = AnimationClip {
            name: animation.name().unwrap_or("Unnamed Clip").to_owned(),
            duration,
            tracks: tracks.into_values().collect(),
        };
        clip.validate()
            .map_err(|error| ImportError::Invalid(error.to_string()))?;
        clips.push(clip);
    }
    Ok(clips)
}

type ChannelParts = (Vec<f64>, Option<Vec<f64>>, Option<Vec<f64>>);

fn split_values<const N: usize, T: Into<[f64; N]>>(
    interpolation: Interpolation,
    values: Vec<T>,
    key_count: usize,
) -> ImportResult<ChannelParts> {
    let values: Vec<Vec<f64>> = values
        .into_iter()
        .map(|value| value.into().to_vec())
        .collect();
    match interpolation {
        Interpolation::CubicSpline => {
            if values.len() != key_count * 3 {
                return Err(ImportError::Invalid("CUBICSPLINE output count".into()));
            }
            let mut in_tangent = Vec::with_capacity(key_count * 3);
            let mut actual = Vec::with_capacity(key_count * 3);
            let mut out_tangent = Vec::with_capacity(key_count * 3);
            for chunk in values.as_chunks::<3>().0 {
                in_tangent.extend(&chunk[0]);
                actual.extend(&chunk[1]);
                out_tangent.extend(&chunk[2]);
            }
            Ok((actual, Some(in_tangent), Some(out_tangent)))
        }
        _ => {
            if values.len() != key_count {
                return Err(ImportError::Invalid("animation output count".into()));
            }
            Ok((values.into_iter().flatten().collect(), None, None))
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn static_fixture_has_no_animation_channels() {
        let clips = super::decode_glb_animations(include_bytes!(
            "../../app/cell_editor/fixtures/two-material-cube.glb"
        ))
        .unwrap();
        assert!(clips.is_empty());
        let glb = gltf::Gltf::from_slice(include_bytes!(
            "../../app/cell_editor/fixtures/two-material-cube.glb"
        ))
        .unwrap();
        let buffers = glb.blob.as_deref().map_or_else(Vec::new, |blob| vec![blob]);
        assert!(
            super::decode_skins_with_buffers(
                include_bytes!("../../app/cell_editor/fixtures/two-material-cube.glb"),
                &buffers
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn embedded_glb_translation_channel_becomes_a_valid_clip() {
        let document = serde_json::json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"name": "Piston"}],
            "buffers": [{"byteLength": 32}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 8},
                {"buffer": 0, "byteOffset": 8, "byteLength": 24}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0]},
                {"bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 2.0, 3.0]}
            ],
            "animations": [{"name": "Piston cycle", "samplers": [{"input": 0, "output": 1, "interpolation": "LINEAR"}], "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}]
        });
        let mut json = serde_json::to_vec(&document).unwrap();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }
        let mut bin = Vec::new();
        for value in [0.0_f32, 1.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        for value in [0.0_f32, 0.0, 0.0, 1.0, 2.0, 3.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        let length = 12 + 8 + json.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(length);
        glb.extend_from_slice(&0x46546c67_u32.to_le_bytes());
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(length as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4e4f534a_u32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e4942_u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        let clips = super::decode_glb_animations(&glb).unwrap();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].name, "Piston cycle");
        assert_eq!(clips[0].duration, 1.0);
        let pose = clips[0]
            .sample(0.5, |_| cell_3d::document::SceneTransform::default())
            .unwrap();
        assert_eq!(pose[0].transform.translation, [0.5, 1.0, 1.5]);
    }
}
