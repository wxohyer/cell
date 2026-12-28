//! 基于已整形文本段的候选 LTR 布局；测量结果不包含位图或 UV。
use super::backend::{
    BackendError, BackendFace, BackendLimits, Bounds, GlyphBounds, InstanceKey, Result, RunScript,
    ShapedRun, is_ignorable,
};
use super::{TextBoundary, TextGeometry, TextLine};
use std::{collections::HashMap, ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

use unicode_linebreak::linebreaks;

/// 一次 LTR 测量的字号、物理倍率、换行参数与行/段/重整形预算。
#[derive(Clone, Copy, Debug)]
pub(super) struct LayoutOptions {
    pub font_size: f32,
    pub scale: f32,
    pub line_height: f32,
    pub max_width: Option<f32>,
    pub tabular_nums: bool,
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
            tabular_nums: false,
            hint: true,
            max_lines: 4096,
            max_runs: 4096,
            max_reshapes_per_line: 8,
        }
    }
}
/// 内部整形布局的字形，记录来源面、簇、实例及逻辑绘制范围；尚未分配图集位置。
#[derive(Clone, Debug)]
pub(super) struct MeasuredGlyph {
    /// 传入不可变字体面列表中的索引；F2 将其映射为管理器本地 FontId。
    pub face: usize,
    pub source: uuid::Uuid,
    pub collection_index: u32,
    pub glyph: u32,
    #[cfg(test)]
    pub cluster: Range<usize>,
    pub instance: InstanceKey,
    /// 逻辑像素，相对基线原点；偏移已在整形时应用一次。
    #[cfg(test)]
    pub x: f32,
    #[cfg(test)]
    pub y: f32,
    #[cfg(test)]
    pub advance: f32,
    pub ink: Option<Bounds>,
    pub paint: Option<Bounds>,
    pub missing: bool,
    #[cfg(test)]
    pub script: RunScript,
}
/// 本次段落测量拥有的行几何、字形与诊断，后续转换为共享逻辑缓存结果。
#[derive(Clone, Debug)]
pub(super) struct MeasuredText {
    pub geometry: Arc<TextGeometry>,
    pub glyphs: Vec<MeasuredGlyph>,
    pub bounds: Option<Bounds>,
    pub width: f32,
    pub height: f32,
    pub shape_calls: usize,
    /// 整段完整整形的物理宽度阈值；仅单行结果可用于跨约束复用。
    pub single_line_fit_px: Option<f32>,
    next_line_top: f32,
    pub missing_clusters: Vec<Range<usize>>,
    pub compatibility_clusters: Vec<Range<usize>>,
    pub source_diagnostics: Vec<SourceDiagnostic>,
}
/// 后备测量中失败字体面的来源身份和后端错误。
#[derive(Clone, Debug)]
pub(super) struct SourceDiagnostic {
    pub face: usize,
    pub source: uuid::Uuid,
    pub error: BackendError,
}
impl MeasuredText {
    #[cfg(test)]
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
/// 不可拆分的字素字节区间及选定字体、脚本和软断点信息。
#[derive(Clone)]
struct Unit {
    bytes: Range<usize>,
    face: Option<usize>,
    script: RunScript,
    soft: bool,
}
/// 单行最终整形的暂存结果，拥有各段字形和编辑边界，供测量结果归并。
struct LineShape {
    runs: Vec<(usize, ShapedRun)>,
    boundaries: Vec<TextBoundary>,
    width: f32,
    ascent: f32,
    descent: f32,
    new_line_size: f32,
}

/// 字体面顺序沿用已解析的后备顺序。
/// 空字体作者校验属于已有无字体上下文，不得调用此真实字体入口。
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
            single_line_fit_px: None,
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
    // 归一化坐标属于主来源/字体面的轴顺序。
    // 不同后备字体面使用默认位置，不复用无关轴数组。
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
/// 逐字体面显式归一化位置。使用时按该面自身轴校验每个实例；
/// 调用方须在进入本层前映射用户空间轴标签。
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
            single_line_fit_px: None,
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
    super::data::with_checked_system_fonts(|| {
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
        single_line_fit_px: None,
        next_line_top: 0.0,
        missing_clusters: Vec::new(),
        compatibility_clusters: Vec::new(),
        source_diagnostics: Vec::new(),
    };
    let mut lines = Vec::new();
    let mut ink_cache = HashMap::<(usize, u32), GlyphBounds>::new();
    let mut paragraph_start = 0;
    // 按字素迭代，保持 CRLF 原子性，不拆开 ZWJ/组合字符序列。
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
                // F0 的空硬换行行没有可打印边界：
                // 唯一规范停点消耗整个终止符，包括 CRLF。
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
    // 非空的末尾硬换行行在已有终止符前规范停点结束。
    // caret(text.len()) 自然钳制到此；同 x 增加第二停点会破坏 caret → hit_test 往返。
    if !result.height.is_finite() {
        return Err(BackendError::Budget("layout height"));
    }
    if lines.len() != 1 {
        result.single_line_fit_px = None;
    }
    result.geometry = Arc::new(TextGeometry { lines });
    Ok(result)
    })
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
    let paragraph = &text[bytes.clone()];
    let mut breaks = linebreaks(paragraph).peekable();
    let mut previous_script = RunScript::Latin;
    for (relative, grapheme) in paragraph.grapheme_indices(true) {
        if units.len() >= limits.glyphs {
            return Err(BackendError::Budget("graphemes"));
        }
        let mut soft = false;
        while let Some(&(offset, _)) = breaks.peek() {
            if offset < relative {
                breaks.next();
            } else if offset == relative {
                soft = true;
                breaks.next();
            } else {
                break;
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
            soft,
        });
    }
    // 批量解析覆盖：每字体面只映射一次系统来源，不逐标量映射。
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
    let mut first_valid_face = None;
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
        if first_valid_face.is_none() { first_valid_face = Some(face_index); }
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
        let replacement_face = first_valid_face.ok_or(last_source_error.unwrap_or(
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
            false,
            faces,
            instances,
            options,
            limits,
            result,
            lines,
            ink_cache,
        );
    }
    // 整段已具有完整上下文；仅在断行改变上下文时重新整形。
    let initial = shape_units(
        text,
        &units,
        faces,
        instances,
        limits,
        options,
        &mut result.shape_calls,
    )?;
    let fit_width = initial
        .boundaries
        .iter()
        .fold(initial.width, |w, stop| w.max(stop.x));
    let fits = options
        .max_width
        .is_none_or(|width| fit_width <= width * options.scale);
    if fits && options.max_reshapes_per_line > 0 {
        if lines.is_empty() {
            result.single_line_fit_px = Some(fit_width);
        }
        return publish_line(
            initial, hard_break, faces, instances, options, limits, result, lines, ink_cache,
        );
    }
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
        let line = loop {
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
        publish_line(
            line,
            hard_break && end == units.len(),
            faces,
            instances,
            options,
            limits,
            result,
            lines,
            ink_cache,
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
        let mut run = faces[selected].shape_with_features(
            &text[bytes.clone()],
            bytes.start,
            &instances[selected],
            unit.script,
            limits,
            options.tabular_nums,
        )?;
        // cmap 覆盖不证明整形簇可用。
        // 须用后续字体面重试整个受影响段，不能发布度量后只换绘制字体面。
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
            let candidate = faces[selected].shape_with_features(
                &text[bytes.clone()],
                bytes.start,
                &instances[selected],
                unit.script,
                limits,
                options.tabular_nums,
            )?;
            if !candidate.glyphs.iter().any(|glyph| glyph.missing) {
                run = candidate;
                break;
            }
        }
        // 所有可读候选都缺失此簇时，保留原字体面确定性的 .notdef 字形
        // 及字节/字素几何，并附显式诊断。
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
    mut line: LineShape,
    hard_break: bool,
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
    if hard_break {
        let metrics = first_line_metrics(faces, instances, limits)?;
        line.ascent = line.ascent.max(metrics.ascent.ceil());
        line.descent = line.descent.max(metrics.descent.floor());
        line.new_line_size = line
            .new_line_size
            .max((metrics.ascent + metrics.descent + metrics.leading).ceil());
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
    // 稀疏去重局限于本次测量文本。每字体面批量映射，仅保留边界；
    // 准备下个字形前先释放当前单字形路径。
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
            // 精确 hint 墨迹与绘制使用相同 ppem、位置和目标；测量期间不分配位图。
            let instance = &instances[face_index];
            let outline = ink_cache
                .get(&(face_index, glyph.glyph))
                .ok_or(BackendError::Invalid("missing admitted glyph bounds"))?;
            let x = glyph.x / options.scale;
            let y = baseline + glyph.y / options.scale;
            let advance = glyph.advance / options.scale;
            let paint_x = glyph.x.round() / options.scale;
            let paint_y = (baseline * options.scale + glyph.y).round() / options.scale;
            let ink = outline
                .ink
                .map(|b| b.scaled(1.0 / options.scale).translated(x, y));
            let paint = outline
                .paint
                .map(|b| b.scaled(1.0 / options.scale).translated(paint_x, paint_y));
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
                #[cfg(test)]
                cluster: glyph.cluster,
                instance: instance.clone(),
                #[cfg(test)]
                x,
                #[cfg(test)]
                y,
                #[cfg(test)]
                advance,
                ink,
                paint,
                missing: glyph.missing,
                #[cfg(test)]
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
    if let Some(last) = boundaries.last_mut().filter(|last| last.byte == byte) {
        last.x = x;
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
/// 主要产品范围为 LTR 拉丁/CJK 与数学符号。Common/inherited 标量采用前一个脚本。
/// 自动 Bidi 和其他脚本整形需要独立产品合同；此处遇到它们只产生诊断。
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

#[cfg(test)]
mod linebreak_tests {
    use unicode_linebreak::{BreakOpportunity, linebreaks};

    fn break_starts(text: &str) -> Vec<(usize, char, BreakOpportunity)> {
        linebreaks(text)
            .filter_map(|(offset, kind)| {
                text[offset..].chars().next().map(|ch| (offset, ch, kind))
            })
            .collect()
    }

    #[test]
    fn english_words_break_after_space_not_mid_word() {
        let breaks = break_starts("hello world");
        assert!(breaks.iter().any(|(_, ch, kind)| *ch == 'w' && *kind == BreakOpportunity::Allowed));
        assert!(!breaks.iter().any(|(_, ch, _)| *ch == 'e' || *ch == 'l' || *ch == 'r'));
    }

    #[test]
    fn cjk_respects_closing_punctuation_kinsoku() {
        let text = "你好，世界。";
        let breaks = break_starts(text);
        assert!(!breaks.iter().any(|(_, ch, _)| *ch == '，' || *ch == '。'));
        assert!(breaks.iter().any(|(_, ch, _)| *ch == '好'));
        assert!(breaks.iter().any(|(_, ch, _)| *ch == '世'));
    }

    #[test]
    fn mixed_cjk_latin_soft_hyphen_and_mandatory_newline() {
        let text = "Hi\u{00AD}there 世界\nnext";
        let breaks = break_starts(text);
        assert!(breaks.iter().any(|(_, ch, kind)| *ch == 't' && *kind == BreakOpportunity::Allowed));
        assert!(breaks.iter().any(|(_, ch, kind)| *ch == '世' && *kind == BreakOpportunity::Allowed));
        assert!(breaks.iter().any(|(_, ch, kind)| *ch == 'n' && *kind == BreakOpportunity::Mandatory));
    }
}
