//! Retained author preview built directly from IR. All geometry comes from EUI.
#[cfg(test)]
#[path = "p1_preview_qa_tests.rs"]
mod p1_independent_qa;
#[allow(unused_imports)]
use ui_editor::layout_document::{EuiSlotExt, IntoStoredSlot};
pub mod automation;
use automation::PreviewInput;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::declarative::{BuildOutput, StyleSheet, WidgetFactoryRegistry};
use eui::layout::{AnchorPanel, LayoutError, LayoutSupport, OverlayPanel};
use eui::{UiFrame, UiInput, UiScene, WidgetId};
use math::{Rect, Vec2};
use std::collections::BTreeMap;
use ui_editor::{
    UiNodeId,
    layout_document::{EuiSlot, LayoutBudget, LayoutDocument, StoredDockRegion, StoredSlot},
};

/// Opaque geometry lease, unique across preview hosts as well as rebuilds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewGeneration {
    epoch: UiNodeId,
    sequence: u64,
}
impl PreviewGeneration {
    pub(crate) fn instance_id(self) -> UiNodeId {
        self.epoch
    }
    pub fn same_instance(self, other: Self) -> bool {
        self.epoch == other.epoch
    }
}
#[derive(Clone, Debug)]
pub struct PreviewNodeGeometry {
    #[allow(dead_code)]
    pub node: UiNodeId,
    #[allow(dead_code)]
    pub widget: WidgetId,
    pub actual_bounds: Rect,
    /// Ancestor clipping in the same preview coordinates as actual_bounds.
    pub clip_rect: Rect,
    /// Available only for containers exposing an authoritative content rectangle.
    pub parent_content_rect: Option<Rect>,
    /// Exact-slot widgets retain the parent allocation as their bounds.
    #[allow(dead_code)]
    pub allocated_rect: Option<Rect>,
    pub visible: bool,
}
impl PreviewNodeGeometry {
    pub fn contains_visible_point(&self, point: Vec2) -> bool {
        self.visible
            && [self.actual_bounds, self.clip_rect].iter().all(|rect| {
                rect.width() > 0.0
                    && rect.height() > 0.0
                    && point.x >= rect.min.x
                    && point.y >= rect.min.y
                    && point.x <= rect.max.x
                    && point.y <= rect.max.y
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DisplayContext {
    widget: WidgetId,
    bounds: Rect,
    translation: Vec2,
    clip: Rect,
    visible: bool,
    allocated: bool,
    content: Option<Rect>,
}

fn translated(rect: Rect, delta: Vec2) -> Rect {
    Rect::from_min_max(rect.min + delta, rect.max + delta)
}

fn display_contexts(
    widget: &dyn eui::Widget,
    translation: Vec2,
    clip: Rect,
    ancestor_visible: bool,
    output: &mut Vec<DisplayContext>,
) {
    let visible = ancestor_visible && widget.visibility().is_visible();
    output.push(DisplayContext {
        widget: widget.id(),
        bounds: translated(widget.bounds(), translation),
        translation,
        clip,
        visible,
        allocated: widget.layout_support() == LayoutSupport::Slot,
        content: content_rect(widget),
    });
    let child_clip = widget.hit_test_children_clip().map_or(clip, |local_clip| {
        let own_clip = translated(local_clip, translation);
        let min = Vec2::new(
            clip.min.x.max(own_clip.min.x),
            clip.min.y.max(own_clip.min.y),
        );
        let max = Vec2::new(
            clip.max.x.min(own_clip.max.x).max(min.x),
            clip.max.y.min(own_clip.max.y).max(min.y),
        );
        Rect::from_min_max(min, max)
    });
    let child_translation = translation + widget.children_translation();
    widget.visit_all_children(&mut |child| {
        display_contexts(child, child_translation, child_clip, visible, output);
    });
}

fn content_rect(widget: &dyn eui::Widget) -> Option<Rect> {
    widget
        .as_any()
        .downcast_ref::<AnchorPanel>()
        .map(|p| p.content_rect())
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<OverlayPanel>()
                .map(|p| p.content_rect())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::HBox>()
                .and_then(|p| p.padding_insets().inset_rect(widget.bounds()).ok())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::VBox>()
                .and_then(|p| p.padding_insets().inset_rect(widget.bounds()).ok())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::layout::WrapBox>()
                .and_then(|p| p.content_rect())
        })
}
#[derive(Clone, Debug)]
pub struct PreviewGeometry {
    pub document_revision: u64,
    pub generation: PreviewGeneration,
    pub viewport: Vec2,
    pub nodes: BTreeMap<UiNodeId, PreviewNodeGeometry>,
}

/// Owns runtime widgets. Document transactions and design input interception belong to the host.
pub struct LayoutPreview {
    scene: UiScene,
    #[allow(dead_code)]
    output: BuildOutput,
    stylesheet: StyleSheet,
    widgets: BTreeMap<UiNodeId, WidgetId>,
    parents: BTreeMap<UiNodeId, UiNodeId>,
    slots: BTreeMap<UiNodeId, StoredSlot>,
    /// Actual child on each parent edge, including generated Visibility wrappers.
    slot_widgets: BTreeMap<UiNodeId, WidgetId>,
    visibility: BTreeMap<UiNodeId, WidgetId>,
    revision: u64,
    generation: PreviewGeneration,
    /// Transient accepted automation actions, including no-ops; never author state.
    automation_epoch: u64,
    geometry: Option<PreviewGeometry>,
    display_contexts: Vec<DisplayContext>,
    scratch_display_contexts: Vec<DisplayContext>,
}
impl LayoutPreview {
    #[allow(dead_code)]
    pub fn build(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        Self::build_with_shared_resources(
            document,
            revision,
            registry,
            budget,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
        )
    }
    /// Embedding hosts share atlases so the retained subtree uses the outer renderer's resources.
    pub fn build_with_shared_resources(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
        font: eui::SharedFontAtlas,
        images: eui::SharedImageAtlas,
    ) -> Result<Self, LayoutError> {
        Self::build_with_shared_resources_and_theme(
            document,
            revision,
            registry,
            budget,
            font,
            images,
            eui::Theme::default(),
        )
    }

    pub fn build_with_shared_resources_and_theme(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
        font: eui::SharedFontAtlas,
        images: eui::SharedImageAtlas,
        theme: eui::Theme,
    ) -> Result<Self, LayoutError> {
        let prepared = crate::prepared_scene::PreparedUiDocument::from_layout(
            document, revision, registry, budget,
        )?;
        let built = crate::prepared_scene::PreparedUiScene::build(
            &prepared, registry, font, images, theme, false,
        )?;
        Ok(Self {
            scene: built.scene,
            output: built.output,
            stylesheet: built.stylesheet,
            widgets: built.widgets,
            parents: built.parents,
            slots: built.slots,
            slot_widgets: built.slot_widgets,
            visibility: built.visibility,
            revision,
            generation: PreviewGeneration {
                epoch: SystemIdGenerator.generate(),
                sequence: 0,
            },
            automation_epoch: 0,
            geometry: None,
            display_contexts: Vec::new(),
            scratch_display_contexts: Vec::new(),
        })
    }
    /// The caller retires this disposable preview on any projection failure.
    pub fn apply_property_receipt(
        &mut self,
        receipt: &crate::UiPropertyReceipt,
        registry: &WidgetFactoryRegistry,
    ) -> Result<(), LayoutError> {
        if self.revision != receipt.before_revision {
            return Err(LayoutError::new("revision", "stale property projection"));
        }
        if receipt.nodes.is_empty() {
            self.revision = receipt.after_revision;
            if let Some(geometry) = self.geometry.as_mut() {
                geometry.document_revision = receipt.after_revision;
            }
            return Ok(());
        }
        let mut prepared = Vec::with_capacity(receipt.nodes.len());
        for patch in &receipt.nodes {
            let widget = *self
                .widgets
                .get(&patch.after.id)
                .ok_or_else(|| LayoutError::new("target", "property widget missing"))?;
            let mut attributes = patch.after.attributes.clone();
            attributes.insert("id".into(), patch.after.name.clone());
            let element = eui::UiElement {
                source_key: None,
                tag: patch.after.tag.clone(),
                attributes,
                text: patch.after.text.clone(),
                children: Vec::new(),
            };
            let resolved = self
                .stylesheet
                .resolve_with_theme(&element, &self.scene.theme())
                .map_err(|error| LayoutError::new("style", error.to_string()))?;
            let fields = registry
                .supported_style_fields(&patch.after.tag)
                .unwrap_or_default();
            let mut sources = Vec::new();
            for field in &fields {
                if patch.before.name != patch.after.name
                    || patch.before.attributes.get(field) != patch.after.attributes.get(field)
                {
                    let source = element
                        .attributes
                        .get(field)
                        .map(|raw| eui::declarative::StyleSource::parse(raw))
                        .unwrap_or_else(|| resolved.source(field));
                    sources.push((field.clone(), source));
                }
            }
            let attributes_changed = patch.before.attributes != patch.after.attributes;
            if attributes_changed {
                for field in patch
                    .before
                    .attributes
                    .keys()
                    .chain(patch.after.attributes.keys())
                {
                    if patch.before.attributes.get(field) == patch.after.attributes.get(field)
                        || fields.contains(field)
                    {
                        continue;
                    }
                    let supported = match patch.after.tag.as_str() {
                        "Label" => field == "format",
                        "TextInput" => matches!(
                            field.as_str(),
                            "placeholder"
                                | "disabled"
                                | "read-only"
                                | "password"
                                | "multiline"
                                | "submit-on-blur"
                                | "error"
                        ),
                        "Button" => field == "enabled",
                        "MathFormula" => matches!(field.as_str(), "math-style" | "semantics-label"),
                        "Plot" => matches!(
                            field.as_str(),
                            "x-min"
                                | "x-max"
                                | "y-min"
                                | "y-max"
                                | "pan-axes"
                                | "zoom-axes"
                                | "equal-units"
                                | "tick-placement"
                        ),
                        _ => false,
                    };
                    if !supported {
                        return Err(LayoutError::new(
                            "property",
                            "registered presentation fallback required",
                        ));
                    }
                }
            }
            let text_changed = patch.before.text != patch.after.text;
            if text_changed
                && !matches!(
                    patch.after.tag.as_str(),
                    "Label"
                        | "Button"
                        | "TextInput"
                        | "MathFormula"
                        | "Text"
                        | "Typography"
                        | "Checkbox"
                        | "RadioButton"
                )
            {
                return Err(LayoutError::new(
                    "text",
                    "registered text presentation fallback required",
                ));
            }
            if patch.before.visible != patch.after.visible
                && !self.visibility.contains_key(&patch.after.id)
            {
                return Err(LayoutError::new("visible", "visibility projection missing"));
            }
            let plot = if patch.after.tag == "Plot" && attributes_changed {
                Some(
                    eui_components::plot::PlotConfiguration::from_element(&element)
                        .map_err(|error| LayoutError::new("Plot", error.to_string()))?,
                )
            } else {
                None
            };
            prepared.push((widget, patch, sources, plot));
        }
        for (widget, patch, sources, plot) in prepared {
            for (field, source) in sources {
                self.output
                    .update_style_field(&mut self.scene, widget, &field, source)
                    .map_err(|error| LayoutError::new("style", error.to_string()))?;
            }
            self.scene
                .with_widget_mut_preserving_structure(widget, |widget| {
                    let text_changed = patch.before.text != patch.after.text;
                    if text_changed {
                        if let Some(label) = widget.as_any_mut().downcast_mut::<eui::Label>() {
                            label.set_text(&patch.after.text);
                        } else if let Some(button) =
                            widget.as_any_mut().downcast_mut::<eui::Button>()
                        {
                            button.set_label(&patch.after.text);
                        } else if let Some(input) =
                            widget.as_any_mut().downcast_mut::<eui::TextInput>()
                        {
                            input.set_text_silent(&patch.after.text);
                        } else if let Some(formula) =
                            widget.as_any_mut().downcast_mut::<eui::MathFormula>()
                        {
                            formula.set_text(&patch.after.text);
                        } else if let Some(text) = widget.as_any_mut().downcast_mut::<eui::Text>() {
                            text.set_content(&patch.after.text);
                        } else if let Some(text) =
                            widget.as_any_mut().downcast_mut::<eui::Typography>()
                        {
                            text.set_text(&patch.after.text);
                        } else if let Some(checkbox) =
                            widget.as_any_mut().downcast_mut::<eui::Checkbox>()
                        {
                            checkbox.set_label(&patch.after.text);
                        } else if let Some(radio) =
                            widget.as_any_mut().downcast_mut::<eui::RadioButton>()
                        {
                            radio.set_label(&patch.after.text);
                        }
                    }
                    if patch.before.attributes != patch.after.attributes {
                        let attr = |key: &str| patch.after.attributes.get(key).map(String::as_str);
                        let boolean = |key: &str| attr(key) == Some("true");
                        if let Some(label) = widget.as_any_mut().downcast_mut::<eui::Label>() {
                            if patch.before.attributes.get("format")
                                != patch.after.attributes.get("format")
                            {
                                label.set_format(attr("format").unwrap_or_default());
                                label.set_text(&patch.after.text);
                            }
                        } else if let Some(input) =
                            widget.as_any_mut().downcast_mut::<eui::TextInput>()
                        {
                            input.set_placeholder(attr("placeholder").unwrap_or_default());
                            input.set_enabled(!boolean("disabled"));
                            input.set_read_only(boolean("read-only"));
                            input.set_password(boolean("password"));
                            input.set_multiline(boolean("multiline"));
                            input.set_submit_on_blur(boolean("submit-on-blur"));
                            input.set_error(attr("error").unwrap_or_default());
                        } else if let Some(button) =
                            widget.as_any_mut().downcast_mut::<eui::Button>()
                        {
                            button.set_enabled(attr("enabled") != Some("false"));
                        } else if let Some(formula) =
                            widget.as_any_mut().downcast_mut::<eui::MathFormula>()
                        {
                            formula.set_math_style(if attr("math-style") == Some("text") {
                                eui::MathStyle::Text
                            } else {
                                eui::MathStyle::Display
                            });
                            let _ = formula
                                .set_semantics_label(attr("semantics-label").map(str::to_owned));
                        } else if let (Some(plot), Some(configuration)) = (
                            widget
                                .as_any_mut()
                                .downcast_mut::<eui_components::plot::Plot>(),
                            plot,
                        ) {
                            // This is the same pure parser used by the registered
                            // factory. It preserves retained curves and trace state.
                            let _ = plot.set_aspect(configuration.aspect);
                            let _ = plot.set_initial_view(configuration.view);
                            let _ = plot.set_navigation(configuration.pan, configuration.zoom);
                            plot.set_tick_placement(if attr("tick-placement") == Some("axes") {
                                eui_components::plot::PlotTickPlacement::Axes
                            } else {
                                eui_components::plot::PlotTickPlacement::Frame
                            });
                        }
                    }
                });
            if patch.before.visible != patch.after.visible {
                let wrapper = self.visibility[&patch.after.id];
                self.scene
                    .with_widget_mut_preserving_structure(wrapper, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<eui::Visibility>()
                            .expect("visibility adapter")
                            .set_visibility(if patch.after.visible {
                                eui::WidgetVisibility::Visible
                            } else {
                                eui::WidgetVisibility::Hidden
                            });
                    });
            }
        }
        let viewport = self.geometry.as_ref().map(|geometry| geometry.viewport);
        self.revision = receipt.after_revision;
        self.geometry = None;
        if let Some(viewport) = viewport {
            self.arrange(viewport)?;
        }
        Ok(())
    }

    /// Failed builds preserve the previously accepted scene and geometry.
    pub fn apply_label_font_patch(
        &mut self,
        document: &LayoutDocument,
        patch: &ui_editor::LabelFontPatch,
        before_revision: u64,
        after_revision: u64,
    ) -> Result<(), LayoutError> {
        if self.revision != before_revision || before_revision == after_revision {
            return Err(LayoutError::new("revision", "stale font patch"));
        }
        let element = patch
            .element(document)
            .map_err(|e| LayoutError::new("patch", e.to_string()))?;
        let widget = self
            .widgets
            .get(&patch.target)
            .copied()
            .ok_or_else(|| LayoutError::new("target", "Label widget missing"))?;
        let theme = self.scene.theme();
        let resolved = self
            .stylesheet
            .resolve_with_theme(&element, &theme)
            .map_err(|e| LayoutError::new("style", e.to_string()))?;
        let source = element
            .attributes
            .get("font-size")
            .map(|raw| eui::declarative::StyleSource::parse(raw))
            .unwrap_or_else(|| resolved.source("font-size"));
        self.output
            .update_style_field(&mut self.scene, widget, "font-size", source)
            .map_err(|e| LayoutError::new("style", e.to_string()))?;
        let viewport = self.geometry.as_ref().map(|geometry| geometry.viewport);
        self.revision = after_revision;
        self.geometry = None;
        if let Some(viewport) = viewport {
            self.arrange(viewport)?;
        }
        Ok(())
    }

    /// Failed builds preserve the previously accepted scene and geometry.
    #[allow(dead_code)]
    pub fn rebuild(
        &mut self,
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        let replacement = Self::build_with_shared_resources(
            document,
            revision,
            registry,
            budget,
            self.scene.font_atlas(),
            self.scene.image_atlas(),
        )?;
        *self = replacement;
        Ok(())
    }
    /// Apply a transient drag to the retained runtime without rebuilding widgets or atlases.
    /// Structural changes (including Grid cells and Dock region configuration) require rebuild.
    /// Every attempt expires existing geometry leases; failed batches restore prior slots/bounds.
    pub fn apply_layout_slots(
        &mut self,
        edits: &[(UiNodeId, StoredSlot)],
        viewport: Vec2,
    ) -> Result<(), LayoutError> {
        self.generation.sequence = self
            .generation
            .sequence
            .checked_add(1)
            .ok_or_else(|| LayoutError::new("generation", "exhausted"))?;
        if let Some(geometry) = &mut self.geometry {
            geometry.generation = self.generation;
        }
        if !viewport.x.is_finite()
            || !viewport.y.is_finite()
            || viewport.x < 0.0
            || viewport.y < 0.0
        {
            return Err(LayoutError::new(
                "viewport",
                "requires finite nonnegative dimensions",
            ));
        }
        let old_viewport = self.geometry.as_ref().map(|geometry| geometry.viewport);
        let mut prepared = Vec::with_capacity(edits.len());
        let mut seen = std::collections::BTreeSet::new();
        for &(node, stored) in edits {
            if !seen.insert(node) {
                return Err(LayoutError::new("preview.slot", "duplicate node in batch"));
            }
            let old = *self
                .slots
                .get(&node)
                .ok_or_else(|| LayoutError::new("preview.slot", "node has no parent slot"))?;
            same_slot_structure(old, stored)?;
            let slot = stored.to_eui()?;
            let parent = self.widgets[&self.parents[&node]];
            let child = self.slot_widgets[&node];
            if stored != old {
                prepared.push((node, parent, child, old, stored, slot));
            }
        }
        let result = (|| {
            for &(_, parent, child, _, _, slot) in &prepared {
                self.scene
                    .with_widget_mut_preserving_structure(parent, |widget| {
                        set_runtime_slot(widget, child, slot)
                    })
                    .ok_or_else(|| {
                        LayoutError::new("preview.slot", "parent widget is missing")
                    })??;
            }
            for &(node, _, _, _, stored, _) in &prepared {
                self.slots.insert(node, stored);
            }
            self.arrange(viewport)?;
            runtime_layout_error(self.scene.root()).map_or(Ok(()), Err)
        })();
        if let Err(error) = result {
            // Restoring all prepared slots also covers a setter failing halfway through a batch.
            for &(node, parent, child, old, _, _) in &prepared {
                self.scene
                    .with_widget_mut_preserving_structure(parent, |widget| {
                        set_runtime_slot(widget, child, old.to_eui()?)
                    })
                    .ok_or_else(|| {
                        LayoutError::new("preview.rollback", "parent widget is missing")
                    })??;
                self.slots.insert(node, old);
            }
            self.geometry = None;
            self.arrange(old_viewport.unwrap_or(viewport))?;
            if let Some(rollback) = runtime_layout_error(self.scene.root()) {
                self.geometry = None;
                return Err(LayoutError::new(
                    "preview.rollback",
                    format!("{error}; rollback: {rollback}"),
                ));
            }
            if old_viewport.is_none() {
                self.geometry = None;
            }
            return Err(error);
        }
        Ok(())
    }
    pub fn set_theme(&mut self, theme: eui::Theme) -> Result<(), LayoutError> {
        let prepared = self
            .output
            .prepare_theme_update(&self.scene, &theme)
            .map_err(|error| LayoutError::new("theme", error.to_string()))?;
        self.scene
            .set_theme(theme)
            .map_err(|error| LayoutError::new("theme", error.to_string()))?;
        self.output.apply_theme_update(&mut self.scene, prepared);
        if let Some(viewport) = self.geometry.as_ref().map(|geometry| geometry.viewport) {
            self.arrange(viewport)?;
        }
        Ok(())
    }

    /// Pure, redacted runtime observation; does not arrange or mutate the preview.
    pub fn observe_automation(
        &self,
    ) -> Result<automation::PreviewAutomationObservation, LayoutError> {
        automation::observe(self)
    }
    /// Host must validate project/asset/view identity and Preview mode first. The returned
    /// frame is trusted Host output (including sensitive actions), never an external reply.
    pub fn perform_automation(
        &mut self,
        target: &automation::PreviewAutomationTarget,
        action: eui::SemanticsAction,
    ) -> Result<UiFrame, LayoutError> {
        automation::perform(self, target, action, None)
    }
    /// Uses the actual Host focus state in the same accessibility transaction; false rejects.
    pub fn perform_automation_with_host_focus(
        &mut self,
        target: &automation::PreviewAutomationTarget,
        action: eui::SemanticsAction,
        host_window_focused: bool,
    ) -> Result<UiFrame, LayoutError> {
        automation::perform(self, target, action, Some(host_window_focused))
    }
    pub fn scene(&self) -> &UiScene {
        &self.scene
    }
    #[allow(dead_code)]
    pub fn build_output(&self) -> &BuildOutput {
        &self.output
    }
    /// Any runtime mutation invalidates outstanding geometry before exposing widgets.
    pub fn with_scene_mut<R>(&mut self, edit: impl FnOnce(&mut UiScene) -> R) -> R {
        self.geometry = None;
        edit(&mut self.scene)
    }
    /// Reset transient clipboard ownership without invalidating layout geometry.
    pub fn reset_clipboard_session(&mut self) {
        self.scene.reset_clipboard_session();
    }
    pub fn arrange(&mut self, viewport: Vec2) -> Result<UiFrame, LayoutError> {
        self.update(viewport, UiInput::default())
    }
    /// Preview-mode input; the application must intercept design-mode gestures first.
    pub fn update(&mut self, viewport: Vec2, input: UiInput) -> Result<UiFrame, LayoutError> {
        self.update_inner(viewport, input, None)
    }
    pub fn update_event(
        &mut self,
        viewport: Vec2,
        input: UiInput,
        event: eui::UiEventKind,
    ) -> Result<UiFrame, LayoutError> {
        self.update_inner(viewport, input, Some(PreviewInput::Event(event)))
    }
    fn update_inner(
        &mut self,
        viewport: Vec2,
        input: UiInput,
        event: Option<PreviewInput>,
    ) -> Result<UiFrame, LayoutError> {
        if !viewport.x.is_finite()
            || !viewport.y.is_finite()
            || viewport.x < 0.0
            || viewport.y < 0.0
        {
            return Err(LayoutError::new(
                "viewport",
                "requires finite nonnegative dimensions",
            ));
        }
        // Count input transactions, not their effects: a protected same-value edit and
        // a changed value must retire an old observation identically. Accessibility is
        // counted once by perform_automation; idle layout/paint/ticks do not advance this.
        if matches!(&event, Some(PreviewInput::Event(_)))
            || (event.is_none() && input.text_edit.is_some())
        {
            self.automation_epoch = self.automation_epoch.checked_add(1).ok_or_else(|| {
                LayoutError::new("preview.automation.unavailable", "input epoch exhausted")
            })?;
        }
        let previous = self.geometry.take();
        let frame = match event {
            Some(PreviewInput::Event(event)) => {
                self.scene.update_with_event(viewport, input, event)
            }
            Some(PreviewInput::Accessibility(action)) => self
                .scene
                .update_with_semantics_action(viewport, input, action),
            None => self.scene.update(viewport, input),
        };
        let viewport_changed = previous
            .as_ref()
            .is_none_or(|geometry| geometry.viewport != viewport);
        // Scrolling changes display coordinates without a layout pass. Reuse the
        // observation buffers so ordinary hover paints do not allocate a new map
        // or invalidate leases when the displayed geometry did not change.
        let mut display_changed = false;
        if viewport_changed || frame.mesh_changed || frame.timings.layout_passes > 0 {
            self.scratch_display_contexts.clear();
            display_contexts(
                self.scene.root(),
                Vec2::ZERO,
                Rect::from_min_max(Vec2::ZERO, viewport),
                true,
                &mut self.scratch_display_contexts,
            );
            if self.display_contexts != self.scratch_display_contexts {
                std::mem::swap(
                    &mut self.display_contexts,
                    &mut self.scratch_display_contexts,
                );
                display_changed = true;
            }
        }
        let geometry_changed =
            viewport_changed || display_changed || frame.timings.layout_passes > 0;
        if !geometry_changed {
            self.geometry = previous;
            return Ok(frame);
        }
        if geometry_changed {
            self.generation.sequence = self
                .generation
                .sequence
                .checked_add(1)
                .ok_or_else(|| LayoutError::new("generation", "exhausted"))?;
        }
        let display: BTreeMap<_, _> = self
            .display_contexts
            .iter()
            .map(|context| (context.widget, *context))
            .collect();
        // Bounds/support/common content rects were collected in one runtime traversal.
        // Avoid N widget-path walks through the same wide sibling lists.
        let nodes = self
            .widgets
            .iter()
            .filter_map(|(node, widget)| {
                let context = display.get(widget)?;
                let parent_content_rect = self
                    .parents
                    .get(node)
                    .and_then(|parent| self.widgets.get(parent))
                    .and_then(|parent| {
                        let owner = display.get(parent)?;
                        let rect = match self.slots.get(node) {
                            Some(StoredSlot::Grid { row, column, .. }) => self
                                .scene
                                .with_widget(*parent, |p| {
                                    p.as_any()
                                        .downcast_ref::<eui::layout::GridPanel>()
                                        .and_then(|p| p.cell_rect(*row as usize, *column as usize))
                                        .or_else(|| {
                                            p.as_any()
                                                .downcast_ref::<eui::layout::UniformGridPanel>()
                                                .and_then(|p| {
                                                    p.cell_rect(*row as usize, *column as usize)
                                                })
                                        })
                                })
                                .flatten(),
                            Some(StoredSlot::Dock { region, .. }) => self
                                .scene
                                .with_widget(*parent, |p| {
                                    p.as_any()
                                        .downcast_ref::<eui::layout::DockPanel>()
                                        .and_then(|p| {
                                            p.region_rect(match region {
                                                StoredDockRegion::Top => {
                                                    eui::layout::DockRegion::Top
                                                }
                                                StoredDockRegion::Bottom => {
                                                    eui::layout::DockRegion::Bottom
                                                }
                                                StoredDockRegion::Left => {
                                                    eui::layout::DockRegion::Left
                                                }
                                                StoredDockRegion::Right => {
                                                    eui::layout::DockRegion::Right
                                                }
                                                StoredDockRegion::Center => {
                                                    eui::layout::DockRegion::Center
                                                }
                                            })
                                        })
                                })
                                .flatten(),
                            _ => owner.content,
                        };
                        rect.map(|rect| translated(rect, owner.translation))
                    });
                Some((
                    *node,
                    PreviewNodeGeometry {
                        node: *node,
                        widget: *widget,
                        actual_bounds: context.bounds,
                        clip_rect: context.clip,
                        parent_content_rect,
                        allocated_rect: context.allocated.then_some(context.bounds),
                        visible: context.visible,
                    },
                ))
            })
            .collect();
        self.geometry = Some(PreviewGeometry {
            document_revision: self.revision,
            generation: self.generation,
            viewport,
            nodes,
        });
        Ok(frame)
    }
    pub fn geometry(&self) -> Option<&PreviewGeometry> {
        self.geometry.as_ref()
    }
    #[allow(dead_code)]
    pub fn node_geometry(
        &self,
        generation: PreviewGeneration,
        node: UiNodeId,
    ) -> Result<&PreviewNodeGeometry, LayoutError> {
        let geometry = self
            .geometry
            .as_ref()
            .filter(|g| g.generation == generation)
            .ok_or_else(|| LayoutError::new("generation", "stale or unarranged preview"))?;
        geometry
            .nodes
            .get(&node)
            .ok_or_else(|| LayoutError::new("node", "not present in preview"))
    }
}

fn same_slot_structure(old: StoredSlot, new: StoredSlot) -> Result<(), LayoutError> {
    let compatible = match (old, new) {
        (StoredSlot::Anchor { .. }, StoredSlot::Anchor { .. })
        | (StoredSlot::Overlay { .. }, StoredSlot::Overlay { .. })
        | (StoredSlot::Linear { .. }, StoredSlot::Linear { .. })
        | (StoredSlot::Wrap { .. }, StoredSlot::Wrap { .. }) => true,
        (
            StoredSlot::Grid {
                row: a, column: b, ..
            },
            StoredSlot::Grid {
                row: c, column: d, ..
            },
        ) => a == c && b == d,
        (
            StoredSlot::Dock {
                region: a,
                size: b,
                min_size: c,
                max_size: d,
                resizable: e,
                ..
            },
            StoredSlot::Dock {
                region: f,
                size: g,
                min_size: h,
                max_size: i,
                resizable: j,
                ..
            },
        ) => a == f && b == g && c == h && d == i && e == j,
        _ => false,
    };
    if compatible {
        Ok(())
    } else {
        Err(LayoutError::new(
            "preview.structure",
            "slot structure changed; rebuild required",
        ))
    }
}

fn set_runtime_slot(
    widget: &mut dyn eui::Widget,
    child: WidgetId,
    slot: EuiSlot,
) -> Result<(), LayoutError> {
    let updated = match slot {
        EuiSlot::Anchor(slot) => widget
            .as_any_mut()
            .downcast_mut::<AnchorPanel>()
            .map(|p| p.set_slot(child, slot)),
        EuiSlot::Overlay(slot) => widget
            .as_any_mut()
            .downcast_mut::<OverlayPanel>()
            .map(|p| p.set_slot(child, slot)),
        EuiSlot::Linear(slot) => {
            if let Some(p) = widget.as_any_mut().downcast_mut::<eui::HBox>() {
                Some(p.set_slot(child, slot))
            } else {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::VBox>()
                    .map(|p| p.set_slot(child, slot))
            }
        }
        EuiSlot::Grid { slot, .. } => {
            if let Some(p) = widget.as_any_mut().downcast_mut::<eui::layout::GridPanel>() {
                Some(p.set_slot(child, slot))
            } else {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::layout::UniformGridPanel>()
                    .map(|p| p.set_slot(child, slot))
            }
        }
        EuiSlot::Wrap(slot) => widget
            .as_any_mut()
            .downcast_mut::<eui::layout::WrapBox>()
            .map(|p| p.set_slot(child, slot)),
        EuiSlot::Dock { slot, .. } => widget
            .as_any_mut()
            .downcast_mut::<eui::layout::DockPanel>()
            .map(|p| p.set_slot(child, slot)),
        EuiSlot::Content => None,
    }
    .ok_or_else(|| {
        LayoutError::new("preview.slot", "runtime parent does not support this slot")
    })??;
    if updated {
        Ok(())
    } else {
        Err(LayoutError::new("preview.slot", "direct child is missing"))
    }
}

fn runtime_layout_error(widget: &dyn eui::Widget) -> Option<LayoutError> {
    let own = widget
        .as_any()
        .downcast_ref::<AnchorPanel>()
        .and_then(|p| p.last_layout_error())
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<OverlayPanel>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::HBox>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::VBox>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::layout::GridPanel>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::layout::UniformGridPanel>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::layout::WrapBox>()
                .and_then(|p| p.last_layout_error())
        })
        .or_else(|| {
            widget
                .as_any()
                .downcast_ref::<eui::layout::DockPanel>()
                .and_then(|p| p.last_layout_error())
        });
    let mut error = own.cloned();
    widget.visit_all_children(&mut |child| {
        if error.is_none() {
            error = runtime_layout_error(child);
        }
    });
    error
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::layout::{AnchorSlot, ItemLayout, LayoutLength, LayoutSize};
    use ui_editor::layout_document::UiLayoutNode;
    #[test]
    fn label_font_receipt_preserves_preview_identity_and_css_fallback() {
        use cell_project::ProjectDomainAdapter;
        use cell_semantics::{SemanticActionRequest, SemanticRef, SemanticValue};
        let mut ids = cell_id::SequenceIdGenerator::new(700_100);
        let asset: db::AssetId = ids.generate();
        let adapter = ui_editor::UiProjectAdapter::new();
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut doc = LayoutDocument::new("Font preview", UiLayoutNode::new("OverlayPanel"));
        doc.stylesheet = "Label { font-size: 19; }".into();
        let target = doc
            .add_node(
                doc.root,
                0,
                UiLayoutNode::new("Label"),
                eui::OverlaySlot::default().into_stored(),
                &registry,
                budget,
            )
            .unwrap();
        let mut preview = LayoutPreview::build(&doc, 0, &registry, budget).unwrap();
        preview.arrange(Vec2::new(600., 400.)).unwrap();
        let epoch = preview.generation.epoch;
        let widget = preview.widgets[&target];
        let mut bytes = adapter.encode_layout(&doc).unwrap();
        for (revision, value, expected) in [
            (0, SemanticValue::Text("31".into()), 31.),
            (
                1,
                SemanticValue::Text("token(typography.title-3-size)".into()),
                24.,
            ),
            (2, SemanticValue::Null, 19.),
        ] {
            let action = SemanticActionRequest {
                request_id: ids.generate(),
                target: SemanticRef::document_path(
                    "ui.widget".parse().unwrap(),
                    asset.into_raw(),
                    cell_semantics::SemanticPath::new(format!("ui/widget/{target}")).unwrap(),
                ),
                operation: "ui.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "ui.property_name".parse().unwrap(),
                        SemanticValue::Text("attribute.font-size".into()),
                    ),
                    ("ui.property_value".parse().unwrap(), value),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            };
            let result = adapter
                .apply_action(asset, &bytes, revision, &action)
                .unwrap();
            let patch = ui_editor::LabelFontPatch::prepare(asset, &doc, &result.diff).unwrap();
            preview
                .apply_label_font_patch(&doc, &patch, revision, revision + 1)
                .unwrap();
            patch.apply(&mut doc).unwrap();
            preview.arrange(Vec2::new(600., 400.)).unwrap();
            assert_eq!(preview.generation.epoch, epoch);
            assert_eq!(preview.widgets[&target], widget);
            assert_eq!(
                preview.scene.with_widget(widget, |w| w
                    .as_any()
                    .downcast_ref::<eui::Label>()
                    .unwrap()
                    .style()
                    .font_size),
                Some(expected)
            );
            assert!(
                preview
                    .apply_label_font_patch(&doc, &patch, revision, revision + 1)
                    .is_err()
            );
            bytes = result.bytes;
        }
    }
    #[test]
    fn real_scene_geometry_preserves_sources_hidden_slots_and_rejects_old_leases() {
        let registry = WidgetFactoryRegistry::new();
        let budget = LayoutBudget::default();
        let mut doc = LayoutDocument::new("Preview", UiLayoutNode::new("AnchorPanel"));
        let mut button = UiLayoutNode::new("Button");
        button.name = "launch".into();
        button.visible = false;
        let node = doc
            .add_node(
                doc.root,
                0,
                button,
                AnchorSlot {
                    item: ItemLayout {
                        size: LayoutSize {
                            width: LayoutLength::Pixels(120.0),
                            height: LayoutLength::Pixels(40.0),
                        },
                        ..Default::default()
                    },
                    ..Default::default()
                }
                .into_stored(),
                &registry,
                budget,
            )
            .unwrap();
        let lowered = doc.to_ir(&registry, budget).unwrap();
        let wrapper = &lowered.document.root.children[0];
        assert_eq!(wrapper.tag, "Visibility");
        assert_eq!(wrapper.children[0].id(), Some("launch"));
        assert!(
            wrapper
                .attributes
                .keys()
                .any(|key| key.starts_with("slot-"))
        );
        assert!(
            !wrapper.children[0]
                .attributes
                .keys()
                .any(|key| key.starts_with("slot-"))
        );
        assert!(!lowered.sources.contains_key(&wrapper.source_key.unwrap()));
        let mut preview = LayoutPreview::build(&doc, 42, &registry, budget).unwrap();
        preview.arrange(Vec2::new(600.0, 400.0)).unwrap();
        let geometry = preview.geometry().unwrap();
        assert_eq!(geometry.document_revision, 42);
        let lease = geometry.generation;
        let child = preview.node_geometry(lease, node).unwrap();
        assert_eq!(child.actual_bounds.size(), Vec2::new(120.0, 40.0));
        assert!(!child.visible);
        assert_eq!(
            child.parent_content_rect.unwrap().size(),
            Vec2::new(600.0, 400.0)
        );
        let widget = child.widget;
        assert_eq!(
            preview
                .build_output()
                .source_widget(wrapper.children[0].source_key.unwrap()),
            Some(widget)
        );
        preview.arrange(Vec2::new(300.0, 200.0)).unwrap();
        assert!(preview.node_geometry(lease, node).is_err());
        let lease = preview.geometry().unwrap().generation;
        preview.rebuild(&doc, 43, &registry, budget).unwrap();
        assert!(preview.node_geometry(lease, node).is_err());
        preview.arrange(Vec2::new(300.0, 200.0)).unwrap();
        assert_ne!(preview.geometry().unwrap().nodes[&node].widget, widget);
        assert_eq!(preview.geometry().unwrap().document_revision, 43);
    }
    #[test]
    fn failed_rebuild_preserves_scene_but_runtime_mutation_invalidates_geometry() {
        let registry = WidgetFactoryRegistry::new();
        let budget = LayoutBudget::default();
        let mut doc = LayoutDocument::new("Preview", UiLayoutNode::new("AnchorPanel"));
        let mut preview = LayoutPreview::build(&doc, 1, &registry, budget).unwrap();
        preview.arrange(Vec2::new(100.0, 80.0)).unwrap();
        let generation = preview.geometry().unwrap().generation;
        doc.nodes.get_mut(&doc.root).unwrap().tag = "MissingFactory".into();
        assert!(preview.rebuild(&doc, 2, &registry, budget).is_err());
        assert!(preview.node_geometry(generation, doc.root).is_ok());
        preview.with_scene_mut(|_| ());
        assert!(preview.node_geometry(generation, doc.root).is_err());
        assert!(preview.arrange(Vec2::new(f32::NAN, 80.0)).is_err());
    }
    #[test]
    fn grid_geometry_uses_explicit_cell_and_keeps_hidden_source_identity() {
        use ui_editor::layout_document::{StoredAlign, StoredItemLayout, StoredLength, StoredSlot};
        let registry = WidgetFactoryRegistry::new();
        let budget = LayoutBudget::default();
        for tag in ["GridPanel", "UniformGridPanel"] {
            let mut root = UiLayoutNode::new(tag);
            root.attributes.insert("cell-size".into(), "200 100".into());
            let mut doc = LayoutDocument::new("Cells", root);
            let mut button = UiLayoutNode::new("Button");
            button.visible = false;
            let id = doc
                .add_node(
                    doc.root,
                    0,
                    button,
                    StoredSlot::Grid {
                        row: 1,
                        column: 2,
                        item: StoredItemLayout {
                            width: StoredLength::Percent(0.5),
                            height: StoredLength::Percent(0.5),
                            ..Default::default()
                        },
                        horizontal: StoredAlign::Start,
                        vertical: StoredAlign::Start,
                    },
                    &registry,
                    budget,
                )
                .unwrap();
            let mut preview = LayoutPreview::build(&doc, 42, &registry, budget).unwrap();
            preview.arrange(Vec2::new(900., 600.)).unwrap();
            let geometry = preview.geometry().unwrap();
            let first = geometry.generation;
            let node = &geometry.nodes[&id];
            assert_eq!(
                node.parent_content_rect.unwrap().size(),
                Vec2::new(200., 100.)
            );
            assert_eq!(node.actual_bounds.size(), Vec2::new(100., 50.));
            assert!(!node.visible);
            preview.arrange(Vec2::new(700., 400.)).unwrap();
            assert!(preview.node_geometry(first, id).is_err());
            assert_eq!(
                preview.geometry().unwrap().nodes[&id]
                    .parent_content_rect
                    .unwrap()
                    .size(),
                Vec2::new(200., 100.)
            );
            let mut slot = *doc.layout(id).unwrap();
            if let StoredSlot::Grid { item, .. } = &mut slot {
                item.width = StoredLength::Pixels(100.);
                item.height = StoredLength::Pixels(50.);
            }
            doc.set_layouts(vec![(id, slot)], &registry, budget)
                .unwrap();
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .attributes
                .remove("cell-size");

            preview.rebuild(&doc, 43, &registry, budget).unwrap();
            preview.arrange(Vec2::new(700., 400.)).unwrap();
            assert!(
                preview.geometry().unwrap().nodes[&id]
                    .parent_content_rect
                    .is_none()
            );
        }
    }

    #[test]
    fn wrap_and_dock_geometry_use_authoritative_container_allocations() {
        use ui_editor::layout_document::{
            StoredAlign, StoredDockSize, StoredItemLayout, StoredLength,
        };
        let registry = WidgetFactoryRegistry::new();
        let budget = LayoutBudget::default();
        for tag in ["WrapBox", "DockPanel"] {
            let mut root = UiLayoutNode::new(tag);
            if tag == "WrapBox" {
                root.attributes.insert("padding".into(), "10".into());
            }
            let mut doc = LayoutDocument::new("Allocation", root);
            let item = StoredItemLayout {
                width: StoredLength::Percent(0.5),
                height: StoredLength::Pixels(30.),
                ..Default::default()
            };
            let slot = if tag == "WrapBox" {
                StoredSlot::Wrap { item }
            } else {
                StoredSlot::Dock {
                    region: StoredDockRegion::Left,
                    size: StoredDockSize::Pixels(120.),
                    min_size: 0.,
                    max_size: None,
                    resizable: false,
                    item,
                    horizontal: StoredAlign::Start,
                    vertical: StoredAlign::Start,
                }
            };
            let id = doc
                .add_node(
                    doc.root,
                    0,
                    UiLayoutNode::new("Button"),
                    slot,
                    &registry,
                    budget,
                )
                .unwrap();
            let mut preview = LayoutPreview::build(&doc, 1, &registry, budget).unwrap();
            preview.arrange(Vec2::new(600., 400.)).unwrap();
            let node = &preview.geometry().unwrap().nodes[&id];
            let basis = node.parent_content_rect.unwrap();
            assert_eq!(basis.width(), if tag == "WrapBox" { 580. } else { 120. });
            assert_eq!(node.actual_bounds.width(), basis.width() * 0.5);
        }
    }
}

#[cfg(test)]
#[path = "author_preview/slot_update_tests.rs"]
mod slot_update_tests;
