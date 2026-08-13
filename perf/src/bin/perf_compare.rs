use std::{env, fs::File, process::ExitCode};

use cell_perf::{Distribution, PerformanceReport};

fn main() -> ExitCode {
    match run() {
        Ok(regression) if regression => ExitCode::from(2),
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool, String> {
    let mut args = env::args().skip(1);
    let baseline_path = args.next().ok_or_else(usage)?;
    let candidate_path = args.next().ok_or_else(usage)?;
    let mut fail_above = None;
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--fail-above" => {
                let value = args.next().ok_or_else(usage)?;
                fail_above = Some(
                    value
                        .parse::<f64>()
                        .map_err(|_| format!("invalid regression percentage '{value}'"))?,
                );
            }
            _ => return Err(format!("unknown argument '{argument}'\n{}", usage())),
        }
    }

    let baseline = read_report(&baseline_path)?;
    let candidate = read_report(&candidate_path)?;
    if baseline.scenario != candidate.scenario {
        return Err(format!(
            "scenario mismatch: '{}' versus '{}'",
            baseline.scenario, candidate.scenario
        ));
    }
    warn_environment_mismatches(&baseline, &candidate);

    println!("scenario: {}", baseline.scenario);
    println!("metric\tbaseline\tcandidate\tdelta");
    let mut primary_regression = false;
    primary_regression |= print_distribution(
        "cpu_frame_ms",
        &baseline.summary.frame_ms,
        &candidate.summary.frame_ms,
        fail_above,
    );
    if let (Some(baseline), Some(candidate)) = (
        baseline.summary.frame_interval_ms.as_ref(),
        candidate.summary.frame_interval_ms.as_ref(),
    ) {
        primary_regression |=
            print_distribution("frame_interval_ms", baseline, candidate, fail_above);
    }
    if let (Some(baseline), Some(candidate)) = (
        baseline.summary.action_frame_ms.as_ref(),
        candidate.summary.action_frame_ms.as_ref(),
    ) {
        primary_regression |=
            print_distribution("action_cpu_frame_ms", baseline, candidate, fail_above);
    }
    for (name, baseline_stage) in &baseline.summary.stages_ms {
        if let Some(candidate_stage) = candidate.summary.stages_ms.get(name) {
            print_distribution(
                &format!("stage.{name}"),
                baseline_stage,
                candidate_stage,
                None,
            );
        }
    }
    for (name, baseline_stage) in &baseline.summary.action_stages_ms {
        if let Some(candidate_stage) = candidate.summary.action_stages_ms.get(name) {
            print_distribution(
                &format!("action_stage.{name}"),
                baseline_stage,
                candidate_stage,
                None,
            );
        }
    }
    Ok(primary_regression)
}

fn print_distribution(
    name: &str,
    baseline: &Distribution,
    candidate: &Distribution,
    fail_above: Option<f64>,
) -> bool {
    let delta = percent_change(baseline.p95, candidate.p95);
    println!(
        "{name}.p95\t{:.4} ms\t{:.4} ms\t{:+.2}%",
        baseline.p95, candidate.p95, delta
    );
    fail_above.is_some_and(|threshold| delta > threshold)
}

fn percent_change(baseline: f64, candidate: f64) -> f64 {
    if baseline.abs() <= f64::EPSILON {
        return if candidate.abs() <= f64::EPSILON {
            0.0
        } else {
            f64::INFINITY
        };
    }
    (candidate - baseline) / baseline * 100.0
}

fn warn_environment_mismatches(baseline: &PerformanceReport, candidate: &PerformanceReport) {
    for key in [
        "os",
        "arch",
        "gpu_name",
        "gpu_backend",
        "window_physical",
        "scale_factor",
        "present_mode",
    ] {
        if baseline.metadata.get(key) != candidate.metadata.get(key) {
            eprintln!(
                "warning: metadata '{key}' differs: {:?} versus {:?}",
                baseline.metadata.get(key),
                candidate.metadata.get(key)
            );
        }
    }
}

fn read_report(path: &str) -> Result<PerformanceReport, String> {
    serde_json::from_reader(File::open(path).map_err(|error| format!("{path}: {error}"))?)
        .map_err(|error| format!("{path}: {error}"))
}

fn usage() -> String {
    "usage: perf_compare <baseline.json> <candidate.json> [--fail-above percent]".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_change_uses_baseline_as_denominator() {
        assert_eq!(percent_change(10.0, 12.0), 20.0);
        assert_eq!(percent_change(10.0, 8.0), -20.0);
    }
}
