//! 直接从 IR 构建的保留式作者预览；全部几何信息均来自 EUI。
use ui_editor::layout_document::EuiSlotExt;
#[cfg(test)]
use ui_editor::layout_document::IntoStoredSlot;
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

/// 不透明的几何租约；不同预览宿主及每次重建之间均保持唯一。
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
/// 单个作者节点的实际布局投影，供命中、选框和布局工具读取。
#[derive(Clone, Debug)]
pub struct PreviewNodeGeometry {
    pub node: UiNodeId,
    pub widget: WidgetId,
    pub actual_bounds: Rect,
    /// 祖先裁剪范围，与 `actual_bounds` 使用相同的预览坐标系。
    pub clip_rect: Rect,
    /// 仅在容器提供权威内容矩形时可用。
    pub parent_content_rect: Option<Rect>,
    /// 使用精确 Slot 的控件以父容器分配的矩形作为边界。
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
/// 一次保留树遍历得到的显示上下文，用于合并父级平移、裁剪和实际内容区域。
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
                .downcast_ref::<eui::Canvas>()
                .map(|p| p.content_rect())
        })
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
/// 带作者修订和几何租约的预览快照，不是可持久修改的布局正文。
#[derive(Clone, Debug)]
pub struct PreviewGeometry {
    pub document_revision: u64,
    pub generation: PreviewGeneration,
    pub viewport: Vec2,
    pub nodes: BTreeMap<UiNodeId, PreviewNodeGeometry>,
}

