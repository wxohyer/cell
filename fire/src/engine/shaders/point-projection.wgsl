// Shared by the GPU light packer and the PBR receiver. 90 degree faces use
// WebGPU depth [0,1] with an infinite far plane. The overlap covers PCF taps
// across a face boundary, even at the smallest 128px quality setting.
const POINT_FACE_SCALE = 0.96875;
fn point_near(range: f32) -> f32 {
    return clamp(range * 0.0002, 0.0001, 0.05);
}
// Columns are right, up and forward. cross(right, up) == -forward, matching
// the scene's CCW caster winding. Face order is +X,-X,+Y,-Y,+Z,-Z.
fn point_basis(face: u32) -> mat3x3f {
    let x = vec3f(1.,0.,0.);
    let y = vec3f(0.,1.,0.);
    let z = vec3f(0.,0.,1.);
    switch face {
        case 0u: { return mat3x3f(z, y, x); }
        case 1u: { return mat3x3f(-z, y, -x); }
        case 2u: { return mat3x3f(x, z, y); }
        case 3u: { return mat3x3f(x, -z, -y); }
        case 4u: { return mat3x3f(-x, y, z); }
        default: { return mat3x3f(x, y, -z); }
    }
}
