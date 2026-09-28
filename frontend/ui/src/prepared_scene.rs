//! Shared, read-only materialization for author previews and independent UI instances.
//! No Project writer or history is held here. Sources remain stable author node IDs.
use cell_project::ProjectDomainAdapter;
use eui::declarative::SourceElementKey;
use eui::layout::LayoutError;
use eui::{
    BuildOutput, SharedFontAtlas, SharedImageAtlas, StyleSheet, Theme, UiDocument, UiElement,
    UiScene, WidgetFactoryRegistry, WidgetId,
};
use std::collections::BTreeMap;
use ui_editor::{
    UiNodeId,
    layout_document::{LayoutBudget, LayoutDocument, StoredSlot},
};

#[derive(Clone)]
pub struct PreparedUiNode {
    pub node: UiNodeId,
    pub tag: String,
    pub visible: bool,
}
#[derive(Clone)]
pub struct PreparedUiDocument {
    pub revision: u64,
    pub schema_version: u32,
    pub root: UiNodeId,
    pub(crate) ir: UiDocument,
    pub(crate) stylesheet: String,
    pub(crate) sources: BTreeMap<SourceElementKey, UiNodeId>,
    pub(crate) nodes: BTreeMap<UiNodeId, PreparedUiNode>,
    pub(crate) parents: BTreeMap<UiNodeId, UiNodeId>,
    pub(crate) slots: BTreeMap<UiNodeId, StoredSlot>,
}
impl PreparedUiDocument {
    pub fn from_layout(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let lowered = document.to_ir(registry, budget)?;
        Ok(Self {
            revision,
            schema_version: document.schema_version,
            root: document.root,
            ir: lowered.document,
            stylesheet: document.stylesheet.clone(),
            sources: lowered.sources.into_iter().collect(),
            nodes: document
                .nodes
                .iter()
                .map(|(id, node)| {
                    (
                        *id,
                        PreparedUiNode {
                            node: *id,
                            tag: node.tag.clone(),
                            visible: node.visible,
                        },
                    )
                })
                .collect(),
            parents: document
                .nodes
                .values()
                .flat_map(|parent| {
                    parent
                        .children
                        .iter()
                        .map(move |link| (link.child, parent.id))
                })
                .collect(),
            slots: document
                .nodes
                .values()
                .flat_map(|parent| parent.children.iter().map(|link| (link.child, link.slot)))
                .collect(),
        })
    }
    /// UI2 uses its original legacy tree and exact coordinates. No migration or
    /// author publication takes place merely to materialize a static interface.
    pub fn decode(
        asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let adapter = ui_editor::UiProjectAdapter::behavior_authoring();
        if let Ok(document) = adapter.decode_layout(bytes) {
            return Self::from_layout(&document, revision, registry, budget);
        }
        let legacy = ui_editor::UiProjectAdapter::new();
        legacy
            .validate_document(bytes)
            .map_err(|error| LayoutError::new("runtime.document", error.to_string()))?;
        let document = legacy
            .decode(bytes)
            .map_err(|error| LayoutError::new("runtime.document", error.to_string()))?;
        if document.nodes.len() > budget.max_nodes || bytes.len() > budget.max_bytes {
            return Err(LayoutError::new(
                "runtime.document",
                "UI resource exceeds instance budget",
            ));
        }
        let keys: BTreeMap<_, _> = document
            .nodes
            .keys()
            .enumerate()
            .map(|(index, node)| (*node, SourceElementKey::new(index as u64 + 1)))
            .collect();
        fn element(
            id: UiNodeId,
            document: &ui_editor::EditorDocument,
            keys: &BTreeMap<UiNodeId, SourceElementKey>,
            depth: usize,
            budget: LayoutBudget,
        ) -> Result<UiElement, LayoutError> {
            if depth > budget.max_depth {
                return Err(LayoutError::new(
                    "runtime.document",
                    "UI depth budget exceeded",
                ));
            }
            let node = &document.nodes[&id];
            let mut attributes = node.attributes.clone();
            attributes.insert("id".into(), node.name.clone());
            attributes.insert("x".into(), node.position.x.to_string());
            attributes.insert("y".into(), node.position.y.to_string());
            attributes.insert("width".into(), node.size.x.to_string());
            attributes.insert("height".into(), node.size.y.to_string());
            Ok(UiElement {
                source_key: Some(keys[&id]),
                tag: node.kind.tag().into(),
                attributes,
                text: node.text.clone(),
                children: node
                    .children
                    .iter()
                    .map(|child| element(*child, document, keys, depth + 1, budget))
                    .collect::<Result<_, _>>()?,
            })
        }
        let ir = UiDocument {
            root: element(document.root, &document, &keys, 0, budget)?,
        };
        let _ = asset; // ID scope is retained in author node IDs; no destination is allocated.
        Ok(Self {
            revision,
            schema_version: 2,
            root: document.root,
            ir,
            stylesheet: document.stylesheet.clone(),
            sources: keys.into_iter().map(|(node, key)| (key, node)).collect(),
            nodes: document
                .nodes
                .iter()
                .map(|(id, node)| {
                    (
                        *id,
                        PreparedUiNode {
                            node: *id,
                            tag: node.kind.tag().into(),
                            visible: node.visible,
                        },
                    )
                })
                .collect(),
            parents: document
                .nodes
                .values()
                .flat_map(|parent| parent.children.iter().map(move |child| (*child, parent.id)))
                .collect(),
            slots: BTreeMap::new(),
        })
    }
    pub fn node_ids(&self) -> Vec<UiNodeId> {
        self.nodes.keys().copied().collect()
    }
    pub fn nodes(&self) -> impl Iterator<Item = &PreparedUiNode> {
        self.nodes.values()
    }
}

