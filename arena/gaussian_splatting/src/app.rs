//! Read-only model viewer. All settings here are temporary display preferences.
//! The app owns neither an authored scene nor a project/undo/persistence path.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

use eui::{
    DeclarativeUi, FontAtlas, ThemeDefinition, UiAction, UiActionKind, UiActionValue, UiFrame,
    UiRuntime, UiSelectionKey, UiValue, WidgetFactoryRegistry, WidgetId,
};
use eui_components::{ImageViewport, register_declarative_factories};
use eui_winit::{EuiApplication, FrameOutput, UiGpuFrame};
use math::Vec2;

use crate::data::GaussianCloud;
use crate::input_adapter::{LabNavigation, navigation};
use crate::scene::{LabScene, LabSettings, OccluderPlacement};

const LAYOUT_XML: &str = include_str!("../ui/lab.eui.xml");
const LAYOUT_CSS: &str = include_str!("../ui/lab.eui.css");
type LoadReceiver = Receiver<Result<(GaussianCloud, String), String>>;

#[derive(Clone, Copy)]
struct Controls {
    viewport: WidgetId,
    splats: WidgetId,
    meshes: WidgetId,
    mip_filter: WidgetId,
    occluder: WidgetId,
    opacity: WidgetId,
    scale: WidgetId,
}

pub struct GaussianLabApp {
    declarative: DeclarativeUi,
    controls: Controls,
    scene: LabScene,
    loading: Option<LoadReceiver>,
    pending_ui: bool,
    render_error: Option<String>,
}

impl GaussianLabApp {
    fn with_cloud(cloud: GaussianCloud, label: String) -> Self {
        let (scene, startup_error) = match LabScene::new(cloud, label) {
            Ok(scene) => (scene, None),
            Err(error) => (
                LabScene::new(crate::host::fallback_cloud(), "内置校准模型".into())
                    .expect("repository-owned calibration cloud is valid"),
                Some(error),
            ),
        };
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("register Gaussian Lab EUI factories");
        let declarative = DeclarativeUi::new_with_theme(
            LAYOUT_XML,
            LAYOUT_CSS,
            &factories,
            BTreeMap::new(),
            ThemeDefinition::dark().resolve().expect("Cell dark theme"),
            FontAtlas::default(),
        )
        .expect("build Gaussian Lab UI");
        let id = |name| {
            declarative
                .output()
                .id(name)
                .expect("Gaussian Lab control ID")
        };
        let controls = Controls {
            viewport: id("viewport"),
            splats: id("show-splats"),
            meshes: id("show-meshes"),
            mip_filter: id("mip-filter"),
            occluder: id("occluder"),
            opacity: id("opacity"),
            scale: id("splat-scale"),
        };
        let mut app = Self {
            declarative,
            controls,
            scene,
            loading: None,
            pending_ui: true,
            render_error: None,
        };
        app.sync_settings();
        app.sync_metrics();
        app.set_status(match startup_error {
            Some(error) => format!("模型准备未完成：{error} · 正在准备内置校准模型"),
            None => "模型已解析 · 正在准备设备渲染资源".into(),
        });
        app.declarative.apply_bindings();
        app
    }

    fn set_value(&mut self, key: &str, value: UiValue) {
        if self.declarative.view_model().get(key) != Some(&value) {
            self.declarative.view_model_mut().insert(key.into(), value);
            self.pending_ui = true;
        }
    }

    fn set_text(&mut self, key: &str, value: impl Into<String>) {
        self.set_value(key, UiValue::Text(value.into()));
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.set_text("lab.status", message);
    }

