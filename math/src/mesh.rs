use crate::path::{Point2, Point3, Size2};

/// Represents a simple indexed mesh useful for grid-based surfaces.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub positions: Vec<Point3>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn new(positions: Vec<Point3>, indices: Vec<u32>) -> Self {
        Self { positions, indices }
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() || self.indices.is_empty()
    }
}

/// Axis aligned grid in the XY plane producing line vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct Grid {
    pub origin: Point2,
    pub size: Size2,
    pub rows: u32,
    pub cols: u32,
}

impl Grid {
    pub fn new(origin: Point2, size: Size2, rows: u32, cols: u32) -> Self {
        Self {
            origin,
            size,
            rows: rows.max(1),
            cols: cols.max(1),
        }
    }

    /// Returns the grid as a collection of line segments (pairs of points).
    pub fn lines(&self) -> Vec<(Point2, Point2)> {
        let mut lines = Vec::new();
        let row_step = self.size.height / self.rows as f32;
        let col_step = self.size.width / self.cols as f32;
        let Point2 { x, y } = self.origin;

        for row in 0..=self.rows {
            let y_offset = y + row as f32 * row_step;
            lines.push((
                Point2::new(x, y_offset),
                Point2::new(x + self.size.width, y_offset),
            ));
        }

        for col in 0..=self.cols {
            let x_offset = x + col as f32 * col_step;
            lines.push((
                Point2::new(x_offset, y),
                Point2::new(x_offset, y + self.size.height),
            ));
        }

        lines
    }
}

/// Parametric grid sampling a surface function.
#[derive(Debug, Clone, PartialEq)]
pub struct ParametricGrid {
    pub u_segments: usize,
    pub v_segments: usize,
}

impl ParametricGrid {
    pub fn new(u_segments: usize, v_segments: usize) -> Self {
        Self {
            u_segments: u_segments.max(1),
            v_segments: v_segments.max(1),
        }
    }

    /// Generates a mesh by sampling the provided function in the range [0, 1].
    pub fn sample<F>(&self, mut f: F) -> Mesh
    where
        F: FnMut(f32, f32) -> Point3,
    {
        let mut positions = Vec::with_capacity((self.u_segments + 1) * (self.v_segments + 1));

        for v in 0..=self.v_segments {
            let vv = v as f32 / self.v_segments as f32;
            for u in 0..=self.u_segments {
                let uu = u as f32 / self.u_segments as f32;
                positions.push(f(uu, vv));
            }
        }

        let mut indices = Vec::with_capacity(self.u_segments * self.v_segments * 6);
        let stride = self.u_segments + 1;

        for v in 0..self.v_segments {
            for u in 0..self.u_segments {
                let i0 = (v * stride + u) as u32;
                let i1 = i0 + 1;
                let i2 = i0 + stride as u32;
                let i3 = i2 + 1;

                indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
        }

        Mesh { positions, indices }
    }
}
