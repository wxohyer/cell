//! Native headless timing harness. No files are written by the executable.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), cell_fluid::Error> {
    use cell_fluid::{Scene, Simulation};
    use std::time::Instant;
    const WARMUP: usize = 60;
    const COUNT: usize = 600;
    for scene in [Scene::Baffle, Scene::Ripples] {
        for n in [64, 128, 256] {
            let mut sim = Simulation::new(n, scene)?;
            let mut micros = Vec::with_capacity(COUNT);
            let mut steps = 0;
            let mut max_error = 0_f64;
            for i in 0..(WARMUP + COUNT) {
                if scene == Scene::Ripples && i % 120 == 60 {
                    sim.disturb(4., 4., 0.9, 1.8)?;
                }
                let before = Instant::now();
                sim.step()?;
                let elapsed = before.elapsed();
                if i >= WARMUP {
                    micros.push(elapsed.as_secs_f64() * 1e6);
                    steps += sim.stats().substeps;
                    max_error = max_error.max(sim.stats().error.abs());
                }
            }
            micros.sort_unstable_by(f64::total_cmp);
            println!(
                "{scene:?} {n}²: {COUNT} steps, mean substeps {:.2}, P50 {:.1} μs, P95 {:.1} μs, max |volume error| {:.3e} m³",
                steps as f64 / COUNT as f64,
                micros[COUNT / 2 - 1],
                micros[COUNT * 95 / 100 - 1],
                max_error
            );
        }
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn main() {}
