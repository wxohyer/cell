//! 带样式、边框和内边距的文本标签控件。

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{SemanticsRole, Widget, WidgetId, WidgetSemantics};
use crate::{
    font::{FontFamilyList, FontRequest, FontRole, FontWeight, TextLayoutOptions},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

// A cloned Label is an independent caption; it must not publish into the original row.
#[derive(Default, Debug)]
struct CaptionLink(Option<std::sync::Arc<std::sync::RwLock<String>>>);
impl Clone for CaptionLink {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// 简易文本标签控件，支持背景、边框与内边距。
#[derive(Clone, Debug)]
pub struct Label {
    id: WidgetId,
    text: String,
    caption_link: CaptionLink,
    format: Option<String>,
    /// 作者数字文本自带的小数位（如 `1.00`）；无显式格式时数字刷新保留它，
    /// 避免绑定把 `1.00` 静默改写成 `1`。
    inferred_decimals: Option<usize>,
    style: LabelStyle,
    bounds: Rect,
    text_origin: Vec2,
    text_cache: super::visual::CachedMeasuredText,
    dirty: bool,
    layout_dirty: bool,
    theme_style: Option<fn(&crate::Theme, &mut LabelStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
}

impl Label {
    /// 按默认主题创建静态文本标签。
    pub fn new(text: impl Into<String>) -> Self {
        let mut label = Self::with_style(text, LabelStyle::default());
        label.theme_managed = true;
        label
    }

    /// 按显式字体与框架样式创建标签，不自动跟随主题。
    pub fn with_style(text: impl Into<String>, style: LabelStyle) -> Self {
        let text = text.into();
        let inferred_decimals = inferred_decimals(&text);
        let mut label = Self {
            id: Uuid::new_v4(),
            text,
            caption_link: Default::default(),
            format: None,
            inferred_decimals,
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            text_cache: super::visual::CachedMeasuredText::default(),
            dirty: true,
            layout_dirty: true,
            theme_managed: false,
            theme_style: None,
            declarative_managed: false,
        };
        label.text = label.format_text(label.text.clone());
        label.update_text_origin();
        label
    }

    /// 返回当前文本内容。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Associate a field with this caption, including later changes to its displayed text.
    pub fn field_label(&mut self) -> crate::semantics::FieldLabel {
        crate::semantics::FieldLabel::new(
            self.caption_link.0.get_or_insert_with(|| {
                std::sync::Arc::new(std::sync::RwLock::new(self.text.clone()))
            }),
        )
    }

    fn publish_caption(&self) {
        if let Some(link) = &self.caption_link.0 {
            link.write()
                .unwrap_or_else(|err| err.into_inner())
                .clone_from(&self.text);
        }
    }

    /// 按当前数字格式处理新文字，变化时更新文本起点并请求布局。
    /// 作者写入的带小数位数字（如 `1.00`）会成为后续数字刷新的小数位线索；
    /// 写入非数字或无小数位文本则清除线索。
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.inferred_decimals = inferred_decimals(&text);
        self.assign_text(self.format_text(text));
    }

    /// 内部赋值：不改小数位线索，避免数字刷新结果反过来成为新线索
    /// （如无线索时刷出 `12.345` 后，下一次刷新被粘成三位小数）。
    fn assign_text(&mut self, new_text: String) {
        if self.text != new_text {
            self.text = new_text;
            self.publish_caption();
            self.update_text_origin();
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 设置数字显示格式，支持十进制模式（`0.00`、`#.##`、`%.2f`、`{:.2}`）；
    /// 非数字标签文本保持原样。
    pub fn set_format(&mut self, format: impl Into<String>) {
        let _ = self.try_set_format(format);
    }

    /// The pinned Rust formatter accepts a u16 precision. Reject an invalid
    /// declaration before changing the stored format or formatting numeric text.
    pub fn try_set_format(&mut self, format: impl Into<String>) -> Result<(), &'static str> {
        let format = format.into();
        let format = format.trim();
        if decimal_places(format).is_some_and(|n| n > u16::MAX as usize) {
            return Err("Label format precision exceeds 65535 digits");
        }
        self.format = (!format.is_empty()).then(|| format.to_owned());
        let current = std::mem::take(&mut self.text);
        self.text = self.format_text(current);
        self.publish_caption();
        self.update_text_origin();
        self.dirty = true;
        self.layout_dirty = true;
        Ok(())
    }

    /// 返回当前格式配置。
    pub fn format(&self) -> Option<&str> {
        self.format.as_deref()
    }

    /// 按当前数字格式将数值转换为显示文字，必要时请求布局。
    /// 优先级：显式格式 > 作者文本小数位线索 > 最短往返表示（不截断精度）。
    pub fn set_numeric_value(&mut self, value: f64) {
        let text = self.format_number(value);
        self.assign_text(text);
    }

    fn format_text(&self, text: String) -> String {
        if self.format.is_none() {
            return text;
        }
        text.parse::<f64>()
            .ok()
            .map(|value| self.format_number(value))
            .unwrap_or(text)
    }

    fn format_number(&self, value: f64) -> String {
        // 显式格式带精度时以它为准；格式无精度线索时退到作者文本线索，
        // 两者都没有则用最短往返表示，绝不静默截断到一位小数。
        let decimals = self
            .format
            .as_deref()
            .and_then(decimal_places)
            .or(self.inferred_decimals);
        match decimals {
            Some(decimals) => format!("{value:.decimals$}"),
            None => format!("{value}"),
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &LabelStyle {
        &self.style
    }

    theme_style_setter!(LabelStyle);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut LabelStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn font_request(&self) -> FontRequest {
        FontRequest {
            families: self.style.font_families.clone(),
            weight: self.style.font_weight,
            ..FontRequest::role(self.style.font_role)
        }
    }

    fn text_options(&self) -> TextLayoutOptions {
        TextLayoutOptions {
            line_height: self.style.line_height,
            ..TextLayoutOptions::default()
        }
    }

    fn text_size(&self) -> Vec2 {
        self.text_cache.layout_size(
            &self.text,
            self.style.font_size,
            self.text_options(),
            &self.font_request(),
        )
    }

    fn update_text_origin(&mut self) {
        let padding = self.style.padding;
        let text_width = self.text_size().x;
        let spare = (self.bounds.width() - padding.x * 2.0 - text_width).max(0.0);
        let offset = match self.style.text_align {
            crate::widgets::HorizontalAlignment::Left => 0.0,
            crate::widgets::HorizontalAlignment::Center => spare * 0.5,
            crate::widgets::HorizontalAlignment::Right => spare,
        };
        let new_origin = Vec2::new(
            self.bounds.min.x + padding.x + offset,
            self.bounds.min.y + padding.y,
        );
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    fn set_layout_rect(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.update_text_origin();
    }
}

pub(crate) fn decimal_places(format: &str) -> Option<usize> {
    eui_declarative::label_format_precision(format)
}

/// 从作者写入的纯十进制数字文本推断小数位：`1.00` → 2，`.5` → 1。
/// 整数文本（`16`）、科学计数法与非数字文本不构成线索，返回 `None`，
/// 这样后续数字刷新走最短往返表示而不是被粘成零位小数。
fn inferred_decimals(text: &str) -> Option<usize> {
    let text = text.trim();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let (integer, fraction) = digits.split_once('.')?;
    if fraction.is_empty()
        || fraction.len() > u16::MAX as usize
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || (integer.is_empty() && fraction.is_empty())
    {
        return None;
    }
    text.parse::<f64>().ok().filter(|value| value.is_finite())?;
    Some(fraction.len())
}

impl Widget for Label {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        let text_size = self.text_size();
        let mut size = Vec2::new(
            text_size.x + self.style.padding.x * 2.0,
            text_size.y + self.style.padding.y * 2.0,
        );
        if let Some(min_size) = self.style.min_size {
            size.x = size.x.max(min_size.x);
            size.y = size.y.max(min_size.y);
        }
        size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(preferred.x.min(max_size.x), preferred.y.min(max_size.y));
        self.set_layout_rect(Rect::from_min_max(origin, origin + size));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if let Some(bg) = self.style.background {
            renderer.draw_rect(self.bounds, Some(bg), None);
        }
        if let Some(color) = self.style.border_color
            && self.style.border_width > 0.0
            && color.a() > 0
        {
            let half = self.style.border_width * 0.5;
            let inner = Rect::from_min_max(
                self.bounds.min + Vec2::splat(half),
                self.bounds.max - Vec2::splat(half),
            );
            if inner.max.x > inner.min.x && inner.max.y > inner.min.y {
                renderer.draw_rect(
                    inner,
                    None,
                    Some(StrokeStyle::new(color, self.style.border_width)),
                );
            }
        }

        if self.text.is_empty() {
            return;
        }
        let request = self.font_request();
        let options = self.text_options();
        if let Ok(measured) = self.text_cache.get_or_measure(
            renderer,
            &self.text,
            self.style.font_size,
            options,
            &request,
        ) {
            let _ = renderer.draw_measured_text(&measured, self.text_origin, self.style.text_color);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = LabelStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Label {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics::with_role(SemanticsRole::Text)
            .with_label(budget.copy_text(&self.text)?))
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }
}

impl crate::widgets::widget::WidgetSurface for Label {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect);
        self.layout_dirty = false;
    }
}

/// 标签控件的外观配置，包括字体、颜色与边距。
#[derive(Clone, Debug, PartialEq)]
pub struct LabelStyle {
    pub text_color: Color32,
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub padding: Vec2,
    pub font_size: f32,
    pub font_weight: FontWeight,
    pub text_align: crate::widgets::HorizontalAlignment,
    pub line_height: f32,
    pub font_role: FontRole,
    pub font_families: Option<FontFamilyList>,
    pub min_size: Option<Vec2>,
}

impl Default for LabelStyle {
    fn default() -> Self {
        Self {
            text_color: Color32::white(),
            background: None,
            border_color: None,
            border_width: 1.0,
            padding: Vec2::new(6.0, 3.0),
            font_size: 14.0,
            font_weight: FontWeight::REGULAR,
            text_align: crate::widgets::HorizontalAlignment::Left,
            line_height: 1.571_428_5,
            font_role: FontRole::Ui,
            font_families: None,
            min_size: None,
        }
    }
}

impl LabelStyle {
    /// 从主题解析标签的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            text_color: theme.palette.text,
            background: None,
            border_color: None,
            border_width: 1.0,
            padding: Vec2::new(6.0, 3.0),
            font_size: theme.typography.text.font_size,
            font_weight: FontWeight::REGULAR,
            text_align: crate::widgets::HorizontalAlignment::Left,
            line_height: theme.typography.text.line_height,
            font_role: theme.typography.body,
            font_families: None,
            min_size: None,
        }
    }
}

impl Label {
    fn apply_resolved_style(&mut self, style: LabelStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: LabelStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl LabelStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.padding == other.padding
            && self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.text_align == other.text_align
            && self.line_height == other.line_height
            && self.font_role == other.font_role
            && self.font_families == other.font_families
            && self.min_size == other.min_size
    }
}

impl Label {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::{WidgetExt, WidgetSurface};

    #[test]
    fn text_labels_preserve_preformatted_numbers_and_support_explicit_format() {
        let mut label = Label::new("1.00");
        assert_eq!(label.text(), "1.00");
        label.set_text("16.00");
        assert_eq!(label.text(), "16.00");
        // 作者文本带两位小数，数字刷新保留两位，不再静默截断成一位。
        label.set_numeric_value(12.345);
        assert_eq!(label.text(), "12.35");
        label.set_format("0.00");
        label.set_text("12.345");
        assert_eq!(label.text(), "12.35");
        label.set_text("rpm");
        assert_eq!(label.text(), "rpm");
    }

    #[test]
    fn numeric_refresh_keeps_author_decimal_places() {
        let mut label = Label::new("1.00");
        label.set_numeric_value(1.0);
        assert_eq!(label.text(), "1.00");
        label.set_numeric_value(2.5);
        assert_eq!(label.text(), "2.50");
        // 作者改写小数位后，线索随之更新。
        label.set_text("0.000");
        label.set_numeric_value(2.5);
        assert_eq!(label.text(), "2.500");
        // 克隆保留线索（声明式重建走构造路径，同样由作者文本推断）。
        let mut cloned = label.clone();
        cloned.set_numeric_value(3.0);
        assert_eq!(cloned.text(), "3.000");
    }

    #[test]
    fn numeric_refresh_without_format_clue_does_not_truncate() {
        let mut label = Label::new("rpm");
        label.set_numeric_value(12.345);
        assert_eq!(label.text(), "12.345");
        // 刷新结果不反过来成为线索：下一次整数值不被粘成三位小数。
        label.set_numeric_value(1.0);
        assert_eq!(label.text(), "1");
        // 整数作者文本同样不构成零位小数线索。
        label.set_text("16");
        label.set_numeric_value(12.345);
        assert_eq!(label.text(), "12.345");
        // 改成非数字文本清除旧线索。
        label.set_text("1.00");
        label.set_text("rpm");
        label.set_numeric_value(2.5);
        assert_eq!(label.text(), "2.5");
    }

    #[test]
    fn explicit_format_overrides_author_decimal_places() {
        let mut label = Label::new("1.000");
        label.set_format("%.2f");
        label.set_numeric_value(2.5);
        assert_eq!(label.text(), "2.50");
        label.set_text("12.345");
        assert_eq!(label.text(), "12.35");
    }

    #[test]
    fn slot_label_keeps_padding_and_honors_external_size_without_changing_legacy_layout() {
        let mut label = Label::new("Label");
        label.style_mut().padding = Vec2::new(7.0, 9.0);
        let style = label.style.clone();
        let origin = Vec2::new(20.0, 30.0);
        let preferred = label.preferred_size();
        label.layout(origin, preferred + Vec2::splat(100.0));
        assert_eq!(
            label.bounds(),
            Rect::from_min_max(origin, origin + preferred)
        );

        let slot = Rect::from_min_max(origin, origin + preferred + Vec2::splat(100.0));
        label.arrange_in_slot(slot);
        assert_eq!(label.bounds(), slot);
        assert_eq!(label.text_origin, origin + style.padding);
        assert_eq!(label.style, style);
        assert_eq!(label.layout_support(), crate::layout::LayoutSupport::Slot);
        label.mark_clean();
        label.arrange_in_slot(slot);
        assert_eq!(label.invalidation(), crate::WidgetInvalidation::Clean);
    }

    #[test]
    fn managed_label_tracks_theme_while_explicit_style_is_preserved() {
        let light = Theme::light();
        let mut managed = Label::new("managed");
        managed.apply_theme(&light);
        assert_eq!(managed.style().text_color, light.palette.text);

        let custom_style = LabelStyle {
            text_color: Color32::from_rgb(255, 0, 255),
            ..LabelStyle::default()
        };
        let mut custom = Label::with_style("custom", custom_style);
        custom.apply_theme(&light);
        assert_eq!(custom.style().text_color, Color32::from_rgb(255, 0, 255));
    }
    #[test]
    fn horizontal_text_alignment_uses_real_font_metrics_inside_padded_slot() {
        let mut label = Label::new("Login");
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 40.));
        label.arrange_in_slot(bounds);
        let left = label.text_origin.x;
        label.style_mut().text_align = crate::widgets::HorizontalAlignment::Right;
        label.arrange_in_slot(bounds);
        let right = label.text_origin.x;
        label.style_mut().text_align = crate::widgets::HorizontalAlignment::Center;
        label.arrange_in_slot(bounds);
        assert!((label.text_origin.x - (left + right) * 0.5).abs() < 0.001);
        assert!(right > left);
        label.style_mut().font_weight = FontWeight::SEMIBOLD;
        label.arrange_in_slot(bounds);
        assert!(label.invalidation() != crate::WidgetInvalidation::Clean);
    }
    #[test]
    fn relayout_reuses_measurements_beyond_the_shared_layout_cache_capacity() {
        let mut root = crate::layout::VBox::new();
        // 超过共享排版缓存的 4096 条上限。
        let ids: Vec<_> = (0..4500)
            .map(|index| root.push(Label::new(format!("row {index}"))))
            .collect();
        let atlas = std::rc::Rc::new(std::cell::RefCell::new(crate::FontAtlas::default()));
        let mut scene = crate::widgets::UiScene::from_boxed_with_shared_resources(
            Box::new(root),
            atlas.clone(),
            crate::UiTextureAtlas::default_shared(),
        );
        let size = Vec2::new(800.0, 600.0);
        scene.update(size, Default::default());
        let misses = atlas.borrow().text_layout_cache_stats().1;

        scene.with_widget_mut_preserving_structure(ids[0], |widget| {
            let label = widget.as_any_mut().downcast_mut::<Label>().unwrap();
            label.set_text("changed");
        });
        scene.update(size, Default::default());

        let added = atlas.borrow().text_layout_cache_stats().1 - misses;
        assert!(added <= 2, "unchanged labels were measured again: {added}");
    }
}
