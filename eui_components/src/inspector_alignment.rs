//! Compact alignment choices for narrow, retained Inspector rows.
use eui::{Renderer, StrokeStyle};
use math::{Color32, Rect, Vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentAxis {
    Horizontal,
    Vertical,
    Cross,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignmentChoice {
    Start,
    Center,
    End,
    Stretch,
}
impl AlignmentChoice {
    pub const ALL: [Self; 4] = [Self::Start, Self::Center, Self::End, Self::Stretch];
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Center => "Center",
            Self::End => "End",
            Self::Stretch => "Stretch",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|choice| choice.name().eq_ignore_ascii_case(value))
    }
}
/// Presentation-only geometry. The owning editor validates the current Slot and
/// converts a choice into one revision-bound Project Command.
pub struct AlignmentStrip {
    pub axis: AlignmentAxis,
    pub selected: Option<AlignmentChoice>,
    pub enabled: bool,
}
impl AlignmentStrip {
    pub const WIDTH: f32 = 144.;
    pub const HEIGHT: f32 = 24.;
    pub fn bounds(row: Rect) -> Rect {
        let right = (row.max.x - 8.).max(row.min.x);
        Rect::from_min_max(
            Vec2::new((right - Self::WIDTH).max(row.min.x), row.min.y),
            Vec2::new(right, row.min.y + Self::HEIGHT),
        )
    }
    pub fn hit(&self, bounds: Rect, point: Vec2) -> Option<AlignmentChoice> {
        if !self.enabled
            || point.x < bounds.min.x
            || point.x >= bounds.max.x
            || point.y < bounds.min.y
            || point.y >= bounds.max.y
        {
            return None;
        }
        let index = ((point.x - bounds.min.x) / (bounds.width() / 4.)).floor() as usize;
        AlignmentChoice::ALL.get(index).copied()
    }
    pub fn paint(&self, renderer: &mut Renderer, bounds: Rect) {
        let labels = match self.axis {
            AlignmentAxis::Horizontal => ["左", "中", "右", "拉伸"],
            AlignmentAxis::Vertical => ["上", "中", "下", "拉伸"],
            AlignmentAxis::Cross => ["起", "中", "末", "填充"],
        };
        let width = bounds.width() / 4.;
        for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
            let rect = Rect::from_min_max(
                Vec2::new(bounds.min.x + width * index as f32, bounds.min.y),
                Vec2::new(bounds.min.x + width * (index + 1) as f32 - 2., bounds.max.y),
            );
            let selected = self.selected == Some(choice);
            let fill = if selected {
                Color32::from_rgb(40, 103, 135)
            } else {
                Color32::from_rgb(42, 53, 65)
            };
            let border = if selected {
                Color32::from_rgb(91, 166, 205)
            } else {
                Color32::from_rgb(69, 84, 99)
            };
            renderer.draw_rect(rect, Some(fill), Some(StrokeStyle::new(border, 1.)));
            renderer.draw_text(
                rect.min + Vec2::new(6., 4.),
                labels[index],
                if self.enabled {
                    Color32::from_rgb(206, 219, 231)
                } else {
                    Color32::from_rgb(125, 139, 153)
                },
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
    fn four_choices_have_stable_hit_regions_and_disabled_does_not_emit() {
        let row = Rect::from_min_max(Vec2::new(0., 0.), Vec2::new(280., 26.));
        let bounds = AlignmentStrip::bounds(row);
        let picker = AlignmentStrip {
            axis: AlignmentAxis::Horizontal,
            selected: None,
            enabled: true,
        };
        assert_eq!(bounds.width(), 144.);
        for (index, choice) in AlignmentChoice::ALL.into_iter().enumerate() {
            assert_eq!(
                picker.hit(
                    bounds,
                    Vec2::new(bounds.min.x + index as f32 * 36. + 18., 12.)
                ),
                Some(choice)
            );
        }
        assert_eq!(
            AlignmentChoice::parse("center"),
            Some(AlignmentChoice::Center)
        );
        assert_eq!(
            AlignmentStrip {
                enabled: false,
                ..picker
            }
            .hit(bounds, Vec2::new(150., 12.)),
            None
        );
    }
}
