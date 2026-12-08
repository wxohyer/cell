use super::*;

mod switch_author_tests {
    use super::*;

    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("Switch");
        node.attributes = attributes
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "Switch",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }

    #[test]
    fn switch_enum_size_and_bounded_state_content_are_pure_author_properties() {
        assert!(!bypass_attribute_for("Switch", "size"));
        for tag in ["Label", "Frame", "SizeBox", "Unknown"] {
            assert!(bypass_attribute_for(tag, "size"));
        }
        for value in ["small", "medium", "default"] {
            assert!(validate(&[("size", value)], "").is_ok());
            assert!(validate(&[], &format!("Switch {{ size: {value}; }}")).is_ok());
        }
        assert!(validate(&[("size", "42 24")], "").is_err());
        assert!(validate(&[], "Switch { size: 42 24; }").is_err());
        assert!(validate(&[], "Switch { size: small; checked-text: 开; unchecked-text: 关; loading: true; read-only: true; checked-icon: cell/actions/save; unchecked-icon: none; color: token(color.text); }").is_ok());
        for (key, value) in [
            ("loading", "yes"),
            ("read-only", "1"),
            ("checked-icon", "bad key"),
            ("disabled-opacity", "2"),
            ("content-gap", "-1"),
            ("width", "44"),
        ] {
            assert!(validate(&[(key, value)], "").is_err(), "{key}={value}");
        }
        for key in ["checked-text", "unchecked-text", "semantics-label"] {
            assert!(validate(&[(key, &"中".repeat(342))], "").is_err());
        }
    }
}

mod text_input_tests {
    use super::*;

    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("TextInput");
        node.attributes = attributes
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "TextInput",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }

    #[test]
    fn only_text_input_size_enum_is_exempt_from_external_geometry_bypass() {
        assert!(!bypass_attribute_for("TextInput", "size"));
        for tag in ["Button", "Label", "Frame", "SizeBox", "Unknown"] {
            assert!(bypass_attribute_for(tag, "size"), "{tag}");
        }
        for key in ["width", "height", "slot-width", "bounds", "Size"] {
            assert!(bypass_attribute_for("TextInput", key), "{key}");
        }
        assert!(validate(&[], "TextInput { size: large; }").is_ok());
        assert!(validate(&[], "TextInput { size: 100 20; }").is_err());
    }

    #[test]
    fn neutral_author_text_input_uses_runtime_functional_and_style_parsers() {
        assert!(
            validate(
                &[
                    ("size", "small"),
                    ("variant", "underlined"),
                    ("count-mode", "graphemes"),
                    ("max-length", "0"),
                    ("show-count", "true")
                ],
                ""
            )
            .is_ok()
        );
        for (name, value) in [
            ("size", "huge"),
            ("variant", "flat"),
            ("status", "success"),
            ("allow-clear", "yes"),
            ("password-reveal", "1"),
            ("max-length", "-1"),
            ("count-max", "1.5"),
            ("size", "100 20"),
        ] {
            assert!(
                validate(&[(name, value)], "").is_err(),
                "author accepted {name}={value}"
            );
        }
        assert!(
            validate(
                &[("background", "token(color.field)"), ("font-size", "14")],
                ""
            )
            .is_ok()
        );
        for css in [
            "TextInput { size: huge; }",
            "TextInput { variant: flat; }",
            "TextInput { padding: -1; }",
            "TextInput { font-size: NaN; }",
        ] {
            assert!(validate(&[], css).is_err(), "author accepted {css}");
        }
    }
}

