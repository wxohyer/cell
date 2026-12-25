//! EUI runtime metadata and scene materialization over neutral, prepared UI values.
use cell_ui::{LayoutBudget, StoredSlot, UiLayoutNode, UiNodeId, UiPublicSlot, UiPublicSlotId};
use cell_ui_eui::lowering::{LoweredUiDocument, UiTree};
use eui::declarative::SourceElementKey;
use eui::layout::LayoutError;
use eui::{
    BuildOutput, SharedFontAtlas, SharedImageAtlas, StyleSheet, Theme, UiDocument, UiElement,
    UiScene, WidgetFactoryRegistry, WidgetId,
};
use std::collections::BTreeMap;
#[derive(Clone)]
pub struct PreparedUiNode {
    pub node: UiNodeId,
    pub tag: String,
    pub name: String,
    pub visible: bool,
}
#[derive(Clone)]
pub struct PreparedUiDocument<R> {
    pub plot_curves: Vec<cell_ui::plot::PlotCurveBinding>,
    pub property_bindings: Vec<cell_ui::binding::UiPropertyBinding>,
    pub revision: u64,
    pub binding_slot: Option<cell_id::CellId>,
    pub schema_version: u32,
    pub root: UiNodeId,
    pub ir: UiDocument,
    pub stylesheet: String,
    pub sources: BTreeMap<SourceElementKey, UiNodeId>,
    pub nodes: BTreeMap<UiNodeId, PreparedUiNode>,
    pub parents: BTreeMap<UiNodeId, UiNodeId>,
    pub slots: BTreeMap<UiNodeId, StoredSlot>,
    pub resource_mounts: Vec<cell_ui::UiResourceMountPlan<R>>,
    pub parts: Vec<PreparedUiDocument<R>>,
    pub public_slots: BTreeMap<cell_ui::UiPublicSlotId, cell_ui::UiPublicSlot>,
}
/// Player 的 typed 运行适配能力不能由其他依赖偶然启用的 EUI feature 冒充。
/// 标签归属复用注册表的唯一映射，这里只声明当前 Player 二进制实际编译的功能。
fn compiled_widget_feature(feature: &str) -> bool {
    match feature {
        "border-beam" => cfg!(feature = "border-beam"),
        "color-picker" => cfg!(feature = "color-picker"),
        "date-picker" => cfg!(feature = "date-picker"),
        "time-picker" => cfg!(feature = "time-picker"),
        "math-formula" => cfg!(feature = "math-formula"),
        "inspector" => cfg!(feature = "inspector"),
        "floating-window" => cfg!(feature = "floating-window"),
        "retainer" => cfg!(feature = "retainer"),
        "descriptions" => cfg!(feature = "descriptions"),
        _ => false,
    }
}

