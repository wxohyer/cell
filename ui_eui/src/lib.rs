//! One EUI semantic adapter shared by authoring, publication and Player.
pub mod lowering;
pub mod plot;
pub mod slot;
pub use slot::{EuiLayoutConvert, EuiSlot, EuiSlotExt, IntoStoredSlot};

/// Code-owned product registry shared by authoring, publication and execution.
/// Components remain custom descriptors; only widgets with a pure author contract
/// can enter an authored UI document.
pub fn widget_registry() -> Result<eui::WidgetFactoryRegistry, eui::DeclarativeError> {
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry)?;
    Ok(registry)
}

/// Static registrations are maintained together in this crate. This convenience
/// entry is for adapters whose existing construction API cannot return a Result.
pub fn author_registry() -> eui::WidgetFactoryRegistry {
    widget_registry().expect("valid code-owned widget registrations")
}

static AUTHORING_CATALOG: std::sync::OnceLock<std::sync::Arc<eui::declarative::AuthoringCatalog>> =
    std::sync::OnceLock::new();

pub fn authoring_catalog_ready() -> bool {
    AUTHORING_CATALOG.get().is_some()
}

/// Upper bound for the fixed product recipe, including all compiled optional
/// registrations. At most 96 tags, two vectors of at most 128 field names each,
/// and 64 bytes per code-owned literal. Count growing vector storage and each
/// allocated name, plus hash tables, adapters, actions/bindings and catalog
/// slots. The catalog moves the descriptors; the callback objects are dropped.
/// These code-recipe limits do not constrain any authored project or user tag.
/// Maximum compiled widget tags covered by the product authoring recipe.
const AUTHORING_CATALOG_MAX_TAGS: u64 = 96;
/// Number of per-tag field vectors (attribute names and style/property names).
const AUTHORING_CATALOG_FIELD_VECTORS: u64 = 2;
/// Maximum field entries per vector for a single registered tag.
const AUTHORING_CATALOG_MAX_FIELDS_PER_VECTOR: u64 = 128;
/// Average byte budget per code-owned literal string plus allocator/header overhead.
const AUTHORING_CATALOG_LITERAL_BYTES: u64 = 64 + 32;
/// Fixed hash-table and descriptor overhead per tag in bytes.
const AUTHORING_CATALOG_TABLE_BYTES_PER_TAG: u64 = 4 * 1024;
/// Adapter/action slot budget per tag (slot count * bytes per slot).
const AUTHORING_CATALOG_ADAPTER_BYTES_PER_TAG: u64 = 128 * 32;

pub const fn authoring_catalog_bootstrap_upper() -> (u64, u64, u64) {
    let rows = AUTHORING_CATALOG_MAX_TAGS;
    let fields = AUTHORING_CATALOG_FIELD_VECTORS * AUTHORING_CATALOG_MAX_FIELDS_PER_VECTOR;
    let strings = rows
        * fields
        * (4 * std::mem::size_of::<String>() as u64 + 2 * AUTHORING_CATALOG_LITERAL_BYTES);
    let tables_and_adapters = rows
        * (AUTHORING_CATALOG_TABLE_BYTES_PER_TAG + AUTHORING_CATALOG_ADAPTER_BYTES_PER_TAG);
    let bytes = strings + tables_and_adapters;
    (8 * bytes, bytes, bytes)
}

/// Call after reserving `authoring_catalog_bootstrap_upper` on first use.
/// Concurrent initializers each pay for their own attempted construction.
pub fn prepare_authoring_catalog() -> Result<(), eui::DeclarativeError> {
    if AUTHORING_CATALOG.get().is_none() {
        let registry = widget_registry()?;
        let usage = registry.registration_allocation_usage().ok_or_else(|| {
            eui::DeclarativeError::Build {
                tag: "AuthoringCatalog".into(),
                message: "product recipe has opaque allocation".into(),
            }
        })?;
        let (_, stage, _) = authoring_catalog_bootstrap_upper();
        if usage.1 > stage / 2 {
            return Err(eui::DeclarativeError::Build {
                tag: "AuthoringCatalog".into(),
                message: "product registration exceeds its code-recipe bound".into(),
            });
        }
        let _ = AUTHORING_CATALOG.set(std::sync::Arc::new(registry.into_authoring_catalog()));
    }
    Ok(())
}

/// With a prepared product environment this constructs an empty, stack-local
/// view of immutable descriptors and authorized parser pointers. No worker-local
/// heap is initialized or retained. Direct non-project callers can still run
/// with a temporary complete registry. Runtime/opaque callbacks use `widget_registry`.
pub fn with_author_registry<T>(f: impl FnOnce(&eui::WidgetFactoryRegistry) -> T) -> T {
    match AUTHORING_CATALOG.get() {
        Some(catalog) => catalog.with_registry(f),
        None => f(&author_registry()),
    }
}

#[cfg(test)]
mod catalog_tests {
    use super::*;
    use cell_ui::{ChildLink, LayoutBudget, StoredSlot, UiLayoutNode};
    use eui::declarative::LayoutChildTopology;
    use eui::{SlotParentKind, WidgetChildPolicy, WidgetLayoutCapability};
    use std::collections::BTreeMap;

