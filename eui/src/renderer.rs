use math::{Color32, GlyphQuad, Mesh, MeshBuilder, Rect, Stroke, Vec2};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeStyle {
    pub color: Color32,
    pub width: f32,
}

impl StrokeStyle {
    pub fn new(color: Color32, width: f32) -> Self {
        Self { color, width }
    }
}

pub struct Renderer {
    builder: MeshBuilder,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            builder: MeshBuilder::new(),
        }
    }

    pub fn draw_rect(&mut self, rect: Rect, fill: Option<Color32>, stroke: Option<StrokeStyle>) {
        let stroke = stroke.and_then(|style| {
            if style.width > 0.0 {
                Some(Stroke::new(style.width, style.color))
            } else {
                None
            }
        });
        self.builder.add_rect(rect, fill, stroke);
    }

    pub fn draw_text(&mut self, origin: Vec2, text: &str, color: Color32, font_size: f32) -> Rect {
        if text.is_empty() {
            return Rect::from_min_max(origin, origin);
        }

        let advance = font_size * 0.6;
        let line_height = font_size * 1.2;
        let mut cursor = origin;

        let min_x = origin.x;
        let mut max_x = origin.x;
        let mut min_y = origin.y - font_size;
        let mut max_y = origin.y;

        for ch in text.chars() {
            if ch == '\n' {
                cursor.x = origin.x;
                cursor.y -= line_height;
                min_y = min_y.min(cursor.y - font_size);
                continue;
            }

            let min = Vec2::new(cursor.x, cursor.y - font_size);
            let max = Vec2::new(cursor.x + advance, cursor.y);
            self.builder.add_text_quad(GlyphQuad {
                min,
                max,
                uv_min: Vec2::new(0.0, 0.0),
                uv_max: Vec2::new(1.0, 1.0),
                color,
            });
            cursor.x += advance;
            max_x = max_x.max(max.x);
            max_y = max_y.max(max.y);
        }

        Rect::from_min_max(Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
    }

    pub fn into_mesh(self) -> Mesh {
        self.builder.finish()
    }
}
