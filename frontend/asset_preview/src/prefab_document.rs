//! 基于冻结 SceneResourceSnapshot 的只读 Prefab 展示台。
use std::sync::Arc;

use cell_graphics::paint_image::ExternalImageId;
use db::AssetId;
use eui::{DeclarativeUi, UiAction, UiActionKind, Widget, WidgetId, WidgetRef};
use eui_components::{ImageViewport, ImageViewportAction, ViewportNavigationAction};
use math::{Rect, Vec2};
use scene_editor::SceneResourceSnapshot;
use scene_view::scene_preview::ScenePreview;

use crate::{
    model_data::ModelPreviewData,
    project_port::PreviewProjectPort,
    viewport_navigation::{apply_navigation, move_camera},
};

/// 使用共享 ScenePreview 展示冻结 Prefab 的只读文档及工具栏。
pub struct PrefabDocument {
    pub viewport: WidgetId,
    pub toolbar: WidgetId,
    image: ExternalImageId,
    status: WidgetId,
    commands: Vec<(WidgetId, &'static str)>,
    preview: ScenePreview,
    data: Option<Arc<SceneResourceSnapshot>>,
    active: bool,
    error: Option<String>,
    feedback_pending: bool,
}
impl PrefabDocument {
    pub fn new() -> (WidgetRef, Self) {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_blender_navigation(true);
        viewport.set_alt("预制件预览 · 中键环绕，Shift + 中键平移，滚轮缩放");
        let viewport_id = viewport.id();
        let mut row = eui::WrapBox::new();
        row.set_padding(Vec2::new(6., 4.));
        row.set_spacing(Vec2::new(5., 4.));
        let mut commands = Vec::new();
        for (label, name, icon) in [
            ("适应", "fit", "cell/navigation/fit-view"),
            ("播放", "play", "cell/actions/play"),
            ("暂停", "pause", "cell/actions/pause"),
            ("下一动画", "next", "cell/actions/step-over"),
            ("后一帧", "step", "cell/actions/step-over"),
            ("重试", "retry", "cell/navigation/refresh"),
        ] {
            let button = eui_components::edit_toolbar_button(label, icon);
            commands.push((button.id(), name));
            row.push(button);
        }
        let mut status = eui::Label::new("正在读取预构建…");
        status.set_theme_style(|_, style| style.font_size = 11.);
        let status_id = status.id();
        row.push(status);
        let toolbar = eui_components::EditToolbar::new(Box::new(row));
        let toolbar_id = toolbar.id();
        let tools = eui_components::ViewportTools::new(Box::new(viewport), Box::new(toolbar))
            .expect("Prefab preview toolbar");
        let mut preview = ScenePreview::default();
        preview.set_fire_view_options(render::fire_scene::FireViewOptions::interactive());
        (
            Box::new(tools),
            Self {
                viewport: viewport_id,
                toolbar: toolbar_id,
                image,
                status: status_id,
                commands,
                preview,
                data: None,
                active: false,
                error: None,
                feedback_pending: false,
            },
        )
    }
    pub fn set_display_quality(&mut self, quality: cell_3d::display::QualityProfile) {
        self.preview.set_display_quality(quality);
    }

