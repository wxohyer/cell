use math::core::Quat;
use math::{Color32, Rect, SvgIcon, UiMeshBuilder, Vec2, Vec3};

#[test]
fn svg_icons_parse_through_the_standard_from_str_api() {
    let icon: SvgIcon = r##"
        <svg viewBox="0 0 16 8">
            <path d="M0 0 L16 0 L16 8 Z" fill="#ffffff"/>
        </svg>
    "##
    .parse()
    .expect("valid SVG icon");

    assert_eq!(icon.view_box().size, Vec2::new(16.0, 8.0));
    assert_eq!(icon.paths().len(), 1);
}

#[test]
fn quaternion_composition_uses_the_mul_operator() {
    let quarter_turn = std::f32::consts::FRAC_PI_2;
    let rotation =
        Quat::from_axis_angle(Vec3::Y, quarter_turn) * Quat::from_axis_angle(Vec3::X, quarter_turn);
    let rotated = rotation.rotate_vec3(Vec3::Z);

    assert!((rotated.length() - 1.0).abs() < 1.0e-5);
}

#[test]
fn mesh_builder_exposes_consistent_primitive_ranges() {
    let mut builder = UiMeshBuilder::new();
    builder.add_rect(
        Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 5.0)),
        Some(Color32::white()),
        None,
    );
    let mesh = builder.finish();

    assert_eq!(mesh.vertices.len(), 4);
    assert_eq!(mesh.indices.len(), 6);
    assert_eq!(mesh.primitive_ranges().len(), 1);
    assert_eq!(mesh.primitive_ranges()[0].index_start, 0);
    assert_eq!(mesh.primitive_ranges()[0].index_count, 6);
}
