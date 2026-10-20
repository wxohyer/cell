//! Logical editing geometry from the same fontdue layout used for raster quads.
use fontdue::{Font, layout::Layout};
use math::{Rect, Vec2};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug)]
pub struct TextBoundary {
    pub byte: usize,
    pub x: f32,
}
#[derive(Clone, Debug)]
pub struct TextLine {
    pub top: f32,
    pub height: f32,
    /// Logical metrics from the same fontdue layout used for glyphs.
    pub baseline: f32,
    pub ascent: f32,
    pub descent: f32,
    pub advance_width: f32,
    pub boundaries: Vec<TextBoundary>,
}
#[derive(Clone, Debug, Default)]
pub struct TextGeometry {
    pub lines: Vec<TextLine>,
}
impl TextGeometry {
    pub(super) fn heap_bytes(&self) -> usize {
        self.lines.capacity() * std::mem::size_of::<TextLine>()
            + self
                .lines
                .iter()
                .map(|line| line.boundaries.capacity() * std::mem::size_of::<TextBoundary>())
                .sum::<usize>()
    }

    pub(super) fn build(
        text: &str,
        layout: &Layout<usize>,
        fonts: &[&Font],
        scale: f32,
        line_height: f32,
        font_size: f32,
    ) -> Self {
        let stops = text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([text.len()])
            .collect::<std::collections::HashSet<_>>();
        let mut result = Self::default();
        let mut next_byte = 0;
        for line in layout.lines().into_iter().flatten() {
            let mut boundaries = Vec::<TextBoundary>::new();
            let mut end_x = 0.0;
            let mut advance_width = 0.0_f32;
            for glyph in layout
                .glyphs()
                .get(line.glyph_start..=line.glyph_end)
                .unwrap_or(&[])
            {
                let byte = glyph.user_data + glyph.byte_offset;
                if glyph.parent == '\n' || glyph.parent == '\r' {
                    next_byte = byte + glyph.parent.len_utf8();
                    continue;
                }
                let metrics =
                    fonts[glyph.font_index].metrics_indexed(glyph.key.glyph_index, glyph.key.px);
                let x = (glyph.x - metrics.bounds.xmin.floor()) / scale;
                if stops.contains(&byte) {
                    if boundaries.last().is_some_and(|b| b.byte == byte) {
                        boundaries.pop();
                    }
                    boundaries.push(TextBoundary { byte, x });
                }
                next_byte = byte + glyph.parent.len_utf8();
                end_x = x + metrics.advance_width.ceil() / scale;
                advance_width = advance_width.max(x + metrics.advance_width / scale);
                if stops.contains(&next_byte) {
                    boundaries.push(TextBoundary {
                        byte: next_byte,
                        x: end_x,
                    });
                }
            }
            if boundaries.is_empty() {
                boundaries.push(TextBoundary {
                    byte: next_byte,
                    x: end_x,
                });
            }
            result.lines.push(TextLine {
                top: (line.baseline_y - line.max_ascent) / scale,
                height: font_size * line_height,
                baseline: line.baseline_y / scale,
                ascent: line.max_ascent.max(0.0) / scale,
                descent: (-line.min_descent).max(0.0) / scale,
                advance_width,
                boundaries,
            });
        }
        if result.lines.is_empty() {
            result.lines.push(TextLine {
                top: 0.0,
                height: font_size * line_height,
                baseline: 0.0,
                ascent: 0.0,
                descent: 0.0,
                advance_width: 0.0,
                boundaries: vec![TextBoundary { byte: 0, x: 0.0 }],
            });
        }
        result
    }
    /// Line lookup by y, then a binary search over selectable boundaries by x.
    pub fn hit_test(&self, point: Vec2) -> usize {
        let index = self
            .lines
            .partition_point(|line| line.top <= point.y)
            .saturating_sub(1);
        self.hit_line(index, point.x)
    }
    fn hit_line(&self, index: usize, x: f32) -> usize {
        let Some(line) = self.lines.get(index) else {
            return 0;
        };
        let stop = line.boundaries.partition_point(|b| b.x <= x);
        match (
            stop.checked_sub(1).and_then(|i| line.boundaries.get(i)),
            line.boundaries.get(stop),
        ) {
            (Some(a), Some(b)) => {
                if x < (a.x + b.x) * 0.5 {
                    a.byte
                } else {
                    b.byte
                }
            }
            (Some(a), None) => a.byte,
            (None, Some(b)) => b.byte,
            _ => 0,
        }
    }
    pub fn caret(&self, byte: usize) -> Rect {
        let (line, index) = self.locate(byte);
        let Some(line) = self.lines.get(line) else {
            return Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        };
        let x = line.boundaries[index].x;
        Rect::from_min_max(Vec2::new(x, line.top), Vec2::new(x, line.top + line.height))
    }
    fn locate(&self, byte: usize) -> (usize, usize) {
        let line = self
            .lines
            .partition_point(|line| line.boundaries.first().is_some_and(|b| b.byte <= byte))
            .saturating_sub(1);
        let index = self
            .lines
            .get(line)
            .map(|l| {
                l.boundaries
                    .partition_point(|b| b.byte <= byte)
                    .saturating_sub(1)
            })
            .unwrap_or(0);
        (line, index)
    }
    pub fn vertical(&self, byte: usize, delta: isize, x: f32) -> usize {
        let (line, _) = self.locate(byte);
        self.hit_line(
            line.saturating_add_signed(delta)
                .min(self.lines.len().saturating_sub(1)),
            x,
        )
    }
    pub fn line_edge(&self, byte: usize, end: bool) -> usize {
        let (line, _) = self.locate(byte);
        self.lines
            .get(line)
            .and_then(|l| {
                if end {
                    l.boundaries.last()
                } else {
                    l.boundaries.first()
                }
            })
            .map(|b| b.byte)
            .unwrap_or(0)
    }
    pub fn selection(&self, start: usize, end: usize) -> Vec<Rect> {
        let mut rects = Vec::new();
        for line in &self.lines {
            let (Some(first), Some(last)) = (line.boundaries.first(), line.boundaries.last())
            else {
                continue;
            };
            if end <= first.byte || start > last.byte {
                continue;
            }
            let at = |byte| {
                line.boundaries[line
                    .boundaries
                    .partition_point(|b| b.byte <= byte)
                    .saturating_sub(1)]
                .x
            };
            let left = at(start.max(first.byte));
            let right = at(end.min(last.byte));
            rects.push(Rect::from_min_max(
                Vec2::new(left, line.top),
                Vec2::new(right.max(left + 1.0), line.top + line.height),
            ));
        }
        rects
    }
}
