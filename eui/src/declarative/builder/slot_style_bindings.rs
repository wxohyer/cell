//! Parent-owned theme patches. Bindings retain authored sources, never geometry.
use super::layout_validation::ValidatedSlot;
use super::*;

pub(super) struct SlotStyleBinding {
    pub parent: WidgetId,
    pub kind: SlotParentKind,
    pub sources: BTreeMap<String, StyleSource>,
    element: UiElement,
}

pub(crate) struct PreparedThemeStyles {
    pub(super) widgets: Vec<(WidgetId, PreparedWidgetStyle)>,
    pub(super) slots: Vec<(WidgetId, PreparedWidgetStyle)>,
}

fn widget_layout(widget: &dyn Widget) -> WidgetLayoutDescriptor {
    WidgetLayoutDescriptor {
        capability: match widget.layout_support() {
            crate::LayoutSupport::Slot => WidgetLayoutCapability::Slot,
            crate::LayoutSupport::LegacyIntrinsic => WidgetLayoutCapability::LegacyIntrinsic,
        },
        participation: Some(widget.layout_participation()),
        ..Default::default()
    }
}

impl Builder<'_> {
    pub(super) fn register_slot_style(
        &mut self,
        element: &UiElement,
        parent: WidgetId,
        child: &dyn Widget,
        kind: SlotParentKind,
    ) -> Result<(), DeclarativeError> {
        let (resolved, _, sources) = layout_validation::resolve_layout(
            element,
            self.styles,
            self.theme,
            self.factories.descriptor(&element.tag).as_ref(),
        )?;
        layout_validation::validate_incoming_slot(&resolved, Some(kind), widget_layout(child))?;
        let mut element = element.clone();
        element.children.clear();
        element.text.clear();
        // Retain non-Slot attributes only for cross-field validation (e.g. legacy width).
        element
            .attributes
            .retain(|name, _| !name.starts_with("slot-"));
        self.slot_style_bindings.insert(
            child.id(),
            SlotStyleBinding {
                parent,
                kind,
                sources,
                element,
            },
        );
        Ok(())
    }
}

impl BuildOutput {
    /// Owner of a child's incoming declarative Slot, independent of author IDs.
    pub fn slot_parent(&self, child: WidgetId) -> Option<WidgetId> {
        self.slot_style_bindings
            .get(&self.attachment_widget(child))
            .map(|binding| binding.parent)
    }

    /// Effective CSS / inline / XML source, retained across successful and failed themes.
    pub fn slot_style_source(&self, child: WidgetId, field: &str) -> StyleSource {
        self.slot_style_bindings
            .get(&self.attachment_widget(child))
            .and_then(|binding| binding.sources.get(field))
            .cloned()
            .unwrap_or_default()
    }

    /// Failed Slot theme updates, bounded to one diagnostic per bound child.
    /// A successful theme transaction clears these diagnostics.
    pub fn slot_style_diagnostics(&self) -> BTreeMap<WidgetId, String> {
        self.slot_style_diagnostics.borrow().clone()
    }

    pub(super) fn prepare_slot_styles(
        &self,
        scene: &UiScene,
        theme: &Theme,
    ) -> Result<Vec<(WidgetId, PreparedWidgetStyle)>, DeclarativeError> {
        let mut patches = Vec::new();
        let mut first_error = None;
        for (&child, binding) in &self.slot_style_bindings {
            if !binding
                .sources
                .values()
                .any(|source| matches!(source, StyleSource::ThemeToken(_)))
            {
                continue;
            }
            let result = (|| {
                let style = ResolvedStyle::from_sources(binding.sources.clone(), theme)?;
                let mut element = binding.element.clone();
                element.attributes.extend(style.properties().clone());
                let Some(layout) = scene.with_widget(child, widget_layout) else {
                    return Ok(None);
                };
                let Some(slot) = layout_validation::validate_incoming_slot(
                    &element,
                    Some(binding.kind),
                    layout,
                )?
                else {
                    return Ok(None);
                };
                if binding.kind == SlotParentKind::Grid {
                    let cell_size = scene
                        .with_widget(binding.parent, |parent| {
                            if let Some(grid) = parent.as_any().downcast_ref::<GridPanel>() {
                                grid.cell_size()
                            } else if let Some(grid) =
                                parent.as_any().downcast_ref::<UniformGridPanel>()
                            {
                                grid.cell_size()
                            } else {
                                None
                            }
                        })
                        .flatten();
                    if let ValidatedSlot::Overlay(slot) = slot {
                        layout_slots::validate_grid_slot_basis(&element, &slot, cell_size)?;
                    }
                }
                Ok(scene
                    .with_widget(binding.parent, |parent| prepare_patch(parent, child, slot))
                    .flatten())
            })();
            match result {
                Ok(Some(patch)) => patches.push((binding.parent, patch)),
                Ok(None) => {}
                Err(error) => {
                    self.slot_style_diagnostics.borrow_mut().insert(
                        child,
                        format!("parent {:?}, child {:?}: {error}", binding.parent, child),
                    );
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(patches),
        }
    }

    pub(super) fn apply_slot_styles(
        &mut self,
        scene: &mut UiScene,
        patches: Vec<(WidgetId, PreparedWidgetStyle)>,
    ) {
        for (parent, patch) in patches {
            scene.with_widget_mut_preserving_structure(parent, |widget| patch.apply(widget));
        }
        self.slot_style_diagnostics.borrow_mut().clear();
    }
}

fn prepare_patch(
    parent: &dyn Widget,
    child: WidgetId,
    slot: ValidatedSlot,
) -> Option<PreparedWidgetStyle> {
    macro_rules! patch {
        ($ty:ty, $slot:expr) => {{
            let value = $slot;
            let parent = parent.as_any().downcast_ref::<$ty>()?;
            let previous = parent.slot(child)?;
            if *previous == value {
                return None;
            }
            Some(PreparedWidgetStyle::new(move |parent| {
                // Preparation checked the same child's actual capability and Slot parser.
                // No widget topology can change between preparation and synchronous apply.
                parent
                    .as_any_mut()
                    .downcast_mut::<$ty>()
                    .expect("prepared Slot parent")
                    .set_slot(child, value)
                    .expect("validated Slot patch");
            }))
        }};
    }
    match slot {
        ValidatedSlot::Anchor(slot) => patch!(crate::AnchorPanel, slot),
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<GridPanel>() => {
            patch!(GridPanel, slot)
        }
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<UniformGridPanel>() => {
            patch!(UniformGridPanel, slot)
        }
        ValidatedSlot::Overlay(slot) if parent.as_any().is::<DockPanel>() => {
            patch!(DockPanel, slot)
        }
        ValidatedSlot::Overlay(slot) => patch!(crate::OverlayPanel, slot),
        ValidatedSlot::Item(slot) => patch!(WrapBox, slot),
        ValidatedSlot::Linear(slot) if parent.as_any().is::<HBox>() => patch!(HBox, slot),
        ValidatedSlot::Linear(slot) => patch!(VBox, slot),
    }
}

#[cfg(test)]
#[path = "slot_style_bindings_tests.rs"]
mod tests;
