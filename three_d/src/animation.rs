//! Platform-independent node animation clips and per-instance playback.
//!
//! The clip data is deliberately independent of glTF, the editor and the renderer. Importers
//! convert source accessors into these validated channels; a scene instance owns only a playback
//! cursor and a sampled pose, so playing or seeking never changes Project author state.

use crate::{asset::LocalId, document::SceneTransform};
use serde::{Deserialize, Serialize};

pub const MAX_CLIP_TRACKS: usize = 16_384;
pub const MAX_KEYS_PER_CHANNEL: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopMode {
    Once,
    Loop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationChannel {
    pub interpolation: Interpolation,
    pub components: u8,
    pub times: Vec<f64>,
    /// Values are flattened by key (`components` values per key). Cubic channels use the
    /// glTF order: in-tangent, value, out-tangent for each key.
    pub values: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_tangents: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_tangents: Option<Vec<f64>>,
}

impl AnimationChannel {
    /// glTF LINEAR rotations follow the shortest quaternion arc, unlike vector channels.
    /// STEP and CUBICSPLINE retain their authored interpolation; spline tangents must not be
    /// sign-flipped independently of their keys. Every resulting rotation is normalized.
    fn sample_rotation(&self, time: f64) -> Result<[f64; 4], AnimationError> {
        self.validate()?;
        if self.components != 4 {
            return Err(AnimationError::InvalidChannel);
        }
        let normalize = |mut value: [f64; 4]| {
            let length = value.iter().map(|v| v * v).sum::<f64>().sqrt();
            if !length.is_finite() || length < 1e-12 {
                return Err(AnimationError::InvalidRotation);
            }
            for component in &mut value {
                *component /= length;
            }
            Ok(value)
        };
        if self.interpolation != Interpolation::Linear
            || time <= self.times[0]
            || time >= *self.times.last().unwrap()
        {
            let value = self.sample(time)?;
            return normalize(std::array::from_fn(|i| value[i]));
        }
        let right = self.times.partition_point(|key| *key <= time);
        let left = right - 1;
        let a = normalize(std::array::from_fn(|i| self.values[left * 4 + i]))?;
        let mut b = normalize(std::array::from_fn(|i| self.values[right * 4 + i]))?;
        let mut dot: f64 = a.iter().zip(b).map(|(a, b)| a * b).sum();
        // q and -q encode the same orientation. Align hemispheres before interpolation so
        // an exporter sign change cannot produce a backward revolution or a zero quaternion.
        if dot < 0. {
            b = b.map(|value| -value);
            dot = -dot;
        }
        let u = (time - self.times[left]) / (self.times[right] - self.times[left]);
        let (wa, wb) = if dot > 0.9995 {
            (1. - u, u)
        } else {
            let angle = dot.clamp(0., 1.).acos();
            let denominator = angle.sin();
            (
                ((1. - u) * angle).sin() / denominator,
                (u * angle).sin() / denominator,
            )
        };
        normalize(std::array::from_fn(|i| a[i] * wa + b[i] * wb))
    }

    pub fn validate(&self) -> Result<(), AnimationError> {
        let components = usize::from(self.components);
        if !(1..=4).contains(&components)
            || self.times.is_empty()
            || self.times.len() > MAX_KEYS_PER_CHANNEL
            || self.times.iter().any(|v| !v.is_finite() || *v < 0.)
            || self.times.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(AnimationError::InvalidChannel);
        }
        let expected = self.times.len() * components;
        match self.interpolation {
            Interpolation::CubicSpline => {
                if self.values.len() != expected
                    || self
                        .in_tangents
                        .as_ref()
                        .is_none_or(|v| v.len() != expected)
                    || self
                        .out_tangents
                        .as_ref()
                        .is_none_or(|v| v.len() != expected)
                {
                    return Err(AnimationError::InvalidChannel);
                }
            }
            Interpolation::Step | Interpolation::Linear => {
                if self.values.len() != expected
                    || self.in_tangents.is_some()
                    || self.out_tangents.is_some()
                {
                    return Err(AnimationError::InvalidChannel);
                }
            }
        }
        if self
            .values
            .iter()
            .chain(self.in_tangents.iter().flatten())
            .chain(self.out_tangents.iter().flatten())
            .any(|v| !v.is_finite())
        {
            return Err(AnimationError::NonFinite);
        }
        Ok(())
    }

    pub fn sample(&self, time: f64) -> Result<Vec<f64>, AnimationError> {
        self.validate()?;
        let components = usize::from(self.components);
        let end = *self.times.last().unwrap();
        if time <= self.times[0] {
            return Ok(self.values[..components].to_vec());
        }
        if time >= end {
            let start = (self.times.len() - 1) * components;
            return Ok(self.values[start..start + components].to_vec());
        }
        let right = self.times.partition_point(|key| *key <= time);
        let left = right - 1;
        let t0 = self.times[left];
        let t1 = self.times[right];
        let u = (time - t0) / (t1 - t0);
        let offset = left * components;
        let next = right * components;
        match self.interpolation {
            Interpolation::Step => Ok(self.values[offset..offset + components].to_vec()),
            Interpolation::Linear => Ok((0..components)
                .map(|i| self.values[offset + i] * (1. - u) + self.values[next + i] * u)
                .collect()),
            Interpolation::CubicSpline => {
                let in_tangents = self.in_tangents.as_ref().unwrap();
                let out_tangents = self.out_tangents.as_ref().unwrap();
                let dt = t1 - t0;
                let u2 = u * u;
                let u3 = u2 * u;
                let h00 = 2. * u3 - 3. * u2 + 1.;
                let h10 = u3 - 2. * u2 + u;
                let h01 = -2. * u3 + 3. * u2;
                let h11 = u3 - u2;
                Ok((0..components)
                    .map(|i| {
                        h00 * self.values[offset + i]
                            + h10 * dt * out_tangents[offset + i]
                            + h01 * self.values[next + i]
                            + h11 * dt * in_tangents[next + i]
                    })
                    .collect())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeAnimationTrack {
    pub node: LocalId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<AnimationChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<AnimationChannel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<AnimationChannel>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f64,
    pub tracks: Vec<NodeAnimationTrack>,
}

/// Canonical top-level animation resource. It owns no mesh or project references; a scene
/// Animator binds the clip by AssetId and the runtime samples it against a Model node graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimationAsset {
    pub clip: AnimationClip,
}

impl AnimationAsset {
    pub fn validate(&self) -> Result<(), AnimationError> {
        self.clip.validate()
    }
}

impl AnimationClip {
    pub fn validate(&self) -> Result<(), AnimationError> {
        if self.name.trim().is_empty()
            || self.name.len() > 256
            || self.name.chars().any(char::is_control)
            || !self.duration.is_finite()
            || self.duration < 0.
            || self.tracks.len() > MAX_CLIP_TRACKS
        {
            return Err(AnimationError::InvalidClip);
        }
        let mut nodes = std::collections::BTreeSet::new();
        for track in &self.tracks {
            if !nodes.insert(&track.node)
                || track.translation.is_none() && track.rotation.is_none() && track.scale.is_none()
            {
                return Err(AnimationError::InvalidClip);
            }
            for (channel, width) in [
                (&track.translation, 3),
                (&track.rotation, 4),
                (&track.scale, 3),
            ] {
                let Some(channel) = channel else { continue };
                if channel.components != width {
                    return Err(AnimationError::InvalidChannel);
                }
                channel.validate()?;
                if channel.times.last().copied().unwrap_or(0.) > self.duration + f64::EPSILON {
                    return Err(AnimationError::InvalidClip);
                }
            }
        }
        Ok(())
    }

    /// Apply a sampled node pose to a caller-owned disposable Model descriptor.
    /// Targets and samples are validated before any transform changes. Author Models
    /// remain immutable when callers clone their descriptor before invoking this helper.
    pub fn apply_model_pose(
        &self,
        model: &mut crate::asset::ModelAsset,
        time: f64,
    ) -> Result<(), AnimationError> {
        let nodes = model
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (&node.id, index))
            .collect::<std::collections::BTreeMap<_, _>>();
        if self
            .tracks
            .iter()
            .any(|track| !nodes.contains_key(&track.node))
        {
            return Err(AnimationError::InvalidClip);
        }
        let samples = self.sample(time, |id| {
            let transform = model.nodes[nodes[id]].transform;
            SceneTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            }
        })?;
        let transforms = samples
            .into_iter()
            .map(|sample| {
                (
                    nodes[&sample.node],
                    crate::asset::Transform {
                        translation: sample.transform.translation,
                        rotation: sample.transform.rotation,
                        scale: sample.transform.scale,
                    },
                )
            })
            .collect::<Vec<_>>();
        for (index, transform) in transforms {
            model.nodes[index].transform = transform;
        }
        Ok(())
    }

    pub fn sample(
        &self,
        time: f64,
        rest: impl Fn(&LocalId) -> SceneTransform,
    ) -> Result<Vec<SampledNode>, AnimationError> {
        self.validate()?;
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        self.tracks
            .iter()
            .map(|track| {
                let mut transform = rest(&track.node);
                if let Some(channel) = &track.translation {
                    let value = channel.sample(time)?;
                    transform.translation.copy_from_slice(&value[..3]);
                }
                if let Some(channel) = &track.rotation {
                    transform.rotation = channel.sample_rotation(time)?;
                }
                if let Some(channel) = &track.scale {
                    let value = channel.sample(time)?;
                    transform.scale.copy_from_slice(&value[..3]);
                }
                Ok(SampledNode {
                    node: track.node.clone(),
                    transform,
                })
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SampledNode {
    pub node: LocalId,
    pub transform: SceneTransform,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AnimationError {
    #[error("invalid animation channel")]
    InvalidChannel,
    #[error("animation contains a non-finite value")]
    NonFinite,
    #[error("invalid animation clip")]
    InvalidClip,
    #[error("invalid animation time")]
    InvalidTime,
    #[error("invalid animated rotation")]
    InvalidRotation,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackSession {
    pub time: f64,
    pub speed: f64,
    pub loop_mode: LoopMode,
    pub playing: bool,
}

impl Default for PlaybackSession {
    fn default() -> Self {
        Self {
            time: 0.,
            speed: 1.,
            loop_mode: LoopMode::Loop,
            playing: false,
        }
    }
}

impl PlaybackSession {
    pub fn play(&mut self) {
        self.playing = true;
    }
    pub fn pause(&mut self) {
        self.playing = false;
    }
    pub fn seek(&mut self, clip: &AnimationClip, time: f64) -> Result<(), AnimationError> {
        clip.validate()?;
        if !time.is_finite() || time < 0. {
            return Err(AnimationError::InvalidTime);
        }
        self.time = match self.loop_mode {
            LoopMode::Once => time.min(clip.duration),
            LoopMode::Loop if clip.duration > 0. => time % clip.duration,
            LoopMode::Loop => 0.,
        };
        Ok(())
    }
    pub fn step(&mut self, clip: &AnimationClip, seconds: f64) -> Result<(), AnimationError> {
        self.advance(clip, seconds)
    }
    pub fn update(&mut self, clip: &AnimationClip, dt: f64) -> Result<(), AnimationError> {
        if !dt.is_finite() || dt < 0. {
            return Err(AnimationError::InvalidTime);
        }
        if self.playing {
            self.advance(clip, dt * self.speed)?;
        }
        Ok(())
    }
    fn advance(&mut self, clip: &AnimationClip, delta: f64) -> Result<(), AnimationError> {
        clip.validate()?;
        if !delta.is_finite() || delta < 0. || !self.speed.is_finite() || self.speed < 0. {
            return Err(AnimationError::InvalidTime);
        }
        let next = self.time + delta;
        self.time = match self.loop_mode {
            LoopMode::Once => next.min(clip.duration),
            LoopMode::Loop if clip.duration > 0. => next % clip.duration,
            LoopMode::Loop => 0.,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> LocalId {
        LocalId::new("piston").unwrap()
    }
    fn rest(_: &LocalId) -> SceneTransform {
        SceneTransform::default()
    }
    fn channel(interpolation: Interpolation) -> AnimationChannel {
        AnimationChannel {
            interpolation,
            components: 3,
            times: vec![0., 1.],
            values: vec![0., 0., 0., 10., 20., 30.],
            in_tangents: None,
            out_tangents: None,
        }
    }
    fn clip(channel: AnimationChannel) -> AnimationClip {
        AnimationClip {
            name: "cycle".into(),
            duration: 1.,
            tracks: vec![NodeAnimationTrack {
                node: node(),
                translation: Some(channel),
                rotation: None,
                scale: None,
            }],
        }
    }

    fn rotation_clip(values: [[f64; 4]; 2], interpolation: Interpolation) -> AnimationClip {
        AnimationClip {
            name: "rotation".into(),
            duration: 1.,
            tracks: vec![NodeAnimationTrack {
                node: node(),
                translation: None,
                rotation: Some(AnimationChannel {
                    interpolation,
                    components: 4,
                    times: vec![0., 1.],
                    values: values.into_iter().flatten().collect(),
                    in_tangents: (interpolation == Interpolation::CubicSpline).then(|| vec![0.; 8]),
                    out_tangents: (interpolation == Interpolation::CubicSpline)
                        .then(|| vec![0.; 8]),
                }),
                scale: None,
            }],
        }
    }

    fn rotation_at(clip: &AnimationClip, time: f64) -> [f64; 4] {
        clip.sample(time, rest).unwrap()[0].transform.rotation
    }

    fn assert_rotation_close(actual: [f64; 4], expected: [f64; 4]) {
        let dot: f64 = actual.iter().zip(expected).map(|(a, b)| a * b).sum();
        assert!((dot.abs() - 1.).abs() < 1e-12, "{actual:?} != {expected:?}");
        let length_squared: f64 = actual.iter().map(|value| value * value).sum();
        assert!((length_squared - 1.).abs() < 1e-12);
    }

    #[test]
    fn linear_rotation_uses_spherical_speed_and_equivalent_hemispheres() {
        let angle = std::f64::consts::PI / 3.;
        let end = [0., 0., angle.sin(), angle.cos()]; // 120 degrees around Z
        for sign in [1., -1.] {
            let clip = rotation_clip(
                [[0., 0., 0., 1.], end.map(|v| v * sign)],
                Interpolation::Linear,
            );
            for time in [0., 0.25, 0.5, 0.75, 1.] {
                assert_rotation_close(
                    rotation_at(&clip, time),
                    [0., 0., (angle * time).sin(), (angle * time).cos()],
                );
            }
        }
        let equivalent =
            rotation_clip([[0., 0., 0., 1.], [0., 0., 0., -1.]], Interpolation::Linear);
        for time in [0., 0.499999, 0.5, 0.500001, 1.] {
            assert_rotation_close(rotation_at(&equivalent, time), [0., 0., 0., 1.]);
        }
    }

    #[test]
    fn engine_intake_compression_sign_change_remains_continuous_without_rewriting_keys() {
        // The actual Cycle_720 / MECH_Crankshaft boundary from the user's GLB. At the
        // midpoint naive component lerp nearly cancels and rotates back to zero degrees.
        let mut clip = rotation_clip(
            [
                [0., 0., -0.9996573328971864, 0.026176992803812027],
                [-0., -0., 1., 4.3711388286737935e-8],
            ],
            Interpolation::Linear,
        );
        clip.duration = 8.;
        clip.tracks[0].rotation.as_mut().unwrap().times = vec![1.9666666984558103, 2.];
        let before = serde_json::to_vec(&clip).unwrap();
        let mut previous = None::<[f64; 2]>;
        for step in 0..=60 {
            let time = 1.9666666984558103 + (2. - 1.9666666984558103) * f64::from(step) / 60.;
            let q = rotation_at(&clip, time);
            let x_axis = [1. - 2. * q[2] * q[2], 2. * q[2] * q[3]];
            assert!(
                x_axis[0] < -0.998,
                "spurious half-revolution at {time}: {q:?}"
            );
            if let Some(previous) = previous {
                let cross = previous[0] * x_axis[1] - previous[1] * x_axis[0];
                let dot = previous[0] * x_axis[0] + previous[1] * x_axis[1];
                let delta = cross.atan2(dot);
                assert!(
                    (-0.00088..-0.00086).contains(&delta),
                    "nonuniform/backward rotation at {time}: {delta}"
                );
            }
            previous = Some(x_axis);
        }
        assert_eq!(serde_json::to_vec(&clip).unwrap(), before);
    }

    #[test]
    fn step_and_cubic_rotation_preserve_authored_interpolation() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let values = [[0., 0., 0., 1.], [-s, 0., 0., -s]];
        let step = rotation_clip(values, Interpolation::Step);
        assert_rotation_close(rotation_at(&step, 0.999), values[0]);
        assert_rotation_close(rotation_at(&step, 1.), values[1]);
        // Cubic control points retain their signed coordinates; shortest-path correction
        // applies only to LINEAR, not to the Hermite curve authored by an exporter.
        let cubic = rotation_clip(values, Interpolation::CubicSpline);
        let half_angle = -3. * std::f64::consts::PI / 8.;
        assert_rotation_close(
            rotation_at(&cubic, 0.5),
            [half_angle.sin(), 0., 0., half_angle.cos()],
        );
    }

    #[test]
    fn step_linear_and_cubic_channels_sample_at_shared_clip_time() {
        assert_eq!(
            channel(Interpolation::Step).sample(0.5).unwrap(),
            vec![0., 0., 0.]
        );
        assert_eq!(
            channel(Interpolation::Linear).sample(0.5).unwrap(),
            vec![5., 10., 15.]
        );
        let cubic = AnimationChannel {
            interpolation: Interpolation::CubicSpline,
            components: 3,
            times: vec![0., 1.],
            values: vec![0., 0., 0., 10., 20., 30.],
            in_tangents: Some(vec![0.; 6]),
            out_tangents: Some(vec![0.; 6]),
        };
        assert_eq!(cubic.sample(0.5).unwrap(), vec![5., 10., 15.]);
    }

    #[test]
    fn node_channels_reject_wrong_width_before_sampling() {
        let mut short = channel(Interpolation::Linear);
        short.components = 2;
        short.values.truncate(4);
        short.validate().unwrap();
        let mut invalid = clip(short);
        assert_eq!(
            invalid.sample(0., rest),
            Err(AnimationError::InvalidChannel)
        );
        let track = &mut invalid.tracks[0];
        track.scale = track.translation.take();
        assert_eq!(invalid.validate(), Err(AnimationError::InvalidChannel));
        invalid.tracks[0].scale = None;
        invalid.tracks[0].rotation = Some(channel(Interpolation::Linear));
        assert_eq!(invalid.validate(), Err(AnimationError::InvalidChannel));
    }

    #[test]
    fn playback_loop_once_seek_pause_and_step_are_instance_local() {
        let clip = clip(channel(Interpolation::Linear));
        let mut a = PlaybackSession::default();
        let mut b = PlaybackSession::default();
        a.play();
        b.play();
        b.loop_mode = LoopMode::Once;
        a.update(&clip, 1.25).unwrap();
        b.update(&clip, 1.25).unwrap();
        assert_eq!(a.time, 0.25);
        assert_eq!(b.time, 1.);
        a.pause();
        a.step(&clip, 0.25).unwrap();
        assert_eq!(a.time, 0.5);
        let pose = clip.sample(a.time, rest).unwrap();
        assert_eq!(pose[0].transform.translation, [5., 10., 15.]);
    }
}
