//! 流光公开配置与统一预算；Rust、声明式和作者验证复用同一不变量。

use math::Color32;

/// 单个容器允许的流光数量，约束每帧绘制工作量。
pub const BORDER_BEAM_MAX_COUNT: usize = 16;
/// 单条流光允许的渐变停靠点数量。
pub const BORDER_BEAM_MAX_GRADIENT_STOPS: usize = 16;

/// 沿方形渐变层由亮头到透明尾之前的颜色停靠点，percent 使用 0 至 100。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderBeamGradientStop {
    /// 有限的停靠百分比；可相等以表达硬边。
    pub percent: f32,
    /// 停靠颜色，包含调用方透明度。
    pub color: Color32,
}

/// 流光颜色来源；主题模式复用 EUI 主色与按钮悬停配色规则。
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BorderBeamColor {
    /// 继承当前主题主色及其共享悬停亮色。
    #[default]
    Theme,
    /// 单色亮段，仍保留组件提供的透明尾迹。
    Solid(Color32),
    /// 显式有序色标，位置映射到方形的前 70%，尾部自动渐隐。
    Gradient(Vec<BorderBeamGradientStop>),
}

/// 不改变内容测量的装饰配置；所有长度均为逻辑像素，duration 单位为秒。
#[derive(Clone, Debug, PartialEq)]
pub struct BorderBeamConfig {
    /// 主题、单色或显式渐变来源，不影响宿主本身的边框颜色。
    pub color: BorderBeamColor,
    /// 均匀错开相位的流光数量，1 至 16。
    pub count: usize,
    /// 完成整圈所需秒数，0.1 至 3600。
    pub duration: f32,
    /// 方形渐变层边长，0 至 4096；不是沿边框的路径长度。
    pub size: f32,
    /// 遮罩边框宽度，0 至 256；0 隐藏并停止动画。
    pub line_width: f32,
    /// 相对内容外框的外扩；None 继承直接 FrameContainer 子节点的描边宽度。
    pub outset: Option<f32>,
    /// 统一四角半径；None 继承直接 FrameContainer 子节点的四角，无框架时为零。
    pub radius: Option<f32>,
    /// 仅控制装饰开关，不禁用原有内容。
    pub enabled: bool,
    /// EUI 提供的宿主悬停策略；不改变内容的指针与键盘行为。
    pub hover_only: bool,
}

impl Default for BorderBeamConfig {
    fn default() -> Self {
        Self {
            color: BorderBeamColor::Theme,
            count: 1,
            duration: 6.0,
            size: 100.0,
            line_width: 1.0,
            outset: None,
            radius: None,
            enabled: true,
            hover_only: false,
        }
    }
}

/// 指出违反数值或资源预算的字段；失败不能部分更新控件。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("BorderBeam 配置无效：{0}")]
pub struct BorderBeamConfigError(pub &'static str);

impl BorderBeamConfig {
    /// 校验完整配置；渐变停靠点必须有序且有限，不隐式重排作者输入。
    pub fn validate(&self) -> Result<(), BorderBeamConfigError> {
        fn range(
            value: f32,
            min: f32,
            max: f32,
            field: &'static str,
        ) -> Result<(), BorderBeamConfigError> {
            if value.is_finite() && (min..=max).contains(&value) {
                Ok(())
            } else {
                Err(BorderBeamConfigError(field))
            }
        }
        if !(1..=BORDER_BEAM_MAX_COUNT).contains(&self.count) {
            return Err(BorderBeamConfigError("count"));
        }
        range(self.duration, 0.1, 3600.0, "duration")?;
        range(self.size, 0.0, 4096.0, "size")?;
        range(self.line_width, 0.0, 256.0, "line-width")?;
        if let Some(outset) = self.outset {
            range(outset, -4096.0, 4096.0, "outset")?;
        }
        if let Some(radius) = self.radius {
            range(radius, 0.0, 4096.0, "radius")?;
        }
        if let BorderBeamColor::Gradient(stops) = &self.color {
            if stops.is_empty() || stops.len() > BORDER_BEAM_MAX_GRADIENT_STOPS {
                return Err(BorderBeamConfigError("color stops"));
            }
            let mut previous = 0.0;
            for stop in stops {
                range(stop.percent, 0.0, 100.0, "color percent")?;
                if stop.percent < previous {
                    return Err(BorderBeamConfigError("color order"));
                }
                previous = stop.percent;
            }
        }
        Ok(())
    }
}
