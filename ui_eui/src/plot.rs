//! Narrow Plot projection adapter. No VM, provider, project or function binding.
use eui::widgets::UiPropertyValue;
use eui::{UiAction, UiActionKind, UiActionValue, UiElement, Widget};
use eui_components::plot::{Plot, PlotViewMode};
pub use eui_components::plot::{
    PlotAnnotation as Annotation, PlotAspect as Aspect, PlotAxes as Axes,
    PlotConfiguration as Configuration, PlotLineStyle as LineStyle, PlotStatus as Status,
    PlotView as View,
};
use math::plot::SampledCurve;
use math::{Color32, Vec2};
use std::sync::Arc;

pub fn configuration(element: &UiElement) -> Result<Configuration, String> {
    Configuration::from_element(element).map_err(|e| e.to_string())
}
pub fn normalize(mut view: View, aspect: Aspect, pixels: Vec2) -> Result<View, String> {
    view.validate().map_err(|e| e.to_string())?;
    if aspect == Aspect::EqualUnits && pixels.x > 0. && pixels.y > 0. {
        let scale = ((view.x[1] - view.x[0]) / pixels.x as f64)
            .max((view.y[1] - view.y[0]) / pixels.y as f64);
        let center = [
            view.x[0] * 0.5 + view.x[1] * 0.5,
            view.y[0] * 0.5 + view.y[1] * 0.5,
        ];
        view.x = [
            center[0] - scale * pixels.x as f64 * 0.5,
            center[0] + scale * pixels.x as f64 * 0.5,
        ];
        view.y = [
            center[1] - scale * pixels.y as f64 * 0.5,
            center[1] + scale * pixels.y as f64 * 0.5,
        ];
    }
    view.validate().map_err(|e| e.to_string())?;
    Ok(view)
}
fn plot(widget: &mut dyn Widget) -> Result<&mut Plot, String> {
    widget
        .as_any_mut()
        .downcast_mut::<Plot>()
        .ok_or_else(|| "source is not a Plot widget".into())
}
pub fn pixels(widget: &dyn Widget) -> Option<Vec2> {
    let rect = widget.as_any().downcast_ref::<Plot>()?.plot_rect();
    Some(rect.size())
}
pub fn view(widget: &dyn Widget) -> Option<View> {
    Some(widget.as_any().downcast_ref::<Plot>()?.view())
}
pub fn set_view(widget: &mut dyn Widget, view: View) -> Result<(), String> {
    plot(widget)?
        .contain_view(view)
        .map(|_| ())
        .map_err(|e| e.to_string())
}
pub fn take_view_intent(widget: &mut dyn Widget) -> Option<View> {
    widget
        .as_any_mut()
        .downcast_mut::<Plot>()?
        .take_view_request()
}
/// A point requested by a captured Plot gesture, in the displayed world coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct PointDrag {
    pub id: String,
    pub x: f64,
    pub y: f64,
}

