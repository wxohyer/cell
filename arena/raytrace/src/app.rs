//! Native EUI experiment shell. All controls change temporary preview state.
mod buffer_abi_controls;
mod catalog_controls;
mod catcher_controls;
mod grounded_controls;
mod navigation_diagnostics_controls;
pub mod pose_controls;
mod raster_controls;
mod recipe_controls;
mod sampling_clock;
mod snapshot_controls;
mod source_views;
mod startup_capabilities;

use crate::{
    catalog::{self, AssetCatalog},
    input::{TraceCamera, TraceScene},
    job::RenderJob,
    loader::{EnvironmentSource, LoadRequest, LoadedScene, ModelSource},
    prepare::PreparedScene,
    stage::{LightingPreset, StageKind, StageOptions},
    tracer::{TraceImage, TraceSettings},
};
use cell_3d::render_recipe::{
    RecipeDisplayProfile, RecipeMaskFilter, RecipeNormalFilter, StageRecipe, StudioLight,
    StudioRecipe,
};
use eui::{
    DeclarativeUi, FontAtlas, ThemeDefinition, UiAction, UiActionKind, UiActionValue, UiFrame,
    UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{
    ImageViewport, ImageViewportAction, ViewportIntent, register_declarative_factories,
};
use eui_winit::{EuiApplication, FrameOutput, HostWaker, UiGpuFrame};
use math::{Vec2, Vec3};
use sampling_clock::SamplingClock;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Instant,
};

