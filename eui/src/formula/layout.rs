//! 通过现有文字图集绘制、具有资源上限的数学排版盒。
//!
//! 中间坐标相对于数学基线；仅在最终准备阶段，
//! 才将完整前进范围与墨迹的联合边界平移至零原点。

use std::sync::Arc;

use math::{Rect, Vec2};

use crate::font::{
    FontFamily, FontFamilyList, FontRequest, FontStyle, LogicalMeasurementService, MATH_FAMILY,
    MeasuredText, TextLayoutOptions,
};

use super::{
    AtomClass, FormulaDiagnostic, FormulaDiagnosticCode, FormulaLimits, LineKind, MathStyle, Node,
};

const MAX_PAINT_ITEMS: usize = 4096;
const MAX_PATH_POINTS: usize = 8192;
const MAX_PREPARED_BYTES: usize = 512 * 1024;
const MAX_DIMENSION: f32 = 65536.0;

/// 描述可由现有 Renderer 绘制的逻辑文字、横线或采样路径。
#[derive(Clone, Debug)]
pub(crate) enum FormulaPaint {
    /// 共享逻辑测量结果不含 UV；origin 将它放入公式坐标系。
    Text {
        measured: Arc<MeasuredText>,
        origin: Vec2,
    },
    Rule {
        rect: Rect,
    },
    Path {
        points: Vec<Vec2>,
        width: f32,
    },
}

impl FormulaPaint {
    /// 平移绘制项的公式坐标，文字逻辑测量结果本身保持共享。
    fn translate(&mut self, offset: Vec2) {
        match self {
            Self::Text { origin, .. } => *origin += offset,
            Self::Rule { rect } => {
                rect.min += offset;
                rect.max += offset;
            }
            Self::Path { points, .. } => {
                for point in points {
                    *point += offset;
                }
            }
        }
    }
}

/// 保存归一化后的公式尺寸、基线及有界绘制项，不持有像素图集。
#[derive(Clone, Debug)]
pub(crate) struct PreparedFormula {
    pub(crate) size: Vec2,
    /// 自归一化顶边向下测量的基线位置。
    pub(crate) baseline: f32,
    pub(crate) items: Vec<FormulaPaint>,
}

impl PreparedFormula {
    /// 临时来源失败可能得到有效的后备公式；保留当前度量，
    /// 但下一次请求仍需重新测量，使同一目录标记下恢复的来源
    /// 能够重新使用原始字体 face。
    pub(crate) fn is_reusable(&self) -> bool {
        self.items.iter().all(|item| match item {
            FormulaPaint::Text { measured, .. } => measured.is_reusable(),
            FormulaPaint::Rule { .. } | FormulaPaint::Path { .. } => true,
        })
    }
}

/// 决定根表达式、分式和嵌套上下标的字号等级与紧凑间距。
#[derive(Clone, Copy)]
enum Level {
    Display,
    Text,
    Script,
    ScriptScript,
}

impl Level {
    /// 将公开根数学样式映射为内部排版等级。
    fn root(style: MathStyle) -> Self {
        match style {
            MathStyle::Display => Self::Display,
            MathStyle::Text => Self::Text,
        }
    }

    /// 降低上下标排版等级，最深维持 ScriptScript。
    fn script(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }

    /// 按父级选择分式子项等级：展示式降为正文，其余进入上下标级。
    fn fraction_child(self) -> Self {
        match self {
            Self::Display => Self::Text,
            _ => self.script(),
        }
    }

    /// 按等级缩放根字号，嵌套字号最低保持 3.5 个逻辑像素。
    fn font_size(self, root: f32) -> f32 {
        let scale = match self {
            Self::Display | Self::Text => 1.0,
            Self::Script => 0.7,
            Self::ScriptScript => 0.5,
        };
        (root * scale).max(3.5)
    }

    fn compact(self) -> bool {
        matches!(self, Self::Script | Self::ScriptScript)
    }
}

/// 坐标相对于 y=0 基线；`\!` 可使前进量为负。
#[derive(Default)]
struct FormulaBox {
    advance: f32,
    ascent: f32,
    descent: f32,
    ink: Option<Rect>,
    /// 栅格／抗锯齿包围范围与结构性数学墨迹分开保存。
    paint: Option<Rect>,
    items: Vec<FormulaPaint>,
}

