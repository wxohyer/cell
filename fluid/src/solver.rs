//! First-order Rusanov fluxes for the two-dimensional shallow-water equations.
use crate::{Cell, DRY, Error};

const G: f32 = 9.81;

impl Cell {
    #[inline]
    fn wave(self) -> f32 {
        (G * self.h).sqrt()
    }

    #[inline]
    fn signal(self) -> f32 {
        self.u.abs().max(self.v.abs()) + self.wave()
    }
}

pub(super) fn max_wave_speed(cells: &[Cell]) -> f32 {
    cells.iter().fold(0_f32, |v, c| v.max(c.signal()))
}

#[derive(Copy, Clone, Default)]
pub(super) struct Flux {
    h: f32,
    hu: f32,
    hv: f32,
}

/// X-facing interface. Swapping the velocity components gives the Z flux.
#[inline]
fn face(a: Cell, b: Cell) -> Flux {
    if a.solid || b.solid {
        // Slip wall: reflect just the normal velocity into a ghost cell.
        // The mass and tangential momentum fluxes then vanish identically.
        let (c, sign) = if a.solid { (b, -1.) } else { (a, 1.) };
        let s = c.u.abs() + c.wave();
        return Flux {
            h: 0.,
            hu: c.h * (c.u * c.u + 0.5 * G * c.h + sign * s * c.u),
            hv: 0.,
        };
    }
    let s = (a.u.abs() + a.wave()).max(b.u.abs() + b.wave());
    let l = a.h * (a.u + s);
    let r = b.h * (b.u - s);
    Flux {
        h: 0.5 * (l + r),
        hu: 0.5 * (l * a.u + r * b.u + 0.5 * G * (a.h * a.h + b.h * b.h)),
        hv: 0.5 * (l * a.v + r * b.v),
    }
}

#[inline]
fn z_face(mut a: Cell, mut b: Cell) -> Flux {
    std::mem::swap(&mut a.u, &mut a.v);
    std::mem::swap(&mut b.u, &mut b.v);
    let Flux { h, hu, hv } = face(a, b);
    Flux { h, hu: hv, hv: hu }
}

const WALL: Cell = Cell {
    h: 0.,
    u: 0.,
    v: 0.,
    solid: true,
};

/// Reuse each shared face on its two neighbours. Keep one row of Z fluxes
/// and one running X flux, avoiding two full-size temporary flux grids.
pub(super) fn transport(
    src: &[Cell],
    dst: &mut [Cell],
    row: &mut [Flux],
    ratio: f32,
    area: f64,
    correction: &mut f64,
) -> Result<f32, Error> {
    let n = row.len();
    let mut speed = 0_f32;
    for (top, c) in row.iter_mut().zip(src) {
        *top = z_face(WALL, *c);
    }
    for (j, (line, output)) in src.chunks_exact(n).zip(dst.chunks_exact_mut(n)).enumerate() {
        let mut left = face(WALL, line[0]);
        let below = &src[(j + 1) * n..];
        for i in 0..n {
            let c = line[i];
            let right = face(c, line.get(i + 1).copied().unwrap_or(WALL));
            let bottom = z_face(c, below.get(i).copied().unwrap_or(WALL));
            let top = row[i];
            row[i] = bottom;
            if !c.solid {
                let mut h = c.h + ratio * ((left.h - right.h) + (top.h - bottom.h));
                if !h.is_finite() || h < -1e-6 {
                    return Err(Error::InvalidState);
                }
                if h < 0. {
                    *correction -= f64::from(h) * area;
                    h = 0.;
                }
                let (u, v) = if h > DRY {
                    let hu = c.h * c.u + ratio * ((left.hu - right.hu) + (top.hu - bottom.hu));
                    let hv = c.h * c.v + ratio * ((left.hv - right.hv) + (top.hv - bottom.hv));
                    (hu / h, hv / h)
                } else {
                    (0., 0.)
                };
                if !u.is_finite() || !v.is_finite() {
                    return Err(Error::InvalidState);
                }
                let next = Cell {
                    h,
                    u,
                    v,
                    solid: false,
                };
                speed = speed.max(next.signal());
                output[i] = next;
            }
            left = right;
        }
    }
    Ok(speed)
}
