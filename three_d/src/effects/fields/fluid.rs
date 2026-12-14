//! CPU reference provider for a frozen, cell-centred FluidSystem grid.
use super::{AssetError, AssetResult, FieldProvider, FieldSample, Vector, finite, require};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FluidCell {
    pub velocity: [f32; 3],
    pub density: f32,
}

/// Borrows a dense grid in X-fastest order. No solver state or GPU readback is required.
pub struct FluidGrid<'a> {
    origin: Vector,
    upper: Vector,
    spacing: Vector,
    size: [usize; 3],
    cells: &'a [FluidCell],
}

impl<'a> FluidGrid<'a> {
    pub const MAX_CELLS: usize = 262_144;

    /// Origin is the minimum corner, not the centre of the first cell.
    pub fn new(
        origin: Vector,
        spacing: Vector,
        size: [usize; 3],
        cells: &'a [FluidCell],
    ) -> AssetResult<Self> {
        require(
            finite(origin)
                && finite(spacing)
                && spacing.iter().all(|s| *s > 0.)
                && !size.contains(&0),
            "fluid grid geometry",
        )?;
        let count = size
            .into_iter()
            .try_fold(1usize, usize::checked_mul)
            .ok_or(AssetError::Budget)?;
        if count > Self::MAX_CELLS {
            return Err(AssetError::Budget);
        }
        let upper = std::array::from_fn(|i| origin[i] + spacing[i] * size[i] as f64);
        require(
            finite(upper) && (0..3).all(|i| upper[i] > origin[i]),
            "fluid grid extent",
        )?;
        require(
            count == cells.len()
                && cells.iter().all(|c| {
                    c.density.is_finite()
                        && c.density >= 0.
                        && c.velocity.iter().all(|v| v.is_finite())
                }),
            "fluid grid cells",
        )?;
        Ok(Self {
            origin,
            upper,
            spacing,
            size,
            cells,
        })
    }
}

impl FieldProvider for FluidGrid<'_> {
    fn sample_local(&self, point: Vector) -> Option<FieldSample> {
        // Half-open extent. Inside the outer half-cell, extend the nearest centre.
        let mut axes = [[(0usize, 0.); 2]; 3];
        for i in 0..3 {
            if !(self.origin[i]..self.upper[i]).contains(&point[i]) {
                return None;
            }
            let coordinate = (point[i] - self.origin[i]) / self.spacing[i];
            let x = (coordinate - 0.5).clamp(0., (self.size[i] - 1) as f64);
            let lo = x.floor() as usize;
            axes[i] = [
                (lo, 1. - x.fract()),
                ((lo + 1).min(self.size[i] - 1), x.fract()),
            ];
        }
        let mut velocity = [0.; 3];
        let mut density = 0.;
        for (z, wz) in axes[2] {
            for (y, wy) in axes[1] {
                for (x, wx) in axes[0] {
                    let cell = self.cells[x + self.size[0] * (y + self.size[1] * z)];
                    let weight = wx * wy * wz;
                    density += weight * f64::from(cell.density);
                    for (out, v) in velocity.iter_mut().zip(cell.velocity) {
                        *out += weight * f64::from(v);
                    }
                }
            }
        }
        Some(FieldSample {
            velocity: Some(velocity),
            density: Some(density),
            ..Default::default()
        })
    }
}
