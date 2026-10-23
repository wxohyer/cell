//! Independent-process font probe. F0 binaries/reports are frozen before backend replacement.
//! Run `--help` for bounded inputs. JSONL on stdout; optional complete JSON report.
//! `paint` means CPU Renderer mesh submission, not GPU/window presentation.

#[path = "font_memory_probe/support.rs"]
mod support;

use eui::{FontAtlas, FontManager};
use image::ImageEncoder;
use math::Vec2;
use serde_json::{Value, json};
use std::time::Instant;
use support::{Config, ProbeResult, emit, snapshot};

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            let _ = emit(&json!({"event": "ERROR", "error": error, "pid": std::process::id()}));
            eprintln!("font_memory_probe: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> ProbeResult<()> {
    let Some(config) = Config::parse()? else {
        return Ok(());
    };
    let started = Instant::now();
    emit(&json!({"event":"START", "pid":std::process::id(), "config":config.json()}))?;
    let mut report = support::report::StageReport::new()?;
    let t = Instant::now();
    let mut manager = if config.scenario == "empty" {
        FontManager::empty()
    } else {
        FontManager::new()
    };
    let discovery = if config.fonts == "platform" && config.scenario != "empty" {
        let report = manager.register_system_fonts();
        json!({"registered":report.registered,"skipped":report.skipped,"warnings":report.warnings})
    } else {
        Value::Null
    };
    let directory = json!({"stage":"directory", "duration_us":t.elapsed().as_micros(),
        "elapsed_us":started.elapsed().as_micros(), "stats":snapshot(&manager, None),
        "discovery":discovery});
    let directory_done = Instant::now();
    report.stage(directory, true)?;

    if let Some(path) = &config.font_file {
        let t = Instant::now();
        let bytes = support::read_font(path)?;
        let id = manager
            .register_font_collection_face("Probe Application", &bytes, config.face)
            .map_err(|e| format!("application font registration: {e}"))?;
        report.stage(
            json!({"stage":"register", "duration_us":t.elapsed().as_micros(),
            "elapsed_us":started.elapsed().as_micros(), "face":config.face,
            "file":path, "file_bytes":bytes.len(), "font_id":id.0,
            "stats":snapshot(&manager,None)}),
            true,
        )?;
    }

    let mut atlases = Vec::new();
    let mut has_geometry = false;
    if !matches!(config.scenario.as_str(), "empty" | "directory" | "register") {
        let text = config.text()?;
        let request = config.request();
        let iterations = if config.scenario == "lifecycle" {
            config.cycles
        } else {
            1
        };
        for cycle in 0..iterations {
            let cycle_start = Instant::now();
            // Same manager clone keeps source identity shared across atlas owners.
            // No trim is implicit: default cache retention is part of the baseline.
            for owner in 0..config.atlases {
                let mut atlas = FontAtlas::with_manager(manager.clone());
                atlas.set_scale_factor(config.dpr);
                report.stage(
                    json!({"stage":"atlas_create", "cycle":cycle,"owner":owner,
                    "elapsed_us":started.elapsed().as_micros(),
                    "stats":snapshot(atlas.font_manager(),Some(&atlas))}),
                    false,
                )?;
                let before_raster = atlas.glyph_rasterizations();
                let measure_start = Instant::now();
                let (measured, api) = if config.weight == "regular" && config.style == "normal" {
                    let measured = if let Some(families) = &request.families {
                        atlas.measure_text_with_families(
                            &text,
                            config.size,
                            config.width,
                            families.clone(),
                        )
                    } else {
                        atlas.measure_text_with_role(&text, config.size, config.width, request.role)
                    };
                    (measured, "FontAtlas::measure_text_with_role_or_families")
                } else {
                    let measured = atlas
                        .try_measure_text_size_with_request_and_options(
                            &text,
                            config.size,
                            config.options(),
                            &request,
                        )
                        .map_err(|e| format!("styled measurement: {e}"))?;
                    (
                        measured,
                        "FontAtlas::try_measure_text_size_with_request_and_options",
                    )
                };
                if let Some(error) = atlas.last_error() {
                    return Err(format!("measurement failed: {error}"));
                }
                if !measured.x.is_finite() || !measured.y.is_finite() {
                    return Err("measurement returned nonfinite dimensions".into());
                }
                let measure_us = measure_start.elapsed().as_micros();
                report.stage(
                    json!({"stage":"measure", "cycle":cycle,"owner":owner,
                    "duration_us":measure_us,"elapsed_us":started.elapsed().as_micros(),
                    "directory_to_stage_us":directory_done.elapsed().as_micros(),
                    "api":api,"size":[measured.x,measured.y],
                    "stats":snapshot(atlas.font_manager(),Some(&atlas))}),
                    true,
                )?;
                if config.scenario == "measure" {
                    // Deliberately do not ask for layout/geometry after measurement.
                    atlases.push(atlas);
                    continue;
                }
                let t = Instant::now();
                let layout = atlas
                    .try_layout_text_with_request_and_options(
                        &text,
                        config.size,
                        Vec2::ZERO,
                        config.options(),
                        &request,
                    )
                    .map_err(|e| format!("first layout failed: {e}"))?;
                let layout_us = t.elapsed().as_micros();
                let t = Instant::now();
                support::paint(&mut atlas, &layout)?;
                let paint_us = t.elapsed().as_micros();
                let cumulative_us = directory_done.elapsed().as_micros();
                let added = atlas.glyph_rasterizations() - before_raster;
                if config.scenario == "ladder"
                    && (added != config.unique as u64 || layout.glyphs.len() != config.unique)
                {
                    return Err(format!(
                        "ladder needs {} unique valid glyphs; observed {added} rasters and {} quads",
                        config.unique,
                        layout.glyphs.len()
                    ));
                }
                report.stage(
                    json!({"stage":"first_layout_and_cpu_paint", "cycle":cycle,"owner":owner,
                    "layout_us":layout_us,"paint_us":paint_us,
                    "directory_to_first_paint_us":cumulative_us,
                    "elapsed_us":started.elapsed().as_micros(),
                    "stats":snapshot(atlas.font_manager(),Some(&atlas))}),
                    true,
                )?;
                // Geometry serialization and optional image I/O are outside first-paint timing.
                if cycle == 0 && owner == 0 {
                    report.geometry(support::geometry(&text, &layout))?;
                    has_geometry = true;
                    if let Some(path) = &config.atlas_png {
                        let (w, h) = atlas.texture_dimensions();
                        let file = support::new_output(path)?;
                        image::codecs::png::PngEncoder::new(file)
                            .write_image(atlas.texture_data(), w, h, image::ExtendedColorType::L8)
                            .map_err(|e| format!("atlas PNG: {e}"))?;
                    }
                }
                let mut durations = Vec::with_capacity(config.repeat);
                for _ in 0..config.repeat {
                    let t = Instant::now();
                    let repeat_layout = atlas
                        .try_layout_text_with_request_and_options(
                            &text,
                            config.size,
                            Vec2::ZERO,
                            config.options(),
                            &request,
                        )
                        .map_err(|e| format!("repeated layout failed: {e}"))?;
                    support::paint(&mut atlas, &repeat_layout)?;
                    durations.push(t.elapsed().as_micros());
                }
                report.stage(
                    json!({"stage":"repeat_layout_and_cpu_paint", "cycle":cycle,"owner":owner,
                    "durations_us":durations,"elapsed_us":started.elapsed().as_micros(),
                    "stats":snapshot(atlas.font_manager(),Some(&atlas))}),
                    false,
                )?;
                atlases.push(atlas);
            }
            if config.scenario == "lifecycle" {
                emit(&json!({"event":"CYCLE_LIVE","cycle":cycle,"stats":atlases
                    .iter().map(|a| snapshot(a.font_manager(), Some(a))).collect::<Vec<_>>()}))?;
                support::hold(config.cycle_hold_ms);
                atlases.clear();
                report.stage(json!({"stage":"cycle_drop", "cycle":cycle,
                    "duration_us":cycle_start.elapsed().as_micros(),"elapsed_us":started.elapsed().as_micros(),
                    "stats":snapshot(&manager,None)}), true)?;
                support::hold(config.cycle_hold_ms);
            }
        }
    }
    // Fallback diagnostics are intentionally after the workload: cmap lookups must not
    // warm a cold measurement. The public API does not expose actual glyph/face IDs.
    let resolutions = if !has_geometry {
        Value::Null
    } else {
        let text = config.text()?;
        support::resolutions(&manager, &config.request(), &text)
    };
    let mut metadata = json!({"schema_version":1,"backend":manager.backend_name(),
        "pid":std::process::id(),"config":config.json(),"stages":null,
        "geometry":null,"post_workload_fallback_diagnostics":null,
        "process_elapsed_before_report_us":started.elapsed().as_micros(),
        "limitations":["CPU only; no GPU upload or window presentation",
            "parsed-face statistics are process-wide; atlas statistics are per owner",
            "source accesses and backend work are backend_cache statistics; raw source bytes, glyph IDs and atlas glyph count have no public counters",
            "fallback resolution is post-workload diagnostic, not actual shaping trace or missing-glyph proof",
            "report/geometry allocations can affect allocator resident pages; report payload is dropped before READY",
            "math corpus is font-run coverage, not MathFormula widget acceptance",
            "no manual trim; lifecycle retains the directory manager and observes default parsed cache policy"]});
    metadata["post_workload_fallback_diagnostics"] = resolutions;
    report.finish(metadata, config.output.as_deref())?;
    emit(&json!({"event":"READY", "pid":std::process::id(),
        "elapsed_us":started.elapsed().as_micros(),"hold_seconds":config.hold_seconds,
        "live_atlases":atlases.len(),"manager_stats":snapshot(&manager,None)}))?;
    support::hold(config.hold_seconds * 1000);
    // Keep resource owners alive through the complete external sampling window.
    std::hint::black_box((&manager, &atlases));
    emit(&json!({"event":"DONE","elapsed_us":started.elapsed().as_micros()}))?;
    Ok(())
}