/// 持有预览中的运行控件；作品事务与设计模式输入拦截由宿主负责。
pub struct LayoutPreview {
    scene: UiScene,
    output: BuildOutput,
    stylesheet: StyleSheet,
    widgets: BTreeMap<UiNodeId, WidgetId>,
    parents: BTreeMap<UiNodeId, UiNodeId>,
    node_meta: BTreeMap<UiNodeId, (String, String)>,
    slots: BTreeMap<UiNodeId, StoredSlot>,
    /// 每条父子边上实际挂载的子控件，包括自动生成的 Visibility 包装。
    slot_widgets: BTreeMap<UiNodeId, WidgetId>,
    visibility: BTreeMap<UiNodeId, WidgetId>,
    revision: u64,
    generation: PreviewGeneration,
    /// 临时记录已接受的自动化动作（含无操作动作），不属于作品状态。
    automation_epoch: u64,
    /// 控件树可能包含预览操作产生的临时值。空闲绘制、布局和切换模式不算输入。
    has_interaction: bool,
    geometry: Option<PreviewGeometry>,
    display_contexts: Vec<DisplayContext>,
    scratch_display_contexts: Vec<DisplayContext>,
}
impl LayoutPreview {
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
    /// 嵌入宿主共享图集，使保留子树复用外层渲染器的资源。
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
        let mut built = crate::prepared_scene::PreparedUiScene::build(
            &prepared, registry, font, images, theme, false,
        )?;
        built.scene.set_surface_paint_delegated(true);
        let node_meta = document
            .nodes
            .iter()
            .map(|(id, node)| (*id, (node.name.clone(), node.tag.clone())))
            .collect();
        Ok(Self {
            scene: built.scene,
            output: built.output,
            stylesheet: built.stylesheet,
            widgets: built.widgets,
            parents: built.parents,
            node_meta,
            slots: built.slots,
            slot_widgets: built.slot_widgets,
            visibility: built.visibility,
            revision,
            generation: PreviewGeneration {
                epoch: SystemIdGenerator.generate(),
                sequence: 0,
            },
            automation_epoch: 0,
            has_interaction: false,
            geometry: None,
            display_contexts: Vec::new(),
            scratch_display_contexts: Vec::new(),
        })
    }
    /// 投影失败时，由调用方退役这份可丢弃的预览。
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
        let mut slots = Vec::new();
        let mut prepared = Vec::with_capacity(receipt.nodes.len());
        for patch in &receipt.nodes {
            if !patch.local_structure() {
                return Err(LayoutError::new(
                    "preview.structure",
                    "node structure changed",
                ));
            }
            for (old, new) in patch.slots_changed() {
                if self.slots.get(&old.child) != Some(&old.slot) {
                    return Err(LayoutError::new("preview.slot", "stale slot projection"));
                }
                same_slot_structure(old.slot, new.slot)?;
                slots.push((new.child, new.slot));
            }
            if !patch.properties_changed() {
                continue;
            }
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
            let surface_field = eui::WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE;
            let surface_changed = patch.before.attributes.get(surface_field)
                != patch.after.attributes.get(surface_field);
            let surface = surface_changed
                .then(|| registry.render_surface_policy(&element))
                .transpose()
                .map_err(|error| LayoutError::new(surface_field, error.to_string()))?;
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
            let other_fields = |(key, _): &(&String, &String)| key.as_str() != surface_field;
            let before_fields = patch.before.attributes.iter();
            let after_fields = patch.after.attributes.iter();
            let attributes_changed = before_fields
                .filter(other_fields)
                .ne(after_fields.filter(other_fields));
            if attributes_changed {
                for field in patch
                    .before
                    .attributes
                    .keys()
                    .chain(patch.after.attributes.keys())
                {
                    if patch.before.attributes.get(field) == patch.after.attributes.get(field)
                        || field == surface_field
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
            prepared.push((widget, patch, sources, plot, surface, attributes_changed));
        }
        for (widget, patch, sources, plot, surface, attributes_changed) in prepared {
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
                    if attributes_changed {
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
                            // 复用注册工厂使用的纯解析器，保留已有曲线与轨迹状态。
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
            if let Some(policy) = surface {
                self.scene
                    .set_surface_policy(self.output.attachment_widget(widget), policy);
            }
            if patch.before.name != patch.after.name || patch.before.tag != patch.after.tag {
                self.node_meta.insert(
                    patch.after.id,
                    (patch.after.name.clone(), patch.after.tag.clone()),
                );
            }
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
        if slots.is_empty() {
            self.geometry = None;
            if let Some(viewport) = viewport {
                self.arrange(viewport)?;
            }
        } else {
            self.apply_layout_slots(&slots, viewport.unwrap_or(Vec2::ZERO))?;
            if viewport.is_none() {
                self.geometry = None;
            }
        }
        Ok(())
    }

    pub(crate) fn stored_slot(&self, node: UiNodeId) -> Option<StoredSlot> {
        self.slots.get(&node).copied()
    }

    pub(crate) fn parent_of(&self, node: UiNodeId) -> Option<UiNodeId> {
        self.parents.get(&node).copied()
    }

    pub(crate) fn stylesheet(&self) -> &StyleSheet {
        &self.stylesheet
    }

    /// 构建失败时保留上一次已接受的场景与几何信息。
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

    /// 构建失败时保留上一次已接受的场景与几何信息。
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
    /// 将单字段属性拖动预览原地应用到保留式预览，避免每帧重建整棵 UI 控件树。
    pub fn apply_attribute_preview(
        &mut self,
        nodes: &[ui_editor::layout_document::UiLayoutNode],
        attr_key: &str,
        registry: &WidgetFactoryRegistry,
        viewport: Vec2,
    ) -> Result<(), LayoutError> {
        let mut prepared = Vec::with_capacity(nodes.len());
        for node in nodes {
            let widget = *self
                .widgets
                .get(&node.id)
                .ok_or_else(|| LayoutError::new("target", "property widget missing"))?;
            let mut attributes = node.attributes.clone();
            attributes.insert("id".into(), node.name.clone());
            let element = eui::UiElement {
                source_key: None,
                tag: node.tag.clone(),
                attributes,
                text: node.text.clone(),
                children: Vec::new(),
            };
            let style_fields = registry
                .supported_style_fields(&node.tag)
                .unwrap_or_default();
            if style_fields.iter().any(|field| field == attr_key) {
                let resolved = self
                    .stylesheet
                    .resolve_with_theme(&element, &self.scene.theme())
                    .map_err(|error| LayoutError::new("style", error.to_string()))?;
                let source = element
                    .attributes
                    .get(attr_key)
                    .map(|raw| eui::declarative::StyleSource::parse(raw))
                    .unwrap_or_else(|| resolved.source(attr_key));
                prepared.push((widget, Some(source), None));
            } else if node.tag == "Plot"
                && matches!(attr_key, "x-min" | "x-max" | "y-min" | "y-max")
            {
                let configuration = eui_components::plot::PlotConfiguration::from_element(&element)
                    .map_err(|error| LayoutError::new("Plot", error.to_string()))?;
                prepared.push((widget, None, Some(configuration)));
            } else {
                return Err(LayoutError::new(
                    "property",
                    "registered presentation fallback required",
                ));
            }
        }
        for (widget, source, plot_config) in prepared {
            if let Some(source) = source {
                self.output
                    .update_style_field(&mut self.scene, widget, attr_key, source)
                    .map_err(|error| LayoutError::new("style", error.to_string()))?;
            }
            if let Some(configuration) = plot_config {
                self.scene
                    .with_widget_mut_preserving_structure(widget, |widget| {
                        if let Some(plot) =
                            widget.as_any_mut().downcast_mut::<eui_components::plot::Plot>()
                        {
                            let _ = plot.set_aspect(configuration.aspect);
                            let _ = plot.set_initial_view(configuration.view);
                            let _ = plot.set_navigation(configuration.pan, configuration.zoom);
                        }
                    });
            }
        }
        self.geometry = None;
        self.arrange(viewport)?;
        Ok(())
    }

    /// 将临时拖动应用到保留式预览，无需重建控件或图集。
    /// 结构修改（包括 Grid 单元和 Dock 区域配置）仍需重建。
    /// 每次尝试均使已有几何租约失效；批量更新失败时恢复原 Slot 和边界。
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
            // 恢复所有已准备的 Slot，也覆盖批量设置执行到一半失败的情况。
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

    /// 只读、脱敏的运行观察，不执行布局，也不修改预览。
    pub fn observe_automation(
        &self,
    ) -> Result<automation::PreviewAutomationObservation, LayoutError> {
        automation::observe(self)
    }
    /// Host 必须先校验项目、资产、视图身份和 Preview 模式。
    /// 返回帧是可信宿主输出（可能包含敏感动作），不得作为外部查询响应。
    pub fn perform_automation(
        &mut self,
        target: &automation::PreviewAutomationTarget,
        action: eui::SemanticsAction,
    ) -> Result<UiFrame, LayoutError> {
        automation::perform(self, target, action, None)
    }
    /// 在同一次辅助功能事务中使用真实 Host 焦点；传入 false 时拒绝执行。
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
    pub fn build_output(&self) -> &BuildOutput {
        &self.output
    }
    /// 暴露可变控件前，先使所有未过期的几何租约失效。
    pub fn with_scene_mut<R>(&mut self, edit: impl FnOnce(&mut UiScene) -> R) -> R {
        self.geometry = None;
        edit(&mut self.scene)
    }
    /// 重置临时剪贴板归属，不使布局几何失效。
    pub fn reset_clipboard_session(&mut self) {
        self.scene.reset_clipboard_session();
    }
    pub fn arrange(&mut self, viewport: Vec2) -> Result<UiFrame, LayoutError> {
        self.update(viewport, UiInput::default())
    }
    /// The author canvas paints the resized tree in its own clip and transform.
    pub(crate) fn resize_in_host(&mut self, viewport: Vec2) -> Result<UiFrame, LayoutError> {
        self.update_inner(
            viewport,
            UiInput {
                window_focused: Some(false),
                ..Default::default()
            },
            Some(PreviewInput::EmbeddedResize),
        )
    }
    /// 预览模式输入；应用必须事先拦截设计模式手势。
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
        // 统计输入事务而非结果：受保护字段的同值编辑与改值编辑必须同样退役旧观察。
        // 辅助功能动作由 perform_automation 计数一次；空闲布局、绘制和时钟推进不计入。
        if matches!(&event, Some(PreviewInput::Event(_)))
            || (event.is_none() && input.text_edit.is_some())
        {
            self.automation_epoch = self.automation_epoch.checked_add(1).ok_or_else(|| {
                LayoutError::new("preview.automation.unavailable", "input epoch exhausted")
            })?;
        }
        self.has_interaction |= input.pointer_pressed
            || input.scroll_delta != Vec2::ZERO
            || input.text_edit.is_some()
            || matches!(
                &event,
                Some(PreviewInput::Event(_) | PreviewInput::Accessibility(_))
            );
        let previous = self.geometry.take();
        let frame = match event {
            Some(PreviewInput::EmbeddedResize) => {
                self.scene.update_for_embedded_paint(viewport, input)
            }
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
        // 滚动无需布局也会改变显示坐标。复用观察缓冲，避免普通悬停绘制重新分配映射；
        // 显示几何未变时，也不应使租约失效。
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
        // 边界、布局支持和通用内容矩形已在一次运行树遍历中收集，
        // 避免为每个控件重复搜索同一批宽层级兄弟节点。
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
    pub(crate) fn has_interaction(&self) -> bool {
        self.has_interaction
    }

    pub fn geometry(&self) -> Option<&PreviewGeometry> {
        self.geometry.as_ref()
    }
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
        | (StoredSlot::Canvas { .. }, StoredSlot::Canvas { .. })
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
        EuiSlot::Canvas(slot) => widget
            .as_any_mut()
            .downcast_mut::<eui::Canvas>()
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
                .downcast_ref::<eui::Canvas>()
                .and_then(|p| p.last_layout_error())
        })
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

    #[test]
    fn canvas_preview_positions_multiple_children_and_updates_z_order_live() {
        use ui_editor::layout_document::StoredLength;
        let registry = WidgetFactoryRegistry::new();
        let budget = LayoutBudget::default();
        let mut root = UiLayoutNode::new("Canvas");
        root.attributes.insert("padding".into(), "0".into());
        let mut doc = LayoutDocument::new("CanvasPreview", root);
        let first = doc
            .add_node(
                doc.root,
                0,
                UiLayoutNode::new("Button"),
                StoredSlot::Canvas {
                    x: 20.,
                    y: 30.,
                    width: StoredLength::Pixels(120.),
                    height: StoredLength::Pixels(40.),
                    z_index: 3,
                },
                &registry,
                budget,
            )
            .unwrap();
        let second = doc
            .add_node(
                doc.root,
                1,
                UiLayoutNode::new("Button"),
                StoredSlot::Canvas {
                    x: 40.,
                    y: 50.,
                    width: StoredLength::Pixels(90.),
                    height: StoredLength::Pixels(30.),
                    z_index: 1,
                },
                &registry,
                budget,
            )
            .unwrap();
        let mut preview = LayoutPreview::build(&doc, 1, &registry, budget).unwrap();
        preview.arrange(Vec2::new(600., 400.)).unwrap();
        let geometry = preview.geometry().unwrap();
        assert_eq!(
            geometry.nodes[&first].actual_bounds,
            Rect::from_min_max(Vec2::new(20., 30.), Vec2::new(140., 70.))
        );
        assert_eq!(
            geometry.nodes[&second].actual_bounds,
            Rect::from_min_max(Vec2::new(40., 50.), Vec2::new(130., 80.))
        );
        // 通过 apply_layout_slots 原地更新位置、尺寸和层级 Z。
        let updated = StoredSlot::Canvas {
            x: 80.,
            y: 90.,
            width: StoredLength::Pixels(150.),
            height: StoredLength::Pixels(55.),
            z_index: 10,
        };
        preview
            .apply_layout_slots(&[(second, updated)], Vec2::new(600., 400.))
            .unwrap();
        let geometry = preview.geometry().unwrap();
        assert_eq!(
            geometry.nodes[&second].actual_bounds,
            Rect::from_min_max(Vec2::new(80., 90.), Vec2::new(230., 145.))
        );
        let root_widget = preview.widgets[&doc.root];
        let first_widget = preview.slot_widgets[&first];
        let second_widget = preview.slot_widgets[&second];
        let order = preview
            .scene
            .with_widget(root_widget, |w| {
                w.as_any()
                    .downcast_ref::<eui::Canvas>()
                    .unwrap()
                    .children()
                    .map(|c| c.id())
                    .collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(order, vec![first_widget, second_widget]);
    }
}

#[cfg(test)]
#[path = "author_preview/slot_update_tests.rs"]
mod slot_update_tests;
