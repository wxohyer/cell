//! Low-profile force indicators. Their visible front edge follows the same
//! plane as the analytical jaw; the plates are not additional colliders.
use super::{Vertex, fixture_box};
use crate::sim::CrumpleJaw;
use glam::Vec3;

pub(super) fn geometry(jaws: [CrumpleJaw; 4], roof: f32) -> (Vec<Vertex>, Vec<u32>) {
    let mut v = Vec::with_capacity(640);
    let mut ix = Vec::with_capacity(960);
    for (i, jaw) in jaws.into_iter().enumerate() {
        let start = v.len();
        let travel = jaw.inward;
        let across = Vec3::Y.cross(travel);
        // Local +Z faces into the fabric. Draw the raised amber/teal strip
        // down the back of each moving shoe so its motion is readable.
        fixture_box(
            &mut v,
            &mut ix,
            Vec3::new(0.0, 0.068, -0.139),
            Vec3::new(0.27, 0.055, 0.142),
            10.0,
        );
        fixture_box(
            &mut v,
            &mut ix,
            Vec3::new(0.0, 0.117, -0.193),
            Vec3::new(0.247, 0.015, 0.113),
            10.0,
        );
        fixture_box(
            &mut v,
            &mut ix,
            Vec3::new(0.0, 0.136, -0.138),
            Vec3::new(0.19, 0.006, 0.016),
            if i < 2 { 10.3 } else { 10.6 },
        );
        fixture_box(
            &mut v,
            &mut ix,
            Vec3::new(0.0, 0.066, -0.012),
            Vec3::new(0.251, 0.051, 0.014),
            10.15,
        );
        for vertex in &mut v[start..] {
            let p = Vec3::from_array(vertex.position);
            let n = Vec3::from_array(vertex.normal);
            vertex.position = (jaw.face_point(p.y) + p.x * across + p.z * travel).to_array();
            vertex.normal = (n.x * across + (n.y + n.z * jaw.slope) * Vec3::Y + n.z * travel)
                .normalize_or_zero()
                .to_array();
        }
    }

    // Thin broken ring marks the rounded overhead pressure envelope. It
    // never covers the folds like an opaque solid platen would. Its dashes
    // grow in during the downstroke without appearing as a solid flash.
    const PIECES: usize = 24;
    let y = roof - 0.25 * 0.72 * 0.72 + 0.035;
    let fade = ((1.86 - roof) / 0.25).clamp(0.0, 1.0);
    let fade = fade * fade * (3.0 - 2.0 * fade);
    for i in 0..PIECES {
        let a = std::f32::consts::TAU * (i as f32 / PIECES as f32);
        let (s, c) = a.sin_cos();
        let radial = Vec3::new(c, 0.0, s);
        let tangent = Vec3::Y.cross(radial);
        let start = v.len();
        fixture_box(
            &mut v,
            &mut ix,
            Vec3::ZERO,
            Vec3::new(0.069, 0.009, 0.009),
            10.85,
        );
        for vertex in &mut v[start..] {
            let p = Vec3::from_array(vertex.position) * fade;
            let n = Vec3::from_array(vertex.normal);
            vertex.position =
                (0.72 * radial + y * Vec3::Y + p.x * tangent + p.y * Vec3::Y + p.z * radial)
                    .to_array();
            vertex.normal = (n.x * tangent + n.y * Vec3::Y + n.z * radial).to_array();
        }
    }
    (v, ix)
}
