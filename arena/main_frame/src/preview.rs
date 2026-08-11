use eui::{Renderer, StrokeStyle, Widget, WidgetId};
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

pub const WORKSPACE_SIZE: Vec2 = Vec2::new(1600.0, 1000.0);

/// 用简单矢量图形模拟户型内容，避免 MainFrame 对业务模型或素材项目产生依赖。
pub struct PlanPreview {
    id: WidgetId,
    bounds: Rect,
    compact: bool,
    mode: &'static str,
    dirty: bool,
}

impl PlanPreview {
    pub fn workspace() -> Self {
        Self::new(false)
    }

    pub fn minimap() -> Self {
        Self::new(true)
    }

    fn new(compact: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            compact,
            mode: "3D 框架预览",
            dirty: true,
        }
    }

    pub fn set_mode(&mut self, index: usize) {
        let next = if index == 0 {
            "2D 平面预览"
        } else {
            "3D 框架预览"
        };
        if self.mode != next {
            self.mode = next;
            self.dirty = true;
        }
    }

    fn map_point(&self, point: Vec2) -> Vec2 {
        let scale = Vec2::new(
            self.bounds.width() / WORKSPACE_SIZE.x,
            self.bounds.height() / WORKSPACE_SIZE.y,
        );
        Vec2::new(
            self.bounds.min.x + point.x * scale.x,
            self.bounds.min.y + point.y * scale.y,
        )
    }

    fn map_rect(&self, min: Vec2, max: Vec2) -> Rect {
        Rect::from_min_max(self.map_point(min), self.map_point(max))
    }

    fn render_plan(&self, renderer: &mut Renderer, compact: bool) {
        let wall = if compact {
            StrokeStyle::new(Color32::from_rgb(137, 105, 255), 2.0)
        } else {
            StrokeStyle::new(Color32::from_rgb(62, 68, 78), 3.0)
        };
        let secondary = if compact {
            StrokeStyle::new(Color32::from_rgba_unmultiplied(137, 105, 255, 150), 1.0)
        } else {
            StrokeStyle::new(Color32::from_rgba_unmultiplied(92, 101, 114, 180), 1.5)
        };

        let outline = [
            Vec2::new(260.0, 180.0),
            Vec2::new(1360.0, 180.0),
            Vec2::new(1360.0, 790.0),
            Vec2::new(1040.0, 790.0),
            Vec2::new(1040.0, 900.0),
            Vec2::new(460.0, 900.0),
            Vec2::new(460.0, 790.0),
            Vec2::new(260.0, 790.0),
        ];
        let mapped: Vec<Vec2> = outline.iter().map(|point| self.map_point(*point)).collect();
        renderer.draw_polyline(&mapped, wall, true);

        for (a, b) in [
            (Vec2::new(650.0, 180.0), Vec2::new(650.0, 520.0)),
            (Vec2::new(260.0, 520.0), Vec2::new(1040.0, 520.0)),
            (Vec2::new(1040.0, 180.0), Vec2::new(1040.0, 790.0)),
            (Vec2::new(650.0, 340.0), Vec2::new(1040.0, 340.0)),
            (Vec2::new(1180.0, 180.0), Vec2::new(1180.0, 520.0)),
            (Vec2::new(460.0, 520.0), Vec2::new(460.0, 790.0)),
        ] {
            renderer.draw_polyline(&[self.map_point(a), self.map_point(b)], wall, false);
        }

        for (a, b) in [
            (Vec2::new(350.0, 180.0), Vec2::new(520.0, 180.0)),
            (Vec2::new(760.0, 180.0), Vec2::new(930.0, 180.0)),
            (Vec2::new(1195.0, 180.0), Vec2::new(1330.0, 180.0)),
            (Vec2::new(1360.0, 290.0), Vec2::new(1360.0, 430.0)),
            (Vec2::new(520.0, 900.0), Vec2::new(720.0, 900.0)),
        ] {
            renderer.draw_polyline(&[self.map_point(a), self.map_point(b)], secondary, false);
        }

        if compact {
            let viewport = self.map_rect(Vec2::new(520.0, 320.0), Vec2::new(1160.0, 760.0));
            renderer.draw_rect(
                viewport,
                Some(Color32::from_rgba_unmultiplied(128, 96, 255, 22)),
                Some(StrokeStyle::new(
                    Color32::from_rgba_unmultiplied(128, 96, 255, 180),
                    1.0,
                )),
            );
            return;
        }

        let sofa = self.map_rect(Vec2::new(520.0, 625.0), Vec2::new(790.0, 720.0));
        renderer.draw_rounded_rect(
            sofa,
            12.0,
            Some(Color32::from_rgb(224, 230, 238)),
            Some(secondary),
        );
        let island = self.map_rect(Vec2::new(795.0, 585.0), Vec2::new(980.0, 690.0));
        renderer.draw_rounded_rect(
            island,
            8.0,
            Some(Color32::from_rgb(235, 238, 243)),
            Some(secondary),
        );
        for center in [
            Vec2::new(830.0, 745.0),
            Vec2::new(900.0, 745.0),
            Vec2::new(970.0, 745.0),
        ] {
            renderer.draw_circle(
                self.map_point(center),
                18.0 * self.bounds.width() / WORKSPACE_SIZE.x,
                Some(Color32::from_rgb(248, 249, 251)),
                Some(secondary),
            );
        }

        renderer.draw_text(
            self.map_point(Vec2::new(300.0, 225.0)),
            self.mode,
            Color32::from_rgb(81, 91, 106),
            20.0,
            Some(260.0),
        );
    }
}

impl Widget for PlanPreview {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        if self.compact {
            Vec2::new(220.0, 160.0)
        } else {
            WORKSPACE_SIZE
        }
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let next = Rect::from_min_max(origin, origin + max_size);
        if next != self.bounds {
            self.bounds = next;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let background = if self.compact {
            Color32::from_rgb(250, 250, 255)
        } else {
            Color32::from_rgb(247, 249, 252)
        };
        renderer.draw_rect(self.bounds, Some(background), None);

        if !self.compact {
            let scale_x = self.bounds.width() / WORKSPACE_SIZE.x;
            let scale_y = self.bounds.height() / WORKSPACE_SIZE.y;
            for x in (0..=1600).step_by(100) {
                let start = Vec2::new(self.bounds.min.x + x as f32 * scale_x, self.bounds.min.y);
                let end = Vec2::new(start.x, self.bounds.max.y);
                renderer.draw_polyline(
                    &[start, end],
                    StrokeStyle::new(Color32::from_rgba_unmultiplied(102, 116, 135, 18), 1.0),
                    false,
                );
            }
            for y in (0..=1000).step_by(100) {
                let start = Vec2::new(self.bounds.min.x, self.bounds.min.y + y as f32 * scale_y);
                let end = Vec2::new(self.bounds.max.x, start.y);
                renderer.draw_polyline(
                    &[start, end],
                    StrokeStyle::new(Color32::from_rgba_unmultiplied(102, 116, 135, 18), 1.0),
                    false,
                );
            }
        }

        self.render_plan(renderer, self.compact);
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