impl FormulaBox {
    fn include_ink(&mut self, rect: Rect) {
        self.ink = Some(match self.ink {
            Some(previous) => union(previous, rect),
            None => rect,
        });
    }

    fn include_paint(&mut self, rect: Rect) {
        self.paint = Some(self.paint.map_or(rect, |old| union(old, rect)));
    }

    /// 取结构边界与栅格／抗锯齿包围范围的并集。
    fn paint_bounds(&self) -> Rect {
        self.paint
            .map_or_else(|| self.bounds(), |paint| union(self.bounds(), paint))
    }

    /// 平移并合入子盒的墨迹、绘制包围范围和绘制项。
    fn append_at(&mut self, mut child: Self, offset: Vec2) {
        self.ascent = self.ascent.max(child.ascent - offset.y);
        self.descent = self.descent.max(child.descent + offset.y);
        if let Some(rect) = child.ink {
            self.include_ink(translated(rect, offset));
        }
        if let Some(rect) = child.paint {
            self.include_paint(translated(rect, offset));
        }
        for item in &mut child.items {
            item.translate(offset);
        }
        self.items.extend(child.items);
    }

    fn bounds(&self) -> Rect {
        let advance = Rect::from_min_max(
            Vec2::new(self.advance.min(0.0), -self.ascent),
            Vec2::new(self.advance.max(0.0), self.descent),
        );
        self.ink.map_or(advance, |ink| union(advance, ink))
    }

    /// 拒绝非有限、负升降部或超过有限几何上限的排版盒。
    fn validate(&self) -> Result<(), FormulaDiagnostic> {
        let bounds = self.paint_bounds();
        if !self.advance.is_finite()
            || !self.ascent.is_finite()
            || !self.descent.is_finite()
            || self.ascent < 0.0
            || self.descent < 0.0
            || !finite(bounds.min)
            || !finite(bounds.max)
            || bounds.min.x.abs() > MAX_DIMENSION
            || bounds.min.y.abs() > MAX_DIMENSION
            || bounds.max.x.abs() > MAX_DIMENSION
            || bounds.max.y.abs() > MAX_DIMENSION
            || bounds.width() > MAX_DIMENSION
            || bounds.height() > MAX_DIMENSION
        {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula dimensions exceed the finite layout range",
            ));
        }
        Ok(())
    }
}

/// 累计整棵公式的布局节点、行、字形、绘制项、路径点和保留字节预算。
#[derive(Default)]
struct Budget {
    nodes: usize,
    rows: usize,
    glyphs: usize,
    items: usize,
    points: usize,
    bytes: usize,
}

impl Budget {
    /// 在加入绘制项前同时扣除项数、路径点数与保留字节预算。
    fn paint(&mut self, points: usize, extra_bytes: usize) -> Result<(), FormulaDiagnostic> {
        let bytes = extra_bytes
            .checked_add(std::mem::size_of::<FormulaPaint>() * 2)
            .ok_or_else(budget_error)?;
        if self.items >= MAX_PAINT_ITEMS
            || points > MAX_PATH_POINTS.saturating_sub(self.points)
            || bytes > MAX_PREPARED_BYTES.saturating_sub(self.bytes)
        {
            return Err(budget_error());
        }
        self.items += 1;
        self.points += points;
        self.bytes += bytes;
        Ok(())
    }
}

/// 借用统一逻辑字体测量服务，将公式树转换为共享预算下的数学排版盒。
struct LayoutEngine<'a> {
    service: &'a LogicalMeasurementService,
    request: &'a FontRequest,
    font_size: f32,
    /// 栅格边缘余量与路径抗锯齿羽化范围，均使用逻辑像素。
    feather: f32,
    budget: Budget,
    limits: FormulaLimits,
}