impl<R: Clone> PreparedUiDocument<R> {
    /// Maps exact resource identities while retaining every prepared partition,
    /// source, constructor ABI and caller edge. The loader owns source validation.
    pub fn try_map_resources<S, E>(
        &self,
        mut map: impl FnMut(&R) -> Result<S, E>,
    ) -> Result<PreparedUiDocument<S>, E> {
        self.map_resources_with(&mut map)
    }
    fn map_resources_with<S, E>(
        &self,
        map: &mut impl FnMut(&R) -> Result<S, E>,
    ) -> Result<PreparedUiDocument<S>, E> {
        Ok(PreparedUiDocument {
            plot_curves: self.plot_curves.clone(),
            property_bindings: self.property_bindings.clone(),
            revision: self.revision,
            binding_slot: self.binding_slot,
            schema_version: self.schema_version,
            root: self.root,
            ir: self.ir.clone(),
            stylesheet: self.stylesheet.clone(),
            sources: self.sources.clone(),
            nodes: self.nodes.clone(),
            parents: self.parents.clone(),
            slots: self.slots.clone(),
            public_slots: self.public_slots.clone(),
            resource_mounts: self
                .resource_mounts
                .iter()
                .map(|mount| {
                    Ok(cell_ui::UiResourceMountPlan {
                        node: mount.node,
                        instance: mount.instance,
                        resource: map(&mount.resource)?,
                        properties: mount.properties.clone(),
                        contents: mount.contents.clone(),
                    })
                })
                .collect::<Result<_, E>>()?,
            parts: self
                .parts
                .iter()
                .map(|part| part.map_resources_with(map))
                .collect::<Result<_, E>>()?,
        })
    }
    pub fn from_runtime_data(
        data: &cell_ui::runtime::UiRuntimeData<R>,
        revision: u64,
        binding_slot: Option<cell_id::CellId>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        cell_ui::validation::validate_composition_values(&data.nodes, &data.public_slots)
            .map_err(|e| LayoutError::new(e.field, e.reason))?;
        cell_ui_eui::lowering::validate_public_slots(&data.nodes, &data.public_slots, registry)?;
        let parts = UiTree {
            root: data.root,
            nodes: &data.nodes,
            title: "",
            stylesheet: &data.stylesheet,
        }
        .parts(registry, budget)?;
        Self::from_lowered_parts_with_bindings(
            data.root,
            &data.nodes,
            &data.stylesheet,
            &data.public_slots,
            &data.plot_curves,
            &data.property_bindings,
            revision,
            binding_slot,
            parts,
        )
    }
    /// Preparation boundary shared by author and published input. No author
    /// document, Project reference or compiler is retained by the prepared tree.
    pub fn from_lowered_parts(
        root: UiNodeId,
        nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
        stylesheet: &str,
        public_slots: &BTreeMap<UiPublicSlotId, UiPublicSlot>,
        plot_curves: &[cell_ui::plot::PlotCurveBinding],
        revision: u64,
        binding_slot: Option<cell_id::CellId>,
        lowered_parts: Vec<LoweredUiDocument<R>>,
    ) -> Result<Self, LayoutError> {
        Self::from_lowered_parts_with_bindings(
            root,
            nodes,
            stylesheet,
            public_slots,
            plot_curves,
            &[],
            revision,
            binding_slot,
            lowered_parts,
        )
    }

