use cell_graphics::{
    UiLiquifyBrush, UiLiquifyBulgeBrush, UiPostProcessStack as CpuPostProcessStack,
};
use math::Vec2;
use render::UiPostProcessStack;

#[test]
fn liquify_accepts_both_brush_modes_and_resets_on_a_fresh_frame() {
    let mut frame = CpuPostProcessStack::default();
    let mut stack = UiPostProcessStack::new();
    let brush = UiLiquifyBulgeBrush {
        pos: Vec2::new(12.0, 8.0),
        radius: 27.0,
        pressure: 0.7,
        coefficient: 0.06,
        iterations: 8,
    };
    frame.push_liquify_bulge(brush);
    frame.push_liquify_brush(
        UiLiquifyBrush::new(Vec2::ZERO, 12.0, Vec2::new(1.0, 0.0), 2.0),
        2.0,
    );
    stack.sync_from_mesh(&frame);
    assert!(stack.has_active_passes());
    stack.clear_mesh_effects();
    assert!(!stack.has_active_passes());

    frame.clear();
    frame.push_liquify_bulge(brush);
    stack.sync_from_mesh(&frame);
    assert!(stack.has_active_passes());

    frame.clear();
    frame.push_liquify_bulge(UiLiquifyBulgeBrush {
        iterations: 0,
        ..brush
    });
    stack.sync_from_mesh(&frame);
    assert!(frame.is_empty());
    assert!(!stack.has_active_passes());
}
