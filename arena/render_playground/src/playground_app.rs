use std::{env, fmt, path::PathBuf, sync::Arc, time::Instant};

use crate::skybox_presets::{
    estimate_horizon_pitch_degrees, procedural_cubemap, procedural_hdr_equirect,
};
use animation::io::gltf::load_skins_from_file;
use animation::skeletal::SkeletalAnimator;
use eui::{
    Button, Label, Panel, SharedFontAtlas, SharedUiMesh, Slider, UiActionKind, UiActionValue,
    UiFrame, UiRuntime, WidgetId,
};
use input::{InputFrame, InputManager};
use log::{error, info, warn};
use math::{Point3, Vec2, Vec3};
use render::core::context::RenderContext;
use render::playground::{
    CameraUniformRaw, ModelBounds, PlaygroundRenderer, RenderMode, SkyboxMeshMode, SkyboxMode,
    SkyboxProjectionSettings,
};
use render::scene::Scene;
use render::scene::camera::{CameraKind, CameraUniform as SceneCameraUniform};
use render::{
    ActivityTransition, CameraController, FrameScheduler, FreeFlyController, OrbitController,
    SurfaceErrorAction, surface_error_action,
};
use wgpu::{CreateSurfaceError, RequestDeviceError, SurfaceConfiguration};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorIcon as WinitCursorIcon, Window, WindowAttributes};

const ORBIT_LOOK_SENSITIVITY: f32 = 1.2;
const ORBIT_ZOOM_SPEED: f32 = 4.0;
const ORBIT_DEFAULT_DISTANCE: f32 = 6.0;

const FREEFLY_MOVE_SPEED: f32 = 5.0;
const FREEFLY_LOOK_SENSITIVITY: f32 = 1.5;

const UI_PANEL_PADDING: f32 = 0.0;
const UI_PANEL_SPACING: f32 = 12.0;
const INPUT_CONFIG_FILE: &str = "input.ron";