    pub fn from_lowered_parts_with_bindings(
        root: UiNodeId,
        nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
        stylesheet: &str,
        public_slots: &BTreeMap<UiPublicSlotId, UiPublicSlot>,
        plot_curves: &[cell_ui::plot::PlotCurveBinding],
        property_bindings: &[cell_ui::binding::UiPropertyBinding],
        revision: u64,
        binding_slot: Option<cell_id::CellId>,
        lowered_parts: Vec<LoweredUiDocument<R>>,
    ) -> Result<Self, LayoutError> {
        for node in nodes
            .values()
            .filter(|node| node.resource_instance.is_none())
        {
            if let Some(feature) = WidgetFactoryRegistry::optional_feature(&node.tag)
                && !compiled_widget_feature(feature)
            {
                return Err(LayoutError::new(
                    "runtime.widget.feature",
                    format!(
                        "{} requires the cell_player/{feature} Cargo feature",
                        node.tag
                    ),
                ));
            }
        }
        cell_ui::plot::validate_plot_bindings(plot_curves, nodes)
            .map_err(|e| LayoutError::new("plot_curves", e))?;
        cell_ui::binding::validate_property_bindings(property_bindings, nodes)
            .map_err(|e| LayoutError::new("property_bindings", e))?;
        let mut parts = Vec::new();
        for lowered in lowered_parts {
            let sources: BTreeMap<_, _> = lowered.sources.into_iter().collect();
            let ids: std::collections::BTreeSet<_> = sources.values().copied().collect();
            let root_key = lowered.document.root.source_key;
            // Visibility wrappers have no source; find the one authored root
            // without reallocating keys or copying any referenced resource tree.
            fn root_source(
                element: &UiElement,
                sources: &BTreeMap<SourceElementKey, UiNodeId>,
            ) -> Option<UiNodeId> {
                element
                    .source_key
                    .and_then(|key| sources.get(&key).copied())
                    .or_else(|| {
                        element
                            .children
                            .iter()
                            .find_map(|e| root_source(e, sources))
                    })
            }
            let root = root_key
                .and_then(|key| sources.get(&key).copied())
                .or_else(|| root_source(&lowered.document.root, &sources))
                .ok_or_else(|| {
                    LayoutError::new("runtime.source", "builtin part has no author root")
                })?;
            parts.push(Self {
                plot_curves: plot_curves
                    .iter()
                    .filter(|curve| ids.contains(&curve.target))
                    .cloned()
                    .collect(),
                property_bindings: property_bindings
                    .iter()
                    .filter(|b| ids.contains(&b.target))
                    .cloned()
                    .collect(),
                revision,
                binding_slot: binding_slot,
                schema_version: cell_ui::runtime_codec::UI_RUNTIME_SCHEMA_VERSION,
                root,
                ir: lowered.document,
                stylesheet: stylesheet.to_owned(),
                sources,
                nodes: nodes
                    .iter()
                    .filter(|(id, _)| ids.contains(id))
                    .map(|(id, node)| {
                        (
                            *id,
                            PreparedUiNode {
                                node: *id,
                                tag: node.tag.clone(),
                                name: node.name.clone(),
                                visible: node.visible,
                            },
                        )
                    })
                    .collect(),
                parents: nodes
                    .values()
                    .flat_map(|parent| {
                        parent
                            .children
                            .iter()
                            .filter(|link| ids.contains(&parent.id) && ids.contains(&link.child))
                            .map(|link| (link.child, parent.id))
                    })
                    .collect(),
                slots: nodes
                    .values()
                    .flat_map(|parent| {
                        parent
                            .children
                            .iter()
                            .filter(|link| ids.contains(&parent.id) && ids.contains(&link.child))
                            .map(|link| (link.child, link.slot))
                    })
                    .collect(),
                resource_mounts: lowered.resource_mounts,
                public_slots: public_slots.clone(),
                parts: Vec::new(),
            });
        }
        if parts.is_empty() || parts[0].root != root {
            return Err(LayoutError::new(
                "runtime.source",
                "builtin root ordering differs",
            ));
        }
        let mut main = parts.remove(0);
        // Static plans include resource anchors in caller-owned partitions too.
        main.resource_mounts.extend(
            parts
                .iter()
                .flat_map(|part| part.resource_mounts.iter().cloned()),
        );
        main.parts = parts;
        Ok(main)
    }
    pub fn node_ids(&self) -> Vec<UiNodeId> {
        self.nodes
            .keys()
            .copied()
            .chain(
                self.parts
                    .iter()
                    .flat_map(|part| part.nodes.keys().copied()),
            )
            .collect()
    }
    pub fn nodes(&self) -> impl Iterator<Item = &PreparedUiNode> {
        self.nodes.values()
    }
}

pub struct PreparedUiScene {
    pub scene: UiScene,
    pub output: BuildOutput,
    pub stylesheet: StyleSheet,
    pub widgets: BTreeMap<UiNodeId, WidgetId>,
    pub parents: BTreeMap<UiNodeId, UiNodeId>,
    pub slots: BTreeMap<UiNodeId, StoredSlot>,
    pub slot_widgets: BTreeMap<UiNodeId, WidgetId>,
    pub visibility: BTreeMap<UiNodeId, WidgetId>,
    pub resource_views: BTreeMap<UiNodeId, super::resource_proxy::UiResourceProxyView>,
    pub(crate) surface_owners: BTreeMap<UiNodeId, WidgetId>,
}
impl PreparedUiScene {
    pub fn build<R>(
        prepared: &PreparedUiDocument<R>,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        runtime: bool,
        placeholder: Option<&dyn Fn(&PreparedUiNode, &R) -> eui::WidgetRef>,
    ) -> Result<Self, LayoutError> {
        Self::build_with_author_visibility(
            prepared,
            registry,
            font,
            images,
            theme,
            runtime,
            false,
            placeholder,
        )
    }