    #[test]
    fn product_catalog_recipe_bounds_cover_actual_registered_tags() {
        let registry = author_registry();
        let tag_count = registry.iter_descriptors().count() as u64;
        assert!(
            tag_count > 0 && tag_count <= AUTHORING_CATALOG_MAX_TAGS,
            "registered tag count {tag_count} exceeded AUTHORING_CATALOG_MAX_TAGS ({AUTHORING_CATALOG_MAX_TAGS})"
        );
    }

    #[test]
    fn product_catalog_covers_each_representable_author_tag_on_another_worker() {
        let registry = author_registry();
        let (_, stage, _) = authoring_catalog_bootstrap_upper();
        assert!(registry.registration_allocation_usage().unwrap().1 <= stage / 2);
        let rows = registry.iter_descriptors().collect::<Vec<_>>();
        assert!((rows.len() as u64) <= AUTHORING_CATALOG_MAX_TAGS);
        for d in rows {
            assert!(
                (d.properties.len() as u64) <= AUTHORING_CATALOG_MAX_FIELDS_PER_VECTOR
                    && (d.style_properties.len() as u64) <= AUTHORING_CATALOG_MAX_FIELDS_PER_VECTOR
            );
            assert!(
                d.properties
                    .iter()
                    .chain(&d.style_properties)
                    .all(|field| field.len() <= 64)
            );
        }
        prepare_authoring_catalog().unwrap();
        let audit = || {
            with_author_registry(|view| {
                let runtime = author_registry();
                let css = eui::StyleSheet::default();
                let sheet = css.authoring_shape().unwrap();
                for d in runtime.iter_descriptors() {
                    let layout = runtime.layout_descriptor(&d.tag).unwrap();
                    if !runtime.supports_authoring(&d.tag)
                        || layout.capability != WidgetLayoutCapability::Slot
                        || (layout.child_topology != LayoutChildTopology::Widgets
                            && layout.child_slot != SlotParentKind::Dock)
                        || layout.participation != Some(eui::LayoutParticipation::Flow)
                    {
                        continue;
                    }
                    let mut n = UiLayoutNode::<()>::new(&d.tag);
                    if n.tag == "MathFormula" {
                        n.text = "x".into();
                    }
                    if n.tag == "Label" || n.tag == "InputNumber" {
                        n.text = "2".into();
                        n.attributes.insert("format".into(), "%.2f".into());
                    }
                    let child = UiLayoutNode::<()>::new("AnchorPanel");
                    if d.child_policy == WidgetChildPolicy::Single {
                        n.children.push(ChildLink {
                            child: child.id,
                            public_slot: None,
                            slot: StoredSlot::Content {},
                        });
                    }
                    let mut nodes = BTreeMap::from([(n.id, n.clone())]);
                    if !n.children.is_empty() {
                        nodes.insert(child.id, child);
                    }
                    let tree = lowering::UiTree {
                        root: n.id,
                        nodes: &nodes,
                        title: "",
                        stylesheet: "",
                    };
                    let parts = tree.parts(&runtime, LayoutBudget::default()).unwrap();
                    for part in parts {
                        part.document
                            .validate_authoring(&css, &runtime)
                            .unwrap_or_else(|e| panic!("{} full: {e}", n.tag));
                    }
                    assert!(
                        lowering::validate_local_authoring(&n, None, &css, view, |id| nodes
                            .get(&id))
                        .unwrap(),
                        "{}",
                        n.tag
                    );
                    let shape = lowering::authoring_input_shape(&n, None).unwrap();
                    let runtime_cost = runtime.authoring_node_upper(&n.tag, shape, sheet).unwrap();
                    assert_eq!(
                        runtime.authoring_contract(&n.tag),
                        view.authoring_contract(&n.tag)
                    );
                    assert_eq!(
                        Some(runtime_cost),
                        view.authoring_node_upper(&n.tag, shape, sheet),
                        "{}",
                        n.tag
                    );
                }
            })
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(audit).join().unwrap();
        #[cfg(target_arch = "wasm32")]
        audit();
    }

    #[test]
    fn decorators_keep_constructor_style_and_metadata_errors_without_building_children() {
        let registry = author_registry();
        let css = eui::StyleSheet::default();
        for (tag, field, value) in [
            ("Frame", "background-image", "missing-resource"),
            ("Frame", "sdf-stroke-width", "garbage"),
            ("FrameContainer", "clip-content", "neither"),
            ("Frame", "bind", "no-default"),
            #[cfg(feature = "border-beam")]
            ("BorderBeam", "color-gradient", "50:#fff,10:#000"),
        ] {
            let doc = eui::UiDocument::parse(&format!("<{tag} {field}='{value}'><Label/></{tag}>"))
                .unwrap();
            let mut head = doc.root.clone();
            head.children.clear();
            assert!(
                doc.validate_authoring(&css, &registry).is_err(),
                "full {tag}/{field}"
            );
            assert!(
                registry.validate_authoring_node(&head, 1, &css).is_err(),
                "local {tag}/{field}"
            );
        }
        let doc = eui::UiDocument::parse("<Label text='42' format='%.65536f'/>").unwrap();
        assert!(doc.validate_authoring(&css, &registry).is_err());
        assert!(
            registry
                .validate_authoring_node(&doc.root, 0, &css)
                .is_err()
        );
    }
}
