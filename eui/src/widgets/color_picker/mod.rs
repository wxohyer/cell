//! Ant Design 风格的保留式颜色编辑器；候选颜色仍是宿主持有的草稿。

use super::{Select, SelectOption, TextInput};
use crate::geometry::rect_contains;
use fields::ColorField;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiColorSource,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    frame::Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

mod fields;
mod interaction;
mod layout;
mod render;
mod state;
#[cfg(test)]
mod tests;
mod value;

pub(crate) use render::render_color_picker_popup;
pub use state::{
    ColorFormat, ColorPickerEvent, ColorPickerMode, ColorPickerPart, ColorPickerPlacement,
    ColorPickerSize, ColorPickerStyle, ColorPickerTrigger, ColorPresetGroup,
};
use state::{
    ColorPickerChildren, ColorPickerGeometry, ColorPickerModel, GestureState, color32_to_hsva,
    hsva_to_color32,
};
pub use value::{ColorPickerValue, ColorStop};

/// 保留色板交互和字段草稿，组合标准输入控件并向宿主报告颜色候选。
#[derive(Clone, Debug)]
pub struct ColorPicker {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    model: ColorPickerModel,
    geometry: ColorPickerGeometry,
    style: ColorPickerStyle,
    children: ColorPickerChildren,
    gesture: GestureState,
    hovered: Option<ColorPickerPart>,
    trigger_hovered: bool,
    active_part: ColorPickerPart,
    hover_delay: f32,
    focused: bool,
    focus_visible: bool,
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for ColorPicker {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        self.route_event(ctx, event);
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.palette_visible() {
            if !self.model.disabled_format {
                visitor(&self.children.format_select);
            }
            for i in self.active_field_indices() {
                visitor(self.field(i));
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.palette_visible() {
            if !self.model.disabled_format {
                visitor(&mut self.children.format_select);
            }
            for i in self.active_field_indices() {
                visitor(self.field_mut(i));
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size_impl()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_impl(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.geometry.trigger_bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_impl(renderer);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.model.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.model.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.model.dirty = false;
        self.model.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        let mut style = super::select::SelectStyle::from_theme(theme);
        style.padding = Vec2::new(3., 2.);
        style.font_size = 12.;
        style.action_width = 12.;
        style.border_width = 0.;
        style.popup_width = 72.;
        style.option_height = 26.;
        *self.children.format_select.style_mut() = style;
        if self.model.theme_managed {
            let height = match self.model.size {
                ColorPickerSize::Small => 24.,
                ColorPickerSize::Middle => 32.,
                ColorPickerSize::Large => 40.,
            };
            self.style = ColorPickerStyle::from_theme(theme);
            self.style.trigger_size.y = height;
            self.style.swatch_size = height - 8.;
            self.style.trigger_corner_radii = CornerRadii::same(match self.model.size {
                ColorPickerSize::Small => 4.,
                ColorPickerSize::Middle => 6.,
                ColorPickerSize::Large => 8.,
            });
            self.style.font_size = if self.model.size == ColorPickerSize::Large {
                16.
            } else {
                14.
            };
            if let Some(customize) = self.model.theme_style {
                customize(theme, &mut self.style);
            }
            self.model.layout_dirty = true;
            self.model.dirty = true;
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        let state_bounds_override = self.is_popup_visible().then(|| {
            let bounds = self.geometry.trigger_bounds;
            Rect::from_min_max(
                Vec2::new(
                    bounds.min.x.min(self.geometry.popup_bounds.min.x),
                    bounds.min.y.min(self.geometry.popup_bounds.min.y),
                ),
                Vec2::new(
                    bounds.max.x.max(self.geometry.popup_bounds.max.x),
                    bounds.max.y.max(self.geometry.popup_bounds.max.y),
                ),
            )
        });
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.model.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            needs_frame: self.hover_delay > 0.,
            enabled: self.model.enabled,
            state_bounds_override,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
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

impl crate::widgets::widget::OverlayWidget for ColorPicker {
    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.popup_bounds().map(|bounds| {
            let mut descriptor = super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::ColorPicker,
                bounds,
            );
            descriptor.focus_scope = true;
            descriptor
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if self.model.inline_palette || !self.model.open {
            return None;
        }
        let cancel = self.cancel_edit();
        self.set_open(false);
        let mut update =
            WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Closed));
        update.actions.extend(cancel.actions);
        Some(update)
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.model.inline_palette {
            render_color_picker_popup(self, renderer);
        }
    }
}

impl crate::widgets::widget::ClipboardWidget for ColorPicker {
    fn retire_text_edit_session(&mut self, suppress_blur_once: bool) {
        self.children
            .hex_field
            .retire_text_edit_session(suppress_blur_once);
        for field in &mut self.children.fields {
            field.retire_text_edit_session(suppress_blur_once);
        }
    }

    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        self.child_edited(source)
    }

    fn descendant_semantics_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        if source == self.children.format_select.id() {
            self.sync_format_selection()
        } else {
            self.child_edited(source)
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ColorPicker {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        self.perform_semantics_action_impl(target, action)
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            label: self.field_label.as_ref().and_then(|label| {
                label
                    .name(&mut crate::SemanticsBudget::unlimited())
                    .expect("unlimited built-in semantics")
            }),
            actions: if self.model.enabled {
                let mut actions = vec![
                    crate::SemanticsActionKind::Activate,
                    crate::SemanticsActionKind::SetValue,
                ];
                if !self.model.inline_palette {
                    actions.push(if self.model.open {
                        crate::SemanticsActionKind::Collapse
                    } else {
                        crate::SemanticsActionKind::Expand
                    });
                    if self.model.open {
                        actions.push(crate::SemanticsActionKind::Dismiss);
                    }
                }
                actions
            } else {
                vec![]
            },
            value: self
                .model
                .picker_value
                .as_ref()
                .map(ColorPickerValue::to_css),
            expanded: (!self.model.inline_palette).then_some(self.model.open),
            ..WidgetSemantics::default()
        }
    }
}

impl crate::widgets::widget::WidgetSurface for ColorPicker {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size_impl();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.geometry.trigger_bounds != rect {
            self.geometry.trigger_bounds = rect;
            self.model.dirty = true;
        }
        self.geometry.trigger_clear_bounds = Rect::from_min_max(
            Vec2::new(
                self.geometry.trigger_bounds.max.x - self.style.action_width,
                self.geometry.trigger_bounds.min.y,
            ),
            self.geometry.trigger_bounds.max,
        );
        self.update_popup_bounds();
        self.model.layout_dirty = false;
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.children.format_select);
        visitor(&self.children.hex_field);
        for child in &self.children.fields {
            visitor(child);
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.children.format_select);
        visitor(&mut self.children.hex_field);
        for child in &mut self.children.fields {
            visitor(child);
        }
    }
}

fn color_action_source(part: ColorPickerPart) -> UiColorSource {
    match part {
        ColorPickerPart::Palette => UiColorSource::Palette,
        ColorPickerPart::Hue => UiColorSource::Hue,
        ColorPickerPart::Alpha => UiColorSource::Alpha,
        ColorPickerPart::Format => UiColorSource::Format,
        ColorPickerPart::Preset(index) => UiColorSource::Preset(index),
        ColorPickerPart::Clear => UiColorSource::Clear,
        _ => UiColorSource::Palette,
    }
}

fn normalized_x(rect: Rect, x: f32) -> f32 {
    ((x - rect.min.x) / rect.width().max(f32::EPSILON)).clamp(0.0, 1.0)
}

fn normalized_y(rect: Rect, y: f32) -> f32 {
    ((y - rect.min.y) / rect.height().max(f32::EPSILON)).clamp(0.0, 1.0)
}
