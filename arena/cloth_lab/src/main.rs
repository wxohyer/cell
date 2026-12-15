use cloth_lab::{
    clock::STEP_SECONDS,
    sim::{AIRBAG_MAX_TARGET, AIRBAG_MIN_TARGET, Fabric, Preset, Simulation},
    stress::{StressComparison, StressConfig},
};
use std::{path::PathBuf, time::Instant};

#[cfg(feature = "viewer")]
mod native;
#[cfg(feature = "viewer")]
mod stress_window;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Cpu,
    Gpu,
    Compare,
}

#[derive(Clone, Copy, Debug)]
struct Scene {
    preset: Preset,
    fabric: Fabric,
    contact: bool,
    collider: bool,
    pressure: Option<f32>,
    jelly_press: bool,
}

impl Scene {
    fn simulation(self) -> Simulation {
        let mut simulation = Simulation::with_self_contact(self.preset, self.fabric, self.contact);
        if self.preset == Preset::Sewn {
            simulation.set_collider_enabled(self.collider);
        }
        if let Some(target) = self.pressure {
            let accepted = simulation.set_pressure_target(target);
            debug_assert!(accepted, "validated pressure target rejected by airbag");
        }
        if self.jelly_press {
            assert!(simulation.set_jelly_press_enabled(true));
        }
        simulation
    }
}

enum Mode {
    Window(Scene, Option<usize>, bool),
    Stress {
        config: StressConfig,
        steps: Option<usize>,
        image: Option<PathBuf>,
        max_frames: Option<usize>,
    },
    LiveCapture {
        scene: Scene,
        steps: u32,
        image: PathBuf,
    },
    Headless {
        scene: Scene,
        backend: Backend,
        steps: usize,
        image: Option<PathBuf>,
    },
}

