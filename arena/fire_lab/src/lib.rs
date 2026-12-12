//! 独立营火试炼。模拟和控件状态随 Arena 窗口释放。

use cell_fire::gpu_timing;
pub use cell_fire::{engine, library};
mod flow;
mod gpu;

mod hdr_output;

pub mod letter_mesh;
pub mod native_stage;
pub mod recipe;
mod sparse_demo;
mod wireframe;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use anyhow::Context;
use eui::{
    Button, DeclarativeUi, FontAtlas, ThemeDefinition, UiAction, UiActionKind, UiActionValue,
    UiFrame, UiInputFrame, UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use eui_winit::{EuiApplication, FrameOutput, FramePolicy, HostFrameStats, UiGpuFrame, WindowSpec};
use math::{Vec2, Vec3};
use web_time::Instant;

use crate::gpu::{FireGpu, TARGET_FORMAT, Uniform};
use crate::library::{
    fire_simulation::{FireSimulation, ObjectPose, PreviewConfiguration},
    handles::{
        AnalyticCollider, Collider, EmitterPreview, EmitterShape, Force, ObjectId, RigidTransform,
    },
    options::{
        DebugField, EmitterKind, EmitterOptions, ExplosionOptions, ForceField, ForceOptions,
        SimulationGrid, SimulationOptions,
    },
};
use crate::recipe::{PresetRecipe, RecipeRuntime};

const DT: Duration = Duration::from_nanos(16_666_667);

pub fn run() -> anyhow::Result<()> {
    eui_winit::run_app::<FireLab>(
        WindowSpec::new("Cell · 火焰试炼", (1152, 760)).with_min_size(710, 420),
    )
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    run().map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Reset,
    Step,
}

struct Playback {
    playing: bool,
    tick: u64,
    request: Option<Turn>,
    accrued: Duration,
    last_frame: Option<Instant>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            playing: true,
            tick: 0,
            request: None,
            accrued: Duration::ZERO,
            last_frame: None,
        }
    }
}

impl Playback {
    fn plan(&mut self, now: Instant) -> Option<Turn> {
        let elapsed = self
            .last_frame
            .replace(now)
            .map_or(Duration::ZERO, |last| now - last);
        if self.playing {
            self.accrued = (self.accrued + elapsed.min(DT * 2)).min(DT * 2);
        }
        self.request
            .or_else(|| (self.playing && self.accrued >= DT).then_some(Turn::Step))
    }

    fn submitted(&mut self, turn: Turn) {
        self.request = None;
        match turn {
            Turn::Reset => {
                self.tick = 0;
                self.accrued = Duration::ZERO;
            }
            Turn::Step => {
                self.tick += 1;
                self.accrued = self.accrued.saturating_sub(DT);
            }
        }
    }

    fn pause_or_play(&mut self, playing: bool) {
        self.playing = playing;
        self.last_frame = None;
        self.accrued = Duration::ZERO;
    }
}

#[derive(Clone, Copy)]
struct Camera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0., 1.44, 0.),
            yaw: -0.66,
            pitch: 0.14,
            distance: 6.76,
        }
    }
}

impl Camera {
    fn look_at(eye: [f32; 3], target: [f32; 3]) -> anyhow::Result<Self> {
        let target = Vec3::from(target);
        let offset = Vec3::from(eye) - target;
        let distance = offset.length();
        anyhow::ensure!(distance.is_finite() && distance > 0.01, "预设相机距离无效");
        let direction = offset / distance;
        Ok(Self {
            target,
            yaw: direction.x.atan2(direction.z),
            pitch: direction.y.asin().clamp(-1.55, 1.55),
            distance,
        })
    }
    fn navigate(&mut self, intent: ViewportIntent) {
        match intent {
            ViewportIntent::Orbit(delta) => {
                self.yaw = (self.yaw - delta.x * 0.008).rem_euclid(std::f32::consts::TAU);
                self.pitch = (self.pitch + delta.y * 0.008).clamp(-1.45, 1.45);
            }
            ViewportIntent::Zoom(delta) => {
                self.distance =
                    (self.distance * (delta.y * 0.0025).clamp(-1.0, 1.0).exp()).clamp(0.15, 40.0);
            }
            _ => {}
        }
    }

    fn pose(&self) -> [[f32; 4]; 4] {
        let target = self.target;
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let outward = Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch);
        let forward = -outward;
        let right = forward.cross(Vec3::Y).normalize_or_zero();
        let up = right.cross(forward);
        [target + outward * self.distance, forward, right, up].map(|v| [v.x, v.y, v.z, 0.])
    }
}

struct Controls {
    viewport: WidgetId,
    play: WidgetId,
    emitter: WidgetId,
    wind: Option<WidgetId>,
    view: WidgetId,
}

/// 供属性面板显示已选发射器与当前力场的关系。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewForceScope {
    Everywhere,
    Emitter,
    None,
}

/// 固定步预览由调用者提供脚本，求解器和作品配置仍由 Fire 管理。
pub trait PreviewScript {
    fn step(
        &mut self,
        scene: &mut FireSimulation,
        tick: u64,
        advance: &mut dyn FnMut(&mut FireSimulation) -> anyhow::Result<()>,
    ) -> anyhow::Result<()>;

    fn reset(&mut self) {}

    fn status(&self, _tick: u64) -> Option<&'static str> {
        None
    }

    fn node_poses(&self, _tick: u64) -> Option<&[math::core::Mat4]> {
        None
    }

    fn appearance(&self, _scene: &FireSimulation, _tick: u64) -> PreviewAppearance {
        PreviewAppearance::default()
    }
}

/// 调用者提供的线性舞台和体积材质参数。它们只影响预览。
#[derive(Default)]
pub struct PreviewAppearance {
    pub overlay: [f32; 4],
    pub overlay_light: Option<library::scene_lights::ScenePointLight>,
    pub volume_material: [f32; 4],
    pub volume_light: Option<[[f32; 4]; 3]>,
}

