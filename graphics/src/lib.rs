//! CPU two-dimensional paint data. No Widget or GPU ownership.
pub mod effect;
pub mod export;
pub mod legacy;
pub mod paint;
pub use effect::{
    EFFECT_BACKDROP_BLUR_MODE, EFFECT_DROP_SHADOW_MODE, EFFECT_GLASS_MODE,
    EFFECT_INNER_SHADOW_MODE, EFFECT_NOISE_MODE, EFFECT_ROUNDED_FILL_MODE,
    EFFECT_ROUNDED_STROKE_MODE, EFFECT_TEXTURE_MODE, MAX_BACKDROP_SNAPSHOTS, MAX_EFFECT_PARAMS,
    MAX_FILTER_LAYERS, UiBackdropRequest, UiEffectParam, UiFilterBlur, UiFilterLayer,
    is_backdrop_mode, is_effect_param_mode, normalize_radii, sd_rounded_box,
};
pub use legacy::svg_icon::{SvgIcon, SvgIconError};
pub use paint::{
    GlyphQuad, SvgIconOptions, TextureMapping, UiDrawKind, UiDrawRange, UiMesh, UiMeshBuilder,
    UiMeshCheckpoint, UiPrimitiveKind, UiPrimitiveRange, UiTransformSlot, Vertex,
};

pub mod paint_image;
pub mod post_process;
pub mod glyph_gpu;
pub mod graph_gpu;
pub mod surface_gpu;
pub mod svg;
pub mod vector_cache;
pub use post_process::{
    UiLiquifyBrush, UiLiquifyBulgeBrush, UiLiquifyEffect, UiPostProcessEffect, UiPostProcessStack,
};
pub use glyph_gpu::{
    DEFAULT_GLYPH_GAMMA_EXP, GLYPH_GAMMA_SCALE, GLYPH_MODE_ALPHA8, GLYPH_MODE_MSDF,
    GLYPH_MODE_SDF, GLYPH_PX_RANGE_SCALE, GlyphClipRect, GlyphInstanceCompact,
    pack_glyph_clip_and_gamma, pack_glyph_color_rgba8, pack_glyph_sdf_params, pack_unorm16x2,
    unpack_glyph_clip_and_gamma, unpack_glyph_color_rgba8, unpack_glyph_sdf_params,
    unpack_unorm16x2,
};
pub use graph_gpu::{
    GRID_PATTERN_CROSS, GRID_PATTERN_DOTS, GRID_PATTERN_LINES, GraphCameraUniform,
    GraphPinInstance, GridUniform, PIN_SHAPE_CIRCLE, PIN_SHAPE_DIAMOND, PIN_SHAPE_EXEC_ARROW,
    PIN_SHAPE_HOLLOW_RING, PIN_SHAPE_REROUTE_DOT, PIN_SHAPE_SQUARE, PIN_STATE_COMPATIBLE,
    PIN_STATE_CONNECTED, PIN_STATE_ERROR, PIN_STATE_HOVERED, PIN_STATE_INCOMPATIBLE_DIM,
    PIN_STATE_SELECTED, WIRE_FLAG_DIMMED, WIRE_FLAG_ERROR, WIRE_FLAG_EXEC_FLOW, WIRE_FLAG_HOVERED,
    WIRE_FLAG_ORB_LAYER, WIRE_FLAG_PREVIEW, WIRE_FLAG_SELECTED, WireSegInstance, WireThemeUniform,
    pack_graph_rgba8, unpack_graph_rgba8,
};
pub use surface_gpu::{
    BorderBeamInstance, SurfaceDrawCmd, SurfaceDrawEntry, SurfaceGlobals, SurfaceInstance,
    SurfaceInstanceCompact,
    SurfaceUniforms, f16_to_f32, f32_to_f16, pack_f16x2, pack_rgba8_premul, pack_rgba8_unorm,
    unpack_f16x2,
};
