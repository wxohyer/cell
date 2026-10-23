//! Candidate LTR layout over shaped runs. Measurements contain no bitmap or UV.
use super::backend::{
    BackendError, BackendFace, BackendLimits, Bounds, GlyphBounds, InstanceKey, Result, RunScript,
    ShapedRun, is_ignorable,
};
use super::{TextBoundary, TextGeometry, TextLine};
use std::{collections::HashMap, ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

#[path = "linebreak/mod.rs"]
mod linebreak;
use linebreak::{Linebreaker, Opportunity};

#[derive(Clone, Copy, Debug)]
pub(super) struct LayoutOptions {
    pub font_size: f32,
    pub scale: f32,
    pub line_height: f32,
    pub max_width: Option<f32>,
    pub hint: bool,
    pub max_lines: usize,
    pub max_runs: usize,
    pub max_reshapes_per_line: usize,
}
impl Default for LayoutOptions {
    fn default() -> Self {
        Self {
            font_size: 16.0,
            scale: 1.0,
            line_height: 1.15,
            max_width: None,
            hint: true,
            max_lines: 4096,
            max_runs: 4096,
            max_reshapes_per_line: 8,
        }
    }
}
#[derive(Clone, Debug)]
pub(super) struct MeasuredGlyph {
    /// Index in the supplied immutable face list; F2 maps it to manager-local FontId.
    pub face: usize,
    pub source: uuid::Uuid,
    pub collection_index: u32,
    pub glyph: u32,
    pub cluster: Range<usize>,
    pub instance: InstanceKey,
    /// Logical pixels, baseline origin (offset applied once by shaping).
    pub x: f32,
    pub y: f32,
    pub advance: f32,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
    pub missing: bool,
    pub script: RunScript,
}
#[derive(Clone, Debug)]
pub(super) struct MeasuredText {
    pub geometry: Arc<TextGeometry>,
    pub glyphs: Vec<MeasuredGlyph>,
    pub bounds: Option<Bounds>,
    pub width: f32,
    pub height: f32,
    pub shape_calls: usize,
    next_line_top: f32,
    pub missing_clusters: Vec<Range<usize>>,
    pub compatibility_clusters: Vec<Range<usize>>,
    pub source_diagnostics: Vec<SourceDiagnostic>,
}
#[derive(Clone, Debug)]
pub(super) struct SourceDiagnostic {
    pub face: usize,
    pub source: uuid::Uuid,
    pub error: BackendError,
}
impl MeasuredText {
    pub fn heap_bytes(&self) -> usize {
        self.geometry.heap_bytes()
            + self.glyphs.capacity() * std::mem::size_of::<MeasuredGlyph>()
            + self
                .glyphs
                .iter()
                .map(|g| g.instance.coordinates_bytes())
                .sum::<usize>()
            + self.missing_clusters.capacity() * std::mem::size_of::<Range<usize>>()
            + self.compatibility_clusters.capacity() * std::mem::size_of::<Range<usize>>()
            + self.source_diagnostics.capacity() * std::mem::size_of::<SourceDiagnostic>()
    }
}
#[derive(Clone)]
struct Unit {
    bytes: Range<usize>,
    face: Option<usize>,
    script: RunScript,
    soft: bool,
}
struct LineShape {
    runs: Vec<(usize, ShapedRun)>,
    boundaries: Vec<TextBoundary>,
    width: f32,
    ascent: f32,
    descent: f32,
    new_line_size: f32,
}

/// Face order is the existing resolved fallback order. Empty-face author validation belongs
/// to the existing no-font context and must not call this real-font entry point.
pub(super) fn measure(
    text: &str,
    faces: &[BackendFace],
    options: LayoutOptions,
    coords: &[i16],
    limits: BackendLimits,
) -> Result<MeasuredText> {
    if text.is_empty() {
        return Ok(MeasuredText {
            geometry: Arc::new(TextGeometry::default()),
            glyphs: Vec::new(),
            bounds: None,
            width: 0.0,
            height: 0.0,
            shape_calls: 0,
            next_line_top: 0.0,
            missing_clusters: Vec::new(),
            compatibility_clusters: Vec::new(),
            source_diagnostics: Vec::new(),
        });
    }
    if text.len() > limits.text_bytes {
        return Err(BackendError::Budget("layout text bytes"));
    }
    if faces.is_empty() {
        return Err(BackendError::Invalid("layout has no font face"));
    }
    if faces.len() > limits.faces {
        return Err(BackendError::Budget("layout fallback faces"));
    }
    if ![options.font_size, options.scale, options.line_height]
        .iter()
        .all(|n| n.is_finite() && *n > 0.0)
        || options.max_width.is_some_and(|w| !w.is_finite() || w < 0.0)
    {
        return Err(BackendError::Invalid(
            "layout size, scale, line height or width",
        ));
    }
    let inverse_scale = 1.0 / options.scale;
    if !inverse_scale.is_finite() {
        return Err(BackendError::Invalid("layout scale reciprocal"));
    }
    // Normalized coordinates belong to the primary source/face axis order. Distinct
    // fallback faces use their default location; an unrelated axis array is never reused.
    let mut instances = Vec::new();
    instances
        .try_reserve_exact(faces.len())
        .map_err(|_| BackendError::Allocation)?;
    for face in faces {
        instances.push(InstanceKey::new(
            options.font_size * options.scale,
            if face.source_key() == faces[0].source_key() {
                coords
            } else {
                &[]
            },
            options.hint,
        )?);
    }
    measure_with_instances(text, faces, options, &instances, limits)
}
/// Explicit per-face normalized locations. Each instance is validated against that face's
/// own axes when used; callers map user-space axis tags before entering this layer.
pub(super) fn measure_with_instances(
    text: &str,
    faces: &[BackendFace],
    options: LayoutOptions,
    instances: &[InstanceKey],
    limits: BackendLimits,
) -> Result<MeasuredText> {
    if text.is_empty() {
        return Ok(MeasuredText {
            geometry: Arc::new(TextGeometry::default()),
            glyphs: Vec::new(),
            bounds: None,
            width: 0.0,
            height: 0.0,
            shape_calls: 0,
            next_line_top: 0.0,
            missing_clusters: Vec::new(),
            compatibility_clusters: Vec::new(),
            source_diagnostics: Vec::new(),
        });
    }
    if text.len() > limits.text_bytes || faces.len() > limits.faces {
        return Err(BackendError::Budget("layout input"));
    }
    if faces.is_empty() || instances.len() != faces.len() {
        return Err(BackendError::Invalid(
            "one instance is required per fallback face",
        ));
    }
    if ![options.font_size, options.scale, options.line_height]
        .iter()
        .all(|n| n.is_finite() && *n > 0.0)
        || !(1.0 / options.scale).is_finite()
        || options.max_width.is_some_and(|w| !w.is_finite() || w < 0.0)
        || instances
            .iter()
            .any(|key| key.ppem() != (options.font_size * options.scale))
    {
        return Err(BackendError::Invalid(
            "layout options or per-face physical ppem",
        ));
    }
    let line_height = options.font_size * options.line_height;
    if !line_height.is_finite() {
        return Err(BackendError::Invalid("line height product"));
    }
    let mut result = MeasuredText {
        geometry: Arc::new(TextGeometry::default()),
        glyphs: Vec::new(),
        bounds: None,
        width: 0.0,
        height: 0.0,
        shape_calls: 0,
        next_line_top: 0.0,
        missing_clusters: Vec::new(),
        compatibility_clusters: Vec::new(),
        source_diagnostics: Vec::new(),
    };
    let mut lines = Vec::new();
    let mut ink_cache = HashMap::<(usize, u32), GlyphBounds>::new();
    let mut paragraph_start = 0;
    // Grapheme iteration keeps CRLF atomic and does not split ZWJ/combining sequences.
    for (at, grapheme) in text.grapheme_indices(true) {
        if is_hard_break(grapheme) {
            paragraph(
                text,
                paragraph_start..at,
                true,
                faces,
                instances,
                options,
                limits,
                &mut result,
                &mut lines,
                &mut ink_cache,
            )?;
            if paragraph_start == at {
                // F0 has no printable boundary on an empty hard-break line: its lone
                // canonical stop consumes the entire terminator (including CRLF).
                if let Some(boundary) = lines
                    .last_mut()
                    .and_then(|line| line.boundaries.first_mut())
                {
                    boundary.byte = at + grapheme.len();
                }
            }
            paragraph_start = at + grapheme.len();
        }
    }
    if paragraph_start < text.len() {
        paragraph(
            text,
            paragraph_start..text.len(),
            false,
            faces,
            instances,
            options,
            limits,
            &mut result,
            &mut lines,
            &mut ink_cache,
        )?;
    }
    // A nonempty trailing hard-break line ends at its existing pre-terminator
    // canonical stop. caret(text.len()) naturally clamps there; adding a second
    // stop at the same x would break caret -> hit_test round trips.
    if !result.height.is_finite() {
        return Err(BackendError::Budget("layout height"));
    }
    result.geometry = Arc::new(TextGeometry { lines });
    Ok(result)
}
fn paragraph(
    text: &str,
    bytes: Range<usize>,
    hard_break: bool,
    faces: &[BackendFace],
    instances: &[InstanceKey],
    options: LayoutOptions,
    limits: BackendLimits,
    result: &mut MeasuredText,
    lines: &mut Vec<TextLine>,
    ink_cache: &mut HashMap<(usize, u32), GlyphBounds>,
) -> Result<()> {
    let mut units = Vec::<Unit>::new();
    let mut breaker = Linebreaker::new();
    let mut previous_script = RunScript::Latin;
    for (relative, grapheme) in text[bytes.clone()].grapheme_indices(true) {
        if units.len() >= limits.glyphs {
            return Err(BackendError::Budget("graphemes"));
        }
        let mut opportunity = Opportunity::None;
        for (scalar_index, ch) in grapheme.chars().enumerate() {
            let current = breaker.next(ch);
            if scalar_index == 0 {
                opportunity = current;
            }
        }
        let script = classify(grapheme)?.unwrap_or(previous_script);
        if script == RunScript::Compatibility {
            result
                .compatibility_clusters
                .try_reserve(1)
                .map_err(|_| BackendError::Allocation)?;
            result
                .compatibility_clusters
                .push((bytes.start + relative)..(bytes.start + relative + grapheme.len()));
        }
        previous_script = script;
        units.try_reserve(1).map_err(|_| BackendError::Allocation)?;
        units.push(Unit {
            bytes: (bytes.start + relative)..(bytes.start + relative + grapheme.len()),
            face: None,
            script,
            soft: opportunity != Opportunity::None,
        });
    }
    // Resolve coverage in batches: one system source mapping per face, never per scalar.
    let mut remaining = Vec::new();
    remaining
        .try_reserve_exact(units.len())
        .map_err(|_| BackendError::Allocation)?;
    remaining.extend(
        units
            .iter()
            .enumerate()
            .filter_map(|(i, unit)| (!is_zero_control(&text[unit.bytes.clone()])).then_some(i)),
    );
    let mut last_source_error = None;
    let mut last_valid_face = None;
    for (face_index, face) in faces.iter().enumerate() {
        if remaining.is_empty() {
            break;
        }
        let mut samples = Vec::new();
        samples
            .try_reserve_exact(remaining.len())
            .map_err(|_| BackendError::Allocation)?;
        samples.extend(remaining.iter().map(|i| &text[units[*i].bytes.clone()]));
        let covered = match face.covered_clusters(&samples, limits) {
            Ok(covered) => covered,
            Err(error @ (BackendError::Source(_) | BackendError::Invalid(_))) => {
                if !result
                    .source_diagnostics
                    .iter()
                    .any(|diagnostic| diagnostic.face == face_index)
                {
                    result
                        .source_diagnostics
                        .try_reserve(1)
                        .map_err(|_| BackendError::Allocation)?;
                    result.source_diagnostics.push(SourceDiagnostic {
                        face: face_index,
                        source: face.source_key(),
                        error,
                    });
                }
                last_source_error = Some(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        last_valid_face = Some(face_index);
        for (index, covered) in remaining.iter().copied().zip(&covered) {
            if *covered {
                units[index].face = Some(face_index);
            }
        }
        let mut read = 0;
        remaining.retain(|_| {
            let keep = !covered[read];
            read += 1;
            keep
        });
    }
    if !remaining.is_empty() {
        let replacement_face = last_valid_face.ok_or(last_source_error.unwrap_or(
            BackendError::Invalid("no readable fallback source for replacement glyph"),
        ))?;
        for index in remaining {
            units[index].face = Some(replacement_face);
        }
    }
    if units.is_empty() {
        let metrics = first_line_metrics(faces, instances, limits)?;
        return publish_line(
            LineShape {
                runs: Vec::new(),
                boundaries: vec![TextBoundary {
                    byte: bytes.start,
                    x: 0.0,
                }],
                width: 0.0,
                ascent: metrics.ascent.ceil(),
                descent: metrics.descent.floor(),
                new_line_size: (metrics.ascent + metrics.descent + metrics.leading).ceil(),
            },
            faces,
            instances,
            options,
            limits,
            result,
            lines,
            ink_cache,
        );
    }
    // Paragraph shaping gives a fixed width estimate. Each final line is shaped again with
    // its true context, so unsafe breaks and breaks inside a ligature never reuse stale glyphs.
    let initial = shape_units(
        text,
        &units,
        faces,
        instances,
        limits,
        options,
        &mut result.shape_calls,
    )?;
    let initial_stops = initial.boundaries;
    drop(initial.runs);
    let mut start = 0;
    while start < units.len() {
        if lines.len() >= options.max_lines {
            return Err(BackendError::Budget("layout lines"));
        }
        let start_byte = units[start].bytes.start;
        let start_x = boundary_x(&initial_stops, start_byte);
        let mut end = units.len();
        if let Some(width) = options.max_width {
            let mut fit = start;
            while fit < units.len()
                && boundary_x(&initial_stops, units[fit].bytes.end) - start_x
                    <= width * options.scale
            {
                fit += 1;
            }
            if fit < units.len() {
                let last_soft = ((start + 1)..=fit).rev().find(|at| units[*at].soft);
                end = last_soft.unwrap_or(fit.max(start + 1));
            }
        }
        let mut attempts = 0;
        let mut line = loop {
            if attempts >= options.max_reshapes_per_line {
                return Err(BackendError::Budget("line reshaping attempts"));
            }
            attempts += 1;
            let line = shape_units(
                text,
                &units[start..end],
                faces,
                instances,
                limits,
                options,
                &mut result.shape_calls,
            )?;
            if options
                .max_width
                .is_none_or(|width| line.width <= width * options.scale)
                || end == start + 1
            {
                break line;
            }
            end -= 1;
        };
        if hard_break && end == units.len() {
            let metrics = first_line_metrics(faces, instances, limits)?;
            line.ascent = line.ascent.max(metrics.ascent.ceil());
            line.descent = line.descent.max(metrics.descent.floor());
            line.new_line_size = line
                .new_line_size
                .max((metrics.ascent + metrics.descent + metrics.leading).ceil());
        }
        publish_line(
            line, faces, instances, options, limits, result, lines, ink_cache,
        )?;
        start = end;
    }
    Ok(())
}
fn shape_units(
    text: &str,
    units: &[Unit],
    faces: &[BackendFace],
    instances: &[InstanceKey],
    limits: BackendLimits,
    options: LayoutOptions,
    calls: &mut usize,
) -> Result<LineShape> {
    let mut runs = Vec::new();
    let mut boundaries = Vec::<TextBoundary>::new();
    let mut x = 0.0;
    let mut ascent = 0.0_f32;
    let mut descent = 0.0_f32;
    let mut new_line_size = 0.0_f32;
    let mut start = 0;
    while start < units.len() {
        let unit = &units[start];
        let Some(face_index) = unit.face else {
            push_boundary(&mut boundaries, unit.bytes.start, x)?;
            push_boundary(&mut boundaries, unit.bytes.end, x)?;
            start += 1;
            continue;
        };
        let mut end = start + 1;
        while end < units.len() && units[end].face == unit.face && units[end].script == unit.script
        {
            end += 1;
        }
        let bytes = unit.bytes.start..units[end - 1].bytes.end;
        if *calls >= options.max_runs {
            return Err(BackendError::Budget("shape calls"));
        }
        *calls += 1;
        let mut selected = face_index;
        let mut run = faces[selected].shape(
            &text[bytes.clone()],
            bytes.start,
            &instances[selected],
            unit.script,
            limits,
        )?;
        // cmap coverage is not proof of a usable shaped cluster. Retry the entire affected
        // run on a later face, never change only its paint face after metrics are published.
        while run.glyphs.iter().any(|glyph| glyph.missing) {
            selected += 1;
            if selected >= faces.len() {
                break;
            }
            if !faces[selected].covers(&text[bytes.clone()], limits)? {
                continue;
            }
            if *calls >= options.max_runs {
                return Err(BackendError::Budget("fallback shape calls"));
            }
            *calls += 1;
            let candidate = faces[selected].shape(
                &text[bytes.clone()],
                bytes.start,
                &instances[selected],
                unit.script,
                limits,
            )?;
            if !candidate.glyphs.iter().any(|glyph| glyph.missing) {
                run = candidate;
                break;
            }
        }
        // If every readable candidate lacks this cluster, retain the original face's
        // deterministic .notdef glyph and byte/grapheme geometry, with an explicit diagnostic.
        if run.glyphs.iter().any(|glyph| glyph.missing) {
            selected = face_index;
        }
        ascent = ascent.max(run.metrics.ascent.ceil());
        descent = descent.max(run.metrics.descent.floor());
        new_line_size = new_line_size
            .max((run.metrics.ascent + run.metrics.descent + run.metrics.leading).ceil());
        let mut group_start = 0;
        let mut pen_x = x;
        while group_start < run.glyphs.len() {
            let cluster = run.glyphs[group_start].cluster.clone();
            let mut group_end = group_start + 1;
            while group_end < run.glyphs.len() && run.glyphs[group_end].cluster == cluster {
                group_end += 1;
            }
            let advance: f32 = run.glyphs[group_start..group_end]
                .iter()
                .map(|g| g.advance)
                .sum();
            let group_units = &units[start..end];
            let a = group_units.partition_point(|u| u.bytes.start < cluster.start);
            let b = group_units.partition_point(|u| u.bytes.start < cluster.end);
            if a == b || group_units[a].bytes.start != cluster.start {
                return Err(BackendError::Invalid("cluster does not begin at grapheme"));
            }
            let divisions = (b - a) as f32;
            for (n, stop) in group_units[a..b].iter().enumerate() {
                push_boundary(
                    &mut boundaries,
                    stop.bytes.start,
                    pen_x + advance * (n as f32 / divisions),
                )?;
            }
            pen_x += advance;
            push_boundary(&mut boundaries, cluster.end, pen_x)?;
            group_start = group_end;
        }
        for glyph in &mut run.glyphs {
            glyph.x += x;
        }
        x += run.advance;
        runs.try_reserve(1).map_err(|_| BackendError::Allocation)?;
        runs.push((selected, run));
        start = end;
    }
    if ![x, ascent, descent].iter().all(|v| v.is_finite()) {
        return Err(BackendError::Budget("line geometry"));
    }
    if ascent == 0.0 && descent == 0.0 {
        let metrics = first_line_metrics(faces, instances, limits)?;
        ascent = metrics.ascent.ceil();
        descent = metrics.descent.floor();
        new_line_size = (metrics.ascent + metrics.descent + metrics.leading).ceil();
    }
    Ok(LineShape {
        runs,
        boundaries,
        width: x,
        ascent,
        descent,
        new_line_size,
    })
}
fn first_line_metrics(
    faces: &[BackendFace],
    instances: &[InstanceKey],
    limits: BackendLimits,
) -> Result<super::backend::LineMetrics> {
    let mut last_error = BackendError::Invalid("no readable line-metrics source");
    for (face, instance) in faces.iter().zip(instances) {
        match face.line_metrics(instance, limits) {
            Ok(metrics) => return Ok(metrics),
            Err(error @ (BackendError::Source(_) | BackendError::Invalid(_))) => last_error = error,
            Err(error) => return Err(error),
        }
    }
    Err(last_error)
}
fn publish_line(
    line: LineShape,
    faces: &[BackendFace],
    instances: &[InstanceKey],
    options: LayoutOptions,
    limits: BackendLimits,
    result: &mut MeasuredText,
    lines: &mut Vec<TextLine>,
    ink_cache: &mut HashMap<(usize, u32), GlyphBounds>,
) -> Result<()> {
    if lines.len() >= options.max_lines {
        return Err(BackendError::Budget("layout lines"));
    }
    let top = result.next_line_top;
    let ascent = line.ascent / options.scale;
    let descent = line.descent / options.scale;
    let baseline = top + ascent;
    if ![top, baseline, ascent, descent]
        .iter()
        .all(|n| n.is_finite())
    {
        return Err(BackendError::Budget("line vertical metrics"));
    }
    let line_glyphs = line
        .runs
        .iter()
        .try_fold(0usize, |n, (_, run)| n.checked_add(run.glyphs.len()))
        .ok_or(BackendError::Budget("line glyph count"))?;
    if result
        .glyphs
        .len()
        .checked_add(line_glyphs)
        .is_none_or(|n| n > limits.glyphs)
    {
        return Err(BackendError::Budget("measured glyph count"));
    }
    // Sparse deduplication is scoped to this measured text. Batch each face mapping,
    // retain only bounds, and drop each single-glyph path before preparing the next.
    for (face_index, face) in faces.iter().enumerate() {
        let mut needed = Vec::new();
        for (_, run) in line.runs.iter().filter(|(index, _)| *index == face_index) {
            needed
                .try_reserve(run.glyphs.len())
                .map_err(|_| BackendError::Allocation)?;
            needed.extend(
                run.glyphs
                    .iter()
                    .map(|g| g.glyph)
                    .filter(|glyph| !ink_cache.contains_key(&(face_index, *glyph))),
            );
        }
        needed.sort_unstable();
        needed.dedup();
        if needed.is_empty() {
            continue;
        }
        ink_cache
            .try_reserve(needed.len())
            .map_err(|_| BackendError::Allocation)?;
        for bounds in face.outline_bounds_batch(&needed, &instances[face_index], limits)? {
            ink_cache.insert((face_index, bounds.glyph), bounds);
        }
    }
    for (face_index, run) in line.runs {
        for glyph in run.glyphs {
            if result.glyphs.len() >= limits.glyphs {
                return Err(BackendError::Budget("measured glyph count"));
            }
            // Exact hinted ink and painting use the same ppem, location and target.
            // No bitmap allocation takes place during measurement.
            let instance = &instances[face_index];
            let outline = ink_cache
                .get(&(face_index, glyph.glyph))
                .ok_or(BackendError::Invalid("missing admitted glyph bounds"))?;
            let x = glyph.x / options.scale;
            let y = baseline + glyph.y / options.scale;
            let advance = glyph.advance / options.scale;
            let ink = outline
                .ink
                .map(|b| b.scaled(1.0 / options.scale).translated(x, y));
            let paint = outline
                .paint
                .map(|b| b.scaled(1.0 / options.scale).translated(x, y));
            if ![x, y, advance].iter().all(|n| n.is_finite())
                || ink.is_some_and(|b| !finite_bounds(b))
                || paint.is_some_and(|b| !finite_bounds(b))
            {
                return Err(BackendError::Invalid("nonfinite logical glyph geometry"));
            }
            if let Some(bounds) = ink {
                result.bounds = Some(result.bounds.map_or(bounds, |b| b.union(bounds)));
            }
            result
                .glyphs
                .try_reserve(1)
                .map_err(|_| BackendError::Allocation)?;
            if glyph.missing && result.missing_clusters.last() != Some(&glyph.cluster) {
                result
                    .missing_clusters
                    .try_reserve(1)
                    .map_err(|_| BackendError::Allocation)?;
                result.missing_clusters.push(glyph.cluster.clone());
            }
            result.glyphs.push(MeasuredGlyph {
                face: face_index,
                source: faces[face_index].source_key(),
                collection_index: faces[face_index].collection_index(),
                glyph: glyph.glyph,
                cluster: glyph.cluster,
                instance: instance.clone(),
                x,
                y,
                advance,
                ink,
                paint,
                missing: glyph.missing,
                script: run.script,
            });
        }
    }
    let width = line.width / options.scale;
    if !width.is_finite() {
        return Err(BackendError::Invalid("nonfinite logical line width"));
    }
    let body_height = line.new_line_size / options.scale;
    let next_top = top + body_height * options.line_height;
    let total_height = (top + body_height).max(options.font_size * options.line_height);
    if ![body_height, next_top, total_height]
        .iter()
        .all(|n| n.is_finite() && *n >= 0.0)
    {
        return Err(BackendError::Budget("line height accumulation"));
    }
    result.next_line_top = next_top;
    result.height = total_height;
    result.width = result.width.max(width);
    let mut boundaries = Vec::new();
    boundaries
        .try_reserve_exact(line.boundaries.len())
        .map_err(|_| BackendError::Allocation)?;
    for boundary in line.boundaries {
        let x = boundary.x / options.scale;
        if !x.is_finite() {
            return Err(BackendError::Invalid("nonfinite logical caret"));
        }
        boundaries.push(TextBoundary {
            byte: boundary.byte,
            x,
        });
    }
    lines.try_reserve(1).map_err(|_| BackendError::Allocation)?;
    lines.push(TextLine {
        top,
        height: options.font_size * options.line_height,
        baseline,
        ascent,
        descent,
        advance_width: line.width / options.scale,
        boundaries,
    });
    Ok(())
}
fn push_boundary(boundaries: &mut Vec<TextBoundary>, byte: usize, x: f32) -> Result<()> {
    if !x.is_finite() {
        return Err(BackendError::Invalid("nonfinite physical caret"));
    }
    if boundaries.last().is_some_and(|last| last.byte == byte) {
        boundaries.last_mut().unwrap().x = x;
    } else {
        if boundaries
            .last()
            .is_some_and(|last| last.byte > byte || last.x > x)
        {
            return Err(BackendError::Invalid("nonmonotone LTR caret"));
        }
        boundaries
            .try_reserve(1)
            .map_err(|_| BackendError::Allocation)?;
        boundaries.push(TextBoundary { byte, x });
    }
    Ok(())
}
fn finite_bounds(bounds: Bounds) -> bool {
    [bounds.left, bounds.top, bounds.right, bounds.bottom]
        .iter()
        .all(|n| n.is_finite())
}
fn boundary_x(boundaries: &[TextBoundary], byte: usize) -> f32 {
    boundaries
        .get(
            boundaries
                .partition_point(|b| b.byte <= byte)
                .saturating_sub(1),
        )
        .map_or(0.0, |b| b.x)
}
fn is_hard_break(grapheme: &str) -> bool {
    grapheme.chars().any(|ch| {
        matches!(
            ch,
            '\n' | '\r' | '\x0b' | '\x0c' | '\u{0085}' | '\u{2028}' | '\u{2029}'
        )
    })
}
fn is_zero_control(grapheme: &str) -> bool {
    grapheme.chars().all(|ch| ch.is_ascii_control())
}
/// Primary product scope is LTR Latin/CJK and mathematical symbols. Common/inherited
/// scalars adopt their preceding script. Automatic Bidi and other script shapers need
/// a separate product contract; their presence produces a diagnostic here.
fn classify(grapheme: &str) -> Result<Option<RunScript>> {
    let mut script = None;
    for ch in grapheme.chars() {
        let value = ch as u32;
        let current = match value {
            0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af => {
                Some(RunScript::Han)
            }
            0x0041..=0x005a | 0x0061..=0x007a | 0x00c0..=0x02ff | 0x1d00..=0x1eff => {
                Some(RunScript::Latin)
            }
            0x0590..=0x1aaf
            | 0x1b00..=0x1cff
            | 0x2d00..=0x2dff
            | 0xa800..=0xabff
            | 0xfb1d..=0xfdff
            | 0xfe70..=0xfeff => Some(RunScript::Compatibility),
            _ => None,
        };
        if !is_ignorable(ch) && current.is_some() {
            script = current;
        }
    }
    Ok(script)
}
