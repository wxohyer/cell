//! Pure f64 camera navigation. No devices, domain configuration, widgets or serialization.
use crate::core::Affine3d;
pub type V3 = [f64; 3];
pub const NAVIGATION_IDLE_EPSILON: f64 = 1e-5;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub eye: V3,
    pub right: V3,
    pub up: V3,
    pub forward: V3,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavigationIntent {
    Move {
        axis: V3,
        boost: bool,
    },
    Look {
        delta: [f64; 2],
    },
    Orbit {
        delta: [f64; 2],
    },
    Pan {
        delta: [f64; 2],
        viewport_height: f64,
    },
    Zoom {
        delta: f64,
    },
    GestureBegin,
    GestureEnd,
    Cancel,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NavigationMode {
    Orbit,
    Planar,
    Fly,
}
#[derive(Clone, Copy, Debug)]
pub struct NavigationConfig {
    pub mode: NavigationMode,
    pub world_up: V3,
    pub sensitivity_radians: f64,
    pub min_pitch: f64,
    pub max_pitch: f64,
    pub speed: f64,
    pub boost: f64,
    pub smoothing: f64,
    pub min_distance: f64,
    pub max_distance: f64,
    pub pan: f64,
    pub zoom: f64,
    pub inertia: bool,
    pub decay: f64,
    pub min_height: f64,
    pub max_height: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct NavigationState {
    pub pose: CameraPose,
    pub pivot: V3,
    pub distance: f64,
    pub orthographic_height: Option<f64>,
    pub fov_radians: f64,
    axis: V3,
    boost: bool,
    velocity: V3,
    horizontal: V3,
    angular_velocity: [f64; 2],
    pending_angle: [f64; 2],
    pending_pan: V3,
    dragging: bool,
}
pub fn dot(a: V3, b: V3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn mul(a: V3, s: f64) -> V3 {
    a.map(|v| v * s)
}
pub fn normalize(a: V3) -> Result<V3, String> {
    let n = a[0].hypot(a[1]).hypot(a[2]);
    if !n.is_finite() || n < 1e-12 {
        return Err("相机方向退化".into());
    }
    Ok(mul(a, 1. / n))
}
fn rotated(v: V3, axis: V3, angle: f64) -> V3 {
    let (s, c) = angle.sin_cos();
    add(
        add(mul(v, c), mul(cross(axis, v), s)),
        mul(axis, dot(axis, v) * (1. - c)),
    )
}
impl CameraPose {
    pub fn from_world(world: Affine3d) -> Result<Self, String> {
        let forward = normalize(world.transform_vector([0., 0., -1.]))?;
        let right = normalize(cross(forward, world.transform_vector([0., 1., 0.])))?;
        let up = normalize(cross(right, forward))?;
        let eye = world.columns()[3];
        if !eye.iter().all(|v| v.is_finite()) {
            return Err("相机位置无效".into());
        }
        Ok(Self {
            eye,
            right,
            up,
            forward,
        })
    }
    pub fn world(self) -> Affine3d {
        Affine3d::from_columns([self.right, self.up, mul(self.forward, -1.), self.eye])
    }
    fn turn(
        &mut self,
        world_up: V3,
        yaw: f64,
        pitch: f64,
        min: f64,
        max: f64,
    ) -> Result<(), String> {
        if yaw == 0. && pitch == 0. {
            return Ok(());
        }
        let up = normalize(world_up)?;
        for v in [&mut self.right, &mut self.up, &mut self.forward] {
            *v = rotated(*v, up, yaw);
        }
        let current = dot(self.forward, up).clamp(-1., 1.).asin();
        // An initial pose outside constraints is never snapped. Allow only inward movement.
        let target = if current > max {
            (current + pitch).min(current).max(min)
        } else if current < min {
            (current + pitch).max(current).min(max)
        } else {
            (current + pitch).clamp(min, max)
        };
        let axis = normalize(cross(self.forward, up)).or_else(|_| normalize(self.right))?;
        for v in [&mut self.right, &mut self.up, &mut self.forward] {
            *v = rotated(*v, axis, target - current);
        }
        self.forward = normalize(self.forward)?;
        self.right = normalize(cross(self.forward, self.up))?;
        self.up = normalize(cross(self.right, self.forward))?;
        Ok(())
    }
}
impl NavigationState {
    pub fn new(
        pose: CameraPose,
        distance: f64,
        height: Option<f64>,
        fov: f64,
        world_up: V3,
    ) -> Result<Self, String> {
        if !distance.is_finite()
            || distance <= 0.
            || !fov.is_finite()
            || fov <= 0.
            || fov >= std::f64::consts::PI
            || height.is_some_and(|v| !v.is_finite() || v <= 0.)
        {
            return Err("相机导航光学参数无效".into());
        }
        let up = normalize(world_up)?;
        let horizontal = normalize(add(pose.forward, mul(up, -dot(pose.forward, up))))
            .or_else(|_| normalize(cross(up, pose.right)))?;
        Ok(Self {
            pose,
            pivot: add(pose.eye, mul(pose.forward, distance)),
            distance,
            orthographic_height: height,
            fov_radians: fov,
            axis: [0.; 3],
            boost: false,
            velocity: [0.; 3],
            horizontal,
            angular_velocity: [0.; 2],
            pending_angle: [0.; 2],
            pending_pan: [0.; 3],
            dragging: false,
        })
    }
    /// True only while a held effective movement axis, smoothing or inertia needs integration.
    pub fn needs_step(&self, config: NavigationConfig, threshold: f64) -> bool {
        let nonzero = |v: &[f64]| v.iter().any(|v| v.abs() > threshold);
        match config.mode {
            NavigationMode::Orbit => {
                if self.dragging {
                    nonzero(&self.pending_angle)
                        || nonzero(&self.pending_pan)
                        || nonzero(&self.angular_velocity)
                        || nonzero(&self.velocity)
                } else {
                    config.inertia && (nonzero(&self.angular_velocity) || nonzero(&self.velocity))
                }
            }
            NavigationMode::Planar | NavigationMode::Fly => {
                (config.speed > 0. && nonzero(&self.axis)) || nonzero(&self.velocity)
            }
        }
    }
    pub fn cancel(&mut self) {
        self.axis = [0.; 3];
        self.velocity = [0.; 3];
        self.angular_velocity = [0.; 2];
        self.pending_angle = [0.; 2];
        self.pending_pan = [0.; 3];
        self.boost = false;
        self.dragging = false;
    }
    pub fn rebase(
        &mut self,
        current_pose: CameraPose,
        parent_delta: Affine3d,
    ) -> Result<(), String> {
        self.pivot = parent_delta.transform_point(self.pivot);
        self.velocity = parent_delta.transform_vector(self.velocity);
        self.pending_pan = parent_delta.transform_vector(self.pending_pan);
        self.pose = current_pose;
        if !self.pivot.iter().all(|v| v.is_finite()) {
            return Err("相机父变换无法表示".into());
        }
        self.distance = add(self.pivot, mul(self.pose.eye, -1.))[0]
            .hypot(self.pivot[1] - self.pose.eye[1])
            .hypot(self.pivot[2] - self.pose.eye[2]);
        if !self.distance.is_finite() || self.distance <= 0. {
            return Err("相机轨道距离退化".into());
        }
        Ok(())
    }
    pub fn step(
        &mut self,
        cfg: NavigationConfig,
        intent: Option<NavigationIntent>,
        elapsed: f64,
    ) -> Result<(), String> {
        if !elapsed.is_finite() || elapsed < 0. {
            return Err("相机导航时间无效".into());
        }
        if ![
            cfg.sensitivity_radians,
            cfg.min_pitch,
            cfg.max_pitch,
            cfg.speed,
            cfg.boost,
            cfg.smoothing,
            cfg.min_distance,
            cfg.max_distance,
            cfg.pan,
            cfg.zoom,
            cfg.decay,
            cfg.min_height,
            cfg.max_height,
        ]
        .iter()
        .all(|v| v.is_finite())
            || cfg.min_pitch >= cfg.max_pitch
            || cfg.min_distance <= 0.
            || cfg.min_distance >= cfg.max_distance
            || cfg.min_height <= 0.
            || cfg.min_height >= cfg.max_height
            || cfg.decay <= 0.
            || cfg.speed < 0.
            || cfg.boost <= 0.
            || cfg.smoothing < 0.
        {
            return Err("相机导航配置无效".into());
        }
        normalize(cfg.world_up)?;
        let mut next = self.clone();
        next.apply(cfg, intent, elapsed.min(0.1))?;
        if !next.pose.world().is_finite()
            || !next
                .velocity
                .iter()
                .chain(next.angular_velocity.iter())
                .chain(next.pending_angle.iter())
                .chain(next.pending_pan.iter())
                .chain(next.axis.iter())
                .all(|v| v.is_finite())
        {
            return Err("相机导航位置无法表示".into());
        }
        *self = next;
        Ok(())
    }
    fn apply(
        &mut self,
        c: NavigationConfig,
        intent: Option<NavigationIntent>,
        dt: f64,
    ) -> Result<(), String> {
        if let Some(intent) = intent {
            match intent {
                NavigationIntent::Cancel => {
                    self.cancel();
                    return Ok(());
                }
                NavigationIntent::GestureBegin => {
                    self.dragging = true;
                    self.velocity = [0.; 3];
                    self.angular_velocity = [0.; 2];
                    self.pending_pan = [0.; 3];
                    self.pending_angle = [0.; 2];
                }
                NavigationIntent::GestureEnd => {
                    self.dragging = false;
                    self.pending_pan = [0.; 3];
                    self.pending_angle = [0.; 2];
                }
                NavigationIntent::Move { axis, boost } => {
                    if !axis.iter().all(|v| v.is_finite()) {
                        return Err("相机移动输入无效".into());
                    }
                    let length = axis[0].hypot(axis[1]).hypot(axis[2]);
                    self.axis = if length > 1. {
                        mul(axis, 1. / length)
                    } else {
                        axis
                    };
                    self.boost = boost;
                }
                NavigationIntent::Look { delta } | NavigationIntent::Orbit { delta } => {
                    if !delta.iter().all(|v| v.is_finite()) {
                        return Err("相机转向输入无效".into());
                    }
                    let yaw = -delta[0] * c.sensitivity_radians;
                    let pitch = -delta[1] * c.sensitivity_radians;
                    self.pose
                        .turn(c.world_up, yaw, pitch, c.min_pitch, c.max_pitch)?;
                    if c.mode == NavigationMode::Orbit {
                        self.dragging = true;
                        self.pose.eye = add(self.pivot, mul(self.pose.forward, -self.distance));
                        self.pending_angle[0] += yaw;
                        self.pending_angle[1] += pitch;
                    }
                }
                NavigationIntent::Pan {
                    delta,
                    viewport_height,
                } => {
                    if c.mode != NavigationMode::Orbit {
                        return Ok(());
                    }
                    if !delta.iter().all(|v| v.is_finite())
                        || !viewport_height.is_finite()
                        || viewport_height <= 0.
                    {
                        return Err("相机平移输入无效".into());
                    }
                    self.dragging = true;
                    let visible = self
                        .orthographic_height
                        .unwrap_or(self.distance * 2. * (self.fov_radians / 2.).tan());
                    let shift = add(
                        mul(
                            self.pose.right,
                            -delta[0] * visible / viewport_height * c.pan,
                        ),
                        mul(self.pose.up, delta[1] * visible / viewport_height * c.pan),
                    );
                    self.pose.eye = add(self.pose.eye, shift);
                    self.pivot = add(self.pivot, shift);
                    self.pending_pan = add(self.pending_pan, shift);
                }
                NavigationIntent::Zoom { delta } => {
                    if !delta.is_finite() {
                        return Err("相机缩放输入无效".into());
                    }
                    if delta == 0. {
                        return Ok(());
                    }
                    if c.mode == NavigationMode::Orbit {
                        let factor = (-delta.clamp(-1000., 1000.) * 0.002 * c.zoom).exp();
                        if let Some(height) = &mut self.orthographic_height {
                            *height = (*height * factor).clamp(c.min_height, c.max_height);
                        } else {
                            self.distance =
                                (self.distance * factor).clamp(c.min_distance, c.max_distance);
                            self.pose.eye = add(self.pivot, mul(self.pose.forward, -self.distance));
                        }
                    }
                }
            }
        }
        if dt == 0. {
            return Ok(());
        }
        if c.mode == NavigationMode::Orbit {
            if self.dragging {
                self.angular_velocity = self.pending_angle.map(|v| v / dt);
                self.velocity = mul(self.pending_pan, 1. / dt);
                self.pending_angle = [0.; 2];
                self.pending_pan = [0.; 3];
            }
            if c.inertia && !self.dragging {
                let decay = (-c.decay * dt).exp();
                let integral = (1. - decay) / c.decay;
                self.pose.turn(
                    c.world_up,
                    self.angular_velocity[0] * integral,
                    self.angular_velocity[1] * integral,
                    c.min_pitch,
                    c.max_pitch,
                )?;
                self.angular_velocity = self.angular_velocity.map(|v| v * decay);
                let shift = mul(self.velocity, integral);
                self.pivot = add(self.pivot, shift);
                self.velocity = mul(self.velocity, decay);
                self.pose.eye = add(self.pivot, mul(self.pose.forward, -self.distance));
            }
        } else {
            let world_up = normalize(c.world_up)?;
            let up = if c.mode == NavigationMode::Fly {
                self.pose.up
            } else {
                world_up
            };
            let forward = if c.mode == NavigationMode::Planar {
                if let Ok(v) =
                    normalize(add(self.pose.forward, mul(up, -dot(self.pose.forward, up))))
                {
                    self.horizontal = v;
                }
                self.horizontal
            } else {
                self.pose.forward
            };
            let right = if c.mode == NavigationMode::Planar {
                normalize(cross(forward, up))?
            } else {
                self.pose.right
            };
            let axis = self.axis;
            let raw = add(
                add(mul(right, axis[0]), mul(up, axis[1])),
                mul(forward, axis[2]),
            );
            let norm = raw[0].hypot(raw[1]).hypot(raw[2]);
            let magnitude = axis[0].hypot(axis[1]).hypot(axis[2]);
            let raw = if norm > 1e-12 {
                mul(raw, magnitude / norm)
            } else {
                [0.; 3]
            };
            let target = mul(raw, c.speed * if self.boost { c.boost } else { 1. });
            let shift = if c.smoothing > 0. {
                let decay = (-dt / c.smoothing).exp();
                let diff = add(self.velocity, mul(target, -1.));
                let shift = add(mul(target, dt), mul(diff, c.smoothing * (1. - decay)));
                self.velocity = add(target, mul(diff, decay));
                shift
            } else {
                self.velocity = target;
                mul(target, dt)
            };
            self.pose.eye = add(self.pose.eye, shift);
            self.pivot = add(self.pose.eye, mul(self.pose.forward, self.distance));
        }
        if self
            .velocity
            .iter()
            .all(|v| v.abs() <= NAVIGATION_IDLE_EPSILON)
        {
            self.velocity = [0.; 3];
        }
        if self
            .angular_velocity
            .iter()
            .all(|v| v.abs() <= NAVIGATION_IDLE_EPSILON)
        {
            self.angular_velocity = [0.; 2];
        }
        if c.mode == NavigationMode::Orbit && !c.inertia && !self.dragging {
            self.velocity = [0.; 3];
            self.angular_velocity = [0.; 2];
        }
        Ok(())
    }
}
/// Exact TRS recovery. Reject shear/non-invertible parents instead of approximating authored scale.
pub fn decompose_trs(matrix: Affine3d) -> Result<(V3, [f64; 4], V3), String> {
    let columns = matrix.columns();
    let mut scale = [0.; 3];
    let mut basis = [[0.; 3]; 3];
    for i in 0..3 {
        scale[i] = columns[i][0].hypot(columns[i][1]).hypot(columns[i][2]);
        basis[i] = normalize(columns[i])?;
    }
    if dot(basis[0], basis[1]).abs() > 1e-7
        || dot(basis[0], basis[2]).abs() > 1e-7
        || dot(basis[1], basis[2]).abs() > 1e-7
    {
        return Err("相机父变换产生不可表示的剪切".into());
    }
    if dot(cross(basis[0], basis[1]), basis[2]) < 0. {
        scale[0] = -scale[0];
        basis[0] = mul(basis[0], -1.);
    }
    let m = |r: usize, c: usize| basis[c][r];
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0. {
        let s = (trace + 1.).sqrt() * 2.;
        [
            (m(2, 1) - m(1, 2)) / s,
            (m(0, 2) - m(2, 0)) / s,
            (m(1, 0) - m(0, 1)) / s,
            0.25 * s,
        ]
    } else {
        let i = if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
            0
        } else if m(1, 1) > m(2, 2) {
            1
        } else {
            2
        };
        let j = (i + 1) % 3;
        let k = (i + 2) % 3;
        let s = (1. + m(i, i) - m(j, j) - m(k, k)).sqrt() * 2.;
        let mut q = [0.; 4];
        q[i] = s / 4.;
        q[j] = (m(j, i) + m(i, j)) / s;
        q[k] = (m(k, i) + m(i, k)) / s;
        q[3] = (m(k, j) - m(j, k)) / s;
        q
    };
    if !columns
        .iter()
        .flatten()
        .chain(q.iter())
        .all(|v| v.is_finite())
    {
        return Err("相机TRS无效".into());
    }
    Ok((columns[3], q, scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cfg(mode: NavigationMode) -> NavigationConfig {
        NavigationConfig {
            mode,
            world_up: [0., 1., 0.],
            sensitivity_radians: 0.01,
            min_pitch: -0.8,
            max_pitch: 0.8,
            speed: 5.,
            boost: 4.,
            smoothing: 0.,
            min_distance: 0.05,
            max_distance: 1e4,
            pan: 1.,
            zoom: 1.,
            inertia: false,
            decay: 12.,
            min_height: 0.05,
            max_height: 1e4,
        }
    }
    fn state(rotation: [f64; 4], height: Option<f64>) -> NavigationState {
        NavigationState::new(
            CameraPose::from_world(Affine3d::from_scale_rotation_translation(
                [1.; 3], rotation, [0.; 3],
            ))
            .unwrap(),
            10.,
            height,
            1.,
            [0., 1., 0.],
        )
        .unwrap()
    }
    #[test]
    fn initial_roll_and_outside_pitch_are_retained_until_inward_look() {
        let rotation = crate::core::quaternion_from_euler_xyz_f64([1.3, 0., 0.4]).unwrap();
        let mut state = state(rotation, None);
        let initial = state.pose;
        state
            .step(
                cfg(NavigationMode::Fly),
                Some(NavigationIntent::Look { delta: [0., 0.] }),
                0.,
            )
            .unwrap();
        for (a, b) in state
            .pose
            .world()
            .columns()
            .iter()
            .flatten()
            .zip(initial.world().columns().iter().flatten())
        {
            assert!((a - b).abs() < 1e-12);
        }
        let pitch = dot(state.pose.forward, [0., 1., 0.]).asin();
        state
            .step(
                cfg(NavigationMode::Fly),
                Some(NavigationIntent::Look { delta: [0., -1.] }),
                0.,
            )
            .unwrap();
        assert!((dot(state.pose.forward, [0., 1., 0.]).asin() - pitch).abs() < 1e-12);
        state
            .step(
                cfg(NavigationMode::Fly),
                Some(NavigationIntent::Look { delta: [0., 1.] }),
                0.,
            )
            .unwrap();
        assert!((dot(state.pose.forward, [0., 1., 0.]).asin() - (pitch - 0.01)).abs() < 1e-12);
    }
    #[test]
    fn planar_vertical_start_uses_stable_horizontal_basis_and_diagonal_equal_speed() {
        let mut a = state(
            crate::core::quaternion_from_euler_xyz_f64([std::f64::consts::FRAC_PI_2, 0., 0.])
                .unwrap(),
            None,
        );
        let mut b = a.clone();
        a.step(
            cfg(NavigationMode::Planar),
            Some(NavigationIntent::Move {
                axis: [0., 0., 1.],
                boost: false,
            }),
            0.1,
        )
        .unwrap();
        b.step(
            cfg(NavigationMode::Planar),
            Some(NavigationIntent::Move {
                axis: [1., 0., 1.],
                boost: false,
            }),
            0.1,
        )
        .unwrap();
        assert!(a.pose.eye[1].abs() < 1e-12 && b.pose.eye[1].abs() < 1e-12);
        assert!((dot(a.pose.eye, a.pose.eye).sqrt() - 0.5).abs() < 1e-12);
        assert!((dot(b.pose.eye, b.pose.eye).sqrt() - 0.5).abs() < 1e-12);
    }
    #[test]
    fn planar_vertical_motion_uses_world_up_and_preserves_rotated_pose() {
        for world_up in [[0., 1., 0.], [2., -3., 4.]] {
            let up = normalize(world_up).unwrap();
            let mut c = cfg(NavigationMode::Planar);
            c.world_up = world_up;
            for sign in [-1., 1.] {
                let mut s = state(
                    crate::core::quaternion_from_euler_xyz_f64([0.7, -0.3, 0.8]).unwrap(),
                    None,
                );
                let before = s.pose;
                s.step(
                    c,
                    Some(NavigationIntent::Move {
                        axis: [0., sign, 0.],
                        boost: false,
                    }),
                    0.,
                )
                .unwrap();
                assert!(s.needs_step(c, NAVIGATION_IDLE_EPSILON));
                s.step(c, None, 0.1).unwrap();
                let expected = add(before.eye, mul(up, sign * 0.5));
                for (actual, expected) in s.pose.eye.iter().zip(expected) {
                    assert!((actual - expected).abs() < 1e-12);
                }
                assert_eq!(s.pose.right, before.right);
                assert_eq!(s.pose.up, before.up);
                assert_eq!(s.pose.forward, before.forward);
            }
        }
    }
    #[test]
    fn planar_three_axis_diagonal_is_normalized_and_horizontal_stays_in_plane() {
        let mut c = cfg(NavigationMode::Planar);
        c.world_up = [2., -3., 4.];
        let up = normalize(c.world_up).unwrap();
        let initial = state(
            crate::core::quaternion_from_euler_xyz_f64([0.7, -0.3, 0.8]).unwrap(),
            None,
        );
        let forward = normalize(add(
            initial.pose.forward,
            mul(up, -dot(initial.pose.forward, up)),
        ))
        .unwrap();
        let right = normalize(cross(forward, up)).unwrap();
        for axis in [[0., 0., 1.], [1., 0., 1.], [0., 1., 0.], [1., 1., 1.]] {
            let mut s = initial.clone();
            s.step(c, Some(NavigationIntent::Move { axis, boost: false }), 0.1)
                .unwrap();
            let shift = add(s.pose.eye, mul(initial.pose.eye, -1.));
            assert!((dot(shift, shift).sqrt() - 0.5).abs() < 1e-12);
            let expected_direction = normalize(add(
                add(mul(right, axis[0]), mul(up, axis[1])),
                mul(forward, axis[2]),
            ))
            .unwrap();
            for (actual, expected) in shift.iter().zip(mul(expected_direction, 0.5)) {
                assert!((actual - expected).abs() < 1e-12);
            }
            if axis[1] == 0. {
                assert!(dot(shift, up).abs() < 1e-12);
            }
        }
    }
    #[test]
    fn planar_vertical_release_smoothing_and_cancel_are_frame_rate_consistent() {
        let mut c = cfg(NavigationMode::Planar);
        c.world_up = [2., -3., 4.];
        c.smoothing = 0.12;
        let run = |hz: usize| {
            let mut s = state([0., 0., 0., 1.], None);
            s.step(
                c,
                Some(NavigationIntent::Move {
                    axis: [0., 1., 0.],
                    boost: false,
                }),
                0.,
            )
            .unwrap();
            assert!(s.needs_step(c, NAVIGATION_IDLE_EPSILON));
            for _ in 0..hz {
                s.step(c, None, 1. / hz as f64).unwrap();
            }
            s.step(
                c,
                Some(NavigationIntent::Move {
                    axis: [0.; 3],
                    boost: false,
                }),
                0.,
            )
            .unwrap();
            let released = s.pose;
            assert!(s.needs_step(c, NAVIGATION_IDLE_EPSILON));
            for _ in 0..hz {
                s.step(c, None, 1. / hz as f64).unwrap();
            }
            assert!(dot(add(s.pose.eye, mul(released.eye, -1.)), c.world_up) > 0.);
            s.step(c, Some(NavigationIntent::Cancel), 0.).unwrap();
            let stopped = s.pose;
            assert!(!s.needs_step(c, NAVIGATION_IDLE_EPSILON));
            s.step(c, None, 0.1).unwrap();
            assert_eq!(s.pose, stopped);
            s
        };
        let a = run(30);
        let b = run(60);
        for (a, b) in a.pose.eye.iter().zip(b.pose.eye) {
            assert!((a - b).abs() < 1e-10, "{a} != {b}");
        }
    }
    #[test]
    fn fly_vertical_motion_follows_local_up_and_orbit_ignores_movement() {
        let initial = state(
            crate::core::quaternion_from_euler_xyz_f64([0.7, -0.3, 0.8]).unwrap(),
            None,
        );
        assert!(dot(initial.pose.up, [0., 1., 0.]).abs() < 0.9);
        for mode in [NavigationMode::Fly, NavigationMode::Orbit] {
            let c = cfg(mode);
            let mut s = initial.clone();
            s.step(
                c,
                Some(NavigationIntent::Move {
                    axis: [0., 1., 0.],
                    boost: false,
                }),
                0.,
            )
            .unwrap();
            assert_eq!(
                s.needs_step(c, NAVIGATION_IDLE_EPSILON),
                mode == NavigationMode::Fly
            );
            s.step(c, None, 0.1).unwrap();
            let expected = if mode == NavigationMode::Fly {
                add(initial.pose.eye, mul(initial.pose.up, 0.5))
            } else {
                initial.pose.eye
            };
            for (actual, expected) in s.pose.eye.iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-12);
            }
        }
    }
    #[test]
    fn bounded_time_cancel_and_orthographic_zoom_do_not_dolly() {
        let mut a = state([0., 0., 0., 1.], None);
        let mut b = a.clone();
        let movement = Some(NavigationIntent::Move {
            axis: [0., 0., 1.],
            boost: false,
        });
        a.step(cfg(NavigationMode::Fly), movement, 100.).unwrap();
        b.step(cfg(NavigationMode::Fly), movement, 0.1).unwrap();
        assert_eq!(a, b);
        a.cancel();
        let before = a.pose;
        a.step(cfg(NavigationMode::Fly), None, 0.1).unwrap();
        assert_eq!(a.pose, before);
        let mut ortho = state([0., 0., 0., 1.], Some(17.));
        let eye = ortho.pose.eye;
        ortho
            .step(
                cfg(NavigationMode::Orbit),
                Some(NavigationIntent::Zoom { delta: 100. }),
                0.,
            )
            .unwrap();
        assert_eq!(ortho.pose.eye, eye);
        assert!(ortho.orthographic_height.unwrap() < 17.);
    }
    #[test]
    fn exact_trs_rejects_shear_and_invalid_updates_are_atomic() {
        let matrix = Affine3d::from_scale_rotation_translation(
            [-2., 3., 4.],
            crate::core::quaternion_from_euler_xyz_f64([0.3, 0.6, 1.]).unwrap(),
            [1e9, 2., 3.],
        );
        let (t, r, s) = decompose_trs(matrix).unwrap();
        let rebuilt = Affine3d::from_scale_rotation_translation(s, r, t);
        for (a, b) in matrix
            .columns()
            .iter()
            .flatten()
            .zip(rebuilt.columns().iter().flatten())
        {
            assert!((a - b).abs() < 1e-10);
        }
        assert!(
            decompose_trs(Affine3d::from_columns([
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 0., 1.],
                [0.; 3]
            ]))
            .is_err()
        );
        let mut a = state([0., 0., 0., 1.], None);
        let before = a.clone();
        assert!(
            a.step(
                cfg(NavigationMode::Fly),
                Some(NavigationIntent::Look {
                    delta: [f64::NAN, 0.]
                }),
                0.1
            )
            .is_err()
        );
        assert_eq!(a, before);
        let mut invalid = cfg(NavigationMode::Orbit);
        invalid.min_height = invalid.max_height;
        assert!(
            a.step(invalid, Some(NavigationIntent::Zoom { delta: 1. }), 0.)
                .is_err()
        );
        assert_eq!(a, before);
    }
    #[test]
    fn constant_motion_and_orbit_inertia_are_consistent_at_thirty_and_sixty_hz() {
        for mode in [NavigationMode::Planar, NavigationMode::Fly] {
            let mut c = cfg(mode);
            c.smoothing = 0.12;
            let run = |hz: usize| {
                let mut s = state(
                    crate::core::quaternion_from_euler_xyz_f64([0.2, 0.3, 0.4]).unwrap(),
                    None,
                );
                s.step(
                    c,
                    Some(NavigationIntent::Move {
                        axis: [1., if mode == NavigationMode::Fly { 1. } else { 0. }, 1.],
                        boost: false,
                    }),
                    0.,
                )
                .unwrap();
                for _ in 0..hz {
                    s.step(c, None, 1. / hz as f64).unwrap();
                }
                s
            };
            let a = run(30);
            let b = run(60);
            for (a, b) in a.pose.eye.iter().zip(b.pose.eye) {
                assert!((a - b).abs() < 1e-10, "{a} != {b}");
            }
        }
        let mut c = cfg(NavigationMode::Orbit);
        c.inertia = true;
        let run = |hz: usize| {
            let mut s = state([0., 0., 0., 1.], None);
            s.step(c, Some(NavigationIntent::GestureBegin), 0.).unwrap();
            for _ in 0..hz {
                s.step(
                    c,
                    Some(NavigationIntent::Orbit {
                        delta: [60. / hz as f64, 0.],
                    }),
                    0.,
                )
                .unwrap();
                s.step(c, None, 1. / hz as f64).unwrap();
            }
            s.step(c, Some(NavigationIntent::GestureEnd), 0.).unwrap();
            for _ in 0..hz {
                s.step(c, None, 1. / hz as f64).unwrap();
            }
            s
        };
        let a = run(30);
        let b = run(60);
        for (a, b) in a.pose.eye.iter().zip(b.pose.eye) {
            assert!((a - b).abs() < 1e-9);
        }
    }
}
