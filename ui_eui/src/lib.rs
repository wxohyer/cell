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

static AUTHORING_CATALOG_UPPER: std::sync::OnceLock<(u64, u64, u64)> = std::sync::OnceLock::new();

/// Computes the bootstrap reservation upper bound `(work, stage, resident)`
/// directly from the compiled product widget registry's measured allocation
/// usage (with a 2× staging headroom for concurrent initializers and catalog
/// construction), rather than hardcoded tag/field magic numbers.
pub fn authoring_catalog_bootstrap_upper() -> (u64, u64, u64) {
    *AUTHORING_CATALOG_UPPER.get_or_init(|| {
        let registry = author_registry();
        let (work, stage) = registry
            .registration_allocation_usage()
            .expect("code-owned product recipe must have bounded registration allocation");
        let stage_upper = stage.saturating_mul(2).max(1);
        let work_upper = work.saturating_mul(2).max(stage_upper.saturating_mul(4));
        (work_upper, stage_upper, stage_upper)
    })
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
        let tag_count = registry.iter_descriptors().count();
        assert!(tag_count > 0, "product registry must register at least one tag");
        let usage = registry.registration_allocation_usage().unwrap();
        let (work, stage, resident) = authoring_catalog_bootstrap_upper();
        assert!(usage.0 <= work);
        assert!(usage.1 <= stage / 2);
        assert_eq!(stage, resident);
    }

    #[test]
    fn product_catalog_covers_each_representable_author_tag_on_another_worker() {
        let registry = author_registry();
        let (_, stage, _) = authoring_catalog_bootstrap_upper();
        assert!(registry.registration_allocation_usage().unwrap().1 <= stage / 2);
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
