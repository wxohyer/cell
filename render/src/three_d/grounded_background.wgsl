// dome-plane-v1: shared camera-visible projection; lighting never calls this.
fn grounded_background_direction(origin: vec3<f32>, direction: vec3<f32>, dome: vec4<f32>, center: vec4<f32>) -> vec3<f32> {
    if dome.w == 0.0 { return direction; }
    let relative = vec3<f32>(origin.x-center.x, (origin.y-dome.z)-dome.x, origin.z-center.y) / dome.y;
    let squared = dot(relative, relative);
    let floor_y = -dome.x/dome.y;
    if squared >= 1.0 || relative.y < floor_y { return direction; }
    let d = normalize(direction);
    let along = dot(relative, d);
    let discriminant = along*along + 1.0 - squared;
    if discriminant <= 0.0 { return direction; }
    var travel = sqrt(discriminant)-along;
    if d.y < -1e-12 {
        let floor_t = (floor_y-relative.y)/d.y;
        if floor_t >= 0.0 && floor_t < travel { travel = floor_t; }
    }
    let hit = relative+travel*d;
    let magnitude = dot(hit, hit);
    if magnitude <= 0.0 { return direction; }
    return hit*inverseSqrt(magnitude);
}
