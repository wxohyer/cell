use math::{Color32, CornerRadii};

use crate::{frame::Shadow, layout::metrics, style::Theme};

/// 面板外观相关参数
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub scrollbar: ScrollbarStyle,
}

impl Default for PanelStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl PanelStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            background: Some(theme.palette.surface),
            border_color: Some(theme.palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            shadow: Some(theme.shadow(crate::ShadowLevel::Card)),
            scrollbar: ScrollbarStyle::from_theme(theme),
        }
    }

    pub(crate) fn normalize_layout_metrics(&mut self) {
        self.border_width = metrics::extent(self.border_width);
        self.scrollbar.thickness = metrics::extent(self.scrollbar.thickness);
        self.scrollbar.padding = metrics::extent(self.scrollbar.padding);
        self.scrollbar.min_thumb_size = metrics::extent(self.scrollbar.min_thumb_size);
        self.scrollbar.border_width = metrics::extent(self.scrollbar.border_width);
    }
}

/// 滚动条轨道、滑块、可见性与交互尺寸的共享外观配置。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarStyle {
    /// 显式开启时将滚动条覆盖在内容上；默认关闭，按实际溢出为轨道预留布局空间。
    /// 是否预留仅由溢出决定，鼠标悬停和拖动显隐不会改变内容视口。
    pub overlay: bool,
    pub thickness: f32,
    pub padding: f32,
    pub min_thumb_size: f32,
    pub track_color: Color32,
    pub thumb_color: Color32,
    pub thumb_hover_color: Color32,
    pub thumb_pressed_color: Color32,
    pub track_corner_radii: CornerRadii,
    pub thumb_corner_radii: CornerRadii,
    pub border_color: Option<Color32>,
    pub border_width: f32,
}

impl Default for ScrollbarStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl ScrollbarStyle {
    pub const IDLE_ALPHA: u8 = 96;
    pub const HOVER_ALPHA: u8 = 144;
    pub const PRESSED_ALPHA: u8 = 176;

    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            overlay: false,
            thickness: 8.0,
            padding: 3.0,
            min_thumb_size: 24.0,
            // 参考 VS Code 保持轨道低干扰；
            // 指针进入滚动容器后由滑块提供可操作提示。
            track_color: Color32::transparent(),
            thumb_color: theme.palette.muted.with_alpha(Self::IDLE_ALPHA),
            thumb_hover_color: theme.palette.muted.with_alpha(Self::HOVER_ALPHA),
            thumb_pressed_color: theme.palette.accent.with_alpha(Self::PRESSED_ALPHA),
            track_corner_radii: CornerRadii::same(4.0),
            thumb_corner_radii: CornerRadii::same(4.0),
            border_color: None,
            border_width: 0.0,
        }
    }
}

impl PanelStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.scrollbar.overlay == other.scrollbar.overlay
            && self.scrollbar.thickness == other.scrollbar.thickness
            && self.scrollbar.padding == other.scrollbar.padding
            && self.scrollbar.min_thumb_size == other.scrollbar.min_thumb_size
            && self.scrollbar.track_corner_radii == other.scrollbar.track_corner_radii
            && self.scrollbar.thumb_corner_radii == other.scrollbar.thumb_corner_radii
            && self.scrollbar.border_width == other.scrollbar.border_width
    }
}
