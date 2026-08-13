use crate::runtime::DemoUi;
use eui::{Canvas, CanvasTransform, Renderer, UiFrame, UiRuntime, Widget, WidgetId};
use input::UiInputFrame;
use math::{Color32, Rect, UiMesh, Vec2};
use render::{UiDebugMode, UiGridState};

const WORKSPACE_SIZE: Vec2 = Vec2::new(2400.0, 1600.0);
const INITIAL_ORIGIN: Vec2 = Vec2::new(560.0, 400.0);

pub struct GridCanvasUi {
    runtime: UiRuntime,
    canvas_id: WidgetId,
    workspace_id: WidgetId,
    zoom_label: String,
}

impl Default for GridCanvasUi {
    fn default() -> Self {
        Self::new()
    }
}

impl GridCanvasUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));

        let workspace = BlueprintWorkspace::new();
        let workspace_id = workspace.id();

        let mut canvas = Canvas::with_content(Box::new(workspace));
        canvas.set_padding(Vec2::ZERO);
        canvas.set_content_size(WORKSPACE_SIZE);
        canvas.set_view_origin(INITIAL_ORIGIN);
        canvas.set_zoom_limits(0.25, 6.0);
        let canvas_id = canvas.id();
        //canvas.set_background_color(Color32::from_rgb(24, 28, 36));

        let mut root = eui::Panel::new();
        let style = root.style_mut();
        style.background = None;
        style.border_color = None;
        style.border_width = 0.0;
        style.shadow = None;
        root.set_padding(0.0);
        root.add_child(Box::new(canvas));

        let scene = eui::UiScene::with_font(root, font);
        let runtime = UiRuntime::new(scene);

        Self {
            runtime,
            canvas_id,
            workspace_id,
            zoom_label: String::new(),
        }
    }

    fn canvas_transform(&self) -> Option<CanvasTransform> {
        self.runtime
            .scene()
            .widget(self.canvas_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Canvas>())
            .map(|canvas| canvas.view_transform())
    }

    fn canvas_with_limits(&self) -> Option<(CanvasTransform, (f32, f32))> {
        self.runtime
            .scene()
            .widget(self.canvas_id)
            .and_then(|widget| widget.as_any().downcast_ref::<Canvas>())
            .map(|canvas| (canvas.view_transform(), canvas.zoom_limits()))
    }

    fn canvas_mut(&mut self) -> Option<&mut Canvas> {
        self.runtime
            .scene_mut()
            .widget_mut(self.canvas_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Canvas>())
    }

    fn workspace_mut(&mut self) -> Option<&mut BlueprintWorkspace> {
        self.runtime
            .scene_mut()
            .widget_mut(self.workspace_id)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<BlueprintWorkspace>())
    }

    fn update_workspace_status(&mut self) -> bool {
        let transform = match self.canvas_transform() {
            Some(transform) => transform,
            None => return false,
        };
        let status = format!(
            "缩放 {:.2}×   原点 ({:.1}, {:.1})",
            transform.zoom, transform.view_origin.x, transform.view_origin.y
        );
        if self.zoom_label == status {
            return false;
        }
        self.zoom_label = status.clone();
        if let Some(workspace) = self.workspace_mut() {
            workspace.set_status(status);
            true
        } else {
            false
        }
    }
}

impl DemoUi for GridCanvasUi {
    fn init() -> Self {
        Self::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }

    fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        self.runtime.set_scale_factor(scale_factor)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        self.runtime.update(size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> UiMesh {
        let mut needs_rerender = false;
        needs_rerender |= self.update_workspace_status();
        if needs_rerender {
            self.runtime.render(size)
        } else {
            frame.mesh
        }
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        UiDebugMode::Normal
    }

    fn handle_wheel_input(&mut self, delta: f32, cursor: Option<Vec2>) {
        let (transform, limits) = match self.canvas_with_limits() {
            Some(data) => data,
            None => return,
        };
        let factor = 2.0_f32.powf(delta * 0.1);
        let new_zoom = (transform.zoom * factor).clamp(limits.0, limits.1);
        if (new_zoom - transform.zoom).abs() < 1e-3 {
            return;
        }

        let focus = cursor.unwrap_or_else(|| {
            let size = transform.viewport.size();
            Vec2::new(
                transform.viewport.min.x + size.x * 0.5,
                transform.viewport.min.y + size.y * 0.5,
            )
        });
        let canvas_focus = transform.screen_to_canvas(focus);
        let new_origin = Vec2::new(
            canvas_focus.x - (focus.x - transform.viewport.min.x) / new_zoom,
            canvas_focus.y - (focus.y - transform.viewport.min.y) / new_zoom,
        );

        if let Some(canvas) = self.canvas_mut() {
            canvas.set_view_zoom(new_zoom);
            canvas.set_view_origin(new_origin);
        }
    }

    fn canvas_grid(&self) -> Option<UiGridState> {
        let transform = self.canvas_transform()?;
        let size = transform.viewport.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            return None;
        }
        Some(UiGridState::new(
            transform.viewport,
            transform.view_origin,
            transform.zoom,
        ))
    }
}