pub fn point_drag_intent(action: &UiAction) -> Option<PointDrag> {
    let UiActionValue::Property {
        key,
        value: UiPropertyValue::Vector2([x, y]),
    } = &action.value
    else {
        return None;
    };
    (action.kind == UiActionKind::Moved && !key.is_empty() && x.is_finite() && y.is_finite()).then(
        || PointDrag {
            id: key.clone(),
            x: *x,
            y: *y,
        },
    )
}
pub fn apply_view(widget: &mut dyn Widget, configuration: Configuration) -> Result<(), String> {
    configuration.view.validate().map_err(|e| e.to_string())?;
    if configuration.aspect == Aspect::EqualUnits && matches!(configuration.zoom, Axes::X | Axes::Y)
    {
        return Err("single-axis zoom conflicts with equal units".into());
    }
    let size = pixels(widget).ok_or_else(|| "source is not a Plot widget".to_owned())?;
    let actual = normalize(configuration.view, configuration.aspect, size)?;
    let close = |a: f64, b: f64| (a - b).abs() <= 1e-10 * a.abs().max(b.abs()).max(1.0);
    if !actual
        .x
        .into_iter()
        .chain(actual.y)
        .zip(configuration.view.x.into_iter().chain(configuration.view.y))
        .all(|(a, b)| close(a, b))
    {
        return Err("exact ranges conflict with equal units".into());
    }
    let p = plot(widget)?;
    p.set_view_mode(PlotViewMode::Controlled)
        .map_err(|e| e.to_string())?;
    p.set_aspect(Aspect::Independent)
        .map_err(|e| e.to_string())?;
    p.set_navigation(configuration.pan, configuration.zoom)
        .map_err(|e| e.to_string())?;
    p.set_aspect(configuration.aspect)
        .map_err(|e| e.to_string())?;
    p.set_view(configuration.view).map_err(|e| e.to_string())?;
    Ok(())
}
pub fn set_curve(
    widget: &mut dyn Widget,
    key: &str,
    label: &str,
    color: Color32,
    curve: Arc<SampledCurve>,
    visible: bool,
    status: Status,
) -> Result<(), String> {
    let p = plot(widget)?;
    p.set_sampled_curve(key, label, color, curve)
        .map_err(|e| e.to_string())?;
    p.set_series_visible(key, visible)
        .map_err(|e| e.to_string())?;
    p.set_external_status(key, status)
        .map_err(|e| e.to_string())
}

/// Display the saved series legend before the runtime supplies sampled points.
pub fn set_saved_curve_legend(
    widget: &mut dyn Widget,
    key: &str,
    label: &str,
    color: [f32; 4],
) -> Result<(), String> {
    let [red, green, blue, alpha] = color.map(|channel| (channel * 255.0).round() as u8);
    let color = Color32::from_rgba_unmultiplied(red, green, blue, alpha);
    let plot = plot(widget)?;
    plot.set_points(key, label, color, Vec::new())
        .map_err(|error| error.to_string())?;
    plot.set_external_status(key, Status::AwaitingRuntime)
        .map_err(|error| error.to_string())
}

pub fn set_curve_style_from_dto(
    widget: &mut dyn Widget,
    key: &str,
    stroke_width: Option<f32>,
    line_style: cell_ui::plot::PlotLineStyle,
) -> Result<(), String> {
    let style = match line_style {
        cell_ui::plot::PlotLineStyle::Solid => LineStyle::Solid,
        cell_ui::plot::PlotLineStyle::Dashed => LineStyle::Dashed,
        cell_ui::plot::PlotLineStyle::Dotted => LineStyle::Dotted,
    };
    set_curve_style(widget, key, stroke_width, style)
}

pub fn set_curve_style(
    widget: &mut dyn Widget,
    key: &str,
    stroke_width: Option<f32>,
    line_style: LineStyle,
) -> Result<(), String> {
    plot(widget)?
        .set_series_style(key, stroke_width, line_style)
        .map_err(|e| e.to_string())
}

pub use eui_components::plot::parse_annotations_attr;

pub fn static_annotations(element: &eui::UiElement) -> Result<Vec<Annotation>, String> {
    match element.attributes.get("annotations") {
        Some(raw) => eui_components::plot::parse_annotations_attr(raw),
        None => Ok(Vec::new()),
    }
}

pub fn annotations(widget: &dyn Widget) -> Option<Vec<Annotation>> {
    widget
        .as_any()
        .downcast_ref::<Plot>()
        .map(|p| p.annotations().to_vec())
}