#[derive(Clone)]
struct AppliedChoices {
    texture_edge: u32,
    model: String,
    environment: String,
    stage: StageOptions,
    selected_scene: Option<u32>,
}
enum LoadEvent {
    PoseSource(Result<crate::snapshot::pose_source::SharedFrozenPoseSource, String>),
    Choices(
        Arc<crate::loader::FrozenModel>,
        Arc<Vec<crate::source_camera::SourceSceneChoice>>,
    ),
    Finished(Result<LoadedScene, String>),
}
struct Loading {
    receiver: Receiver<(u64, LoadEvent)>,
    cancel: Arc<AtomicBool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DenoiseTag {
    generation: u64,
    epoch: u32,
    snapshot: u64,
    prefilter: bool,
    options_revision: u64,
}
struct DenoiseWork {
    tag: DenoiseTag,
    receiver: Receiver<Result<Arc<TraceImage>, String>>,
    cancel: Arc<AtomicBool>,
}

struct DenoiseRequest {
    image: Arc<TraceImage>,
    cancel: Arc<AtomicBool>,
    response: mpsc::Sender<Result<Arc<TraceImage>, String>>,
    wake: Option<HostWaker>,
    prefilter: bool,
}
fn denoise_worker() -> mpsc::SyncSender<DenoiseRequest> {
    let (send, receive) = mpsc::sync_channel::<DenoiseRequest>(1);
    std::thread::spawn(move || {
        while let Ok(request) = receive.recv() {
            let result = crate::denoise::denoise_with_options(
                &request.image,
                &request.cancel,
                render::pathtrace::denoise_oidn::OidnOptions {
                    prefilter_auxiliary: request.prefilter,
                },
            );
            let _ = request.response.send(result);
            if let Some(w) = request.wake {
                w();
            }
        }
    });
    send
}

pub struct RaytraceApp {
    ui: DeclarativeUi,
    viewport: WidgetId,
    raster_viewport: WidgetId,
    grounded_parameters: cell_3d::render_recipe::GroundedBackground,
    catcher_parameters: cell_3d::render_recipe::ShadowCatcher,
    render_mode: raster_controls::RenderMode,
    raster_host: Option<crate::raster::RasterHost>,
    material_generation: u64,
    comparison_source: Option<(u64, Arc<crate::raster_source::RasterPreview>)>,
    raster_back: Option<Arc<render::ui::external_image::ExternalImageTarget>>,
    trace_back: Option<Arc<render::ui::external_image::ExternalImageTarget>>,
    pending_ui: bool,
    catalog: AssetCatalog,
    catalog_started: bool,
    catalog_work: Option<catalog_controls::CatalogWork>,
    applied_choices: Option<AppliedChoices>,
    material_controls_dirty: bool,
    base: Option<Arc<TraceScene>>,
    source: Option<crate::cpu_budget::CpuOwned<TraceScene>>,
    prepared: Option<Arc<PreparedScene>>,
    pose_controls: Option<crate::cpu_budget::CpuOwned<Box<pose_controls::PoseControls>>>,
    selected_model: String,
    loaded_model: String,
    selected_environment: String,
    custom_model: Option<PathBuf>,
    custom_environment: Option<PathBuf>,
    stage: StageOptions,
    selected_part: usize,
    selected_light: usize,
    selected_scene: Option<u32>,
    scene_choices: crate::source_camera::SceneChoices,
    source_views: Option<Arc<crate::source_camera::SourceViewMetadata>>,
    selected_camera: String,
    frozen_model: Option<Arc<crate::loader::FrozenModel>>,
    canonical: Option<Arc<crate::adapters::CanonicalPreview>>,
    raster_preview: Option<Arc<crate::raster_source::RasterPreview>>,
    raster_error: Option<String>,
    environment_receipt: Option<crate::loader::EnvironmentReceipt>,
    pending_model: Option<Arc<crate::loader::FrozenModel>>,
    requested_model: Option<ModelSource>,
    next_source: Option<LoadRequest>,
    loading: Option<Loading>,
    generation: u64,
    job: Option<RenderJob>,
    domain: Option<Arc<render::core::device_resources::DeviceResources>>,
    camera: TraceCamera,
    settings: TraceSettings,
    // Last accepted GPU layout; candidate creation never overwrites rollback metadata.
    applied_buffer_abi: render::pathtrace::TraceAbi,
    buffer_abi_waiting_for_presentation: bool,
    displayed_buffer_abi: Option<render::pathtrace::TraceAbi>,
    resolution: u32,
    texture_edge: u32,
    target_spp: u32,
    frame_budget: u32,
    exposure: f32,
    display_profile: RecipeDisplayProfile,
    material_parameters: [f32; 2],
    material_overrides: Vec<(usize, f32, f32)>,
    paused: bool,
    wake: Option<HostWaker>,
    sampling_clock: SamplingClock,
    last_navigation: Option<Instant>,
    navigation_diagnostics: Option<navigation_diagnostics_controls::NavigationController>,
    export_requested: Option<(u64, u64)>,
    export_result: Option<Receiver<Result<String, String>>>,
    fatal: bool,
    denoise_enabled: bool,
    denoise_touched: bool,
    denoise_probe_started: bool,
    denoise_probe: Option<startup_capabilities::DenoiseProbe>,
    denoise_prefilter: bool,
    denoise_options_revision: u64,
    denoise_sender: mpsc::SyncSender<DenoiseRequest>,
    denoise_work: Option<DenoiseWork>,
    denoised: Option<(DenoiseTag, Arc<TraceImage>)>,
    denoise_failed: Option<DenoiseTag>,
}
impl RaytraceApp {
    fn set_text(&mut self, key: &str, value: impl Into<String>) {
        let value = UiValue::Text(value.into());
        if self.ui.view_model().get(key) != Some(&value) {
            self.ui.view_model_mut().insert(key.into(), value);
            self.pending_ui = true;
        }
    }
    fn status(&mut self, text: impl Into<String>) {
        self.set_text("lab.status", text);
    }
    fn select(&mut self, name: &str, options: Option<Vec<eui::SelectOption>>, value: &str) {
        let Some(id) = self.ui.output().id(name) else {
            return;
        };
        self.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(id, |w| {
                if let Some(select) = w.as_any_mut().downcast_mut::<eui::AutoComplete>() {
                    if let Some(options) = options {
                        let label = options
                            .iter()
                            .find(|o| o.value() == value)
                            .map(|o| o.label().to_owned())
                            .unwrap_or_default();
                        select.set_options(
                            options
                                .into_iter()
                                .map(|o| {
                                    eui::AutoCompleteOption::new(o.value(), o.label())
                                        .with_secondary(if name == "model" {
                                            "GLB"
                                        } else if o.value().to_ascii_lowercase().ends_with(".exr") {
                                            "EXR"
                                        } else {
                                            "HDR"
                                        })
                                })
                                .collect(),
                        );
                        select.set_text(label);
                        select.set_open(false);
                    }
                } else if let Some(select) = w.as_any_mut().downcast_mut::<eui::Select>() {
                    if let Some(options) = options {
                        select.set_option_items(options);
                    }
                    select.set_value(Some(value));
                }
            });
        self.pending_ui = true;
    }
    fn filter_assets(&mut self, name: &str, query: &str) {
        let query = query.trim().to_lowercase();
        let mut options: Vec<(String, String)> = if name == "model" {
            let mut v = vec![
                ("cornell".into(), "Cornell Box".into()),
                ("materials".into(), "材质球".into()),
            ];
            v.extend(
                self.catalog
                    .models
                    .iter()
                    .map(|a| (a.key.clone(), a.label.clone())),
            );
            v
        } else {
            let mut v = vec![
                ("original".into(), "模型 / 内置环境".into()),
                ("none".into(), "无环境光".into()),
            ];
            v.extend(
                self.catalog
                    .environments
                    .iter()
                    .map(|a| (a.key.clone(), a.label.clone())),
            );
            v
        };
        options.retain(|(key, label)| {
            query.is_empty()
                || key.to_lowercase().contains(&query)
                || label.to_lowercase().contains(&query)
        });
        if let Some(id) = self.ui.output().id(name) {
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(select) = w.as_any_mut().downcast_mut::<eui::AutoComplete>() {
                        select.set_options(
                            options
                                .into_iter()
                                .map(|(key, label)| {
                                    let format = if name == "model" {
                                        "GLB"
                                    } else if key.to_ascii_lowercase().ends_with(".exr") {
                                        "EXR"
                                    } else {
                                        "HDR"
                                    };
                                    eui::AutoCompleteOption::new(key, label).with_secondary(format)
                                })
                                .collect(),
                        );
                        select.set_open(true);
                    }
                });
        }
        self.pending_ui = true;
    }
    fn populate_catalog(&mut self) {
        let mut models = vec![
            eui::SelectOption::new("cornell", "Cornell Box"),
            eui::SelectOption::new("materials", "材质球"),
        ];
        models.extend(
            self.catalog
                .models
                .iter()
                .map(|a| eui::SelectOption::new(&a.key, &a.label)),
        );
        if let Some(p) = &self.custom_model {
            models.push(eui::SelectOption::new(
                "custom",
                format!(
                    "本地 · {}",
                    p.file_stem().unwrap_or_default().to_string_lossy()
                ),
            ));
        }
        self.select("model", Some(models), &self.selected_model.clone());
        let mut env = vec![
            eui::SelectOption::new("original", "模型 / 内置环境"),
            eui::SelectOption::new("none", "无环境光"),
        ];
        env.extend(
            self.catalog
                .environments
                .iter()
                .map(|a| eui::SelectOption::new(&a.key, &a.label)),
        );
        if let Some(p) = &self.custom_environment {
            env.push(eui::SelectOption::new(
                "custom",
                format!(
                    "本地 · {}",
                    p.file_stem().unwrap_or_default().to_string_lossy()
                ),
            ));
        }
        self.select(
            "environment-map",
            Some(env),
            &self.selected_environment.clone(),
        );
    }
    fn sync_view_controls(&mut self) {
        self.sync_pose_controls();
        self.sync_buffer_abi_controls();
        self.select(
            "display-profile",
            Some(
                RecipeDisplayProfile::ALL
                    .iter()
                    .map(|profile| eui::SelectOption::new(profile.key(), profile.label()))
                    .collect(),
            ),
            self.display_profile.key(),
        );
        let support = self
            .prepared
            .as_ref()
            .map(|scene| scene.normal_filter_binding_counts());
        self.set_text(
            "lab.normal-filter-support",
            match support {
                Some((supported, total)) => {
                    format!("实验可用 {supported}/{total} 个法线绑定；其余回退")
                }
                None => "实验滤波适用范围将在模型加载后显示".into(),
            },
        );
        self.select("sampling", None, self.settings.sampling.key());
        self.select("normal-filter", None, self.settings.normal_filter.key());
        self.select("mask-filter", None, self.settings.mask_filter.key());
        self.select("resolution", None, &self.resolution.to_string());
        self.select("texture-quality", None, &self.texture_edge.to_string());
        self.select("stage", None, self.stage.stage.key());
        self.select(
            "lighting",
            None,
            if self.stage.lighting == LightingPreset::Model {
                "original"
            } else {
                self.stage.lighting.key()
            },
        );
        self.select(
            "background",
            None,
            match self.settings.background_mode {
                1 => "white",
                2 => "gray",
                3 => "black",
                4 => "transparent",
                _ => "environment",
            },
        );
        if let Some(id) = self.ui.output().id("fov") {
            let fov = self.camera.fov_y;
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(s) = w.as_any_mut().downcast_mut::<eui::InputNumber>() {
                        s.set_value(fov as f64);
                    }
                });
        }
        if let Some(id) = self.ui.output().id("denoise") {
            let enabled = self.denoise_enabled;
            self.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(id, |w| {
                    if let Some(s) = w.as_any_mut().downcast_mut::<eui::Checkbox>() {
                        s.set_checked(enabled);
                    }
                });
        }
        self.sync_recipe_controls();
        self.check_control(
            "denoise-prefilter",
            self.denoise_prefilter,
            self.denoise_enabled,
        );
        self.sync_grounded_controls();
        self.sync_catcher_controls();
        self.pending_ui = true;
    }
    fn model_source(&self) -> Result<ModelSource, String> {
        if let Some(model) = &self.requested_model {
            if let ModelSource::Frozen(frozen) = model {
                if frozen.receipt.texture_edge != self.texture_edge {
                    return Ok(ModelSource::File(frozen.path.clone()));
                }
            }
            return Ok(model.clone());
        }
        let quality_matches = self
            .frozen_model
            .as_ref()
            .is_none_or(|m| m.receipt.texture_edge == self.texture_edge);
        if quality_matches
            && self.loaded_model == self.selected_model
            && self.selected_scene == self.source_views.as_ref().map(|s| s.selected_scene)
        {
            if let Some(base) = &self.base {
                return Ok(ModelSource::Existing(base.clone()));
            }
        }
        if let Some(model) = self
            .pending_model
            .as_ref()
            .filter(|m| m.receipt.texture_edge == self.texture_edge)
            .or_else(|| {
                (quality_matches && self.loaded_model == self.selected_model)
                    .then_some(self.frozen_model.as_ref())
                    .flatten()
            })
        {
            return Ok(ModelSource::Frozen(model.clone()));
        }
        match self.selected_model.as_str() {
            "cornell" => Ok(ModelSource::Cornell),
            "materials" => Ok(ModelSource::Materials),
            "custom" => self
                .custom_model
                .clone()
                .map(ModelSource::File)
                .ok_or("尚未选择本地模型".into()),
            key => self
                .catalog
                .models
                .iter()
                .find(|a| a.key == key)
                .map(|a| ModelSource::File(a.path.clone()))
                .ok_or("模型不在当前资源目录".into()),
        }
    }
    fn environment_source(&self) -> Result<EnvironmentSource, String> {
        match self.selected_environment.as_str() {
            "original" => Ok(EnvironmentSource::Original),
            "none" => Ok(EnvironmentSource::None),
            "custom" => self
                .custom_environment
                .clone()
                .map(EnvironmentSource::File)
                .ok_or("尚未选择本地环境".into()),
            key => self
                .catalog
                .environments
                .iter()
                .find(|a| a.key == key)
                .map(|a| EnvironmentSource::File(a.path.clone()))
                .ok_or("环境不在当前资源目录".into()),
        }
    }
    fn reload_scene(&mut self) {
        match (self.model_source(), self.environment_source()) {
            (Ok(model), Ok(environment)) => self.queue_source(LoadRequest {
                texture_edge: self.texture_edge,
                model,
                environment,
                stage: self.stage.clone(),
                selected_scene: self.selected_scene,
                source_views: self.source_views.clone(),
                frozen_model: self.frozen_model.clone(),
                canonical: self.canonical.clone(),
            }),
            (Err(e), _) | (_, Err(e)) => self.status(e),
        }
    }
    fn retire_denoise(&mut self) {
        self.denoise_options_revision = self
            .denoise_options_revision
            .checked_add(1)
            .expect("denoise option revision exhausted");
        if let Some(w) = &self.denoise_work {
            w.cancel.store(true, Ordering::Release);
        }
        self.denoised = None;
        self.denoise_failed = None;
    }
    fn queue_source(&mut self, request: LoadRequest) {
        self.invalidate_pose_work();
        self.navigation_invalidate("source_requested");
        if !matches!(&request.model, ModelSource::Existing(_)) {
            self.requested_model = Some(request.model.clone());
            if !matches!(&request.model, ModelSource::Frozen(_)) {
                self.pending_model = None;
                self.scene_choices.clear();
                self.sync_source_views();
            }
        }
        self.retire_denoise();
        self.export_requested = None;
        self.generation += 1;
        if !matches!(request.model, ModelSource::Existing(_)) {
            self.material_overrides.clear();
        }
        if let Some(load) = &self.loading {
            load.cancel.store(true, Ordering::Release);
        }
        if let Some(job) = &mut self.job {
            job.paused = true;
        }
        self.sampling_clock.set_running_at(Instant::now(), false);
        self.next_source = Some(request);
        self.status("正在准备模型与环境…");
        self.fatal = false;
        self.start_load();
    }
    fn start_load(&mut self) {
        if self.loading.is_some() {
            return;
        }
        let Some(request) = self.next_source.take() else {
            return;
        };
        let (tx, receiver) = mpsc::channel();
        let generation = self.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = crate::loader::load_with_scene_choices(
                request,
                &|| stop.load(Ordering::Acquire),
                &|model, choices| {
                    let _ = tx.send((generation, LoadEvent::Choices(model, choices)));
                    if let Some(w) = &wake {
                        w();
                    }
                },
            );
            if let Ok(loaded) = &result {
                let source = crate::snapshot::pose_source::SharedFrozenPoseSource::from_source(
                    &loaded.scene,
                    &loaded.prepared,
                    crate::cpu_budget::host_cpu_budget(),
                    &|| stop.load(Ordering::Acquire),
                );
                let _ = tx.send((generation, LoadEvent::PoseSource(source)));
                if let Some(w) = &wake {
                    w();
                }
            }
            let _ = tx.send((generation, LoadEvent::Finished(result)));
            if let Some(w) = wake {
                w();
            }
        });
        self.loading = Some(Loading { receiver, cancel });
    }
    fn pump_load(&mut self) {
        let loaded = self
            .loading
            .as_ref()
            .and_then(|l| match l.receiver.try_recv() {
                Ok(r) => Some(r),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some((
                    self.generation,
                    LoadEvent::Finished(Err("场景 worker 意外退出，请重新加载".into())),
                )),
            });
        if let Some((generation, event)) = loaded {
            let result = match event {
                LoadEvent::PoseSource(source) => {
                    self.stage_pose_source(generation, source);
                    return;
                }
                LoadEvent::Choices(model, choices) => {
                    if generation == self.generation {
                        self.requested_model = Some(ModelSource::Frozen(model.clone()));
                        self.pending_model = Some(model);
                        self.scene_choices = crate::source_camera::SceneChoices::Pending(choices);
                        self.sync_source_views();
                    }
                    return;
                }
                LoadEvent::Finished(result) => result,
            };
            self.loading = None;
            if generation == self.generation {
                match result {
                    Ok(loaded) => {
                        if loaded.keep_camera {
                            if let Some(old_origin) = self.prepared.as_ref().map(|old| old.origin())
                            {
                                let delta = std::array::from_fn(|i| {
                                    old_origin[i] - loaded.prepared.origin()[i]
                                });
                                match self.catcher_parameters.rebase(delta[1]) {
                                    Ok(catcher) => {
                                        self.catcher_parameters = catcher;
                                        if self.settings.shadow_catcher.is_some() {
                                            self.settings.shadow_catcher = Some(catcher);
                                        }
                                    }
                                    Err(error) => {
                                        self.settings.shadow_catcher = None;
                                        self.status(error);
                                    }
                                }
                                match self.grounded_parameters.rebase(delta) {
                                    Ok(dome) => {
                                        self.grounded_parameters = dome;
                                        if self.settings.grounded_background.is_some() {
                                            self.settings.grounded_background = Some(dome);
                                        }
                                    }
                                    Err(error) => {
                                        self.settings.grounded_background = None;
                                        self.status(error);
                                    }
                                }
                                for i in 0..3 {
                                    let delta = old_origin[i] - loaded.prepared.origin()[i];
                                    self.camera.position[i] =
                                        (self.camera.position[i] as f64 + delta) as f32;
                                    self.camera.target[i] =
                                        (self.camera.target[i] as f64 + delta) as f32;
                                }
                            }
                        } else {
                            self.camera = loaded.prepared.default_camera();
                            self.selected_camera = "fit".into();
                        }
                        if loaded.keep_camera {
                            self.requalify_camera_selection(
                                loaded.source_views.as_deref(),
                                loaded.frozen_model.as_deref(),
                            );
                        }
                        self.source_views = loaded.source_views;
                        self.frozen_model = loaded.frozen_model;
                        self.canonical = loaded.canonical;
                        self.environment_receipt = loaded.environment_receipt;
                        self.comparison_source = None;
                        match loaded.raster {
                            Ok(preview) => {
                                self.raster_preview = Some(preview);
                                self.raster_error = None;
                            }
                            Err(error) => {
                                self.raster_preview = None;
                                self.raster_error = Some(error);
                                self.render_mode = raster_controls::RenderMode::Trace;
                                self.sync_render_mode();
                            }
                        }
                        self.pending_model = None;
                        self.requested_model = None;
                        if let Some(views) = &self.source_views {
                            self.selected_scene = Some(views.selected_scene);
                            self.scene_choices =
                                crate::source_camera::SceneChoices::Applied(views.clone());
                        } else {
                            self.selected_scene = None;
                            self.scene_choices.clear();
                        }
                        if let Some(path) = loaded.model_path {
                            self.custom_model = Some(path);
                        }
                        if let Some(path) = loaded.environment_path {
                            self.custom_environment = Some(path);
                            if self.selected_environment == "dialog" {
                                self.selected_environment = "custom".into();
                            }
                        }
                        let label = self
                            .catalog
                            .models
                            .iter()
                            .find(|a| a.key == self.selected_model)
                            .map(|a| a.label.clone())
                            .unwrap_or_else(|| loaded.scene.name.clone());
                        self.set_text("lab.scene", label);
                        self.set_text(
                            "lab.geometry",
                            format!(
                                "{} 网格 · {} 三角形",
                                loaded.scene.meshes.len(),
                                loaded.prepared.triangle_count()
                            ),
                        );
                        for note in loaded.prepared.diagnostics() {
                            eprintln!("Raytrace: {note}");
                        }
                        self.base = Some(loaded.base);
                        self.source = Some(loaded.scene);
                        self.prepared = Some(loaded.prepared);
                        self.accept_pose_source();
                        if !loaded.keep_camera {
                            self.grounded_parameters = self.fit_grounded_parameters();
                            self.catcher_parameters.ground_height =
                                self.grounded_parameters.ground_height;
                            if self.settings.shadow_catcher.is_some() {
                                self.settings.shadow_catcher = Some(self.catcher_parameters);
                            }
                            if self.settings.grounded_background.is_some() {
                                self.settings.grounded_background = Some(self.grounded_parameters);
                            }
                        }
                        self.loaded_model = self.selected_model.clone();
                        self.sync_source_views();
                        self.applied_choices = Some(AppliedChoices {
                            texture_edge: self.texture_edge,
                            model: self.selected_model.clone(),
                            environment: self.selected_environment.clone(),
                            stage: self.stage.clone(),
                            selected_scene: self.selected_scene,
                        });
                        if self.material_controls_dirty {
                            self.material_overrides.clear();
                            if let Some(scene) = &mut self.source {
                                for (index, m) in scene.materials.iter_mut().enumerate() {
                                    if m.name.to_lowercase().contains("sphere") {
                                        m.metallic = self.material_parameters[0];
                                        m.roughness = self.material_parameters[1];
                                        self.material_overrides.push((
                                            index,
                                            m.metallic,
                                            m.roughness,
                                        ));
                                    }
                                }
                            }
                            self.material_controls_dirty = false;
                        }
                        self.job = None;
                        self.navigation_invalidate("source_replaced");
                        self.material_generation = self.material_generation.saturating_add(1);
                        self.last_navigation = None;
                        self.sampling_clock.reset_at(Instant::now());
                        self.paused = false;
                        self.populate_catalog();
                        self.sync_view_controls();
                        self.status("场景已准备 · 正在渲染首帧");
                    }
                    Err(e) => {
                        if !e.contains("no unambiguous default scene") {
                            self.rollback_source_choices();
                        }
                        self.sync_source_views();
                        self.status(e);
                        if let Some(j) = &mut self.job {
                            j.paused = self.paused;
                        }
                    }
                }
            }
            self.start_load();
        }
    }
    fn current_tag(&self) -> Option<DenoiseTag> {
        let job = self.job.as_ref()?;
        let image = job.image.as_ref()?;
        (image.epoch == job.tracer.epoch()).then_some(DenoiseTag {
            generation: self.generation,
            epoch: image.epoch,
            snapshot: job.snapshot_serial,
            prefilter: self.denoise_prefilter,
            options_revision: self.denoise_options_revision,
        })
    }
    fn pump_denoise(&mut self) {
        if let Some(work) = &self.denoise_work {
            if Some(work.tag) != self.current_tag() || !self.denoise_enabled {
                work.cancel.store(true, Ordering::Release);
            }
        }
        let result = self
            .denoise_work
            .as_ref()
            .and_then(|w| match w.receiver.try_recv() {
                Ok(r) => Some((w.tag, r)),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some((w.tag, Err("降噪任务意外退出".into())))
                }
            });
        if let Some((tag, result)) = result {
            self.denoise_work = None;
            if self.denoise_enabled && Some(tag) == self.current_tag() {
                match result {
                    Ok(image) => {
                        if let Some(job) = &mut self.job {
                            match if !job.active() {
                                job.present_denoised(image.clone())
                            } else {
                                Ok(())
                            } {
                                Ok(()) => {
                                    self.denoised = Some((tag, image));
                                    self.status("降噪完成 · 正在更新预览");
                                }
                                Err(e) => {
                                    self.denoise_failed = Some(tag);
                                    self.status(e);
                                }
                            }
                        }
                    }
                    Err(e) => {
                        self.denoise_failed = Some(tag);
                        self.status(format!("降噪未完成：{e}"));
                    }
                }
            }
        }
        if !self.denoise_enabled
            || self.denoise_work.is_some()
            || self.loading.is_some()
            || self.last_navigation.is_some()
        {
            return;
        }
        let Some(tag) = self.current_tag() else {
            return;
        };
        if self.denoised.as_ref().is_some_and(|(t, _)| *t == tag)
            || self.denoise_failed == Some(tag)
        {
            return;
        }
        let Some(job) = &self.job else {
            return;
        };
        if !(job.is_complete() || job.paused || job.cancelled || self.export_requested.is_some())
            || job.settings.debug_mode != 0
        {
            return;
        }
        let Some(image) = job.image.clone().filter(|i| i.min_spp() > 0) else {
            return;
        };
        let (tx, receiver) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        if self
            .denoise_sender
            .try_send(DenoiseRequest {
                image,
                cancel: cancel.clone(),
                response: tx,
                wake: self.wake.clone(),
                prefilter: self.denoise_prefilter,
            })
            .is_err()
        {
            self.denoise_failed = Some(tag);
            self.status("降噪 worker 不可用");
            return;
        }
        self.denoise_work = Some(DenoiseWork {
            tag,
            receiver,
            cancel,
        });
        self.status("正在降噪 · 可继续调整视角");
    }
    fn pump(&mut self) {
        // AppKit finishLaunching initializes accessibility via dlopen. An SDK
        // load even on another thread can hold dyld's global loader lock, so
        // wait for an actual preview after the event loop has begun.
        if self.wake.is_some()
            && self
                .job
                .as_ref()
                .is_some_and(|job| job.tracer.presented_view().is_some())
        {
            self.start_denoise_probe();
        }
        self.pump_denoise_probe();
        self.pump_catalog();
        self.pump_load();
        let navigating = self
            .last_navigation
            .is_some_and(|t| t.elapsed().as_millis() < 250);
        if self.last_navigation.is_some() && !navigating {
            self.last_navigation = None;
        }
        let render_size = if navigating {
            self.resolution.min(128)
        } else {
            self.resolution
        };
        let mut settings = self.settings;
        if navigating {
            settings.max_bounces = settings.max_bounces.min(3);
            settings.diffuse_bounces = settings.diffuse_bounces.min(3);
            settings.glossy_bounces = settings.glossy_bounces.min(3);
        }
        if self.job.is_none() && !self.fatal {
            if let (Some(prepared), Some(domain)) = (&self.prepared, &self.domain) {
                match RenderJob::new_with_priority_and_abi(
                    domain.clone(),
                    prepared.clone(),
                    self.camera,
                    self.camera.output_extent(render_size).0,
                    self.camera.output_extent(render_size).1,
                    self.target_spp,
                    render::core::gpu_work::GpuWorkPriority::Interactive,
                    self.applied_buffer_abi,
                ) {
                    Ok(mut j) => {
                        j.settings = settings;
                        j.tracer.set_host_view_tag(self.material_generation);
                        j.paused = self.paused;
                        j.tile_pixels = self.frame_budget;
                        j.set_waker(self.wake.clone());
                        if !self.material_overrides.is_empty() {
                            if let Err(e) = j.set_material_factors_tagged(
                                &self.material_overrides,
                                self.material_generation,
                            ) {
                                self.status(e);
                            }
                        }
                        self.job = Some(j);
                        self.navigation_job_replaced();
                        self.buffer_abi_waiting_for_presentation = true;
                        self.sync_buffer_abi_controls();
                    }
                    Err(e) => {
                        self.fatal = true;
                        self.status(format!("GPU 初始化失败：{e}"));
                    }
                }
            }
        }
        if let Some(j) = &mut self.job {
            if !j.cancelled {
                j.set_view(
                    self.camera,
                    settings,
                    self.camera.output_extent(render_size),
                );
            }
            j.paused = self.paused || self.loading.is_some() || self.next_source.is_some();
            j.target_spp = self.target_spp;
            j.tile_pixels = self.frame_budget;
        }
        self.pump_pose();
        self.sync_sampling_clock(Instant::now());
        let result = if self.fatal {
            None
        } else {
            self.job.as_mut().map(RenderJob::advance)
        };
        if matches!(&result, Some(Err(_))) {
            self.fatal = true;
        }
        self.sync_sampling_clock(Instant::now());
        match result {
            Some(Err(e)) => {
                self.fatal = true;
                self.status(format!("渲染停止：{e}"));
            }
            Some(Ok(true)) => {
                if let Some(j) = &self.job {
                    let spp = j.completed_spp();
                    let actual_size = (j.width, j.height);
                    let complete = j.is_complete();
                    let message = if j.cancelled {
                        "已取消 · 保留完整预览"
                    } else if j.paused {
                        "已暂停 · 保留已有采样"
                    } else if navigating {
                        "交互预览 · 停止操作后细化"
                    } else if complete {
                        "渲染完成 · 可导出 PNG"
                    } else {
                        "正在采样"
                    };
                    self.set_text("lab.spp", format!("{spp} / {} SPP", self.target_spp));
                    self.set_text(
                        "lab.elapsed",
                        format!(
                            "{} × {} · 采样 {:.1} 秒",
                            actual_size.0,
                            actual_size.1,
                            self.sampling_clock.elapsed_at(Instant::now()).as_secs_f32()
                        ),
                    );
                    if self.denoise_work.is_none() {
                        self.status(message);
                    }
                    self.pending_ui = true;
                }
            }
            _ => {}
        }
        let invalid = self
            .job
            .as_ref()
            .and_then(|j| j.image.as_ref())
            .map(|i| i.invalid_samples)
            .unwrap_or(0);
        if invalid > 0 && !self.fatal {
            self.fatal = true;
            self.export_requested = None;
            self.status(format!("渲染停止：{invalid} 个无效样本"));
            self.sync_sampling_clock(Instant::now());
        }
        self.navigation_observe_publication();
        self.sync_comparison_source();
        self.pump_denoise();
        if self.export_requested.is_some_and(|(generation, serial)| {
            generation == self.generation
                && self
                    .job
                    .as_ref()
                    .is_some_and(|j| j.snapshot_serial >= serial && j.image.is_some())
        }) {
            // If denoising is enabled, the exported image must be the completed current snapshot.
            if !self.denoise_enabled
                || self
                    .job
                    .as_ref()
                    .and_then(|j| j.image.as_ref())
                    .is_some_and(|i| i.debug_mode != 0 || i.min_spp() == 0)
                || self.current_tag().is_some_and(|tag| {
                    self.denoised.as_ref().is_some_and(|(t, _)| *t == tag)
                        || self.denoise_failed == Some(tag)
                })
            {
                self.export_requested = None;
                self.save_image();
            }
        }
        if let Some(result) = self.export_result.as_ref().and_then(|r| r.try_recv().ok()) {
            self.export_result = None;
            self.status(match result {
                Ok(p) => format!("已导出：{p}"),
                Err(e) => e,
            });
        }
        self.set_text("lab.pause", if self.paused { "继续" } else { "暂停" });
    }
    fn reset_job(&mut self) {
        self.navigation_validate_configuration();
        self.retire_denoise();
        self.export_requested = None;
        self.fatal = false;
        let now = Instant::now();
        self.sampling_clock.reset_at(now);
        if let Some(j) = &mut self.job {
            j.reset(self.camera, self.settings);
            j.paused = self.paused || self.loading.is_some() || self.next_source.is_some();
        }
        self.set_text("lab.spp", format!("0 / {} SPP", self.target_spp));
        self.sync_sampling_clock(now);
    }
    fn sync_sampling_clock(&mut self, now: Instant) {
        let running = !self.fatal
            && !self.paused
            && self.loading.is_none()
            && self.next_source.is_none()
            && self.job.as_ref().is_some_and(|job| job.active());
        self.sampling_clock.set_running_at(now, running);
    }
    fn preset(&mut self, key: &str) {
        self.pending_model = None;
        self.requested_model = None;
        self.selected_scene = None;
        self.scene_choices.clear();
        self.selected_model = key.into();
        self.selected_environment = "original".into();
        self.stage = StageOptions::default();
        self.settings.background_mode = 0;
        self.settings.shadow_catcher = None;
        self.loaded_model.clear();
        self.populate_catalog();
        self.sync_view_controls();
        self.reload_scene();
    }
    fn execute(&mut self, command: &str) {
        let pose_intent = match command {
            "pose-apply" => Some(pose_controls::PosePreviewIntent::Apply),
            "pose-restore-selected" => Some(pose_controls::PosePreviewIntent::RestoreSelected),
            "pose-restore-all" => Some(pose_controls::PosePreviewIntent::RestoreAll),
            "pose-cancel-draft" => Some(pose_controls::PosePreviewIntent::CancelDraft),
            _ => None,
        };
        if let Some(intent) = pose_intent {
            self.denoise_touched = true;
            if let Err(e) = self.pose_preview(intent) {
                self.status(e);
            }
            return;
        }
        if matches!(command, "export" | "export-recipe") {
            if let Err(e) = self.pose_export_qualification() {
                self.status(e);
                return;
            }
        }
        // A delayed optional capability must not change an explicit user request.
        self.denoise_touched = true;
        match command {
            "cornell" => self.preset("cornell"),
            "spheres" => self.preset("materials"),
            "open" => {
                self.selected_model = "custom".into();
                self.loaded_model.clear();
                self.selected_scene = None;
                self.pending_model = None;
                self.requested_model = None;
                let environment = self
                    .environment_source()
                    .unwrap_or(EnvironmentSource::Original);
                self.queue_source(LoadRequest {
                    texture_edge: self.texture_edge,
                    model: ModelSource::Dialog,
                    environment,
                    stage: self.stage.clone(),
                    selected_scene: self.selected_scene,
                    source_views: self.source_views.clone(),
                    frozen_model: self.frozen_model.clone(),
                    canonical: self.canonical.clone(),
                });
            }
            "hdr" => {
                if let Ok(model) = self.model_source() {
                    if matches!(&model, ModelSource::Dialog) {
                        self.status("请先完成模型文件选择");
                        return;
                    }
                    self.selected_environment = "dialog".into();
                    self.queue_source(LoadRequest {
                        texture_edge: self.texture_edge,
                        model,
                        environment: EnvironmentSource::Dialog,
                        stage: self.stage.clone(),
                        selected_scene: self.selected_scene,
                        source_views: self.source_views.clone(),
                        frozen_model: self.frozen_model.clone(),
                        canonical: self.canonical.clone(),
                    });
                }
            }
            "pause" => {
                self.paused = !self.paused;
                if let Some(j) = &mut self.job {
                    j.paused = self.paused;
                    if self.paused {
                        j.snapshot();
                    }
                }
                self.sync_sampling_clock(Instant::now());
            }
            "cancel" => {
                self.invalidate_pose_work();
                self.navigation_invalidate("cancelled");
                self.cancel_catalog();
                if self.loading.is_some()
                    || self.next_source.is_some()
                    || self.pending_model.is_some()
                {
                    self.rollback_source_choices();
                }
                self.last_navigation = None;
                self.export_requested = None;
                self.retire_denoise();
                self.generation += 1;
                self.next_source = None;
                self.pending_model = None;
                if let Some(l) = &self.loading {
                    l.cancel.store(true, Ordering::Release);
                }
                if let Some(j) = &mut self.job {
                    j.cancel();
                }
                self.sampling_clock.set_running_at(Instant::now(), false);
                self.status("已取消 · 保留完整预览");
            }
            "reset" | "fit-view" => {
                if let Some(p) = &self.prepared {
                    self.camera = p.default_camera();
                    self.selected_camera = "fit".into();
                    self.sync_source_views();
                }
                self.last_navigation = None;
                self.paused = false;
                self.sync_view_controls();
                self.reset_job();
            }
            "export-recipe" => self.export_render_snapshot(),
            "export" => {
                if self.export_result.is_none() {
                    if let Some(j) = &mut self.job {
                        if j.tracer.has_presentation() {
                            self.export_requested = Some((self.generation, j.snapshot()));
                        } else {
                            self.status("首帧尚未完成，请稍后导出");
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn save_image(&mut self) {
        let image = if self.denoise_enabled {
            self.current_tag().and_then(|tag| {
                self.denoised
                    .as_ref()
                    .filter(|(t, _)| *t == tag)
                    .map(|(_, i)| i.clone())
            })
        } else {
            None
        };
        let image = image.or_else(|| self.job.as_ref().and_then(|j| j.image.clone()));
        let Some(image) = image else {
            return;
        };
        let exposure = self.exposure;
        let display_profile = self.display_profile;
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::channel();
        self.export_result = Some(rx);
        std::thread::spawn(move || {
            let result = (|| {
                let path = rfd::FileDialog::new()
                    .add_filter("PNG", &["png"])
                    .set_file_name("raytrace.png")
                    .save_file()
                    .ok_or("已取消导出")?;
                let rgba =
                    crate::cpu_image::tone_mapped_profile(&image, exposure, display_profile)?;
                crate::snapshot::write_artifact_new(&path, |file| {
                    image::ImageEncoder::write_image(
                        image::codecs::png::PngEncoder::new(file),
                        &rgba,
                        image.width,
                        image.height,
                        image::ExtendedColorType::Rgba8,
                    )
                    .map_err(|e| e.to_string())
                })?;
                Ok(path.display().to_string())
            })();
            let _ = tx.send(result);
            if let Some(w) = wake {
                w();
            }
        });
    }
    fn adjust(&mut self, action: &UiAction) {
        self.denoise_touched = true;
        let control = [
            "catcher-enabled",
            "catcher-ground",
            "grounded-enabled",
            "grounded-height",
            "grounded-radius",
            "grounded-ground",
            "grounded-x",
            "grounded-z",
            "render-mode",
            "model",
            "environment-map",
            "stage",
            "lighting",
            "background",
            "samples",
            "sampling",
            "buffer-abi",
            "normal-filter",
            "mask-filter",
            "display-profile",
            "resolution",
            "texture-quality",
            "frame-budget",
            "diagnostic",
            "exposure",
            "bounces",
            "environment",
            "rotation",
            "metallic",
            "roughness",
            "fov",
            "denoise",
            "denoise-prefilter",
            "stage-part",
            "studio-light",
            "stage-enabled",
            "stage-fit",
            "studio-enabled",
            "source-lights",
            "part-visible",
            "part-locked",
            "stage-scale",
            "stage-yaw",
            "studio-intensity",
            "part-size-x",
            "part-size-y",
            "part-size-z",
            "part-x",
            "part-y",
            "part-z",
            "part-yaw",
            "part-radius",
            "part-roughness",
            "part-metallic",
            "part-r",
            "part-g",
            "part-b",
            "light-x",
            "light-y",
            "light-z",
            "light-width",
            "light-height",
            "light-r",
            "light-g",
            "light-b",
        ]
        .into_iter()
        .chain(["source-scene", "source-camera"])
        .chain([
            "pose-instance",
            "pose-tx",
            "pose-ty",
            "pose-tz",
            "pose-rx",
            "pose-ry",
            "pose-rz",
            "pose-sx",
            "pose-sy",
            "pose-sz",
        ])
        .find(|name| self.ui.output().id(name) == Some(action.source));
        if action.kind == UiActionKind::Closed
            && matches!(control, Some("model" | "environment-map"))
        {
            self.populate_catalog();
            return;
        }
        if let UiActionValue::Text(text) = &action.value {
            if action.kind == UiActionKind::ValueChanged {
                if let Some(name @ ("model" | "environment-map")) = control {
                    self.filter_assets(name, text);
                }
            }
            return;
        }
        if let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(v)),
            ..
        } = &action.value
        {
            if action.kind != UiActionKind::SelectionChanged {
                return;
            }
            match control {
                Some("render-mode") => {
                    if !self.pose_allows_render_mode(v) {
                        return;
                    }
                    self.set_render_mode(v);
                    return;
                }
                Some("model") => {
                    self.selected_model = v.clone();
                    self.selected_scene = None;
                    self.pending_model = None;
                    self.requested_model = None;
                    self.populate_catalog();
                    self.material_overrides.clear();
                    self.reload_scene();
                }
                Some("source-scene") => {
                    let model = self.pending_model.clone().or_else(|| {
                        (self.loaded_model == self.selected_model)
                            .then(|| self.frozen_model.clone())
                            .flatten()
                    });
                    if let Some(model) = model {
                        self.selected_scene = v.parse().ok();
                        if let Ok(environment) = self.environment_source() {
                            self.queue_source(LoadRequest {
                                texture_edge: self.texture_edge,
                                model: ModelSource::Frozen(model),
                                environment,
                                stage: self.stage.clone(),
                                selected_scene: self.selected_scene,
                                source_views: None,
                                frozen_model: None,
                                canonical: None,
                            });
                        }
                    }
                }
                Some("source-camera") => self.activate_source_camera(v),
                Some("environment-map") => {
                    self.selected_environment = v.clone();
                    self.populate_catalog();
                    self.reload_scene();
                }
                Some("stage") => {
                    if let Some(stage) = StageKind::from_key(v) {
                        self.stage.stage = stage;
                        if stage != StageKind::None {
                            self.settings.shadow_catcher = None;
                            self.sync_catcher_controls();
                        }
                        self.stage.stage_recipe = match stage {
                            StageKind::Preset(p) => Some(StageRecipe::from_preset(p)),
                            _ => None,
                        };
                        self.selected_part = 0;
                        self.sync_recipe_controls();
                        self.reload_scene();
                    }
                }
                Some("lighting") => {
                    if let Some(light) =
                        LightingPreset::from_key(if v == "original" { "model" } else { v })
                    {
                        self.stage.lighting = light;
                        self.stage.studio_recipe = match light {
                            LightingPreset::Preset(p) => Some(StudioRecipe::from_preset(p)),
                            _ => None,
                        };
                        self.selected_light = 0;
                        self.sync_recipe_controls();
                        self.reload_scene();
                    }
                }
                Some("stage-part") => {
                    self.selected_part = v.parse().unwrap_or(0);
                    self.sync_recipe_controls();
                }
                Some("studio-light") => {
                    self.selected_light = v.parse().unwrap_or(0);
                    self.sync_recipe_controls();
                }
                Some("background") => {
                    self.settings.background_mode = match v.as_str() {
                        "white" => 1,
                        "gray" => 2,
                        "black" => 3,
                        "transparent" => 4,
                        _ => 0,
                    };
                    if self.settings.background_mode == 0 {
                        self.settings.shadow_catcher = None;
                        self.sync_catcher_controls();
                    }
                    self.reset_job();
                }
                Some("samples") => {
                    self.target_spp = v.parse().unwrap_or(64);
                    if let Some(j) = &mut self.job {
                        j.target_spp = self.target_spp;
                    }
                    self.sync_sampling_clock(Instant::now());
                }
                Some("buffer-abi") => self.select_buffer_abi(&v),
                Some("sampling") => {
                    if let Some(sampling) = cell_3d::render_recipe::RecipeSampling::from_key(&v) {
                        if sampling != self.settings.sampling {
                            self.settings.sampling = sampling;
                            self.reset_job();
                        }
                    }
                }
                Some("normal-filter") => {
                    if let Some(filter) = RecipeNormalFilter::from_key(&v) {
                        if filter != self.settings.normal_filter {
                            self.settings.normal_filter = filter;
                            // This changes the effective BSDF, so retire derived
                            // results and reset the trace exactly once.
                            self.reset_job();
                        }
                    }
                    self.select("normal-filter", None, self.settings.normal_filter.key());
                }
                Some("mask-filter") => {
                    if let Some(filter) = RecipeMaskFilter::from_key(&v) {
                        if filter != self.settings.mask_filter {
                            self.settings.mask_filter = filter;
                            // The primary material query changes, so restart the
                            // trace and retire its derived image exactly once.
                            self.reset_job();
                        }
                    }
                    self.select("mask-filter", None, self.settings.mask_filter.key());
                }
                Some("display-profile") => {
                    if let Some(profile) = RecipeDisplayProfile::from_key(&v) {
                        if profile != self.display_profile {
                            self.display_profile = profile;
                            // Resolve the retained HDR/denoised front again.
                            // Sampling and OIDN ownership stay intact.
                            self.pending_ui = true;
                        }
                    }
                    self.select("display-profile", None, self.display_profile.key());
                }
                Some("texture-quality") => {
                    if let Ok(edge) = v.parse::<u32>() {
                        if crate::asset_prep::valid_texture_edge(edge) && edge != self.texture_edge
                        {
                            self.texture_edge = edge;
                            self.pending_model = None;
                            self.sync_view_controls();
                            self.reload_scene();
                        }
                    }
                }
                Some("resolution") => {
                    self.resolution = v.parse().unwrap_or(512);
                    self.reset_job();
                }
                Some("frame-budget") => {
                    self.frame_budget = v.parse().unwrap_or(262144);
                }
                Some("diagnostic") => {
                    self.settings.debug_mode = v.parse().unwrap_or(0);
                    self.reset_job();
                }
                _ => {}
            }
            return;
        }
        if let UiActionValue::Bool(enabled) = action.value {
            if control.is_some_and(|name| self.change_catcher_bool(name, enabled)) {
                return;
            }
            if control.is_some_and(|name| self.change_grounded_bool(name, enabled)) {
                return;
            }
            if control.is_some_and(|name| self.change_recipe_bool(name, enabled)) {
                return;
            }
            if control == Some("denoise") || control == Some("denoise-prefilter") {
                self.denoise_touched = true;
                if control == Some("denoise-prefilter") {
                    self.denoise_prefilter = enabled;
                } else {
                    self.denoise_enabled = enabled;
                }
                self.retire_denoise();
                if let Some(j) = &mut self.job {
                    j.restore_raw_presentation();
                }
                self.check_control(
                    "denoise-prefilter",
                    self.denoise_prefilter,
                    self.denoise_enabled,
                );
                self.status(if self.denoise_enabled {
                    "停止交互后进行 OIDN 降噪"
                } else {
                    "显示原始采样"
                });
            }
            return;
        }
        let UiActionValue::Number(v) = action.value else {
            return;
        };
        if !v.is_finite() {
            return;
        }
        if control.is_some_and(|name| self.change_pose_number(name, v)) {
            return;
        }
        if control.is_some_and(|name| self.change_catcher_number(name, v)) {
            return;
        }
        if control.is_some_and(|name| self.change_grounded_number(name, v)) {
            return;
        }
        if control.is_some_and(|name| self.change_recipe_number(name, v)) {
            return;
        }
        match control {
            Some("exposure") => {
                self.exposure = v as f32;
                self.set_text("lab.exposure", format!("{v:+.1} EV"));
                return;
            }
            Some("bounces") => {
                self.settings.max_bounces = (v.round() as u32).clamp(1, 32);
                self.settings.diffuse_bounces = self.settings.max_bounces;
                self.settings.glossy_bounces = self.settings.max_bounces;
            }
            Some("environment") => self.settings.environment_intensity = v as f32,
            Some("rotation") => self.settings.environment_rotation = (v as f32).to_radians(),
            Some("fov") => {
                self.camera.fov_y = (v as f32).clamp(0.001, 178.999);
                self.selected_camera = "custom".into();
                self.sync_source_views();
            }
            Some("metallic") | Some("roughness") => {
                self.material_parameters[usize::from(control == Some("roughness"))] = v as f32;
                if self.loading.is_some() {
                    self.material_controls_dirty = true;
                    return;
                }
                if let Some(scene) = &mut self.source {
                    self.material_overrides.clear();
                    for (i, material) in scene.materials.iter_mut().enumerate() {
                        if material.name.to_lowercase().contains("sphere") {
                            material.metallic = self.material_parameters[0];
                            material.roughness = self.material_parameters[1];
                            self.material_overrides.push((
                                i,
                                material.metallic,
                                material.roughness,
                            ));
                        }
                    }
                    if self.material_overrides.is_empty() {
                        return;
                    }
                    self.material_generation = self.material_generation.saturating_add(1);
                    if let Some(j) = &mut self.job {
                        if let Err(e) = j.set_material_factors_tagged(
                            &self.material_overrides,
                            self.material_generation,
                        ) {
                            self.status(e);
                            return;
                        }
                    }
                }
            }
            _ => return,
        }
        self.last_navigation = Some(Instant::now());
        self.reset_job();
    }
    fn navigate(&mut self, intent: ViewportIntent) {
        let navigation = self.navigation_started(intent);
        self.denoise_touched = true;
        self.selected_camera = "custom".into();
        self.sync_source_views();
        let c = &mut self.camera;
        let p = Vec3::new(c.position[0], c.position[1], c.position[2]);
        let t = Vec3::new(c.target[0], c.target[1], c.target[2]);
        let offset = p - t;
        let distance = offset.length().max(0.01);
        let p = match intent {
            ViewportIntent::Orbit(d) => {
                let yaw = offset.x.atan2(offset.z) - d.x * 0.008;
                let pitch = ((offset.y / distance).asin() + d.y * 0.008).clamp(-1.5, 1.5);
                t + Vec3::new(
                    yaw.sin() * pitch.cos(),
                    pitch.sin(),
                    yaw.cos() * pitch.cos(),
                ) * distance
            }
            ViewportIntent::Pan(d) => {
                let forward = (t - p).normalize_or_zero();
                let right = forward
                    .cross(Vec3::new(c.up[0], c.up[1], c.up[2]))
                    .normalize_or_zero();
                let up = right.cross(forward);
                let scale = match c.projection {
                    crate::input::TraceProjection::Perspective => distance * 0.0015,
                    crate::input::TraceProjection::Orthographic { half_height } => {
                        half_height * 0.004
                    }
                };
                let delta = (right * (-d.x) + up * d.y) * scale;
                let target = t + delta;
                c.target = [target.x, target.y, target.z];
                p + delta
            }
            ViewportIntent::Zoom(d) => {
                let factor = (-d.y * 0.0015).exp().clamp(0.5, 2.);
                if let crate::input::TraceProjection::Orthographic { half_height } =
                    &mut c.projection
                {
                    *half_height = (*half_height * factor).clamp(1e-6, 1e10);
                    p
                } else {
                    t + offset * factor
                }
            }
            _ => return,
        };
        c.position = [p.x, p.y, p.z];
        self.last_navigation = Some(Instant::now());
        self.navigation_accepted(navigation);
        self.reset_job();
    }
}
impl RaytraceApp {
    fn with_catalog(catalog: AssetCatalog, denoise_enabled: bool) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories).expect("EUI factories");
        let ui = DeclarativeUi::new_with_theme(
            include_str!("../ui/lab.eui.xml"),
            include_str!("../ui/lab.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("theme"),
            FontAtlas::default(),
        )
        .expect("Raytrace UI");
        let viewport = ui.output().id("viewport").expect("viewport");
        let raster_viewport = ui.output().id("raster-viewport").expect("raster viewport");
        let selected_model = catalog
            .models
            .iter()
            .find(|a| a.key.ends_with("/Perseverance.glb"))
            .map(|a| a.key.clone())
            .unwrap_or("materials".into());
        let selected_environment = catalog
            .environments
            .iter()
            .find(|a| a.key.to_lowercase().contains("aristea_wreck"))
            .map(|a| a.key.clone())
            .unwrap_or("original".into());
        let mut app = Self {
            ui,
            viewport,
            raster_viewport,
            grounded_parameters: Default::default(),
            catcher_parameters: cell_3d::render_recipe::ShadowCatcher { ground_height: 0. },
            render_mode: raster_controls::RenderMode::Trace,
            raster_host: None,
            material_generation: 0,
            comparison_source: None,
            raster_back: None,
            trace_back: None,
            pending_ui: true,
            catalog,
            catalog_started: false,
            catalog_work: None,
            applied_choices: None,
            material_controls_dirty: false,
            base: None,
            source: None,
            prepared: None,
            pose_controls: pose_controls::PoseControls::new().ok(),
            selected_model,
            loaded_model: String::new(),
            selected_environment,
            custom_model: None,
            custom_environment: None,
            stage: StageOptions {
                stage: StageKind::None,
                lighting: LightingPreset::Preset(cell_3d::render_recipe::StudioPreset::Softbox),
                ..Default::default()
            },
            selected_part: 0,
            selected_light: 0,
            selected_scene: None,
            scene_choices: Default::default(),
            source_views: None,
            selected_camera: "fit".into(),
            frozen_model: None,
            canonical: None,
            raster_preview: None,
            raster_error: None,
            environment_receipt: None,
            pending_model: None,
            requested_model: None,
            next_source: None,
            loading: None,
            generation: 0,
            job: None,
            domain: None,
            camera: TraceCamera::default(),
            settings: TraceSettings {
                background_mode: 1,
                ..Default::default()
            },
            applied_buffer_abi: render::pathtrace::TraceAbi::Compact4,
            buffer_abi_waiting_for_presentation: false,
            displayed_buffer_abi: None,
            resolution: 768,
            texture_edge: 512,
            target_spp: if denoise_enabled { 16 } else { 64 },
            frame_budget: 262144,
            exposure: 0.,
            display_profile: RecipeDisplayProfile::NarkowiczFit,
            material_parameters: [0.8, 0.25],
            material_overrides: vec![],
            paused: false,
            wake: None,
            sampling_clock: SamplingClock::new(Instant::now()),
            last_navigation: None,
            navigation_diagnostics: None,
            export_requested: None,
            export_result: None,
            fatal: false,
            denoise_enabled,
            denoise_touched: false,
            denoise_probe_started: false,
            denoise_probe: None,
            denoise_prefilter: false,
            denoise_options_revision: 0,
            denoise_sender: denoise_worker(),
            denoise_work: None,
            denoised: None,
            denoise_failed: None,
        };
        app.set_text("lab.scene", "正在读取资源目录…");
        app.set_text("lab.spp", format!("0 / {} SPP", app.target_spp));
        app.set_text("lab.exposure", "0 EV");
        app.populate_catalog();
        app.select("samples", None, &app.target_spp.to_string());
        app.sync_view_controls();
        app.sync_render_mode();
        app
    }
}
impl EuiApplication for RaytraceApp {
    fn gpu_requirements() -> render::core::device_profile::GpuRequirements {
        render::pathtrace::gpu_requirements(true)
    }
    fn init() -> Self {
        let catalog = AssetCatalog {
            root: catalog::default_root(),
            models: vec![],
            environments: vec![],
            unavailable_models: vec![],
            counts: Default::default(),
            diagnostics: vec![],
        };
        let mut app = Self::with_catalog(catalog, false);
        app.navigation_diagnostics_from_env();
        app.set_text("lab.catalog", "正在发现资源 · 可使用内置场景或打开文件");
        app.reload_scene();
        app
    }
    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }
    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.pump();
        self.ui.apply_bindings();
        self.ui.runtime_mut().update_with_input(size, input)
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        for action in &frame.actions {
            if let Some(view) = ImageViewportAction::from_ui(action, self.viewport)
                .or_else(|| ImageViewportAction::from_ui(action, self.raster_viewport))
            {
                self.navigate(view.intent());
                continue;
            }
            if action.kind == UiActionKind::Activated {
                if let Some(command) = self.ui.command_for(action.source).map(str::to_owned) {
                    self.execute(&command);
                    continue;
                }
            }
            self.adjust(action);
        }
        let changed = std::mem::take(&mut self.pending_ui);
        let mesh = if changed {
            self.ui.apply_bindings();
            self.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, changed || frame.mesh_changed)
    }
    fn set_host_waker(&mut self, wake: HostWaker) {
        self.wake = Some(wake.clone());
        self.start_catalog();
        if let Some(j) = &mut self.job {
            j.set_waker(Some(wake));
        }
    }
    fn service_host_work(&mut self) -> bool {
        self.pump();
        self.pending_ui
    }
    fn needs_continuous_redraw(&self) -> bool {
        self.pending_ui
            || self.loading.is_some()
            || self.last_navigation.is_some()
            || self
                .raster_host
                .as_ref()
                .is_some_and(crate::raster::RasterHost::pending)
            || (!self.fatal
                && self
                    .job
                    .as_ref()
                    .is_some_and(|j| j.active() || j.tracer.has_pending_denoise()))
    }
    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        if self
            .job
            .as_ref()
            .is_some_and(|j| !Arc::ptr_eq(&j.domain, frame.context.device_resources()))
        {
            self.navigation_invalidate("device_replaced");
            self.job = None;
            self.retire_denoise();
            self.export_requested = None;
            self.fatal = false;
        }
        if self
            .domain
            .as_ref()
            .is_some_and(|old| !Arc::ptr_eq(old, frame.context.device_resources()))
        {
            self.raster_back = None;
            self.trace_back = None;
        }
        let device_changed = self
            .domain
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, frame.context.device_resources()));
        self.domain = Some(frame.context.device_resources().clone());
        if device_changed {
            self.sync_buffer_abi_controls();
        }
        if self
            .raster_host
            .as_ref()
            .is_some_and(|host| !host.belongs_to(frame.context.device_resources()))
        {
            self.raster_host = None;
        }
        self.pump();
        if self.fatal {
            return;
        }
        // A tracer publication may still fail to reach the viewport (for
        // example while Split is waiting for its raster candidate). Advance
        // display identity only when the registered external image really changes.
        let trace_image = self.trace_preview_image_id();
        let before = trace_image.and_then(|image| frame.images.get(image).cloned());
        let navigation_frame = self.navigation_frame_snapshot();
        self.encode_previews(frame);
        if let Some(after) = trace_image.and_then(|image| frame.images.get(image)) {
            if before.as_ref().is_none_or(|old| !Arc::ptr_eq(old, after)) {
                self.accept_buffer_abi_presentation();
                self.navigation_registered(frame, navigation_frame);
            }
        }
    }
}
impl RaytraceApp {
    fn encode_trace_preview(&mut self, frame: &mut UiGpuFrame<'_>) -> Result<(), String> {
        self.encode_trace_candidate(frame)
    }
}
impl Drop for RaytraceApp {
    fn drop(&mut self) {
        self.navigation_close_report();
        if let Some(work) = &self.denoise_probe {
            work.cancel.store(true, Ordering::Release);
        }
        if let Some(work) = &self.catalog_work {
            work.cancel.store(true, Ordering::Release);
        }
        if let Some(l) = &self.loading {
            l.cancel.store(true, Ordering::Release);
        }
        if let Some(d) = &self.denoise_work {
            d.cancel.store(true, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod denoise_controls_tests {
    use super::*;
    #[test]
    fn paused_filter_reset_freezes_zero_before_a_delayed_host_pump() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        );
        app.paused = true;
        let widget = app.ui.output().id("normal-filter").unwrap();
        app.adjust(
            &UiAction::new(widget, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(UiSelectionKey::Text(
                        RecipeNormalFilter::UnitMeanVmfGgx.key().into(),
                    )),
                },
            ),
        );
        assert!(app.paused);
        assert_eq!(
            app.settings.normal_filter,
            RecipeNormalFilter::UnitMeanVmfGgx
        );
        let delayed = Instant::now() + std::time::Duration::from_secs(870);
        assert_eq!(
            app.sampling_clock.elapsed_at(delayed),
            std::time::Duration::ZERO
        );
        app.sync_sampling_clock(delayed);
        assert_eq!(
            app.sampling_clock.elapsed_at(delayed),
            std::time::Duration::ZERO
        );
    }
    #[test]
    fn mask_filter_selection_resets_only_changed_known_profile_and_retires_denoise() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            true,
        );
        assert_eq!(app.settings.mask_filter, RecipeMaskFilter::MipThreshold);
        let widget = app.ui.output().id("mask-filter").unwrap();
        app.runtime()
            .scene()
            .with_widget(widget, |widget| {
                let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
                assert_eq!(select.options().len(), RecipeMaskFilter::ALL.len());
                for (option, filter) in select.options().iter().zip(RecipeMaskFilter::ALL) {
                    assert_eq!(option.value(), filter.key());
                    assert_eq!(option.label(), filter.label());
                }
            })
            .unwrap();
        let mut scene = TraceScene::default();
        scene.materials.push(crate::input::TraceMaterial {
            base_color: [0.3, 0.4, 0.5, 0.25],
            alpha_cutoff: Some(0.6),
            ..Default::default()
        });
        let source = Arc::new(scene.clone());
        app.base = Some(source.clone());
        let source_bytes = crate::cpu_scene::retained_scene_bytes(&scene).unwrap();
        let source_budget = crate::cpu_budget::CpuBudget::new(source_bytes);
        let mut phase = source_budget.reserve(source_bytes).unwrap();
        app.source = Some(phase.own(scene, source_bytes).unwrap());
        drop(phase);
        let source_pixels = app.source.as_ref().unwrap().environment.pixels.as_ptr();
        app.settings.seed = 173;
        app.settings.sampling = cell_3d::render_recipe::RecipeSampling::Sobol4;
        app.settings.normal_filter = RecipeNormalFilter::UnitMeanVmfGgx;
        app.material_parameters = [0.17, 0.61];
        app.material_overrides = vec![(0, 0.17, 0.61)];
        app.display_profile = RecipeDisplayProfile::LinearClamp;
        let tag = DenoiseTag {
            generation: app.generation,
            epoch: 3,
            snapshot: 5,
            prefilter: false,
            options_revision: app.denoise_options_revision,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, receiver) = mpsc::channel();
        app.denoise_work = Some(DenoiseWork {
            tag,
            receiver,
            cancel: cancel.clone(),
        });
        let derived = Arc::new(TraceImage {
            width: 1,
            height: 1,
            epoch: tag.epoch,
            pixels: vec![[0.1, 0.2, 0.3, 1.]],
            samples: vec![16],
            albedo: Some(vec![[0.4; 3]]),
            normals: Some(vec![[0., 0., 1.]]),
            shadow_catcher: None,
            invalid_samples: 0,
            diagnostics: Default::default(),
            debug_mode: 0,
            background_mode: 4,
        });
        app.denoised = Some((tag, derived.clone()));
        app.denoise_failed = Some(tag);
        let settings = app.settings;
        let camera = app.camera;
        let generation = app.generation;
        let revision = app.denoise_options_revision;
        let started = app.sampling_clock;
        let target = app.target_spp;
        let knobs = app.material_parameters;
        let patches = app.material_overrides.clone();
        let choose = |app: &mut RaytraceApp, key: &str| {
            app.adjust(
                &UiAction::new(widget, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 0,
                        key: Some(UiSelectionKey::Text(key.into())),
                    },
                ),
            );
        };
        for key in [RecipeMaskFilter::MipThreshold.key(), "unknown-mask-filter"] {
            choose(&mut app, key);
            assert_eq!(app.settings, settings);
            assert_eq!(app.denoise_options_revision, revision);
            assert_eq!(app.sampling_clock, started);
            assert_eq!(app.denoise_failed, Some(tag));
            assert!(!cancel.load(Ordering::Acquire));
            assert!(Arc::ptr_eq(&app.denoised.as_ref().unwrap().1, &derived));
        }
        choose(&mut app, RecipeMaskFilter::PrimaryBase.key());
        assert_eq!(
            app.settings,
            TraceSettings {
                mask_filter: RecipeMaskFilter::PrimaryBase,
                ..settings
            }
        );
        assert_eq!(
            app.denoise_options_revision,
            revision + 1,
            "exactly one reset"
        );
        assert!(cancel.load(Ordering::Acquire));
        assert!(app.denoised.is_none());
        assert!(app.denoise_failed.is_none());
        let changed_started = app.sampling_clock;
        for key in [RecipeMaskFilter::PrimaryBase.key(), "unknown-mask-filter"] {
            choose(&mut app, key);
            assert_eq!(app.settings.mask_filter, RecipeMaskFilter::PrimaryBase);
            assert_eq!(app.denoise_options_revision, revision + 1);
            assert_eq!(app.sampling_clock, changed_started);
        }
        assert_eq!(app.settings.seed, settings.seed);
        assert_eq!(app.settings.sampling, settings.sampling);
        assert_eq!(app.settings.normal_filter, settings.normal_filter);
        assert_eq!(app.camera, camera);
        assert_eq!(app.generation, generation);
        assert_eq!(app.target_spp, target);
        assert_eq!(app.material_parameters, knobs);
        assert_eq!(app.material_overrides, patches);
        assert_eq!(app.display_profile, RecipeDisplayProfile::LinearClamp);
        assert_eq!(
            app.source.as_ref().unwrap().environment.pixels.as_ptr(),
            source_pixels
        );
        assert_eq!(source_budget.stats().unwrap().used, source_bytes);
        let material = &app.source.as_ref().unwrap().materials[0];
        assert_eq!(material.base_color, [0.3, 0.4, 0.5, 0.25]);
        assert_eq!(material.alpha_cutoff, Some(0.6));
        assert!(!material.alpha_blend);
        assert!(Arc::ptr_eq(app.base.as_ref().unwrap(), &source));
        assert!(app.loading.is_none() && app.next_source.is_none());
    }
    #[test]
    fn normal_filter_selection_resets_only_changed_known_profile_and_retires_denoise() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            true,
        );
        assert_eq!(app.settings.normal_filter, RecipeNormalFilter::Renormalize);
        let widget = app.ui.output().id("normal-filter").unwrap();
        app.runtime()
            .scene()
            .with_widget(widget, |widget| {
                let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
                assert_eq!(select.options().len(), RecipeNormalFilter::ALL.len());
                for (option, filter) in select.options().iter().zip(RecipeNormalFilter::ALL) {
                    assert_eq!(option.value(), filter.key());
                    assert_eq!(option.label(), filter.label());
                }
            })
            .unwrap();
        let source = Arc::new(TraceScene::default());
        app.base = Some(source.clone());
        let scene = TraceScene::default();
        let source_bytes = crate::cpu_scene::retained_scene_bytes(&scene).unwrap();
        let source_budget = crate::cpu_budget::CpuBudget::new(source_bytes);
        let mut phase = source_budget.reserve(source_bytes).unwrap();
        app.source = Some(phase.own(scene, source_bytes).unwrap());
        drop(phase);
        let source_pixels = app.source.as_ref().unwrap().environment.pixels.as_ptr();
        app.settings.seed = 173;
        app.settings.sampling = cell_3d::render_recipe::RecipeSampling::Sobol4;
        app.material_parameters = [0.17, 0.61];
        app.material_overrides = vec![(0, 0.17, 0.61)];
        app.display_profile = RecipeDisplayProfile::LinearClamp;
        let tag = DenoiseTag {
            generation: app.generation,
            epoch: 3,
            snapshot: 5,
            prefilter: false,
            options_revision: app.denoise_options_revision,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, receiver) = mpsc::channel();
        app.denoise_work = Some(DenoiseWork {
            tag,
            receiver,
            cancel: cancel.clone(),
        });
        let derived = Arc::new(TraceImage {
            width: 1,
            height: 1,
            epoch: tag.epoch,
            pixels: vec![[0.1, 0.2, 0.3, 1.]],
            samples: vec![16],
            albedo: Some(vec![[0.4; 3]]),
            normals: Some(vec![[0., 0., 1.]]),
            shadow_catcher: None,
            invalid_samples: 0,
            diagnostics: Default::default(),
            debug_mode: 0,
            background_mode: 4,
        });
        app.denoised = Some((tag, derived.clone()));
        app.denoise_failed = Some(tag);
        let settings = app.settings;
        let camera = app.camera;
        let generation = app.generation;
        let revision = app.denoise_options_revision;
        let started = app.sampling_clock;
        let target = app.target_spp;
        let knobs = app.material_parameters;
        let patches = app.material_overrides.clone();
        let choose = |app: &mut RaytraceApp, key: &str| {
            app.adjust(
                &UiAction::new(widget, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 0,
                        key: Some(UiSelectionKey::Text(key.into())),
                    },
                ),
            );
        };
        for key in [
            RecipeNormalFilter::Renormalize.key(),
            "unknown-normal-filter",
        ] {
            choose(&mut app, key);
            assert_eq!(app.settings, settings);
            assert_eq!(app.denoise_options_revision, revision);
            assert_eq!(app.sampling_clock, started);
            assert_eq!(app.denoise_failed, Some(tag));
            assert!(!cancel.load(Ordering::Acquire));
            assert!(Arc::ptr_eq(&app.denoised.as_ref().unwrap().1, &derived));
        }
        choose(&mut app, RecipeNormalFilter::UnitMeanVmfGgx.key());
        assert_eq!(
            app.settings,
            TraceSettings {
                normal_filter: RecipeNormalFilter::UnitMeanVmfGgx,
                ..settings
            }
        );
        assert_eq!(
            app.denoise_options_revision,
            revision + 1,
            "exactly one reset"
        );
        assert!(cancel.load(Ordering::Acquire));
        assert!(app.denoised.is_none());
        assert!(app.denoise_failed.is_none());
        let changed_started = app.sampling_clock;
        for key in [
            RecipeNormalFilter::UnitMeanVmfGgx.key(),
            "unknown-normal-filter",
        ] {
            choose(&mut app, key);
            assert_eq!(
                app.settings.normal_filter,
                RecipeNormalFilter::UnitMeanVmfGgx
            );
            assert_eq!(app.denoise_options_revision, revision + 1);
            assert_eq!(app.sampling_clock, changed_started);
        }
        assert_eq!(app.camera, camera);
        assert_eq!(app.generation, generation);
        assert_eq!(app.target_spp, target);
        assert_eq!(app.material_parameters, knobs);
        assert_eq!(app.material_overrides, patches);
        assert_eq!(app.display_profile, RecipeDisplayProfile::LinearClamp);
        assert_eq!(
            app.source.as_ref().unwrap().environment.pixels.as_ptr(),
            source_pixels
        );
        assert_eq!(source_budget.stats().unwrap().used, source_bytes);
        assert!(Arc::ptr_eq(app.base.as_ref().unwrap(), &source));
        assert!(app.loading.is_none() && app.next_source.is_none());
    }
    #[test]
    fn display_profile_selection_repaints_without_retiring_raw_or_denoise_work() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            true,
        );
        let image = Arc::new(TraceImage {
            width: 1,
            height: 1,
            epoch: 3,
            pixels: vec![[0.4, 0.2, 0.1, 0.5]],
            samples: vec![16],
            albedo: Some(vec![[0.2; 3]]),
            normals: Some(vec![[0., 0., 0.5]]),
            shadow_catcher: None,
            invalid_samples: 0,
            diagnostics: Default::default(),
            debug_mode: 0,
            background_mode: 4,
        });
        let tag = DenoiseTag {
            generation: app.generation,
            epoch: image.epoch,
            snapshot: 5,
            prefilter: false,
            options_revision: app.denoise_options_revision,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, receiver) = mpsc::channel();
        app.denoise_work = Some(DenoiseWork {
            tag,
            receiver,
            cancel: cancel.clone(),
        });
        app.denoised = Some((tag, image.clone()));
        app.denoise_failed = Some(tag);
        let settings = app.settings;
        let camera = app.camera;
        let generation = app.generation;
        let target = app.target_spp;
        let revision = app.denoise_options_revision;
        let before = image.pixels.clone();
        for profile in [
            RecipeDisplayProfile::LinearClamp,
            RecipeDisplayProfile::NarkowiczFit,
        ] {
            app.pending_ui = false;
            app.adjust(
                &UiAction::new(
                    app.ui.output().id("display-profile").unwrap(),
                    UiActionKind::SelectionChanged,
                )
                .with_value(UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::Text(profile.key().into())),
                }),
            );
            assert_eq!(app.display_profile, profile);
            assert!(app.pending_ui);
            assert_eq!(app.settings, settings);
            assert_eq!(app.camera, camera);
            assert_eq!(app.generation, generation);
            assert_eq!(app.target_spp, target);
            assert_eq!(app.denoise_options_revision, revision);
            assert_eq!(app.denoise_work.as_ref().unwrap().tag, tag);
            assert!(!cancel.load(Ordering::Acquire));
            assert!(app.denoise_enabled);
            assert!(Arc::ptr_eq(&app.denoised.as_ref().unwrap().1, &image));
            assert_eq!(app.denoise_failed, Some(tag));
            assert_eq!(image.pixels, before);
        }
        app.adjust(
            &UiAction::new(
                app.ui.output().id("display-profile").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                index: 0,
                key: Some(UiSelectionKey::Text("unknown-output-profile".into())),
            }),
        );
        assert_eq!(app.display_profile, RecipeDisplayProfile::NarkowiczFit);
        assert_eq!(app.denoise_options_revision, revision);
        assert!(!cancel.load(Ordering::Acquire));
    }
    #[test]
    fn sampling_selection_changes_only_trace_profile_and_retires_derived_state() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            false,
        );
        let before = app.settings;
        let camera = app.camera;
        let source_generation = app.generation;
        let derived_revision = app.denoise_options_revision;
        app.adjust(
            &UiAction::new(
                app.ui.output().id("sampling").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text(
                    cell_3d::render_recipe::RecipeSampling::Sobol4.key().into(),
                )),
            }),
        );
        assert_eq!(
            app.settings,
            TraceSettings {
                sampling: cell_3d::render_recipe::RecipeSampling::Sobol4,
                ..before
            }
        );
        assert_eq!(app.camera, camera);
        assert_eq!(app.generation, source_generation);
        assert!(app.denoise_options_revision > derived_revision);
        let revision = app.denoise_options_revision;
        app.adjust(
            &UiAction::new(
                app.ui.output().id("sampling").unwrap(),
                UiActionKind::SelectionChanged,
            )
            .with_value(UiActionValue::Selection {
                index: 1,
                key: Some(UiSelectionKey::Text("unknown-profile".into())),
            }),
        );
        assert_eq!(
            app.settings.sampling,
            cell_3d::render_recipe::RecipeSampling::Sobol4
        );
        assert_eq!(app.denoise_options_revision, revision);
    }
    #[test]
    fn auxiliary_prefilter_action_retires_work_without_changing_trace_or_camera() {
        let mut app = RaytraceApp::with_catalog(
            AssetCatalog {
                root: PathBuf::new(),
                models: vec![],
                environments: vec![],
                unavailable_models: vec![],
                counts: Default::default(),
                diagnostics: vec![],
            },
            true,
        );
        let camera = app.camera;
        let settings = app.settings;
        let generation = app.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, receiver) = mpsc::channel();
        app.denoise_work = Some(DenoiseWork {
            tag: DenoiseTag {
                generation,
                epoch: 3,
                snapshot: 5,
                prefilter: false,
                options_revision: app.denoise_options_revision,
            },
            receiver,
            cancel: cancel.clone(),
        });
        let action = UiAction::new(
            app.ui.output().id("denoise-prefilter").unwrap(),
            eui::UiActionKind::ValueChanged,
        )
        .with_value(UiActionValue::Bool(true));
        app.adjust(&action);
        assert!(app.denoise_prefilter);
        assert!(cancel.load(Ordering::Acquire));
        assert_eq!(app.camera, camera);
        assert_eq!(app.settings, settings);
        assert_eq!(app.generation, generation);
        let action = action.with_value(UiActionValue::Bool(false));
        app.adjust(&action);
        assert!(!app.denoise_prefilter);
        assert_ne!(
            app.denoise_options_revision,
            app.denoise_work.as_ref().unwrap().tag.options_revision
        );
        let parameters = crate::snapshot::parameters(
            app.camera,
            [0.; 3],
            app.settings,
            (32, 32),
            4,
            4096,
            0.,
            app.display_profile,
            cell_3d::render_recipe::RecipeDenoise::OidnPrefiltered,
            &app.stage,
            &[],
        )
        .unwrap();
        let decoded: cell_3d::render_recipe::RenderRecipeParameters =
            serde_json::from_slice(&serde_json::to_vec(&parameters).unwrap()).unwrap();
        assert_eq!(
            decoded.output.denoise,
            cell_3d::render_recipe::RecipeDenoise::OidnPrefiltered
        );
    }
}