/// 已解析的原生预设，切换时一起替换场景、取景和演示脚本。
pub struct PreviewScene {
    pub simulation: FireSimulation,
    pub emitter: ObjectId,
    pub force: ObjectId,
    pub recipe: PresetRecipe,
    pub sky: bool,
    pub assets: Option<native_stage::Assets>,
    pub script: Option<Box<dyn PreviewScript>>,
    pub resolution: Option<[u32; 2]>,
    pub eye: [f32; 3],
    pub target: [f32; 3],
}

pub use cell_fire::library::fire_simulation::NumericPreview;

/// 营火预览宿主，可由不同工作台提供声明式布局。
pub struct FireLab {
    ui: DeclarativeUi,
    controls: Controls,
    preview_limit: [u32; 2],
    preview_resolution: Option<[u32; 2]>,
    camera: Camera,
    initial_camera: Camera,
    recipe: RecipeRuntime,
    stage_assets: Option<native_stage::Assets>,
    preset_recipe: PresetRecipe,
    playback: Playback,
    gpu: Option<FireGpu>,
    sparse: Option<sparse_demo::SparseDemo>,
    encoded_turn: Option<(Turn, f32)>,
    scene: FireSimulation,
    emitter: ObjectId,
    wind: ObjectId,
    view: u32,
    show_bricks: bool,
    emitter_wireframe: Arc<[[f32; 3]]>,
    preview_revision: u64,
    numeric_preview: Option<NumericPreview>,
    light: f32,
    errors: PreviewErrors,
    preview_notice: Option<String>,
    refresh_status: bool,
    timing: Timing,
    focused: bool,
}

#[derive(Default)]
struct PreviewErrors {
    encode: Option<String>,
    simulation: Option<String>,
}

impl PreviewErrors {
    fn current(&self) -> Option<&str> {
        self.encode.as_deref().or(self.simulation.as_deref())
    }

    fn update(slot: &mut Option<String>, next: Option<String>) -> bool {
        if *slot == next {
            return false;
        }
        if let Some(error) = &next {
            eprintln!("Fire Lab · {error}");
        }
        *slot = next;
        true
    }

    fn observe_simulation(&mut self, result: anyhow::Result<bool>) -> bool {
        match result {
            Ok(false) => false,
            Ok(true) => Self::update(&mut self.simulation, None),
            Err(error) => Self::update(
                &mut self.simulation,
                Some(format!("稀疏仿真推进失败 · {error}")),
            ),
        }
    }
}

#[derive(Default)]
struct Timing {
    start: Option<(Instant, u64)>,
    previous: Option<Instant>,
    intervals: Vec<f64>,
    label: String,
    host_ms: f64,
    scrub_intervals: usize,
    scrub_seconds: f64,
    was_scrubbing: bool,
}

impl Timing {
    fn observe(
        &mut self,
        tick: u64,
        playing: bool,
        stats: HostFrameStats,
        _recipe: PresetRecipe,
        scrubbing: bool,
    ) -> bool {
        if !playing {
            self.start = None;
            self.previous = None;
            self.intervals.clear();
            self.host_ms = 0.0;
            self.scrub_intervals = 0;
            self.scrub_seconds = 0.0;
            self.was_scrubbing = false;
            return false;
        }
        let now = Instant::now();
        let (start, first_tick) = *self.start.get_or_insert((now, tick));
        if tick < first_tick {
            self.start = Some((now, tick));
            self.previous = Some(now);
            self.intervals.clear();
            self.host_ms = 0.0;
            self.scrub_intervals = 0;
            self.scrub_seconds = 0.0;
            self.was_scrubbing = false;
            return false;
        }
        if let Some(previous) = self.previous.replace(now) {
            let interval = (now - previous).as_secs_f64();
            self.intervals.push(interval * 1000.0);
            // 只统计两端都在拖动预览期间的呈现间隔。
            if scrubbing && self.was_scrubbing {
                self.scrub_intervals += 1;
                self.scrub_seconds += interval;
            }
            self.host_ms += stats.cpu_frame_ms;
        }
        self.was_scrubbing = scrubbing;
        let seconds = (now - start).as_secs_f64();
        if seconds < 5.0 {
            return false;
        }
        self.intervals.sort_unstable_by(f64::total_cmp);
        let frames = self.intervals.len();
        let fps = frames as f64 / seconds;
        let ticks = (tick - first_tick) as f64 / seconds;
        let p95 = self.intervals[(frames * 95).div_ceil(100) - 1];
        self.label = format!("{fps:.1} FPS  ·  {ticks:.1} 步/秒  ·  P95 {p95:.1} ms");
        #[cfg(not(target_arch = "wasm32"))]
        gpu_timing::frames(|| {
            let scrub = if self.scrub_intervals == 0 {
                String::new()
            } else {
                format!(
                    " · 数值拖动 {:.3} FPS / {} 个间隔 / {:.6} s",
                    self.scrub_intervals as f64 / self.scrub_seconds,
                    self.scrub_intervals,
                    self.scrub_seconds,
                )
            };
            format!(
                "火焰试炼测量 {seconds:.3} s · {fps:.3} FPS · {ticks:.3} 步/秒 · P95 {p95:.3} ms · 超过 25 ms {} 帧 · 最大 {:.3} ms · 宿主 CPU 均值 {:.3} ms · 第 {tick} 步 · 预设 {_recipe:?}{scrub}",
                frames - self.intervals.partition_point(|&interval| interval <= 25.0),
                self.intervals[frames - 1],
                self.host_ms / frames as f64,
            )
        });
        self.start = Some((now, tick));
        self.intervals.clear();
        self.host_ms = 0.0;
        self.scrub_intervals = 0;
        self.scrub_seconds = 0.0;
        true
    }
}

