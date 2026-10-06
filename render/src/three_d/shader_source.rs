//! One source assembly path for runtime pipelines and backend validation tests.
pub fn static_preview_shader_source(shadowed: bool) -> String {
    let shadow = if shadowed {
        include_str!("shadow_sample.wgsl")
    } else {
        "fn direct_shadow(world:vec3<f32>,normal:vec3<f32>,light:vec3<f32>,index:u32,receive:f32)->f32{return 1.0;}"
    };
    format!(
        "{}\n{}\n{}",
        include_str!("view_types.wgsl"),
        include_str!("static_preview.wgsl"),
        shadow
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
