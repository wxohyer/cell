use super::*;

/// 仅验证请求的 glyf 树，避免宽容 Reader 访问器将非法变长数组
/// 转为成功的空轮廓。只有头部的零轮廓字形仍合法，作为组件时也一样。
#[derive(Default)]
pub(super) struct GlyfValidationWork {
    pub(super) visits: usize,
    pub(super) points: usize,
}
/// 单个来源作用域的 glyf 校验账本，约束多字形总工作。
pub(super) struct GlyfValidationScope {
    pub(super) remaining_visits: usize,
    pub(super) remaining_points: usize,
}
impl GlyfValidationScope {
    pub(super) fn for_requests(limits: BackendLimits, count: usize) -> Result<Self> {
        // 保留 F2 的逐字形能力。来源作用域账本对各字形配额做检查求和，
        // 并受最多 256 个请求的作用域进一步限制。
        Ok(Self {
            remaining_visits: limits
                .glyphs
                .min(4096)
                .checked_mul(count)
                .ok_or(BackendError::Budget("glyf batch visits multiplication"))?,
            remaining_points: limits
                .path_elements
                .checked_mul(count)
                .ok_or(BackendError::Budget("glyf batch points multiplication"))?,
        })
    }
}
pub(super) fn validate_requested_glyf_work(
    font: &FontRef<'_>,
    glyph: u32,
    glyph_count: u16,
    limits: BackendLimits,
    mut scope: Option<&mut GlyfValidationScope>,
) -> (Result<()>, GlyfValidationWork) {
    let mut work = GlyfValidationWork::default();
    let result = (|| {
        let visits = limits.glyphs.min(4096).min(
            scope
                .as_ref()
                .map_or(usize::MAX, |budget| budget.remaining_visits),
        );
        let points = limits.path_elements.min(
            scope
                .as_ref()
                .map_or(usize::MAX, |budget| budget.remaining_points),
        );
        let mut check = GlyfCheck {
            loca: font
                .loca(None)
                .map_err(|_| BackendError::Invalid("glyf loca"))?,
            glyf: font
                .glyf()
                .map_err(|_| BackendError::Invalid("glyf table"))?,
            glyph_count,
            remaining_visits: visits,
            remaining_points: points,
            ancestors: [0; 33],
        };
        let result = check.visit(glyph, 0);
        work.visits = visits - check.remaining_visits;
        work.points = points - check.remaining_points;
        if let Some(budget) = scope.as_mut() {
            budget.remaining_visits = budget.remaining_visits.saturating_sub(work.visits);
            budget.remaining_points = budget.remaining_points.saturating_sub(work.points);
        }
        result
    })();
    (result, work)
}

