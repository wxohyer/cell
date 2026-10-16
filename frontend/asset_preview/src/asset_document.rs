//! Read-only image and generic-asset document. The host owns authorized bytes and tabs.
use db::AssetId;
use eui::{DeclarativeUi, UiAction, UiActionKind, Widget, WidgetId, WidgetRef};
use eui_components::{EditToolbar, ViewportTools};
use math::Vec2;

use crate::{
    image_preview::ImagePreviewCanvas, image_view_state::ImageViewIntent,
    project_port::PreviewProjectPort,
};

pub struct AssetDocument {
    pub canvas: WidgetId,
    pub toolbar: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
}

fn intent(command: &str) -> Option<ImageViewIntent> {
    Some(match command {
        "image-fit" => ImageViewIntent::Fit,
        "image-zoom-in" => ImageViewIntent::ZoomAt {
            factor: 1.25,
            anchor: None,
        },
        "image-zoom-out" => ImageViewIntent::ZoomAt {
            factor: 0.8,
            anchor: None,
        },
        "image-zoom-reset" => ImageViewIntent::Original,
        "image-rotate-left" => ImageViewIntent::Rotate(-1),
        "image-rotate-right" => ImageViewIntent::Rotate(1),
        "image-background" => ImageViewIntent::CycleBackground,
        _ => return None,
    })
}

impl AssetDocument {
    pub fn new() -> (WidgetRef, Self) {
        let canvas = ImagePreviewCanvas::new();
        let canvas_id = canvas.id();
        let mut row = eui::WrapBox::new();
        row.set_spacing(Vec2::new(4., 4.));
        row.set_padding(Vec2::new(4., 4.));
        let mut commands = Vec::new();
        for (label, command, icon) in [
            ("适应视图", "image-fit", "cell/navigation/fit-view"),
            ("原始尺寸", "image-zoom-reset", "cell/navigation/refresh"),
            ("缩小", "image-zoom-out", "cell/navigation/zoom-out"),
            ("放大", "image-zoom-in", "cell/navigation/zoom-in"),
            ("向左旋转", "image-rotate-left", "cell/actions/undo"),
            ("向右旋转", "image-rotate-right", "cell/actions/redo"),
            ("背景", "image-background", "cell/navigation/layout-grid"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), command));
            row.push(button);
        }
        let toolbar = EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let root =
            ViewportTools::new(Box::new(canvas), Box::new(toolbar)).expect("asset preview toolbar");
        (
            Box::new(root),
            Self {
                canvas: canvas_id,
                toolbar: toolbar_id,
                commands,
            },
        )
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, port: &impl PreviewProjectPort, asset: AssetId) {
        let preview = port.image_preview(asset).cloned();
        let error = port.image_preview_error(asset).map(str::to_owned);
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.canvas, |widget| {
                let canvas = widget
                    .as_any_mut()
                    .downcast_mut::<ImagePreviewCanvas>()
                    .unwrap();
                if let Some(preview) = preview {
                    canvas.set_preview(preview);
                } else if let Some(error) = error {
                    canvas.set_error(error);
                } else {
                    canvas.set_loading();
                }
            });
    }

    pub fn action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> bool {
        if action.kind != UiActionKind::Activated {
            return false;
        }
        let Some(intent) = self
            .commands
            .iter()
            .find(|(id, _)| *id == action.source)
            .and_then(|(_, command)| intent(command))
        else {
            return false;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.canvas, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ImagePreviewCanvas>()
                    .unwrap()
                    .apply_intent(intent);
                true
            })
            .unwrap_or(false)
    }

    pub fn reflow(&self, ui: &mut DeclarativeUi) -> bool {
        let height = ui
            .runtime()
            .scene()
            .with_widget(self.toolbar, |widget| widget.preferred_size().y)
            .unwrap_or(36.);
        let height = height + 24.;
        let changed = height.is_finite()
            && ui.runtime().scene().with_widget(self.canvas, |widget| {
                let canvas = widget
                    .as_any()
                    .downcast_ref::<ImagePreviewCanvas>()
                    .unwrap();
                (canvas.toolbar_height() - height.max(0.)).abs() >= 0.5
            }) == Some(true);
        if !changed {
            return false;
        }
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.canvas, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ImagePreviewCanvas>()
                    .unwrap()
                    .set_toolbar_height(height)
            })
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbar_navigation_commands_use_the_same_image_intents() {
        for command in [
            "image-fit",
            "image-zoom-in",
            "image-zoom-out",
            "image-zoom-reset",
            "image-rotate-left",
            "image-rotate-right",
            "image-background",
        ] {
            assert!(intent(command).is_some(), "{command}");
        }
        assert!(intent("not-an-image-command").is_none());
        let (root, document) = AssetDocument::new();
        assert_ne!(root.id(), document.canvas);
        assert_ne!(document.toolbar, document.canvas);
        assert_eq!(document.commands.len(), 7);
    }
    #[test]
    fn unchanged_image_toolbar_area_reflow_keeps_the_frame_clean() {
        let (root, document) = AssetDocument::new();
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<OverlayPanel id="host"/>"#,
            "",
            &eui::WidgetFactoryRegistry::new(),
            std::collections::BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        root,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .unwrap();
            });
        let size = Vec2::new(800., 600.);
        for _ in 0..3 {
            ui.runtime_mut()
                .scene_mut()
                .update(size, Default::default());
            document.reflow(&mut ui);
        }
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(!document.reflow(&mut ui));
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        assert!(!frame.mesh_changed);
        assert!(frame.timings.base_mesh_reused);
        let old_height = ui
            .runtime()
            .scene()
            .with_widget(document.canvas, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ImagePreviewCanvas>()
                    .unwrap()
                    .toolbar_height()
            })
            .unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(document.toolbar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<EditToolbar>()
                    .unwrap()
                    .set_width(100.);
            });
        assert!(document.reflow(&mut ui));
        let new_height = ui
            .runtime()
            .scene()
            .with_widget(document.canvas, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<ImagePreviewCanvas>()
                    .unwrap()
                    .toolbar_height()
            })
            .unwrap();
        assert!(new_height > old_height);
        ui.runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(!document.reflow(&mut ui));
        let frame = ui
            .runtime_mut()
            .scene_mut()
            .update(size, Default::default());
        assert!(!frame.mesh_changed);
    }
}
