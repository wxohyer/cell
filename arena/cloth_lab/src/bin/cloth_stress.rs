//! CPU-only batch benchmark. No renderer, device submissions, or GPU timings.

use std::{
    process::ExitCode,
    time::{Duration, Instant},
};

use cloth_lab::{
    batch::Batch,
    clock::STEP_SECONDS,
    sim::{Fabric, Preset, Simulation},
};

const HEADER: &str = "preset,fabric,instances,warmup,steps,p50_ms,p95_ms,p99_ms,peak_candidates,total_projections,rollbacks,overflows,checksum,contact_enabled,workers_requested,workers_used";
const HELP: &str = "\
cloth_stress [--instances 1|4|16] [--workers 1|2|4|8] [--warmup 0..1800] [--steps 1..3600]
             [--preset sewn|fold|coupled] [--fabric satin|cotton] [--no-contact]

Defaults: sewn, satin, 1 instance, 1 worker, 70 warmup and 120 timed ticks.
Each sample is elapsed wall time around CPU simulation of every instance for
one 1/60 s tick, including worker coordination. Workers are limited by the
instance count. There is no rendering, GPU work, or frame-rate estimate.
CSV total_projections excludes warmup; peak_candidates, rollbacks and overflows
cover the entire run. The digest hashes exact state bits after each measured
tick, in fixed tick/instance/vertex order, outside the timing interval.
--no-contact bypasses deformable contact only, not the Sewn capsule.
";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Config {
    instances: usize,
    workers: usize,
    warmup: u32,
    steps: u32,
    preset: Preset,
    fabric: Fabric,
    contact_enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            instances: 1,
            workers: 1,
            warmup: 70,
            steps: 120,
            preset: Preset::Sewn,
            fabric: Fabric::Satin,
            contact_enabled: true,
        }
    }
}

impl Config {
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Self>, String> {
        let mut c = Self::default();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} requires a value"));
            match arg.as_str() {
                "-h" | "--help" => return Ok(None),
                "--instances" => {
                    c.instances = match value()?.as_str() {
                        "1" => 1,
                        "4" => 4,
                        "16" => 16,
                        _ => return Err("--instances must be 1, 4, or 16".into()),
                    };
                }
                "--workers" => {
                    c.workers = match value()?.as_str() {
                        "1" => 1,
                        "2" => 2,
                        "4" => 4,
                        "8" => 8,
                        _ => return Err("--workers must be 1, 2, 4, or 8".into()),
                    };
                }
                "--warmup" => c.warmup = count(&value()?, &arg, 0, 1800)?,
                "--steps" => c.steps = count(&value()?, &arg, 1, 3600)?,
                "--preset" => {
                    c.preset = match value()?.as_str() {
                        "sewn" => Preset::Sewn,
                        "fold" => Preset::Fold,
                        "coupled" => Preset::Coupled,
                        _ => return Err("--preset must be sewn, fold, or coupled".into()),
                    };
                }
                "--fabric" => {
                    c.fabric = match value()?.as_str() {
                        "satin" => Fabric::Satin,
                        "cotton" => Fabric::Cotton,
                        _ => return Err("--fabric must be satin or cotton".into()),
                    };
                }
                "--no-contact" => c.contact_enabled = false,
                _ => return Err(format!("unknown option: {arg}")),
            }
        }
        Ok(Some(c))
    }

    fn preset_name(self) -> &'static str {
        match self.preset {
            Preset::Sewn => "sewn",
            Preset::Fold => "fold",
            Preset::Coupled => "coupled",
            _ => unreachable!("CLI accepts only the three stress presets"),
        }
    }

    fn fabric_name(self) -> &'static str {
        match self.fabric {
            Fabric::Satin => "satin",
            Fabric::Cotton => "cotton",
        }
    }
}

fn count(s: &str, flag: &str, min: u32, max: u32) -> Result<u32, String> {
    s.parse::<u32>()
        .ok()
        .filter(|v| (min..=max).contains(v))
        .ok_or_else(|| format!("{flag} must be an integer in {min}..={max}"))
}