    fn sync_settings(&mut self) {
        self.set_value("settings.splats", UiValue::Bool(self.scene.settings.splats));
        self.set_value("settings.meshes", UiValue::Bool(self.scene.settings.meshes));
        self.set_value(
            "settings.mip-filter",
            UiValue::Bool(self.scene.settings.mip_filter),
        );
        self.set_value(
            "settings.opacity",
            UiValue::Number(f64::from(self.scene.settings.opacity)),
        );
        self.set_value(
            "settings.scale",
            UiValue::Number(f64::from(self.scene.settings.scale)),
        );
        self.set_text(
            "settings.occluder",
            match self.scene.settings.occluder {
                OccluderPlacement::Hidden => "hidden",
                OccluderPlacement::Front => "front",
                OccluderPlacement::Middle => "middle",
                OccluderPlacement::Back => "back",
            },
        );
        self.set_text(
            "lab.opacity",
            format!("{:.2}×", self.scene.settings.opacity),
        );
        self.set_text("lab.scale", format!("{:.2}×", self.scene.settings.scale));
    }

    fn sync_metrics(&mut self) {
        let metrics = self.scene.metrics();
        let points = group_digits(metrics.point_count);
        let gpu = format!("高斯缓冲  {:.1} MiB", metrics.gpu_bytes as f64 / 1_048_576.);
        let sort = format!("最近排序  {:.2} ms", metrics.sort_ms);
        let upload = format!(
            "本帧排序上传  {:.1} KiB",
            metrics.sort_upload_bytes as f64 / 1024.
        );
        let meshes = format!("网格绘制  {} 次", metrics.mesh_draw_calls);
        self.set_text("lab.model", self.scene.label().to_owned());
        self.set_text("lab.points", points);
        self.set_text("lab.gpu-memory", gpu);
        self.set_text("lab.sort-time", sort);
        self.set_text("lab.sort-upload", upload);
        self.set_text("lab.mesh-draws", meshes);
    }

    fn begin_load(&mut self, request: impl FnOnce() -> LoadReceiver, message: &str) {
        if self.loading.is_none() && !self.scene.has_pending_model() {
            self.loading = Some(request());
            self.set_status(message);
        }
    }

    fn poll_load(&mut self) {
        let Some(receiver) = &self.loading else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("模型加载任务已结束，未返回数据".into()),
        };
        self.loading = None;
        match result {
            Ok((cloud, label)) => match self.scene.set_cloud(cloud, label) {
                Ok(()) => self.set_status("模型已解析 · 正在准备设备资源，当前模型保留"),
                Err(error) => self.set_status(format!("加载未完成：{error} · 当前模型保留")),
            },
            Err(error) => {
                self.set_status(format!("加载未完成：{error} · 当前模型保留"));
            }
        }
    }

    fn execute(&mut self, action: &str) {
        match action {
            "open-model" => self.begin_load(crate::host::request_open, "选择高斯模型文件…"),
            "preset-materials" => {
                self.begin_load(|| crate::host::preset("materials"), "正在加载材质球示例…")
            }
            "preset-ficus" => self.begin_load(|| crate::host::preset("ficus"), "正在加载榕树示例…"),
            "fit-view" => {
                self.scene.fit();
                self.set_status("已适应模型范围");
            }
            "reset-view" => {
                self.scene.settings = LabSettings::default();
                self.scene.orbit = Default::default();
                self.scene.fit();
                self.sync_settings();
                self.set_status("已重置视角与显示设置");
            }
            _ => {}
        }
    }

    /// Navigation receives interpreted intent, never device events or button state.
    fn navigate(&mut self, intent: LabNavigation, viewport_size: Vec2) {
        let result = match intent {
            LabNavigation::Orbit(delta) => self.scene.orbit.rotate(delta),
            LabNavigation::Pan(delta) => self.scene.orbit.pan(delta, viewport_size),
            LabNavigation::Zoom(amount) => self.scene.orbit.zoom(amount),
            // Navigation is immediate transient view state; there is no authored Draft to revert.
            LabNavigation::Cancel => Ok(()),
        };
        if let Err(error) = result {
            self.set_status(format!("视图导航未完成：{error}"));
        }
    }

    fn adjust_display(&mut self, action: &UiAction) {
        let mut changed = true;
        match &action.value {
            UiActionValue::Bool(value) if action.source == self.controls.splats => {
                self.scene.settings.splats = *value;
            }
            UiActionValue::Bool(value) if action.source == self.controls.meshes => {
                self.scene.settings.meshes = *value;
            }
            UiActionValue::Bool(value) if action.source == self.controls.mip_filter => {
                self.scene.settings.mip_filter = *value;
            }
            UiActionValue::Number(value)
                if action.source == self.controls.opacity && value.is_finite() =>
            {
                self.scene.settings.opacity = value.clamp(0.1, 2.) as f32;
            }
            UiActionValue::Number(value)
                if action.source == self.controls.scale && value.is_finite() =>
            {
                self.scene.settings.scale = value.clamp(0.1, 2.) as f32;
            }
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            } if action.source == self.controls.occluder
                && action.kind == UiActionKind::SelectionChanged =>
            {
                self.scene.settings.occluder = match value.as_str() {
                    "hidden" => OccluderPlacement::Hidden,
                    "front" => OccluderPlacement::Front,
                    "middle" => OccluderPlacement::Middle,
                    "back" => OccluderPlacement::Back,
                    _ => return,
                };
            }
            _ => changed = false,
        }
        if changed {
            self.sync_settings();
        }
    }
}

