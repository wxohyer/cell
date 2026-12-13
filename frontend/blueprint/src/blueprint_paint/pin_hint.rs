//! 引脚提示位于非交互覆盖层。位置和字号使用屏幕坐标，不参与命中或图布局。
use super::is_implicit_conversion;
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{PinDirection, PinType};
use eui::{Renderer, StrokeStyle};
use math::{Color32, Rect, Vec2};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PinHint {
    Port(PinDirection, PinType),
    Compatible(PinType),
    Convert(PinType, PinType),
    Blocked(PinType),
}

impl PinHint {
    pub(crate) fn connection(from: PinType, to: PinType) -> Self {
        if is_implicit_conversion(from, to) {
            Self::Convert(from, to)
        } else {
            Self::Compatible(if from == PinType::Any { to } else { from })
        }
    }

    fn label(self) -> String {
        match self {
            Self::Port(direction, ty) => {
                let label = match direction {
                    PinDirection::Input => "输入",
                    PinDirection::Output => "输出",
                };
                format!("{} · {label}", ty.label())
            }
            Self::Compatible(ty) => format!("可连接 · {}", ty.label()),
            Self::Convert(from, to) => format!("{} → {}", from.label(), to.label()),
            Self::Blocked(ty) => format!("不可连接 · {}", ty.label()),
        }
    }

    fn bounds(viewport: Rect, anchor: Vec2, direction: PinDirection, width: f32) -> Option<Rect> {
        let height = 24.;
        let min = viewport.min + Vec2::splat(5.);
        let max = viewport.max - Vec2::splat(5.);
        if !width.is_finite()
            || max.x - width < min.x
            || height > max.y - min.y
            || anchor.x < viewport.min.x
            || anchor.x > viewport.max.x
            || anchor.y < viewport.min.y
            || anchor.y > viewport.max.y
        {
            return None;
        }
        // 横向错开端口列，避免遮住同一节点的相邻端点。
        let left = match direction {
            PinDirection::Input => anchor.x - width - 16.,
            PinDirection::Output => anchor.x + 16.,
        }
        .clamp(min.x, max.x - width);
        let top = if anchor.y - 18. - height >= min.y {
            anchor.y - 18. - height
        } else if anchor.y + 18. + height <= max.y {
            anchor.y + 18.
        } else {
            return None;
        };
        let origin = Vec2::new(left, top);
        Some(Rect::from_min_max(
            origin,
            origin + Vec2::new(width, height),
        ))
    }

    pub(crate) fn draw(
        self,
        colors: CanvasColors,
        r: &mut Renderer<'_>,
        (anchor, direction): (Vec2, PinDirection),
        viewport: Rect,
        opacity: f32,
    ) {
        let label = self.label();
        let width = r
            .layout_text(&label, 11.5, Vec2::ZERO, None)
            .bounds
            .width()
            .ceil()
            + 35.;
        let Some(rect) = Self::bounds(viewport, anchor, direction, width) else {
            return;
        };
        let fade = |c: Color32| c.with_alpha((opacity * f32::from(c.a())).round() as u8);
        let center = rect.min + Vec2::new(12., 12.);
        let color = match self {
            Self::Port(_, ty) | Self::Compatible(ty) | Self::Convert(_, ty) => colors.pin(ty),
            Self::Blocked(_) => colors.danger(Color32::from_rgb(255, 122, 136)),
        };
        r.draw_rounded_rect_with_shadow(
            rect,
            7.,
            Some(fade(colors.surface(Color32::from_rgb(25, 30, 39)))),
            Some(StrokeStyle::new(
                fade(colors.border(Color32::from_rgb(83, 96, 118))),
                1.,
            )),
            Some(eui::Shadow {
                offset: Vec2::new(0., 2.),
                blur: 6.,
                spread: 0.,
                color: fade(colors.shadow(72)),
            }),
        );
        let stroke = StrokeStyle::new(fade(color), 1.8);
        let pt = |x, y| center + Vec2::new(x, y);
        match self {
            Self::Port(..) => r.draw_circle(center, 3.8, Some(fade(color)), None),
            Self::Compatible(_) => {
                r.draw_polyline_aa(&[pt(-4., 0.), pt(-1., 3.), pt(5., -3.)], stroke)
            }
            Self::Convert(from, _) => {
                r.draw_circle(pt(-2.5, 0.), 3., Some(fade(colors.pin(from))), None);
                r.draw_circle(pt(3., 0.), 3., Some(fade(color)), None);
            }
            Self::Blocked(_) => {
                r.draw_polyline_aa(&[pt(-3.5, -3.5), pt(3.5, 3.5)], stroke);
                r.draw_polyline_aa(&[pt(-3.5, 3.5), pt(3.5, -3.5)], stroke);
            }
        }
        r.draw_text(
            rect.min + Vec2::new(23., 4.5),
            &label,
            fade(colors.text(Color32::from_rgb(233, 240, 248))),
            11.5,
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direction_and_connection_feedback_distinguish_conversion_from_wildcards() {
        use PinType::*;
        assert_eq!(
            PinHint::Port(PinDirection::Output, Boolean).label(),
            "布尔 · 输出"
        );
        assert_eq!(PinHint::connection(Integer, Number).label(), "整数 → 浮点");
        assert_eq!(
            PinHint::connection(Number, Any),
            PinHint::Compatible(Number)
        );
        assert_eq!(
            PinHint::connection(Any, Vector),
            PinHint::Compatible(Vector)
        );
        assert_ne!(
            PinHint::Blocked(Integer).label(),
            PinHint::connection(Integer, Integer).label()
        );
    }

    #[test]
    fn conversion_hint_shows_both_pin_colors_and_readable_text() {
        let mut font = eui::FontAtlas::default();
        for theme in [eui::Theme::dark(), eui::Theme::light()] {
            let colors = CanvasColors::from_theme(&theme);
            let mut r = Renderer::new(&mut font, None);
            PinHint::connection(PinType::Integer, PinType::String).draw(
                colors,
                &mut r,
                (Vec2::new(220., 90.), PinDirection::Input),
                Rect::from_min_max(Vec2::ZERO, Vec2::new(500., 200.)),
                1.,
            );
            let mesh = r.into_mesh();
            assert!(!mesh.glyphs.is_empty());
            for ty in [PinType::Integer, PinType::String] {
                assert!(mesh.vertices.iter().any(|v| v.color == colors.pin(ty)));
            }
        }
    }

    #[test]
    fn hint_keeps_clear_of_the_pointer_and_stays_inside_the_canvas() {
        let view = Rect::from_min_max(Vec2::new(90., 110.), Vec2::new(400., 400.));
        for anchor in [view.min, view.max] {
            let hint = PinHint::bounds(view, anchor, PinDirection::Input, 144.).unwrap();
            assert!(hint.min.x >= view.min.x && hint.max.x <= view.max.x);
            assert!(hint.min.y >= view.min.y && hint.max.y <= view.max.y);
            assert!(hint.max.y < anchor.y || hint.min.y > anchor.y);
        }
        let middle = Vec2::new(250., 200.);
        let input = PinHint::bounds(view, middle, PinDirection::Input, 108.).unwrap();
        let output = PinHint::bounds(view, middle, PinDirection::Output, 108.).unwrap();
        assert!(input.max.x < middle.x && output.min.x > middle.x);
        assert!(PinHint::bounds(view, view.min, PinDirection::Input, 350.).is_none());
    }
}