/// 校验 8..128 的有限字号和已准备字体上下文，布局完成后将绘制包围范围归一到零原点。
pub(crate) fn prepare_formula(
    node: &Node,
    service: &LogicalMeasurementService,
    request: &FontRequest,
    font_size: f32,
    style: MathStyle,
) -> Result<PreparedFormula, FormulaDiagnostic> {
    if !font_size.is_finite() || !(8.0..=128.0).contains(&font_size) {
        return Err(diagnostic(
            FormulaDiagnosticCode::Layout,
            "Formula font size must be between 8 and 128 logical pixels",
        ));
    }
    if service.is_empty() {
        return Err(diagnostic(
            FormulaDiagnosticCode::Layout,
            "Formula font context is not prepared",
        ));
    }
    let feather = 1.0 / service.scale_factor().max(0.001);
    let mut engine = LayoutEngine {
        service,
        request,
        font_size,
        feather,
        budget: Budget::default(),
        limits: FormulaLimits::default(),
    };
    let mut result = engine.node(node, Level::root(style), false, 0)?;
    result.validate()?;
    let bounds = result.paint_bounds();
    let offset = Vec2::new(-bounds.min.x, -bounds.min.y);
    for item in &mut result.items {
        item.translate(offset);
    }
    Ok(PreparedFormula {
        size: bounds.size(),
        baseline: offset.y,
        items: result.items,
    })
}

