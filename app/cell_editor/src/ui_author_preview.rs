//! Retained author preview built directly from IR. All geometry comes from EUI.
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::declarative::{BuildOutput, StyleSheet, WidgetFactoryRegistry};
use eui::layout::{AnchorPanel, LayoutError, LayoutSupport, OverlayPanel};
use eui::{UiFrame, UiInput, UiScene, WidgetId};
use math::{Rect, Vec2};
use std::collections::BTreeMap;
use ui_editor::{
    UiNodeId,
    layout_document::{LayoutBudget, LayoutDocument, StoredDockRegion, StoredSlot},
};

/// Opaque geometry lease, unique across preview hosts as well as rebuilds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewGeneration {
    epoch: UiNodeId,
    sequence: u64,
}
#[derive(Clone, Debug)]
pub struct PreviewNodeGeometry {
    pub node: UiNodeId,
    pub widget: WidgetId,
    pub actual_bounds: Rect,
    /// Available only for containers exposing an authoritative content rectangle.
    pub parent_content_rect: Option<Rect>,
    /// Exact-slot widgets retain the parent allocation as their bounds.
    pub allocated_rect: Option<Rect>,
    pub visible: bool,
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
    output: BuildOutput,
    widgets: BTreeMap<UiNodeId, WidgetId>,
    parents: BTreeMap<UiNodeId, UiNodeId>,
    slots: BTreeMap<UiNodeId, StoredSlot>,
    revision: u64,
    generation: PreviewGeneration,
    geometry: Option<PreviewGeometry>,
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
    /// Embedding hosts share atlases so the retained subtree uses the outer renderer's resources.
    pub fn build_with_shared_resources(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
        font: eui::SharedFontAtlas,
        images: eui::SharedImageAtlas,
    ) -> Result<Self, LayoutError> {
        let lowered = document.to_ir(registry, budget)?;
        let styles = StyleSheet::parse(&document.stylesheet)
            .map_err(|e| LayoutError::new("stylesheet", e.to_string()))?;
        let mut output = lowered
            .document
            .build(&styles, registry)
            .map_err(|e| LayoutError::new("preview", e.to_string()))?;
        let widgets = lowered
            .sources
            .iter()
            .map(|(source, node)| {
                output
                    .source_widget(*source)
                    .map(|widget| (*node, widget))
                    .ok_or_else(|| {
                        LayoutError::new("preview.source", format!("missing source for {node}"))
                    })
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let parents = document
            .nodes
            .values()
            .flat_map(|parent| {
                parent
                    .children
                    .iter()
                    .map(move |link| (link.child, parent.id))
            })
            .collect();
        let slots = document
            .nodes
            .values()
            .flat_map(|parent| parent.children.iter().map(|link| (link.child, link.slot)))
            .collect();
        let mut scene = UiScene::from_boxed_with_shared_resources(output.take_root(), font, images);
        scene.set_root_slot_layout(true);
        Ok(Self {
            scene,
            output,
            widgets,
            parents,
            slots,
            revision,
            generation: PreviewGeneration {
                epoch: SystemIdGenerator.generate(),
                sequence: 0,
            },
            geometry: None,
        })
    }
    /// Failed builds preserve the previously accepted scene and geometry.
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
    pub fn scene(&self) -> &UiScene {
        &self.scene
    }
    pub fn build_output(&self) -> &BuildOutput {
        &self.output
    }
    /// Any runtime mutation invalidates outstanding geometry before exposing widgets.
    pub fn with_scene_mut<R>(&mut self, edit: impl FnOnce(&mut UiScene) -> R) -> R {
        self.geometry = None;
        edit(&mut self.scene)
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
        self.update_inner(viewport, input, Some(event))
    }
    fn update_inner(
        &mut self,
        viewport: Vec2,
        input: UiInput,
        event: Option<eui::UiEventKind>,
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
        let previous = self.geometry.take();
        let frame = match event {
            Some(event) => self.scene.update_with_event(viewport, input, event),
            None => self.scene.update(viewport, input),
        };
        // Idle paints preserve a drag's geometry lease. Actual layout passes,
        // viewport changes and explicit runtime edits invalidate it.
        let geometry_changed = previous
            .as_ref()
            .is_none_or(|geometry| geometry.viewport != viewport)
            || frame.timings.layout_passes > 0;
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
        let mut visible = BTreeMap::new();
        fn visit(widget: &dyn eui::Widget, ancestor: bool, result: &mut BTreeMap<WidgetId, bool>) {
            let active = ancestor && widget.visibility().is_visible();
            result.insert(widget.id(), active);
            widget.visit_all_children(&mut |child| visit(child, active, result));
        }
        visit(self.scene.root(), true, &mut visible);
        let nodes = self
            .widgets
            .iter()
            .filter_map(|(node, widget)| {
                self.scene.with_widget(*widget, |runtime| {
                    let parent_content_rect = self
                        .parents
                        .get(node)
                        .and_then(|parent| self.widgets.get(parent))
                        .and_then(|parent| {
                            self.scene
                                .with_widget(*parent, |p| {
                                    match self.slots.get(node) {
                                        Some(StoredSlot::Grid { row, column, .. }) => {
                                            return p.as_any().downcast_ref::<eui::layout::GridPanel>()
                                                .and_then(|p| p.cell_rect(*row as usize, *column as usize))
                                                .or_else(|| p.as_any().downcast_ref::<eui::layout::UniformGridPanel>()
                                                    .and_then(|p| p.cell_rect(*row as usize, *column as usize)));
                                        }
                                        Some(StoredSlot::Dock { region, .. }) => {
                                            return p.as_any().downcast_ref::<eui::layout::DockPanel>()
                                                .and_then(|p| p.region_rect(match region {
                                                    StoredDockRegion::Top => eui::layout::DockRegion::Top,
                                                    StoredDockRegion::Bottom => eui::layout::DockRegion::Bottom,
                                                    StoredDockRegion::Left => eui::layout::DockRegion::Left,
                                                    StoredDockRegion::Right => eui::layout::DockRegion::Right,
                                                    StoredDockRegion::Center => eui::layout::DockRegion::Center,
                                                }));
                                        }
                                        Some(StoredSlot::Wrap { .. }) => {
                                            return p.as_any().downcast_ref::<eui::layout::WrapBox>()
                                                .and_then(|p| p.content_rect());
                                        }
                                        _ => {}
                                    }
                                    p.as_any()
                                        .downcast_ref::<AnchorPanel>()
                                        .map(|p| p.content_rect())
                                        .or_else(|| {
                                            p.as_any()
                                                .downcast_ref::<OverlayPanel>()
                                                .map(|p| p.content_rect())
                                        })
                                        .or_else(|| {
                                            p.as_any().downcast_ref::<eui::HBox>().and_then(|p| {
                                                p.padding_insets()
                                                    .inset_rect(eui::Widget::bounds(p))
                                                    .ok()
                                            })
                                        })
                                        .or_else(|| {
                                            p.as_any().downcast_ref::<eui::VBox>().and_then(|p| {
                                                p.padding_insets()
                                                    .inset_rect(eui::Widget::bounds(p))
                                                    .ok()
                                            })
                                        })
                                })
                                .flatten()
                        });
                    (
                        *node,
                        PreviewNodeGeometry {
                            node: *node,
                            widget: *widget,
                            actual_bounds: runtime.bounds(),
                            parent_content_rect,
                            allocated_rect: (runtime.layout_support() == LayoutSupport::Slot)
                                .then(|| runtime.bounds()),
                            visible: visible.get(widget).copied().unwrap_or(false),
                        },
                    )
                })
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

#[cfg(test)]
mod tests {
    use super::*;
    use eui::layout::{AnchorSlot, ItemLayout, LayoutLength, LayoutSize};
    use ui_editor::layout_document::UiLayoutNode;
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
                .into(),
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
