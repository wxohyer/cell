//! Shared two-column property editor layout and keyed mount points for a retained EUI scene.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use eui::{
    DeclarativeError, HBox, SizeBox, UiScene, VBox, WidgetChildPolicy, WidgetDescriptor,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
    layout::{Align, LayoutSupport, LinearSlot},
};
use math::Vec2;

/// Build a property tab from native EUI nodes. The domain supplies only its sections.
/// The real ScrollView and every authored child keep their normal IDs, style descriptors
/// and popup/input routing in the Workbench's document and in standalone fixtures.
#[macro_export]
macro_rules! inspector_panel_xml {
    ($tab:literal, $title:literal, $id:literal, $style:literal, $empty:literal, $groups:expr $(,)?) => {
        concat!(
            "<Tab key=\"",
            $tab,
            "\" title=\"",
            $title,
            "\">",
            "<ScrollView id=\"",
            $id,
            "-inspector-scroll\" class=\"",
            $style,
            "-inspector-scroll\" padding=\"0\" horizontal-scroll=\"false\">",
            "<VBox id=\"",
            $id,
            "-inspector-rows\" padding=\"0\" spacing=\"0\">",
            "<Label id=\"",
            $id,
            "-inspector\" class=\"",
            $style,
            "-inspector-title\" text=\"",
            $empty,
            "\" slot-cross-align=\"stretch\"/>",
            $groups,
            "</VBox></ScrollView></Tab>"
        )
    };
}

fn error(message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: "InspectorRow".into(),
        message: message.into(),
    }
}