impl LayoutEngine<'_> {
    /// 在整树预算与递归深度约束内，将语法节点分派到对应排版规则。
    fn node(
        &mut self,
        node: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if depth > self.limits.max_depth || self.budget.nodes >= self.limits.max_nodes {
            return Err(budget_error());
        }
        self.budget.nodes += 1;
        let result = match node {
            Node::Row(children) => self.row(children, level, upright, depth + 1),
            Node::Atom { character, .. } => {
                let mut encoded = [0; 4];
                // 变量使用数学斜体；数字与运算符必须使用正文字体。
                let character = if *character == '-' { '−' } else { *character };
                self.text(
                    character.encode_utf8(&mut encoded),
                    level,
                    upright || !math_variable(character),
                )
            }
            Node::Text(text) => self.text(text, level, true),
            Node::Space(em) => {
                if !em.is_finite() || em.abs() > 2.0 {
                    return Err(diagnostic(
                        FormulaDiagnosticCode::Layout,
                        "Invalid formula spacing",
                    ));
                }
                Ok(FormulaBox {
                    advance: em * self.em(level),
                    ..Default::default()
                })
            }
            Node::Upright(body) => self.node(body, level, true, depth + 1),
            Node::Fraction {
                numerator,
                denominator,
                style,
            } => self.fraction(
                numerator,
                denominator,
                style.map(Level::root).unwrap_or(level),
                upright,
                depth + 1,
            ),
            Node::Scripts {
                base,
                superscript,
                subscript,
            } => self.scripts(
                base,
                superscript.as_deref(),
                subscript.as_deref(),
                level,
                upright,
                depth + 1,
            ),
            Node::Sqrt(body) => self.sqrt(body, level, upright, depth + 1),
            Node::Delimited { left, body, right } => {
                let body = self.node(body, level, upright, depth + 1)?;
                self.delimited(*left, body, *right, level)
            }
            Node::Lines { kind, rows } => self.lines(*kind, rows, level, upright, depth + 1),
        }?;
        result.validate()?;
        Ok(result)
    }

    fn em(&self, level: Level) -> f32 {
        level.font_size(self.font_size)
    }

    /// 通过共享逻辑服务塑形与测量，显式拒绝缺字并为字形展开和保留几何计入预算。
    fn text(
        &mut self,
        text: &str,
        level: Level,
        upright: bool,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if text.is_empty() {
            return Ok(FormulaBox::default());
        }
        let glyphs = text.chars().count();
        if glyphs > self.limits.max_glyphs.saturating_sub(self.budget.glyphs) {
            return Err(budget_error());
        }
        self.budget.glyphs += glyphs;
        // 语义原子保留自身字体与样式选择，不跨数学边界进行塑形；
        // 显式文本节点仍作为文本 run，
        // 保留共享塑形器的标准字偶距、连字与附加标记。
        let mut request = self.request.clone();
        if request.families.is_none() {
            request.families = Some(FontFamilyList::new([FontFamily::named(MATH_FAMILY)]));
        }
        request.style = if upright {
            FontStyle::Normal
        } else {
            FontStyle::Italic
        };
        // U+2209 的规范分解是 ∈ 加斜杠覆盖。KaTeX Main 只有基字，
        // 优先使用原生 ∉，否则以相同的字形预算排版基字并追加描边。
        let compose_notin = text == "∉" && !self.service.formula_text_supported(text, &request);
        let text = if compose_notin { "∈" } else { text };
        if !self.service.formula_text_supported(text, &request) {
            return Err(diagnostic(
                FormulaDiagnosticCode::MissingGlyph,
                "The configured fonts do not cover a formula character",
            ));
        }
        let measured = self
            .service
            .try_measure_text_with_request_and_options(
                text,
                self.em(level),
                TextLayoutOptions {
                    max_width: None,
                    line_height: 1.0,
                    tabular_nums: false,
                },
                &request,
            )
            .map_err(|_| {
                diagnostic(
                    FormulaDiagnosticCode::Layout,
                    "Formula font preparation failed",
                )
            })?;
        // 字符覆盖不能单独证明塑形簇存在；保留公式明确的缺字诊断，
        // 不能直接接受文字服务为普通 UI 提供的
        // 替代字形。
        if !measured.missing_clusters.is_empty()
            || measured.glyphs.iter().any(|glyph| glyph.missing)
        {
            return Err(diagnostic(
                FormulaDiagnosticCode::MissingGlyph,
                "The configured fonts cannot shape a formula character",
            ));
        }
        // 同时计入 1:n 塑形展开和源码字符；长文本节点与多个独立原子
        // 共享同一整树预算。
        let extra_glyphs = measured.glyphs.len().saturating_sub(glyphs);
        if extra_glyphs > self.limits.max_glyphs.saturating_sub(self.budget.glyphs) {
            return Err(budget_error());
        }
        self.budget.glyphs += extra_glyphs;
        // Arc 只是句柄；即使实际共享，也保守地为每个绘制项计入
        // 其保留的字形、run 和几何分配。
        self.budget.paint(0, measured.conservative_bytes())?;
        let Some(line) = measured.geometry.lines.first() else {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula text has no baseline metrics",
            ));
        };
        if measured.geometry.lines.len() != 1 {
            return Err(diagnostic(
                FormulaDiagnosticCode::Layout,
                "Formula text runs must have a single baseline",
            ));
        }
        let origin = Vec2::new(0.0, -line.baseline);
        let mut result = FormulaBox {
            advance: line.advance_width,
            ..Default::default()
        };
        for glyph in &measured.glyphs {
            if let Some(rect) = glyph.ink_rect {
                let ink = translated(rect, origin);
                result.include_ink(ink);
                result.ascent = result.ascent.max(-ink.min.y);
                result.descent = result.descent.max(ink.max.y);
            }
            if let Some(rect) = glyph.paint_rect {
                result.include_paint(expanded(translated(rect, origin), self.feather * 0.5));
            }
        }
        result.items.push(FormulaPaint::Text { measured, origin });
        if compose_notin {
            let ink = result.ink.ok_or_else(|| {
                diagnostic(
                    FormulaDiagnosticCode::MissingGlyph,
                    "Missing membership symbol ink",
                )
            })?;
            let em = self.em(level);
            let center = (ink.min + ink.max) * 0.5;
            let offset = Vec2::new(ink.width() * 0.32, -ink.height() * 0.5 - em * 0.1);
            self.path(
                &mut result,
                &[center - offset, center + offset],
                (em * 0.04).max(0.5),
            )?;
        }
        Ok(result)
    }

    /// 按数学原子语义插入间距，沿同一基线排列各子盒。
    fn row(
        &mut self,
        children: &[Node],
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let mut result = FormulaBox::default();
        let mut previous = None;
        for (index, child) in children.iter().enumerate() {
            let mut class = atom_class(child);
            if class == Some(AtomClass::Binary) {
                let next = children[index + 1..].iter().find_map(atom_class);
                if previous.is_none()
                    || matches!(
                        previous,
                        Some(
                            AtomClass::Binary
                                | AtomClass::Relation
                                | AtomClass::Open
                                | AtomClass::Punctuation
                        )
                    )
                    || next.is_none()
                    || matches!(
                        next,
                        Some(AtomClass::Relation | AtomClass::Close | AtomClass::Punctuation)
                    )
                {
                    class = Some(AtomClass::Ordinary);
                }
            }
            if let (Some(left), Some(right)) = (previous, class) {
                result.advance += atom_spacing(left, right, level.compact()) * self.em(level);
            }
            let child = self.node(child, level, upright, depth)?;
            let advance = child.advance;
            result.append_at(child, Vec2::new(result.advance, 0.0));
            result.advance += advance;
            if class.is_some() {
                previous = class;
            }
        }
        Ok(result)
    }

    /// 分别布局分子和分母，按可见墨迹留出横线间隙并居中。
    fn fraction(
        &mut self,
        numerator: &Node,
        denominator: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let numerator = self.node(numerator, level.fraction_child(), upright, depth)?;
        let denominator = self.node(denominator, level.fraction_child(), upright, depth)?;
        let numerator_bounds = numerator.bounds();
        let denominator_bounds = denominator.bounds();
        let em = self.em(level);
        let padding = em * 0.10;
        let width = numerator_bounds.width().max(denominator_bounds.width()) + 2.0 * padding;
        let rule_width = (em * 0.04).max(0.45);
        let gap = (em
            * if matches!(level, Level::Display) {
                0.13
            } else {
                0.10
            })
        .max(0.75);
        let axis = em * 0.25;
        let numerator_y = -axis - rule_width * 0.5 - gap - numerator_bounds.max.y;
        let denominator_y = -axis + rule_width * 0.5 + gap - denominator_bounds.min.y;
        let numerator_x = (width - numerator_bounds.width()) * 0.5 - numerator_bounds.min.x;
        let denominator_x = (width - denominator_bounds.width()) * 0.5 - denominator_bounds.min.x;
        let mut result = FormulaBox {
            advance: width,
            ..Default::default()
        };
        result.append_at(numerator, Vec2::new(numerator_x, numerator_y));
        result.append_at(denominator, Vec2::new(denominator_x, denominator_y));
        self.rule(
            &mut result,
            Rect::from_min_max(
                Vec2::new(0.0, -axis - rule_width * 0.5),
                Vec2::new(width, -axis + rule_width * 0.5),
            ),
        )?;
        Ok(result)
    }

    /// 将上下标附着于基底前进量，考虑斜体外伸并保持上下标墨迹间隙。
    fn scripts(
        &mut self,
        base: &Node,
        superscript: Option<&Node>,
        subscript: Option<&Node>,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let mut result = self.node(base, level, upright, depth)?;
        let superscript = superscript
            .map(|node| self.node(node, level.script(), upright, depth))
            .transpose()?;
        let subscript = subscript
            .map(|node| self.node(node, level.script(), upright, depth))
            .transpose()?;
        let em = self.em(level);
        let base_ink = result.bounds();
        // 按字形前进量附着，仅补偿实际斜体外伸。
        // 字体上升部属于行度量，不代表 x、h 或括号的可见顶边。
        let sup_x = result.advance.max(base_ink.max.x);
        let sub_x = result.advance;
        let mut sup_y = superscript
            .as_ref()
            .map(|sup| (-em * 0.40).min(base_ink.min.y + em * 0.28 - sup.bounds().max.y))
            .unwrap_or(0.0);
        let mut sub_y = subscript
            .as_ref()
            .map(|sub| (em * 0.22).max(base_ink.max.y - em * 0.10 - sub.bounds().min.y * 0.25))
            .unwrap_or(0.0);
        if let (Some(sup), Some(sub)) = (&superscript, &subscript) {
            let clearance = sub_y + sub.bounds().min.y - (sup_y + sup.bounds().max.y);
            let missing = (em * 0.12 - clearance).max(0.0);
            sup_y -= missing * 0.5;
            sub_y += missing * 0.5;
        }
        let mut right = result.advance;
        if let Some(sup) = superscript {
            // 从附着位置扣除侧边距，不向左移动可见墨迹。
            let x = sup_x - sup.bounds().min.x;
            right = right.max(x + sup.advance);
            result.append_at(sup, Vec2::new(x, sup_y));
        }
        if let Some(sub) = subscript {
            let x = sub_x - sub.bounds().min.x;
            right = right.max(x + sub.advance);
            result.append_at(sub, Vec2::new(x, sub_y));
        }
        result.advance = right + em * 0.02;
        Ok(result)
    }

    /// 为根式内容保留可见间距，再生成有预算限制的根号路径与顶线。
    fn sqrt(
        &mut self,
        body: &Node,
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let body = self.node(body, level, upright, depth)?;
        let em = self.em(level);
        let body_bounds = body.bounds();
        let left = em * 0.56 - body_bounds.min.x;
        let right = left + body_bounds.max.x + em * 0.07;
        let top = body_bounds.min.y - em * 0.08;
        let bottom = body_bounds.max.y.max(em * 0.035);
        let mut result = FormulaBox {
            advance: right,
            ..Default::default()
        };
        result.append_at(body, Vec2::new(left, 0.0));
        let points = [
            Vec2::new(em * 0.025, -em * 0.12),
            Vec2::new(em * 0.14, -em * 0.20),
            Vec2::new(em * 0.27, bottom),
            Vec2::new(em * 0.48, top),
            Vec2::new(right, top),
        ];
        self.path(&mut result, &points, (em * 0.04).max(0.5))?;
        Ok(result)
    }

    /// 按内容高度生成左右定界符，并将内容排列在其间。
    fn delimited(
        &mut self,
        left: Option<char>,
        body: FormulaBox,
        right: Option<char>,
        level: Level,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        let em = self.em(level);
        let axis = em * 0.25;
        let bounds = body.bounds();
        let extent = (-bounds.min.y - axis)
            .max(bounds.max.y + axis)
            .max(em * 0.40)
            + em * 0.04;
        let top = -axis - extent;
        let bottom = -axis + extent;
        let delimiter_width = em * 0.26;
        let gap = em * 0.07;
        let left_width = left.map_or(0.0, |_| delimiter_width + gap);
        let right_width = right.map_or(0.0, |_| delimiter_width + gap);
        let body_width = bounds.width();
        let mut result = FormulaBox {
            advance: left_width + body_width + right_width,
            ..Default::default()
        };
        result.append_at(body, Vec2::new(left_width - bounds.min.x, 0.0));
        if let Some(left) = left {
            self.delimiter(&mut result, left, 0.0, delimiter_width, top, bottom, em)?;
        }
        if let Some(right) = right {
            let x = left_width + body_width + gap;
            self.delimiter(&mut result, right, x, delimiter_width, top, bottom, em)?;
        }
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    /// 先限制输出点数，再生成适配内容高度的采样定界符轮廓。
    fn delimiter(
        &mut self,
        result: &mut FormulaBox,
        character: char,
        x: f32,
        width: f32,
        top: f32,
        bottom: f32,
        em: f32,
    ) -> Result<(), FormulaDiagnostic> {
        // 构造小型采样轮廓之前，先约束确切输出规模。
        const CURVE_POINTS: usize = 33;
        let mut points = [Vec2::ZERO; CURVE_POINTS];
        let count = match character {
            '(' | ')' => {
                for (i, point) in points.iter_mut().enumerate() {
                    let t = i as f32 / (CURVE_POINTS - 1) as f32;
                    let inward = (std::f32::consts::PI * t).sin();
                    let local_x = if character == '(' {
                        width * (1.0 - inward)
                    } else {
                        width * inward
                    };
                    *point = Vec2::new(x + local_x, top + (bottom - top) * t);
                }
                CURVE_POINTS
            }
            '[' | ']' => {
                let (outer, inner) = if character == '[' {
                    (x + width, x)
                } else {
                    (x, x + width)
                };
                points[..4].copy_from_slice(&[
                    Vec2::new(outer, top),
                    Vec2::new(inner, top),
                    Vec2::new(inner, bottom),
                    Vec2::new(outer, bottom),
                ]);
                4
            }
            '|' => {
                points[0] = Vec2::new(x + width * 0.5, top);
                points[1] = Vec2::new(x + width * 0.5, bottom);
                2
            }
            '{' | '}' => {
                let height = bottom - top;
                let controls = [
                    [(1., 0.), (0.5, 0.), (0.5, 0.08), (0.5, 0.20)],
                    [(0.5, 0.20), (0.5, 0.43), (0.5, 0.5), (0., 0.5)],
                    [(0., 0.5), (0.5, 0.5), (0.5, 0.57), (0.5, 0.80)],
                    [(0.5, 0.80), (0.5, 0.92), (0.5, 1.), (1., 1.)],
                ];
                for (i, point) in points.iter_mut().enumerate() {
                    let segment = (i / 8).min(3);
                    let t = (i - segment * 8) as f32 / 8.0;
                    let controls = controls[segment].map(|(a, b)| Vec2::new(a, b));
                    let curve = cubic(controls, t);
                    let local_x = if character == '{' {
                        curve.x
                    } else {
                        1.0 - curve.x
                    };
                    *point = Vec2::new(x + local_x * width, top + curve.y * height);
                }
                CURVE_POINTS
            }
            _ => {
                return Err(diagnostic(
                    FormulaDiagnosticCode::Unsupported,
                    "Unsupported stretchy formula delimiter",
                ));
            }
        };
        self.path(result, &points[..count], (em * 0.035).max(0.5))
    }

    /// 按两列对齐规则布局各行，并让整个环境相对数学轴居中。
    fn lines(
        &mut self,
        kind: LineKind,
        rows: &[[Node; 2]],
        level: Level,
        upright: bool,
        depth: usize,
    ) -> Result<FormulaBox, FormulaDiagnostic> {
        if rows.len() > self.limits.max_rows.saturating_sub(self.budget.rows) {
            return Err(budget_error());
        }
        self.budget.rows += rows.len();
        let mut prepared = Vec::with_capacity(rows.len());
        let mut first_width: f32 = 0.0;
        let mut second_width: f32 = 0.0;
        for row in rows {
            let first = self.node(&row[0], level, upright, depth)?;
            let second = self.node(&row[1], level, upright, depth)?;
            first_width = first_width.max(first.bounds().width());
            second_width = second_width.max(second.bounds().width());
            prepared.push((first, second));
        }
        let em = self.em(level);
        let gap = if kind == LineKind::Cases {
            em * 0.8
        } else {
            em * 0.20
        };
        let row_gap = em * 0.30;
        let mut result = FormulaBox {
            advance: first_width + gap + second_width,
            ..Default::default()
        };
        let mut y = 0.0;
        for (index, (first, second)) in prepared.into_iter().enumerate() {
            let a = first.bounds();
            let b = second.bounds();
            let ascent = (-a.min.y).max(-b.min.y).max(em * 0.65);
            let descent = a.max.y.max(b.max.y).max(em * 0.15);
            if index > 0 {
                y += row_gap;
            }
            y += ascent;
            let first_x = if kind == LineKind::Aligned {
                first_width - a.max.x
            } else {
                -a.min.x
            };
            result.append_at(first, Vec2::new(first_x, y));
            result.append_at(second, Vec2::new(first_width + gap - b.min.x, y));
            y += descent;
        }
        if rows.is_empty() {
            return Ok(FormulaBox::default());
        }
        // 整个环境相对于周围数学轴居中。
        let offset = Vec2::new(0.0, -y * 0.5 - em * 0.25);
        for item in &mut result.items {
            item.translate(offset);
        }
        result.ink = result.ink.map(|ink| translated(ink, offset));
        result.paint = result.paint.map(|paint| translated(paint, offset));
        result.ascent = y * 0.5 + em * 0.25;
        result.descent = (y * 0.5 - em * 0.25).max(0.0);
        if kind == LineKind::Cases {
            self.delimited(Some('{'), result, None, level)
        } else {
            Ok(result)
        }
    }

    /// 检查绘制预算后向排版盒追加实心线段。
    fn rule(&mut self, result: &mut FormulaBox, rect: Rect) -> Result<(), FormulaDiagnostic> {
        self.budget.paint(0, 0)?;
        result.include_ink(rect);
        result.include_paint(expanded(rect, self.feather * 0.5));
        result.ascent = result.ascent.max(-rect.min.y);
        result.descent = result.descent.max(rect.max.y);
        result.items.push(FormulaPaint::Rule { rect });
        Ok(())
    }

    /// 检查点数和字节预算后追加描边路径，抗锯齿扩边只计入绘制范围。
    fn path(
        &mut self,
        result: &mut FormulaBox,
        points: &[Vec2],
        width: f32,
    ) -> Result<(), FormulaDiagnostic> {
        self.budget
            .paint(points.len(), std::mem::size_of_val(points))?;
        let Some(_) = points.first() else {
            return Ok(());
        };
        for &point in points {
            if !finite(point) {
                return Err(diagnostic(
                    FormulaDiagnosticCode::Layout,
                    "Non-finite formula decoration",
                ));
            }
        }
        // 复用渲染器的斜接计算；抗锯齿留边只属于最终绘制包围范围，
        // 嵌套根号或定界符时，不将其再次计入结构间距。
        let ink = cell_graphics::paint::open_polyline_aa_bounds(points, width, 0.0)
            .ok_or_else(|| diagnostic(FormulaDiagnosticCode::Layout, "Invalid formula stroke"))?;
        let paint = cell_graphics::paint::open_polyline_aa_bounds(points, width, self.feather)
            .ok_or_else(|| {
                diagnostic(FormulaDiagnosticCode::Layout, "Invalid formula AA stroke")
            })?;
        result.include_ink(ink);
        result.include_paint(paint);
        result.ascent = result.ascent.max(-ink.min.y);
        result.descent = result.descent.max(ink.max.y);
        result.items.push(FormulaPaint::Path {
            points: points.to_vec(),
            width,
        });
        Ok(())
    }
}

