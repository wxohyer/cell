//! Test-only planar world-parameter oracle. No Core intersector/BVH/decoder copied.
#[derive(Clone, Copy, Debug)]
pub(super) struct Plane {
    pub distance: f64,
    pub instance: u32,
    pub triangle: u32,
}
pub(super) fn closest(
    planes: &[Plane],
    minimum: f64,
    maximum: f64,
    excluded: Option<Plane>,
) -> Option<Plane> {
    planes
        .iter()
        .copied()
        .filter(|p| {
            p.distance > 0.
                && p.distance >= minimum
                && p.distance < maximum
                && !excluded.is_some_and(|old| {
                    old.instance == p.instance
                        && old.triangle == p.triangle
                        && old.distance == p.distance
                })
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
}
pub(super) fn classify_next(previous: Plane, next: Option<Plane>) -> &'static str {
    match next {
        None => "miss",
        Some(p)
            if p.distance == previous.distance
                && (p.instance != previous.instance || p.triangle != previous.triangle) =>
        {
            "coincident-distinct"
        }
        Some(p) if p.distance <= previous.distance => "nonprogress",
        Some(_) => "progress",
    }
}

/// Controlled unit-axis plane only. Inputs are the actual CPU-packed affine row
/// and uploaded ray, not GPU outputs. Round the affine local ray first, then
/// solve its scalar plane equation; this does not duplicate triangle/BVH math.
pub(super) fn packed_axis_plane_distance(
    uploaded_origin: f32,
    uploaded_direction: f32,
    inverse_scale: f32,
    inverse_translation: f32,
    local_plane: f32,
) -> f32 {
    assert!(inverse_scale.abs() == 1.0);
    assert!(uploaded_direction.abs() == 1.0);
    let origin = (f64::from(inverse_scale) * f64::from(uploaded_origin)
        + f64::from(inverse_translation)) as f32;
    let direction = (f64::from(inverse_scale) * f64::from(uploaded_direction)) as f32;
    ((f64::from(local_plane) - f64::from(origin)) / f64::from(direction)) as f32
}
