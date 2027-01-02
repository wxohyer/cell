mod bottom_bar;
mod title_bar;

#[cfg(test)]
mod tests;

pub use bottom_bar::{
    StatusBarAlignment, StatusBarItem, WorkbenchBottomBar, WorkbenchBottomBarStyle,
};
pub use title_bar::{WorkbenchTitleBar, WorkbenchTitleBarStyle};

pub(super) use crate::support::{rect_xywh, zero_rect};
use eui::layout::LayoutSupport;
use eui::{HitTestBehavior, LayoutConstraints, Renderer, StrokeStyle, Widget};
use math::{Color32, CornerRadii, Rect, Vec2};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkbenchBarEdge {
    Left,
    Right,
    Bottom,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WorkbenchTitleBarControl {
    pub edge: WorkbenchBarEdge,
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum LayoutControlPlacement {
    Leading,
    Trailing,
}

pub(super) fn title_bar_control_icon_bounds(bounds: Rect, inset: f32) -> Rect {
    let side = (bounds.width().min(bounds.height()) - 2.0 * inset.max(0.0)).clamp(0.0, 16.0);
    Rect::from_center_size((bounds.min + bounds.max) * 0.5, Vec2::splat(side))
}

#[derive(Clone, Copy)]
pub(crate) struct LayoutControlIconGeometry {
    pub outline: Rect,
    pub divider: [Vec2; 2],
    pub collapsed_indicator: Option<Rect>,
}

pub(crate) fn layout_control_icon_geometry(
    bounds: Rect,
    edge: WorkbenchBarEdge,
    expanded: bool,
) -> LayoutControlIconGeometry {
    let divider = match edge {
        WorkbenchBarEdge::Left => bounds.min.x + bounds.width() / 3.0,
        WorkbenchBarEdge::Right => bounds.min.x + bounds.width() * 2.0 / 3.0,
        WorkbenchBarEdge::Bottom => bounds.min.y + bounds.height() * 2.0 / 3.0,
    };
    let divider_segment = match edge {
        WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => [
            Vec2::new(divider, bounds.min.y),
            Vec2::new(divider, bounds.max.y),
        ],
        WorkbenchBarEdge::Bottom => [
            Vec2::new(bounds.min.x, divider),
            Vec2::new(bounds.max.x, divider),
        ],
    };
    let collapsed_indicator = if expanded {
        None
    } else {
        let thickness = bounds.width().min(bounds.height()) / 9.0;
        let length = bounds.width().min(bounds.height()) / 2.0;
        let center = match edge {
            WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => {
                Vec2::new(divider, (bounds.min.y + bounds.max.y) * 0.5)
            }
            WorkbenchBarEdge::Bottom => Vec2::new((bounds.min.x + bounds.max.x) * 0.5, divider),
        };
        Some(match edge {
            WorkbenchBarEdge::Left | WorkbenchBarEdge::Right => {
                Rect::from_center_size(center, Vec2::new(thickness, length))
            }
            WorkbenchBarEdge::Bottom => {
                Rect::from_center_size(center, Vec2::new(length, thickness))
            }
        })
    };
    LayoutControlIconGeometry {
        outline: bounds,
        divider: divider_segment,
        collapsed_indicator,
    }
}

pub(crate) fn render_layout_control_icon(
    renderer: &mut Renderer,
    geometry: LayoutControlIconGeometry,
    color: Color32,
) {
    let stroke = StrokeStyle::new(color, 1.0);
    let radius = (geometry.outline.width().min(geometry.outline.height()) * 2.0 / 18.0).max(1.0);
    renderer.draw_rounded_rect(
        geometry.outline,
        CornerRadii::same(radius),
        None,
        Some(stroke),
    );
    if let Some(indicator) = geometry.collapsed_indicator {
        renderer.draw_rounded_rect(
            indicator,
            CornerRadii::same(indicator.width().min(indicator.height()) * 0.5),
            Some(color),
            None,
        );
    } else {
        renderer.draw_polyline(&geometry.divider, stroke, false);
    }
}

pub(super) fn measured_slot_size(slot: &dyn Widget, available: Vec2) -> Vec2 {
    if !slot.visibility().participates_in_layout() {
        return Vec2::ZERO;
    }
    let constraints = LayoutConstraints::loose(available);
    constraints.constrain(slot.measure(constraints))
}

pub(super) fn arrange_title_slot(slot: &mut dyn Widget, origin: Vec2, size: Vec2) {
    if slot.layout_support() == LayoutSupport::Slot {
        slot.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    } else {
        slot.layout(origin, size);
    }
}

pub(super) fn collect_slot_interactive_regions(slot: &dyn Widget, clip: Rect, regions: &mut Vec<Rect>) {
    if !slot.visibility().is_visible() {
        return;
    }
    let Some(bounds) = clipped_region(slot.bounds(), clip) else {
        return;
    };
    match slot.hit_test_behavior() {
        HitTestBehavior::SelfAndChildren => regions.push(bounds),
        HitTestBehavior::None => {}
        HitTestBehavior::ChildrenOnly => {
            slot.visit_children(&mut |child| {
                collect_slot_interactive_regions(child, bounds, regions);
            });
        }
    }
}

fn clipped_region(bounds: Rect, clip: Rect) -> Option<Rect> {
    let bounds = Rect::from_min_max(
        Vec2::new(bounds.min.x.max(clip.min.x), bounds.min.y.max(clip.min.y)),
        Vec2::new(bounds.max.x.min(clip.max.x), bounds.max.y.min(clip.max.y)),
    );
    (bounds.width() > 0.0 && bounds.height() > 0.0).then_some(bounds)
}

pub(super) fn push_clipped_region(regions: &mut Vec<Rect>, bounds: Rect, clip: Rect) {
    if let Some(bounds) = clipped_region(bounds, clip) {
        regions.push(bounds);
    }
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

pub(super) fn default_command_shortcut() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "⌘P"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Ctrl+P"
    }
}

pub(super) fn render_search_icon(renderer: &mut Renderer, origin_mid_left: Vec2, size: f32, color: Color32) {
    let radius = size * 0.32;
    let lens_center = Vec2::new(
        origin_mid_left.x + radius + 0.6,
        origin_mid_left.y - size * 0.08,
    );
    renderer.draw_circle(lens_center, radius, None, Some(StrokeStyle::new(color, 1.25)));
    let diag = radius * std::f32::consts::FRAC_1_SQRT_2;
    let handle_start = Vec2::new(lens_center.x + diag, lens_center.y + diag);
    let handle_end = Vec2::new(
        origin_mid_left.x + size - 0.5,
        origin_mid_left.y + size * 0.42,
    );
    renderer.draw_polyline_aa(&[handle_start, handle_end], StrokeStyle::new(color, 1.35));
}

pub(super) fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |from: u8, to: u8| -> u8 {
        ((from as f32) + ((to as f32) - (from as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(
        lerp(a.r(), b.r()),
        lerp(a.g(), b.g()),
        lerp(a.b(), b.b()),
        lerp(a.a(), b.a()),
    )
}

