//! Historical S7 courseware fixture, compiled only for tests or explicit acceptance builds.
//! Lesson mechanics and teaching timing are not part of the Cell 3D runtime API.

use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Intake,
    Compression,
    Power,
    Exhaust,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FourStrokeMechanism {
    pub crank_radius: f64,
    pub connecting_rod: f64,
    pub crank_center_z: f64,
    pub phase_offset_degrees: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MechanismPose {
    pub angle_degrees: f64,
    pub piston_z: f64,
    pub crank_pin: [f64; 3],
    pub connecting_rod_angle: f64,
    pub intake_valve_lift: f64,
    pub exhaust_valve_lift: f64,
    pub stroke: Stroke,
}

impl FourStrokeMechanism {
    pub fn validate(&self) -> Result<(), MechanicalError> {
        if !self.crank_radius.is_finite()
            || !self.connecting_rod.is_finite()
            || !self.crank_center_z.is_finite()
            || !self.phase_offset_degrees.is_finite()
            || self.crank_radius <= 0.
            || self.connecting_rod <= self.crank_radius
        {
            return Err(MechanicalError::Geometry);
        }
        Ok(())
    }

    pub fn pose_at_angle(&self, angle_degrees: f64) -> Result<MechanismPose, MechanicalError> {
        self.validate()?;
        if !angle_degrees.is_finite() {
            return Err(MechanicalError::Angle);
        }
        let angle = (angle_degrees + self.phase_offset_degrees).rem_euclid(720.);
        let radians = angle.to_radians();
        let crank_pin = [
            self.crank_radius * radians.cos(),
            0.,
            self.crank_center_z + self.crank_radius * radians.sin(),
        ];
        let horizontal = crank_pin[0];
        let vertical = (self.connecting_rod.powi(2) - horizontal.powi(2)).sqrt();
        let piston_z = self.crank_center_z + vertical + self.crank_radius * radians.sin();
        let rod_angle = horizontal.atan2(vertical);
        let phase = angle.rem_euclid(720.);
        let stroke = match phase {
            p if p < 180. => Stroke::Intake,
            p if p < 360. => Stroke::Compression,
            p if p < 540. => Stroke::Power,
            _ => Stroke::Exhaust,
        };
        let intake_valve_lift = if matches!(stroke, Stroke::Intake) {
            (PI * phase / 180.).sin().max(0.)
        } else {
            0.
        };
        let exhaust_valve_lift = if matches!(stroke, Stroke::Exhaust) {
            (PI * (phase - 540.) / 180.).sin().max(0.)
        } else {
            0.
        };
        Ok(MechanismPose {
            angle_degrees: phase,
            piston_z,
            crank_pin,
            connecting_rod_angle: rod_angle,
            intake_valve_lift,
            exhaust_valve_lift,
            stroke,
        })
    }

    pub fn pose_at_time(
        &self,
        seconds: f64,
        cycle_seconds: f64,
    ) -> Result<MechanismPose, MechanicalError> {
        if !seconds.is_finite() || seconds < 0. || !cycle_seconds.is_finite() || cycle_seconds <= 0.
        {
            return Err(MechanicalError::Time);
        }
        self.pose_at_angle(seconds.rem_euclid(cycle_seconds) / cycle_seconds * 720.)
    }

    /// Build a deterministic teaching clip for the rigid mechanism roots. The clip uses the
    /// same 175-frame/7-second cycle as the source Blender animation, but stores only supported
    /// node TRS tracks; gas shape keys, text, sparks and material animation are excluded.
    pub fn teaching_clip(
        &self,
        cycle_seconds: f64,
    ) -> Result<cell_3d::animation::AnimationClip, MechanicalError> {
        if !cycle_seconds.is_finite() || cycle_seconds <= 0. {
            return Err(MechanicalError::Time);
        }
        let angles = [0., 180., 360., 540., 720.];
        let times: Vec<_> = angles
            .iter()
            .map(|angle| angle / 720. * cycle_seconds)
            .collect();
        let poses: Vec<_> = angles
            .iter()
            .map(|angle| self.pose_at_angle(*angle))
            .collect::<Result<_, _>>()?;
        let translation =
            |node: &str, values: Vec<[f64; 3]>| cell_3d::animation::NodeAnimationTrack {
                node: cell_3d::asset::LocalId::new(node).unwrap(),
                translation: Some(cell_3d::animation::AnimationChannel {
                    interpolation: cell_3d::animation::Interpolation::Linear,
                    components: 3,
                    times: times.clone(),
                    values: values.into_iter().flatten().collect(),
                    in_tangents: None,
                    out_tangents: None,
                }),
                rotation: None,
                scale: None,
            };
        let rotation = |node: &str, values: Vec<[f64; 4]>| cell_3d::animation::NodeAnimationTrack {
            node: cell_3d::asset::LocalId::new(node).unwrap(),
            translation: None,
            rotation: Some(cell_3d::animation::AnimationChannel {
                interpolation: cell_3d::animation::Interpolation::Linear,
                components: 4,
                times: times.clone(),
                values: values.into_iter().flatten().collect(),
                in_tangents: None,
                out_tangents: None,
            }),
            scale: None,
        };
        let rod_angles: Vec<[f64; 4]> = poses
            .iter()
            .map(|pose| {
                [
                    0.,
                    (pose.connecting_rod_angle / 2.).sin(),
                    0.,
                    (pose.connecting_rod_angle / 2.).cos(),
                ]
            })
            .collect();
        let crank_angles: Vec<[f64; 4]> = angles
            .iter()
            .map(|angle| {
                let radians = angle.to_radians() / 2.;
                [0., 0., radians.sin(), radians.cos()]
            })
            .collect();
        let tracks = vec![
            translation(
                "piston",
                poses.iter().map(|pose| [0., 0., pose.piston_z]).collect(),
            ),
            rotation("connecting_rod", rod_angles),
            rotation("crankshaft", crank_angles),
            translation(
                "intake_valve",
                poses
                    .iter()
                    .map(|pose| [0., 0., pose.intake_valve_lift])
                    .collect(),
            ),
            translation(
                "exhaust_valve",
                poses
                    .iter()
                    .map(|pose| [0., 0., pose.exhaust_valve_lift])
                    .collect(),
            ),
        ];
        let clip = cell_3d::animation::AnimationClip {
            name: "Four-Stroke 720°".into(),
            duration: cycle_seconds,
            tracks,
        };
        clip.validate().map_err(|_| MechanicalError::Geometry)?;
        Ok(clip)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MechanicalError {
    Geometry,
    Angle,
    Time,
}

impl std::fmt::Display for MechanicalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Geometry => "invalid mechanism geometry",
            Self::Angle => "invalid crank angle",
            Self::Time => "invalid teaching time",
        })
    }
}

