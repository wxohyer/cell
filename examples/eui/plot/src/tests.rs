use super::*;
use eui::Widget;
#[test]
fn range_inputs_have_real_interactive_height_in_the_host_layout() {
    let mut app = <Demo as EuiApplication>::init();
    let size = Vec2::new(1180., 820.);
    let frame = app.update(&Default::default(), size);
    app.process_frame(frame, size);
    app.ui.runtime_mut().render(size);
    fn collect(w: &dyn Widget, out: &mut Vec<math::Rect>) {
        if w.as_any().is::<eui::InputNumber>() {
            out.push(w.bounds());
        }
        w.visit_all_children(&mut |child| collect(child, out));
    }
    let mut inputs = Vec::new();
    collect(app.ui.runtime().scene().root(), &mut inputs);
    assert_eq!(inputs.len(), 4);
    for bounds in inputs {
        assert!(
            bounds.height() >= 34. && bounds.width() >= 90.,
            "range input must have a real clickable area: {bounds:?}"
        );
        assert!(bounds.max.y <= size.y);
    }
}