    fn set_status(&self, ui: &mut DeclarativeUi, value: String) {
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.status, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(value);
            });
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        active: bool,
    ) {
        self.active = active;
        if !active {
            self.preview.pause_animation();
            return;
        }
        controller.request_model_preview(asset);
        if let Some(ModelPreviewData::Prefab(snapshot)) =
            controller.model_preview_data(asset).as_deref()
            && self
                .data
                .as_ref()
                .is_none_or(|old| !Arc::ptr_eq(old, snapshot))
        {
            let request = prefab_request(
                self.preview.display_request().quality,
                snapshot
                    .effects
                    .values()
                    .any(|fx| fx.has_fire() || fx.has_fluid()),
                !snapshot.projection.lights.is_empty()
                    || !snapshot.projection.area_lights.is_empty(),
            );
            if let Err(error) = self.preview.set_display_request(request) {
                self.error = Some(error);
                return;
            }
            self.preview.accept_snapshot(snapshot);
            self.preview.fit_requested = true;
            self.data = Some(snapshot.clone());
            self.error = None;
            let _ = self.preview.ensure_first_animation(snapshot);
        }
        let message = controller
            .model_preview_error(asset)
            .map(str::to_owned)
            .or_else(|| self.error.clone())
            .unwrap_or_else(|| {
                self.data
                    .as_ref()
                    .map_or("正在读取预构建及依赖…".into(), |s| {
                        format!(
                            "Prefab · {} 实体 · {} 材质 · 只读",
                            s.scene.entities.len(),
                            s.materials.len()
                        )
                    })
            });
        self.set_status(ui, message);
    }
    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut impl PreviewProjectPort,
        asset: AssetId,
        action: &UiAction,
    ) -> Result<bool, String> {
        if !self.active {
            return Ok(false);
        }
        let drag = ImageViewportAction::from_ui(action, self.viewport);
        let navigation = ViewportNavigationAction::from_ui(action, self.viewport);
        if drag.is_some() || navigation.is_some() {
            let size = ui
                .runtime()
                .scene()
                .with_widget(self.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            let result = match navigation {
                Some(
                    ViewportNavigationAction::FrameAll | ViewportNavigationAction::FrameSelection,
                ) => {
                    self.preview.fit_requested = true;
                    Ok(())
                }
                Some(navigation) => apply_navigation(&mut self.preview.orbit, size, navigation),
                None => {
                    move_camera(&mut self.preview.orbit, size, drag.unwrap().intent()).map(|_| ())
                }
            };
            return result.map(|()| true).map_err(|error| error.to_string());
        }
        if action.kind != UiActionKind::Activated {
            return Ok(false);
        }
        let Some((_, name)) = self.commands.iter().find(|(id, _)| *id == action.source) else {
            return Ok(false);
        };
        let result = match *name {
            "fit" => {
                self.preview.fit_requested = true;
                Ok(())
            }
            "retry" => {
                self.error = None;
                controller.retry_model_preview(asset);
                Ok(())
            }
            "play" => self
                .data
                .as_ref()
                .map_or(Err("预构建尚未就绪".into()), |data| {
                    self.preview.ensure_first_animation(data)?;
                    self.preview.play_animation();
                    Ok(())
                }),
            "pause" => {
                self.preview.pause_animation();
                Ok(())
            }
            "next" => self
                .data
                .as_ref()
                .map_or(Err("预构建尚未就绪".into()), |data| {
                    self.preview.next_animation_clip(data).map(|_| ())
                }),
            "step" => self
                .data
                .as_ref()
                .map_or(Err("预构建尚未就绪".into()), |data| {
                    self.preview.step_animation(data)
                }),
            _ => return Ok(false),
        };
        result?;
        self.feedback_pending = true;
        self.sync(ui, controller, asset, true);
        Ok(true)
    }
    pub fn tick(&mut self, ui: &mut DeclarativeUi, dt: f32) {
        if !self.active {
            return;
        }
        if let Some(data) = &self.data {
            if let Err(error) = self.preview.update_animation(data, f64::from(dt)) {
                self.error = Some(error);
            }
            if self.preview.is_animation_playing() {
                let (time, duration) = self.preview.playback_position();
                self.set_status(ui, format!("Prefab · {time:.2} / {duration:.2} s · 只读"));
            }
        }
    }
    pub fn encode(&mut self, ui: &DeclarativeUi, frame: &mut eui_winit::UiGpuFrame<'_>) {
        if !self.active {
            return;
        }
        self.preview.set_theme(&ui.theme());
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(self.viewport, |w| w.bounds())
            .unwrap_or(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        if let Err(error) = self
            .preview
            .encode(frame, self.image, bounds, self.data.as_ref())
        {
            self.error = Some(error);
            frame.images.unregister(self.image);
        }
    }
    pub fn fire_needs_redraw(&self) -> bool {
        self.active && self.error.is_none() && self.preview.fire_needs_redraw()
    }
    pub fn gpu_frame_presented(&mut self) {
        self.preview.gpu_frame_presented();
    }
    pub fn suspend_gpu_preparation(&mut self) {
        self.preview.suspend_gpu_preparation();
    }
    pub fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        self.preview.gpu_frame_demand()
    }
    pub fn image(&self) -> ExternalImageId {
        self.image
    }
    pub fn is_playing(&self) -> bool {
        self.active && self.preview.is_animation_playing()
    }
    pub fn feedback_pending(&self) -> bool {
        self.feedback_pending || self.preview.feedback_pending()
    }
    pub fn acknowledge_feedback(&mut self) {
        self.feedback_pending = false;
        self.preview.acknowledge_feedback();
    }
    pub fn is_ready(&self) -> bool {
        self.data.is_some() && self.error.is_none()
    }
}

