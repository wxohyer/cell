//! Primary projection and clipping. Secondary rays retain the scene's full bounds.
use super::input::{TraceCamera, TraceProjection};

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
