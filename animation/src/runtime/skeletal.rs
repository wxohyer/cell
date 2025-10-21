use crate::core::{Key, Lerp};
use math::core::{Mat4, Quat, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct JointPose {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl JointPose {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::splat(1.0),
    };

    pub fn to_mat4(&self) -> Mat4 {
        Mat4::compose(self.translation, self.rotation, self.scale)
    }
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    parents: Vec<Option<usize>>,
    inverse_bind_matrices: Vec<Mat4>,
    rest_pose: Vec<JointPose>,
}

impl Skeleton {
    pub fn new(
        parents: Vec<Option<usize>>,
        inverse_bind_matrices: Vec<Mat4>,
        rest_pose: Vec<JointPose>,
    ) -> Self {
        let joint_count = parents.len();
        assert_eq!(inverse_bind_matrices.len(), joint_count);
        assert_eq!(rest_pose.len(), joint_count);
        Self {
            parents,
            inverse_bind_matrices,
            rest_pose,
        }
    }

    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }

    pub fn parents(&self) -> &[Option<usize>] {
        &self.parents
    }

    pub fn inverse_bind_matrices(&self) -> &[Mat4] {
        &self.inverse_bind_matrices
    }

    pub fn rest_pose(&self) -> &[JointPose] {
        &self.rest_pose
    }
}

#[derive(Clone, Debug)]
pub struct SkeletonPose {
    joints: Vec<JointPose>,
}

impl SkeletonPose {
    pub fn from_rest(skeleton: &Skeleton) -> Self {
        Self {
            joints: skeleton.rest_pose.clone(),
        }
    }

    pub fn joints(&self) -> &[JointPose] {
        &self.joints
    }

    pub fn joints_mut(&mut self) -> &mut [JointPose] {
        &mut self.joints
    }
}

#[derive(Clone, Copy, Debug)]
pub enum InterpolationMode {
    Linear,
    Step,
}

#[derive(Clone, Debug)]
pub struct Track<T> {
    pub keys: Vec<Key<T>>,
    pub interpolation: InterpolationMode,
}

impl<T> Default for Track<T> {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            interpolation: InterpolationMode::Linear,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct JointTrack {
    pub translation: Option<Track<Vec3>>,
    pub rotation: Option<Track<Quat>>,
    pub scale: Option<Track<Vec3>>,
}

impl JointTrack {
    pub fn is_empty(&self) -> bool {
        self.translation
            .as_ref()
            .map(|t| t.keys.is_empty())
            .unwrap_or(true)
            && self
                .rotation
                .as_ref()
                .map(|r| r.keys.is_empty())
                .unwrap_or(true)
            && self
                .scale
                .as_ref()
                .map(|s| s.keys.is_empty())
                .unwrap_or(true)
    }
}

#[derive(Clone, Debug)]
pub struct SkeletonAnimationClip {
    pub name: Option<String>,
    duration: f32,
    tracks: Vec<Option<JointTrack>>,
}

impl SkeletonAnimationClip {
    pub fn new(name: Option<String>, duration: f32, joint_count: usize) -> Self {
        Self {
            name,
            duration: duration.max(0.0),
            tracks: vec![None; joint_count],
        }
    }

    pub fn duration(&self) -> f32 {
        self.duration
    }

    pub fn tracks(&self) -> &[Option<JointTrack>] {
        &self.tracks
    }

    pub fn tracks_mut(&mut self) -> &mut [Option<JointTrack>] {
        &mut self.tracks
    }

    pub fn set_duration(&mut self, duration: f32) {
        self.duration = duration.max(0.0);
    }

    pub fn set_name(&mut self, name: Option<String>) {
        self.name = name;
    }

    pub fn ensure_track(&mut self, index: usize) -> &mut JointTrack {
        assert!(index < self.tracks.len(), "track index out of bounds");
        if self.tracks[index].is_none() {
            self.tracks[index] = Some(JointTrack::default());
        }
        self.tracks[index].as_mut().unwrap()
    }

