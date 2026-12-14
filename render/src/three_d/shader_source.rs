//! One source assembly path for runtime pipelines and backend validation tests.
const NO_SHADOW: &str = "fn direct_shadow(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>,index:u32,receive:f32)->f32{return 1.0;}
fn environment_visibility(world:vec3<f32>,normal:vec3<f32>,receive:f32)->f32{return 1.0;}";
pub fn static_preview_shader_source(shadowed: bool) -> String {
    let shadow = if shadowed {
        [
            cell_fire::engine::scattering::POINT_PROJECTION,
            include_str!("shadow_sample.wgsl"),
        ]
        .join("\n")
    } else {
        NO_SHADOW.to_owned()
    };
    format!(
        "{}\n{}\n{}\n{}",
        include_str!("view_types.wgsl"),
        concat!(
            include_str!("static_preview.wgsl"),
            "\n",
            include_str!("../anisotropy.wgsl"),
            "\n",
            include_str!("../sheen/ltc_table.wgsl"),
            "\n",
            include_str!("../sheen/ltc.wgsl"),
            "\n",
            include_str!("sheen.wgsl")
        ),
        shadow,
        "fn raster_transmission(input:VertexOutput,n:vec3<f32>,v:vec3<f32>,base:vec3<f32>,roughness:f32)->vec3<f32>{return vec3<f32>(0.0);}",
    )
}

/// Scene snapshot transmission uses the same material/vertex/BSDF source.
/// Group3 contains transmission resources, so directional-shadow sampling is a
/// declared missing approximation here rather than colliding with that group.
pub fn static_preview_transmission_shader_source() -> String {
    format!(
        "{}\n{}\n{}\n{}",
        include_str!("view_types.wgsl"),
        concat!(
            include_str!("static_preview.wgsl"),
            "\n",
            include_str!("../anisotropy.wgsl"),
            "\n",
            include_str!("../sheen/ltc_table.wgsl"),
            "\n",
            include_str!("../sheen/ltc.wgsl"),
            "\n",
            include_str!("sheen.wgsl")
        ),
        NO_SHADOW,
        include_str!("transmission.wgsl")
    )
}

/// Shared production display pass, used by both runtime and backend validation.
pub fn tonemap_shader_source() -> String {
    format!(
        "{}\n{}\n{}",
        include_str!("view_types.wgsl"),
        crate::display::DISPLAY_WGSL,
        include_str!("tonemap.wgsl")
    )
}
