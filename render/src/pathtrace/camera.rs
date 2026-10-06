//! Primary projection and clipping. Secondary rays retain the scene's full bounds.
use super::input::{TraceCamera, TraceProjection};

/// A Host freezes this once for both renderers and both halves of a comparison view.
/// The trace camera is relative to the supplied f64 origin; the raster matrix uses that origin too.
#[derive(Clone, Copy, Debug)]
pub struct CameraSnapshot {
    trace: TraceCamera,
    raster: crate::three_d::StaticCamera,
    size: (u32, u32),
    adjustment: CameraClipAdjustment,
}

/// Explicit preview policy, applied to both renderers. Authored nonzero planes are retained.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraClipAdjustment {
    /// A zero perspective near plane becomes max(scene extent * 1e-5, 1e-20).
    pub derived_near: Option<f32>,
    /// Orthographic cameras without far get a finite bound beyond this frozen scene.
    pub derived_far: Option<f32>,
}
impl CameraSnapshot {
    pub fn new(
        mut camera: TraceCamera,
        origin: [f64; 3],
        bounds: [[f32; 3]; 2],
        size: (u32, u32),
    ) -> Result<Self, String> {
        if !origin.iter().all(|v| v.is_finite())
            || !bounds.iter().flatten().all(|v| v.is_finite())
            || (0..3).any(|i| bounds[0][i] > bounds[1][i])
        {
            return Err("Invalid frozen camera bounds or origin".into());
        }
        // Validate before deriving any policy value so a supplied invalid plane is never repaired.
        let initial = frame(camera, size.0, size.1)?;
        let extent = (0..3)
            .map(|i| bounds[1][i] as f64 - bounds[0][i] as f64)
            .fold(0f64, f64::max);
        let mut adjustment = CameraClipAdjustment::default();
        if camera.projection == TraceProjection::Perspective && camera.near == 0. {
            let near = (extent * 1e-5).max(1e-20) as f32;
            camera.near = near;
            adjustment.derived_near = Some(near);
        }
        if initial.orthographic && camera.far.is_none() {
            let forward = initial.forward.map(f64::from);
            let eye = camera.position.map(f64::from);
            let depth = (0..8)
                .map(|mask| {
                    (0..3)
                        .map(|i| {
                            (bounds[usize::from(mask & (1 << i) != 0)][i] as f64 - eye[i])
                                * forward[i]
                        })
                        .sum::<f64>()
                })
                .fold(camera.near as f64, f64::max);
            let far = (depth + (extent * 4.).max(1e-20)) as f32;
            camera.far = Some(far);
            adjustment.derived_far = Some(far);
        }
        let basis = frame(camera, size.0, size.1)?;
        let right = basis.right.map(f64::from);
        let up = basis.up.map(f64::from);
        let forward = basis.forward.map(f64::from);
        let eye = camera.position.map(f64::from);
        let right2 = right.iter().map(|v| v * v).sum::<f64>();
        let up2 = up.iter().map(|v| v * v).sum::<f64>();
        let xs = right.map(|v| v / right2);
        let ys = up.map(|v| v / up2);
        let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let near = camera.near as f64;
        let (a, b) = if basis.orthographic {
            let range = camera.far.unwrap() as f64 - near;
            (1. / range, -near / range)
        } else {
            camera.far.map_or((1., -near), |far| {
                let a = far as f64 / (far as f64 - near);
                (a, -near * a)
            })
        };
        let mut matrix = [[0f32; 4]; 4];
        for i in 0..3 {
            matrix[i] = [
                xs[i] as f32,
                ys[i] as f32,
                (a * forward[i]) as f32,
                if basis.orthographic {
                    0.
                } else {
                    forward[i] as f32
                },
            ];
        }
        matrix[3] = [
            (-dot(xs, eye)) as f32,
            (-dot(ys, eye)) as f32,
            (b - a * dot(forward, eye)) as f32,
            if basis.orthographic {
                1.
            } else {
                (-dot(forward, eye)) as f32
            },
        ];
        let c = matrix.map(|c| math::core::Vec4::new(c[0], c[1], c[2], c[3]));
        let mat = math::core::Mat4::from_cols(c[0], c[1], c[2], c[3]);
        if !mat.is_finite() || mat.try_inverse().is_none_or(|m| !m.is_finite()) {
            return Err("Frozen camera matrix is not representable".into());
        }
        Ok(Self {
            trace: camera,
            raster: crate::three_d::StaticCamera {
                view_projection: matrix,
                origin,
                forward,
            },
            size,
            adjustment,
        })
    }
    pub fn trace_camera(&self) -> TraceCamera {
        self.trace
    }
    pub fn raster_camera(&self) -> crate::three_d::StaticCamera {
        self.raster
    }
    pub fn output_size(&self) -> (u32, u32) {
        self.size
    }
    pub fn clip_adjustment(&self) -> CameraClipAdjustment {
        self.adjustment
    }
}

