//! Contextual right dock for the active model. Only preview state is editable here.
use super::CellEditor;
use asset_preview::model_controls::{ModelControlAction, ModelControlsPanel};
use asset_preview::model_lighting::{SKY_PRESET, is_builtin_panorama};
use eui::{TabBarVisibility, UiAction};
use eui_components::{ActivityIcon, SideBarHost, SideBarPage, WorkbenchRegion};
#[path = "model_controls/environment.rs"]
mod environment;
use environment::{EnvironmentLoader, EnvironmentSource};

const MODEL_CONTROLS: &str = "model-controls";

pub(super) struct ModelControlsDock {
    panel: ModelControlsPanel,
    detached: Option<SideBarPage>,
    previous_key: Option<String>,
    previous_visible: bool,
    previous_bar: TabBarVisibility,
    show_model_header: bool,
    environment: EnvironmentLoader,
}

impl ModelControlsDock {
    pub(super) fn new() -> Self {
        let (root, panel) = ModelControlsPanel::new();
        let page = SideBarPage::new(MODEL_CONTROLS, "模型预览", root)
            .with_icon(ActivityIcon::reference(
                cell_icons::builtin::resources::MODEL,
            ))
            .with_movable(false);
        Self {
            panel,
            detached: Some(page),
            previous_key: None,
            previous_visible: true,
            previous_bar: TabBarVisibility::Visible,
            show_model_header: false,
            environment: EnvironmentLoader::default(),
        }
    }

    pub(super) fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.environment.set_waker(wake);
    }

    fn update_header(&mut self, host: &mut SideBarHost) {
        let show = host.active_key() == Some(MODEL_CONTROLS);
        if self.show_model_header != show {
            self.show_model_header = show;
            host.set_tab_bar_visibility(if show {
                TabBarVisibility::Hidden
            } else {
                self.previous_bar
            });
            host.set_title_icon(
                show.then(|| ActivityIcon::reference(cell_icons::builtin::resources::MODEL)),
            );
        }
    }
}

impl CellEditor {
    pub(super) fn model_material_frame_demand(&self) -> eui_winit::FrameDemand {
        if self.editor_area_visible()
            && self.model_controls.show_model_header
            && self.secondary_controls_visible()
        {
            self.model_controls.panel.material_frame_demand()
        } else {
            Default::default()
        }
    }

    pub(super) fn encode_model_material_images(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        let visible = self.editor_area_visible()
            && self.model_controls.show_model_header
            && self.secondary_controls_visible();
        let document = if visible {
            self.editor_documents.active_model_mut().map(|doc| &*doc)
        } else {
            None
        };
        if let Some(error) = self.model_controls.panel.encode_material_images(
            self.declarative.runtime().scene(),
            frame,
            document,
        ) {
            log::warn!("{error}");
        }
    }