impl FireLab {
    /// 接收已注册控件的布局。预览控件沿用试炼布局的标识。
    pub fn with_ui(ui: DeclarativeUi, preview_limit: [u32; 2]) -> Self {
        let id = |name| ui.output().id(name).expect("fire control ID");
        let controls = Controls {
            viewport: id("viewport"),
            play: id("play"),
            emitter: id("emitter"),
            wind: ui.output().id("wind"),
            view: id("view"),
        };
        let (scene, emitter, wind) = campfire();
        let mut lab = Self {
            ui,
            controls,
            preview_limit: preview_limit.map(|size| size.max(1)),
            preview_resolution: None,
            camera: Camera::default(),
            initial_camera: Camera::default(),
            recipe: RecipeRuntime::new(PresetRecipe::Campfire, false, Some(emitter)),
            stage_assets: None,
            preset_recipe: PresetRecipe::Campfire,
            playback: Playback::default(),
            gpu: None,
            sparse: None,
            encoded_turn: None,
            scene,
            emitter,
            wind,
            view: 0,
            show_bricks: false,
            emitter_wireframe: Arc::default(),
            preview_revision: 0,
            numeric_preview: None,
            light: 0.,
            errors: PreviewErrors::default(),
            preview_notice: None,
            refresh_status: true,
            timing: Timing::default(),
            focused: true,
        };
        lab.sync_ui();
        lab
    }

    /// 重新载入营火试验，原子替换临时场景和对应对象句柄。
    pub fn reload_campfire(&mut self, options: SimulationOptions) -> anyhow::Result<()> {
        let (mut scene, emitter, wind) = campfire();
        scene.configure(options)?;
        self.replace_preview(
            scene,
            emitter,
            wind,
            PresetRecipe::Campfire,
            false,
            Camera::default(),
        );
        self.stage_assets = None;
        Ok(())
    }

    /// 单独更新环境光照，保留正在运行的烟火。
    pub fn set_preview_sky(&mut self, enabled: bool) {
        self.recipe.set_sky(enabled);
    }

    pub fn load_preview(&mut self, preset: PreviewScene) -> anyhow::Result<()> {
        anyhow::ensure!(
            preset.emitter == 0 || preset.simulation.emitter(preset.emitter).is_some(),
            "预设缺少发射器"
        );
        anyhow::ensure!(
            preset.force == 0 || preset.simulation.force(preset.force).is_some(),
            "预设缺少力场"
        );
        let camera = Camera::look_at(preset.eye, preset.target)?;
        self.replace_preview(
            preset.simulation,
            preset.emitter,
            preset.force,
            preset.recipe,
            preset.sky,
            camera,
        );
        self.recipe.script = preset.script;
        self.preview_resolution = preset.resolution.map(|size| size.map(|axis| axis.max(1)));
        self.stage_assets = preset.assets;
        Ok(())
    }

    fn replace_preview(
        &mut self,
        simulation: FireSimulation,
        emitter: ObjectId,
        force: ObjectId,
        recipe: PresetRecipe,
        sky: bool,
        camera: Camera,
    ) {
        (self.scene, self.emitter, self.wind) = (simulation, emitter, force);
        self.numeric_preview = None;
        self.emitter_wireframe = Arc::default();
        self.recipe = RecipeRuntime::new(recipe, sky, Some(emitter));
        self.preview_resolution = None;
        self.preset_recipe = recipe;
        self.initial_camera = camera;
        self.camera = camera;
        self.playback.pause_or_play(true);
        self.playback.request = Some(Turn::Reset);
        self.encoded_turn = None;
        self.timing = Timing::default();
        self.preview_notice = None;
        self.refresh_status = true;
    }

    pub fn set_emitter_wireframe(&mut self, vertices: Vec<[f32; 3]>) {
        self.emitter_wireframe = vertices.into();
    }

    pub fn emitter_wireframe_vertex_count(&self) -> usize {
        self.emitter_wireframe.len()
    }

    pub fn select_preview_emitter(&mut self, id: ObjectId) -> bool {
        if self.scene.emitter(id).is_none() {
            return false;
        }
        self.emitter = id;
        self.refresh_status = true;
        true
    }

    pub fn select_preview_force(&mut self, id: ObjectId) -> bool {
        if self.scene.force(id).is_none() {
            return false;
        }
        self.wind = id;
        self.refresh_status = true;
        true
    }

    /// 预设交换读取当前已确认的模拟配置和视角。
    pub fn preview_scene(&self) -> &FireSimulation {
        &self.scene
    }

    pub fn preview_camera(&self) -> ([f32; 3], [f32; 3]) {
        let [x, y, z, _] = self.camera.pose()[0];
        (
            [x, y, z],
            [
                self.camera.target.x,
                self.camera.target.y,
                self.camera.target.z,
            ],
        )
    }

    pub fn preview_configuration(&self) -> PreviewConfiguration {
        self.scene.preview_configuration()
    }

    pub fn restore_preview_configuration(
        &mut self,
        snapshot: &PreviewConfiguration,
        emitter: Option<ObjectId>,
        force: Option<ObjectId>,
    ) -> anyhow::Result<()> {
        self.configure_preview_grid(snapshot.grid())?;
        self.scene.restore_preview_configuration(snapshot)?;
        self.emitter = emitter.unwrap_or(0);
        self.wind = force.unwrap_or(0);
        self.preview_changed();
        Ok(())
    }

    pub fn preview_revision(&self) -> u64 {
        self.preview_revision
    }

    fn preview_changed(&mut self) {
        self.preview_revision = self.preview_revision.wrapping_add(1);
        self.refresh_status = true;
    }

