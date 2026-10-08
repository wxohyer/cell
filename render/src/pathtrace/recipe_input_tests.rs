use super::*;
use cell_3d::render_recipe::{
    GroundedBackground, ProjectRecipeSettings, RecipeSampling, ShadowCatcher,
};

fn parameters() -> RenderRecipeParameters {
    ProjectRecipeSettings::default().parameters()
}

#[test]
fn composed_frame_preserves_local_precision_and_original_negative_zero() {
    let mut p = parameters();
    p.camera.origin = [1e12 + 0.25, 1e12 + 0.5, 1e12 + 0.75];
    p.camera.position = [-0., 2., 4.];
    p.camera.target = [-0., 1., 0.];
    let same = camera_at(&p, p.camera.origin, [0.; 3]).unwrap();
    assert_eq!(same.position[0].to_bits(), (-0f32).to_bits());
    let camera = camera_at(&p, [1e12; 3], [0.125, 0.25, 0.5]).unwrap();
    assert_eq!(camera.position, [0.125, 2.25, 4.25]);
    assert_eq!(camera.target, [0.125, 1.25, 0.25]);
    let unchanged = camera_at(&p, [1e12; 3], [0.25, 0.5, 0.75]).unwrap();
    assert_eq!(unchanged.position[0].to_bits(), (-0f32).to_bits());
    assert_eq!(p.camera.position[0].to_bits(), (-0f32).to_bits());
}

#[test]
fn fixed_optics_and_trace_fields_are_mapped_without_preview_policy() {
    let mut p = parameters();
    p.camera.projection = RecipeProjection::Orthographic { half_height: 2.5 };
    p.camera.fov_y_degrees = 37.;
    p.camera.aspect_ratio = Some(1.7);
    p.camera.near = 0.;
    p.camera.far = None;
    p.trace.seed = 137;
    p.trace.sampling = RecipeSampling::Sobol4;
    p.trace.max_bounces = 12;
    p.trace.diffuse_bounces = 3;
    p.trace.glossy_bounces = 8;
    p.trace.roulette_start = 5;
    p.trace.environment_rotation_radians = 0.75;
    p.trace.environment_intensity = 2.5;
    p.trace.diagnostic = RecipeDiagnostic::Depth;
    p.trace.background = RecipeBackground::Transparent;
    let camera = camera_at(&p, [0.; 3], [0.; 3]).unwrap();
    assert_eq!(
        camera.projection,
        TraceProjection::Orthographic { half_height: 2.5 }
    );
    assert_eq!(
        (camera.fov_y, camera.aspect_ratio, camera.near, camera.far),
        (37., Some(1.7), 0., None)
    );
    let settings = trace_settings_at(&p, [0.; 3], [0.; 3]).unwrap();
    assert_eq!(settings, map_trace_settings(&p.trace));
    assert_eq!(
        (
            settings.seed,
            settings.max_bounces,
            settings.diffuse_bounces,
            settings.glossy_bounces,
            settings.roulette_start
        ),
        (137, 12, 3, 8, 5)
    );
    assert_eq!(
        (
            settings.environment_rotation,
            settings.environment_intensity,
            settings.debug_mode,
            settings.background_mode
        ),
        (0.75, 2.5, 2, 4)
    );
}

#[test]
fn receiver_and_dome_share_camera_frame_and_retain_signed_zero() {
    let mut p = parameters();
    p.camera.origin = [1e12 + 0.25, 1e12 + 0.5, 1e12 + 0.75];
    p.trace.background = RecipeBackground::Transparent;
    p.trace.shadow_catcher = Some(ShadowCatcher { ground_height: -0. });
    p.trace.grounded_background = Some(GroundedBackground {
        ground_height: -0.,
        center: [-0., -0.],
        ..Default::default()
    });
    let settings = trace_settings_at(&p, [1e12; 3], [0.125, 0.25, 0.5]).unwrap();
    assert_eq!(settings.shadow_catcher.unwrap().ground_height, 0.25);
    let dome = settings.grounded_background.unwrap();
    assert_eq!(dome.ground_height, 0.25);
    assert_eq!(dome.center, [0.125, 0.25]);
    assert_eq!((dome.capture_height, dome.radius), (2., 20.));
    let same = trace_settings_at(&p, p.camera.origin, [0.; 3]).unwrap();
    assert_eq!(
        same.shadow_catcher.unwrap().ground_height.to_bits(),
        (-0f32).to_bits()
    );
    assert_eq!(
        same.grounded_background.unwrap().center.map(f32::to_bits),
        [(-0f32).to_bits(); 2]
    );
}

#[test]
fn invalid_or_unrepresentable_frames_are_rejected_without_repair() {
    let mut p = parameters();
    for origin in [[f64::NAN, 0., 0.], [f64::INFINITY, 0., 0.], [f64::MAX; 3]] {
        assert!(camera_at(&p, origin, [0.; 3]).is_err());
        assert!(trace_settings_at(&p, origin, [f64::MAX; 3]).is_err());
    }
    assert!(trace_settings_at(&p, [f64::MAX; 3], [-f64::MAX; 3]).is_ok());
    p.camera.origin = [f64::MAX, 0., 0.];
    assert!(camera_at(&p, [-f64::MAX, 0., 0.], [0.; 3]).is_err());
    p = parameters();
    p.camera.position = [0., 0., 0.];
    p.camera.target = [1., 1., 0.];
    // X rounds away in a distant frame, leaving a forward vector parallel to up.
    assert!(camera_at(&p, [-1e12, 0., 0.], [0.; 3]).is_err());
    p = parameters();
    p.trace.max_bounces = 0;
    assert!(trace_settings_at(&p, [0.; 3], [0.; 3]).is_err());
}

#[test]
fn enum_mapping_covers_every_background_and_diagnostic() {
    let mut p = parameters();
    for (value, code) in [
        (RecipeBackground::Environment, 0),
        (RecipeBackground::White, 1),
        (RecipeBackground::Gray, 2),
        (RecipeBackground::Black, 3),
        (RecipeBackground::Transparent, 4),
    ] {
        p.trace.background = value;
        assert_eq!(map_trace_settings(&p.trace).background_mode, code);
    }
    for (value, code) in [
        (RecipeDiagnostic::Beauty, 0),
        (RecipeDiagnostic::Normals, 1),
        (RecipeDiagnostic::Depth, 2),
    ] {
        p.trace.diagnostic = value;
        assert_eq!(map_trace_settings(&p.trace).debug_mode, code);
    }
}
