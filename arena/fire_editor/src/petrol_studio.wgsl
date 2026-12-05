fn stageEnvironment(direction: vec3f) -> vec3f {
    let backdrop = exp(-6.0 * dot(direction - frame.forward.xyz,
        direction - frame.forward.xyz));
    return mix(vec3f(0.0032, 0.004, 0.0054), vec3f(0.027, 0.034, 0.044), backdrop);
}

fn stageLighting(n: vec3f, view: vec3f, base: vec3f, metallic: f32,
    roughness: f32, alpha: f32, occlusion: f32) -> vec3f {
    let diffuse = base * (1.0 - metallic);
    var color = vec3f(0.0);
    // 中性主光照亮剖面，侧面的柔光分开机壳边缘和深色管道。
    let key = normalize(vec3f(-0.42, 0.64, 0.65));
    let fill = normalize(vec3f(0.79, 0.26, 0.52));
    let rim = normalize(vec3f(0.1, 0.94, -0.42));
    let reflected = reflect(-view, n);
    let upper = smoothstep(-0.36, 0.87, reflected.y);
    let strip = pow(max(0., dot(reflected, key)), mix(34., 3., roughness));
    let env = vec3f(0.10 + 0.52 * upper + 0.77 * strip);
    color = (diffuse * (0.20 + 0.22 * max(0.0, n.y))
        + env * mix(vec3f(0.04), base, metallic)) * occlusion;
    color += reflectance(n, view, key, base, metallic, alpha) * 2.7;
    color += reflectance(n, view, fill, base, metallic, alpha)
        * vec3f(0.69, 0.77, 0.9);
    color += reflectance(n, view, rim, base, metallic, alpha) * 1.5;
    return color;
}
