//! Fixed-step, flat-bed shallow water for Fluid Lab and effect playback.
//! Coordinates are in metres on the XZ plane. Cell centres use X-fastest row order.
mod sampling;
mod solver;
mod sources;

pub use sampling::{Column, PointImpulse};
use solver::{Flux, max_wave_speed, transport};
pub use sources::{BAFFLE, Controls, INLET, OUTLET, Rect};
use sources::{Impulse, Ports};

pub const WIDTH: f32 = 8.0;
pub const DT: f32 = 1.0 / 60.0;
pub const MAX_SUBSTEPS: u32 = 8;
/// Thin films retain all their water but carry no velocity.
pub const DRY: f32 = 1e-5;
const MAX_OBJECTS: usize = 32;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Scene {
    Still,
    Ripples,
    Dam,
    Baffle,
    Inlet,
}

impl Scene {
    pub const ALL: [Self; 5] = [
        Self::Still,
        Self::Ripples,
        Self::Dam,
        Self::Baffle,
        Self::Inlet,
    ];

    pub fn base_depth(self) -> f32 {
        match self {
            Self::Still => 1.,
            Self::Ripples => 0.6,
            Self::Dam => 0.08,
            Self::Baffle => 0.32,
            Self::Inlet => 0.,
        }
    }

    fn initial_depth(self, depth: f32, x: f32, z: f32) -> f32 {
        depth
            + match self {
                Self::Ripples => {
                    let r2 = (x - 4.).powi(2) + (z - 4.).powi(2);
                    0.48 * (-r2 / 0.36).exp()
                }
                Self::Dam if x < 3. => 1.1 - 0.08,
                Self::Baffle if x < 2.7 => 0.85 - 0.32,
                _ => 0.,
            }
    }
}

#[derive(Debug, Copy, Clone, Default, PartialEq)]
pub struct Cell {
    /// Depth in metres.
    pub h: f32,
    /// Horizontal velocity along +X and +Z, in m/s.
    pub u: f32,
    pub v: f32,
    pub solid: bool,
}

#[derive(Debug, Copy, Clone, Default, PartialEq)]
pub struct Stats {
    pub step: u64,
    pub substeps: u32,
    /// Magnitude of fluid velocity (m/s).
    pub max_speed: f32,
    /// Largest directional signal speed including gravity waves (m/s).
    pub max_wave_speed: f32,
    pub min_depth: f32,
    pub max_depth: f32,
    /// Volumes in cubic metres. Inflow, outflow and correction accumulate since reset.
    pub volume: f64,
    pub inflow: f64,
    pub outflow: f64,
    pub correction: f64,
    /// Actual volume minus initial volume and net delivered inflow, including roundoff.
    pub error: f64,
}

impl Stats {
    fn measure(&mut self, cells: &[Cell], area: f64) {
        let mut h_sum = 0.;
        let mut speed_squared: f32 = 0.;
        self.min_depth = f32::INFINITY;
        self.max_depth = 0.;
        for c in cells.iter().filter(|c| !c.solid) {
            self.min_depth = self.min_depth.min(c.h);
            self.max_depth = self.max_depth.max(c.h);
            h_sum += f64::from(c.h);
            speed_squared = speed_squared.max(c.u * c.u + c.v * c.v);
        }
        self.max_speed = speed_squared.sqrt();
        self.volume = h_sum * area;
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Error {
    Resolution,
    Geometry,
    Controls,
    Impulse,
    Capacity,
    Stability,
    InvalidState,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Resolution => "网格边长须在 16 到 256 之间",
            Self::Geometry => "挡板范围无效或没有可用水域",
            Self::Controls => "请检查流量、力场和阻尼范围",
            Self::Impulse => "扰动中心、半径或强度无效",
            Self::Capacity => "已达到对象或模拟步数上限",
            Self::Stability => "超过 8 个稳定子步，请降低网格分辨率或重置",
            Self::InvalidState => "水深或速度异常，已保留上一步",
        })
    }
}
impl std::error::Error for Error {}

/// The published grid is immutable during a step. Two scratch grids alternate
/// until a complete fixed step can replace it, including all input accounting.
#[derive(Clone)]
pub struct Simulation {
    scene: Scene,
    n: usize,
    dx: f32,
    cells: Vec<Cell>,
    work: Vec<Cell>,
    next: Vec<Cell>,
    row: Vec<Flux>,
    ports: Ports,
    baffles: Vec<Rect>,
    impulses: Vec<Impulse>,
    initial_volume: f64,
    stats: Stats,
    pub controls: Controls,
}

impl Simulation {
    pub fn new(n: usize, scene: Scene) -> Result<Self, Error> {
        let baffles = match scene {
            Scene::Baffle => &[BAFFLE][..],
            _ => &[],
        };
        Self::with_baffles(n, scene, baffles)
    }

