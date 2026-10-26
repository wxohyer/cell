//! 进度展示的有界配置；不持有作品、输入或宿主调度状态。

use std::fmt;

use math::Color32;

/// 单个进度控件允许的最大分段数。
pub const PROGRESS_MAX_STEPS: usize = 256;
/// 分段颜色数组允许的最大颜色数。
pub const PROGRESS_MAX_COLORS: usize = 256;
/// 线性渐变允许的最大色标数。
pub const PROGRESS_MAX_GRADIENT_STOPS: usize = 16;
/// 自定义信息文字允许的最大 UTF-8 字节数。
pub const PROGRESS_MAX_TEXT_BYTES: usize = 1024;

/// 进度轨道的几何形态。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressKind {
    /// 水平线形轨道。
    #[default]
    Line,
    /// 完整圆环。
    Circle,
    /// 带缺口的仪表盘圆环。
    Dashboard,
}

/// 进度的业务展示状态；不会产生用户 Action。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressStatus {
    /// 根据完成比例派生普通或成功状态。
    #[default]
    Auto,
    /// 明确保持普通展示。
    Normal,
    /// 在线形有完成段时播放活动高光；显式状态在 100% 时仍保留。
    Active,
    /// 显示异常语义颜色与标记。
    Exception,
    /// 显示成功语义颜色与标记。
    Success,
}

/// 轨道端点截面；圆弧的方形端点延伸半个线宽，线形的 Butt 与 Square 都是零圆角。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressLinecap {
    /// 圆形端点。
    #[default]
    Round,
    /// 在端点处平截。
    Butt,
    /// 圆弧延伸半个线宽后平截；线形与 Butt 保持相同长度。
    Square,
}

/// 主题尺寸档位；显式 `ProgressBarStyle::preferred_size` 仍保留。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressSize {
    /// 线形 8 px 轨道、圆环 120 px。
    #[default]
    Default,
    /// 线形 6 px 轨道、圆环 60 px。
    Small,
}

/// 信息文字位于轨道内还是轨道外。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressInfoPlacement {
    /// 在线形轨道内或圆环中央显示。
    Inner,
    /// 在线形轨道旁显示；圆环仍使用中央信息区。
    #[default]
    Outer,
}

/// 信息文字在线形轨道中的水平方向对齐。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressInfoAlign {
    /// 靠近轨道起点。
    Start,
    /// 居中。
    Center,
    /// 靠近轨道终点。
    #[default]
    End,
}

/// 信息文字的展示位置；数值变化不改变其固定布局槽。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProgressPercentPosition {
    /// 文字位于轨道内还是轨道外。
    pub placement: ProgressInfoPlacement,
    /// 在线形中的水平方向对齐。
    pub align: ProgressInfoAlign,
}

/// 仪表盘缺口的中心方向；Start 和 End 分别表示左侧与右侧。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProgressGapPlacement {
    /// 上侧。
    Top,
    /// 下侧。
    #[default]
    Bottom,
    /// 左侧。
    Start,
    /// 右侧。
    End,
}

/// 有界分段轨道；线形间距使用逻辑像素，圆形按 100×100 坐标缩放。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressSteps {
    /// 1 至 [`PROGRESS_MAX_STEPS`] 个分段。
    pub count: usize,
    /// 非负且有限的间距：Line 使用逻辑像素，Circle/Dashboard 按实际直径除以 100 缩放。
    pub gap: f32,
}

/// 线性渐变中的一个色标；偏移使用 0 至 1。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProgressGradientStop {
    /// 沿轨道方向的归一化位置。
    pub offset: f32,
    /// 作者 sRGB 颜色。
    pub color: Color32,
}

/// 已完成轨道的颜色来源；Theme 保留共享主题继承。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ProgressStroke {
    /// 使用主题或显式旧样式中的填充色。
    #[default]
    Theme,
    /// 使用单个显式颜色。
    Solid(Color32),
    /// 按分段索引使用颜色；不足的颜色沿用最后一项。
    Colors(Vec<Color32>),
    /// 使用有界、排序的线性渐变；角度采用 CSS 方向，90 度朝右。
    Gradient {
        /// 排序的有限色标。
        stops: Vec<ProgressGradientStop>,
        /// 有限的 CSS 角度。
        angle: f32,
    },
}