    /// Retained author previews may opt into the same post-style visibility
    /// wrappers as runtime. This preserves CSS source context, inner Widget IDs,
    /// incoming Slots and author placeholders while allowing a local visible edit.
    pub fn build_with_author_visibility<R>(
        prepared: &PreparedUiDocument<R>,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        runtime: bool,
        author_visibility: bool,
        placeholder: Option<&dyn Fn(&PreparedUiNode, &R) -> eui::WidgetRef>,
    ) -> Result<Self, LayoutError> {
        let stylesheet = StyleSheet::parse(&prepared.stylesheet)
            .map_err(|error| LayoutError::new("stylesheet", error.to_string()))?;
        let mut ir = prepared.ir.clone();
        if runtime || author_visibility {
            // Strip only the lowering-generated author visibility wrappers. The
            // runtime wrapper is installed after CSS and real source registration.
            fn remove_generated(
                element: &mut UiElement,
                sources: &BTreeMap<SourceElementKey, UiNodeId>,
            ) {
                for child in &mut element.children {
                    remove_generated(child, sources);
                }
                if element.tag == "Visibility"
                    && !element
                        .source_key
                        .is_some_and(|key| sources.contains_key(&key))
                    && element.children.len() == 1
                {
                    let incoming = element
                        .attributes
                        .iter()
                        .filter(|(key, _)| {
                            key.starts_with("slot-") || matches!(key.as_str(), "row" | "column")
                        })
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect::<BTreeMap<_, _>>();
                    *element = element.children.remove(0);
                    element.attributes.extend(incoming);
                }
            }
            remove_generated(&mut ir.root, &prepared.sources);
        }
        let mut visibility = BTreeMap::new();
        let mut resource_views = BTreeMap::new();
        let mut transform = |element: &UiElement,
                             mut widget: eui::WidgetRef|
         -> Result<eui::WidgetRef, eui::DeclarativeError> {
            let Some(node) = element
                .source_key
                .and_then(|key| prepared.sources.get(&key))
            else {
                return Ok(widget);
            };
            if let Some(plan) = prepared
                .resource_mounts
                .iter()
                .find(|plan| plan.node == *node)
            {
                let panel = widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .ok_or_else(|| eui::DeclarativeError::Build {
                        tag: "ResourceInstance".into(),
                        message: "expected OverlayPanel carrier".into(),
                    })?;
                let child = if runtime {
                    let view = super::resource_proxy::UiResourceProxyView::default();
                    resource_views.insert(*node, view.clone());
                    super::resource_proxy::UiResourceProxy::new_widget(view)
                } else {
                    placeholder.ok_or_else(|| eui::DeclarativeError::Build {
                        tag: "ResourceInstance".into(),
                        message: "author placeholder adapter is unavailable".into(),
                    })?(&prepared.nodes[node], &plan.resource)
                };
                panel
                    .add_child(
                        child,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map_err(|error| eui::DeclarativeError::Build {
                        tag: "ResourceInstance".into(),
                        message: error.to_string(),
                    })?;
            }
            if !runtime && !author_visibility {
                return Ok(widget);
            }
            let mut wrapper = eui::Visibility::new(if prepared.nodes[node].visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            });
            visibility.insert(*node, eui::Widget::id(&wrapper));
            wrapper.set_child(widget);
            Ok(Box::new(wrapper))
        };
        let mut output = ir
            .build_with_theme_and_widget_transform(&stylesheet, registry, &theme, &mut transform)
            .map_err(|error| LayoutError::new("runtime.build", error.to_string()))?;
        output
            .validate_diagnostics(&ir.root.tag)
            .map_err(|error| LayoutError::new("runtime.build", error.to_string()))?;
        let widgets = prepared
            .sources
            .iter()
            .map(|(key, node)| {
                output
                    .source_widget(*key)
                    .map(|widget| (*node, widget))
                    .ok_or_else(|| {
                        LayoutError::new("runtime.source", "author widget source missing")
                    })
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut scene = UiScene::from_boxed_with_shared_resources(output.take_root(), font, images);
        output.apply_surface_policies(&mut scene);
        let surface_owners = widgets
            .iter()
            .filter_map(|(node, widget)| {
                registry
                    .descriptor_ref(&prepared.nodes[node].tag)
                    .is_some_and(|descriptor| descriptor.supports_render_surface())
                    .then(|| (*node, output.attachment_widget(*widget)))
            })
            .collect::<BTreeMap<_, _>>();
        scene
            .set_theme(theme)
            .map_err(|error| LayoutError::new("theme", error.to_string()))?;
        scene.set_root_slot_layout(true);
        let mut runtime_parents = BTreeMap::new();
        fn collect(widget: &dyn eui::Widget, parents: &mut BTreeMap<WidgetId, WidgetId>) {
            widget.visit_all_children(&mut |child| {
                parents.insert(child.id(), widget.id());
                collect(child, parents)
            });
        }
        collect(scene.root(), &mut runtime_parents);
        let mut slot_widgets = BTreeMap::new();
        for (node, parent) in &prepared.parents {
            let mut child = widgets[node];
            let parent = widgets[parent];
            loop {
                let owner = runtime_parents.get(&child).ok_or_else(|| {
                    LayoutError::new("runtime.slot", "source is not descended from parent")
                })?;
                if *owner == parent {
                    slot_widgets.insert(*node, child);
                    break;
                }
                child = *owner;
            }
        }
        Ok(Self {
            scene,
            output,
            stylesheet,
            widgets,
            parents: prepared.parents.clone(),
            slots: prepared.slots.clone(),
            slot_widgets,
            visibility,
            resource_views,
            surface_owners,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_render_surface_hints_resolve_real_root_and_plot_boundaries() {
        use cell_ui::{ChildLink, StoredAlign, StoredItemLayout};
        use math::Vec2;

        let mut root: UiLayoutNode<()> = UiLayoutNode::new("OverlayPanel");
        let mut plot = UiLayoutNode::new("Plot");
        let mut button = UiLayoutNode::new("Button");
        root.attributes
            .insert("render-surface".into(), "cached".into());
        plot.attributes
            .insert("render-surface".into(), "cached".into());
        button.visible = false;
        let (root_id, plot_id, button_id) = (root.id, plot.id, button.id);
        root.children
            .extend([plot_id, button_id].map(|child| ChildLink {
                child,
                slot: StoredSlot::Overlay {
                    item: StoredItemLayout::default(),
                    horizontal: StoredAlign::Stretch,
                    vertical: StoredAlign::Stretch,
                },
                public_slot: None,
            }));
        let data = cell_ui::runtime::UiRuntimeData {
            root: root_id,
            nodes: BTreeMap::from([(root_id, root), (plot_id, plot), (button_id, button)]),
            stylesheet: String::new(),
            public_slots: BTreeMap::new(),
            plot_curves: Vec::new(),
            property_bindings: Vec::new(),
        };
        let registry = cell_ui_eui::author_registry();
        let bytes = cell_ui::runtime_codec::encode_runtime(&data, Default::default()).unwrap();
        let decoded =
            cell_ui::runtime_codec::decode_runtime::<()>(&bytes, Default::default()).unwrap();
        let prepared = PreparedUiDocument::from_runtime_data(
            &decoded,
            7,
            None,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
        let mut instance = super::super::runtime_instance::RuntimeUiInstance::build(
            &prepared,
            &registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            Theme::default(),
        )
        .unwrap();
        let root_owner = instance.surface_owner(None).unwrap();
        let plot_owner = instance.surface_owner(Some(plot_id)).unwrap();
        assert_eq!(
            instance.surface_view(Some(root_id)),
            Some((root_id, root_owner))
        );
        assert_eq!(
            instance.surface_view(Some(plot_id)),
            Some((root_id, plot_owner))
        );
        assert_eq!(instance.scene().root().id(), root_owner);
        assert_ne!(instance.widget_for(plot_id), Some(plot_owner));
        assert!(instance.surface_owner(Some(button_id)).is_none());
        let input_lease = instance.input_lease();
        assert!(instance.set_surface_export(None, true).unwrap());
        assert!(instance.set_surface_export(Some(plot_id), true).unwrap());
        assert!(!instance.set_surface_export(Some(root_id), true).unwrap());
        assert!(instance.set_surface_pixel_scale(None, 2.).unwrap());
        assert_eq!(instance.scene().scale_factor(), 1.);
        assert_eq!(instance.input_lease(), input_lease);
        instance
            .arrange_view(root_id, Vec2::new(480., 320.))
            .unwrap();
        let root_output = instance.scene().surface_output(root_owner).unwrap();
        let plot_output = instance.scene().surface_output(plot_owner).unwrap();
        assert_ne!(root_output.image, plot_output.image);
        assert_eq!(root_output.physical_size, [960, 640]);
        assert!(instance.set_surface_export(Some(plot_id), false).unwrap());
        instance.refresh_view(root_id, None).unwrap();
        assert!(instance.scene().surface_output(plot_owner).is_none());
        assert!(
            instance
                .scene()
                .surface_plans()
                .iter()
                .any(|plan| plan.owner == plot_owner)
        );
    }

    #[cfg(not(feature = "color-picker"))]
    #[test]
    fn lowered_picker_requires_player_capability_even_when_eui_features_are_unified() {
        let node: UiLayoutNode<()> = UiLayoutNode::new("ColorPicker");
        let root = node.id;
        let result = PreparedUiDocument::from_lowered_parts(
            root,
            &BTreeMap::from([(root, node)]),
            "",
            &BTreeMap::new(),
            &[],
            0,
            None,
            Vec::new(),
        );
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("a Player without the typed picker adapter accepted the widget"),
        };
        assert_eq!(error.field, "runtime.widget.feature");
        assert!(error.reason.contains("cell_player/color-picker"));
    }
    #[test]
    fn generated_visibility_preserves_hidden_grid_cell_and_source_identity() {
        use cell_ui::{ChildLink, StoredAlign, StoredItemLayout, StoredLength};
        for tag in ["GridPanel", "UniformGridPanel"] {
            let mut root: UiLayoutNode<()> = UiLayoutNode::new(tag);
            root.attributes.insert("cell-size".into(), "200 100".into());
            let root_id = root.id;
            let mut child: UiLayoutNode<()> = UiLayoutNode::new("Label");
            child.visible = false;
            let child_id = child.id;
            root.children.push(ChildLink {
                child: child_id,
                slot: StoredSlot::Grid {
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
                public_slot: None,
            });
            let data = cell_ui::runtime::UiRuntimeData {
                plot_curves: vec![],
                property_bindings: vec![],
                root: root_id,
                nodes: BTreeMap::from([(root_id, root), (child_id, child)]),
                stylesheet: String::new(),
                public_slots: BTreeMap::new(),
            };
            let registry = WidgetFactoryRegistry::default();
            let prepared = PreparedUiDocument::from_runtime_data(
                &data,
                0,
                None,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
            for (runtime, author_visibility) in [(false, false), (false, true), (true, false)] {
                let mut built = PreparedUiScene::build_with_author_visibility(
                    &prepared,
                    &registry,
                    eui::FontAtlas::default_shared(),
                    eui::UiTextureAtlas::default_shared(),
                    Theme::default(),
                    runtime,
                    author_visibility,
                    None,
                )
                .unwrap();
                built
                    .scene
                    .update(math::Vec2::new(900., 600.), Default::default());
                let cell = built
                    .scene
                    .with_widget(built.widgets[&root_id], |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<eui::GridPanel>()
                            .and_then(|grid| grid.cell_rect(1, 2))
                            .or_else(|| {
                                widget
                                    .as_any()
                                    .downcast_ref::<eui::UniformGridPanel>()
                                    .and_then(|grid| grid.cell_rect(1, 2))
                            })
                    })
                    .flatten()
                    .expect("hidden child retains its explicit owning grid cell");
                assert_eq!(cell.size(), math::Vec2::new(200., 100.));
                let bounds = built
                    .scene
                    .with_widget(built.widgets[&child_id], eui::Widget::bounds)
                    .unwrap();
                assert_eq!(bounds.min, cell.min);
                assert_eq!(bounds.size(), math::Vec2::new(100., 50.));
            }
        }
    }
    #[test]
    fn repacked_runtime_ui_refuses_style_and_binding_errors_before_ready() {
        let mut node: UiLayoutNode<()> = UiLayoutNode::new("Label");
        node.text = "运行描述".into();
        let data = cell_ui::runtime::UiRuntimeData {
            plot_curves: vec![],
            property_bindings: vec![],
            root: node.id,
            nodes: BTreeMap::from([(node.id, node)]),
            stylesheet: String::new(),
            public_slots: BTreeMap::new(),
        };
        let registry = WidgetFactoryRegistry::default();
        for style in [true, false] {
            let mut tampered = data.clone();
            if style {
                tampered.stylesheet =
                    "Label { unsupported-release-style: token(metric.control-height); }".into();
            } else {
                let attrs = &mut tampered.nodes.get_mut(&tampered.root).unwrap().attributes;
                attrs.insert("bind".into(), "model.value".into());
                attrs.insert("bind-property".into(), "value".into());
            }
            // A syntactically valid, freshly encoded UI payload must not gain
            // weaker runtime semantics simply by bypassing the author adapter.
            let bytes =
                cell_ui::runtime_codec::encode_runtime(&tampered, Default::default()).unwrap();
            let decoded =
                cell_ui::runtime_codec::decode_runtime::<()>(&bytes, Default::default()).unwrap();
            let prepared = PreparedUiDocument::from_runtime_data(
                &decoded,
                0,
                None,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
            if style {
                let built = prepared
                    .ir
                    .build(&StyleSheet::parse(&prepared.stylesheet).unwrap(), &registry)
                    .unwrap();
                assert!(!built.style_diagnostics().is_empty());
            }
            let result = super::super::runtime_instance::RuntimeUiInstance::build(
                &prepared,
                &registry,
                eui::FontAtlas::default_shared(),
                eui::UiTextureAtlas::default_shared(),
                Theme::default(),
            );
            assert!(result.is_err());
        }
    }

    #[cfg(feature = "border-beam")]
    #[test]
    fn runtime_ui_instance_with_border_beam_updates_and_renders_without_crash() {
        use cell_ui::{ChildLink, StoredAlign, StoredItemLayout, StoredLength};
        use math::Vec2;

        let mut root: UiLayoutNode<()> = UiLayoutNode::new("OverlayPanel");
        let mut beam: UiLayoutNode<()> = UiLayoutNode::new("BorderBeam");
        let content: UiLayoutNode<()> = UiLayoutNode::new("AnchorPanel");
        let (root_id, beam_id, content_id) = (root.id, beam.id, content.id);
        beam.children.push(ChildLink {
            child: content_id,
            slot: StoredSlot::Content {},
            public_slot: None,
        });
        root.children.push(ChildLink {
            child: beam_id,
            slot: StoredSlot::Overlay {
                item: StoredItemLayout {
                    width: StoredLength::Pixels(200.0),
                    height: StoredLength::Pixels(100.0),
                    ..Default::default()
                },
                horizontal: StoredAlign::Start,
                vertical: StoredAlign::Start,
            },
            public_slot: None,
        });
        let data = cell_ui::runtime::UiRuntimeData {
            root: root_id,
            nodes: BTreeMap::from([
                (root_id, root),
                (beam_id, beam),
                (content_id, content),
            ]),
            stylesheet: String::new(),
            public_slots: BTreeMap::new(),
            plot_curves: Vec::new(),
            property_bindings: Vec::new(),
        };
        let registry = cell_ui_eui::author_registry();
        let prepared = PreparedUiDocument::from_runtime_data(
            &data,
            1,
            None,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap();
        let mut instance = super::super::runtime_instance::RuntimeUiInstance::build(
            &prepared,
            &registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            Theme::default(),
        )
        .unwrap();
        instance
            .arrange_view(root_id, Vec2::new(640., 480.))
            .unwrap();
        for _ in 0..5 {
            let _ = instance
                .update(
                    Vec2::new(640., 480.),
                    eui::UiInput {
                        delta_seconds: 1.0 / 60.0,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mesh = instance.cached_mesh();
            assert!(!mesh.vertices.is_empty() || !mesh.primitives.is_empty());
        }
    }
}
