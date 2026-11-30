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

// Descend only through layout-only wrappers. A picker, password field, or another custom
// editor owns its internal controls; a row caption must never rename its auxiliary buttons.
fn bind_field(widget: &mut dyn eui::Widget, name: eui::semantics::FieldLabel) {
    if let Some(holder) = widget.as_any_mut().downcast_mut::<SizeBox>() {
        if let Some(field) = holder.child_mut() {
            bind_field(field.as_mut(), name);
        }
    } else if let Some(line) = widget.as_any_mut().downcast_mut::<HBox>() {
        if let [field] = line.children_mut() {
            bind_field(field.as_mut(), name);
        }
    } else if let Some(column) = widget.as_any_mut().downcast_mut::<VBox>() {
        if let [field] = column.children_mut() {
            bind_field(field.as_mut(), name);
        }
    } else {
        widget.set_field_label(name);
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
        let mut label = context.build_widget(label)?;
        let mut field = context.build_widget(editor)?;
        if let Some(label) = label.as_any_mut().downcast_mut::<eui::Label>() {
            let name = label.field_label();
            if editor.tag == "AxisTripleField" {
                // This factory orders the declared X/Y/Z regions, independently of XML order.
                // Outside mode adds a caption before each editor; inside mode uses its prefix.
                if let Some(axes) = field.as_any_mut().downcast_mut::<HBox>() {
                    for (axis, part) in ["X", "Y", "Z"].into_iter().zip(axes.children_mut()) {
                        if let Some(pair) = part.as_any_mut().downcast_mut::<HBox>()
                            && let [_, editor] = pair.children_mut()
                        {
                            bind_field(editor.as_mut(), name.clone().with_component(axis));
                        } else {
                            bind_field(part.as_mut(), name.clone().with_component(axis));
                        }
                    }
                }
            } else {
                bind_field(field.as_mut(), name);
            }
        }
        caption.set_child(label);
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
    fn field_names_follow_the_mounted_caption_in_full_and_bounded_trees() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(r#"<VBox>
          <InspectorRow><Label id="caption"/><SizeBox><InputNumber id="number" value="3"/></SizeBox></InspectorRow>
          <InspectorRow><Label text="模式"/><Select id="choice"><Option value="a" label="A"/></Select></InspectorRow>
          <InspectorRow><Label text="启用"/><HBox><Checkbox id="check"/></HBox></InspectorRow>
          <InspectorRow><Label text="选项"/><Checkbox id="named" text="使用阴影"/></InspectorRow>
          </VBox>"#).unwrap();
        let mut out = document.build(&StyleSheet::default(), &registry).unwrap();
        let [caption, number, choice, check, named] =
            ["caption", "number", "choice", "check", "named"].map(|s| out.id(s).unwrap());
        let mut scene = UiScene::from_boxed(out.take_root());
        scene.update(Vec2::new(400., 320.), Default::default());
        scene.request_focus(number);
        scene.update(Vec2::new(400., 320.), Default::default());
        for text in ["金属度", "粗糙度"] {
            scene.with_widget_mut_preserving_structure(caption, |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text)
            });
            let tree = scene.semantics_tree().unwrap();
            for (id, name) in [
                (number, text),
                (choice, "模式"),
                (check, "启用"),
                (named, "使用阴影"),
            ] {
                let node = tree.find(id).unwrap();
                assert_eq!(node.semantics.label.as_deref(), Some(name));
                let snap = scene
                    .semantics_subtree_bounded(id, Default::default())
                    .unwrap();
                assert_eq!(snap.nodes[0].semantics.label, node.semantics.label);
                assert_eq!(snap.nodes[0].owner, id);
            }
            assert_eq!(
                tree.find(number).unwrap().semantics.value.as_deref(),
                Some("3")
            );
            assert_eq!(scene.focused_widget(), Some(number));
            assert_eq!(
                scene
                    .semantics_subtree_bounded(
                        number,
                        eui::SemanticsLimits {
                            string_bytes: text.len() - 1,
                            ..Default::default()
                        }
                    )
                    .unwrap_err(),
                eui::SemanticsSnapshotError::BudgetExceeded
            );
        }
    }

    #[test]
    fn labelled_axis_editors_expose_the_field_and_their_own_component() {
        let mut registry = WidgetFactoryRegistry::new();
        crate::register_declarative_factories(&mut registry).unwrap();
        for mode in ["inside", "outside"] {
            let xml = format!(
                r#"<InspectorRow><Label text="位置"/><AxisTripleField labels="{mode}">
                <Z><InputNumber id="z"/></Z><X><InputNumber id="x"/></X><Y><InputNumber id="y"/></Y>
            </AxisTripleField></InspectorRow>"#
            );
            let mut out = UiDocument::parse(&xml)
                .unwrap()
                .build(&StyleSheet::default(), &registry)
                .unwrap();
            let ids = ["x", "y", "z"].map(|s| out.id(s).unwrap());
            let mut scene = UiScene::from_boxed(out.take_root());
            scene.update(Vec2::new(380., 160.), Default::default());
            for (id, label) in ids.into_iter().zip(["位置 X", "位置 Y", "位置 Z"]) {
                let snap = scene
                    .semantics_subtree_bounded(id, Default::default())
                    .unwrap();
                assert_eq!(snap.nodes[0].semantics.label.as_deref(), Some(label));
                assert_eq!(
                    scene
                        .semantics_subtree_bounded(
                            id,
                            eui::SemanticsLimits {
                                string_bytes: label.len() - 1,
                                ..Default::default()
                            }
                        )
                        .unwrap_err(),
                    eui::SemanticsSnapshotError::BudgetExceeded
                );
            }
        }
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
