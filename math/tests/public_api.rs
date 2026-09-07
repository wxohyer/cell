use math::Vec3;
use math::core::Quat;

#[test]
fn quaternion_composition_uses_the_mul_operator() {
    let quarter_turn = std::f32::consts::FRAC_PI_2;
    let rotation =
        Quat::from_axis_angle(Vec3::Y, quarter_turn) * Quat::from_axis_angle(Vec3::X, quarter_turn);
    let rotated = rotation.rotate_vec3(Vec3::Z);

    assert!((rotated.length() - 1.0).abs() < 1.0e-5);
}