    fn set_model_controls_context(&mut self, active: bool) {
        if active == self.model_controls.detached.is_none() {
            return;
        }
        if active {
            self.model_controls.previous_visible = self.secondary_controls_visible();
        }
        let dock = &mut self.model_controls;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.secondary_side_bar,
            |widget| {
                let host = widget.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                if active {
                    dock.previous_key = host.active_key().map(str::to_owned);
                    dock.previous_bar = host.tabs().tab_bar_visibility();
                    host.insert_page(0, dock.detached.take().expect("detached model controls"));
                    host.set_active_key(MODEL_CONTROLS);
                } else {
                    let restore = host.active_key() == Some(MODEL_CONTROLS);
                    dock.detached = Some(
                        host.remove_page(MODEL_CONTROLS)
                            .expect("attached model controls"),
                    );
                    if restore && let Some(key) = dock.previous_key.as_deref() {
                        host.set_active_key(key);
                    }
                    dock.previous_key = None;
                }
                dock.update_header(host);
            },
        );
        if active || !dock.previous_visible {
            self.with_workbench_mut(|w| {
                w.set_region_visible(WorkbenchRegion::SecondarySideBar, active)
            });
        }
    }

    fn secondary_controls_visible(&self) -> bool {
        self.declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |w| {
                let layout = w
                    .as_any()
                    .downcast_ref::<eui_components::Workbench>()
                    .unwrap()
                    .layout_state();
                layout.secondary_side_bar_visible && !layout.panel_maximized
            })
            .unwrap_or(false)
    }

    pub(super) fn reveal_model_controls(&mut self) {
        if self.model_controls.detached.is_some() {
            return;
        }
        let dock = &mut self.model_controls;
        self.declarative.runtime_mut().scene_mut().with_widget_mut(
            self.ids.secondary_side_bar,
            |w| {
                let host = w.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
                host.set_active_key(MODEL_CONTROLS);
                dock.update_header(host);
            },
        );
        self.with_workbench_mut(|w| w.set_region_visible(WorkbenchRegion::SecondarySideBar, true));
    }

    pub(super) fn sync_model_controls(&mut self) {
        let image = self
            .editor_documents
            .active_model_mut()
            .map(|model| model.image());
        self.model_controls.environment.set_active_model(image);
        // Resume a sky edit if the user switched tabs during asynchronous convolution.
        if !self.model_controls.environment.has_owner()
            && let Some(model) = self.editor_documents.active_model_mut()
            && model.sky_pending()
        {
            self.model_controls.environment.request(
                model.image(),
                EnvironmentSource::Sky(
                    model.control_state().sky,
                    model.control_state().env_resolution,
                ),
            );
        }
        let active = image.is_some();
        self.set_model_controls_context(active);
        if !active {
            return;
        }
        let visible = self.secondary_controls_visible();
        let scene = self.declarative.runtime_mut().scene_mut();
        let dock = &mut self.model_controls;
        let header = scene
            .with_widget(self.ids.secondary_side_bar, |w| {
                w.as_any()
                    .downcast_ref::<SideBarHost>()
                    .unwrap()
                    .active_key()
                    == Some(MODEL_CONTROLS)
            })
            .unwrap_or(false);
        if header != dock.show_model_header {
            scene.with_widget_mut(self.ids.secondary_side_bar, |w| {
                dock.update_header(w.as_any_mut().downcast_mut::<SideBarHost>().unwrap())
            });
        }
        if header && visible {
            let controller = &self.project_controller;
            dock.panel.sync(
                scene,
                self.editor_documents.active_model_mut().as_deref(),
                &dock.environment.status,
                |id| controller.preview_asset_name(id).map(str::to_owned),
            );
        }
    }

    pub(super) fn apply_model_control_intent(
        &mut self,
        asset: db::AssetId,
        intent: ModelControlAction,
    ) -> bool {
        if let ModelControlAction::ThumbnailView(view) = intent {
            let Some(current) = self
                .editor_documents
                .active_model_mut()
                .and_then(|model| model.hierarchy_model().cloned())
            else {
                return false;
            };
            let outcome =
                self.project_controller
                    .set_model_thumbnail_view(asset, current.as_ref(), view);
            if outcome.model_changed || !outcome.status.is_empty() {
                self.apply_project_outcome(outcome);
            }
            self.sync_model_controls();
            return true;
        }
        let Some(model) = self.editor_documents.active_model_mut() else {
            return false;
        };
        let loader = &mut self.model_controls.environment;
        let resolution = model.control_state().env_resolution;
        let handled = match intent {
            ModelControlAction::ImportHdr => {
                #[cfg(not(target_arch = "wasm32"))]
                let source = {
                    let Some(path) = rfd::FileDialog::new()
                        .set_title("选择 HDR 预览环境")
                        .add_filter("HDR 环境图", &["hdr", "exr"])
                        .pick_file()
                    else {
                        return true;
                    };
                    EnvironmentSource::File(path, resolution)
                };
                #[cfg(target_arch = "wasm32")]
                let source = EnvironmentSource::BrowserFile(resolution);
                loader.request(model.image(), source);
                true
            }
            ModelControlAction::Light(i) if is_builtin_panorama(i) => {
                loader.cancel();
                if i == SKY_PRESET {
                    if model.control_state().light != SKY_PRESET || model.sky_pending() {
                        loader.request(
                            model.image(),
                            EnvironmentSource::Sky(model.control_state().sky, resolution),
                        );
                        if model.control_state().light != SKY_PRESET {
                            loader.status = "正在生成天空环境…".into();
                        }
                    }
                } else if let Some(env) = loader.cached(i, resolution) {
                    if model.control_state().light != i {
                        model.apply_light_environment(
                            &mut self.declarative,
                            &mut self.project_controller,
                            asset,
                            i,
                            None,
                            env,
                        );
                    }
                } else {
                    loader.request(model.image(), EnvironmentSource::Preset(i, resolution));
                }
                true
            }
            _ => {
                if matches!(intent, ModelControlAction::Light(_)) {
                    loader.cancel();
                }
                let handled = model.handle_control_action(
                    &mut self.declarative,
                    intent,
                    &mut self.project_controller,
                    asset,
                );
                let new_res = model.control_state().env_resolution;
                if handled
                    && model.control_state().light == SKY_PRESET
                    && matches!(
                        intent,
                        ModelControlAction::Sky(..)
                            | ModelControlAction::SkyTime(_)
                            | ModelControlAction::EnvResolution(_)
                            | ModelControlAction::ResetLighting
                    )
                {
                    loader.cancel();
                    if model.sky_pending() {
                        loader.request(
                            model.image(),
                            EnvironmentSource::Sky(model.control_state().sky, new_res),
                        );
                    }
                } else if handled && matches!(intent, ModelControlAction::EnvResolution(_)) {
                    let light = model.control_state().light;
                    if matches!(light, 10..=12) {
                        if let Some(env) = loader.cached(light, new_res) {
                            model.apply_light_environment(
                                &mut self.declarative,
                                &mut self.project_controller,
                                asset,
                                light,
                                None,
                                env,
                            );
                        } else {
                            loader
                                .request(model.image(), EnvironmentSource::Preset(light, new_res));
                        }
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    if light == 6
                        && let Some(path) = loader.last_file()
                    {
                        loader.request(model.image(), EnvironmentSource::File(path, new_res));
                    }
                }
                handled
            }
        };
        self.sync_model_controls();
        handled
    }

    pub(super) fn handle_model_controls_action(&mut self, action: &UiAction) -> bool {
        if !self.model_controls.show_model_header {
            return false;
        }
        let Some(intent) = self.model_controls.panel.action(action) else {
            return false;
        };
        let Some((asset, super::EditorKind::Model)) = self.project_controller.active_document()
        else {
            return false;
        };
        self.apply_model_control_intent(asset, intent);
        true
    }

    pub(super) fn poll_model_environment(&mut self) -> bool {
        let image = self
            .editor_documents
            .active_model_mut()
            .map(|model| model.image());
        let loader = &mut self.model_controls.environment;
        loader.set_active_model(image);
        let Some(result) = loader.poll() else {
            return false;
        };
        match result {
            Ok(Some(light)) => {
                if let Some((asset, super::EditorKind::Model)) =
                    self.project_controller.active_document()
                    && let Some(model) = self.editor_documents.active_model_mut()
                {
                    model.apply_light_environment(
                        &mut self.declarative,
                        &mut self.project_controller,
                        asset,
                        light.index,
                        light.name,
                        light.environment,
                    );
                }
            }
            Err(message) => {
                self.show_project_message(
                    "model-environment",
                    &message,
                    eui::MessageKind::Error,
                    false,
                );
            }
            Ok(None) => {}
        }
        self.sync_model_controls();
        true
    }
}
