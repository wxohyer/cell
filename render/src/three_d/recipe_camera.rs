//! Fixed authored recipe cameras; no view navigation or project mutation.
use super::{StaticCamera, StaticRenderError};
use cell_3d::render_recipe::{ProjectRecipeSettings, RecipeCamera, RecipeProjection};
use math::{Vec2, Vec4, core::Mat4};

/// Preserve the exact f64 rebase origin and build WebGPU 0..1 depth from the
/// captured relative f32 eye/target. A viewport resize does not refit the camera.
/// Near=0 and an unbounded orthographic far plane are valid author values but
/// cannot produce this raster depth matrix; they are rejected without editing data.
pub fn fixed_camera_from_recipe(
    camera: &RecipeCamera,
    viewport: Vec2,
) -> Result<StaticCamera, StaticRenderError> {
    ProjectRecipeSettings {
        camera: camera.clone(),
        ..Default::default()
    }
    .validate()
    .map_err(|_| StaticRenderError::NonFinite)?;
    if !viewport.x.is_finite() || !viewport.y.is_finite() || viewport.x < 1. || viewport.y < 1. {
        return Err(StaticRenderError::NonFinite);
    }
    if camera.near <= 0. {
        return Err(StaticRenderError::Unsupported(
            "raster recipe camera requires a positive near plane",
        ));
    }
    let normalize = |v: [f64; 3]| {
        let length = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if !length.is_finite() || length == 0. {
            None
        } else {
            Some(v.map(|x| x / length))
        }
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let eye = camera.position.map(f64::from);
    let forward = normalize(std::array::from_fn(|i| {
        f64::from(camera.target[i]) - eye[i]
    }))
    .ok_or(StaticRenderError::NonFinite)?;
    let right =
        normalize(cross(forward, camera.up.map(f64::from))).ok_or(StaticRenderError::NonFinite)?;
    let up = normalize(cross(right, forward)).ok_or(StaticRenderError::NonFinite)?;
    let back = forward.map(|x| -x);
    let dot = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>() as f32;
    let view = Mat4::from_cols(
        Vec4::new(right[0] as f32, up[0] as f32, back[0] as f32, 0.),
        Vec4::new(right[1] as f32, up[1] as f32, back[1] as f32, 0.),
        Vec4::new(right[2] as f32, up[2] as f32, back[2] as f32, 0.),
        Vec4::new(-dot(right, eye), -dot(up, eye), -dot(back, eye), 1.),
    );
    // Compute coefficients in f64 before narrowing. Finite f32 author values can
    // overflow/underflow intermediate frustum bounds or far*near in f32.
    let narrow = |value: f64| -> Result<f32, StaticRenderError> {
        let result = value as f32;
        if !result.is_finite() || result == 0. {
            Err(StaticRenderError::Unsupported(
                "raster recipe projection coefficient is not representable",
            ))
        } else {
            Ok(result)
        }
    };
    let aspect = camera
        .aspect_ratio
        .map(f64::from)
        .unwrap_or(f64::from(viewport.x) / f64::from(viewport.y));
    let near = f64::from(camera.near);
    let projection = match camera.projection {
        RecipeProjection::Perspective => {
            let sy = (f64::from(camera.fov_y_degrees).to_radians() * 0.5)
                .tan()
                .recip();
            let (a, b) = match camera.far {
                Some(far) => {
                    let far = f64::from(far);
                    let a = far / (near - far);
                    (narrow(a)?, narrow(a * near)?)
                }
                None => (-1., -camera.near),
            };
            Mat4::from_cols(
                Vec4::new(narrow(sy / aspect)?, 0., 0., 0.),
                Vec4::new(0., narrow(sy)?, 0., 0.),
                Vec4::new(0., 0., a, -1.),
                Vec4::new(0., 0., b, 0.),
            )
        }
        RecipeProjection::Orthographic { half_height } => {
            let far = f64::from(camera.far.ok_or(StaticRenderError::Unsupported(
                "raster orthographic recipe camera requires a finite far plane",
            ))?);
            let half_height = f64::from(half_height);
            let depth = near - far;
            Mat4::from_cols(
                Vec4::new(narrow((half_height * aspect).recip())?, 0., 0., 0.),
                Vec4::new(0., narrow(half_height.recip())?, 0., 0.),
                Vec4::new(0., 0., narrow(depth.recip())?, 0.),
                Vec4::new(0., 0., narrow(near / depth)?, 1.),
            )
        }
    };
    let matrix = projection.mul_mat4(&view);
    if !matrix.is_finite() {
        return Err(StaticRenderError::NonFinite);
    }
    Ok(StaticCamera {
        view_projection: matrix.to_cols_array_2d(),
        origin: camera.origin,
        forward,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn depth(camera: &StaticCamera, point: [f32; 3]) -> f32 {
        let p = [point[0], point[1], point[2], 1.];
        let v: [f32; 4] = std::array::from_fn(|row| {
            (0..4)
                .map(|col| camera.view_projection[col][row] * p[col])
                .sum()
        });
        v[2] / v[3]
    }
    #[test]
    fn fixed_recipe_camera_preserves_origin_bits_and_does_not_refit() {
        let mut a = ProjectRecipeSettings::default().camera;
        let first = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
        a.origin = [f64::from_bits(0x43abcdef12345678), -0., 1e12];
        let second = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
        assert_eq!(first.view_projection, second.view_projection);
        assert_eq!(second.origin.map(f64::to_bits), a.origin.map(f64::to_bits));
        a.aspect_ratio = Some(2.);
        assert_eq!(
            fixed_camera_from_recipe(&a, Vec2::new(100., 100.))
                .unwrap()
                .view_projection,
            fixed_camera_from_recipe(&a, Vec2::new(1600., 800.))
                .unwrap()
                .view_projection
        );
    }
    #[test]
    fn finite_infinite_and_orthographic_depth_use_webgpu_range() {
        let mut a = ProjectRecipeSettings::default().camera;
        a.position = [0.; 3];
        a.target = [0., 0., -1.];
        a.near = 0.25;
        a.far = Some(10.);
        for projection in [
            RecipeProjection::Perspective,
            RecipeProjection::Orthographic { half_height: 2. },
        ] {
            a.projection = projection;
            let c = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
            assert!(depth(&c, [0., 0., -0.25]).abs() < 1e-6);
            assert!((depth(&c, [0., 0., -10.]) - 1.).abs() < 1e-6);
        }
        a.projection = RecipeProjection::Perspective;
        a.far = None;
        let c = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
        assert!(depth(&c, [0., 0., -0.25]).abs() < 1e-6);
        assert!((depth(&c, [0., 0., -1e6]) - 1.).abs() < 1e-6);
    }
    #[test]
    fn unsupported_raster_planes_and_bad_frames_preserve_author_values() {
        let mut a = ProjectRecipeSettings::default().camera;
        a.near = 0.;
        let before = a.clone();
        assert!(fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).is_err());
        assert_eq!(a, before);
        a.near = 0.01;
        a.projection = RecipeProjection::Orthographic { half_height: 2. };
        assert!(fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).is_err());
        a.far = Some(10.);
        a.up = [0.; 3];
        assert!(fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).is_err());
        assert!(
            fixed_camera_from_recipe(&ProjectRecipeSettings::default().camera, Vec2::ZERO).is_err()
        );
    }
    #[test]
    fn extreme_valid_frusta_are_stable_or_explicitly_unavailable() {
        let mut a = ProjectRecipeSettings::default().camera;
        a.position = [0.; 3];
        a.target = [0., 0., -1.];
        a.near = 1e-30;
        a.far = Some(1e-20);
        let c = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
        assert!(depth(&c, [0., 0., -a.near]).abs() < 1e-6);
        assert!((depth(&c, [0., 0., -a.far.unwrap()]) - 1.).abs() < 1e-6);
        a.near = 0.01;
        a.far = Some(10.);
        a.projection = RecipeProjection::Orthographic { half_height: 1e-30 };
        a.aspect_ratio = Some(1e-30);
        let before = a.clone();
        assert!(fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).is_err());
        assert_eq!(a, before);
        a.projection = RecipeProjection::Orthographic { half_height: 2e38 };
        a.aspect_ratio = Some(1.);
        let c = fixed_camera_from_recipe(&a, Vec2::new(512., 512.)).unwrap();
        assert!(c.view_projection[0][0].is_finite());
        assert!(c.view_projection[0][0] > 0.);
        assert!(c.view_projection[1][1] > 0.);
        assert!((depth(&c, [0., 0., -10.]) - 1.).abs() < 1e-6);
    }
}