impl std::error::Error for MechanicalError {}

#[cfg(test)]
mod tests {
    use super::*;
    fn engine() -> FourStrokeMechanism {
        FourStrokeMechanism {
            crank_radius: 0.95,
            connecting_rod: 3.4,
            crank_center_z: 0.8,
            phase_offset_degrees: 53.,
        }
    }
    #[test]
    fn four_strokes_share_one_720_degree_clock_and_keep_the_rod_constraint() {
        let e = engine();
        let mut poses = Vec::new();
        for angle in [0., 180., 360., 540., 720.] {
            poses.push(e.pose_at_angle(angle).unwrap());
        }
        assert_eq!(poses[0].stroke, Stroke::Intake);
        assert_eq!(poses[1].stroke, Stroke::Compression);
        assert_eq!(poses[2].stroke, Stroke::Power);
        assert_eq!(poses[3].stroke, Stroke::Exhaust);
        assert_eq!(poses[0].piston_z, poses[4].piston_z);
        for pose in poses {
            let dx = pose.piston_z - pose.crank_pin[2];
            let horizontal = pose.crank_pin[0];
            assert!((dx * dx + horizontal * horizontal - e.connecting_rod.powi(2)).abs() < 1e-9);
        }
    }
    #[test]
    fn teaching_time_loops_without_author_state_and_rejects_invalid_inputs() {
        let e = engine();
        assert_eq!(
            e.pose_at_time(0., 7.).unwrap(),
            e.pose_at_time(7., 7.).unwrap()
        );
        assert!(matches!(
            e.pose_at_time(-1., 7.),
            Err(MechanicalError::Time)
        ));
        assert!(matches!(
            e.pose_at_angle(f64::NAN),
            Err(MechanicalError::Angle)
        ));
        assert!(matches!(
            FourStrokeMechanism {
                connecting_rod: 0.5,
                ..e
            }
            .validate(),
            Err(MechanicalError::Geometry)
        ));
        let clip = e.teaching_clip(7.).unwrap();
        assert_eq!(clip.tracks.len(), 5);
        assert_eq!(clip.duration, 7.);
        assert_eq!(
            clip.sample(3.5, |_| cell_3d::document::SceneTransform::default())
                .unwrap()
                .len(),
            5
        );
    }
}