impl EuiApplication for GaussianLabApp {
    fn init() -> Self {
        match crate::host::initial_cloud() {
            Ok((cloud, label)) => Self::with_cloud(cloud, label),
            Err(error) => {
                let mut app = Self::with_cloud(crate::host::fallback_cloud(), "内置示例".into());
                app.set_status(format!("示例加载未完成：{error} · 正在准备内置模型"));
                app
            }
        }
    }

    fn runtime(&self) -> &UiRuntime {
        self.declarative.runtime()
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        self.declarative.runtime_mut()
    }

    fn update(&mut self, input: &eui::UiInputFrame, size: Vec2) -> UiFrame {
        self.poll_load();
        if self.pending_ui {
            self.declarative.apply_bindings();
        }
        self.declarative
            .runtime_mut()
            .update_with_input(size, input)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> FrameOutput {
        let viewport_size = self
            .runtime()
            .scene()
            .with_widget(self.controls.viewport, |widget| widget.bounds().size())
            .unwrap_or(size);
        for action in &frame.actions {
            if let Some(intent) = navigation(action, self.controls.viewport) {
                self.navigate(intent, viewport_size);
                continue;
            }
            if action.kind == UiActionKind::Activated
                && let Some(command) = self
                    .declarative
                    .command_for(action.source)
                    .map(str::to_owned)
            {
                self.execute(&command);
                continue;
            }
            self.adjust_display(action);
        }
        let changed = std::mem::take(&mut self.pending_ui);
        let mesh = if changed {
            self.declarative.apply_bindings();
            self.runtime_mut().render(size)
        } else {
            frame.mesh
        };
        FrameOutput::new(mesh, changed || frame.mesh_changed)
    }

    fn encode_gpu_frame(&mut self, frame: &mut UiGpuFrame<'_>) {
        let viewport = self
            .runtime()
            .scene()
            .with_widget(self.controls.viewport, |widget| {
                let view = widget
                    .as_any()
                    .downcast_ref::<ImageViewport>()
                    .expect("image viewport");
                (view.image_id(), widget.bounds().size())
            });
        if let Some((image, size)) = viewport {
            let error = self.scene.encode(frame, image, size).err();
            if error != self.render_error {
                if let Some(error) = &error {
                    eprintln!("Gaussian Lab render: {error}");
                    self.set_status(format!("场景渲染未完成：{error}"));
                } else {
                    self.set_status("场景渲染已恢复");
                }
                self.render_error = error;
            }
            if let Some(result) = self.scene.take_model_result() {
                match result {
                    Ok(_) if self.render_error.is_none() => {
                        self.set_status("模型已加载 · 可切换遮挡板位置检查深度融合");
                    }
                    Ok(_) => {} // The current frame's explicit render error remains visible.
                    Err(error) => {
                        self.set_status(format!("加载未完成：{error} · 当前模型保留"));
                    }
                }
            }
            self.sync_metrics();
        }
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.loading.is_some() || self.scene.has_pending_model() || self.pending_ui
    }
}

fn group_digits(value: usize) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(digit);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use input::{UiInputCollector, UiInputKey};

