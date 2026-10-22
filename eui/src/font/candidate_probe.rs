//! One ignored test invocation is one cold process/scenario. No loop across scenarios.
use super::*;
use std::{collections::HashSet, io::Write, time::Instant};
fn emit(value: serde_json::Value) {
    // libtest can prefix a test name without a newline; every event starts a fresh JSONL line.
    println!("\n{value}");
    std::io::stdout().flush().unwrap();
}
fn stats(faces: &[BackendFace]) -> serde_json::Value {
    serde_json::json!(faces.iter().map(|face| { let s=face.stats();serde_json::json!({
        "source":face.source_key().to_string(),"collection_index":face.collection_index(),
        "source_accesses":s.source_accesses,"shaper_builds":s.shaper_builds,"style_builds":s.style_builds,
        "hint_builds":s.hint_builds,"outline_draws":s.outline_draws,"rasterizations":s.rasterizations,
        "draw_scratch_peak":s.draw_scratch_peak,"rgba_peak":s.rgba_peak,"path_peak":s.path_peak}) }).collect::<Vec<_>>())
}
#[test]
#[ignore = "one cold F1 CPU scenario; requires EUI_F1_SCENARIO_JSON and fresh EUI_F1_OUTPUT_DIR"]
fn candidate_cold_scenario_probe() {
    let config: serde_json::Value = serde_json::from_str(
        &std::env::var("EUI_F1_SCENARIO_JSON").expect("scenario config required"),
    )
    .unwrap();
    let catalog = config["catalog"]
        .as_str()
        .expect("catalog bundled|platform required");
    assert!(matches!(catalog, "bundled" | "platform"));
    let mode = config["mode"]
        .as_str()
        .expect("mode measure-only|paint required");
    assert!(matches!(mode, "measure-only" | "paint"));
    let dpr = config["dpr"].as_f64().unwrap_or(1.0) as f32;
    assert!(dpr.is_finite() && (0.5..=4.0).contains(&dpr));
    let hold = config["hold_seconds"].as_u64().unwrap_or(60);
    assert!(hold <= 3600);
    let corpus = config["corpus"].as_str().unwrap_or("mixed");
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/font-memory/corpora.json"
    ))
    .unwrap();
    let unique = config["unique"].as_u64().unwrap_or(0) as usize;
    let text = if unique > 0 {
        assert!([1, 100, 1000, 5000].contains(&unique));
        let first = fixture["ladder"]["first_codepoint"].as_u64().unwrap() as u32;
        (0..unique)
            .map(|index| char::from_u32(first + index as u32).unwrap())
            .collect::<String>()
    } else {
        fixture[corpus]
            .as_str()
            .expect("unknown frozen F0 corpus")
            .to_owned()
    };
    let output = std::path::PathBuf::from(
        std::env::var_os("EUI_F1_OUTPUT_DIR").expect("fresh artifact directory required"),
    );
    assert!(output.is_absolute());
    std::fs::create_dir_all(output.parent().unwrap()).unwrap();
    std::fs::create_dir(&output).expect("artifact directory must not exist");
    let start = Instant::now();
    emit(
        serde_json::json!({"event":"START","pid":std::process::id(),"config":config,
        "font_size":18.0,"direction":"ltr","features":"OpenType defaults (kern/liga/mark)",
        "normalized_variation":[],"hint":"Normal/preserve_linear/symmetric_false",
        "paint_storage":"unique per-glyph R8 buffers; no atlas packing; no GPU/window"}),
    );
    let mut sample_faces = faces(catalog == "platform");
    if corpus == "math" && unique == 0 {
        let manager = FontManager::new();
        let request = FontRequest::families(super::super::FontFamilyList::new([
            super::super::FontFamily::named(super::super::manager::MATH_FAMILY),
        ]));
        sample_faces = manager
            .resolve_chain(&request)
            .into_iter()
            .map(|id| BackendFace::new(fresh_source(manager.candidate_source(id).unwrap())))
            .collect();
    }
    emit(
        serde_json::json!({"event":"DIRECTORY","pid":std::process::id(),"elapsed_us":start.elapsed().as_micros(),"stats":stats(&sample_faces)}),
    );
    let text_start = Instant::now();
    let measured = measure(
        &text,
        &sample_faces,
        LayoutOptions {
            font_size: 18.0,
            scale: dpr,
            max_width: if unique > 0 { None } else { Some(360.0) },
            ..Default::default()
        },
        &[],
        BackendLimits::default(),
    )
    .unwrap();
    let measure_us = text_start.elapsed().as_micros();
    let mut painted = Vec::new();
    let mut seen = HashSet::new();
    let paint_start = Instant::now();
    if mode == "paint" {
        for glyph in &measured.glyphs {
            if !seen.insert((glyph.face, glyph.glyph)) {
                continue;
            }
            let face = &sample_faces[glyph.face];
            let outline = face
                .outline(glyph.glyph, &glyph.instance, BackendLimits::default())
                .unwrap();
            painted.push(
                face.rasterize(&outline, BackendLimits::default(), false)
                    .unwrap(),
            );
        }
    }
    let paint_us = if mode == "paint" {
        paint_start.elapsed().as_micros()
    } else {
        0
    };
    let text_prepare_us = text_start.elapsed().as_micros();
    if unique > 0 {
        assert!(
            measured.missing_clusters.is_empty(),
            "unsupported ladder glyphs cannot count as performance success"
        );
        let actual: HashSet<_> = measured
            .glyphs
            .iter()
            .map(|g| (g.source, g.glyph))
            .collect();
        assert_eq!(actual.len(), unique);
        assert_eq!(measured.glyphs.len(), unique);
        if mode == "paint" {
            assert_eq!(painted.len(), unique);
        }
    }
    let glyphs:Vec<_>=measured.glyphs.iter().map(|g|serde_json::json!({"source":g.source.to_string(),"face":g.collection_index,
        "glyph":g.glyph,"cluster":[g.cluster.start,g.cluster.end],"origin":[g.x,g.y],"advance":g.advance,
        "script":g.script.code(),"language":g.script.language_code(),"missing":g.missing})).collect();
    let report = serde_json::json!({"config":config,"measure_us":measure_us,"paint_us":paint_us,
        "text_prepare_us":text_prepare_us,"stats":stats(&sample_faces),"glyphs":glyphs,
        "width":measured.width,"height":measured.height,"missing_clusters":measured.missing_clusters.iter().map(|r|[r.start,r.end]).collect::<Vec<_>>(),
        "compatibility_clusters":measured.compatibility_clusters.iter().map(|r|[r.start,r.end]).collect::<Vec<_>>(),
        "retained_r8_bytes":painted.iter().map(|g|g.alpha.len()).sum::<usize>(),"measured_heap_bytes":measured.heap_bytes()});
    std::fs::write(
        output.join("scenario.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    drop(report);
    emit(
        serde_json::json!({"event":"READY","pid":std::process::id(),"hold_seconds":hold,
        "measure_us":measure_us,"paint_us":paint_us,"text_prepare_us":text_prepare_us,
        "elapsed_us":start.elapsed().as_micros(),"stats":stats(&sample_faces)}),
    );
    std::thread::sleep(std::time::Duration::from_secs(hold));
    std::hint::black_box((&sample_faces, &measured, &painted));
    // Hash complete source bytes only after the sampling hold: hashing must not fault every
    // TTC page into the timed/retained measurement phase or masquerade as font preparation.
    let manifests: Vec<_> = sample_faces
        .iter()
        .map(|face| face.source_manifest().unwrap())
        .collect();
    std::fs::write(
        output.join("sources.json"),
        serde_json::to_vec_pretty(&manifests).unwrap(),
    )
    .unwrap();
    emit(
        serde_json::json!({"event":"DONE","pid":std::process::id(),"elapsed_us":start.elapsed().as_micros()}),
    );
}