fn options(mut args: impl Iterator<Item = String>) -> Result<Option<Mode>, String> {
    let mut headless = None;
    let mut scene = Scene {
        preset: Preset::Drape,
        fabric: Fabric::Satin,
        contact: true,
        collider: true,
        pressure: None,
        jelly_press: false,
    };
    let mut backend = Backend::Cpu;
    let mut image = None;
    let mut max_frames = None;
    let mut live_gpu = false;
    let mut no_fold_contact = false;
    let mut no_coupling = false;
    let mut no_layer_contact = false;
    let mut no_collider = false;
    let mut stress = false;
    let mut stress_config = StressConfig::default();
    let mut stress_config_used = false;
    let mut scene_selected = false;
    while let Some(flag) = args.next() {
        scene_selected |= matches!(
            flag.as_str(),
            "--preset"
                | "--fabric"
                | "--backend"
                | "--live-gpu"
                | "--no-self-contact"
                | "--no-coupling"
                | "--no-layer-contact"
                | "--no-collider"
                | "--pressure-ratio"
                | "--jelly-press"
        );
        match flag.as_str() {
            "--stress" => stress = true,
            "--jelly-press" => scene.jelly_press = true,
            "--instances" => {
                stress_config.instances = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--instances requires 1, 4 or 16")?;
                stress_config_used = true;
            }
            "--workers" => {
                stress_config.workers = args
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--workers requires 1, 2, 4 or 8")?;
                stress_config_used = true;
            }
            "--help" | "-h" => return Ok(None),
            "--preset" => {
                scene.preset = match args.next().as_deref() {
                    Some("drape") => Preset::Drape,
                    Some("jelly") => Preset::Jelly,
                    Some("fold") => Preset::Fold,
                    Some("airbag") => Preset::Airbag,
                    Some("coupled") => Preset::Coupled,
                    Some("sewn") => Preset::Sewn,
                    Some("crumple") => Preset::Crumple,
                    Some("floor-drop") => Preset::FloorDrop,
                    _ => {
                        return Err(
                            "preset must be drape, jelly, fold, airbag, coupled, or sewn".into(),
                        );
                    }
                };
            }
            "--backend" => {
                backend = match args.next().as_deref() {
                    Some("cpu") => Backend::Cpu,
                    Some("gpu") => Backend::Gpu,
                    Some("compare") => Backend::Compare,
                    _ => return Err("backend must be cpu, gpu, or compare".into()),
                };
            }
            "--no-self-contact" => no_fold_contact = true,
            "--no-coupling" => no_coupling = true,
            "--no-layer-contact" => no_layer_contact = true,
            "--no-collider" => no_collider = true,
            "--pressure-ratio" => {
                scene.pressure = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|p| (AIRBAG_MIN_TARGET..=AIRBAG_MAX_TARGET).contains(p))
                        .ok_or("pressure-ratio must be finite and between 0.60 and 1.45")?,
                );
            }
            "--live-gpu" => live_gpu = true,
            "--fabric" => {
                scene.fabric = match args.next().as_deref() {
                    Some("satin") => Fabric::Satin,
                    Some("cotton") => Fabric::Cotton,
                    _ => return Err("fabric must be satin or cotton".into()),
                };
            }
            "--steps" => {
                headless = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .filter(|n| *n <= 36_000)
                        .ok_or("steps must be between 0 and 36000")?,
                );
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
    if stress {
        if scene_selected {
            return Err("--stress is a matched Sewn CPU fixture; omit preset/material/collision/backend options".into());
        }
        if max_frames.is_some() && (headless.is_some() || image.is_some()) {
            return Err(
                "stress --window-frames cannot be combined with --steps or --capture".into(),
            );
        }
        if headless.is_some_and(|ticks| ticks > 1200) {
            return Err("stress --steps must be between 0 and 1200".into());
        }
        let steps = headless.or_else(|| image.is_some().then_some(112));
        return Ok(Some(Mode::Stress {
            config: stress_config.validate()?,
            steps,
            image,
            max_frames,
        }));
    }
    if stress_config_used {
        return Err("--instances and --workers require --stress".into());
    }
    if no_fold_contact && scene.preset != Preset::Fold {
        return Err("--no-self-contact is only available for the fold preset".into());
    }
    if no_coupling && scene.preset != Preset::Coupled {
        return Err("--no-coupling is only available for the coupled preset".into());
    }
    if scene.jelly_press && scene.preset != Preset::Jelly {
        return Err("--jelly-press is only available for the jelly preset".into());
    }
    if scene.pressure.is_some() && scene.preset != Preset::Airbag {
        return Err("--pressure-ratio is only available for the airbag preset".into());
    }
    if (no_layer_contact || no_collider) && scene.preset != Preset::Sewn {
        return Err(
            "--no-layer-contact and --no-collider are only available for the sewn preset".into(),
        );
    }
    scene.contact = !no_fold_contact && !no_coupling && !no_layer_contact;
    scene.collider = !no_collider;
    if live_gpu {
        if scene.preset != Preset::Drape || backend != Backend::Cpu {
            return Err("--live-gpu is a separate drape viewer mode; omit --backend".into());
        }
        if let Some(image) = image {
            let steps = headless.unwrap_or(60);
            if max_frames.is_some() || steps > 240 {
                return Err(
                    "GPU live capture allows at most 240 ticks, without --window-frames".into(),
                );
            }
            return Ok(Some(Mode::LiveCapture {
                scene,
                steps: steps as u32,
                image,
            }));
        }
        if headless.is_some() {
            return Err("--live-gpu --steps requires --capture".into());
        }
        return Ok(Some(Mode::Window(scene, max_frames, true)));
    }
    if backend != Backend::Cpu {
        if scene.preset != Preset::Drape || max_frames.is_some() {
            return Err("GPU and compare backends currently support only headless drape".into());
        }
        let steps = headless.unwrap_or(60);
        if steps > 240 {
            return Err("GPU validation is limited to 240 ticks per invocation".into());
        }
        return Ok(Some(Mode::Headless {
            scene,
            backend,
            steps,
            image,
        }));
    }
    if max_frames.is_some() && (headless.is_some() || image.is_some()) {
        return Err("--window-frames cannot be combined with --steps or --capture".into());
    }
    Ok(Some(match (headless, image) {
        (None, None) => Mode::Window(scene, max_frames, false),
        (steps, image) => Mode::Headless {
            scene,
            backend,
            steps: steps.unwrap_or(240),
            image,
        },
    }))
}