#[cfg(feature = "time-picker")]
mod time_picker_tests {
    use super::*;
    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("TimePicker");
        node.attributes = attributes
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "TimePicker",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }
    #[test]
    fn time_picker_author_shares_legacy_format_value_and_ambiguity_validation() {
        for (format, value) in [("HH.mm.ss", "13.30.56"), ("HH时mm分ss秒", "13时30分56秒")] {
            let result = validate(&[("format", format), ("value", value)], "");
            assert!(result.is_ok(), "{format}: {result:?}");
        }
        for format in ["Hmm", "mss"] {
            assert!(validate(&[("format", format)], "").is_err(), "{format}");
        }
        assert!(validate(&[("format", "HH.mm.ss"), ("value", "13.99.56")], "").is_err());
    }

    #[test]
    fn time_picker_author_uses_runtime_contract_without_geometry_bypass() {
        assert!(!bypass_attribute_for("TimePicker", "size"));
        let result = validate(
            &[
                ("value", "13:30:56"),
                ("format", "HH:mm"),
                ("size", "large"),
                ("variant", "filled"),
                ("status", "warning"),
                ("need-confirm", "true"),
                ("disabled-hours", "0,1,2"),
                ("placement", "top-right"),
            ],
            "",
        );
        assert!(result.is_ok(), "{result:?}");
        for (name, value) in [
            ("value", "1::2"),
            ("format", "bad"),
            ("size", "100 20"),
            ("variant", "flat"),
            ("status", "success"),
            ("need-confirm", "1"),
            ("input-read-only", "yes"),
            ("hour-step", "0"),
            ("minute-step", "61"),
            ("second-step", "1.5"),
            ("disabled-hours", "24"),
            ("disabled-seconds", "60"),
            ("placement", "left"),
            ("width", "220"),
            ("height", "40"),
        ] {
            assert!(validate(&[(name, value)], "").is_err(), "{name}={value}");
        }
        for css in [
            "TimePicker { size: huge; }",
            "TimePicker { variant: flat; }",
            "TimePicker { row-height: -1; }",
            "TimePicker { font-size: NaN; }",
        ] {
            assert!(validate(&[], css).is_err(), "{css}");
        }
        let result = validate(
            &[("background", "token(color.field)")],
            "TimePicker { size: small; variant: underlined; }",
        );
        assert!(result.is_ok(), "{result:?}");
    }
}

mod splitter_author_boundary_tests {
    use super::*;

    #[test]
    fn splitter_exact_slot_does_not_open_unsupported_panel_region_author_topology() {
        let registry = crate::author_registry();
        let descriptor = registry.layout_descriptor("Splitter").unwrap();
        assert_eq!(descriptor.capability, WidgetLayoutCapability::Slot);
        assert_eq!(descriptor.child_slot, SlotParentKind::None);
        assert_eq!(
            descriptor.child_topology,
            LayoutChildTopology::SingleContentRegions(&["SplitterPanel"])
        );
        assert!(registry.descriptor("SplitterPanel").is_none());
        for attributes in [
            BTreeMap::new(),
            BTreeMap::from([
                ("orientation".into(), "vertical".into()),
                ("lazy".into(), "true".into()),
            ]),
        ] {
            let mut node: UiLayoutNode<String> = UiLayoutNode::new("Splitter");
            node.attributes = attributes;
            let root = node.id;
            let nodes = BTreeMap::from([(root, node)]);
            let rejected = UiTree {
                root,
                nodes: &nodes,
                title: "Splitter boundary",
                stylesheet: "",
            }
            .validate(&registry, LayoutBudget::default())
            .unwrap_err();
            assert_eq!(rejected.field, "node.children");
            assert!(rejected.reason.contains("data/region topology"));
        }
    }
}

mod segmented_author_boundary_tests {
    use super::*;

    #[test]
    fn segmented_exact_slot_does_not_open_unsupported_author_data_topology() {
        let registry = crate::author_registry();
        let descriptor = registry.layout_descriptor("SegmentedControl").unwrap();
        assert_eq!(descriptor.capability, WidgetLayoutCapability::Slot);
        assert_eq!(descriptor.child_topology, LayoutChildTopology::Data);
        assert!(bypass_attribute_for("SegmentedControl", "size"));
        for attributes in [
            BTreeMap::new(),
            BTreeMap::from([
                ("block".into(), "true".into()),
                ("orientation".into(), "vertical".into()),
            ]),
        ] {
            let mut node: UiLayoutNode<String> = UiLayoutNode::new("SegmentedControl");
            node.attributes = attributes;
            let root = node.id;
            let nodes = BTreeMap::from([(root, node)]);
            let rejected = UiTree {
                root,
                nodes: &nodes,
                title: "Segmented boundary",
                stylesheet: "",
            }
            .validate(&registry, LayoutBudget::default())
            .unwrap_err();
            assert_eq!(rejected.field, "node.children");
            assert!(rejected.reason.contains("data/region topology"));
        }
    }
}

