// 这些剖面尺寸沿用 petrol.glb 的世界坐标，同时供烟火和气体示意使用。
const PETROL_BORE = 0.326;
const PETROL_CYLINDER_ROOF = 3.386;
const PETROL_SECTION = 0.027;
const PETROL_HEAD_CENTER = vec3f(0.0, 3.40, -0.075);
const PETROL_HEAD_RADII = vec3f(0.925, 0.128, 0.295);

fn petrol_chamber_coverage(p: vec3f, crown: f32) -> f32 {
    let bore = min(min(p.y - crown, PETROL_CYLINDER_ROOF - p.y),
        PETROL_BORE - length(p.xz));
    let head = 1.0 - length((p - PETROL_HEAD_CENTER) / PETROL_HEAD_RADII);
    return smoothstep(-0.022, 0.034, min(max(bore, head * 0.13), PETROL_SECTION - p.z));
}
