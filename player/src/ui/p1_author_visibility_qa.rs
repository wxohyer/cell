use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_ui::{ChildLink, StoredSlot, UiLayoutNode};
use cell_ui_eui::IntoStoredSlot;
#[test]
fn author_visibility_opt_in_preserves_real_source_css_and_incoming_slot() {
    let mut ids = SequenceIdGenerator::new(982_800_000);
    let mut root: UiLayoutNode<()> = UiLayoutNode::new("AnchorPanel");
    root.id = ids.generate();
    let mut label: UiLayoutNode<()> = UiLayoutNode::new("Label");
    label.id = ids.generate();
    label.name = "caption".into();
    label.text = "Author".into();
    let label_id = label.id;
    let root_id = root.id;
    let slot: StoredSlot = eui::layout::AnchorSlot::default().into_stored();
    root.children.push(ChildLink {
        child: label_id,
        slot,
        public_slot: None,
    });
    let data = cell_ui::runtime::UiRuntimeData {
        plot_curves: vec![],
        root: root_id,
        nodes: BTreeMap::from([(root_id, root), (label_id, label)]),
        stylesheet: "#caption { font-size: 23; }".into(),
        public_slots: BTreeMap::new(),
    };
    let registry = WidgetFactoryRegistry::default();
    let prepared =
        PreparedUiDocument::from_runtime_data(&data, 0, None, &registry, LayoutBudget::default())
            .unwrap();
    for enabled in [false, true] {
        let built = PreparedUiScene::build_with_author_visibility(
            &prepared,
            &registry,
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            Theme::default(),
            false,
            enabled,
            None,
        )
        .unwrap();
        assert_eq!(built.slots[&label_id], slot);
        let widget = built.widgets[&label_id];
        assert_eq!(
            built.scene.with_widget(widget, |widget| widget
                .as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .style()
                .font_size),
            Some(23.)
        );
        let source = *prepared
            .sources
            .iter()
            .find(|(_, id)| **id == label_id)
            .unwrap()
            .0;
        assert_eq!(built.output.source_widget(source), Some(widget));
        assert_eq!(built.visibility.contains_key(&label_id), enabled);
        if enabled {
            assert_ne!(built.visibility[&label_id], widget);
            assert_eq!(built.slot_widgets[&label_id], built.visibility[&label_id]);
        }
    }
}
