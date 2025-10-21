use math::core::{Mat4, Quat, Vec3};

use crate::core::Key;

/// 最大支持的关节数量，需与着色器保持一致。
pub const MAX_JOINTS: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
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
}

impl Default for JointPose {
    fn default() -> Self {
        Self::identity()
    }
}

#[derive(Clone, Debug)]
pub struct SkeletonJoint {
    pub name: Option<String>,
    pub parent: Option<usize>,
    pub inverse_bind: Mat4,
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    joints: Vec<SkeletonJoint>,
    rest_pose: Vec<JointPose>,
}

impl Skeleton {
    pub fn new(joints: Vec<SkeletonJoint>, rest_pose: Vec<JointPose>) -> Self {
        assert_eq!(
            joints.len(),
            rest_pose.len(),
            "joint count must match rest pose"
        );
        Self { joints, rest_pose }
    }

    pub fn joint_count(&self) -> usize {
        self.joints.len()
    }

    pub fn joints(&self) -> &[SkeletonJoint] {
        &self.joints
    }

    pub fn rest_pose(&self) -> &[JointPose] {
        &self.rest_pose
    }

    pub fn compute_skin_matrices(
        &self,
        local_pose: &[JointPose],
        globals: &mut [Mat4],
        skin_matrices: &mut [Mat4],
        computed: &mut [bool],
    ) {
        assert_eq!(local_pose.len(), self.joints.len(), "pose size mismatch");
        assert_eq!(globals.len(), self.joints.len(), "global size mismatch");
        assert_eq!(skin_matrices.len(), self.joints.len(), "skin size mismatch");
        assert_eq!(computed.len(), self.joints.len(), "flag size mismatch");

        for flag in computed.iter_mut() {
            *flag = false;
        }

        for (index, joint) in self.joints.iter().enumerate() {
            let global = Self::resolve_global(index, self, local_pose, globals, computed);
            skin_matrices[index] = global.mul_mat4(&joint.inverse_bind);
        }
    }

    fn resolve_global(
        index: usize,
        skeleton: &Skeleton,
        local_pose: &[JointPose],
        globals: &mut [Mat4],
        computed: &mut [bool],
    ) -> Mat4 {
        if computed[index] {
            return globals[index];
        }
        let pose = &local_pose[index];
        let local = Mat4::compose(pose.translation, pose.rotation, pose.scale);
        let global = if let Some(parent) = skeleton.joints[index].parent {
            let parent_global =
                Self::resolve_global(parent, skeleton, local_pose, globals, computed);
            parent_global.mul_mat4(&local)
        } else {
            local
        };
        globals[index] = global;
        computed[index] = true;
        global
    }
}

#[derive(Clone)]
pub struct PropertyTrack<T> {
    keys: Vec<Key<T>>,
    interpolation: TrackInterpolation,
}

impl<T> Default for PropertyTrack<T> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            interpolation: TrackInterpolation::Linear,
        }
    }
}

impl<T: Copy + crate::core::Lerp> PropertyTrack<T> {
    pub fn set_keys(&mut self, keys: Vec<Key<T>>, interpolation: TrackInterpolation) {
        self.keys = keys;
        self.interpolation = interpolation;
    }

    pub fn sample(&self, t: f32, default: T) -> T {
        if self.keys.is_empty() {
            return default;
        }
        if self.keys.len() == 1 {
            return self.keys[0].v;
        }
        if t <= self.keys[0].t {
            return self.keys[0].v;
        }
        for window in self.keys.windows(2) {
            let a = &window[0];
            let b = &window[1];
            if t < b.t {
                if self.interpolation == TrackInterpolation::Step
                    || (b.t - a.t).abs() <= f32::EPSILON
                {
                    return a.v;
                }
                let span = b.t - a.t;
                let local_t = ((t - a.t) / span).clamp(0.0, 1.0);
                return crate::core::Lerp::lerp(a.v, b.v, local_t);
            }
        }
        self.keys.last().unwrap().v
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackInterpolation {
    Linear,
    Step,
}

#[derive(Clone, Default)]
pub struct JointTrack {
    translation: PropertyTrack<Vec3>,
    rotation: PropertyTrack<Quat>,
    scale: PropertyTrack<Vec3>,
}

impl JointTrack {
    pub fn set_translation_keys(
        &mut self,
        keys: Vec<Key<Vec3>>,
        interpolation: TrackInterpolation,
    ) {
        self.translation.set_keys(keys, interpolation);
    }

    pub fn set_rotation_keys(&mut self, keys: Vec<Key<Quat>>, interpolation: TrackInterpolation) {
        self.rotation.set_keys(keys, interpolation);
    }

    pub fn set_scale_keys(&mut self, keys: Vec<Key<Vec3>>, interpolation: TrackInterpolation) {
        self.scale.set_keys(keys, interpolation);
    }

    pub fn is_empty(&self) -> bool {
        self.translation.is_empty() && self.rotation.is_empty() && self.scale.is_empty()
    }
}

#[derive(Clone)]
pub struct SkeletonClip {
    name: String,
    duration: f32,
    tracks: Vec<JointTrack>,
}

impl SkeletonClip {
    pub fn new(name: String, duration: f32, tracks: Vec<JointTrack>) -> Self {
        Self {
            name,
            duration,
            tracks,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn duration(&self) -> f32 {
        self.duration
    }

    pub fn joint_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn sample(&self, skeleton: &Skeleton, time: f32, out_pose: &mut [JointPose]) {
        assert_eq!(skeleton.joint_count(), out_pose.len(), "pose size mismatch");
        let clip_time = if self.duration > 0.0 {
            time.rem_euclid(self.duration)
        } else {
            0.0
        };
        for (index, track) in self.tracks.iter().enumerate() {
            let rest = skeleton.rest_pose()[index];
            out_pose[index] = JointPose {
                translation: track.translation.sample(clip_time, rest.translation),
                rotation: track.rotation.sample(clip_time, rest.rotation),
                scale: track.scale.sample(clip_time, rest.scale),
            };
        }
    }
}