fn run_cpu(mut sim: Simulation, steps: usize) -> Result<Simulation, String> {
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
    let (candidates, contacts, overflows) = sim.self_contact_metrics();
    println!(
        "backend=CPU preset={:?} fabric={:?} ticks={steps} vertices={} triangles={} finite={finite} cpu_p95_ms={p95:.4} rollbacks={} volume_ratio={:?} self_contact={} coupling={} pressure_target={:?} peak_candidates={candidates} contact_projections={contacts} overflows={overflows}",
        sim.preset(),
        sim.fabric(),
        sim.positions.len(),
        sim.triangles.len(),
        sim.rollbacks(),
        sim.volume_ratio(),
        sim.self_contact_enabled(),
        sim.coupling_enabled(),
        sim.pressure_target(),
    );
    if let (Some(y), Some((height, min_tet))) = (sim.jelly_platen_y(), sim.jelly_press_metrics()) {
        println!(
            "jelly_press platen_y_m={y:.5} height_m={height:.5} min_signed_tet_ratio={min_tet:.6}"
        );
    }
    if let Some((cloth_mid_y, jelly_mean_y)) = sim.coupled_heights() {
        println!("coupled_fixture cloth_mid_y_m={cloth_mid_y:.5} jelly_mean_y_m={jelly_mean_y:.5}");
    }
    if let (Some(pose), Some(seam)) = (sim.capsule_pose(), sim.sewn_seam_metrics()) {
        println!(
            "sewn_fixture collider={} layer_contact={} capsule_center_m=({:.4},{:.4},{:.4}) stitch_pairs={} max_stitch_error_m={:.6} mean_stitch_error_m={:.6}",
            sim.collider_enabled(),
            sim.self_contact_enabled(),
            pose.center.x,
            pose.center.y,
            pose.center.z,
            seam.pairs,
            seam.max_length_error,
            seam.mean_length_error
        );
    }
    if let Some(touching) = sim.floor_drop_touching() {
        println!(
            "floor_drop touching_nodes={touching}/{}",
            sim.positions.len()
        );
    }
    if !finite || sim.rollbacks() > 0 {
        return Err("reference run did not stay valid on every tick".into());
    }
    Ok(sim)
}

#[cfg(feature = "viewer")]
fn write_png(sim: &Simulation, path: &std::path::Path) -> Result<(), String> {
    let rgba = pollster::block_on(cloth_lab::view::capture(sim, CAPTURE_WIDTH, CAPTURE_HEIGHT))?;
    write_png_pixels(&rgba, path)
}

#[cfg(feature = "viewer")]
const CAPTURE_WIDTH: u32 = 1120;
#[cfg(feature = "viewer")]
const CAPTURE_HEIGHT: u32 = 720;

#[cfg(feature = "viewer")]
fn write_png_pixels(rgba: &[u8], path: &std::path::Path) -> Result<(), String> {
    if rgba.len() != (CAPTURE_WIDTH * CAPTURE_HEIGHT * 4) as usize {
        return Err("offscreen readback did not return the expected byte count".into());
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(file), CAPTURE_WIDTH, CAPTURE_HEIGHT);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(rgba))
        .map_err(|e| e.to_string())?;
    println!("capture={}", path.display());
    Ok(())
}

