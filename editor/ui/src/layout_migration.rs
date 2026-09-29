//! Explicit isolated-byte migration. ProjectSession owns publication and backups.
use super::*;
use crate::layout_document::{
    ChildLink, LayoutBudget, LayoutDocument, StoredAnchorAxis, StoredItemLayout, StoredLength,
    StoredSlot, UiLayoutNode,
};
use eui::declarative::{StyleSource, UiElement};

pub(super) fn migrate(
    adapter: &UiProjectAdapter,
    asset: AssetId,
    bytes: &[u8],
) -> Result<cell_project::ProjectDomainMigration, ProjectCommandError> {
    if bytes.len() > LayoutBudget::default().max_bytes {
        return Err(adapter_failure("legacy UI byte budget exceeded"));
    }
    let old = adapter.decode(bytes)?;
    if old.nodes.len() > LayoutBudget::default().max_nodes {
        return Err(adapter_failure("legacy UI node budget exceeded"));
    }
    let styles = eui::StyleSheet::parse(&old.stylesheet).map_err(adapter_error)?;
    let ids = cell_id::NamespacedIdGenerator::new(*asset.as_raw());
    let mut nodes = BTreeMap::new();
    let mut identity_map = BTreeMap::new();
    for source in old.nodes.values() {
        for v in [
            source.position.x,
            source.position.y,
            source.size.x,
            source.size.y,
        ] {
            if !v.is_finite() {
                return Err(adapter_failure(format!(
                    "node {} has nonfinite geometry",
                    source.id
                )));
            }
        }
        if source.size.x < 0.0 || source.size.y < 0.0 {
            return Err(adapter_failure("legacy UI size must be nonnegative"));
        }
        let mut node = UiLayoutNode {
            resource_instance: None,
            id: source.id,
            tag: if source.kind == WidgetKind::Panel {
                "AnchorPanel".into()
            } else {
                source.kind.tag().into()
            },
            name: source.name.clone(),
            text: source.text.clone(),
            visible: source.visible,
            attributes: source.attributes.clone(),
            children: Vec::new(),
        };
        let mut before_element = element(source.kind.tag(), &source.name, &source.attributes);
        // Author name is the old XML id; conflicting explicit IDs must not be discarded.
        if source.attributes.contains_key("id") || source.attributes.contains_key("name") {
            return Err(adapter_failure(format!(
                "node {} has conflicting author identity attributes",
                source.id
            )));
        }
        before_element
            .attributes
            .insert("id".into(), source.name.clone());
        let before = styles.resolve(&before_element).map_err(adapter_error)?;
        if source.kind == WidgetKind::Panel {
            for key in [
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "shadow",
                "clip-content",
            ] {
                if source.attributes.contains_key(key) || before.get(key).is_some() {
                    return Err(adapter_failure(format!(
                        "node {} Panel decoration {key} needs an explicit Frame migration; AnchorPanel cannot render it",
                        source.id
                    )));
                }
            }
        }

        let after = styles
            .resolve(&element(&node.tag, &node.name, &node.attributes))
            .map_err(adapter_error)?;
        for key in before.properties().keys().chain(after.properties().keys()) {
            if external_layout(key) {
                return Err(adapter_failure(format!(
                    "node {} effective CSS layout field {key} requires explicit layout conversion",
                    source.id
                )));
            }
            if before.source(key) != after.source(key) {
                let value = match before.source(key) {
                    StyleSource::Literal(value) => value,
                    StyleSource::ThemeToken(token) => format!("token({token})"),
                    StyleSource::Inherited => {
                        return Err(adapter_failure(format!(
                            "node {} gains CSS field {key} after tag migration",
                            source.id
                        )));
                    }
                };
                node.attributes.entry(key.clone()).or_insert(value);
            }
        }
        for key in source.attributes.keys() {
            if external_layout(key) || matches!(key.as_str(), "style" | "text" | "visible" | "tag")
            {
                return Err(adapter_failure(format!(
                    "node {} has conflicting attribute {key}",
                    source.id
                )));
            }
            if source.kind == WidgetKind::Canvas
                && matches!(
                    key.as_str(),
                    "zoom" | "view-origin" | "content-size" | "clip-content"
                )
            {
                return Err(adapter_failure(format!(
                    "node {} Canvas field {key} needs multi-viewport migration review",
                    source.id
                )));
            }
        }
        // The old author preview used 18px inset, irrespective of runtime's 12px default.
        // Explicit author padding/gap are retained; absent values make that intent explicit.
        if source.kind.is_container() {
            node.attributes
                .entry("padding".into())
                .or_insert_with(|| before.get("padding").unwrap_or("18").into());
        }
        if matches!(source.kind, WidgetKind::HBox | WidgetKind::VBox) {
            node.attributes
                .entry("gap".into())
                .or_insert_with(|| before.get("gap").unwrap_or("10").into());
        }
        for child in &source.children {
            let source_child = &old.nodes[child];
            let item = StoredItemLayout {
                width: StoredLength::Pixels(source_child.size.x),
                height: StoredLength::Pixels(source_child.size.y),
                ..Default::default()
            };
            let slot = match source.kind {
                WidgetKind::Canvas | WidgetKind::Panel => StoredSlot::Anchor {
                    item,
                    x: StoredAnchorAxis::Point {
                        at: 0.0,
                        offset: source_child.position.x,
                    },
                    y: StoredAnchorAxis::Point {
                        at: 0.0,
                        offset: source_child.position.y,
                    },
                    pivot: [0.0, 0.0],
                },
                WidgetKind::HBox | WidgetKind::VBox => StoredSlot::Linear {
                    item,
                    grow: 0.0,
                    cross_align: Default::default(),
                },
                _ => return Err(adapter_failure("legacy leaf contains children")),
            };
            node.children.push(ChildLink {
                public_slot: None,
                child: *child,
                slot,
            });
        }
        if source.kind == WidgetKind::Canvas {
            let content_id: NodeId =
                ids.derive(format!("ui/migration/v2/node/{}/canvas-content", source.id));
            if old.nodes.contains_key(&content_id) || nodes.contains_key(&content_id) {
                return Err(adapter_failure("generated migration identity collision"));
            }
            let content_name = format!("migration-content-{content_id}");
            let wrapper = UiLayoutNode {
                resource_instance: None,
                id: content_id,
                tag: "AnchorPanel".into(),
                name: content_name,
                text: String::new(),
                visible: true,
                attributes: BTreeMap::from([("padding".into(), "0".into())]),
                children: std::mem::take(&mut node.children),
            };
            let effective = styles
                .resolve(&element(&wrapper.tag, &wrapper.name, &wrapper.attributes))
                .map_err(adapter_error)?;
            if !effective.properties().is_empty() {
                return Err(adapter_failure(format!(
                    "generated Canvas content {} is affected by CSS fields {:?}; explicit rule scoping is required",
                    source.id,
                    effective.properties().keys().collect::<Vec<_>>()
                )));
            }
            node.children.push(ChildLink {
                public_slot: None,
                child: content_id,
                slot: StoredSlot::Content {},
            });
            nodes.insert(content_id, wrapper);
        }
        identity_map.insert(
            format!("ui/widget/{}", source.id),
            format!("ui/widget/{}", source.id),
        );
        nodes.insert(node.id, node);
    }
    let document = LayoutDocument {
        schema_version: if adapter.create_resources {
            5
        } else if adapter.create_behavior {
            crate::layout_document::BEHAVIOR_DOCUMENT_SCHEMA_VERSION
        } else {
            crate::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
        },
        behavior: None,
        attachment: None,
        public_slots: BTreeMap::new(),
        title: old.title,
        root: old.root,
        nodes,
        stylesheet: old.stylesheet,
    };
    let bytes = adapter.encode_layout(&document)?;
    Ok(cell_project::ProjectDomainMigration {
        from_schema: 2,
        to_schema: document.schema_version,
        bytes,
        identity_map,
    })
}
fn element(tag: &str, name: &str, attributes: &BTreeMap<String, String>) -> UiElement {
    let mut attributes = attributes.clone();
    attributes.insert("id".into(), name.into());
    UiElement {
        source_key: None,
        tag: tag.into(),
        attributes,
        children: Vec::new(),
        text: String::new(),
    }
}
fn external_layout(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase().replace('_', "-");
    key.starts_with("slot-")
        || matches!(
            key.as_str(),
            "x" | "y"
                | "position"
                | "size"
                | "bounds"
                | "width"
                | "height"
                | "min-width"
                | "min-height"
                | "max-width"
                | "max-height"
                | "margin"
                | "left"
                | "right"
                | "top"
                | "bottom"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn explicit_migration_preserves_default_css_ids_fractional_slots_and_stable_wrappers() {
        let adapter = UiProjectAdapter::layout_authoring();
        let asset = SequenceIdGenerator::new(200).generate();
        let mut old = EditorDocument::empty("legacy");
        let panel = old.add_node(old.root, WidgetKind::Panel).unwrap();
        old.node_mut(panel).unwrap().position = Vec2::new(12.75, 23.5);
        old.node_mut(panel).unwrap().size = Vec2::new(160.5, 90.25);
        let bytes = adapter.encode(&old).unwrap();
        let migration = adapter.migrate_document(asset, &bytes).unwrap().unwrap();
        assert_eq!((migration.from_schema, migration.to_schema), (2, 3));
        let doc = adapter.decode_layout(&migration.bytes).unwrap();
        assert_eq!(doc.root, old.root);
        assert_eq!(doc.nodes[&panel].tag, "AnchorPanel");
        assert_eq!(doc.stylesheet, old.stylesheet);
        assert_eq!(doc.nodes[&panel].name, old.nodes[&panel].name);
        let StoredSlot::Anchor { x, item, .. } = *doc.layout(panel).unwrap() else {
            panic!()
        };
        assert_eq!(
            x,
            StoredAnchorAxis::Point {
                at: 0.0,
                offset: 12.75
            }
        );
        assert_eq!(item.width, StoredLength::Pixels(160.5));
        assert_eq!(
            migration.bytes,
            adapter
                .migrate_document(asset, &bytes)
                .unwrap()
                .unwrap()
                .bytes
        );
        assert!(
            adapter
                .migrate_document(asset, &migration.bytes)
                .unwrap()
                .is_none()
        );
        assert_eq!(adapter.encode(&old).unwrap(), bytes);
    }
    #[test]
    fn tag_styles_preserve_token_sources_and_conflicting_css_is_blocked() {
        let adapter = UiProjectAdapter::layout_authoring();
        let asset = SequenceIdGenerator::new(201).generate();
        let mut old = EditorDocument::empty("legacy");
        let panel = old.add_node(old.root, WidgetKind::Panel).unwrap();
        old.stylesheet = "Panel { color: token(color.accent); }".into();
        let migrated = adapter
            .migrate_document(asset, &adapter.encode(&old).unwrap())
            .unwrap()
            .unwrap();
        let doc = adapter.decode_layout(&migrated.bytes).unwrap();
        assert_eq!(doc.nodes[&panel].attributes["color"], "token(color.accent)");
        old.stylesheet = "Panel { background: #ff0000; }".into();
        assert!(
            adapter
                .migrate_document(asset, &adapter.encode(&old).unwrap())
                .is_err()
        );
        old.stylesheet = "Panel { width: 40; }".into();
        assert!(
            adapter
                .migrate_document(asset, &adapter.encode(&old).unwrap())
                .is_err()
        );
        old.stylesheet = "* { padding: 5; }".into();
        assert!(
            adapter
                .migrate_document(asset, &adapter.encode(&old).unwrap())
                .is_err()
        );
    }
}