    const INPUT_TEST_SIZE: Vec2 = Vec2::new(1440., 900.);

    fn input_test_app() -> GaussianLabApp {
        let mut app = GaussianLabApp::with_cloud(crate::host::fallback_cloud(), "输入验收".into());
        let frame = app.update(&eui::UiInputFrame::default(), INPUT_TEST_SIZE);
        app.process_frame(frame, INPUT_TEST_SIZE);
        assert!(!app.pending_ui);
        app
    }

    fn control_center(app: &GaussianLabApp, id: WidgetId) -> Vec2 {
        app.runtime()
            .scene()
            .with_widget(id, |widget| {
                let bounds = widget.bounds();
                bounds.min + bounds.size() * 0.5
            })
            .unwrap()
    }

    fn click_input(input: &mut UiInputCollector, position: Vec2) {
        input.pointer_moved(position);
        input.primary_pressed();
        input.primary_released();
    }

    fn input_frame(app: &mut GaussianLabApp, input: &mut UiInputCollector) -> UiFrame {
        app.update(
            &input.next_frame_with_delta(None, 1. / 60.),
            INPUT_TEST_SIZE,
        )
    }

    #[test]
    fn viewport_keeps_a_spacious_area_at_supported_window_sizes() {
        let mut app = GaussianLabApp::with_cloud(crate::host::fallback_cloud(), "布局验收".into());
        for size in [Vec2::new(1440., 900.), Vec2::new(1024., 700.)] {
            app.runtime_mut().render(size);
            let bounds = app
                .runtime()
                .scene()
                .with_widget(app.controls.viewport, |w| w.bounds())
                .unwrap();
            assert!(
                (bounds.size().x - (size.x - 288.)).abs() < 0.5,
                "viewport width: {bounds:?}"
            );
            assert!(
                (bounds.size().y - (size.y - 178.)).abs() < 0.5,
                "viewport height: {bounds:?}"
            );
            // Exact chrome budget: header 72 + caption 38 above, footer 36 + status 32 below.
            assert_eq!(bounds.min, Vec2::new(0., 110.));
            assert_eq!(bounds.max.y, size.y - 68.);
        }
    }

    #[test]
    fn failed_async_load_preserves_the_visible_model() {
        let mut app = GaussianLabApp::with_cloud(crate::host::fallback_cloud(), "原模型".into());
        let (sender, receiver) = std::sync::mpsc::channel();
        app.loading = Some(receiver);
        sender.send(Err("测试文件损坏".into())).unwrap();
        app.poll_load();
        assert_eq!(app.scene.label(), "原模型");
        assert!(app.loading.is_none());
        assert!(
            matches!(app.declarative.view_model().get("lab.status"), Some(UiValue::Text(message)) if message.contains("当前模型保留"))
        );
    }

    #[test]
    fn decoded_async_model_waits_for_device_admission_before_becoming_current() {
        let mut app = GaussianLabApp::with_cloud(crate::host::fallback_cloud(), "原模型".into());
        let (sender, receiver) = std::sync::mpsc::channel();
        app.loading = Some(receiver);
        sender
            .send(Ok((crate::host::fallback_cloud(), "候选模型".into())))
            .unwrap();
        app.poll_load();
        assert_eq!(app.scene.label(), "原模型");
        assert!(app.scene.has_pending_model());
        assert!(app.loading.is_none());
        assert!(app.needs_continuous_redraw());
        assert!(
            matches!(app.declarative.view_model().get("lab.status"), Some(UiValue::Text(message)) if message.contains("正在准备设备资源") && !message.contains("已加载"))
        );
    }

