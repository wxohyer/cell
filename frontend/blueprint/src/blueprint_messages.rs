//! Canvas-scoped presentation of standard EUI messages in the global overlay layer.
use eui::{Message, Widget, WidgetId};
use math::{Rect, Vec2};

pub struct BlueprintMessages {
    pub message: Message,
    pub viewport: Option<Rect>,
    global: bool,
    runtime_scope: Option<blueprint::RunId>,
}
impl BlueprintMessages {
    pub fn new_screen() -> Self {
        let mut message = Message::new();
        message.set_max_count(8);
        message.set_top(12.);
        Self {
            message,
            viewport: None,
            global: false,
            runtime_scope: None,
        }
    }

    pub fn runtime_scope(&self) -> Option<blueprint::RunId> {
        self.runtime_scope
    }

    /// Presentation lease only. A different run never inherits previous screen output.
    pub fn set_runtime_scope(&mut self, scope: Option<blueprint::RunId>) {
        if self.runtime_scope != scope {
            self.message.destroy(None);
            self.runtime_scope = scope;
        }
    }
    pub fn register(
        registry: &mut eui::WidgetFactoryRegistry,
    ) -> Result<(), eui::DeclarativeError> {
        registry.register("BlueprintMessages", |_, _| {
            let mut message = Message::new();
            message.set_max_count(8);
            message.set_top(12.);
            Ok(Box::new(Self {
                message,
                viewport: None,
                global: false,
                runtime_scope: None,
            }))
        })?;
        registry.register("SingleEventMessages", |_, _| {
            Ok(Box::new(Self::new_screen()))
        })?;
        registry.register_layout_descriptor(
            "SingleEventMessages",
            eui::WidgetLayoutDescriptor {
                participation: Some(eui::LayoutParticipation::Overlay),
                ..Default::default()
            },
        )?;
        registry.register("ProjectImportMessages", |_, _| {
            let mut message = Message::new();
            message.set_max_count(2);
            message.set_top(48.);
            Ok(Box::new(Self {
                message,
                viewport: None,
                global: true,
                runtime_scope: None,
            }))
        })?;
        registry.register_layout_descriptor(
            "BlueprintMessages",
            eui::WidgetLayoutDescriptor {
                participation: Some(eui::LayoutParticipation::Overlay),
                ..Default::default()
            },
        )?;
        registry.register_layout_descriptor(
            "ProjectImportMessages",
            eui::WidgetLayoutDescriptor {
                participation: Some(eui::LayoutParticipation::Overlay),
                ..Default::default()
            },
        )?;
        Ok(())
    }
}
impl Widget for BlueprintMessages {
    fn id(&self) -> WidgetId {
        self.message.id()
    }
    fn bounds(&self) -> Rect {
        self.message.bounds()
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn layout_participation(&self) -> eui::LayoutParticipation {
        eui::LayoutParticipation::Overlay
    }
    fn layout(&mut self, _: Vec2, _: Vec2) {}
    fn render(&self, _: &mut eui::Renderer) {}
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.message.apply_theme(theme);
    }
    fn semantics(&self) -> eui::WidgetSemantics {
        self.message.semantics()
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        self.message.invalidation()
    }
    fn is_dirty(&self) -> bool {
        self.message.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.message.mark_clean();
    }
    fn needs_frame(&self) -> bool {
        self.message.needs_frame()
    }
    fn update_frame(&mut self, delta: f32, theme: eui::MotionTheme) -> eui::WidgetUpdate {
        self.message.update_frame(delta, theme)
    }
    fn apply_event_state(
        &mut self,
        state: eui::EventState,
        delta: f32,
        theme: eui::MotionTheme,
    ) -> eui::WidgetUpdate {
        self.message.apply_event_state(state, delta, theme)
    }
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        self.message.overlay_descriptor().map(|mut descriptor| {
            if !self.global {
                descriptor.pointer_policy = eui::OverlayPointerPolicy::PassThrough;
            }
            descriptor
        })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        if self.global {
            self.message.set_available_bounds(viewport);
            return;
        }
        if let Some(bounds) = self.viewport {
            let min = Vec2::new(
                bounds.min.x.max(viewport.min.x),
                bounds.min.y.max(viewport.min.y),
            );
            let max = Vec2::new(
                bounds.max.x.min(viewport.max.x),
                bounds.max.y.min(viewport.max.y),
            );
            if max.x > min.x && max.y > min.y {
                self.message
                    .set_available_bounds(Rect::from_min_max(min, max));
                return;
            }
        }
        self.message.destroy(None);
    }
    fn render_overlay(&self, renderer: &mut eui::Renderer) {
        self.message.render_overlay(renderer);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn runtime_scope_replacement_and_stop_clear_previous_screen_messages() {
        let first = cell_id::SystemIdGenerator.generate::<blueprint::RunId>();
        let second = cell_id::SystemIdGenerator.generate::<blueprint::RunId>();
        let mut view = BlueprintMessages {
            message: Message::new(),
            viewport: None,
            global: false,
            runtime_scope: None,
        };
        view.set_runtime_scope(Some(first));
        view.message.info("first");
        view.set_runtime_scope(Some(first));
        assert_eq!(view.message.items().len(), 1);
        view.set_runtime_scope(Some(second));
        assert!(view.message.is_empty());
        view.message.info("second");
        view.set_runtime_scope(None);
        assert!(view.message.is_empty());
    }
}