struct Digest(u64);

impl Digest {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    fn bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(Self::PRIME);
        }
    }

    fn number(&mut self, value: u64) {
        self.bytes(&value.to_le_bytes());
    }

    fn float(&mut self, value: f32) {
        self.bytes(&value.to_bits().to_le_bytes());
    }

    fn optional(&mut self, value: Option<impl FnOnce(&mut Self)>) {
        self.bytes(&[u8::from(value.is_some())]);
        if let Some(hash) = value {
            hash(self);
        }
    }

    fn state(&mut self, sim: &Simulation) -> bool {
        self.number(sim.positions.len() as u64);
        let mut finite = true;
        for p in &sim.positions {
            finite &= p.is_finite();
            self.float(p.x);
            self.float(p.y);
            self.float(p.z);
        }
        let (candidates, projections, overflows) = sim.self_contact_metrics();
        self.number(candidates as u64);
        self.number(projections);
        self.number(u64::from(overflows));
        self.number(u64::from(sim.rollbacks()));
        self.optional(
            sim.volume_ratio()
                .map(|ratio| move |h: &mut Self| h.float(ratio)),
        );
        self.optional(sim.coupled_heights().map(|(cloth, jelly)| {
            move |h: &mut Self| {
                h.float(cloth);
                h.float(jelly);
            }
        }));
        self.optional(sim.sewn_seam_metrics().map(|m| {
            move |h: &mut Self| {
                h.number(m.pairs as u64);
                h.float(m.max_length_error);
                h.float(m.mean_length_error);
            }
        }));
        self.optional(sim.capsule_pose().map(|pose| {
            move |h: &mut Self| {
                for x in pose.center.to_array() {
                    h.float(x);
                }
                h.float(pose.radius);
                h.float(pose.half_segment);
            }
        }));
        finite
    }
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Totals {
    peak_candidates: usize,
    projections: u64,
    rollbacks: u64,
    overflows: u64,
}

impl Totals {
    fn read<'a>(sims: impl IntoIterator<Item = &'a Simulation>) -> Self {
        let mut sum = Self::default();
        for sim in sims {
            let (candidates, projections, overflows) = sim.self_contact_metrics();
            sum.peak_candidates = sum.peak_candidates.max(candidates);
            sum.projections += projections;
            sum.rollbacks += u64::from(sim.rollbacks());
            sum.overflows += u64::from(overflows);
        }
        sum
    }
}

struct Bench {
    p50: Duration,
    p95: Duration,
    p99: Duration,
    totals: Totals,
    measured_projections: u64,
    digest: u64,
    finite: bool,
    workers_used: usize,
}

fn percentile(samples: &[Duration], pct: usize) -> Duration {
    samples[(samples.len() * pct).div_ceil(100) - 1]
}

fn bench(config: Config) -> Result<Bench, String> {
    let sims = (0..config.instances)
        .map(|_| {
            Simulation::with_self_contact(config.preset, config.fabric, config.contact_enabled)
        })
        .collect::<Vec<_>>();
    let mut batch = Batch::new(sims, config.workers)?;

    for _ in 0..config.warmup {
        batch.step(STEP_SECONDS)?;
    }
    let before = Totals::read(batch.sims());
    let mut samples = Vec::with_capacity(config.steps as usize);
    let mut digest = Digest(Digest::OFFSET);
    digest.bytes(b"cloth_stress/m6/v1\0");
    digest.bytes(config.preset_name().as_bytes());
    digest.bytes(config.fabric_name().as_bytes());
    digest.number(config.instances as u64);
    digest.number(u64::from(config.warmup));
    digest.number(u64::from(config.steps));
    digest.bytes(&[u8::from(config.contact_enabled)]);
    let mut finite = true;
    for i in 0..config.steps {
        let start = Instant::now();
        batch.step(STEP_SECONDS)?;
        let elapsed = start.elapsed();
        samples.push(elapsed);

        digest.number(u64::from(i));
        for sim in batch.sims() {
            finite &= digest.state(sim);
        }
    }
    samples.sort_unstable();
    let totals = Totals::read(batch.sims());
    Ok(Bench {
        p50: percentile(&samples, 50),
        p95: percentile(&samples, 95),
        p99: percentile(&samples, 99),
        measured_projections: totals.projections.saturating_sub(before.projections),
        totals,
        digest: digest.0,
        finite,
        workers_used: batch.workers(),
    })
}