    #[test]
    fn checkbox_click_applies_display_change_in_its_input_frame() {
        let mut app = input_test_app();
        let before = app.scene.settings.meshes;
        let mut input = UiInputCollector::default();
        click_input(&mut input, control_center(&app, app.controls.meshes));
        let frame = input_frame(&mut app, &mut input);
        assert!(frame.actions.iter().any(|action| {
            action.source == app.controls.meshes && action.value == UiActionValue::Bool(!before)
        }));
        assert_eq!(app.scene.settings.meshes, before);
        let output = app.process_frame(frame, INPUT_TEST_SIZE);
        assert_eq!(app.scene.settings.meshes, !before);
        assert!(output.mesh_changed);
        assert_eq!(
            app.declarative.view_model().get("settings.meshes"),
            Some(&UiValue::Bool(!before))
        );
    }

    #[test]
    fn select_click_then_down_enter_commits_without_an_extra_pointer_event() {
        // Both a single collected batch and separate host frames must preserve the order.
        for split_frames in [false, true] {
            let mut app = input_test_app();
            app.scene.settings.occluder = OccluderPlacement::Hidden;
            app.sync_settings();
            let frame = app.update(&eui::UiInputFrame::default(), INPUT_TEST_SIZE);
            app.process_frame(frame, INPUT_TEST_SIZE);
            let mut input = UiInputCollector::default();
            click_input(&mut input, control_center(&app, app.controls.occluder));
            if split_frames {
                let frame = input_frame(&mut app, &mut input);
                app.process_frame(frame, INPUT_TEST_SIZE);
                assert_eq!(app.scene.settings.occluder, OccluderPlacement::Hidden);
                assert_eq!(
                    app.runtime().scene().focused_widget(),
                    Some(app.controls.occluder)
                );
            }
            for key in [UiInputKey::ArrowDown, UiInputKey::Enter] {
                input.key_input(key.clone(), true, false);
                input.key_input(key, false, false);
            }
            let frame = input_frame(&mut app, &mut input);
            assert_eq!(
                frame
                    .actions
                    .iter()
                    .filter(|action| {
                        action.source == app.controls.occluder
                            && action.kind == UiActionKind::SelectionChanged
                    })
                    .count(),
                1,
                "split_frames={split_frames}"
            );
            let output = app.process_frame(frame, INPUT_TEST_SIZE);
            assert_eq!(app.scene.settings.occluder, OccluderPlacement::Front);
            assert!(output.mesh_changed);
            assert_eq!(
                app.declarative.view_model().get("settings.occluder"),
                Some(&UiValue::Text("front".into()))
            );
            let select_closed = app
                .runtime()
                .scene()
                .with_widget(app.controls.occluder, |widget| {
                    !widget
                        .as_any()
                        .downcast_ref::<eui::Select>()
                        .unwrap()
                        .is_open()
                })
                .unwrap();
            assert!(select_closed);
        }
    }

    #[test]
    fn orbit_drag_updates_camera_in_the_same_frame_without_forcing_ui_upload() {
        let mut app = input_test_app();
        let mut input = UiInputCollector::default();
        let start = control_center(&app, app.controls.viewport);
        input.pointer_moved(start);
        input.primary_pressed();
        let frame = input_frame(&mut app, &mut input);
        app.process_frame(frame, INPUT_TEST_SIZE);
        let before = app.scene.orbit;
        input.pointer_moved(start + Vec2::new(32., 12.));
        let frame = input_frame(&mut app, &mut input);
        assert!(frame.actions.iter().any(|action| {
            matches!(
                navigation(action, app.controls.viewport),
                Some(LabNavigation::Orbit(_))
            )
        }));
        let ui_mesh_changed = frame.mesh_changed;
        let output = app.process_frame(frame, INPUT_TEST_SIZE);
        assert_ne!(app.scene.orbit, before);
        // Host redraw runs the GPU producer even when the retained EUI mesh is unchanged.
        // Changing the observation camera must not manufacture a UI mesh upload request.
        assert_eq!(output.mesh_changed, ui_mesh_changed);
        assert!(!app.pending_ui);
    }
}
