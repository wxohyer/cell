//! EUI shell; all controls change transient preview state, never authored project assets.
use crate::{
    input::{TraceCamera, TraceScene},
    job::RenderJob,
    prepare::{self, PreparedScene},
    tracer::TraceSettings,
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
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::Instant,
};

type Prepared = Result<(TraceScene, Arc<PreparedScene>), String>;
#[derive(Clone)]
enum Source {
    Scene(TraceScene),
    OpenGlb,
    Hdr(TraceScene),
}
struct Loading {
    receiver: Receiver<(u64, Prepared)>,
    cancel: Arc<AtomicBool>,
}

pub struct RaytraceApp {
    ui: DeclarativeUi,
    viewport: WidgetId,
    pending_ui: bool,
    source: Option<TraceScene>,
    prepared: Option<Arc<PreparedScene>>,
    next_source: Option<Source>,
    loading: Option<Loading>,
    generation: u64,
    job: Option<RenderJob>,
    domain: Option<Arc<render::core::device_resources::DeviceResources>>,
    camera: TraceCamera,
    settings: TraceSettings,
    resolution: u32,
    target_spp: u32,
    exposure: f32,
    material_parameters: [f32; 2],
    paused: bool,
    wake: Option<HostWaker>,
    started: Instant,
    last_navigation: Option<Instant>,
    export_requested: Option<(u64, u64)>,
    export_result: Option<Receiver<Result<String, String>>>,
    fatal: bool,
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
    fn queue_source(&mut self, source: Source) {
        self.export_requested = None;
        self.generation += 1;
        if let Some(load) = &self.loading {
            load.cancel.store(true, Ordering::Release);
        }
        if let Some(job) = &mut self.job {
            job.paused = true;
        }
        self.next_source = Some(source);
        self.status("正在准备场景…");
        self.fatal = false;
        self.start_load();
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn start_load(&mut self) {
        if self.loading.is_some() {
            return;
        }
        let Some(source) = self.next_source.take() else {
            return;
        };
        let (tx, receiver) = mpsc::channel();
        let generation = self.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = (|| {
                let scene = match source {
                    Source::Scene(scene) => scene,
                    Source::OpenGlb => {
                        let path = rfd::FileDialog::new()
                            .add_filter("GLB", &["glb"])
                            .pick_file()
                            .ok_or("已取消文件选择")?;
                        let bytes = read_bounded(&path, 64 * 1024 * 1024)?;
                        pollster::block_on(crate::adapters::import_glb_with_cancel(
                            &bytes,
                            &|| stop.load(Ordering::Acquire),
                        ))?
                    }
                    Source::Hdr(mut scene) => {
                        let path = rfd::FileDialog::new()
                            .add_filter("Radiance HDR", &["hdr"])
                            .pick_file()
                            .ok_or("已取消文件选择")?;
                        let bytes = read_bounded(&path, 64 * 1024 * 1024)?;
                        scene.environment = crate::adapters::import_hdr(&bytes)?;
                        scene
                    }
                };
                if stop.load(Ordering::Acquire) {
                    return Err("场景准备已取消".into());
                }
                let prepared =
                    prepare::prepare_with_cancel(&scene, &|| stop.load(Ordering::Acquire))?;
                Ok((scene, Arc::new(prepared)))
            })();
            let _ = tx.send((generation, result));
            if let Some(w) = wake {
                w();
            }
        });
        self.loading = Some(Loading { receiver, cancel });
    }
    #[cfg(target_arch = "wasm32")]
    fn start_load(&mut self) {
        self.next_source = None;
        self.status("当前试炼的文件/CPU worker 宿主仅支持 Native");
    }

    fn pump(&mut self) {
        let loaded = self
            .loading
            .as_ref()
            .and_then(|l| match l.receiver.try_recv() {
                Ok(result) => Some(result),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some((
                    self.generation,
                    Err("场景 worker 意外退出，请重新加载".into()),
                )),
            });
        if let Some((generation, result)) = loaded {
            self.loading = None;
            if generation == self.generation {
                match result {
                    Ok((scene, prepared)) => {
                        self.camera = prepared.default_camera;
                        self.set_text("lab.scene", &scene.name);
                        self.set_text(
                            "lab.geometry",
                            format!(
                                "{} 个网格 · {} 个实例",
                                scene.meshes.len(),
                                scene.instances.len()
                            ),
                        );
                        let diagnostics = scene.diagnostics.join("；");
                        self.source = Some(scene);
                        self.prepared = Some(prepared);
                        self.job = None;
                        self.started = Instant::now();
                        self.paused = false;
                        self.status(if diagnostics.is_empty() {
                            "场景准备完成 · 正在创建 GPU 资源".into()
                        } else {
                            diagnostics
                        });
                    }
                    Err(e) => {
                        self.status(e);
                        if let Some(j) = &mut self.job {
                            j.paused = self.paused;
                        }
                    }
                }
            }
            self.start_load();
        }
        let navigating = self
            .last_navigation
            .is_some_and(|t| t.elapsed().as_millis() < 180);
        let render_size = if navigating {
            self.resolution.min(256)
        } else {
            self.resolution
        };
        if self.job.as_ref().is_some_and(|j| j.width != render_size) {
            self.job = None;
            self.export_requested = None;
        }
        if self.job.is_none() && !self.fatal {
            if let (Some(prepared), Some(domain)) = (&self.prepared, &self.domain) {
                match RenderJob::new(
                    domain.clone(),
                    prepared.clone(),
                    self.camera,
                    render_size,
                    render_size,
                    self.target_spp,
                ) {
                    Ok(mut job) => {
                        job.settings = self.settings;
                        job.paused = self.paused;
                        job.set_waker(self.wake.clone());
                        self.job = Some(job);
                    }
                    Err(e) => {
                        self.fatal = true;
                        self.status(format!("GPU 初始化失败：{e}"));
                    }
                }
            }
        }
        let mut result = None;
        if !self.fatal {
            if let Some(job) = &mut self.job {
                result = Some(job.advance());
            }
        }
        match result {
            Some(Err(e)) => {
                self.fatal = true;
                self.status(format!("渲染停止：{e}"));
            }
            Some(Ok(true)) => {
                if let Some(job) = &self.job {
                    let spp = job.image.as_ref().map(|i| i.min_spp()).unwrap_or(0);
                    let mean = job.image.as_ref().map(|i| i.mean_spp()).unwrap_or(0.);
                    let complete = job.is_complete();
                    let message = if job.cancelled {
                        "已取消 · 保留已完成预览，重置可重新开始"
                    } else if complete {
                        "渲染完成 · 可调整曝光或导出 PNG"
                    } else if job.paused {
                        "已暂停 · 保留已有采样"
                    } else {
                        "正在采样 · 可暂停或调整参数"
                    };
                    self.set_text("lab.spp", format!("{spp} / {} SPP", self.target_spp));
                    self.set_text(
                        "lab.elapsed",
                        format!(
                            "平均 {mean:.1} SPP · {:.1} 秒",
                            self.started.elapsed().as_secs_f32()
                        ),
                    );
                    self.status(message);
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
            if let Some(j) = &mut self.job {
                j.cancel();
            }
            self.status(format!("渲染停止：检测到 {invalid} 个无效数值样本"));
        }
        if self.export_requested.is_some_and(|(generation, serial)| {
            generation == self.generation
                && self
                    .job
                    .as_ref()
                    .is_some_and(|j| j.snapshot_serial >= serial && j.image.is_some())
        }) {
            self.export_requested = None;
            self.save_image();
        }
        if let Some(result) = self.export_result.as_ref().and_then(|r| r.try_recv().ok()) {
            self.export_result = None;
            self.status(match result {
                Ok(path) => format!("已导出：{path}"),
                Err(e) => e,
            });
        }
        self.set_text("lab.pause", if self.paused { "继续" } else { "暂停" });
    }
    fn reset_job(&mut self) {
        self.export_requested = None;
        self.fatal = false;
        self.started = Instant::now();
        if let Some(job) = &mut self.job {
            job.reset(self.camera, self.settings);
            job.paused = self.paused;
        }
        self.set_text("lab.spp", format!("0 / {} SPP", self.target_spp));
    }
    fn execute(&mut self, command: &str) {
        match command {
            "cornell" => self.queue_source(Source::Scene(TraceScene::cornell_box())),
            "spheres" => self.queue_source(Source::Scene(TraceScene::material_spheres())),
            "open" => self.queue_source(Source::OpenGlb),
            "hdr" => {
                if let Some(scene) = &self.source {
                    self.queue_source(Source::Hdr(scene.clone()));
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
            }
            "cancel" => {
                self.generation += 1;
                self.next_source = None;
                if let Some(l) = &self.loading {
                    l.cancel.store(true, Ordering::Release);
                }
                if let Some(j) = &mut self.job {
                    j.cancel();
                }
                self.status("已取消 · 保留已完成预览，重置可重新开始");
            }
            "reset" => {
                if let Some(s) = &self.prepared {
                    self.camera = s.default_camera;
                }
                self.paused = false;
                self.reset_job();
            }
            "export" => {
                if self.export_result.is_none() {
                    if let Some(j) = &mut self.job {
                        self.export_requested = Some((self.generation, j.snapshot()));
                    } else {
                        self.export_requested = None;
                        self.status("场景尚未准备完成");
                    }
                }
            }
            _ => {}
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn save_image(&mut self) {
        let Some(image) = self.job.as_ref().and_then(|j| j.image.clone()) else {
            return;
        };
        let exposure = self.exposure;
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
                image::save_buffer(
                    &path,
                    &image.tone_mapped_rgba8(exposure),
                    image.width,
                    image.height,
                    image::ColorType::Rgba8,
                )
                .map_err(|e| e.to_string())?;
                Ok(path.display().to_string())
            })();
            let _ = tx.send(result);
            if let Some(w) = wake {
                w();
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    fn save_image(&mut self) {
        self.status("当前 PNG 文件宿主仅支持 Native");
    }
    fn adjust(&mut self, action: &UiAction) {
        let control = [
            "samples",
            "resolution",
            "diagnostic",
            "exposure",
            "bounces",
            "environment",
            "rotation",
            "metallic",
            "roughness",
        ]
        .into_iter()
        .find(|name| self.ui.output().id(name) == Some(action.source));
        let id = |name| control == Some(name);
        if let UiActionValue::Selection {
            key: Some(UiSelectionKey::Text(v)),
            ..
        } = &action.value
        {
            if action.kind == UiActionKind::SelectionChanged {
                if id("samples") {
                    self.target_spp = v.parse().unwrap_or(64);
                    if let Some(j) = &mut self.job {
                        j.target_spp = self.target_spp;
                    }
                } else if id("diagnostic") {
                    self.settings.debug_mode = v.parse().unwrap_or(0);
                    self.reset_job();
                } else if id("resolution") {
                    self.resolution = v.parse().unwrap_or(512);
                    self.export_requested = None;
                    self.job = None;
                    self.fatal = false;
                }
            }
        }
        if let UiActionValue::Number(v) = action.value {
            if !v.is_finite() {
                return;
            }
            if id("exposure") {
                self.exposure = v as f32;
                self.set_text("lab.exposure", format!("{v:+.1} EV"));
                self.pending_ui = true;
                return;
            }
            if id("bounces") {
                self.settings.max_bounces = (v.round() as u32).clamp(1, 12);
                self.settings.diffuse_bounces = self.settings.max_bounces;
                self.settings.glossy_bounces = self.settings.max_bounces;
                self.set_text("lab.bounces", format!("{} 次", self.settings.max_bounces));
            } else if id("environment") {
                self.settings.environment_intensity = v as f32;
            } else if id("rotation") {
                self.settings.environment_rotation = (v as f32).to_radians();
            } else if id("metallic") || id("roughness") {
                let metallic = id("metallic");
                self.material_parameters[if metallic { 0 } else { 1 }] = v as f32;
                if let Some(mut scene) = self.source.clone() {
                    if scene.name.contains("材质") || scene.name.to_lowercase().contains("sphere")
                    {
                        for material in &mut scene.materials {
                            if material.name.to_lowercase().contains("sphere") {
                                material.metallic = self.material_parameters[0];
                                material.roughness = self.material_parameters[1];
                            }
                        }
                        self.queue_source(Source::Scene(scene));
                    }
                }
                return;
            } else {
                return;
            }
            self.reset_job();
        }
    }
    fn navigate(&mut self, intent: ViewportIntent) {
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
                let right = forward.cross(Vec3::new(0., 1., 0.)).normalize_or_zero();
                let up = right.cross(forward);
                let delta = (right * (-d.x) + up * d.y) * (distance * 0.0015);
                let target = t + delta;
                c.target = [target.x, target.y, target.z];
                p + delta
            }
            ViewportIntent::Zoom(d) => t + offset * ((-d.y * 0.0015).exp().clamp(0.5, 2.)),
            _ => return,
        };
        c.position = [p.x, p.y, p.z];
        self.last_navigation = Some(Instant::now());
        self.reset_job();
    }
}
impl EuiApplication for RaytraceApp {
    fn init() -> Self {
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
        let mut app = Self {
            ui,
            viewport,
            pending_ui: true,
            source: None,
            prepared: None,
            next_source: None,
            loading: None,
            generation: 0,
            job: None,
            domain: None,
            camera: TraceCamera::default(),
            settings: TraceSettings::default(),
            resolution: 512,
            target_spp: 64,
            exposure: 0.,
            material_parameters: [0.8, 0.25],
            paused: false,
            wake: None,
            started: Instant::now(),
            last_navigation: None,
            export_requested: None,
            export_result: None,
            fatal: false,
        };
        app.set_text("lab.scene", "Cornell Box");
        app.set_text("lab.spp", "0 / 64 SPP");
        app.set_text("lab.exposure", "0 EV");
        app.set_text("lab.bounces", "6 次");
        app.queue_source(Source::Scene(TraceScene::cornell_box()));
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
            if let Some(view) = ImageViewportAction::from_ui(action, self.viewport) {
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
            || (!self.fatal && self.job.as_ref().is_some_and(|j| j.active()))
    }
    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        if self
            .job
            .as_ref()
            .is_some_and(|j| !Arc::ptr_eq(&j.domain, frame.context.device_resources()))
        {
            self.job = None;
            self.export_requested = None;
            self.fatal = false;
        }
        self.domain = Some(frame.context.device_resources().clone());
        self.pump();
        if self.fatal {
            return;
        }
        let image = self.runtime().scene().with_widget(self.viewport, |w| {
            (
                w.as_any()
                    .downcast_ref::<ImageViewport>()
                    .unwrap()
                    .image_id(),
                w.bounds().size(),
            )
        });
        if let (Some((image, size)), Some(job)) = (image, &mut self.job) {
            let scale = frame.scale_factor.min(2048.0 / size.x.max(size.y).max(1.0));
            let output_size = (
                (size.x * scale).round().max(1.0) as u32,
                (size.y * scale).round().max(1.0) as u32,
            );
            let target = match frame.images.get(image) {
                Some(t) if t.size() == output_size => Ok(t.clone()),
                _ => frame.images.create_target(
                    image,
                    output_size.0,
                    output_size.1,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                ),
            };
            let result = target.map_err(|e| e.to_string()).and_then(|t| {
                t.pin_frame(frame.pins).map_err(|e| e.to_string())?;
                job.tracer.encode_resolve(
                    frame.encoder,
                    frame.pins,
                    frame.resources,
                    t.view(),
                    t.format(),
                    output_size,
                    self.exposure,
                )
            });
            if let Err(e) = result {
                self.fatal = true;
                self.status(format!("预览失败：{e}"));
            }
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn read_bounded(path: &std::path::Path, max: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > max {
        return Err(format!("文件超过 {} MiB 限制", max / 1024 / 1024));
    }
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err("文件读取超过预算".into());
    }
    Ok(bytes)
}
