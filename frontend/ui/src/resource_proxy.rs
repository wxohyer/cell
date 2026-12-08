//! 作者侧资源引用占位显示，以及共享运行代理的重导出。
use eui::WidgetSurface;
pub use cell_player::ui::resource_proxy::*;
use eui::{
    LayoutConstraints, LayoutSupport, Renderer, SemanticsRole, Widget, WidgetId, WidgetRef,
    WidgetSemantics,
};
use math::{Rect, Vec2};
use std::any::Any;
/// 仅供作者视图显示的资源引用，不含子场景、VM、输入动作或作者写入端口。
/// 外层实际承载控件仍与原来源节点对应。
pub(crate) struct UiResourcePlaceholder {
    id: WidgetId,
    bounds: Rect,
    title: String,
    reference: String,
    theme: eui::Theme,
    dirty: bool,
}
impl UiResourcePlaceholder {
    pub(crate) fn new_widget(
        name: &str,
        asset: db::AssetId,
        pinned: Option<db::AssetRevisionId>,
    ) -> WidgetRef {
        Box::new(Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title: if name.starts_with("resourceinstance-") {
                "UI 资源引用".into()
            } else {
                name.into()
            },
            reference: format!(
                "{}{}",
                asset,
                if pinned.is_some() {
                    " · 固定版本"
                } else {
                    " · 浮动引用"
                }
            ),
            theme: eui::Theme::default(),
            dirty: true,
        })
    }
}
impl Widget for UiResourcePlaceholder {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(160., 48.)
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        self.dirty = true;
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        renderer.draw_rect(
            self.bounds,
            Some(self.theme.palette.field),
            Some(eui::StrokeStyle::new(self.theme.palette.border, 1.)),
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 6.),
            &self.title,
            self.theme.palette.text,
            12.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        renderer.draw_text(
            self.bounds.min + Vec2::new(8., 25.),
            &self.reference,
            self.theme.palette.muted,
            10.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        renderer.pop_clip();
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for UiResourcePlaceholder {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            label: Some(format!("{}，{}", self.title, self.reference)),
            read_only: true,
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for UiResourcePlaceholder {
    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }
}
