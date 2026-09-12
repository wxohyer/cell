//! The viewer's narrow Input adapter. Device mappings end at this boundary.
//! Navigation changes only a temporary view camera, never an authored scene.

use eui::{UiAction, WidgetId};
use eui_components::{ImageViewportAction, ViewportIntent};
use math::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LabNavigation {
    Orbit(Vec2),
    Pan(Vec2),
    Zoom(f32),
    Cancel,
}

pub(crate) fn navigation(action: &UiAction, viewport: WidgetId) -> Option<LabNavigation> {
    Some(
        match ImageViewportAction::from_ui(action, viewport)?.intent() {
            ViewportIntent::Orbit(delta) => LabNavigation::Orbit(delta),
            ViewportIntent::Pan(delta) => LabNavigation::Pan(delta),
            ViewportIntent::Zoom(delta) => LabNavigation::Zoom(delta.y),
            ViewportIntent::Cancel => LabNavigation::Cancel,
            ViewportIntent::Activate(_) => return None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::Widget;

    #[test]
    fn navigation_keeps_viewport_ownership_and_semantic_order() {
        let viewport = eui::Label::new("viewport").id();
        let other = eui::Label::new("other").id();
        let actions = [
            ImageViewportAction::PrimaryDrag(Vec2::new(4., 2.)),
            ImageViewportAction::SecondaryDrag(Vec2::new(3., -5.)),
            ImageViewportAction::Wheel(Vec2::new(0., 24.)),
            ImageViewportAction::Cancel,
        ];
        let intents: Vec<_> = actions
            .into_iter()
            .map(|action| {
                let action = action.to_ui(viewport);
                assert_eq!(navigation(&action, other), None);
                navigation(&action, viewport).unwrap()
            })
            .collect();
        assert_eq!(
            intents,
            [
                LabNavigation::Orbit(Vec2::new(4., 2.)),
                LabNavigation::Pan(Vec2::new(3., -5.)),
                LabNavigation::Zoom(24.),
                LabNavigation::Cancel,
            ]
        );
    }
}