    pub fn preview_object_pose(&self, id: ObjectId) -> Option<ObjectPose> {
        self.scene.object_pose(id)
    }

    pub fn rotate_preview_object_pose(
        &self,
        id: ObjectId,
        pose: ObjectPose,
        axis: usize,
        degrees: f32,
    ) -> Option<ObjectPose> {
        self.scene.rotate_object_pose(id, pose, axis, degrees)
    }

    pub fn set_preview_object_pose(
        &mut self,
        id: ObjectId,
        pose: ObjectPose,
    ) -> anyhow::Result<()> {
        self.scene.set_object_pose(id, pose)?;
        self.preview_changed();
        Ok(())
    }

    pub fn set_preview_bricks(&mut self, visible: bool) {
        self.show_bricks = visible;
        self.refresh_status = true;
    }

    /// 投影视口叠加层时，与原生烟火的相机基向量及焦距保持一致。
    pub fn preview_project(&self, point: [f32; 3], size: Vec2) -> Option<(Vec2, f32)> {
        if size.x <= 0.0 || size.y <= 0.0 {
            return None;
        }
        let [eye, forward, right, up] = self.camera.pose().map(|[x, y, z, _]| Vec3::new(x, y, z));
        let relative = Vec3::from(point) - eye;
        let depth = relative.dot(forward);
        if !depth.is_finite() || depth <= 0.05 {
            return None;
        }
        let scale = size.y * 0.5 / (depth * self.preview_lens());
        Some((
            size * 0.5 + Vec2::new(relative.dot(right), -relative.dot(up)) * scale,
            scale,
        ))
    }

    fn preview_lens(&self) -> f32 {
        (if self.stage_assets.is_some() {
            22.0_f32
        } else {
            20.0_f32
        })
        .to_radians()
        .tan()
    }

    /// 这些操作仅修改当前试炼场景，并在下一模拟步生效。
    pub fn add_preview_emitter(&mut self) -> anyhow::Result<ObjectId> {
        self.scene.add_emitter(
            EmitterOptions::preset(EmitterKind::Fire),
            RigidTransform::translation([0.0, 0.35, 0.0])?,
        )
    }

    pub fn add_preview_force(
        &mut self,
        field: ForceField,
        target: Option<ObjectId>,
    ) -> anyhow::Result<ObjectId> {
        self.scene.add_force(
            ForceOptions {
                active: true,
                field,
            },
            target.map(|id| vec![id]),
        )
    }

    pub fn add_preview_collider(&mut self, shape: AnalyticCollider) -> anyhow::Result<ObjectId> {
        self.scene.add_collider(Collider::analytic(
            shape,
            RigidTransform::translation([0.0, 0.8, 0.0])?,
        )?)
    }

    pub fn configure_preview_collider(
        &mut self,
        id: ObjectId,
        shape: AnalyticCollider,
    ) -> anyhow::Result<()> {
        let collider = self.scene.collider_mut(id).context("碰撞体不存在")?;
        if collider.configure_analytic_shape(shape)? {
            self.preview_changed();
        }
        Ok(())
    }

    pub fn duplicate_preview_object(&mut self, source: ObjectId) -> anyhow::Result<ObjectId> {
        self.scene.duplicate_object(source)
    }

    pub fn remove_preview_object(&mut self, id: ObjectId) -> bool {
        if !self.scene.remove(id) {
            return false;
        }
        // 零保留为未选择，场景标识从一开始分配。
        if self.emitter == id {
            self.emitter = 0;
        }
        if self.wind == id {
            self.wind = 0;
        }
        self.preview_changed();
        true
    }

    /// 返回供面板展示的实时营火设定。
    pub fn campfire_settings(
        &self,
    ) -> (
        SimulationGrid,
        SimulationOptions,
        EmitterOptions,
        [f32; 3],
        f32,
    ) {
        let emitter = self.preview_emitter();
        (
            self.scene.grid(),
            self.scene.options(),
            emitter.options,
            emitter.position,
            self.wind_strength(),
        )
    }

    /// 只接纳无需重建求解器或重新采样发射形状的配置。
    pub fn set_numeric_preview(&mut self, draft: Option<NumericPreview>) {
        let draft = draft.and_then(|value| self.scene.validate_numeric_preview(value));
        if self.numeric_preview != draft {
            self.numeric_preview = draft;
            self.refresh_status |= !self.playback.playing;
        }
    }

    pub fn numeric_preview(&self) -> Option<NumericPreview> {
        self.numeric_preview
    }

    fn with_numeric_preview<T>(&mut self, render: impl FnOnce(&mut Self) -> T) -> T {
        let Some(mut preview) = self.numeric_preview else {
            return render(self);
        };
        if !self.scene.swap_numeric_preview(&mut preview) {
            return render(self);
        }
        let result = render(self);
        self.scene.swap_numeric_preview(&mut preview);
        result
    }

    /// 校验并更新临时预览参数，保留当前模拟场和对象。
    pub fn configure_preview(&mut self, options: SimulationOptions) -> bool {
        if self.scene.options() == options {
            return true;
        }
        if self.scene.configure(options).is_err() {
            return false;
        }
        self.preview_notice = None;
        self.preview_changed();
        true
    }