    pub fn set_track(&mut self, index: usize, track: JointTrack) {
        if index < self.tracks.len() {
            self.tracks[index] = Some(track);
        }
    }
}

pub struct SkeletonAnimator {
    skeleton: Skeleton,
    pose: SkeletonPose,
    clip: SkeletonAnimationClip,
    time: f32,
    looping: bool,
    global_matrices: Vec<Mat4>,
    skin_matrices: Vec<Mat4>,
}

impl SkeletonAnimator {
    pub fn new(skeleton: Skeleton, clip: SkeletonAnimationClip) -> Self {
        let joint_count = skeleton.joint_count();
        let pose = SkeletonPose::from_rest(&skeleton);
        let mut animator = Self {
            skeleton,
            pose,
            clip,
            time: 0.0,
            looping: true,
            global_matrices: vec![Mat4::IDENTITY; joint_count],
            skin_matrices: vec![Mat4::IDENTITY; joint_count],
        };
        animator.update_pose(0.0);
        animator
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn clip(&self) -> &SkeletonAnimationClip {
        &self.clip
    }

    pub fn pose(&self) -> &SkeletonPose {
        &self.pose
    }

    pub fn pose_mut(&mut self) -> &mut SkeletonPose {
        &mut self.pose
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    pub fn reset(&mut self) {
        self.time = 0.0;
        self.pose = SkeletonPose::from_rest(&self.skeleton);
        self.update_pose(0.0);
    }

    pub fn advance(&mut self, dt: f32) {
        if self.clip.duration() <= 0.0 {
            return;
        }
        self.time += dt;
        let duration = self.clip.duration();
        let mut local = self.time;
        if self.looping && duration > 0.0 {
            local = (local % duration + duration) % duration;
        } else {
            local = local.clamp(0.0, duration);
        }
        self.time = local;
        self.update_pose(local);
    }

    pub fn evaluate(&mut self, time: f32) {
        let duration = self.clip.duration();
        let mut local = time;
        if self.looping && duration > 0.0 {
            local = (local % duration + duration) % duration;
        } else if duration > 0.0 {
            local = local.clamp(0.0, duration);
        }
        self.time = local;
        self.update_pose(local);
    }

    pub fn current_time(&self) -> f32 {
        self.time
    }

    pub fn skin_matrices(&self) -> &[Mat4] {
        &self.skin_matrices
    }

    fn update_pose(&mut self, time: f32) {
        let duration = self.clip.duration();
        let local_time = if duration > 0.0 {
            time.min(duration)
        } else {
            0.0
        };
        for (index, pose) in self.pose.joints_mut().iter_mut().enumerate() {
            let rest = self.skeleton.rest_pose()[index];
            let mut result = rest;
            if let Some(track) = self.clip.tracks[index].as_ref() {
                if let Some(t_track) = track.translation.as_ref() {
                    result.translation = sample_track(t_track, local_time, rest.translation);
                }
                if let Some(r_track) = track.rotation.as_ref() {
                    result.rotation = sample_track(r_track, local_time, rest.rotation);
                }
                if let Some(s_track) = track.scale.as_ref() {
                    result.scale = sample_track(s_track, local_time, rest.scale);
                }
            }
            *pose = result;
        }
        self.rebuild_matrices();
    }

    fn rebuild_matrices(&mut self) {
        for (index, pose) in self.pose.joints().iter().enumerate() {
            let local = pose.to_mat4();
            let global = if let Some(parent) = self.skeleton.parents()[index] {
                self.global_matrices[parent].mul_mat4(&local)
            } else {
                local
            };
            self.global_matrices[index] = global;
            self.skin_matrices[index] =
                global.mul_mat4(&self.skeleton.inverse_bind_matrices()[index]);
        }
    }
}

fn sample_track<T: Copy + Lerp>(track: &Track<T>, time: f32, default: T) -> T {
    if track.keys.is_empty() {
        return default;
    }
    if track.keys.len() == 1 {
        return track.keys[0].v;
    }
    match track.interpolation {
        InterpolationMode::Step => sample_step(&track.keys, time),
        InterpolationMode::Linear => sample_linear(&track.keys, time),
    }
}

fn sample_step<T: Copy>(keys: &[Key<T>], time: f32) -> T {
    if time <= keys[0].t {
        return keys[0].v;
    }
    for window in keys.windows(2) {
        if time < window[1].t {
            return window[0].v;
        }
    }
    keys.last().unwrap().v
}

fn sample_linear<T: Copy + Lerp>(keys: &[Key<T>], time: f32) -> T {
    if time <= keys[0].t {
        return keys[0].v;
    }
    if time >= keys.last().unwrap().t {
        return keys.last().unwrap().v;
    }
    for window in keys.windows(2) {
        if time <= window[1].t {
            let start = &window[0];
            let end = &window[1];
            let span = end.t - start.t;
            let ratio = if span.abs() <= f32::EPSILON {
                0.0
            } else {
                (time - start.t) / span
            };
            return T::lerp(start.v, end.v, ratio.clamp(0.0, 1.0));
        }
    }
    keys.last().unwrap().v
}
