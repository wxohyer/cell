//! 蓝图画布的无状态绘制入口。画布决定图层顺序，节点和引脚只读取本帧投影。
//! 保留绘制与动态重绘共享节点布局、连线采样和文字缩放策略。

use eui::Renderer;
use math::{Color32, Vec2};

use crate::blueprint_theme::BlueprintCanvasTheme;

mod compact;
mod constant;
mod debug;
mod formula;
mod grid;
mod inline;
mod interface;
mod node;
mod pin;
mod pin_hint;
mod print;
mod repulsion;
mod style;
mod wire;
mod wire_feedback;

pub(crate) use formula::FormulaCache;
pub use grid::{BlueprintGpuFrame, BlueprintGrid, grid_style};
pub(crate) use node::NodeHeader;
pub(crate) use pin_hint::PinHint;
pub(crate) use repulsion::{Contact, Repulsion};
pub(crate) use style::{
    default_header_icon, flow_control_icon, is_implicit_conversion, template_tint,
};
pub use style::{pin_color, template_color};
pub(crate) use wire::{DragWireSense, WireEmphasis, WireObstacle};
pub(crate) use wire_feedback::WireFusion;

pub(crate) const REPULSION_TIP_RADIUS: f32 = 5.5;

const HEADER_HEIGHT: f32 = BlueprintCanvasTheme::DEFAULT.node_header_height;
const PIN_TOP: f32 = BlueprintCanvasTheme::DEFAULT.node_pin_top;
const PIN_GAP: f32 = BlueprintCanvasTheme::DEFAULT.node_pin_gap;
const WIRE_RING_WIDTH: f32 = BlueprintCanvasTheme::DEFAULT.wire_ring_width;

/// 节点、Pin、连线和文字绘制的函数入口，不持有作品或运行状态。
pub struct BlueprintPaint;

/// 画布文字只按少量二次幂 LOD 光栅化，再将几何变换到精确画布比例。
/// 连续捏合若每帧创建新字号会使共享图集无界增长；行内值编辑的动态重绘会将其放大为进程级内存峰值。
pub(crate) fn draw_zoomed_text(
    renderer: &mut Renderer<'_>,
    origin: Vec2,
    text: &str,
    color: Color32,
    base_font_size: f32,
    canvas_scale: f32,
    max_width: Option<f32>,
) {
    if text.is_empty()
        || !origin.x.is_finite()
        || !origin.y.is_finite()
        || !base_font_size.is_finite()
        || base_font_size <= 0.0
        || !canvas_scale.is_finite()
        || canvas_scale <= 0.0
    {
        return;
    }
    let raster_scale = canvas_scale.log2().round().exp2().clamp(0.125, 8.0);
    let raster_scale = renderer.zoom_text_lod(base_font_size, raster_scale);
    let desired_font_size = base_font_size * canvas_scale;
    renderer.draw_text_with_raster_lod(
        origin,
        text,
        color,
        desired_font_size,
        max_width,
        base_font_size * raster_scale,
    );
}

#[cfg(test)]
mod tests;