    /// 先准备新求解器，再提交网格，并从干净的体积场继续当前播放状态。
    pub fn configure_preview_grid(&mut self, grid: SimulationGrid) -> anyhow::Result<()> {
        if grid != self.scene.grid() {
            self.sparse
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("网格编辑需要已初始化的稀疏 GPU 后端"))?
                .reconfigure_grid(&mut self.scene, grid)?;
            self.playback.request = Some(Turn::Reset);
            self.preview_changed();
        }
        self.preview_notice = None;
        self.refresh_status = true;
        Ok(())
    }

    /// 提供桌面验收使用的已提交模拟步与渲染错误。
    pub fn preview_timing_state(&self) -> (u64, Option<&str>) {
        (self.playback.tick, self.errors.current())
    }

    /// 返回预览的播放状态，供宿主同步显示辅助控件。
    pub fn preview_is_playing(&self) -> bool {
        self.playback.playing
    }

    pub fn report_preview_notice(&mut self, message: impl Into<String>) {
        self.preview_notice = Some(message.into());
        self.refresh_status = true;
    }

    pub fn report_preview_error(&mut self, error: anyhow::Error) {
        self.preview_notice = Some(format!("预览参数未应用 · {error}"));
        self.refresh_status = true;
    }

    /// 返回预览帧实际显示的发射器位姿，保留独立的作者变换。
    pub fn displayed_emitter(&self, id: ObjectId) -> Option<EmitterPreview> {
        let emitter = self.scene.emitter_preview(id)?;
        Some(self.recipe.display_emitter(id, emitter, self.playback.tick))
    }

    pub fn preview_emitter(&self) -> EmitterPreview {
        self.scene
            .emitter_preview(self.emitter)
            .unwrap_or_else(|| EmitterPreview {
                options: EmitterOptions {
                    active: false,
                    ..EmitterOptions::preset(EmitterKind::Fire)
                },
                position: [0.0; 3],
                rotation: [0.0; 3],
                shape: Default::default(),
                size: [1.0; 3],
                burst_mode: false,
                burst: ExplosionOptions::default(),
            })
    }

    /// 更新发射器的模式、变换和参数，保留已有流体。
    pub fn configure_preview_emitter(&mut self, preview: EmitterPreview) -> bool {
        if self.scene.emitter_preview(self.emitter) == Some(preview) {
            return true;
        }
        let mesh = (preview.shape == EmitterShape::Mesh
            && !self.scene.has_emitter_preview_mesh(self.emitter))
        .then(letter_mesh::default_emitter_mesh);
        if let Err(error) =
            self.scene
                .configure_emitter_preview_with_mesh(self.emitter, preview, mesh)
        {
            self.report_preview_error(error);
            return false;
        }
        self.preview_notice = None;
        self.preview_changed();
        true
    }

    pub fn trigger_preview_burst(&mut self) -> bool {
        if self.playback.request == Some(Turn::Reset) {
            self.report_preview_error(anyhow::anyhow!("等待网格重置完成后再触发爆发"));
            return false;
        }
        if let Err(error) = self.scene.trigger_emitter_burst(self.emitter) {
            self.report_preview_error(error);
            return false;
        }
        if !self.playback.playing && self.playback.request.is_none() {
            self.playback.request = Some(Turn::Step);
        }
        self.preview_notice = None;
        self.refresh_status = true;
        true
    }

    pub fn preview_force(&self) -> (ForceOptions, PreviewForceScope) {
        let Some(force) = self.scene.force(self.wind) else {
            return (
                ForceOptions {
                    active: false,
                    field: ForceField::Wind {
                        direction: [1.0, 0.0, 0.0],
                        strength: 0.0,
                    },
                },
                PreviewForceScope::None,
            );
        };
        let scope = match self.scene.force_targets(self.wind) {
            None => PreviewForceScope::Everywhere,
            Some(targets) if targets.contains(&self.emitter) => PreviewForceScope::Emitter,
            Some(_) => PreviewForceScope::None,
        };
        (force.options(), scope)
    }

    /// 原子更新试炼力场的类型、参数和目标，保留稳定对象标识。
    pub fn configure_preview_force(
        &mut self,
        options: ForceOptions,
        scope: PreviewForceScope,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            scope != PreviewForceScope::Emitter
                || self
                    .scene
                    .emitter_preview(self.emitter)
                    .is_some_and(|emitter| !emitter.burst_mode),
            "选定范围需要持续发射器"
        );
        if self.preview_force() == (options, scope) && self.scene.force(self.wind).is_some() {
            return Ok(());
        }
        let targets = if scope == PreviewForceScope::Everywhere {
            None
        } else {
            let mut targets = self
                .scene
                .force_targets(self.wind)
                .unwrap_or_default()
                .to_vec();
            targets.retain(|target| *target != self.emitter);
            if scope == PreviewForceScope::Emitter {
                targets.push(self.emitter);
            }
            Some(targets)
        };
        self.scene.configure_force(self.wind, options, targets)?;
        self.preview_notice = None;
        self.preview_changed();
        Ok(())
    }

    fn emitter_active(&self) -> bool {
        self.scene
            .emitter(self.emitter)
            .is_some_and(|emitter| emitter.options().active)
    }

    fn wind_strength(&self) -> f32 {
        let Some(wind) = self.scene.force(self.wind).map(Force::options) else {
            return 0.0;
        };
        if let ForceField::Wind {
            direction,
            strength,
        } = wind.field
        {
            direction[0] * strength
        } else {
            0.0
        }
    }

    /// 设置临时预览的横风强度。
    pub fn set_preview_wind(&mut self, signed_strength: f32) {
        if !signed_strength.is_finite() {
            return;
        }
        let signed_strength = signed_strength.clamp(-1.0, 1.0);
        self.refresh_status = true;
        let Some(force) = self.scene.force_mut(self.wind) else {
            return;
        };
        let wind = ForceOptions {
            active: force.options().active,
            field: ForceField::Wind {
                direction: [if signed_strength < 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0],
                strength: signed_strength.abs(),
            },
        };
        force.configure(wind).expect("滑块已限制横风范围");
    }
    fn action(&mut self, action: &UiAction) {
        if let Some(viewport) = ImageViewportAction::from_ui(action, self.controls.viewport) {
            self.camera.navigate(viewport.intent());
        }
        if action.kind == UiActionKind::Activated {
            match self.ui.command_for(action.source) {
                Some("play") => {
                    self.playback.pause_or_play(!self.playback.playing);
                    self.refresh_status = true;
                }
                Some("step") => {
                    self.playback.pause_or_play(false);
                    if self.playback.request.is_none() {
                        self.playback.request = Some(Turn::Step);
                    }
                    self.refresh_status = true;
                }
                Some("reset") => {
                    self.playback.request = Some(Turn::Reset);
                    self.timing = Timing::default();
                }
                Some("emitter") if self.preview_emitter().burst_mode => {
                    self.trigger_preview_burst();
                }
                Some("emitter") => {
                    let Some(emitter) = self.scene.emitter_mut(self.emitter) else {
                        return;
                    };
                    if emitter.options().active {
                        emitter.stop();
                    } else {
                        emitter.start();
                    }
                    self.refresh_status = true;
                }
                Some("camera") => self.camera = self.initial_camera,
                _ => {}
            }
        }
        match &action.value {
            UiActionValue::Number(value)
                if Some(action.source) == self.controls.wind && value.is_finite() =>
            {
                self.set_preview_wind(*value as f32);
            }
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } if action.source == self.controls.view => {
                self.view = match value.as_str() {
                    "flame" => 1,
                    "smoke" => 2,
                    "heat" => 3,
                    "bricks" => 4,
                    _ => 0,
                };
            }
            _ => {}
        }
    }

    fn sync_ui(&mut self) {
        let play = if self.playback.playing {
            "暂停"
        } else {
            "播放"
        };
        let emitter = if self.preview_emitter().burst_mode {
            "触发爆发"
        } else if self.emitter_active() {
            "熄火"
        } else {
            "点火"
        };
        let play_icon = if self.playback.playing {
            "cell/actions/pause"
        } else {
            "cell/actions/play"
        };
        let play_id = self.controls.play;
        for (id, text) in [(play_id, play), (self.controls.emitter, emitter)] {
            let scene = self.ui.runtime_mut().scene_mut();
            let icon_only = |button: &Button| {
                id == play_id && button.label().is_empty() && button.icon_ref().is_some()
            };
            let unchanged = scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .is_some_and(|button| {
                        if icon_only(button) {
                            button
                                .icon_ref()
                                .is_some_and(|icon| icon.as_str() == play_icon)
                        } else {
                            button.label() == text
                        }
                    })
            }) == Some(true);
            if !unchanged {
                scene.with_widget_mut_preserving_structure(id, |widget| {
                    if let Some(button) = widget.as_any_mut().downcast_mut::<Button>() {
                        if icon_only(button) {
                            button.set_icon_ref(Some(
                                eui::IconRef::parse(play_icon).expect("播放图标"),
                            ));
                            button.set_semantics_label(Some(text.into()));
                        } else {
                            button.set_label(text);
                        }
                    }
                });
            }
        }
        let status = self
            .errors
            .current()
            .map(str::to_owned)
            .or_else(|| self.preview_notice.clone())
            .unwrap_or_else(|| {
                let state = if self.playback.playing {
                    "播放中"
                } else {
                    "已暂停"
                };
                let phase = self
                    .recipe
                    .script
                    .as_ref()
                    .and_then(|script| script.status(self.playback.tick))
                    .map_or_else(String::new, |label| format!("  ·  {label}"));
                format!(
                    "{state}{phase}  ·  {:.2} s  ·  第 {} 步",
                    self.playback.tick as f64 * DT.as_secs_f64(),
                    self.playback.tick
                )
            });
        self.ui
            .view_model_mut()
            .insert("status".into(), UiValue::Text(status));
        let wind = format!("{:+.2}", self.wind_strength());
        self.ui
            .view_model_mut()
            .insert("wind".into(), UiValue::Text(wind));
        let timing = if self.playback.playing && self.focused {
            self.timing.label.clone()
        } else {
            String::new()
        };
        self.ui
            .view_model_mut()
            .insert("timing".into(), UiValue::Text(timing));
        let backend = if self.sparse.is_some() {
            "GPU 稀疏体积"
        } else {
            "GPU 稠密体积"
        };
        self.ui
            .view_model_mut()
            .insert("backend".into(), UiValue::Text(backend.into()));
        let wind = f64::from(self.wind_strength());
        self.ui
            .view_model_mut()
            .insert("wind_value".into(), UiValue::Number(wind));
        self.ui.apply_bindings();
        self.refresh_status = false;
    }

    fn plan_turn(&mut self) -> (Option<Turn>, f32) {
        let turn = self.playback.plan(Instant::now());
        let light = match turn {
            Some(Turn::Reset) => 0.0,
            Some(Turn::Step) if self.emitter_active() => (self.light + 0.15).min(1.0),
            Some(Turn::Step) => self.light * 0.89,
            None => self.light,
        };
        (turn, light)
    }

    fn encode(&mut self, frame: &mut UiGpuFrame<'_>) -> Result<(), String> {
        let Some((image, size)) = self
            .runtime()
            .scene()
            .with_widget(self.controls.viewport, |widget| {
                let view = widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .expect("fire viewport");
                (view.image_id(), widget.bounds().size())
            })
            .filter(|(_, size)| size.x > 0.0 && size.y > 0.0)
        else {
            // 稀疏求解跟随宿主呈现回执，已有后端可在视口暂不可用时继续推进。
            // 稠密回退通过视口编码推进，所以仍须等视口恢复。
            if self
                .sparse
                .as_ref()
                .is_some_and(|gpu| Arc::ptr_eq(&gpu.device, &frame.context.shared_device()))
            {
                let (turn, light) = self.plan_turn();
                self.encoded_turn = turn.map(|turn| (turn, light));
            }
            return Ok(());
        };
        // 高分屏限制渲染像素数，并保留视口宽高比。
        let [max_width, max_height] = if self.sparse.is_some() && self.view != 0 {
            [
                self.preview_limit[0].min(560),
                self.preview_limit[1].min(400),
            ]
        } else if self.stage_assets.is_some() && self.preset_recipe == PresetRecipe::Campfire {
            // 给营火长时间运行及连续属性编辑预留 GPU 帧预算。
            [
                self.preview_limit[0].min(600),
                self.preview_limit[1].min(430),
            ]
        } else {
            self.preview_resolution.unwrap_or(self.preview_limit)
        }
        .map(|size| size as f32);
        let scale = frame
            .scale_factor
            .min((max_width / size.x).min(max_height / size.y));
        let size_px = (
            (size.x * scale).ceil() as u32,
            (size.y * scale).ceil() as u32,
        );
        let target = match frame.images.get(image) {
            Some(target) if target.size() == size_px => target.clone(),
            _ => frame
                .images
                .create_target(image, size_px.0, size_px.1, TARGET_FORMAT)
                .map_err(|error| format!("视口初始化失败 · {error}"))?,
        };
        target
            .pin_frame(frame.pins)
            .map_err(|error| format!("视口预算不足 · {error}"))?;
        frame
            .resources
            .reserve_dynamic_upload(size_of::<Uniform>() as u64)
            .map_err(|error| format!("帧上传延期 · {error}"))?;

        let device = frame.context.shared_device();
        let active_device = self
            .sparse
            .as_ref()
            .map(|gpu| &gpu.device)
            .or_else(|| self.gpu.as_ref().map(|gpu| &gpu.device));
        if active_device.is_none_or(|active| !Arc::ptr_eq(active, &device)) {
            if active_device.is_some() {
                self.playback.request = Some(Turn::Reset);
            }
            self.gpu = None;
            self.sparse = if sparse_demo::SparseDemo::supported(&device) {
                Some(
                    sparse_demo::SparseDemo::new(device.clone(), frame.context.queue())
                        .map_err(|error| format!("稀疏营火初始化失败 · {error}"))?,
                )
            } else {
                None
            };
            if self.sparse.is_none() {
                self.gpu = Some(FireGpu::new(device, frame.context.queue()));
            }
            self.refresh_status = true;
        }
        let (turn, light) = self.plan_turn();
        let tick = match turn {
            Some(Turn::Reset) => 0,
            Some(Turn::Step) => self.playback.tick + 1,
            None => self.playback.tick,
        };
        let time = tick as f32 * DT.as_secs_f32();
        let [eye, forward, right, up] = self.camera.pose();
        let lens = self.preview_lens();
        let uniform = Uniform {
            eye,
            forward,
            right,
            up,
            optics: [
                lens * size.x / size.y,
                lens,
                if self.view == 4 {
                    0.0
                } else {
                    self.view as f32
                },
                light * (0.91 + 0.09 * (time * 17.).sin()),
            ],
            simulation: [
                time,
                DT.as_secs_f32(),
                f32::from(u8::from(self.emitter_active())),
                self.wind_strength(),
            ],
            control: [
                u32::from(turn == Some(Turn::Reset)),
                size_px.0,
                size_px.1,
                0,
            ],
            stage_light: [0.0; 4],
        };
        if let Some(sparse) = &mut self.sparse {
            self.scene.show_bricks(self.show_bricks || self.view == 4);
            let debug = match self.view {
                1 => DebugField::Lifetime,
                2 => DebugField::Smoke,
                3 => DebugField::Heat,
                _ => DebugField::Beauty,
            };
            sparse
                .encode(
                    &mut self.scene,
                    frame.encoder,
                    target.view(),
                    uniform,
                    debug,
                    &self.recipe,
                    self.stage_assets,
                    &self.emitter_wireframe,
                )
                .map_err(|error| format!("稀疏营火渲染失败 · {error}"))?;
        } else {
            if self.stage_assets.is_some() || self.preset_recipe != PresetRecipe::Campfire {
                return Err("此预设需要稀疏 GPU 后端".into());
            }
            self.gpu.as_ref().expect("已初始化稠密营火").encode(
                frame.encoder,
                frame.context.queue(),
                target.view(),
                &uniform,
                turn.is_some(),
            );
        }
        self.encoded_turn = turn.map(|turn| (turn, light));
        Ok(())
    }
}