#[cfg(feature = "viewer")]
fn run_gpu(scene: Scene, steps: usize, compare: bool) -> Result<Simulation, String> {
    use cloth_lab::{
        gpu_solver,
        sim::{SPHERE_CENTER, SPHERE_RADIUS},
    };
    let mut out = scene.simulation();
    let start = Instant::now();
    let pos = pollster::block_on(gpu_solver::run(&out, steps))?;
    let wall = start.elapsed().as_secs_f64() * 1000.0;
    if pos.len() != out.positions.len() || !pos.iter().all(|p| p.is_finite()) {
        return Err("GPU returned invalid cloth positions".into());
    }
    let gap = pos
        .iter()
        .map(|x| x.distance(SPHERE_CENTER) - SPHERE_RADIUS)
        .fold(f32::INFINITY, f32::min);
    println!(
        "backend=GPU preset=Drape fabric={:?} ticks={steps} vertices={} min_sphere_gap_m={gap:.6} setup_compute_readback_wall_ms={wall:.2}",
        scene.fabric,
        pos.len()
    );
    if compare {
        let mut aligned = scene.simulation();
        gpu_solver::align_cpu_reference(&mut aligned)?;
        for _ in 0..steps {
            aligned.step(STEP_SECONDS);
        }
        let ordinary = run_cpu(scene.simulation(), steps)?;
        for (kind, cpu) in [("colored_order", aligned), ("default_order", ordinary)] {
            if cpu.rollbacks() > 0 {
                return Err("CPU comparison rolled back".into());
            }
            let d = pos.iter().zip(&cpu.positions).map(|(a, b)| a.distance(*b));
            let max = d.clone().fold(0.0_f32, f32::max);
            let rms = (d.map(|x| f64::from(x).powi(2)).sum::<f64>() / pos.len() as f64).sqrt();
            println!("comparison={kind} rms_m={rms:.8} max_m={max:.8}");
        }
    }
    out.positions = pos;
    Ok(out)
}

