//! 整形、测量与可绘制字形四边形共享的逻辑 LTR 编辑几何。
use math::{Rect, Vec2};

/// 可编辑字素边界的 UTF-8 字节偏移与行内逻辑 x 坐标。
#[derive(Clone, Debug)]
pub struct TextBoundary {
    pub byte: usize,
    pub x: f32,
}
/// 一行共享编辑几何，拥有基线度量与规范光标停点，不依赖图集。
#[derive(Clone, Debug)]
pub struct TextLine {
    pub top: f32,
    pub height: f32,
    /// 与绘制字形使用相同整形行的逻辑度量。
    pub baseline: f32,
    pub ascent: f32,
    pub descent: f32,
    pub advance_width: f32,
    pub boundaries: Vec<TextBoundary>,
}
/// 整段逻辑编辑几何的拥有者；光标、命中、选择和垂直移动共享同一组整形行。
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

    /// 先按 y 查行，再按 x 对可选择边界做二分查找。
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