fn campfire() -> (FireSimulation, ObjectId, ObjectId) {
    let mut scene = FireSimulation::new(
        SimulationGrid {
            voxel_size: 0.08,
            // 保持体素间距，让砖块边界更紧贴烟羽，减少空体素求解。
            brick_size: engine::pool_layout::BrickSize::Eight,
            ..Default::default()
        },
        SimulationOptions {
            grid: crate::library::options::GridOptions {
                max_voxels: sparse_demo::BRICK_SLOTS * 8_u32.pow(3),
                ..SimulationOptions::default().grid
            },
            ..Default::default()
        },
    )
    .expect("试炼场景配置有效");
    let emitter = scene
        .add_emitter(
            EmitterOptions {
                radius: 0.58,
                ..EmitterOptions::preset(EmitterKind::Fire)
            },
            RigidTransform::translation([0.0, 0.34, 0.0]).expect("营火发射位置有效"),
        )
        .expect("营火发射器配置有效");
    let wind = scene
        .add_force(
            ForceOptions {
                active: true,
                field: ForceField::Wind {
                    direction: [1.0, 0.0, 0.0],
                    strength: 0.16,
                },
            },
            None,
        )
        .expect("营火横风配置有效");
    (scene, emitter, wind)
}

impl EuiApplication for FireLab {
    fn gpu_requirements() -> eui_winit::GpuRequirements {
        eui_winit::GpuRequirements {
            preferred_compute_storage_buffers: 8,
            ..Default::default()
        }
    }

