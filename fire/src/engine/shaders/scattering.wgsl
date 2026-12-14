// Optical thickness only along the path from this voxel toward the source.
// Clip before sampling the clamped page table, including for exterior lights.
fn smokeTransmission(box: FireProBox, p: vec3f, delta: vec3f) -> f32 {
    let extinction = u.optical.z * scattering.attenuation.x;
    let lengthLocal = length(delta);
    if extinction <= 0. || lengthLocal < 1e-6 { return 1.; }
    let direction = delta / lengthLocal;
    let span = min(lengthLocal, exitDistance(box, p, direction));
    if span <= 0. { return 1.; }
    let spacing = u.grid.x * f32(1u << (fieldShift() - renderSmokeShift()));
    let count = u32(clamp(ceil(span / spacing), 1., 24.));
    let ds = span / f32(count);
    var depth = 0.;
    for (var i = 0u; i < count; i++) {
        let q = p + direction * ((f32(i) + .5) * ds);
        depth += max(0., renderSmokeAt(box, q / u.grid.x)) * extinction * ds;
        if depth > 9. { return 0.; }
    }
    return exp(-depth);
}

fn scatteringPhase(mu: f32) -> f32 {
    let g = u.optical.w;
    return (1. - g*g) / (12.566371 * pow(max(.01, 1. + g*g - 2.*g*clamp(mu,-1.,1.)), 1.5));
}

fn scatteredFire(box: FireProBox, p: vec3f) -> vec3f {
    let position = (scattering.local_to_view * vec4f(p, 1.)).xyz;
    let incoming = select(scattering.eye.xyz, position - scattering.eye.xyz, scattering.eye.w > 0.);
    let viewRay = incoming * inverseSqrt(max(dot(incoming,incoming), 1e-10));
    var result = vec3f(0.);
    let own = u32(scattering.attenuation.w);
    if own != 0u && media.info.y >= 2u {
        let uv = (media.grids[own-1u].toGrid * vec4f(position,1.)).xyz;
        result = textureSampleLevel(scatteredLight,linearSampler,slabUV(uv,own-1u),0.).rgb;
    }
    if any(scattering.irradiance.xyz > vec3f(0.)) {
        let localSun = normalize((scattering.view_to_local * scattering.sun).xyz);
        let toEdge = localSun * exitDistance(box,p,localSun);
        let sunPhase = scatteringPhase(dot(viewRay,scattering.sun.xyz));
        let visibility = sunVisibility(position) * mediaVisibility(position,scattering.sun.xyz,1e20,own);
        result += scattering.irradiance.xyz * (sunPhase * smokeTransmission(box,p,toEdge) * visibility);
    }
    for (var i = 0u; i < 4u; i++) {
        let lamp = scattering.lamps[i];
        if lamp.positionKind.w == 0. { break; }
        let delta = lamp.positionKind.xyz - position;
        let energy = sceneRadiance(lamp,delta);
        if !any(energy > vec3f(0.)) { continue; }
        let local = (scattering.view_to_local * vec4f(delta,0.)).xyz;
        let phase = scatteringPhase(dot(viewRay,delta) * inverseSqrt(max(dot(delta,delta),1e-10)));
        result += energy * (phase * smokeTransmission(box,p,local) * mediaVisibility(position,delta,1.,own));
    }
    for (var i = 0u; i < 4u; i++) {
        if scattering.kinds[i] == 0u { break; }
        let point = scattering.points[i];
        let range = point.direction_range.w;
        let toLight = point.position_kind.xyz - position;
        let d2 = dot(toLight,toLight);
        if range <= 0. || d2 >= range * range { continue; }
        // Normalized Henyey-Greenstein phase in world space. A finite
        // source radius softens the singularity inside the flame.
        let soft = d2 + scattering.attenuation.y;
        let phase = scatteringPhase(dot(viewRay,toLight) * inverseSqrt(soft));
        let ratio = d2 / (range * range);
        let attenuation = (1. - ratio * ratio) / soft;
        let localDelta = (scattering.view_to_local * vec4f(toLight,0.)).xyz;
        let transmittance = smokeTransmission(box, p, localDelta)
            * mediaVisibility(position,toLight,1.,own)
            * pointVisibility(-toLight,range,scattering.shadowSlots[i]);
        var energy = point.color_intensity.rgb * point.color_intensity.w;
        if scattering.kinds[i] == 2u {
            // The final volume composite already applies this emitter's tint.
            energy /= max(scattering.tint.rgb * scattering.tint.a, vec3f(1e-6));
        }
        result += energy * (phase * attenuation * transmittance);
    }
    return min(result, vec3f(60000.));
}
