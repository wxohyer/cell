use cloth_lab::{
    clock::STEP_SECONDS,
    sim::{Fabric, Preset, Simulation},
};
use std::{path::PathBuf, time::Instant};

#[cfg(feature = "viewer")]
mod native;

enum Mode {
    Window(Preset, Fabric, Option<usize>),
    Headless {
        preset: Preset,
        fabric: Fabric,
        steps: usize,
        image: Option<PathBuf>,
    },
}

fn options(args: impl Iterator<Item = String>) -> Result<Option<Mode>, String> {
    let mut headless = None;
    let mut preset = Preset::Drape;
    let mut fabric = Fabric::Satin;
    let mut image = None;
    let mut max_frames = None;
    let mut args = args.peekable();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--help" | "-h" => return Ok(None),
            "--preset" => {
                preset = match args.next().as_deref() {
                    Some("drape") => Preset::Drape,
                    Some("jelly") => Preset::Jelly,
                    _ => return Err("preset must be drape or jelly".into()),
                };
            }
            "--fabric" => {
                fabric = match args.next().as_deref() {
                    Some("satin") => Fabric::Satin,
                    Some("cotton") => Fabric::Cotton,
                    _ => return Err("fabric must be satin or cotton".into()),
                };
            }
            "--steps" => {
                let steps: usize = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .filter(|n| *n <= 36_000)
                    .ok_or("steps must be between 0 and 36000")?;
                headless = Some(steps);
            }
            "--window-frames" => {
                max_frames = Some(
                    args.next()
                        .and_then(|v| v.parse::<usize>().ok())
                        .filter(|n| (1..=3000).contains(n))
                        .ok_or("window-frames must be between 1 and 3000")?,
                );
            }
            "--capture" => {
                image = Some(PathBuf::from(
                    args.next().ok_or("capture requires an output path")?,
                ));
            }
            _ => return Err(format!("unknown argument: {flag}")),
        }
    }
    if max_frames.is_some() && (headless.is_some() || image.is_some()) {
        return Err("--window-frames cannot be combined with --steps or --capture".into());
    }
    match (headless, image) {
        (None, None) => Ok(Some(Mode::Window(preset, fabric, max_frames))),
        (steps, image) => Ok(Some(Mode::Headless {
            preset,
            fabric,
            steps: steps.unwrap_or(240),
            image,
        })),
    }
}

fn run() -> Result<(), String> {
    match options(std::env::args().skip(1))? {
        None => {
            println!(
                "cloth_lab [--preset drape|jelly] [--fabric satin|cotton] [--steps 0..36000] [--capture output.png] [--window-frames N]"
            );
            println!(
                "1/2 preset • Space pause • N single step • R reset • M fabric • C camera • drag to inspect"
            );
            Ok(())
        }
        Some(Mode::Window(preset, fabric, max_frames)) => {
            #[cfg(feature = "viewer")]
            return native::run(preset, fabric, max_frames);
            #[cfg(not(feature = "viewer"))]
            {
                let _ = (preset, fabric, max_frames);
                Err("this build has no viewer; use --steps or enable the viewer feature".into())
            }
        }
        Some(Mode::Headless {
            preset,
            fabric,
            steps,
            image,
        }) => {
            #[cfg(not(feature = "viewer"))]
            if image.is_some() {
                return Err("capture requires the viewer feature".into());
            }
            let mut sim = Simulation::with_fabric(preset, fabric);
            let mut times = Vec::with_capacity(steps);
            for _ in 0..steps {
                let start = Instant::now();
                sim.step(STEP_SECONDS);
                times.push(start.elapsed().as_secs_f64() * 1e3);
            }
            times.sort_unstable_by(f64::total_cmp);
            let p95 = times
                .get((times.len() * 95).div_ceil(100).saturating_sub(1))
                .copied()
                .unwrap_or(0.0);
            let finite = sim.positions.iter().all(|p| p.is_finite());
            println!(
                "preset={preset:?} fabric={fabric:?} ticks={steps} vertices={} triangles={} finite={finite} cpu_p95_ms={p95:.4} rollbacks={} volume_ratio={:?}",
                sim.positions.len(),
                sim.triangles.len(),
                sim.rollbacks(),
                sim.volume_ratio(),
            );
            if !finite || sim.rollbacks() > 0 {
                return Err("reference run did not stay valid on every tick".into());
            }
            #[cfg(feature = "viewer")]
            if let Some(path) = image {
                // Create exclusively: repeated runs cannot overwrite a user's file accidentally.
                const WIDTH: u32 = 1120;
                const HEIGHT: u32 = 720;
                let rgba = pollster::block_on(cloth_lab::view::capture(&sim, WIDTH, HEIGHT))?;
                if rgba.len() != (WIDTH * HEIGHT * 4) as usize {
                    return Err("offscreen readback did not return the expected byte count".into());
                }
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                    .map_err(|e| format!("create {}: {e}", path.display()))?;
                let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), WIDTH, HEIGHT);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .and_then(|mut writer| writer.write_image_data(&rgba))
                    .map_err(|e| e.to_string())?;
                println!("capture={}", path.display());
            }
            Ok(())
        }
    }
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cloth_lab: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &str) -> Result<Option<Mode>, String> {
        options(args.split_whitespace().map(str::to_owned))
    }
    #[test]
    fn exact_steps_with_preset() {
        assert!(matches!(
            parse("--steps 1200 --preset jelly"),
            Ok(Some(Mode::Headless {
                preset: Preset::Jelly,
                fabric: Fabric::Satin,
                steps: 1200,
                image: None
            }))
        ));
    }
    #[test]
    fn rejects_unbounded_or_invalid_input() {
        assert!(parse("--steps 60000000").is_err());
        assert!(parse("--preset car").is_err());
        assert!(parse("--capture").is_err());
    }
}