pub(crate) struct PlaygroundApp<'a> {
    window: Option<Arc<Window>>,
    context: Option<RenderContext<'a>>,
    surface_config: Option<SurfaceConfiguration>,
    scene: Scene,
    input: InputManager,
    orbit_controller: OrbitController,
    freefly_controller: FreeFlyController,
    controller_mode: ControllerMode,
    render_mode: RenderMode,
    current_model: ModelSelection,
    skybox_selection: SkyboxSelection,
    model_focus: Option<(Point3, f32)>,
    ui: PlaygroundUi,
    current_cursor_icon: Option<eui::CursorIcon>,
    last_frame: Instant,
    scheduler: FrameScheduler,
    renderer: Option<PlaygroundRenderer>,
    skin_players: Vec<SkinAnimationPlayer>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ControllerMode {
    Orbit,
    FreeFly,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ModelSelection {
    Chair,
    Cube,
    Table,
    TwistDance,
}

impl ModelSelection {
    fn next(self) -> Self {
        match self {
            Self::Chair => Self::Cube,
            Self::Cube => Self::Table,
            Self::Table => Self::TwistDance,
            Self::TwistDance => Self::Chair,
        }
    }

    fn asset_path(self) -> &'static str {
        match self {
            Self::Chair => "assets/chair/chair.glb",
            Self::Cube => "assets/cube/cube.glb",
            Self::Table => "assets/table/coffee_table_round.glb",
            Self::TwistDance => "assets/animation/Twist Dance.glb",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Chair => "中世纪休闲椅",
            Self::Cube => "立方体",
            Self::Table => "咖啡桌",
            Self::TwistDance => "Twist 舞者",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SkyboxSelection {
    None,
    CubemapDemo,
    ProceduralHdr,
    HdrSunset,
    HdrAristeaWreck,
    HdrModernEvening,
}

impl SkyboxSelection {
    fn next(self) -> Self {
        match self {
            Self::None => Self::CubemapDemo,
            Self::CubemapDemo => Self::ProceduralHdr,
            Self::ProceduralHdr => Self::HdrSunset,
            Self::HdrSunset => Self::HdrAristeaWreck,
            Self::HdrAristeaWreck => Self::HdrModernEvening,
            Self::HdrModernEvening => Self::None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::None => "关闭",
            Self::CubemapDemo => "程序化 Cubemap",
            Self::ProceduralHdr => "程序化 HDR",
            Self::HdrSunset => "HDR：Sunset Pure Sky",
            Self::HdrAristeaWreck => "HDR：Aristea Wreck",
            Self::HdrModernEvening => "HDR：Modern Evening",
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SkyboxEnvironmentPreset {
    projection: SkyboxProjectionSettings,
    mesh_mode: SkyboxMeshMode,
    auto_pitch: bool,
}

#[derive(Debug)]
enum InitError {
    CreateSurface(CreateSurfaceError),
    RequestAdapter,
    RequestDevice(RequestDeviceError),
    SurfaceCapabilities(&'static str),
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CreateSurface(err) => write!(f, "无法创建渲染表面: {err}"),
            Self::RequestAdapter => write!(f, "未找到兼容的图形适配器"),
            Self::RequestDevice(err) => write!(f, "创建图形设备失败: {err}"),
            Self::SurfaceCapabilities(reason) => write!(f, "图形表面能力不足: {reason}"),
        }
    }
}

impl std::error::Error for InitError {}

impl<'a> PlaygroundApp<'a> {
    pub fn new() -> Self {
        let controller_mode = ControllerMode::Orbit;
        let render_mode = RenderMode::Lit;
        let current_model = ModelSelection::Chair;
        let skybox_selection = SkyboxSelection::CubemapDemo;
        Self {
            window: None,
            context: None,
            surface_config: None,
            scene: Scene::default(),
            input: Self::create_input_manager(),
            orbit_controller: OrbitController::new(
                ORBIT_LOOK_SENSITIVITY,
                ORBIT_ZOOM_SPEED,
                ORBIT_DEFAULT_DISTANCE,
            ),
            freefly_controller: FreeFlyController::new(
                FREEFLY_MOVE_SPEED,
                FREEFLY_LOOK_SENSITIVITY,
            ),
            controller_mode,
            render_mode,
            current_model,
            skybox_selection,
            model_focus: None,
            ui: PlaygroundUi::new(
                controller_mode,
                render_mode,
                current_model,
                skybox_selection,
            ),
            current_cursor_icon: None,
            last_frame: Instant::now(),
            scheduler: FrameScheduler::default(),
            renderer: None,
            skin_players: Vec::new(),
        }
    }

    fn create_input_manager() -> InputManager {
        let mut manager = InputManager::new();
        let config_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(INPUT_CONFIG_FILE);
        if let Err(err) = manager.load_config_file(&config_path) {
            warn!("加载输入配置失败（{}）：{err}", config_path.display());
        }
        manager
    }

    fn load_model_with_resources(
        renderer: &mut PlaygroundRenderer,
        context: &RenderContext,
        selection: ModelSelection,
    ) -> Result<ModelBounds, ()> {
        let model_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(selection.asset_path());
        match renderer.load_gltf(context.device(), context.queue(), &model_path) {
            Ok(bounds) => Ok(bounds),
            Err(err) => {
                warn!("加载模型失败（{}）：{err}", model_path.display());
                Err(())
            }
        }
    }

    fn load_model(&mut self, selection: ModelSelection) {
        self.skin_players.clear();
        if self.context.is_none() || self.renderer.is_none() {
            self.current_model = selection;
            self.ui.set_model(self.current_model);
            return;
        }

        let load_result = {
            let ctx = self.context.as_ref().unwrap();
            let renderer = self.renderer.as_mut().unwrap();
            Self::load_model_with_resources(renderer, ctx, selection)
        };

        match load_result {
            Ok(bounds) => {
                self.configure_camera_for_bounds(bounds);
                let ctx = self.context.as_ref().unwrap();
                let renderer = self.renderer.as_ref().unwrap();
                self.skin_players = Self::build_skin_players(renderer, ctx.queue(), selection);
            }
            Err(()) => return,
        }
        self.current_model = selection;
        self.ui.set_model(self.current_model);
    }

    fn build_skin_players(
        renderer: &PlaygroundRenderer,
        queue: &wgpu::Queue,
        selection: ModelSelection,
    ) -> Vec<SkinAnimationPlayer> {
        if selection != ModelSelection::TwistDance {
            return Vec::new();
        }

        let model_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(selection.asset_path());
        let skins = match load_skins_from_file(&model_path) {
            Ok(skins) => skins,
            Err(err) => {
                warn!("加载骨骼动画失败（{}）：{err}", model_path.display());
                return Vec::new();
            }
        };

        let mut players = Vec::new();
        let skin_infos = renderer.skin_infos();
        for skin in skins {
            let Some(info) = skin_infos.iter().find(|info| info.gltf_index == skin.index) else {
                continue;
            };

            let Some(clip) = skin.animations.first().cloned() else {
                continue;
            };

            let mut animator = SkeletalAnimator::new(skin.skeleton.clone(), clip);
            animator.set_time(0.0);
            if renderer.write_skin_matrices(queue, info.gltf_index, animator.matrices()) {
                players.push(SkinAnimationPlayer {
                    skin_index: info.gltf_index,
                    animator,
                });
            }
        }

        players
    }

    fn apply_render_mode(&mut self) {
        if let (Some(ctx), Some(renderer)) = (self.context.as_ref(), self.renderer.as_mut()) {
            let applied = renderer.set_render_mode(ctx.queue(), self.render_mode);
            if applied != self.render_mode {
                self.render_mode = applied;
                self.ui.set_render_mode(self.render_mode);
            }
        } else {
            self.ui.set_render_mode(self.render_mode);
        }
    }

    fn init_rendering(&mut self, window: Arc<Window>) -> Result<(), InitError> {
        let instance = Arc::new(wgpu::Instance::default());
        let surface = instance
            .create_surface(window.clone())
            .map_err(InitError::CreateSurface)?;
        info!("wgpu surface created");

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .map_err(|_| InitError::RequestAdapter)?;

        let required_features = if adapter
            .features()
            .contains(wgpu::Features::POLYGON_MODE_LINE)
        {
            wgpu::Features::POLYGON_MODE_LINE
        } else {
            warn!("当前适配器不支持线框渲染模式，将自动退回白模显示");
            wgpu::Features::empty()
        };
        let device_descriptor = wgpu::DeviceDescriptor {
            label: Some("render_playground.device"),
            required_features,
            ..wgpu::DeviceDescriptor::default()
        };

        let (device, queue) = pollster::block_on(adapter.request_device(&device_descriptor))
            .map_err(InitError::RequestDevice)?;
        info!("wgpu device created");

        let device = Arc::new(device);
        let queue = Arc::new(queue);

        let size = window.inner_size();
        let surface_caps = surface.get_capabilities(&adapter);
        let format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| surface_caps.formats.first().copied())
            .ok_or(InitError::SurfaceCapabilities("缺少可用的颜色格式"))?;
        let present_mode = surface_caps
            .present_modes
            .iter()
            .copied()
            .find(|mode| *mode == wgpu::PresentMode::Fifo)
            .or_else(|| surface_caps.present_modes.first().copied())
            .ok_or(InitError::SurfaceCapabilities("缺少可用的呈现模式"))?;
        let alpha_mode = surface_caps
            .alpha_modes
            .first()
            .copied()
            .ok_or(InitError::SurfaceCapabilities("缺少可用的透明度模式"))?;

        let config = SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };

        let mut context =
            RenderContext::new(instance, device, queue, Some(surface), Some(config.clone()));
        context.configure_surface(config.clone());
        info!(
            "surface configured: {}x{} {:?}",
            config.width, config.height, config.format
        );

        let surface_format = config.format;
        let enviro_dome_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/skybox/EnviroDome.glb");
        let mut renderer = PlaygroundRenderer::new(
            context.device(),
            context.queue(),
            surface_format,
            config.width,
            config.height,
            self.ui.font_atlas(),
            self.ui.image_atlas(),
            Some(enviro_dome_path.as_path()),
        );
        renderer.resize(
            context.device(),
            context.queue(),
            config.width,
            config.height,
        );

        let mut loaded_bounds =
            Self::load_model_with_resources(&mut renderer, &context, self.current_model).ok();

        if loaded_bounds.is_none()
            && self.current_model != ModelSelection::Cube
            && let Ok(bounds) =
                Self::load_model_with_resources(&mut renderer, &context, ModelSelection::Cube)
        {
            self.current_model = ModelSelection::Cube;
            loaded_bounds = Some(bounds);
        }

        if let Some(bounds) = loaded_bounds {
            self.configure_camera_for_bounds(bounds);
        }

        self.context = Some(context);
        self.surface_config = Some(config);
        if let Some(config) = self.surface_config.as_ref()
            && let CameraKind::Perspective(camera) = &mut self.scene.camera
        {
            camera.aspect = config.width as f32 / config.height as f32;
        }
        self.renderer = Some(renderer);
        self.apply_render_mode();
        self.apply_skybox_selection();
        self.ui.set_model(self.current_model);
        self.window = Some(window);
        info!("rendering initialized");
        Ok(())
    }

    fn handle_resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if let (Some(ctx), Some(config), Some(renderer)) = (
            self.context.as_mut(),
            self.surface_config.as_mut(),
            self.renderer.as_mut(),
        ) {
            config.width = width;
            config.height = height;
            ctx.configure_surface(config.clone());
            if let CameraKind::Perspective(camera) = &mut self.scene.camera {
                camera.aspect = width as f32 / height as f32;
            }
            renderer.resize(ctx.device(), ctx.queue(), width, height);
        }
    }

    fn toggle_controller(&mut self) {
        match self.controller_mode {
            ControllerMode::Orbit => {
                if let CameraKind::Perspective(camera) = &self.scene.camera {
                    self.freefly_controller.sync_from_camera(camera);
                }
                self.controller_mode = ControllerMode::FreeFly;
            }
            ControllerMode::FreeFly => {
                if let CameraKind::Perspective(camera) = &mut self.scene.camera {
                    if let Some((center, default_distance)) = self.model_focus {
                        let mut offset = camera.position - center;
                        let mut distance = offset.length();
                        if distance <= 1.0e-3 {
                            distance = default_distance;
                            offset = Vec3::new(distance * 0.6, distance * 0.4, distance * 0.8);
                            camera.position = center + offset;
                        }
                        camera.target = center;
                        camera.up = Vec3::Y;
                        self.orbit_controller.focus(center, distance);
                    }
                    self.orbit_controller.sync_from_camera(camera);
                }
                self.controller_mode = ControllerMode::Orbit;
            }
        }
        self.ui.set_mode(self.controller_mode);
    }

    fn cycle_render_mode(&mut self) {
        self.render_mode = self.render_mode.next();
        self.ui.set_render_mode(self.render_mode);
        self.apply_render_mode();
    }

    fn cycle_model(&mut self) {
        let next = self.current_model.next();
        self.load_model(next);
    }

    fn cycle_skybox(&mut self) {
        self.skybox_selection = self.skybox_selection.next();
        self.apply_skybox_selection();
    }

    fn apply_skybox_selection(&mut self) {
        let mut label: Option<String> = None;
        if let (Some(context), Some(renderer)) = (self.context.as_ref(), self.renderer.as_mut()) {
            let mut label_override: Option<String> = None;
            let mut load_failed = false;
            let mut loaded_asset_path: Option<PathBuf> = None;
            let mut preset_target = self.skybox_selection;
            match self.skybox_selection {
                SkyboxSelection::None => {
                    renderer.skybox_mut().clear();
                    renderer.set_skybox_mode(SkyboxMode::None);
                }
                SkyboxSelection::CubemapDemo => {
                    let faces = procedural_cubemap(256);
                    let face_refs = [
                        faces[0].as_slice(),
                        faces[1].as_slice(),
                        faces[2].as_slice(),
                        faces[3].as_slice(),
                        faces[4].as_slice(),
                        faces[5].as_slice(),
                    ];
                    match renderer.skybox_mut().load_cubemap_rgba8(
                        context.device(),
                        context.queue(),
                        256,
                        256,
                        face_refs,
                        Some("程序化 Cubemap".to_string()),
                    ) {
                        Ok(()) => {
                            renderer.set_skybox_mode(SkyboxMode::Cubemap);
                        }
                        Err(err) => {
                            load_failed = true;
                            warn!("生成 Cubemap 天空盒失败：{err}");
                            renderer.skybox_mut().clear();
                            renderer.set_skybox_mode(SkyboxMode::None);
                        }
                    }
                }
                SkyboxSelection::ProceduralHdr => {
                    if Self::load_procedural_hdr(renderer, context) {
                        label_override = Some("程序化 HDR 全景".to_string());
                    } else {
                        renderer.skybox_mut().clear();
                        renderer.set_skybox_mode(SkyboxMode::None);
                        load_failed = true;
                    }
                }
                SkyboxSelection::HdrSunset => {
                    if let Some(path) =
                        Self::load_hdr_asset(renderer, context, "sunset_puresky_1k.hdr")
                    {
                        label_override = Some("HDR：Sunset Pure Sky".to_string());
                        loaded_asset_path = Some(path);
                    } else if Self::load_procedural_hdr(renderer, context) {
                        label_override = Some("程序化 HDR 全景".to_string());
                        preset_target = SkyboxSelection::ProceduralHdr;
                    } else {
                        renderer.skybox_mut().clear();
                        renderer.set_skybox_mode(SkyboxMode::None);
                        load_failed = true;
                    }
                }
                SkyboxSelection::HdrAristeaWreck => {
                    if let Some(path) =
                        Self::load_hdr_asset(renderer, context, "aristea_wreck_puresky_1k.hdr")
                    {
                        label_override = Some("HDR：Aristea Wreck".to_string());
                        loaded_asset_path = Some(path);
                    } else if Self::load_procedural_hdr(renderer, context) {
                        label_override = Some("程序化 HDR 全景".to_string());
                        preset_target = SkyboxSelection::ProceduralHdr;
                    } else {
                        renderer.skybox_mut().clear();
                        renderer.set_skybox_mode(SkyboxMode::None);
                        load_failed = true;
                    }
                }
                SkyboxSelection::HdrModernEvening => {
                    if let Some(path) =
                        Self::load_hdr_asset(renderer, context, "modern_evening_street_1k.hdr")
                    {
                        label_override = Some("HDR：Modern Evening Street".to_string());
                        loaded_asset_path = Some(path);
                    } else if Self::load_procedural_hdr(renderer, context) {
                        label_override = Some("程序化 HDR 全景".to_string());
                        preset_target = SkyboxSelection::ProceduralHdr;
                    } else {
                        renderer.skybox_mut().clear();
                        renderer.set_skybox_mode(SkyboxMode::None);
                        load_failed = true;
                    }
                }
            }

            if !load_failed && let Some(preset) = Self::skybox_environment_preset(preset_target) {
                let mut settings = preset.projection;
                if preset.auto_pitch
                    && let Some(path) = loaded_asset_path.as_ref()
                    && let Some(pitch) = estimate_horizon_pitch_degrees(path)
                {
                    settings.rotation.x += pitch;
                }
                renderer.skybox_mut().set_mesh_mode(preset.mesh_mode);
                renderer
                    .skybox_mut()
                    .set_projection_settings(context.queue(), settings);
            }

            let mode = renderer.skybox_mode();
            label = match mode {
                SkyboxMode::Cubemap => renderer.skybox().cubemap_label().map(|s| s.to_string()),
                SkyboxMode::Equirectangular => {
                    renderer.skybox().equirect_label().map(|s| s.to_string())
                }
                SkyboxMode::None => None,
            };

            if let Some(custom) = label_override {
                label = Some(custom);
            }

            if load_failed {
                label = Some("加载失败".to_string());
            }

            let snapshot = renderer.skybox().projection_settings();
            self.ui
                .set_projection_controls(snapshot.projection_center, snapshot.dome_radius);
        }

        self.ui.set_skybox(self.skybox_selection, label.as_deref());
    }

    fn apply_cursor_icon(&mut self, icon: Option<eui::CursorIcon>) {
        if self.current_cursor_icon == icon {
            return;
        }
        self.current_cursor_icon = icon;
        if let Some(window) = self.window.as_ref() {
            let mapped = icon
                .map(map_cursor_icon)
                .unwrap_or(WinitCursorIcon::Default);
            window.set_cursor(mapped);
        }
    }

    fn configure_camera_for_bounds(&mut self, bounds: ModelBounds) {
        let center = Point3::new(bounds.center[0], bounds.center[1], bounds.center[2]);
        let radius = bounds.radius.max(0.5);
        let distance = radius * 2.5;

        self.model_focus = Some((center, distance));

        if let CameraKind::Perspective(camera) = &mut self.scene.camera {
            let offset = Vec3::new(distance * 0.6, distance * 0.4, distance * 0.8);
            camera.position = center + offset;
            camera.target = center;
            camera.up = Vec3::Y;
            camera.near = (radius * 0.05).max(0.01);
            camera.far = (radius * 20.0).max(600.0);
        }

        self.orbit_controller.focus(center, distance);
    }

    fn skybox_environment_preset(selection: SkyboxSelection) -> Option<SkyboxEnvironmentPreset> {
        let mut preset = SkyboxEnvironmentPreset {
            projection: SkyboxProjectionSettings::default(),
            mesh_mode: SkyboxMeshMode::FullSphere,
            auto_pitch: false,
        };

        match selection {
            SkyboxSelection::None => None,
            SkyboxSelection::CubemapDemo => {
                preset.mesh_mode = SkyboxMeshMode::Cube;
                Some(preset)
            }
            SkyboxSelection::ProceduralHdr => Some(preset),
            SkyboxSelection::HdrSunset => {
                preset.mesh_mode = SkyboxMeshMode::FullSphere;
                preset.auto_pitch = true;
                preset.projection.projection_center = Vec3::new(0.0, -0.12, 0.02);
                preset.projection.projection_size = Vec3::new(1.0, 0.94, 1.0);
                preset.projection.dome_radius = 12.0;
                Some(preset)
            }
            SkyboxSelection::HdrAristeaWreck => {
                preset.mesh_mode = SkyboxMeshMode::FullSphere;
                preset.auto_pitch = true;
                preset.projection.projection_center = Vec3::new(0.02, -0.14, -0.04);
                preset.projection.projection_size = Vec3::new(1.0, 0.92, 1.0);
                preset.projection.dome_radius = 13.0;
                Some(preset)
            }
            SkyboxSelection::HdrModernEvening => {
                preset.mesh_mode = SkyboxMeshMode::FullSphere;
                preset.auto_pitch = true;
                preset.projection.projection_center = Vec3::new(0.0, -0.18, 0.12);
                preset.projection.projection_size = Vec3::new(1.0, 0.9, 1.0);
                preset.projection.dome_radius = 12.0;
                Some(preset)
            }
        }
    }

    fn load_hdr_asset(
        renderer: &mut PlaygroundRenderer,
        context: &RenderContext,
        file_name: &str,
    ) -> Option<PathBuf> {
        let asset_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets/skybox")
            .join(file_name);
        match renderer.skybox_mut().load_equirectangular_from_file(
            context.device(),
            context.queue(),
            &asset_path,
        ) {
            Ok(()) => {
                renderer.set_skybox_mode(SkyboxMode::Equirectangular);
                Some(asset_path)
            }
            Err(err) => {
                warn!("加载 HDR 天空盒失败（{}）：{err}", asset_path.display());
                None
            }
        }
    }

    fn load_procedural_hdr(renderer: &mut PlaygroundRenderer, context: &RenderContext) -> bool {
        let data = procedural_hdr_equirect(1024, 512);
        match renderer.skybox_mut().load_equirectangular_rgba32f(
            context.device(),
            context.queue(),
            1024,
            512,
            &data,
            Some("程序化 HDR 全景".to_string()),
        ) {
            Ok(()) => {
                renderer.set_skybox_mode(SkyboxMode::Equirectangular);
                true
            }
            Err(err) => {
                warn!("生成 HDR 天空盒失败：{err}");
                false
            }
        }
    }

    fn camera_position(&self) -> [f32; 4] {
        match &self.scene.camera {
            CameraKind::Perspective(camera) => {
                [camera.position.x, camera.position.y, camera.position.z, 1.0]
            }
            CameraKind::Orthographic(camera) => {
                [camera.position.x, camera.position.y, camera.position.z, 1.0]
            }
            CameraKind::Ui(_) => [0.0, 0.0, 0.0, 1.0],
        }
    }
}

struct SkinAnimationPlayer {
    skin_index: usize,
    animator: SkeletalAnimator,
}

impl<'a> ApplicationHandler for PlaygroundApp<'a> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.scheduler.set_suspended(false) == ActivityTransition::Resumed {
            self.last_frame = Instant::now();
        }
        if self.window.is_some() {
            return;
        }

        info!("event: resumed");
        let window = event_loop
            .create_window(
                WindowAttributes::default()
                    .with_title("Render Playground")
                    .with_inner_size(PhysicalSize::new(1280, 720)),
            )
            .expect("window");
        info!("window created");
        window.request_redraw();
        let window = Arc::new(window);

        match self.init_rendering(window) {
            Ok(()) => {
                self.last_frame = Instant::now();
            }
            Err(err) => {
                error!("初始化渲染失败: {err}");
                eprintln!("初始化渲染失败: {err}");
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: winit::window::WindowId,
        event: WindowEvent,
    ) {
        if let Some(window) = self.window.as_ref()
            && window.id() != window_id
        {
            return;
        }

        if self.scheduler.handle_window_event(&event) == ActivityTransition::Resumed {
            self.last_frame = Instant::now();
        }

        let _ = self.input.handle_window_event(&event);

        match event {
            WindowEvent::CloseRequested => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                self.handle_resize(size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                if !self.scheduler.is_active() {
                    return;
                }
                let now = Instant::now();
                let dt = now.duration_since(self.last_frame).as_secs_f32();
                self.last_frame = now;

                let (width, height) = match self.surface_config.as_ref() {
                    Some(config) => (config.width.max(1) as f32, config.height.max(1) as f32),
                    None => return,
                };
                let screen = Vec2::new(width, height);

                let input_frame = self.input.next_frame();
                let ui_frame = self.ui.run_frame(&input_frame, screen);
                let ui_actions = self.ui.process_events(&ui_frame);
                if ui_actions.toggle_controller {
                    self.toggle_controller();
                }
                if ui_actions.toggle_render_mode {
                    self.cycle_render_mode();
                }
                if ui_actions.cycle_model {
                    self.cycle_model();
                }
                if ui_actions.cycle_skybox {
                    self.cycle_skybox();
                }
                if (ui_actions.projection_center.is_some()
                    || ui_actions.projection_dome_radius.is_some())
                    && let (Some(context), Some(renderer)) =
                        (self.context.as_ref(), self.renderer.as_mut())
                {
                    if let Some(center) = ui_actions.projection_center {
                        renderer
                            .skybox_mut()
                            .set_projection_center(context.queue(), center);
                    }
                    if let Some(dome_radius) = ui_actions.projection_dome_radius {
                        renderer
                            .skybox_mut()
                            .set_dome_radius(context.queue(), dome_radius);
                    }
                }
                let cursor_icon = ui_frame.cursor_icon;
                let ui_mesh = if ui_actions.needs_rerender() {
                    self.ui.render(screen)
                } else {
                    ui_frame.mesh.clone()
                };
                self.apply_cursor_icon(cursor_icon);

                match self.controller_mode {
                    ControllerMode::Orbit => {
                        self.orbit_controller
                            .update(&mut self.scene.camera, &input_frame, dt)
                    }
                    ControllerMode::FreeFly => {
                        self.freefly_controller
                            .update(&mut self.scene.camera, &input_frame, dt)
                    }
                }

                let camera_uniform = SceneCameraUniform::from_camera(&self.scene.camera);
                let camera_position = self.camera_position();

                if let (Some(ctx), Some(renderer)) = (self.context.as_mut(), self.renderer.as_mut())
                {
                    if !self.skin_players.is_empty() {
                        let queue = ctx.queue();
                        for player in &mut self.skin_players {
                            player.animator.advance(dt);
                            let matrices = player.animator.matrices();
                            renderer.write_skin_matrices(queue, player.skin_index, matrices);
                        }
                    }

                    renderer.update_camera(
                        ctx.queue(),
                        &CameraUniformRaw {
                            view_proj: camera_uniform.view_proj,
                            view: camera_uniform.view,
                            view_inverse: camera_uniform.view_inverse,
                            view_proj_inverse: camera_uniform.view_proj_inverse,
                            camera_position,
                        },
                    );
                    renderer.update_ui(ctx.device(), ctx.queue(), ui_mesh.as_ref());

                    if let Some(surface) = ctx.surface() {
                        let device = ctx.device();
                        let queue = ctx.queue();

                        let frame = match surface.get_current_texture() {
                            wgpu::CurrentSurfaceTexture::Success(frame)
                            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                            err => {
                                match surface_error_action(&err) {
                                    SurfaceErrorAction::Reconfigure => {
                                        if let Some(config) = self.surface_config.clone() {
                                            ctx.configure_surface(config);
                                        }
                                    }
                                    SurfaceErrorAction::SkipFrame => {}
                                    SurfaceErrorAction::PauseUntilVisible => {
                                        self.scheduler.set_occluded(true);
                                    }
                                    SurfaceErrorAction::Report => {
                                        error!("surface acquisition failed: {err:?}");
                                    }
                                }
                                return;
                            }
                        };

                        let view = frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default());

                        let mut encoder =
                            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("render_playground.encoder"),
                            });

                        renderer.render(&mut encoder, &view);

                        queue.submit(std::iter::once(encoder.finish()));
                        frame.present();
                    }
                }
            }
            _ => {}
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.scheduler.set_suspended(true);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(window) = self.window.as_ref() {
            self.scheduler.request_redraw_if_due(window);
        }
        event_loop.set_control_flow(self.scheduler.control_flow());
    }
}

