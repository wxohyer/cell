use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{WidgetExt, WidgetSurface};

    #[test]
    fn setting_bounds_reuses_the_slider_and_normalizes_its_endpoints() {
        let mut slider = Slider::new(0., 10.);
        slider.set_range_values([2., 8.]);
        let id = slider.id();
        slider.set_bounds(5., 6.);
        assert_eq!(slider.id(), id);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        slider.set_bounds(f32::NAN, 8.);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        slider.set_bounds(4., 12.);
        assert_eq!(slider.range_values(), Some([5., 6.]));
        assert_eq!(slider.normalize_value(13.), 12.);
    }

    #[test]
    fn tooltip_text_preserves_fractional_origins_off_grid_marks_and_small_continuous_values() {
        let mut offset = Slider::new(0.15, 1.15);
        offset.set_step(Some(0.1));
        offset.set_value(0.25);
        assert_eq!(offset.tooltip_text(), "0.25");

        let mut marked = Slider::new(0.0, 100.0);
        marked.set_step(Some(10.0));
        marked.set_marks(vec![SliderMark::new(37.5, "exact mark")]);
        marked.set_value(37.5);
        assert_eq!(marked.tooltip_text(), "37.5");

        let mut continuous = Slider::new(0.0, 0.001);
        for value in [0.0000345_f32, 1e-18_f32] {
            continuous.set_value(value);
            let text = continuous.tooltip_text();
            assert!(
                text.parse::<f64>().unwrap() > 0.0,
                "{value} must not display as zero: {text}"
            );
            assert!(!text.ends_with('.'));
        }
        let mut ordinary = Slider::new(0.0, 100.0);
        ordinary.set_value(34.5);
        assert_eq!(ordinary.tooltip_text(), "34.5");
    }
    use crate::{font::FontAtlas, widgets::PointerState};

    #[test]
    fn slot_slider_uses_external_track_geometry_and_keeps_legacy_preferred_size() {
        let mut slider = Slider::new(0.0, 100.0);
        let preferred = slider.preferred_size();
        let origin = Vec2::new(20.0, 40.0);
        let size = Vec2::new(400.0, 80.0);
        slider.layout(origin, size);
        assert_eq!(slider.bounds().size(), preferred);

        let slot = Rect::from_min_max(origin, origin + size);
        slider.arrange_in_slot(slot);
        assert_eq!(slider.bounds(), slot);
        assert_eq!(slider.preferred_size(), preferred);
        let track = slider.track_rect();
        assert_eq!(track.min.x, slot.min.x + slider.style.padding.x);
        assert_eq!(track.max.x, slot.max.x - slider.style.padding.x);
        assert_eq!(
            (track.min.y + track.max.y) * 0.5,
            (slot.min.y + slot.max.y) * 0.5
        );
        slider.update_from_pointer(Vec2::new(track.min.x + track.width() * 0.75, track.min.y));
        assert!((slider.value() - 75.0).abs() < 0.01);
        assert_eq!(slider.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn slider_uses_design_metrics_motion_and_aa_geometry() {
        let mut slider = Slider::new(0.0, 100.0);
        assert_eq!(slider.style().track_height, 4.0);
        assert!(matches!(
            slider.style().handle_shape,
            SliderHandleShape::Circle { radius } if (radius - 5.0).abs() < f32::EPSILON
        ));
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.mark_clean();
        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        assert!(response.drag_started);
        assert!((slider.value() - 50.0).abs() < 1.0);
        slider.advance_motion(0.03, MotionTheme::default());
        assert!(slider.motion.hover() > 0.0);
        assert!(slider.motion.press() > 0.0);
        assert!(slider.motion.focus() > 0.0);
        assert_eq!(slider.invalidation(), WidgetInvalidation::Paint);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        slider.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
        );
    }

    #[test]
    fn managed_slider_follows_runtime_theme() {
        let mut slider = Slider::new(0.0, 1.0);
        slider.apply_theme(&Theme::light());
        assert_eq!(slider.style().fill_color, Theme::light().palette.accent);
        assert_eq!(slider.style().handle_color, Color32::white());
    }

    #[test]
    fn disabled_slider_leaves_focus_and_pointer_interaction() {
        let mut slider = Slider::new(0.0, 100.0);
        slider.layout(Vec2::ZERO, slider.preferred_size());
        slider.set_enabled(false);

        let response = slider.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(100.0, 14.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });

        assert!(!slider.is_focusable());
        assert!(!WidgetExt::is_enabled(&slider));
        assert!(!response.drag_started);
        assert_eq!(slider.value(), 0.0);
    }
}

#[cfg(test)]
mod normalization_tests {
    use super::*;
    #[test]
    fn normalization_matches_setter_without_mutation() {
        let mut slider = Slider::new(-2., 10.);
        slider.set_step(Some(3.));
        for requested in [-10., -1., 0.5, 4.4, 20.] {
            let before = slider.value();
            let normalized = slider.normalize_value(requested);
            assert_eq!(slider.value(), before);
            slider.set_value(requested);
            assert_eq!(slider.value(), normalized);
        }
    }

    #[test]
    fn slider_alt_fine_tune_moves_one_tenth_step_and_double_click_resets_default() {
        let mut slider = Slider::new(0.0, 100.0).with_default_value(25.0);
        slider.set_step(Some(1.0));
        slider.set_value(50.0);
        slider.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));

        // Keyboard Alt+ArrowRight moves by 0.1 * step = 0.1
        let alt_val = slider
            .key_value(crate::UiKey::ArrowRight, 1, false, true)
            .expect("alt key value");
        assert!((alt_val - 50.1).abs() < 1e-4, "expected 50.1, got {alt_val}");
        assert!(slider.accept_handle_value_unquantized(0, alt_val));
        assert!((slider.value() - 50.1).abs() < 1e-4);

        // Shift+ArrowRight still moves by 10 * step = 10.0
        let shift_val = slider
            .key_value(crate::UiKey::ArrowRight, 1, true, false)
            .expect("shift key value");
        assert!((shift_val - 60.1).abs() < 1e-4);

        // Alt fine drag scales pointer movement by 0.1x
        slider.set_value(50.0);
        slider.drag_alt_fine = true;
        slider.fine_anchor = None;
        let (lo, hi) = slider.track_ends();
        let mid = (lo + hi) * 0.5;
        let _ = slider.update_from_pointer(Vec2::new(mid, 16.0)); // sets anchor
        let target_x = mid + (hi - lo) * 0.2; // normal would be +20, Alt should be +2
        assert!(slider.update_from_pointer(Vec2::new(target_x, 16.0)));
        assert!(
            (slider.value() - 52.0).abs() < 0.05,
            "expected ~52.0 under Alt fine drag, got {}",
            slider.value()
        );
    }
}