fn main() -> ExitCode {
    let config = match Config::parse(std::env::args().skip(1)) {
        Ok(Some(c)) => c,
        Ok(None) => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("{err}\n{HELP}");
            return ExitCode::from(2);
        }
    };
    let b = match bench(config) {
        Ok(b) => b,
        Err(error) => {
            eprintln!("cloth_stress: {error}");
            return ExitCode::from(1);
        }
    };
    let ms = |t: Duration| t.as_secs_f64() * 1_000.0;
    println!("{HEADER}");
    println!(
        "{},{},{},{},{},{:.6},{:.6},{:.6},{},{},{},{},{:016x},{},{},{}",
        config.preset_name(),
        config.fabric_name(),
        config.instances,
        config.warmup,
        config.steps,
        ms(b.p50),
        ms(b.p95),
        ms(b.p99),
        b.totals.peak_candidates,
        b.measured_projections,
        b.totals.rollbacks,
        b.totals.overflows,
        b.digest,
        config.contact_enabled,
        config.workers,
        b.workers_used,
    );
    if !b.finite || b.totals.rollbacks != 0 || b.totals.overflows != 0 {
        eprintln!("invalid benchmark trajectory: finite={}", b.finite);
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Option<Config>, String> {
        Config::parse(s.split_ascii_whitespace().map(ToOwned::to_owned))
    }

    #[test]
    fn parser_defaults_and_blocks_invalid_counts() {
        assert_eq!(parse("").unwrap(), Some(Config::default()));
        let custom =
            parse("--instances 16 --warmup 0 --steps 1 --preset fold --fabric cotton --no-contact")
                .unwrap()
                .unwrap();
        assert_eq!(custom.instances, 16);
        assert_eq!(custom.workers, 1);
        assert_eq!(parse("--workers 8").unwrap().unwrap().workers, 8);
        assert!(parse("--workers 0").is_err());
        assert!(parse("--workers 7").is_err());
        assert_eq!(custom.warmup, 0);
        assert_eq!(custom.steps, 1);
        assert_eq!(custom.preset, Preset::Fold);
        assert_eq!(custom.fabric, Fabric::Cotton);
        assert!(!custom.contact_enabled);
        for bad in [
            "--instances 3",
            "--warmup",
            "--warmup 1801",
            "--steps -4",
            "--steps 0",
            "--steps 3601",
            "--preset jelly",
            "--fabric nylon",
            "--wat",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn percentile_is_nearest_rank() {
        let samples: Vec<_> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(percentile(&samples, 50), Duration::from_millis(50));
        assert_eq!(percentile(&samples, 95), Duration::from_millis(95));
        assert_eq!(percentile(&samples, 99), Duration::from_millis(99));
        assert_eq!(percentile(&samples[..1], 99), Duration::from_millis(1));
    }

    #[test]
    fn digest_is_timing_independent_but_changes_if_snapshot_changes() {
        let c = parse("--warmup 1 --steps 2 --no-contact").unwrap().unwrap();
        let a = bench(c).unwrap();
        let b = bench(c).unwrap();
        assert!(a.finite && b.finite);
        assert_eq!(a.digest, b.digest);
        assert_eq!(a.totals, b.totals);
        assert_eq!(a.totals, Totals::default());
        let mut sim = Simulation::new(Preset::Sewn);
        let mut before = Digest(Digest::OFFSET);
        let mut after = Digest(Digest::OFFSET);
        assert!(before.state(&sim));
        sim.positions[0].z += 0.01;
        assert!(after.state(&sim));
        assert_ne!(before.0, after.0);
    }
}