struct WorkspaceNode {
    title: &'static str,
    position: Vec2,
    size: Vec2,
    color: Color32,
}

struct BlueprintWorkspace {
    id: WidgetId,
    bounds: Rect,
    nodes: Vec<WorkspaceNode>,
    status: String,
    dirty: bool,
}

impl BlueprintWorkspace {
    fn new() -> Self {
        let nodes = vec![
            WorkspaceNode {
                title: "事件开始",
                position: Vec2::new(360.0, 320.0),
                size: Vec2::new(240.0, 140.0),
                color: Color32::from_rgb(58, 106, 180),
            },
            WorkspaceNode {
                title: "条件判断",
                position: Vec2::new(780.0, 520.0),
                size: Vec2::new(260.0, 160.0),
                color: Color32::from_rgb(72, 150, 120),
            },
            WorkspaceNode {
                title: "执行动作",
                position: Vec2::new(1180.0, 360.0),
                size: Vec2::new(280.0, 160.0),
                color: Color32::from_rgb(180, 120, 70),
            },
        ];

        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            nodes,
            status: String::new(),
            dirty: true,
        }
    }

    fn set_status(&mut self, status: String) {
        if self.status != status {
            self.status = status;
            self.dirty = true;
        }
    }
}

impl Widget for BlueprintWorkspace {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        WORKSPACE_SIZE
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let new_bounds = Rect::from_min_max(origin, origin + max_size);
        if new_bounds.min != self.bounds.min || new_bounds.max != self.bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let scale_x = if WORKSPACE_SIZE.x > 0.0 {
            self.bounds.width() / WORKSPACE_SIZE.x
        } else {
            1.0
        };
        let scale_y = if WORKSPACE_SIZE.y > 0.0 {
            self.bounds.height() / WORKSPACE_SIZE.y
        } else {
            1.0
        };
        let origin = self.bounds.min;

        // renderer.draw_rect(
        //     self.bounds,
        //     Some(Color32::from_rgb(14, 18, 26)),
        //     Some(eui::StrokeStyle::new(
        //         Color32::from_rgba_unmultiplied(60, 90, 140, 80),
        //         1.0,
        //     )),
        // );

        for node in &self.nodes {
            let min = Vec2::new(
                origin.x + node.position.x * scale_x,
                origin.y + node.position.y * scale_y,
            );
            let max = Vec2::new(min.x + node.size.x * scale_x, min.y + node.size.y * scale_y);
            let rect = Rect::from_min_max(min, max);

            renderer.draw_rounded_rect(
                rect,
                16.0,
                Some(node.color),
                Some(eui::StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(16, 18, 22, 220),
                    2.0,
                )),
            );

            let title_origin = Vec2::new(min.x + 18.0, min.y + 20.0);
            renderer.draw_text(
                title_origin,
                node.title,
                Color32::from_rgb(230, 240, 255),
                20.0,
                Some(node.size.x * scale_x - 36.0),
            );
        }

        for pair in self.nodes.windows(2) {
            let first = &pair[0];
            let second = &pair[1];
            let first_min = Vec2::new(
                origin.x + first.position.x * scale_x,
                origin.y + first.position.y * scale_y,
            );
            let first_max = Vec2::new(
                first_min.x + first.size.x * scale_x,
                first_min.y + first.size.y * scale_y,
            );
            let second_min = Vec2::new(
                origin.x + second.position.x * scale_x,
                origin.y + second.position.y * scale_y,
            );
            let start = Vec2::new(first_max.x, first_min.y + (first_max.y - first_min.y) * 0.5);
            let end = Vec2::new(second_min.x, second_min.y + second.size.y * scale_y * 0.5);
            renderer.draw_polyline(
                &[start, end],
                eui::StrokeStyle::new(Color32::from_rgba_unmultiplied(220, 230, 255, 120), 3.0),
                false,
            );
        }

        if !self.status.is_empty() {
            let origin = Vec2::new(self.bounds.min.x + 24.0, self.bounds.min.y + 24.0);
            renderer.draw_text(
                origin,
                &self.status,
                Color32::from_rgb(200, 210, 235),
                18.0,
                Some(360.0),
            );
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