/// 当前映射内借用 loca/glyf 表的递归校验器，限制深度、访问数与点数并检测组件环。
pub(super) struct GlyfCheck<'a> {
    loca: skrifa::raw::tables::loca::Loca<'a>,
    glyf: skrifa::raw::tables::glyf::Glyf<'a>,
    glyph_count: u16,
    remaining_visits: usize,
    remaining_points: usize,
    ancestors: [u32; 33],
}
impl GlyfCheck<'_> {
    fn visit(&mut self, glyph: u32, depth: usize) -> Result<()> {
        use skrifa::raw::tables::glyf::{CompositeGlyphFlags as Flags, Glyph};
        if depth > 32 {
            return Err(BackendError::Budget("glyf component depth"));
        }
        if self.remaining_visits == 0 {
            return Err(BackendError::Budget("glyf component visits"));
        }
        self.remaining_visits -= 1;
        if glyph >= u32::from(self.glyph_count) || self.ancestors[..depth].contains(&glyph) {
            return Err(BackendError::Invalid("glyf component identity or cycle"));
        }
        self.ancestors[depth] = glyph;
        let start = self
            .loca
            .get_raw(glyph as usize)
            .ok_or(BackendError::Invalid("glyf start offset"))? as usize;
        let end = self
            .loca
            .get_raw(glyph as usize + 1)
            .ok_or(BackendError::Invalid("glyf end offset"))? as usize;
        let record = self
            .glyf
            .offset_data()
            .slice(start..end)
            .ok_or(BackendError::Invalid("glyf record range"))?;
        if record.is_empty() {
            return Ok(()); // 空 loca 记录是合法空字形。
        }
        if record.len() < 10 {
            return Err(BackendError::Invalid("glyf header"));
        }
        let declared = record
            .read_at::<i16>(0)
            .map_err(|_| BackendError::Invalid("glyf contour count"))?;
        if declared == 0 && record.len() == 10 {
            return Ok(());
        }
        let parsed = self
            .loca
            .get_glyf(GlyphId::new(glyph), &self.glyf)
            .map_err(|_| BackendError::Invalid("glyf record"))?
            .ok_or(BackendError::Invalid("missing glyf record"))?;
        match parsed {
            Glyph::Simple(simple) => {
                let endpoints = simple.end_pts_of_contours();
                if endpoints.len() != declared as usize
                    || simple.instruction_length_byte_range().end > record.len()
                    || simple.instructions_byte_range().end > record.len()
                    || simple.instructions().len() != simple.instruction_length() as usize
                    || endpoints
                        .windows(2)
                        .any(|pair| pair[0].get() >= pair[1].get())
                {
                    return Err(BackendError::Invalid("glyf contour or instruction range"));
                }
                let points = endpoints
                    .last()
                    .map_or(0, |last| usize::from(last.get()) + 1);
                if points > self.remaining_points {
                    return Err(BackendError::Budget("glyf points"));
                }
                self.remaining_points -= points;
                if points != 0 && simple.points().take(points + 1).count() != points {
                    return Err(BackendError::Invalid("glyf point data"));
                }
            }
            Glyph::Composite(composite) => {
                let data = composite.component_data();
                let mut used = 0usize;
                let mut last_flags = None;
                let mut have_instructions = false;
                for component in composite.components() {
                    let flags = component.flags;
                    let arguments = if flags.contains(Flags::ARG_1_AND_2_ARE_WORDS) {
                        4
                    } else {
                        2
                    };
                    let transform = if flags.contains(Flags::WE_HAVE_A_SCALE) {
                        2
                    } else if flags.contains(Flags::WE_HAVE_AN_X_AND_Y_SCALE) {
                        4
                    } else if flags.contains(Flags::WE_HAVE_A_TWO_BY_TWO) {
                        8
                    } else {
                        0
                    };
                    used = used
                        .checked_add(4 + arguments + transform)
                        .filter(|used| *used <= data.len())
                        .ok_or(BackendError::Invalid("glyf component record"))?;
                    have_instructions |= flags.contains(Flags::WE_HAVE_INSTRUCTIONS);
                    last_flags = Some(flags);
                    self.visit(u32::from(component.glyph.to_u16()), depth + 1)?;
                }
                if last_flags.is_none_or(|flags| flags.contains(Flags::MORE_COMPONENTS)) {
                    return Err(BackendError::Invalid("glyf component termination"));
                }
                if have_instructions {
                    let data = skrifa::raw::FontData::new(data);
                    let len = data
                        .read_at::<u16>(used)
                        .map_err(|_| BackendError::Invalid("glyf composite instruction length"))?
                        as usize;
                    if used
                        .checked_add(2)
                        .and_then(|used| used.checked_add(len))
                        .is_none_or(|end| end > data.len())
                    {
                        return Err(BackendError::Invalid("glyf composite instructions"));
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn hint_target() -> Target {
    Target::Smooth {
        mode: SmoothMode::Normal,
        symmetric_rendering: false,
        preserve_linear_metrics: true,
    }
}
pub(in crate::font) fn is_ignorable(ch: char) -> bool {
    matches!(ch, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' |
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' | '\u{00ad}' | '\u{034f}')
}
pub(super) fn zeroed(length: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(length)
        .map_err(|_| BackendError::Allocation)?;
    data.resize(length, 0);
    Ok(data)
}
/// 单字形轮廓收集器，逐路径元素检查有限坐标与数量预算，首个错误锁存后停止追加。
pub(super) struct CheckedPen {
    pub(super) elements: Vec<PathEl>,
    limit: usize,
    pub(super) error: Option<BackendError>,
}
impl CheckedPen {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            elements: Vec::new(),
            limit,
            error: None,
        }
    }
    fn push(&mut self, element: PathEl, coordinates: &[f32]) {
        if self.error.is_some() {
            return;
        }
        if !coordinates
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 1_048_576.0)
        {
            self.error = Some(BackendError::Invalid(
                "nonfinite or excessive outline coordinate",
            ));
            return;
        }
        if self.elements.len() >= self.limit {
            self.error = Some(BackendError::Budget("path elements"));
            return;
        }
        if self.elements.try_reserve(1).is_err() {
            self.error = Some(BackendError::Allocation);
            return;
        }
        self.elements.push(element);
    }
}
impl OutlinePen for CheckedPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::MoveTo((x as f64, -y as f64).into()), &[x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push(PathEl::LineTo((x as f64, -y as f64).into()), &[x, y]);
    }
    fn quad_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        self.push(
            PathEl::QuadTo(
                (x0 as f64, -y0 as f64).into(),
                (x1 as f64, -y1 as f64).into(),
            ),
            &[x0, y0, x1, y1],
        );
    }
    fn curve_to(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.push(
            PathEl::CurveTo(
                (x0 as f64, -y0 as f64).into(),
                (x1 as f64, -y1 as f64).into(),
                (x2 as f64, -y2 as f64).into(),
            ),
            &[x0, y0, x1, y1, x2, y2],
        );
    }
    fn close(&mut self) {
        self.push(PathEl::ClosePath, &[]);
    }
}
