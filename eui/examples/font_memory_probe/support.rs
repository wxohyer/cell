#[path = "report.rs"]
pub mod report;

use eui::{
    FontAtlas, FontFamily, FontFamilyList, FontManager, FontRequest, FontRole, FontStyle,
    FontWeight, Renderer, TextLayoutOptions, font::TextLayout,
};
use math::{Color32, Rect};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use unicode_segmentation::UnicodeSegmentation;

pub type ProbeResult<T> = Result<T, String>;
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;
const CORPORA: &str = include_str!("../../tests/fixtures/font-memory/corpora.json");

pub struct Config {
    pub scenario: String,
    pub fonts: String,
    pub corpus: String,
    pub dpr: f32,
    pub size: f32,
    pub width: Option<f32>,
    pub weight: String,
    pub style: String,
    pub role: String,
    pub unique: usize,
    pub repeat: usize,
    pub cycles: usize,
    pub atlases: usize,
    pub hold_seconds: u64,
    pub cycle_hold_ms: u64,
    pub face: u32,
    pub output: Option<PathBuf>,
    pub atlas_png: Option<PathBuf>,
    pub font_file: Option<PathBuf>,
}
impl Config {
    pub fn parse() -> ProbeResult<Option<Self>> {
        let mut c = Self {
            scenario: "layout".into(),
            fonts: "bundled".into(),
            corpus: "mixed".into(),
            dpr: 1.,
            size: 18.,
            width: Some(360.),
            weight: "regular".into(),
            style: "normal".into(),
            role: "ui".into(),
            unique: 1000,
            repeat: 30,
            cycles: 10,
            atlases: 1,
            hold_seconds: 0,
            cycle_hold_ms: 0,
            face: 0,
            output: None,
            atlas_png: None,
            font_file: None,
        };
        let mut args = std::env::args().skip(1);
        let mut seen = BTreeSet::new();
        while let Some(key) = args.next() {
            if key == "--help" || key == "-h" {
                println!(
                    "font_memory_probe: public EUI APIs, CPU only (preserve frozen F0 binary/report separately)\n\
--scenario empty|directory|register|measure|layout|ladder|lifecycle [layout]\n\
--fonts bundled|platform [bundled] --corpus latin|cjk|mixed|shaping|grapheme|math [mixed]\n\
--role ui|mono|math [ui] --weight regular|semibold [regular] --style normal|italic [normal]\n\
--dpr 0.5..4 [1] --size 8..64 [18] --width 16..4096|none [360]\n\
--unique 1|100|1000|5000 [1000] (ladder only) --repeat 0..1000 [30]\n\
--cycles 1..20 [10] (lifecycle) --atlases 1..4 [1]\n\
--hold-seconds 0..3600 [0] (after flushed READY; all owners remain alive)\n\
--cycle-hold-ms 0..60000 [0] (lifecycle live/drop sampling pauses)\n\
--font-file PATH --face 0..1023 [0] (application registration; <=64 MiB)\n\
--output PATH (new complete JSON) --atlas-png PATH (new first atlas R8 PNG); parents must exist\n\
stdout is JSONL: START, stages, READY, DONE; errors emit ERROR and exit nonzero.\n\
measure holds without requesting further layout/geometry. layout and ladder measure, layout, CPU paint, repeat.\n\
Styled measurement uses the public pure measurement API.\n\
P0 holds only an empty manager; P1 holds a directory; neither constructs a pixel atlas.\n\
--fonts platform scans via register_system_fonts; bundled is deterministic across Native/Web.\n\
No source commit or font SHA is inferred; capture these in the external sample manifest."
                );
                return Ok(None);
            }
            if !seen.insert(key.clone()) {
                return Err(format!("duplicate option {key}"));
            }
            let v = args
                .next()
                .ok_or_else(|| format!("{key} requires a value"))?;
            match key.as_str() {
                "--scenario" => c.scenario = v,
                "--fonts" => c.fonts = v,
                "--corpus" => c.corpus = v,
                "--role" => c.role = v,
                "--weight" => c.weight = v,
                "--style" => c.style = v,
                "--dpr" => c.dpr = number(&key, &v)?,
                "--size" => c.size = number(&key, &v)?,
                "--width" => {
                    c.width = if v == "none" {
                        None
                    } else {
                        Some(number(&key, &v)?)
                    }
                }
                "--unique" => c.unique = number(&key, &v)?,
                "--repeat" => c.repeat = number(&key, &v)?,
                "--cycles" => c.cycles = number(&key, &v)?,
                "--atlases" => c.atlases = number(&key, &v)?,
                "--hold-seconds" => c.hold_seconds = number(&key, &v)?,
                "--cycle-hold-ms" => c.cycle_hold_ms = number(&key, &v)?,
                "--face" => c.face = number(&key, &v)?,
                "--output" => c.output = Some(v.into()),
                "--atlas-png" => c.atlas_png = Some(v.into()),
                "--font-file" => c.font_file = Some(v.into()),
                _ => return Err(format!("unknown option {key}")),
            }
        }
        choice(
            "scenario",
            &c.scenario,
            &[
                "empty",
                "directory",
                "register",
                "measure",
                "layout",
                "ladder",
                "lifecycle",
            ],
        )?;
        choice("fonts", &c.fonts, &["bundled", "platform"])?;
        choice(
            "corpus",
            &c.corpus,
            &["latin", "cjk", "mixed", "shaping", "grapheme", "math"],
        )?;
        choice("role", &c.role, &["ui", "mono", "math"])?;
        choice("weight", &c.weight, &["regular", "semibold"])?;
        choice("style", &c.style, &["normal", "italic"])?;
        if !(0.5..=4.).contains(&c.dpr)
            || !(8. ..=64.).contains(&c.size)
            || c.width.is_some_and(|w| !(16. ..=4096.).contains(&w))
        {
            return Err("dpr/size/width outside finite input budget; see --help".into());
        }
        if ![1, 100, 1000, 5000].contains(&c.unique)
            || c.repeat > 1000
            || !(1..=20).contains(&c.cycles)
            || !(1..=4).contains(&c.atlases)
            || c.hold_seconds > 3600
            || c.cycle_hold_ms > 60000
            || c.face > 1023
        {
            return Err("count/time/face exceeds input budget; see --help".into());
        }
        if c.face != 0 && c.font_file.is_none() {
            return Err("--face requires --font-file".into());
        }
        if c.scenario == "register" && c.font_file.is_none() {
            return Err("register requires --font-file".into());
        }
        if matches!(c.scenario.as_str(), "empty" | "directory") && c.font_file.is_some() {
            return Err("empty/directory cannot register an application font; use register".into());
        }
        if c.scenario == "empty" && c.fonts != "bundled" {
            return Err("empty requires --fonts bundled".into());
        }
        if c.scenario != "lifecycle"
            && (seen.contains("--cycles") || seen.contains("--cycle-hold-ms"))
        {
            return Err("--cycles/--cycle-hold-ms require lifecycle".into());
        }
        if c.atlas_png.is_some()
            && matches!(
                c.scenario.as_str(),
                "empty" | "directory" | "register" | "measure"
            )
        {
            return Err("--atlas-png requires a layout workload".into());
        }
        if c.output
            .as_ref()
            .is_some_and(|p| c.atlas_png.as_ref() == Some(p))
        {
            return Err("report and atlas PNG must have different paths".into());
        }
        if c.font_file
            .as_ref()
            .is_some_and(|p| c.output.as_ref() == Some(p) || c.atlas_png.as_ref() == Some(p))
        {
            return Err("output paths must not overwrite the input font".into());
        }
        Ok(Some(c))
    }
    pub fn text(&self) -> ProbeResult<String> {
        if self.scenario == "ladder" {
            return Ok((0..self.unique)
                .map(|i| char::from_u32(0x4e00 + i as u32).unwrap())
                .collect());
        }
        let corpus: Value = serde_json::from_str(CORPORA).map_err(|e| e.to_string())?;
        let text = corpus[&self.corpus]
            .as_str()
            .ok_or("corpus fixture missing")?
            .to_owned();
        if text.len() > 32768 || text.chars().count() > 8192 {
            return Err("corpus exceeds text budget".into());
        }
        Ok(text)
    }
    pub fn request(&self) -> FontRequest {
        let mut request = if self.font_file.is_some() {
            FontRequest::families(FontFamilyList::new([FontFamily::named(
                "Probe Application",
            )]))
        } else if self.role == "math" {
            FontRequest::families(FontFamilyList::new([FontFamily::named("Cell Math")]))
        } else {
            FontRequest::role(if self.role == "mono" {
                FontRole::Monospace
            } else {
                FontRole::Ui
            })
        };
        request.weight = if self.weight == "semibold" {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::REGULAR
        };
        request.style = if self.style == "italic" {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        };
        request
    }
    pub fn options(&self) -> TextLayoutOptions {
        TextLayoutOptions {
            max_width: self.width,
            ..Default::default()
        }
    }
    pub fn json(&self) -> Value {
        json!({"scenario":self.scenario,"fonts":self.fonts,"corpus":self.corpus,"corpus_fixture_version":1,
            "dpr":self.dpr,"size":self.size,"width":self.width,"line_height":1.15,
            "weight":self.weight,"style":self.style,"role":self.role,"unique":self.unique,
            "repeat":self.repeat,"cycles":self.cycles,"atlases":self.atlases,
            "hold_seconds":self.hold_seconds,"cycle_hold_ms":self.cycle_hold_ms,
            "font_file":self.font_file,"face":self.face,"output":self.output,"atlas_png":self.atlas_png,
            "shaping":{"backend":"skrifa-harfrust-vello-cpu","features":null,"language":null,
                "direction":"LTR","script":null,"variation":[],"backend_configuration":2,
                "hinting":"strict-first; typed InvalidCvtIndex retries only that glyph unhinted",
                "hint_target":{"kind":"smooth","mode":"normal","symmetric_rendering":false,
                    "preserve_linear_metrics":true,"raster_output":"R8 grayscale"}}})
    }
}
fn number<T: std::str::FromStr>(key: &str, value: &str) -> ProbeResult<T> {
    value
        .parse()
        .map_err(|_| format!("invalid number for {key}: {value}"))
}
fn choice(key: &str, value: &str, values: &[&str]) -> ProbeResult<()> {
    if values.contains(&value) {
        Ok(())
    } else {
        Err(format!("unknown {key}: {value}"))
    }
}
pub fn read_font(path: &Path) -> ProbeResult<Vec<u8>> {
    let file = std::fs::File::open(path).map_err(|e| format!("font {}: {e}", path.display()))?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FONT_BYTES {
        return Err("font must be a regular nonempty file <=64 MiB".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FONT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return Err("font grew beyond 64 MiB budget".into());
    }
    Ok(bytes)
}
/// Exclusive creation protects old baselines, symlinks and hard links to font inputs.
pub fn new_output(path: &Path) -> ProbeResult<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("new output {}: {e}", path.display()))
}
pub fn emit(value: &Value) -> ProbeResult<()> {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    serde_json::to_writer(&mut out, value).map_err(|e| e.to_string())?;
    out.write_all(b"\n")
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())
}
pub fn hold(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}
pub fn snapshot(manager: &FontManager, atlas: Option<&FontAtlas>) -> Value {
    let backend = manager.backend_cache_stats();
    let residency = manager.backend_residency();
    let sources = manager.source_memory_stats();
    let atlas=atlas.map(|a| {
        let v=a.texture_version();let limits=a.limits();
        let (hits,misses,entries)=a.text_layout_cache_stats();
        let (bytes,glyphs)=a.text_layout_cache_memory();
        let memory=a.memory_stats();let logical=a.logical_measurement_residency();
        json!({"dimensions":a.texture_dimensions(),"pixel_bytes":a.texture_data().len(),
            "rasterizations":a.glyph_rasterizations(),"cached_unique_glyphs":null,
            "version":{"identity":v.identity.to_string(),"generation":v.generation,
                "content_epoch":v.content_epoch,"revision":v.revision},
            "limits":{"max_dimension":limits.max_dimension,"max_bytes":limits.max_bytes,"max_glyphs":limits.max_glyphs},
            "layout_cache":{"hits":hits,"misses":misses,"entries":entries,"estimated_bytes":bytes,"glyphs":glyphs,
                "entry_limit":logical.entry_limit,"byte_limit":logical.byte_limit,"sparse":logical.sparse,
                "opaque_bookkeeping_bytes":logical.opaque_bookkeeping_bytes,
                "paint_projection":{"entries":logical.paint_projection_entries,"samples":logical.paint_projection_samples,
                    "capacity_payload_bytes_included_in_estimated_bytes":logical.paint_projection_payload_bytes}},
            "memory":{"pixel_bytes":memory.pixel_bytes,"pixel_capacity_bytes":memory.pixel_capacity_bytes,
                "glyph_entries":memory.glyph_entries,"glyph_entry_capacity":memory.glyph_entry_capacity,
                "glyph_entry_storage_lower_bound_bytes":memory.glyph_entry_storage_lower_bound_bytes,
                "glyph_key_coordinate_capacity_bytes":memory.glyph_key_coordinate_capacity_bytes,
                "opaque_glyph_bookkeeping_bytes":memory.opaque_glyph_bookkeeping_bytes,
                "raster_journal_peak_bytes":memory.raster_journal_peak_bytes,"live_raster_journal_bytes":memory.live_raster_journal_bytes}})
    });
    // Schema 1 compatibility only: these retired Fontdue fields are not production counters.
    json!({"registered_faces":manager.database().len(),"backend_name":manager.backend_name(),
        "source_memory":{"registered_faces":sources.registered_faces,"source_faces":sources.source_faces,
            "static_owners":sources.static_owners,"static_bytes":sources.static_bytes,
            "application_owners":sources.application_owners,"application_bytes":sources.application_bytes,
            "system_face_sources":sources.system_face_sources,"opaque_system_heap_bytes":sources.opaque_system_heap_bytes},
        "backend_residency":{"active_scopes":residency.active_scopes,"ready_faces":residency.ready_faces,
            "leased_faces":residency.leased_faces,"idle_faces":residency.idle_faces,"unopened_faces":residency.unopened_faces,
            "opened_unprepared_faces":residency.opened_unprepared_faces,"prepared_faces":residency.prepared_faces,
            "negative_entries":residency.negative_entries,"shaper_owners":residency.shaper_owners,
            "style_owners":residency.style_owners,"hint_instances":residency.hint_instances,
            "hint_slots_capacity":residency.hint_slots_capacity,"owner_value_bytes":residency.owner_value_bytes,
            "hint_slots_payload_bytes":residency.hint_slots_payload_bytes,
            "hint_key_coords_capacity_bytes":residency.hint_key_coords_capacity_bytes,"opaque_heap_bytes":residency.opaque_heap_bytes},
        "backend_cache":{"metadata_faces":backend.metadata_faces,"metadata_builds":backend.metadata_builds,
            "hits":backend.hits,"failures":backend.failures,"evictions":backend.evictions,
            "source_accesses":backend.source_accesses,"shaper_builds":backend.shaper_builds,
            "style_builds":backend.style_builds,"hint_builds":backend.hint_builds,
            "hint_compatibility_retries":backend.hint_compatibility_retries,
            "outline_draws":backend.outline_draws,"rasterizations":backend.rasterizations,
            "raster_batches":backend.raster_batches,"raster_batch_requests":backend.raster_batch_requests,
            "glyf_validation_visits":backend.glyf_validation_visits,"glyf_validation_points":backend.glyf_validation_points,
            "unopened_evictions":backend.unopened_evictions,"opened_unprepared_evictions":backend.opened_unprepared_evictions,
            "prepared_evictions":backend.prepared_evictions,"auto_sweeps_deferred":backend.auto_sweeps_deferred,
            "draw_scratch_peak":backend.draw_scratch_peak,"rgba_peak":backend.rgba_peak,"path_peak":backend.path_peak},
        "parsed_faces_retired":true,"parsed_faces":{"ready":0,
        "inflight":0,"hits":0,"parses":0,"failures":0,
        "evictions":0,"parse_microseconds":0},"atlas":atlas})
}
fn rect(r: Rect) -> Value {
    json!({"min":[r.min.x,r.min.y],"max":[r.max.x,r.max.y]})
}
pub fn geometry(text: &str, layout: &TextLayout) -> Value {
    json!({"text":text,"utf8_bytes":text.len(),"scalar_count":text.chars().count(),
        "unique_scalars":text.chars().collect::<BTreeSet<_>>().len(),
        "graphemes":text.grapheme_indices(true).map(|(byte,g)|json!({"start":byte,"end":byte+g.len(),"text":g})).collect::<Vec<_>>(),
        "bounds":rect(layout.bounds),"origin":[layout.origin.x,layout.origin.y],
        "lines":layout.geometry.lines.iter().map(|l|json!({"top":l.top,"height":l.height,
            "baseline":l.baseline,"ascent":l.ascent,"descent":l.descent,"advance_width":l.advance_width,
            "boundaries":l.boundaries.iter().map(|b|json!({"byte":b.byte,"x":b.x,
                "caret":rect(layout.geometry.caret(b.byte))})).collect::<Vec<_>>() })).collect::<Vec<_>>(),
        "glyph_quads":layout.glyphs.iter().map(|g|json!({"rect":rect(g.rect),
            "uv_min":[g.uv_min.x,g.uv_min.y],"uv_max":[g.uv_max.x,g.uv_max.y]})).collect::<Vec<_>>()})
}
pub fn resolutions(manager: &FontManager, request: &FontRequest, text: &str) -> Value {
    json!(text.chars().filter(|c|!c.is_control()).collect::<BTreeSet<_>>().into_iter().map(|c| {
        let r=manager.resolve_fallback(request,c);
        json!({"character":c.to_string(),"codepoint":c as u32,"font_id":r.font.map(|id|id.0),
            "family":r.family,"source":format!("{:?}",r.source),"status":format!("{:?}",r.status)})
    }).collect::<Vec<_>>())
}
pub fn paint(atlas: &mut FontAtlas, layout: &TextLayout) -> ProbeResult<()> {
    let mut renderer = Renderer::new(atlas, None);
    renderer
        .draw_text_layout(layout, Color32::white())
        .map_err(|e| format!("CPU paint: {e}"))?;
    std::hint::black_box(renderer.into_mesh());
    Ok(())
}
