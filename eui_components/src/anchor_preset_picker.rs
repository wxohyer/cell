//! Presentation-only anchor presets; the author frontend owns conversion and commands.
use eui::{Renderer, StrokeStyle};
use math::{Color32, Rect, Vec2};

pub struct AnchorPresetPicker;

impl AnchorPresetPicker {
    pub const NAMES: [&'static str; 12] = [
        "左上",
        "上中",
        "右上",
        "左中",
        "居中",
        "右中",
        "左下",
        "下中",
        "右下",
        "横拉伸",
        "纵拉伸",
        "全拉伸",
    ];
    pub const WIDTH: f32 = 244.;
    pub const HEIGHT: f32 = 88.;

    pub fn bounds(row: Rect, viewport: Rect) -> Rect {
        let width = Self::WIDTH.min((viewport.width() - 8.).max(80.));
        let x = (row.max.x - width - 4.).max(viewport.min.x + 4.);
        let y = (row.max.y + 2.)
            .min(viewport.max.y - Self::HEIGHT - 4.)
            .max(viewport.min.y + 4.);
        Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + Self::HEIGHT))
    }

    pub fn hit(bounds: Rect, point: Vec2) -> Option<&'static str> {
        if point.x < bounds.min.x
            || point.x >= bounds.max.x
            || point.y < bounds.min.y
            || point.y >= bounds.max.y
        {
            return None;
        }
        let column =
            ((point.x - bounds.min.x - 4.) / ((bounds.width() - 8.) / 4.)).floor() as isize;
        let row = ((point.y - bounds.min.y - 4.) / 27.).floor() as isize;
        if !(0..4).contains(&column) || !(0..3).contains(&row) {
            return None;
        }
        Self::NAMES.get(row as usize * 4 + column as usize).copied()
    }

    pub fn paint(renderer: &mut Renderer, bounds: Rect) {
        renderer.draw_rect(
            bounds,
            Some(Color32::from_rgb(28, 37, 47)),
            Some(StrokeStyle::new(Color32::from_rgb(90, 113, 132), 1.)),
        );
        let width = (bounds.width() - 8.) / 4.;
        for (index, label) in Self::NAMES.iter().enumerate() {
            let x = bounds.min.x + 4. + (index % 4) as f32 * width;
            let y = bounds.min.y + 4. + (index / 4) as f32 * 27.;
            let cell = Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width - 3., y + 24.));
            renderer.draw_rect(
                cell,
                Some(Color32::from_rgb(45, 59, 73)),
                Some(StrokeStyle::new(Color32::from_rgb(69, 84, 99), 1.)),
            );
            renderer.draw_text(
                cell.min + Vec2::new(5., 4.),
                label,
                Color32::from_rgb(207, 221, 232),
                11.,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_presets_have_separate_targets_and_popup_stays_in_viewport() {
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 400.));
        let row = Rect::from_min_max(Vec2::new(0., 370.), Vec2::new(300., 396.));
        let bounds = AnchorPresetPicker::bounds(row, viewport);
        assert!(bounds.min.y >= viewport.min.y && bounds.max.y <= viewport.max.y);
        for (index, name) in AnchorPresetPicker::NAMES.iter().enumerate() {
            let point = bounds.min
                + Vec2::new(
                    4. + (index % 4) as f32 * 59. + 20.,
                    4. + (index / 4) as f32 * 27. + 12.,
                );
            assert_eq!(AnchorPresetPicker::hit(bounds, point), Some(*name));
        }
        let narrow = AnchorPresetPicker::bounds(
            Rect::from_min_max(Vec2::new(0., 40.), Vec2::new(180., 66.)),
            Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 400.)),
        );
        assert!(narrow.max.x <= 180.);
        assert_eq!(
            AnchorPresetPicker::hit(
                narrow,
                narrow.min + Vec2::new(4. + 3.5 * 41., 4. + 2.5 * 27.)
            ),
            Some("全拉伸")
        );
    }
}