/// A new read-only snapshot can change the rig, never the host quality.
fn prefab_request(
    quality: cell_3d::display::QualityProfile,
    needs_lighting: bool,
    authored_lights: bool,
) -> cell_3d::display::DisplayRequest {
    use cell_3d::display::{DisplayPreset, DisplayRequest, LightingSource, ViewPurpose};
    let mut request = ScenePreview::default_display_request();
    if needs_lighting {
        request = DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit);
        if !authored_lights {
            request.lighting = LightingSource::StudioLights;
        }
    }
    request.quality = quality;
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefab_render_quality_survives_replacing_fire_and_unlit_snapshots() {
        use cell_3d::display::{LightingSource, QualityProfile::*};
        let (_, mut document) = PrefabDocument::new();
        for tier in [High, Balanced, Low, High] {
            document.set_display_quality(tier);
            for (fire, lights) in [(true, false), (false, false), (true, true)] {
                let request =
                    prefab_request(document.preview.display_request().quality, fire, lights);
                document.preview.set_display_request(request).unwrap();
                let plan = document.preview.resolved_display_plan().unwrap();
                assert_eq!((plan.requested.quality, plan.actual.quality), (tier, tier));
                if fire && !lights {
                    assert_eq!(plan.requested.lighting, LightingSource::StudioLights);
                }
            }
        }
    }

    #[test]
    fn prefab_rejected_playback_returns_warning_without_overwriting_preview_state() {
        use cell_id::IdGeneratorExt;
        let mut ui = DeclarativeUi::new_with_theme(
            "<VBox/>",
            "",
            &eui::WidgetFactoryRegistry::new(),
            Default::default(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let (_, mut document) = PrefabDocument::new();
        document.active = true;
        let play = document
            .commands
            .iter()
            .find(|(_, key)| *key == "play")
            .unwrap()
            .0;
        let mut port = crate::asset_document::tests::Port::default();
        let result = document.action(
            &mut ui,
            &mut port,
            cell_id::SystemIdGenerator.generate(),
            &UiAction::new(play, UiActionKind::Activated),
        );
        assert_eq!(result.unwrap_err(), "预构建尚未就绪");
        assert!(document.error.is_none());
        assert!(!document.feedback_pending());
    }

    #[test]
    fn prefab_preview_has_isolated_viewport_and_read_only_tools() {
        let (root, document) = PrefabDocument::new();
        let tools = root
            .as_any()
            .downcast_ref::<eui_components::ViewportTools>()
            .unwrap();
        assert_eq!(tools.content_id(), document.viewport);
        assert_ne!(document.viewport, document.toolbar);
        assert_eq!(document.commands.len(), 6);
        assert!(!document.is_ready());
    }
}