/// A row contributes its own label and editor (including optional composite fields).
/// Keep both in the normal declarative build so theme changes and input target IDs remain valid.
pub fn register_row_factory(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut descriptor = WidgetDescriptor::custom("InspectorRow");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry.register_composite_descriptor(descriptor, |context, element, _style| {
        let [label, editor] = element.children.as_slice() else {
            return Err(error("InspectorRow requires a label and an editor"));
        };
        let mut caption = SizeBox::new();
        caption.set_width(Some(74.));
        caption.set_padding(Vec2::ZERO);
        caption.set_child(context.build_widget(label)?);
        let mut line = HBox::new();
        line.set_padding(Vec2::new(12., 3.));
        line.set_spacing(6.);
        line.add_child_with_slot(
            Box::new(caption),
            LinearSlot {
                cross_align: Align::Center,
                ..Default::default()
            },
        )
        .map_err(|cause| error(cause.to_string()))?;
        let mut field = context.build_widget(editor)?;
        if field.layout_support() == LayoutSupport::LegacyIntrinsic {
            // Intrinsic controls (e.g. Select) arrange inside the available content rectangle.
            // SizeBox owns the exact expanding slot while the original input keeps its ID.
            let mut holder = SizeBox::new();
            holder.set_padding(Vec2::ZERO);
            holder.set_child(field);
            field = Box::new(holder);
        }
        line.add_child_with_slot(
            field,
            LinearSlot {
                grow: 1.,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .map_err(|cause| error(cause.to_string()))?;
        let mut row = SizeBox::new().with_child(line);
        row.set_height(Some(32.));
        row.set_padding(Vec2::ZERO);
        Ok(Box::new(row))
    })?;
    registry.register_layout_descriptor(
        "InspectorRow",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )
}

/// A detached row and the domain's binding metadata. The panel installs the root exactly once.
pub struct InspectorRow<M> {
    root: WidgetRef,
    sources: Vec<WidgetId>,
    metadata: M,
}

impl<M> InspectorRow<M> {
    pub fn new(root: WidgetRef, sources: Vec<WidgetId>, metadata: M) -> Self {
        Self {
            root,
            sources,
            metadata,
        }
    }
}

struct Mounted<M> {
    id: WidgetId,
    sources: Vec<WidgetId>,
    metadata: M,
}

/// One exclusively owned VBox of a property panel. Domains may mount one per visible group.
/// Value updates access row metadata by key and never request a structural reconcile.
pub struct InspectorPanel<K, M> {
    container: WidgetId,
    order: Vec<K>,
    rows: BTreeMap<K, Mounted<M>>,
    owners: HashMap<WidgetId, K>,
}

impl<K: Ord + Clone, M> InspectorPanel<K, M> {
    pub fn new(container: WidgetId) -> Self {
        Self {
            container,
            order: Vec::new(),
            rows: BTreeMap::new(),
            owners: HashMap::new(),
        }
    }

    pub fn row(&mut self, key: &K) -> Option<&mut M> {
        Some(&mut self.rows.get_mut(key)?.metadata)
    }

    pub fn rows_mut(&mut self) -> impl Iterator<Item = &mut M> {
        self.rows.values_mut().map(|row| &mut row.metadata)
    }

    pub fn owner_for_widget(&self, id: WidgetId) -> Option<&K> {
        self.owners.get(&id)
    }

    /// Stage additions before touching the visible scene. Kept rows preserve the actual Widget
    /// instance even when their order changes; removed editors lose their action routes.
    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[K],
        mut build: impl FnMut(&K) -> Result<InspectorRow<M>, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        if self.order == desired {
            return Ok(false);
        }
        let wanted: BTreeSet<_> = desired.iter().collect();
        if wanted.len() != desired.len() {
            return Err(error("duplicate row identity"));
        }
        let owned = scene.with_widget(self.container, |widget| {
            widget.as_any().downcast_ref::<VBox>().is_some_and(|group| {
                group
                    .children()
                    .iter()
                    .map(|child| child.id())
                    .eq(self.order.iter().map(|key| self.rows[key].id))
            })
        });
        if owned != Some(true) {
            return Err(error("inspector group was removed or rebound"));
        }

        let mut added = Vec::new();
        let mut order = Vec::with_capacity(desired.len());
        let mut new_ids = HashSet::new();
        for key in desired {
            if let Some(mounted) = self.rows.get(key) {
                order.push(mounted.id);
                continue;
            }
            let mut row = build(key)?;
            let id = row.root.id();
            row.sources.push(id);
            let mut local = HashSet::new();
            row.sources.retain(|source| local.insert(*source));
            for source in &row.sources {
                if !new_ids.insert(*source) || scene.with_widget(*source, |_| ()).is_some() {
                    return Err(error("inspector row identity already mounted"));
                }
            }
            order.push(id);
            added.push((key.clone(), row));
        }

        let removed: Vec<_> = self
            .rows
            .keys()
            .filter(|key| !wanted.contains(key))
            .cloned()
            .collect();
        // Staging and exclusive ownership checks above cover all fallible operations.
        scene
            .with_widget_mut(self.container, |widget| {
                let group = widget
                    .as_any_mut()
                    .downcast_mut::<VBox>()
                    .expect("validated inspector group");
                for key in removed {
                    let row = self.rows.remove(&key).expect("live inspector row");
                    group
                        .remove_child(row.id)
                        .expect("validated inspector group child");
                    for source in row.sources {
                        self.owners.remove(&source);
                    }
                }
                for (key, row) in added {
                    let id = row.root.id();
                    group
                        .add_child_with_slot(
                            row.root,
                            LinearSlot {
                                cross_align: Align::Stretch,
                                ..Default::default()
                            },
                        )
                        .expect("valid inspector group slot");
                    for source in &row.sources {
                        self.owners.insert(*source, key.clone());
                    }
                    self.rows.insert(
                        key,
                        Mounted {
                            id,
                            sources: row.sources,
                            metadata: row.metadata,
                        },
                    );
                }
                group
                    .reorder_children(&order)
                    .expect("validated inspector order");
            })
            .ok_or_else(|| error("inspector group unavailable"))?;
        self.order = desired.to_vec();
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Label, StyleSheet, TextInput, UiDocument, Widget};

    #[test]
    fn panel_shell_uses_native_scroll_and_keeps_section_ids() {
        let shell = inspector_panel_xml!(
            "sample",
            "Sample",
            "sample",
            "sample",
            "Select",
            "<VBox id=\"fields\"/>"
        );
        let document = UiDocument::parse(&format!("<TabView>{shell}</TabView>")).unwrap();
        let mut result = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .unwrap();
        let scroll = result.id("sample-inspector-scroll").unwrap();
        let fields = result.id("fields").unwrap();
        let scene = UiScene::from_boxed(result.take_root());
        assert!(
            scene
                .with_widget(scroll, |w| w.as_any().is::<eui::widgets::ScrollView>())
                .unwrap()
        );
        assert!(
            scene
                .with_widget(fields, |w| w.as_any().is::<VBox>())
                .unwrap()
        );
    }

    #[test]
    fn standard_layout_preserves_declarative_child_identities() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(r#"<InspectorRow><Label id="caption" text="X"/><TextInput id="editor"/></InspectorRow>"#).unwrap();
        let mut result = document.build(&StyleSheet::default(), &registry).unwrap();
        let editor = result.id("editor").unwrap();
        let root = result.take_root();
        let scene = UiScene::from_boxed(root);
        assert!(
            scene
                .with_widget(editor, |w| w.as_any().is::<TextInput>())
                .unwrap()
        );
    }

    #[test]
    fn intrinsic_select_editor_is_mounted_in_the_value_column_and_receives_input() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<InspectorRow><Label text="Mode"/><Select id="mode"><Option value="a" label="A"/></Select></InspectorRow>"#,
        ).unwrap();
        let mut out = document.build(&StyleSheet::default(), &registry).unwrap();
        let id = out.id("mode").unwrap();
        let mut scene = UiScene::from_boxed(out.take_root());
        let viewport = Vec2::new(340., 200.);
        scene.update(viewport, Default::default());
        let bounds = scene.with_widget(id, |w| w.bounds()).unwrap();
        let pointer = (bounds.min + bounds.max) * 0.5;
        assert!(bounds.min.x >= 80. && bounds.width() > 20. && bounds.height() > 0.);
        scene.update(
            viewport,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: pointer,
                    pressed: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        scene.update(
            viewport,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: pointer,
                    released: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_open()),
            Some(true)
        );
    }

    #[test]
    fn structural_failures_keep_previous_view_and_remove_only_retired_routes() {
        let group = VBox::new();
        let mut panel = InspectorPanel::new(group.id());
        let mut scene = UiScene::new(group);
        let build = |name: &&str| {
            let text = Label::new(*name);
            let id = text.id();
            Ok(InspectorRow::new(Box::new(text), vec![], id))
        };
        panel.reconcile(&mut scene, &["name", "X"], build).unwrap();
        let x = *panel.row(&"X").unwrap();
        let title = *panel.row(&"name").unwrap();
        assert_eq!(panel.owner_for_widget(title), Some(&"name"));
        assert!(
            panel
                .reconcile(&mut scene, &["X", "broken"], |_| Err(error("bad row")))
                .is_err()
        );
        assert_eq!(panel.owner_for_widget(title), Some(&"name"));
        panel
            .reconcile(&mut scene, &["X", "name"], |_| {
                panic!("kept rows must not be built")
            })
            .unwrap();
        assert_eq!(panel.row(&"X").copied(), Some(x));
        panel.reconcile(&mut scene, &["X"], build).unwrap();
        assert!(scene.with_widget(title, |_| ()).is_none());
        assert_eq!(panel.owner_for_widget(title), None);
        assert_eq!(panel.owner_for_widget(x), Some(&"X"));
    }
}