    /// Replace the preset's static baffles. Each cell is classified by its centre.
    pub fn with_baffles(n: usize, scene: Scene, baffles: &[Rect]) -> Result<Self, Error> {
        Self::with_depth(n, scene, scene.base_depth(), baffles)
    }

    /// Change the background water level while preserving the preset height offsets.
    pub fn with_depth(n: usize, scene: Scene, depth: f32, baffles: &[Rect]) -> Result<Self, Error> {
        if !(0.0..=2.).contains(&depth) {
            return Err(Error::Controls);
        }
        if !(16..=256).contains(&n) {
            return Err(Error::Resolution);
        }
        if baffles.len() > MAX_OBJECTS {
            return Err(Error::Capacity);
        }
        let dx = WIDTH / n as f32;
        let baffles = baffles
            .iter()
            .map(|rect| rect.snap(n, dx))
            .collect::<Result<Vec<_>, _>>()?;
        let mut cells = Vec::with_capacity(n * n);
        let mut ports = Ports::default();
        for j in 0..n {
            for i in 0..n {
                let x = (i as f32 + 0.5) * dx;
                let z = (j as f32 + 0.5) * dx;
                let solid = baffles.iter().any(|b| b.contains(x, z));
                let h = if solid {
                    0.
                } else {
                    ports.register(cells.len(), x, z);
                    scene.initial_depth(depth, x, z)
                };
                cells.push(Cell {
                    h,
                    solid,
                    ..Cell::default()
                });
            }
        }
        if cells.iter().all(|c| c.solid) {
            return Err(Error::Geometry);
        }
        let mut stats = Stats {
            max_wave_speed: max_wave_speed(&cells),
            ..Stats::default()
        };
        stats.measure(&cells, f64::from(dx).powi(2));
        Ok(Self {
            scene,
            n,
            dx,
            work: cells.clone(),
            next: cells.clone(),
            cells,
            ports,
            baffles,
            row: vec![Flux::default(); n],
            impulses: Vec::new(),
            initial_volume: stats.volume,
            stats,
            controls: Controls::preset(scene),
        })
    }

    pub fn scene(&self) -> Scene {
        self.scene
    }
    pub fn n(&self) -> usize {
        self.n
    }
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
    /// Actual obstacle faces snapped to grid edges, in metres.
    pub fn baffles(&self) -> &[Rect] {
        &self.baffles
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }

    /// Queue a radial velocity impulse in m/s. Only a successful step consumes it.
    pub fn disturb(&mut self, x: f32, z: f32, radius: f32, strength: f32) -> Result<(), Error> {
        if self.impulses.len() >= MAX_OBJECTS {
            return Err(Error::Capacity);
        }
        if !(0.0..=WIDTH).contains(&x)
            || !(0.0..=WIDTH).contains(&z)
            || !(self.dx..=WIDTH).contains(&radius)
            || !(-8.0..=8.0).contains(&strength)
        {
            return Err(Error::Impulse);
        }
        self.impulses.push(Impulse {
            x,
            z,
            radius,
            strength,
        });
        Ok(())
    }

    pub fn step(&mut self) -> Result<(), Error> {
        self.step_with_feedback(&[])
    }

    /// Apply at most 1024 horizontal point impulses from the last published
    /// state, then advance one fixed step. Retry on failure with the same inputs.
    pub fn step_with_feedback(&mut self, feedback: &[PointImpulse]) -> Result<(), Error> {
        self.controls.validate()?;
        let mut stats = self.stats;
        stats.step = stats.step.checked_add(1).ok_or(Error::Capacity)?;
        stats.substeps = 0;
        self.work.copy_from_slice(&self.cells);
        self.apply_feedback(feedback)?;
        let area = f64::from(self.dx).powi(2);
        self.ports
            .exchange(&mut self.work, area, &self.controls, &mut stats);
        for impulse in &self.impulses {
            impulse.apply(&mut self.work, self.n, self.dx);
        }
        self.controls.accelerate(&mut self.work);

        let mut speed = max_wave_speed(&self.work);
        let mut remaining = DT;
        while remaining > 0. {
            if stats.substeps == MAX_SUBSTEPS {
                return Err(Error::Stability);
            }
            // A single directional bound covers both axes of the unsplit update.
            let dt = if speed > 0. {
                remaining.min(0.47 * self.dx / speed)
            } else {
                remaining
            };
            speed = transport(
                &self.work,
                &mut self.next,
                &mut self.row,
                dt / self.dx,
                area,
                &mut stats.correction,
            )?;
            std::mem::swap(&mut self.work, &mut self.next);
            remaining -= dt;
            stats.substeps += 1;
        }
        stats.measure(&self.work, area);
        stats.max_wave_speed = speed;
        stats.error = stats.volume - (self.initial_volume + stats.inflow - stats.outflow);
        std::mem::swap(&mut self.cells, &mut self.work);
        self.stats = stats;
        self.impulses.clear();
        Ok(())
    }
}