mod local_authoring_tests {
    use super::*;
    use cell_ui::{ChildLink, StoredLength};

    fn valid_full(
        nodes: &BTreeMap<UiNodeId, UiLayoutNode<()>>,
        root: UiNodeId,
        css: &str,
        registry: &WidgetFactoryRegistry,
    ) -> bool {
        let tree = UiTree {
            root,
            nodes,
            title: "",
            stylesheet: css,
        };
        tree.parts(registry, LayoutBudget::default())
            .is_ok_and(|parts| {
                let sheet = StyleSheet::parse(css).unwrap();
                parts
                    .into_iter()
                    .all(|part| part.document.validate_authoring(&sheet, registry).is_ok())
            })
    }

    #[test]
    fn local_actual_grid_edge_and_token_binding_agree_with_full() {
        crate::with_author_registry(|registry| {
            let mut parent = UiLayoutNode::<()>::new("GridPanel");
            let mut child = UiLayoutNode::<()>::new("Label");
            let mut slot = StoredSlot::grid(0, 0);
            if let StoredSlot::Grid { ref mut item, .. } = slot {
                item.width = StoredLength::Percent(0.5);
            }
            let edge = ChildLink {
                child: child.id,
                public_slot: None,
                slot,
            };
            parent.children.push(edge);
            for (cell, visible, css, accepted) in [
                (
                    Some("50 50"),
                    true,
                    "Label { color: token(color.text); }",
                    true,
                ),
                (
                    Some("50 50"),
                    false,
                    "Visibility { mystery: token(color.text); }",
                    false,
                ),
                (None, true, "", false),
                (
                    Some("50 50"),
                    true,
                    "Label { mystery: token(color.text); }",
                    false,
                ),
                (
                    Some("50 50"),
                    true,
                    "Label { color: token(unknown); }",
                    false,
                ),
            ] {
                parent.attributes.clear();
                if let Some(value) = cell {
                    parent.attributes.insert("cell-size".into(), value.into());
                }
                child.visible = visible;
                let sheet = StyleSheet::parse(css).unwrap();
                let nodes =
                    BTreeMap::from([(parent.id, parent.clone()), (child.id, child.clone())]);
                let parent_ok = validate_local_authoring_links(
                    &parent,
                    1,
                    &[edge],
                    None,
                    &sheet,
                    registry,
                    |id| nodes.get(&id),
                );
                let child_ok =
                    validate_local_authoring(&child, Some(slot), &sheet, registry, |id| {
                        nodes.get(&id)
                    });
                assert_eq!(
                    parent_ok.unwrap_or(false) && child_ok.unwrap_or(false),
                    accepted,
                    "{css}, {cell:?}"
                );
                assert_eq!(
                    valid_full(&nodes, parent.id, css, registry),
                    accepted,
                    "{css}, {cell:?}"
                );
            }
        });
    }

    #[test]
    fn changed_edges_do_not_touch_frozen_siblings_or_fetch_grandchildren() {
        let parent = UiLayoutNode::<()>::new("OverlayPanel");
        let mut child = UiLayoutNode::<()>::new("ScrollView");
        let slot = StoredSlot::from_eui(eui::layout::OverlaySlot::default());
        child.children.push(ChildLink {
            child: parent.id,
            public_slot: None,
            slot: StoredSlot::Content {},
        });
        let edge = ChildLink {
            child: child.id,
            public_slot: None,
            slot,
        };
        let result = crate::with_author_registry(|registry| {
            validate_local_authoring_links(
                &parent,
                700,
                &[edge],
                None,
                &StyleSheet::default(),
                registry,
                |id| {
                    assert_eq!(id, child.id);
                    Some(&child)
                },
            )
        });
        assert!(result.unwrap());
        let shape = crate::slot::authoring_slot_shape(slot);
        let fields = slot.to_attributes();
        assert_eq!(shape.attributes, fields.len() as u64);
        assert_eq!(
            shape.text_bytes,
            fields
                .iter()
                .map(|(k, v)| (k.len() + v.len()) as u64)
                .sum::<u64>()
        );
    }
}
