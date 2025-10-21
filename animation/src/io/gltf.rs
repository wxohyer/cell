use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use gltf::Document;
use gltf::animation::util::ReadOutputs;
use gltf::buffer::Data as BufferData;
use math::core::{Mat4, Quat, Vec3, Vec4};

use crate::core::Key;
use crate::skeletal::{Joint, JointPose, JointTrack, SkeletalClip, Skeleton};

pub struct LoadedSkin {
    pub index: usize,
    pub name: Option<String>,
    pub skeleton: Skeleton,
    pub animations: Vec<SkeletalClip>,
}

pub fn load_skins_from_file<P: AsRef<Path>>(path: P) -> Result<Vec<LoadedSkin>> {
    let (document, buffers, _) = gltf::import(path.as_ref())?;
    load_skins_from_document(&document, &buffers)
}

pub fn load_skins_from_document(
    document: &Document,
    buffers: &[BufferData],
) -> Result<Vec<LoadedSkin>> {
    let nodes: Vec<_> = document.nodes().collect();
    if nodes.is_empty() {
        return Ok(Vec::new());
    }
    let parent_map = build_parent_map(document);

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

        let skeleton = Skeleton::new(joints, rest_pose, joint_nodes.clone());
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
) -> Result<Vec<SkeletalClip>> {
    let mut clips = Vec::new();
    for animation in document.animations() {
        let mut tracks: HashMap<usize, JointTrack> = HashMap::new();
        let mut max_time = 0.0f32;

        for channel in animation.channels() {
            let node_index = channel.target().node().index();
            let Some(joint_index) = node_to_joint.get(node_index).and_then(|v| *v) else {
                continue;
            };
            let reader = channel.reader(|buffer| Some(&buffers[buffer.index()]));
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
) -> Result<Vec<Mat4>> {
    if let Some(_) = skin.inverse_bind_matrices() {
        let reader = skin.reader(|buffer| Some(&buffers[buffer.index()]));
        let matrices = reader
            .read_inverse_bind_matrices()
            .context("skin missing inverse bind data")?
            .map(mat4_from_array)
            .collect::<Vec<_>>();
        if matrices.len() != joint_count {
            anyhow::bail!(
                "inverse bind count mismatch: expected {joint_count}, got {}",
                matrices.len()
            );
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

fn build_parent_map(document: &Document) -> Vec<Option<usize>> {
    let mut parents = vec![None; document.nodes().len()];
    for scene in document.scenes() {
        for node in scene.nodes() {
            assign_parent(node, None, &mut parents);
        }
    }
    parents
}

fn assign_parent(node: gltf::Node, parent: Option<usize>, parents: &mut [Option<usize>]) {
    parents[node.index()] = parent;
    for child in node.children() {
        assign_parent(child, Some(node.index()), parents);
    }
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
