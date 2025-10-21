use math::core::{Mat4, Quat, Vec3};

use crate::core::Key;

#[derive(Clone, Debug)]
pub struct JointPose {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl JointPose {
    pub fn identity() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::splat(1.0),
        }
    }

    pub fn to_mat4(&self) -> Mat4 {
        Mat4::compose(self.translation, self.rotation, self.scale)
    }
}

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: Option<String>,
    pub parent: Option<usize>,
    pub inverse_bind: Mat4,
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    joints: Vec<Joint>,
    rest_pose: Vec<JointPose>,
    joint_nodes: Vec<usize>,
}

impl Skeleton {
    pub fn new(joints: Vec<Joint>, rest_pose: Vec<JointPose>, joint_nodes: Vec<usize>) -> Self {
        Self {
            joints,
            rest_pose,
            joint_nodes,
        }
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    pub fn rest_pose(&self) -> &[JointPose] {
        &self.rest_pose
    }

    pub fn joint_nodes(&self) -> &[usize] {
        &self.joint_nodes
    }

    pub fn fill_rest_pose(&self, pose: &mut [JointPose]) {
        for (dst, src) in pose.iter_mut().zip(&self.rest_pose) {
            *dst = src.clone();
        }
    }

    pub fn rest_skinning_matrices(&self) -> Vec<[[f32; 4]; 4]> {
        let pose = self.rest_pose.clone();
        let mut global = vec![Mat4::IDENTITY; self.joints.len()];
        let mut skin = vec![[[0.0; 4]; 4]; self.joints.len()];
        self.compute_global_matrices(&pose, &mut global);
        self.compute_skinning_matrices(&global, &mut skin);
        skin
    }

    pub fn compute_global_matrices(&self, local: &[JointPose], out: &mut [Mat4]) {
        assert_eq!(local.len(), self.joints.len());
        assert_eq!(out.len(), self.joints.len());
        for (index, (joint, pose)) in self.joints.iter().zip(local.iter()).enumerate() {
            let local_mat = pose.to_mat4();
            let global = if let Some(parent) = joint.parent {
                out[parent].mul_mat4(&local_mat)
            } else {
                local_mat
            };
            out[index] = global;
        }
    }

    pub fn compute_skinning_matrices(&self, global: &[Mat4], out: &mut [[[f32; 4]; 4]]) {
        assert_eq!(global.len(), self.joints.len());
        assert_eq!(out.len(), self.joints.len());
        for (i, joint) in self.joints.iter().enumerate() {
            let skin_mat = global[i].mul_mat4(&joint.inverse_bind);
            out[i] = skin_mat.to_cols_array_2d();
        }
    }
}

#[derive(Clone, Debug)]
pub struct JointTrack {
    pub joint_index: usize,
    pub translation_keys: Vec<Key<Vec3>>,
    pub rotation_keys: Vec<Key<Quat>>,
    pub scale_keys: Vec<Key<Vec3>>,
}

impl JointTrack {
    pub fn new(joint_index: usize) -> Self {
        Self {
            joint_index,
            translation_keys: Vec::new(),
            rotation_keys: Vec::new(),
            scale_keys: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SkeletalClip {
    pub name: Option<String>,
    pub duration: f32,
    pub tracks: Vec<JointTrack>,
}

impl SkeletalClip {
    pub fn new(name: Option<String>, duration: f32, tracks: Vec<JointTrack>) -> Self {
        Self {
            name,
            duration,
            tracks,
        }
    }

    pub fn sample(&self, pose: &mut [JointPose], time: f32) {
        let wrapped = if self.duration > 0.0 {
            let mut t = time % self.duration;
            if t < 0.0 {
                t += self.duration;
            }
            t
        } else {
            0.0
        };
        for track in &self.tracks {
            if let Some(p) = pose.get_mut(track.joint_index) {
                if !track.translation_keys.is_empty() {
                    p.translation = sample_vec3(&track.translation_keys, wrapped, p.translation);
                }
                if !track.rotation_keys.is_empty() {
                    p.rotation = sample_quat(&track.rotation_keys, wrapped, p.rotation);
                }
                if !track.scale_keys.is_empty() {
                    p.scale = sample_vec3(&track.scale_keys, wrapped, p.scale);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct SkeletalAnimator {
    skeleton: Skeleton,
    clip: SkeletalClip,
    time: f32,
    looping: bool,
    pose: Vec<JointPose>,
    global_matrices: Vec<Mat4>,
    skin_matrices: Vec<[[f32; 4]; 4]>,
}

impl SkeletalAnimator {
    pub fn new(skeleton: Skeleton, clip: SkeletalClip) -> Self {
        let joint_count = skeleton.joint_count();
        let pose = if skeleton.rest_pose().len() == joint_count {
            skeleton.rest_pose().to_vec()
        } else {
            let mut pose = vec![JointPose::identity(); joint_count];
            skeleton.fill_rest_pose(&mut pose);
            pose
        };
        let global_matrices = vec![Mat4::IDENTITY; joint_count];
        let skin_matrices = vec![[[0.0; 4]; 4]; joint_count];
        let mut animator = Self {
            skeleton,
            clip,
            time: 0.0,
            looping: true,
            pose,
            global_matrices,
            skin_matrices,
        };
        animator.update_matrices(0.0);
        animator
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    pub fn duration(&self) -> f32 {
        self.clip.duration
    }

    pub fn set_time(&mut self, time: f32) {
        self.time = time;
        self.update_matrices(0.0);
    }

    pub fn advance(&mut self, dt: f32) {
        self.update_matrices(dt);
    }

    pub fn matrices(&self) -> &[[[f32; 4]; 4]] {
        &self.skin_matrices
    }

    fn update_matrices(&mut self, dt: f32) {
        if self.clip.duration <= 0.0 {
            self.skeleton
                .compute_global_matrices(&self.pose, &mut self.global_matrices);
            self.skeleton
                .compute_skinning_matrices(&self.global_matrices, &mut self.skin_matrices);
            return;
        }
        let mut time = self.time + dt;
        if self.looping {
            time = time % self.clip.duration;
            if time < 0.0 {
                time += self.clip.duration;
            }
        } else {
            if time < 0.0 {
                time = 0.0;
            }
            if time > self.clip.duration {
                time = self.clip.duration;
            }
        }
        self.time = time;
        self.skeleton.fill_rest_pose(&mut self.pose);
        self.clip.sample(&mut self.pose, time);
        self.skeleton
            .compute_global_matrices(&self.pose, &mut self.global_matrices);
        self.skeleton
            .compute_skinning_matrices(&self.global_matrices, &mut self.skin_matrices);
    }
}

fn sample_vec3(keys: &[Key<Vec3>], time: f32, default: Vec3) -> Vec3 {
    if keys.is_empty() {
        return default;
    }
    if time <= keys[0].t {
        return keys[0].v;
    }
    if time >= keys[keys.len() - 1].t {
        return keys[keys.len() - 1].v;
    }
    for window in keys.windows(2) {
        let a = &window[0];
        let b = &window[1];
        if time >= a.t && time <= b.t {
            let span = (b.t - a.t).max(1.0e-6);
            let alpha = (time - a.t) / span;
            return a.v.lerp(b.v, alpha);
        }
    }
    keys[keys.len() - 1].v
}

fn sample_quat(keys: &[Key<Quat>], time: f32, default: Quat) -> Quat {
    if keys.is_empty() {
        return default;
    }
    if time <= keys[0].t {
        return keys[0].v;
    }
    if time >= keys[keys.len() - 1].t {
        return keys[keys.len() - 1].v;
    }
    for window in keys.windows(2) {
        let a = &window[0];
        let b = &window[1];
        if time >= a.t && time <= b.t {
            let span = (b.t - a.t).max(1.0e-6);
            let alpha = (time - a.t) / span;
            return a.v.slerp(b.v, alpha);
        }
    }
    keys[keys.len() - 1].v
}