fn math_variable(character: char) -> bool {
    character.is_ascii_alphabetic()
        || ('α'..='ω').contains(&character)
        || matches!(character, 'ϑ' | 'ϕ' | 'ϖ' | 'ϱ' | 'ϵ')
}

fn atom_class(node: &Node) -> Option<AtomClass> {
    match node {
        Node::Space(_) => None,
        Node::Atom { class, .. } => Some(*class),
        Node::Scripts { base, .. } => atom_class(base),
        Node::Upright(body) => atom_class(body),
        _ => Some(AtomClass::Ordinary),
    }
}

fn atom_spacing(left: AtomClass, right: AtomClass, compact: bool) -> f32 {
    if compact || left == AtomClass::Open || right == AtomClass::Close {
        0.0
    } else if left == AtomClass::Relation || right == AtomClass::Relation {
        5.0 / 18.0
    } else if left == AtomClass::Binary || right == AtomClass::Binary {
        4.0 / 18.0
    } else if left == AtomClass::Punctuation {
        3.0 / 18.0
    } else {
        0.0
    }
}

fn diagnostic(code: FormulaDiagnosticCode, message: &str) -> FormulaDiagnostic {
    // 精确源码范围由解析器提供；准备失败描述整个表达式，
    // 不虚构语法树未保存的偏移。
    FormulaDiagnostic {
        code,
        span: 0..0,
        message: message.to_owned(),
    }
}

fn budget_error() -> FormulaDiagnostic {
    diagnostic(
        FormulaDiagnosticCode::Budget,
        "Formula preparation budget exceeded",
    )
}

fn union(a: Rect, b: Rect) -> Rect {
    Rect::from_min_max(
        Vec2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
        Vec2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
    )
}

fn translated(rect: Rect, offset: Vec2) -> Rect {
    Rect::from_min_max(rect.min + offset, rect.max + offset)
}

fn expanded(rect: Rect, padding: f32) -> Rect {
    let padding = Vec2::new(padding, padding);
    Rect::from_min_max(rect.min - padding, rect.max + padding)
}

fn finite(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn cubic(points: [Vec2; 4], t: f32) -> Vec2 {
    let u = 1.0 - t;
    points[0] * (u * u * u)
        + points[1] * (3.0 * u * u * t)
        + points[2] * (3.0 * u * t * t)
        + points[3] * (t * t * t)
}

#[cfg(test)]
mod tests;
