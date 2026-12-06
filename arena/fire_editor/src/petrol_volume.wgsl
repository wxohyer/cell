// 供编辑器演示使用的切面材质。求解器仍输出原始场值。
fn volumeMaterial(f: vec4f, base: vec3f, position: vec3f, params: vec4f) -> VolumeMaterial {
  var field = f;
  let contained = petrol_chamber_coverage(position, params.x);
  field.y *= contained;
  field.z *= contained * contained;
  let intake = 1.0 - smoothstep(0.22, 0.43, position.x);
  let mixture = intake * smoothstep(0.008, 0.15, f.w)
      * (1.0 - smoothstep(0.1, 0.45, f.z));
  var albedo = mix(base, vec3f(0.12, 0.56, 1.0), mixture);
  // 进气混合气只着色，烟雾密度由共享体素场提供。
  let chamber_side = smoothstep(-0.53, -0.34, position.x)
      * (1.0 - smoothstep(0.35, 0.47, position.x));
  field.x *= 1.0 - max(params.w, 0.0) * chamber_side * (1.0 - contained);
  // 排气初段贴近喷口轴线，离开短射流段后交给原始体积扩散。
  let downstream = max(0.0, position.x - 1.24);
  let jet_radius = mix(0.12, 0.31, smoothstep(0.04, 0.73, downstream));
  let jet_distance = length(vec2f(position.y - 2.78 - downstream * 0.08, position.z + 0.075));
  let jet = 1.0 - smoothstep(jet_radius * 0.55, jet_radius, jet_distance);
  let clearance = select(-params.w, 1.0, params.w > 0.0);
  let mouth = smoothstep(1.17, 1.25, position.x);
  let nozzle = mouth * (1.0 - smoothstep(0.34, 0.84, downstream))
      * (1.0 - smoothstep(0.0, 0.25, clearance));
  field.x *= (1.0 - nozzle * (1.0 - jet)) * (1.0 + 1.3 * jet * nozzle);
  albedo = mix(albedo, vec3f(0.31, 0.33, 0.36), 0.48 * jet * nozzle);
  // 关阀后先清掉喷口旁的残余浓烟，软边沿下游移动，远处烟继续自然输运和消散。
  let rear = mix(-0.18, 0.56, clearance);
  let gap = mouth * (1.0 - smoothstep(rear, rear + 0.30, position.x - 1.24));
  field.x *= 1.0 - gap * smoothstep(0.0, 0.20, clearance);
  return VolumeMaterial(field, albedo);
}
