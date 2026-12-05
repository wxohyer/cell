fn stageEnvironment(direction: vec3f) -> vec3f {
    return environment(direction) * 0.45;
}

fn stageLighting(n: vec3f, view: vec3f, base: vec3f, metallic: f32,
    roughness: f32, alpha: f32, occlusion: f32) -> vec3f {
    let diffuse = base * (1.0 - metallic);
    var color = vec3f(0.0);
    let sun = vec3f(0.39036, 0.78072, 0.48795);
    let fill = normalize(vec3f(4.0, 7.0, 6.0));
    let fill_color = vec3f(0.55834, 0.66539, 0.79130);
    let hemi = mix(vec3f(0.03190, 0.03071, 0.04374), fill_color, 0.5 + 0.5 * n.y);
    color = diffuse * (environment_diffuse(n) + hemi * (0.7 / 3.14159265));
    color *= occlusion;
    color += reflectance(n, view, sun, base, metallic, alpha) * 3.0;
    color += fill_color * reflectance(n, view, fill, base, metallic, alpha) * 1.5;
    let reflected = mix(environment(reflect(-view, n)), environment_diffuse(n), roughness);
    color += reflected * mix(vec3f(0.04), base, metallic) * (1.0 - roughness * 0.4);
    return color;
}