    fn optional_gpu_features() -> wgpu::Features {
        let timing = if gpu_timing::requested() {
            gpu_timing::GpuTiming::FEATURES
        } else {
            wgpu::Features::empty()
        };
        sparse_demo::OPTIONAL_FEATURES | timing
    }

    fn init() -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("register fire controls");
        let ui = DeclarativeUi::new_with_theme(
            include_str!("../ui/lab.eui.xml"),
            include_str!("../ui/lab.eui.css"),
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("Cell dark theme"),
            FontAtlas::default(),
        )
        .expect("build fire trial UI");
        Self::with_ui(ui, [720, 512])
    }

    fn runtime(&self) -> &UiRuntime {
        self.ui.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.ui.runtime_mut()
    }

    fn update(&mut self, input: &UiInputFrame, size: Vec2) -> UiFrame {
        if let Some(focused) = input.window_focused()
            && self.focused != focused
        {
            self.focused = focused;
            self.timing = Timing::default();
            self.refresh_status = true;
        }
        if self.refresh_status {
            self.sync_ui();
        }
        self.runtime_mut().update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        for action in &frame.actions {
            self.action(action);
        }
        let changed = self.refresh_status;
        let mesh = if changed {
            self.sync_ui();
            self.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, frame.mesh_changed || changed)
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        self.encoded_turn = None;
        let error = self.with_numeric_preview(|lab| lab.encode(frame)).err();
        self.refresh_status |= PreviewErrors::update(&mut self.errors.encode, error);
    }

    fn observe_host_frame(&mut self, stats: HostFrameStats) {
        let encoded = self.encoded_turn.take();
        let result = self.with_numeric_preview(|lab| match &mut lab.sparse {
            Some(sparse) => sparse.submitted(
                &mut lab.scene,
                encoded.map(|(turn, _)| turn),
                &mut lab.recipe,
            ),
            None => Ok(encoded.is_some()),
        });
        let failed = result.is_err();
        self.refresh_status |= self.errors.observe_simulation(result);
        if failed {
            return;
        }
        if let Some((turn, light)) = encoded {
            if let Some(gpu) = &mut self.gpu {
                gpu.submitted();
            }
            self.playback.submitted(turn);
            self.light = light;
            self.refresh_status |= turn == Turn::Reset
                || !self.playback.playing
                || self.playback.tick.is_multiple_of(30);
        }
        self.refresh_status |= self.timing.observe(
            self.playback.tick,
            self.playback.playing && self.focused,
            stats,
            self.preset_recipe,
            self.numeric_preview.is_some(),
        );
    }

    fn frame_policy(&self) -> FramePolicy {
        if self.playback.playing {
            FramePolicy::Max
        } else {
            FramePolicy::Dirty
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.playback.playing || self.playback.request.is_some() || self.refresh_status
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn repeated_simulation_error_survives_successful_viewport_encodes() {
        let mut errors = PreviewErrors::default();
        let simulation_error = "稀疏仿真推进失败 · 驱动繁忙";
        assert!(errors.observe_simulation(Err(anyhow::anyhow!("驱动繁忙"))));
        for _ in 0..3 {
            assert!(!PreviewErrors::update(&mut errors.encode, None));
            assert!(!errors.observe_simulation(Ok(false)));
            assert!(!errors.observe_simulation(Err(anyhow::anyhow!("驱动繁忙"))));
            assert_eq!(errors.current(), Some(simulation_error));
        }
        assert!(PreviewErrors::update(
            &mut errors.encode,
            Some("视口失败".into())
        ));
        assert_eq!(errors.current(), Some("视口失败"));
        assert!(PreviewErrors::update(&mut errors.encode, None));
        assert_eq!(errors.current(), Some(simulation_error));
        assert!(errors.observe_simulation(Ok(true)));
        assert_eq!(errors.current(), None);
    }

    #[test]
    fn rejected_frame_does_not_advance_the_clock() {
        let now = Instant::now();
        let mut playback = Playback::default();
        assert_eq!(playback.plan(now), None);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        assert_eq!(playback.tick, 0);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        playback.submitted(Turn::Step);
        assert_eq!(playback.tick, 1);
        assert_eq!(playback.plan(now + DT), None);
    }

    #[test]
    fn paused_playback_advances_only_on_a_submitted_single_step() {
        let now = Instant::now();
        let mut playback = Playback::default();
        playback.pause_or_play(false);
        assert_eq!(playback.plan(now), None);
        playback.request = Some(Turn::Step);
        assert_eq!(playback.plan(now + DT), Some(Turn::Step));
        playback.submitted(Turn::Step);
        assert_eq!(playback.tick, 1);
        assert_eq!(playback.plan(now + 60 * DT), None);
        playback.request = Some(Turn::Reset);
        assert_eq!(playback.plan(now + 61 * DT), Some(Turn::Reset));
        playback.submitted(Turn::Reset);
        assert_eq!(playback.tick, 0);
        assert_eq!(playback.plan(now + 62 * DT), None);
    }

    #[test]
    fn eui_layout_exposes_the_fire_viewport_and_controls() {
        let mut lab = FireLab::init();
        let size = Vec2::new(710.0, 420.0);
        let frame = lab.update(&UiInputFrame::default(), size);
        lab.process_frame(frame, size);
        let scene = lab.runtime().scene();
        assert!(
            scene
                .with_widget(lab.controls.viewport, |widget| {
                    let bounds = widget.bounds().size();
                    widget.as_any().is::<ImageViewport>() && bounds.x >= 485.0 && bounds.y >= 310.0
                })
                .unwrap()
        );
        assert_eq!(
            scene
                .with_widget(lab.controls.play, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Button>()
                        .unwrap()
                        .label()
                        .to_owned()
                })
                .as_deref(),
            Some("暂停")
        );
    }
}
