use eui::{UiFrame, UiRuntime, UiScene, Widget};
use eui_components::{WorkbenchView, WorkbenchViewGrid};
use eui_winit::{EuiApplication, FrameOutput};
use math::Vec2;

pub(crate) struct FloatingViewDemo {
    runtime: UiRuntime,
    grid_id: eui::WidgetId,
    view_key: String,
    return_group: String,
    frames: u32,
    auto_close_after: Option<u32>,
    close_requested: bool,
}

impl FloatingViewDemo {
    pub(crate) fn new(view: WorkbenchView, return_group: String, theme: eui::Theme) -> Self {
        let view_key = view.key.clone();
        let mut grid = WorkbenchViewGrid::new();
        grid.add_group("floating");
        grid.add_view("floating", view);
        let grid_id = grid.id();
        let mut scene = UiScene::new(grid);
        scene
            .set_theme(theme)
            .expect("floating Workbench theme must remain valid");
        Self {
            runtime: UiRuntime::new(scene),
            grid_id,
            view_key,
            return_group,
            frames: 0,
            auto_close_after: std::env::var("CELL_WORKBENCH_FLOAT_AUTO_CLOSE_FRAMES")
                .ok()
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|value| *value > 0),
            close_requested: false,
        }
    }

    pub(crate) fn return_group(&self) -> &str {
        &self.return_group
    }

    pub(crate) fn into_view(mut self) -> Option<WorkbenchView> {
        let mut view = None;
        self.runtime
            .scene_mut()
            .with_widget_mut(self.grid_id, |widget| {
                view = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .and_then(|grid| grid.detach_view(&self.view_key));
            });
        view
    }

    pub(crate) fn close_requested(&self) -> bool {
        self.close_requested
    }
}

impl EuiApplication for FloatingViewDemo {
    fn init() -> Self {
        panic!("FloatingViewDemo must be created from a detached Workbench View")
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn process_frame(&mut self, frame: UiFrame, _size: Vec2) -> FrameOutput {
        self.frames = self.frames.saturating_add(1);
        self.close_requested = self
            .auto_close_after
            .is_some_and(|target| self.frames >= target);
        FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
    }

    fn needs_continuous_redraw(&self) -> bool {
        self.auto_close_after.is_some() && !self.close_requested
    }
}