fn run() -> Result<(), String> {
    match options(std::env::args().skip(1))? {
        None => {
            println!(
                "cloth_lab [--preset drape|jelly|fold|airbag|coupled|sewn|crumple|floor-drop] [--fabric satin|cotton] [--backend cpu|gpu|compare | --live-gpu] [--steps N] [--capture output.png] [--no-self-contact | --no-coupling | --no-layer-contact] [--no-collider] [--pressure-ratio 0.60..1.45 | --jelly-press] [--window-frames N]"
            );
            println!(
                "1–6 preset • H contact on/off • J sewn collider • Up/Down airbag target • Space pause • N single step • R reset • M fabric • G drape backend • C camera"
            );
            println!(
                "cloth_lab --stress [--instances 1|4|16] [--workers 1|2|4|8] [--steps 0..1200] [--capture output.png] [--window-frames N]"
            );
            Ok(())
        }
        Some(Mode::Stress {
            config,
            steps,
            image,
            max_frames,
        }) => {
            if let Some(steps) = steps {
                #[cfg(not(feature = "viewer"))]
                if image.is_some() {
                    return Err("stress capture requires the viewer feature".into());
                }
                let mut model = StressComparison::new(config)?;
                for _ in 0..steps {
                    model.step()?;
                }
                model.print_summary();
                #[cfg(feature = "viewer")]
                if let Some(path) = image {
                    let pixels = pollster::block_on(cloth_lab::view::capture_stress(
                        &model,
                        CAPTURE_WIDTH,
                        CAPTURE_HEIGHT,
                    ))?;
                    write_png_pixels(&pixels, &path)?;
                }
                Ok(())
            } else {
                #[cfg(feature = "viewer")]
                {
                    stress_window::run(config, max_frames)
                }
                #[cfg(not(feature = "viewer"))]
                {
                    let _ = max_frames;
                    Err("stress window requires the viewer feature; add --steps for a headless comparison".into())
                }
            }
        }
        Some(Mode::Window(scene, max_frames, live_gpu)) => {
            #[cfg(feature = "viewer")]
            return native::run(scene, max_frames, live_gpu);
            #[cfg(not(feature = "viewer"))]
            {
                let _ = (scene, max_frames, live_gpu);
                Err("this build has no viewer; use --steps or enable the viewer feature".into())
            }
        }
        Some(Mode::LiveCapture {
            scene,
            steps,
            image,
        }) => {
            #[cfg(feature = "viewer")]
            {
                let sim = scene.simulation();
                let pixels = pollster::block_on(cloth_lab::view::capture_live_gpu(
                    &sim,
                    steps,
                    CAPTURE_WIDTH,
                    CAPTURE_HEIGHT,
                ))?;
                println!("live_gpu ticks={steps} particle_readbacks=0 output=image_only");
                write_png_pixels(&pixels, &image)
            }
            #[cfg(not(feature = "viewer"))]
            {
                let _ = (scene, steps, image);
                Err("GPU live capture requires the viewer feature".into())
            }
        }
        Some(Mode::Headless {
            scene,
            backend,
            steps,
            image,
        }) => {
            #[cfg(not(feature = "viewer"))]
            if image.is_some() || backend != Backend::Cpu {
                return Err("capture and GPU backends require the viewer feature".into());
            }
            if backend == Backend::Cpu {
                let sim = run_cpu(scene.simulation(), steps)?;
                #[cfg(feature = "viewer")]
                if let Some(path) = image {
                    write_png(&sim, &path)?;
                }
                #[cfg(not(feature = "viewer"))]
                drop(sim);
            } else {
                #[cfg(feature = "viewer")]
                {
                    let sim = run_gpu(scene, steps, backend == Backend::Compare)?;
                    if let Some(path) = image {
                        write_png(&sim, &path)?;
                    }
                }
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
    fn stress_options_are_scoped_and_bounded() {
        assert!(matches!(
            parse("--stress --instances 16 --workers 8 --capture demo.png"),
            Ok(Some(Mode::Stress {
                config: StressConfig {
                    instances: 16,
                    workers: 8
                },
                steps: Some(112),
                ..
            }))
        ));
        assert!(matches!(
            parse("--stress --window-frames 2"),
            Ok(Some(Mode::Stress {
                steps: None,
                max_frames: Some(2),
                ..
            }))
        ));
        for invalid in [
            "--instances 4",
            "--stress --live-gpu",
            "--stress --preset sewn",
            "--stress --instances 3",
            "--stress --workers 3",
            "--stress --steps 1201",
            "--stress --steps 8 --window-frames 2",
        ] {
            assert!(parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn exact_steps_with_preset() {
        assert!(matches!(
            parse("--steps 1200 --preset jelly"),
            Ok(Some(Mode::Headless {
                scene: Scene {
                    preset: Preset::Jelly,
                    fabric: Fabric::Satin,
                    ..
                },
                backend: Backend::Cpu,
                steps: 1200,
                image: None
            }))
        ));
    }

    #[test]
    fn gpu_is_explicitly_headless_and_fold_toggle_is_scoped() {
        assert!(matches!(
            parse("--backend compare"),
            Ok(Some(Mode::Headless {
                backend: Backend::Compare,
                steps: 60,
                ..
            }))
        ));
        assert!(parse("--preset fold --backend gpu").is_err());
        assert!(parse("--backend gpu --window-frames 3").is_err());
        assert!(parse("--backend gpu --steps 241").is_err());
        assert!(parse("--no-self-contact").is_err());
        assert!(parse("--preset fold --no-self-contact").is_ok());
    }

    #[test]
    fn floor_drop_preset_is_available_offscreen_and_has_self_contact() {
        let Ok(Some(Mode::Headless {
            scene,
            backend: Backend::Cpu,
            steps: 58,
            image: Some(_),
        })) = parse("--preset floor-drop --steps 58 --capture floor-drop.png")
        else {
            panic!("invalid floor drop capture options")
        };
        assert_eq!(scene.preset, Preset::FloorDrop);
        let sim = scene.simulation();
        assert!(sim.self_contact_enabled());
        assert_eq!(sim.floor_drop_touching(), Some(0));
        assert!(parse("--preset floor-drop --backend gpu").is_err());
    }

    #[test]
    fn crumple_preset_opens_in_window_and_cpu_capture_keeps_contacts() {
        assert!(matches!(
            parse("--preset crumple"),
            Ok(Some(Mode::Window(
                Scene {
                    preset: Preset::Crumple,
                    ..
                },
                None,
                false
            )))
        ));
        let Ok(Some(Mode::Headless {
            scene,
            backend: Backend::Cpu,
            steps: 310,
            image: Some(_),
        })) = parse("--preset crumple --steps 310 --capture crumple.png")
        else {
            panic!("invalid crumple capture options")
        };
        assert!(scene.simulation().self_contact_enabled());
        assert!(parse("--preset crumple --backend gpu").is_err());
        assert!(parse("--preset crumple --no-self-contact").is_err());
    }

    #[test]
    fn live_gpu_has_an_explicit_window_and_offscreen_entry() {
        assert!(matches!(
            parse("--live-gpu"),
            Ok(Some(Mode::Window(_, None, true)))
        ));
        assert!(matches!(
            parse("--live-gpu --window-frames 40"),
            Ok(Some(Mode::Window(_, Some(40), true)))
        ));
        assert!(matches!(
            parse("--live-gpu --capture x.png --steps 32"),
            Ok(Some(Mode::LiveCapture { steps: 32, .. }))
        ));
        assert!(parse("--live-gpu --steps 32").is_err());
        assert!(parse("--live-gpu --backend gpu").is_err());
        assert!(parse("--preset jelly --live-gpu").is_err());
        assert!(parse("--live-gpu --capture x.png --steps 241").is_err());
    }

    #[test]
    fn airbag_and_coupling_controls_are_bounded_and_scoped() {
        assert!(
            matches!(parse("--preset airbag --pressure-ratio 1.30 --steps 30"),
            Ok(Some(Mode::Headless { scene: Scene { preset: Preset::Airbag, pressure: Some(p), .. }, .. }))
            if p == 1.30)
        );
        assert!(matches!(
            parse("--preset coupled --no-coupling"),
            Ok(Some(Mode::Window(
                Scene {
                    preset: Preset::Coupled,
                    contact: false,
                    ..
                },
                _,
                false
            )))
        ));
        assert!(parse("--preset airbag --pressure-ratio NaN").is_err());
        assert!(parse("--preset airbag --pressure-ratio 8").is_err());
        assert!(parse("--preset coupled --pressure-ratio 0.8").is_err());
        assert!(parse("--preset airbag --no-coupling").is_err());
        assert!(parse("--preset coupled --no-self-contact").is_err());
        assert!(parse("--preset coupled --live-gpu").is_err());
    }

    #[test]
    fn sewn_has_independent_layer_and_capsule_controls() {
        let options = parse("--preset sewn --steps 40 --no-collider").unwrap();
        assert!(matches!(
            options,
            Some(Mode::Headless {
                scene: Scene {
                    preset: Preset::Sewn,
                    contact: true,
                    collider: false,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            parse("--preset sewn --no-layer-contact"),
            Ok(Some(Mode::Window(
                Scene {
                    preset: Preset::Sewn,
                    contact: false,
                    collider: true,
                    ..
                },
                _,
                false
            )))
        ));
        assert!(parse("--preset fold --no-collider").is_err());
        assert!(parse("--preset sewn --no-self-contact").is_err());
        assert!(parse("--preset sewn --backend gpu").is_err());
    }

    #[test]
    fn rejects_unbounded_or_invalid_input() {
        assert!(parse("--steps 60000000").is_err());
        assert!(parse("--preset car").is_err());
        assert!(parse("--capture").is_err());
    }
}
