use std::collections::HashMap;
use std::path::Path;

use gltf::Document;
use gltf::animation::util::ReadOutputs;
use gltf::buffer::Data as BufferData;
use math::core::{Mat4, Quat, Vec3, Vec4};
use thiserror::Error;

use crate::core::Key;
use crate::skeletal::{Joint, JointPose, JointTrack, SkeletalClip, Skeleton};

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum GltfError {
    #[error("failed to import glTF: {0}")]
    Import(#[from] gltf::Error),
    #[error("skin is missing inverse bind matrix data")]
    MissingInverseBindData,
    #[error("invalid skeleton: {0}")]
    Skeleton(#[from] crate::skeletal::SkeletonError),
    #[error("glTF node hierarchy contains multiple parents or a cycle")]
    InvalidHierarchy,
    #[error("inverse bind count mismatch: expected {expected}, got {actual}")]
    InverseBindCountMismatch { expected: usize, actual: usize },
}

pub struct LoadedSkin {
    pub index: usize,
    pub name: Option<String>,
    pub skeleton: Skeleton,
    pub animations: Vec<SkeletalClip>,
}

/// Imports a glTF asset from the host file system and extracts every skin.
///
/// Hosts without direct file-system access can parse the asset themselves and
/// call [`load_skins_from_document`] with the resulting document and buffers.
pub fn load_skins_from_file<P: AsRef<Path>>(path: P) -> Result<Vec<LoadedSkin>, GltfError> {
    let (document, buffers, _) = gltf::import(path.as_ref())?;
    load_skins_from_document(&document, &buffers)
}

/// Extracts skeletons and their animation clips from an already loaded glTF.
pub fn load_skins_from_document(
    document: &Document,
    buffers: &[BufferData],
) -> Result<Vec<LoadedSkin>, GltfError> {
    let nodes: Vec<_> = document.nodes().collect();
    if nodes.is_empty() {
        return Ok(Vec::new());
    }
    let parent_map = build_parent_map(document)?;

    let mut results = Vec::new();
    for skin in document.skins() {
        let joint_nodes: Vec<usize> = skin.joints().map(|n| n.index()).collect();
        if joint_nodes.is_empty() {
            continue;
        }

        let mut node_to_joint = vec![None; nodes.len()];
        for (joint_index, node_index) in joint_nodes.iter().enumerate() {
            node_to_joint[*node_index] = Some(joint_index);
        }

        let inverse_bind = read_inverse_bind_matrices(&skin, buffers, joint_nodes.len())?;
        let mut joints = Vec::with_capacity(joint_nodes.len());
        let mut rest_pose = Vec::with_capacity(joint_nodes.len());

        for (joint_index, node_index) in joint_nodes.iter().enumerate() {
            let node = &nodes[*node_index];
            let parent_joint = find_parent_joint(*node_index, &node_to_joint, &parent_map);
            joints.push(Joint {
                name: node.name().map(|n| n.to_owned()),
                parent: parent_joint,
                inverse_bind: inverse_bind
                    .get(joint_index)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY),
            });

            let (translation, rotation, scale) = node.transform().decomposed();
            rest_pose.push(JointPose {
                translation: Vec3::from(translation),
                rotation: Quat::new(rotation[0], rotation[1], rotation[2], rotation[3]).normalize(),
                scale: Vec3::from(scale),
            });
        }

        let skeleton = Skeleton::try_new(joints, rest_pose, joint_nodes.clone())?;
        let animations = load_animations_for_skin(document, buffers, &node_to_joint)?;

        results.push(LoadedSkin {
            index: skin.index(),
            name: skin.name().map(|n| n.to_owned()),
            skeleton,
            animations,
        });
    }

    Ok(results)
}

fn load_animations_for_skin(
    document: &Document,
    buffers: &[BufferData],
    node_to_joint: &[Option<usize>],
) -> Result<Vec<SkeletalClip>, GltfError> {
    let mut clips = Vec::new();
    for animation in document.animations() {
        let mut tracks: HashMap<usize, JointTrack> = HashMap::new();
        let mut max_time = 0.0f32;

        for channel in animation.channels() {
            let node_index = channel.target().node().index();
            let Some(joint_index) = node_to_joint.get(node_index).and_then(|v| *v) else {
                continue;
            };
            let reader =
                channel.reader(|buffer| buffers.get(buffer.index()).map(|data| data.0.as_slice()));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            if times.is_empty() {
                continue;
            }
            if let Some(&last_time) = times.last() {
                max_time = max_time.max(last_time);
            }

            let track = tracks
                .entry(joint_index)
                .or_insert_with(|| JointTrack::new(joint_index));
            if let Some(outputs) = reader.read_outputs() {
                match outputs {
                    ReadOutputs::Translations(values) => {
                        let translations: Vec<[f32; 3]> = values.collect();
                        for (time, value) in times.iter().copied().zip(translations.into_iter()) {
                            track.translation_keys.push(Key {
                                t: time,
                                v: Vec3::new(value[0], value[1], value[2]),
                            });
                        }
                    }
                    ReadOutputs::Rotations(values) => {
                        let rotations: Vec<[f32; 4]> = values.into_f32().collect();
                        for (time, value) in times.iter().copied().zip(rotations.into_iter()) {
                            track.rotation_keys.push(Key {
                                t: time,
                                v: Quat::new(value[0], value[1], value[2], value[3]).normalize(),
                            });
                        }
                    }
                    ReadOutputs::Scales(values) => {
                        let scales: Vec<[f32; 3]> = values.collect();
                        for (time, value) in times.iter().copied().zip(scales.into_iter()) {
                            track.scale_keys.push(Key {
                                t: time,
                                v: Vec3::new(value[0], value[1], value[2]),
                            });
                        }
                    }
                    ReadOutputs::MorphTargetWeights(_) => {}
                }
            }
        }

        if !tracks.is_empty() {
            let mut track_list: Vec<JointTrack> = tracks.into_values().collect();
            track_list.sort_by_key(|track| track.joint_index);
            let clip =
                SkeletalClip::new(animation.name().map(|n| n.to_owned()), max_time, track_list);
            clips.push(clip);
        }
    }
    Ok(clips)
}

fn read_inverse_bind_matrices(
    skin: &gltf::Skin,
    buffers: &[BufferData],
    joint_count: usize,
) -> Result<Vec<Mat4>, GltfError> {
    if skin.inverse_bind_matrices().is_some() {
        let reader =
            skin.reader(|buffer| buffers.get(buffer.index()).map(|data| data.0.as_slice()));
        let matrices = reader
            .read_inverse_bind_matrices()
            .ok_or(GltfError::MissingInverseBindData)?
            .map(mat4_from_array)
            .collect::<Vec<_>>();
        if matrices.len() != joint_count {
            return Err(GltfError::InverseBindCountMismatch {
                expected: joint_count,
                actual: matrices.len(),
            });
        }
        Ok(matrices)
    } else {
        Ok(vec![Mat4::IDENTITY; joint_count])
    }
}

fn mat4_from_array(matrix: [[f32; 4]; 4]) -> Mat4 {
    Mat4::from_cols(
        Vec4::from(matrix[0]),
        Vec4::from(matrix[1]),
        Vec4::from(matrix[2]),
        Vec4::from(matrix[3]),
    )
}

fn build_parent_map(document: &Document) -> Result<Vec<Option<usize>>, GltfError> {
    let count = document.nodes().len();
    let mut parents = vec![None; count];
    let mut children = vec![Vec::new(); count];
    for node in document.nodes() {
        for child in node.children() {
            if parents[child.index()].replace(node.index()).is_some() {
                return Err(GltfError::InvalidHierarchy);
            }
            children[node.index()].push(child.index());
        }
    }
    let mut ready: Vec<_> = (0..count).filter(|&i| parents[i].is_none()).collect();
    let mut visited = 0;
    while let Some(index) = ready.pop() {
        visited += 1;
        ready.extend(children[index].iter().copied());
    }
    if visited != count {
        return Err(GltfError::InvalidHierarchy);
    }
    Ok(parents)
}

fn find_parent_joint(
    node_index: usize,
    node_to_joint: &[Option<usize>],
    parent_map: &[Option<usize>],
) -> Option<usize> {
    let mut current = parent_map.get(node_index).copied().flatten();
    while let Some(parent_node) = current {
        if let Some(joint) = node_to_joint[parent_node] {
            return Some(joint);
        }
        current = parent_map.get(parent_node).copied().flatten();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gltf_joint_order_and_invalid_hierarchy_use_checked_construction() {
        let asset = gltf::Gltf::from_slice(br#"{"asset":{"version":"2.0"},"nodes":[{"translation":[2,0,0]},{"translation":[3,0,0],"children":[0]}],"skins":[{"joints":[0,1]}]}"#).unwrap();
        let skins = load_skins_from_document(&asset.document, &[]).unwrap();
        assert_eq!(skins[0].skeleton.rest_skinning_matrices()[0][3][0], 5.0);
        let cyclic = gltf::Gltf::from_slice(br#"{"asset":{"version":"2.0"},"nodes":[{"children":[1]},{"children":[0]}],"skins":[{"joints":[0,1]}]}"#).unwrap();
        assert!(matches!(
            load_skins_from_document(&cyclic.document, &[]),
            Err(GltfError::InvalidHierarchy)
        ));
    }

    #[test]
    fn document_without_scene_nodes_has_no_skins() {
        let asset = gltf::Gltf::from_slice(br#"{"asset":{"version":"2.0"}}"#)
            .expect("minimal glTF should parse");

        let skins = load_skins_from_document(&asset.document, &[])
            .expect("empty document should not require buffers");

        assert!(skins.is_empty());
    }

    #[test]
    fn importer_exposes_a_domain_error() {
        let missing = std::env::temp_dir().join(format!(
            "cell-missing-animation-asset-{}.gltf",
            std::process::id()
        ));
        let Err(error) = load_skins_from_file(missing) else {
            panic!("missing glTF file should fail");
        };

        assert!(matches!(error, GltfError::Import(_)));
        assert!(error.to_string().starts_with("failed to import glTF:"));
    }
}