pub fn set_annotations(widget: &mut dyn Widget, items: Vec<Annotation>) -> Result<(), String> {
    plot(widget)?
        .set_annotations(items)
        .map_err(|e| e.to_string())
}
pub fn set_trace(
    widget: &mut dyn Widget,
    key: &str,
    color: Color32,
    curve: Option<Arc<SampledCurve>>,
) -> Result<(), String> {
    let p = plot(widget)?;
    if let Some(curve) = curve {
        p.set_trace(key, color, curve).map_err(|e| e.to_string())?;
    } else {
        p.remove_trace(key);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{PointerState, UiFrame, UiInput, UiScene, WidgetSurface};
    use math::{Rect, plot::PlotPoint};

    fn point_scene(pan: Axes) -> (UiScene, Vec2, Vec2) {
        let size = Vec2::new(472., 306.);
        let mut plot = Plot::controlled();
        plot.set_navigation(pan, Axes::Both).unwrap();
        plot.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, size));
        let origin = PlotPoint::new(0., 0.);
        let center = plot.world_to_screen(origin).unwrap();
        set_annotations(
            &mut plot,
            vec![
                Annotation::Point {
                    position: origin,
                    label: "@drag:sample 可拖点".into(),
                    color: Color32::white(),
                },
                Annotation::Point {
                    position: PlotPoint::new(3., 0.),
                    label: "只读点".into(),
                    color: Color32::white(),
                },
            ],
        )
        .unwrap();
        let mut scene = UiScene::new(plot);
        scene.set_root_slot_layout(true);
        scene.update(size, UiInput::default());
        (scene, size, center)
    }

    fn pointer(position: Vec2, down: bool, up: bool) -> UiInput {
        UiInput {
            pointer: Some(PointerState {
                position,
                pressed: !up,
                released: up,
            }),
            pointer_pressed: down,
            ..Default::default()
        }
    }

    fn point_move(frame: UiFrame) -> PointDrag {
        assert!(
            !frame
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::ViewChanged)
        );
        let mut points = frame.actions.iter().filter_map(point_drag_intent);
        let point = points.next().expect("one point movement");
        assert!(points.next().is_none());
        assert_eq!(point.id, "sample");
        point
    }

    #[test]
    fn point_drag_keeps_grab_offset_and_uses_release_position_even_with_pan_locked() {
        let (mut scene, size, center) = point_scene(Axes::None);
        let grab = center + Vec2::new(5., 3.);
        let start = scene.update(size, pointer(grab, true, false));
        assert!(scene.has_active_pointer_capture());
        assert!(!start.actions.iter().any(|a| point_drag_intent(a).is_some()));
        let moved =
            point_move(scene.update(size, pointer(grab + Vec2::new(40., -20.), false, false)));
        assert!((moved.x - 2.).abs() < 1e-5 && (moved.y - 1.).abs() < 1e-5);
        let end = point_move(scene.update(size, pointer(grab + Vec2::new(500., 40.), false, true)));
        assert_eq!(end.x, 10.);
        assert!((end.y + 2.).abs() < 1e-5);
        assert!(!scene.has_active_pointer_capture());
    }

    #[test]
    fn cancelling_point_drag_restores_start_and_plain_annotations_still_pan() {
        let (mut scene, size, center) = point_scene(Axes::Both);
        scene.update(size, pointer(center, true, false));
        let moved =
            point_move(scene.update(size, pointer(center + Vec2::new(40., 0.), false, false)));
        assert!(moved.x > 0.);
        let cancelled = point_move(scene.update(
            size,
            UiInput {
                cancel: true,
                ..Default::default()
            },
        ));
        assert_eq!((cancelled.x, cancelled.y), (0., 0.));
        assert!(!scene.has_active_pointer_capture());
        scene.update(size, pointer(center, false, true));
        scene.update(size, pointer(center + Vec2::new(60., 0.), true, false));
        let pan = scene.update(size, pointer(center, false, true));
        assert!(
            pan.actions
                .iter()
                .any(|a| a.kind == UiActionKind::ViewChanged)
        );
        assert!(!pan.actions.iter().any(|a| point_drag_intent(a).is_some()));
    }

    #[test]
    fn saved_curve_legend_waits_for_runtime_without_sampling() {
        let mut plot = Plot::new();
        set_saved_curve_legend(
            &mut plot,
            "saved-curve",
            "Saved curve",
            [0.1, 0.2, 0.3, 1.0],
        )
        .unwrap();
        assert_eq!(
            plot.series_status("saved-curve"),
            Some(&Status::AwaitingRuntime)
        );
        assert!(
            plot.sampled_curve("saved-curve")
                .unwrap()
                .segments
                .is_empty()
        );
        assert_eq!(plot.advance_sampling(), 0);
    }
}