struct PlaygroundUi {
    runtime: UiRuntime,
    status_label: WidgetId,
    controller_button: WidgetId,
    render_mode_button: WidgetId,
    model_button: WidgetId,
    skybox_button: WidgetId,
    center_labels: [WidgetId; 3],
    center_sliders: [WidgetId; 3],
    dome_radius_label: WidgetId,
    dome_radius_slider: WidgetId,
    current_mode: ControllerMode,
    current_render_mode: RenderMode,
    current_model: ModelSelection,
    current_skybox: SkyboxSelection,
    current_skybox_label: Option<String>,
    current_center: Vec3,
    current_dome_radius: f32,
}

const AXIS_LABELS: [&str; 3] = ["X", "Y", "Z"];

impl PlaygroundUi {
    fn new(
        initial_mode: ControllerMode,
        initial_render_mode: RenderMode,
        initial_model: ModelSelection,
        initial_skybox: SkyboxSelection,
    ) -> Self {
        let mut panel = Panel::new();
        let style = panel.style_mut();
        style.background = None;
        style.border_color = None;
        style.border_width = 0.0;
        style.shadow = None;
        panel.set_padding(UI_PANEL_PADDING);
        panel.set_spacing(UI_PANEL_SPACING);

        let status_label = panel.push(Label::new(""));
        let controller_button = panel.push(Button::new(""));
        let render_mode_button = panel.push(Button::new(""));
        let model_button = panel.push(Button::new(""));
        let skybox_button = panel.push(Button::new(""));

        panel.push(Label::new("投影中心调节"));
        let center_labels =
            AXIS_LABELS.map(|axis| panel.push(Label::new(format!("中心 {axis}：0.00"))));
        let center_sliders = AXIS_LABELS.map(|_| {
            let mut slider = Slider::new(-2.0, 2.0);
            slider.set_step(Some(0.01));
            slider.style_mut().preferred_size = Vec2::new(240.0, 28.0);
            slider.set_value(0.0);
            panel.push(slider)
        });

        let default_projection = SkyboxProjectionSettings::default();
        panel.push(Label::new("穹顶半径调节"));
        let dome_radius_label = panel.push(Label::new(format!(
            "穹顶半径：{:.0}",
            default_projection.dome_radius
        )));
        let mut dome_radius_slider = Slider::new(1.0, 500.0);
        dome_radius_slider.set_step(Some(1.0));
        dome_radius_slider.style_mut().preferred_size = Vec2::new(240.0, 28.0);
        dome_radius_slider.set_value(default_projection.dome_radius);
        let dome_radius_slider = panel.push(dome_radius_slider);

        let runtime = UiRuntime::new(eui::UiScene::new(panel));
        let mut ui = Self {
            runtime,
            status_label,
            controller_button,
            render_mode_button,
            model_button,
            skybox_button,
            center_labels,
            center_sliders,
            dome_radius_label,
            dome_radius_slider,
            current_mode: initial_mode,
            current_render_mode: initial_render_mode,
            current_model: initial_model,
            current_skybox: initial_skybox,
            current_skybox_label: None,
            current_center: Vec3::ZERO,
            current_dome_radius: default_projection.dome_radius,
        };
        ui.set_mode(initial_mode);
        ui.set_render_mode(initial_render_mode);
        ui.set_model(initial_model);
        ui.set_skybox(initial_skybox, None);
        ui.set_projection_controls(Vec3::ZERO, default_projection.dome_radius);
        ui
    }