/// 完整进度展示配置；`set_config` 原子验证后应用，不改变当前值与 Widget 身份。
#[derive(Clone, Debug, PartialEq)]
pub struct ProgressConfig {
    /// 轨道几何形态。
    pub kind: ProgressKind,
    /// 状态语义及活动效果。
    pub status: ProgressStatus,
    /// 显式信息开关；None 继续使用兼容样式的 show_value。
    pub show_info: Option<bool>,
    /// 自定义静态信息文字；None 使用百分比或状态标记。
    pub info_text: Option<String>,
    /// 从总轨道起点计算的成功百分比，限制在 0 至 100。
    pub success_percent: Option<f32>,
    /// 成功段的显式颜色；None 使用主题 success。
    pub success_color: Option<Color32>,
    /// 已完成轨道的颜色来源。
    pub stroke: ProgressStroke,
    /// 显式线宽：Line 使用逻辑像素，Circle/Dashboard 使用直径百分比；必须有限且大于零。
    /// None 在线形使用尺寸档位，圆形使用直径的 6% 且至少 3 px；显式百分比无此最小限制。
    pub stroke_width: Option<f32>,
    /// 连续轨道的端点截面；分段统一使用平截端点并忽略此字段。
    pub linecap: ProgressLinecap,
    /// 主题尺寸档位。
    pub size: ProgressSize,
    /// 信息文字位置。
    pub percent_position: ProgressPercentPosition,
    /// 可选的有界分段配置。
    pub steps: Option<ProgressSteps>,
    /// 仪表盘缺口角度，限制在 0 至 295 度；完整圆环不使用缺口。
    pub gap_degree: f32,
    /// 仪表盘缺口的中心方向。
    pub gap_placement: ProgressGapPlacement,
    /// 是否允许共享主题控制的数值过渡和活动高光。
    pub animate: bool,
}

impl Default for ProgressConfig {
    fn default() -> Self {
        Self {
            kind: ProgressKind::Line,
            status: ProgressStatus::Auto,
            show_info: None,
            info_text: None,
            success_percent: None,
            success_color: None,
            stroke: ProgressStroke::Theme,
            stroke_width: None,
            linecap: ProgressLinecap::Round,
            size: ProgressSize::Default,
            percent_position: ProgressPercentPosition::default(),
            steps: None,
            gap_degree: 75.0,
            gap_placement: ProgressGapPlacement::Bottom,
            animate: true,
        }
    }
}

/// 配置校验失败的字段与原因；错误时旧配置保持不变。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProgressConfigError {
    /// 出错字段的稳定名称。
    pub field: &'static str,
    /// 可供诊断显示的原因。
    pub reason: &'static str,
}

impl fmt::Display for ProgressConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.field, self.reason)
    }
}

impl std::error::Error for ProgressConfigError {}

impl ProgressConfig {
    /// 校验完整配置的数值和资源预算；失败不修改调用方或控件状态。
    pub fn validate(&self) -> Result<(), ProgressConfigError> {
        let invalid = |field, reason| Err(ProgressConfigError { field, reason });
        if self
            .info_text
            .as_ref()
            .is_some_and(|text| text.len() > PROGRESS_MAX_TEXT_BYTES)
        {
            return invalid("info_text", "文字超过 1024 UTF-8 字节");
        }
        if self
            .success_percent
            .is_some_and(|value| !value.is_finite() || !(0.0..=100.0).contains(&value))
        {
            return invalid("success_percent", "必须是 0 至 100 的有限数值");
        }
        if self
            .stroke_width
            .is_some_and(|value| !value.is_finite() || value <= 0.0 || value > 4096.0)
        {
            return invalid("stroke_width", "必须大于零、有限且不超过 4096");
        }
        if let Some(steps) = self.steps {
            if steps.count == 0 || steps.count > PROGRESS_MAX_STEPS {
                return invalid("steps.count", "分段数必须为 1 至 256");
            }
            if !steps.gap.is_finite() || steps.gap < 0.0 || steps.gap > 4096.0 {
                return invalid("steps.gap", "间距必须非负、有限且不超过 4096");
            }
        }
        if !self.gap_degree.is_finite() || !(0.0..=295.0).contains(&self.gap_degree) {
            return invalid("gap_degree", "缺口角度必须为 0 至 295 度");
        }
        match &self.stroke {
            ProgressStroke::Colors(colors)
                if colors.is_empty() || colors.len() > PROGRESS_MAX_COLORS =>
            {
                return invalid("stroke", "颜色数组必须包含 1 至 256 项");
            }
            ProgressStroke::Gradient { stops, angle } => {
                if !angle.is_finite() {
                    return invalid("stroke.angle", "渐变角度必须有限");
                }
                if stops.is_empty() || stops.len() > PROGRESS_MAX_GRADIENT_STOPS {
                    return invalid("stroke.stops", "渐变必须包含 1 至 16 个色标");
                }
                if stops
                    .iter()
                    .any(|stop| !stop.offset.is_finite() || !(0.0..=1.0).contains(&stop.offset))
                    || stops.windows(2).any(|pair| pair[0].offset > pair[1].offset)
                {
                    return invalid("stroke.stops", "色标偏移必须有限、在 0 至 1 内且按升序排列");
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// 比较会影响固定信息槽或控件测量的配置；纯状态和颜色不参与布局。
    pub(super) fn same_layout(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.show_info == other.show_info
            && self.info_text == other.info_text
            && self.stroke_width == other.stroke_width
            && self.size == other.size
            && self.percent_position == other.percent_position
    }
}