pub(crate) struct PreparedUiScene {
    pub scene: UiScene,
    pub output: BuildOutput,
    pub stylesheet: StyleSheet,
    pub widgets: BTreeMap<UiNodeId, WidgetId>,
    pub parents: BTreeMap<UiNodeId, UiNodeId>,
    pub slots: BTreeMap<UiNodeId, StoredSlot>,
    pub slot_widgets: BTreeMap<UiNodeId, WidgetId>,
    pub visibility: BTreeMap<UiNodeId, WidgetId>,
}
impl PreparedUiScene {
    pub fn build(
        prepared: &PreparedUiDocument,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        runtime: bool,
    ) -> Result<Self, LayoutError> {
        let stylesheet = StyleSheet::parse(&prepared.stylesheet)
            .map_err(|error| LayoutError::new("stylesheet", error.to_string()))?;
        let mut ir = prepared.ir.clone();
        if runtime {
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
                        .filter(|(key, _)| key.starts_with("slot-"))
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect::<BTreeMap<_, _>>();
                    *element = element.children.remove(0);
                    element.attributes.extend(incoming);
                }
            }
            remove_generated(&mut ir.root, &prepared.sources);
        }
        let mut visibility = BTreeMap::new();
        let mut transform = |element: &UiElement,
                             widget: eui::WidgetRef|
         -> Result<eui::WidgetRef, eui::DeclarativeError> {
            let Some(node) = element
                .source_key
                .and_then(|key| prepared.sources.get(&key))
            else {
                return Ok(widget);
            };
            let mut wrapper = eui::Visibility::new(if prepared.nodes[node].visible {
                eui::WidgetVisibility::Visible
            } else {
                eui::WidgetVisibility::Hidden
            });
            visibility.insert(*node, eui::Widget::id(&wrapper));
            wrapper.set_child(widget);
            Ok(Box::new(wrapper))
        };
        let mut output = if runtime {
            ir.build_with_theme_and_widget_transform(&stylesheet, registry, &theme, &mut transform)
        } else {
            ir.build_with_theme(&stylesheet, registry, &theme)
        }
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
        })
    }
}