pub(super) struct CameraFrame {
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub forward: [f32; 3],
    pub orthographic: bool,
}

pub(super) fn frame(camera: TraceCamera, width: u32, height: u32) -> Result<CameraFrame, String> {
    let finite = camera
        .position
        .into_iter()
        .chain(camera.target)
        .chain(camera.up)
        .all(f32::is_finite);
    if !finite
        || width == 0
        || height == 0
        || !camera.near.is_finite()
        || camera.near < 0.
        || camera
            .far
            .is_some_and(|v| !v.is_finite() || v <= camera.near || v <= 0.)
    {
        return Err("Invalid camera pose or clip planes".into());
    }
    let unit = |v: [f32; 3]| {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        (n > 1e-10 && n.is_finite()).then(|| v.map(|v| v / n))
    };
    let cross = |a: [f32; 3], b: [f32; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let forward = unit(std::array::from_fn(|i| {
        camera.target[i] - camera.position[i]
    }))
    .ok_or("Camera target coincides with eye")?;
    let right = unit(cross(forward, camera.up)).ok_or("Camera up is parallel to view direction")?;
    let up = cross(right, forward);
    let aspect = camera.aspect_ratio.unwrap_or(width as f32 / height as f32);
    if !aspect.is_finite() || aspect <= 0. || aspect > 1e6 {
        return Err("Invalid camera aspect".into());
    }
    let (extent, orthographic) = match camera.projection {
        TraceProjection::Perspective => {
            if !camera.fov_y.is_finite() || !(0.001..179.).contains(&camera.fov_y) {
                return Err("Invalid camera FOV".into());
            }
            ((camera.fov_y.to_radians() * 0.5).tan(), false)
        }
        TraceProjection::Orthographic { half_height } => {
            if !half_height.is_finite() || half_height <= 0. {
                return Err("Invalid orthographic extent".into());
            }
            (half_height, true)
        }
    };
    let right = right.map(|v| v * extent * aspect);
    let up = up.map(|v| v * extent);
    if !right.into_iter().chain(up).all(f32::is_finite) {
        return Err("Camera projection overflow".into());
    }
    Ok(CameraFrame {
        right,
        up,
        forward,
        orthographic,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ndc(snapshot: CameraSnapshot, p: [f32; 3]) -> [f32; 3] {
        let m = snapshot.raster_camera().view_projection;
        let v: [f32; 4] =
            std::array::from_fn(|r| m[3][r] + (0..3).map(|i| m[i][r] * p[i]).sum::<f32>());
        std::array::from_fn(|i| v[i] / v[3])
    }
    #[test]
    fn frozen_projection_matches_trace_rays_aspect_and_both_clip_planes() {
        for projection in [
            TraceProjection::Perspective,
            TraceProjection::Orthographic { half_height: 1.2 },
        ] {
            let camera = TraceCamera {
                position: [2., 3., 4.],
                target: [0., 0., 0.],
                aspect_ratio: Some(1.5),
                near: 0.2,
                far: Some(100.),
                projection,
                ..Default::default()
            };
            let snapshot =
                CameraSnapshot::new(camera, [1e12, 2e12, -3e12], [[-2.; 3], [2.; 3]], (96, 64))
                    .unwrap();
            assert_eq!(snapshot.trace_camera(), camera);
            assert_eq!(snapshot.clip_adjustment(), CameraClipAdjustment::default());
            assert_eq!(snapshot.output_size(), (96, 64));
            assert_eq!(snapshot.raster_camera().origin, [1e12, 2e12, -3e12]);
            let frame = frame(camera, 96, 64).unwrap();
            for (x, y, depth) in [(0., 0., 0.2), (-0.8, 0.6, 3.), (0.6, -0.4, 100.)] {
                let p = std::array::from_fn(|i| {
                    camera.position[i]
                        + frame.forward[i] * depth
                        + (frame.right[i] * x + frame.up[i] * y)
                            * if frame.orthographic { 1. } else { depth }
                });
                let projected = ndc(snapshot, p);
                assert!(
                    (projected[0] - x).abs() < 2e-5 && (projected[1] - y).abs() < 2e-5,
                    "{projection:?}: {projected:?}"
                );
                if depth == camera.near {
                    assert!(projected[2].abs() < 2e-5);
                }
                if depth == camera.far.unwrap() {
                    assert!((projected[2] - 1.).abs() < 2e-5);
                }
            }
        }
    }
    #[test]
    fn frozen_unbounded_preview_derives_planes_explicitly_for_both_renderers() {
        let c = TraceCamera {
            position: [0., 0., 4.],
            target: [0.; 3],
            ..Default::default()
        };
        let bounds = [[-2.; 3], [2.; 3]];
        let perspective = CameraSnapshot::new(c, [0.; 3], bounds, (32, 32)).unwrap();
        assert_eq!(perspective.clip_adjustment().derived_near, Some(4e-5));
        assert_eq!(perspective.trace_camera().near, 4e-5);
        assert_eq!(perspective.trace_camera().far, None);
        assert!((ndc(perspective, [0., 0., -1e6])[2] - 1.).abs() < 1e-6);
        let ortho = CameraSnapshot::new(
            TraceCamera {
                projection: TraceProjection::Orthographic { half_height: 2. },
                ..c
            },
            [0.; 3],
            bounds,
            (32, 32),
        )
        .unwrap();
        assert_eq!(ortho.clip_adjustment().derived_near, None);
        assert_eq!(ortho.clip_adjustment().derived_far, Some(22.));
        assert_eq!(ortho.trace_camera().far, Some(22.));
    }
    #[test]
    fn invalid_frozen_camera_is_rejected_without_repairing_authored_planes() {
        for (camera, bounds) in [
            (
                TraceCamera {
                    near: -1.,
                    ..Default::default()
                },
                [[-1.; 3], [1.; 3]],
            ),
            (
                TraceCamera {
                    near: 0.,
                    far: Some(1e-8),
                    ..Default::default()
                },
                [[-1.; 3], [1.; 3]],
            ),
            (TraceCamera::default(), [[1.; 3], [-1.; 3]]),
            (TraceCamera::default(), [[f32::NAN; 3], [1.; 3]]),
        ] {
            assert!(CameraSnapshot::new(camera, [0.; 3], bounds, (32, 32)).is_err());
        }
    }
    #[test]
    fn authored_aspect_and_orthographic_extents_are_retained() {
        let c = TraceCamera {
            position: [0., 0., 0.],
            target: [0., 0., -1.],
            projection: TraceProjection::Orthographic { half_height: 2. },
            aspect_ratio: Some(1.5),
            ..Default::default()
        };
        let f = frame(c, 100, 100).unwrap();
        assert_eq!(f.right, [3., -0., 0.]);
        assert_eq!(f.up, [0., 2., 0.]);
        assert!(f.orthographic);
        let perspective = frame(
            TraceCamera {
                projection: TraceProjection::Perspective,
                fov_y: 90.,
                ..c
            },
            100,
            200,
        )
        .unwrap();
        assert!((perspective.right[0] - 1.5).abs() < 1e-6);
    }
    #[test]
    fn invalid_projection_and_clipping_are_rejected() {
        for camera in [
            TraceCamera {
                near: -1.,
                ..Default::default()
            },
            TraceCamera {
                near: 1.,
                far: Some(1.),
                ..Default::default()
            },
            TraceCamera {
                aspect_ratio: Some(f32::NAN),
                ..Default::default()
            },
            TraceCamera {
                projection: TraceProjection::Orthographic { half_height: 0. },
                ..Default::default()
            },
        ] {
            assert!(frame(camera, 32, 32).is_err());
        }
    }
}