    fn font_atlas(&self) -> SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }

    fn run_frame(&mut self, input: &InputFrame, size: Vec2) -> UiFrame {
        self.runtime.update_with_input(size, input.ui())
    }

    fn process_events(&mut self, frame: &UiFrame) -> UiActions {
        let mut actions = UiActions::default();
        for event in &frame.actions {
            if event.kind == UiActionKind::Activated {
                if event.source == self.controller_button {
                    actions.toggle_controller = true;
                } else if event.source == self.render_mode_button {
                    actions.toggle_render_mode = true;
                } else if event.source == self.model_button {
                    actions.cycle_model = true;
                } else if event.source == self.skybox_button {
                    actions.cycle_skybox = true;
                }
                continue;
            }
            if event.kind != UiActionKind::ValueChanged {
                continue;
            }
            let value = match &event.value {
                UiActionValue::Number(value) => Some(*value as f32),
                _ => None,
            };
            if value.is_none() {
                continue;
            }
            let value = value.unwrap();
            if let Some(axis) = self
                .center_sliders
                .iter()
                .position(|slider_id| *slider_id == event.source)
            {
                self.current_center[axis] = value;
                actions.projection_center = Some(self.current_center);
                actions.projection_changed = true;
                self.refresh_projection_label(axis, true);
                continue;
            }
            if event.source == self.dome_radius_slider {
                self.current_dome_radius = value;
                actions.projection_dome_radius = Some(self.current_dome_radius);
                actions.projection_changed = true;
                self.refresh_dome_radius_label();
            }
        }
        actions
    }

    fn render(&mut self, size: Vec2) -> SharedUiMesh {
        self.runtime.render(size)
    }

    fn root_panel(&mut self) -> Option<&mut Panel> {
        self.runtime
            .scene_mut()
            .root_mut()
            .as_any_mut()
            .downcast_mut::<Panel>()
    }

    fn set_mode(&mut self, mode: ControllerMode) {
        let status_label = self.status_label;
        let controller_button = self.controller_button;
        let (status_text, button_text) = match mode {
            ControllerMode::Orbit => ("当前控制器：轨道相机", "切换到自由飞行模式"),
            ControllerMode::FreeFly => ("当前控制器：自由飞行", "切换到轨道模式"),
        };
        self.current_mode = mode;

        if let Some(panel) = self.root_panel() {
            if let Some(widget) = panel.child_mut(status_label)
                && let Some(label) = widget.as_any_mut().downcast_mut::<Label>()
            {
                label.set_text(status_text);
            }

            if let Some(widget) = panel.child_mut(controller_button)
                && let Some(button) = widget.as_any_mut().downcast_mut::<Button>()
            {
                button.set_label(button_text);
            }
        }

        self.update_render_mode_button();
        self.update_model_button();
    }

    fn set_render_mode(&mut self, mode: RenderMode) {
        self.current_render_mode = mode;
        self.update_render_mode_button();
    }

    fn set_model(&mut self, model: ModelSelection) {
        self.current_model = model;
        self.update_model_button();
    }

    fn set_skybox(&mut self, selection: SkyboxSelection, label: Option<&str>) {
        self.current_skybox = selection;
        self.current_skybox_label = label.map(|text| text.to_owned());
        self.update_skybox_button();
    }

    fn set_projection_controls(&mut self, center: Vec3, dome_radius: f32) {
        self.current_center = center;
        self.current_dome_radius = dome_radius;
        self.refresh_all_projection_widgets();
    }

    fn refresh_projection_label(&mut self, axis: usize, _is_center: bool) {
        let value = self.current_center[axis];
        let label_id = self.center_labels[axis];
        if let Some(panel) = self.root_panel() {
            Self::set_label_text(
                panel,
                label_id,
                format!("中心 {}：{value:.2}", AXIS_LABELS[axis]),
            );
        }
    }

    fn refresh_dome_radius_label(&mut self) {
        let dome_radius = self.current_dome_radius;
        let dome_radius_label = self.dome_radius_label;
        if let Some(panel) = self.root_panel() {
            Self::set_label_text(
                panel,
                dome_radius_label,
                format!("穹顶半径：{dome_radius:.0}"),
            );
        }
    }

    fn refresh_all_projection_widgets(&mut self) {
        let centers = self.current_center;
        let dome_radius = self.current_dome_radius;
        let center_labels = self.center_labels;
        let center_sliders = self.center_sliders;
        let dome_radius_label = self.dome_radius_label;
        let dome_radius_slider = self.dome_radius_slider;
        if let Some(panel) = self.root_panel() {
            for (axis, axis_label) in AXIS_LABELS.iter().enumerate() {
                let value = centers[axis];
                Self::set_label_text(
                    panel,
                    center_labels[axis],
                    format!("中心 {}：{value:.2}", axis_label),
                );
                Self::set_slider_value(panel, center_sliders[axis], value);
            }
            Self::set_label_text(
                panel,
                dome_radius_label,
                format!("穹顶半径：{dome_radius:.0}"),
            );
            Self::set_slider_value(panel, dome_radius_slider, dome_radius);
        }
    }

    fn set_label_text(panel: &mut Panel, id: WidgetId, text: String) {
        if let Some(widget) = panel.child_mut(id)
            && let Some(label) = widget.as_any_mut().downcast_mut::<Label>()
        {
            label.set_text(&text);
        }
    }

    fn set_slider_value(panel: &mut Panel, id: WidgetId, value: f32) {
        if let Some(widget) = panel.child_mut(id)
            && let Some(slider) = widget.as_any_mut().downcast_mut::<Slider>()
        {
            slider.set_value(value);
        }
    }

    fn update_render_mode_button(&mut self) {
        let text = match self.current_render_mode {
            RenderMode::Lit => "渲染模式：光照",
            RenderMode::Wireframe => "渲染模式：线框",
            RenderMode::White => "渲染模式：白模",
        };
        let button_id = self.render_mode_button;
        if let Some(panel) = self.root_panel() {
            if let Some(widget) = panel.child_mut(button_id)
                && let Some(button) = widget.as_any_mut().downcast_mut::<Button>()
            {
                button.set_label(text);
            }
        }
    }

    fn update_model_button(&mut self) {
        let text = format!("当前模型：{}", self.current_model.label());
        let button_id = self.model_button;
        if let Some(panel) = self.root_panel() {
            if let Some(widget) = panel.child_mut(button_id)
                && let Some(button) = widget.as_any_mut().downcast_mut::<Button>()
            {
                button.set_label(text);
            }
        }
    }

    fn update_skybox_button(&mut self) {
        let source = self
            .current_skybox_label
            .clone()
            .unwrap_or_else(|| "默认".to_string());
        let skybox_label = self.current_skybox.label();
        let text = format!("天空盒：{skybox_label} ({source})");
        let button_id = self.skybox_button;
        if let Some(panel) = self.root_panel() {
            if let Some(widget) = panel.child_mut(button_id)
                && let Some(button) = widget.as_any_mut().downcast_mut::<Button>()
            {
                button.set_label(text);
            }
        }
    }
}

#[derive(Default)]
struct UiActions {
    toggle_controller: bool,
    toggle_render_mode: bool,
    cycle_model: bool,
    cycle_skybox: bool,
    projection_center: Option<Vec3>,
    projection_dome_radius: Option<f32>,
    projection_changed: bool,
}

impl UiActions {
    fn needs_rerender(&self) -> bool {
        self.toggle_controller
            || self.toggle_render_mode
            || self.cycle_model
            || self.cycle_skybox
            || self.projection_changed
    }
}

fn map_cursor_icon(icon: eui::CursorIcon) -> WinitCursorIcon {
    match icon {
        eui::CursorIcon::Default => WinitCursorIcon::Default,
        eui::CursorIcon::EwResize => WinitCursorIcon::EwResize,
        eui::CursorIcon::NsResize => WinitCursorIcon::NsResize,
        eui::CursorIcon::NeswResize => WinitCursorIcon::NeswResize,
        eui::CursorIcon::NwseResize => WinitCursorIcon::NwseResize,
    }
}
