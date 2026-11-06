use super::*;

fn builder<'a>(
    styles: &'a StyleSheet,
    factories: &'a WidgetFactoryRegistry,
    theme: &'a Theme,
) -> Builder<'a> {
    Builder {
        transform: None,
        styles,
        factories,
        theme,
        ids: HashMap::new(),
        source_widgets: HashMap::new(),
        attachment_widgets: HashMap::new(),
        source_keys: SourceKeys::default(),
        bindings: Vec::new(),
        binding_adapters: HashMap::new(),
        style_bindings: HashMap::new(),
        slot_style_bindings: HashMap::new(),
        style_diagnostics: Vec::new(),
        commands: CommandMap::default(),
    }
}

#[test]
fn layout_projection_borrows_equal_literals_and_keeps_owned_css_and_errors() {
    let registry = WidgetFactoryRegistry::new();
    let theme = Theme::default();
    let doc = UiDocument::parse(
        "<OverlayPanel id='root'><Label text='unchanged subtree'/></OverlayPanel>",
    )
    .unwrap();
    let before = doc.clone();
    let empty = StyleSheet::default();
    let literal = builder(&empty, &registry, &theme)
        .resolve_layout_attributes(&doc.root)
        .unwrap();
    assert!(matches!(literal, std::borrow::Cow::Borrowed(_)));
    assert_eq!(literal.as_ref(), &doc.root);
    let css = StyleSheet::parse("#root { slot-width: 25px; }").unwrap();
    let context = builder(&css, &registry, &theme);
    let resolved = context.resolve_layout_attributes(&doc.root).unwrap();
    assert!(matches!(resolved, std::borrow::Cow::Owned(_)));
    assert!(resolved.children.is_empty());
    assert!(resolved.text.is_empty());
    assert_eq!(resolved.attribute("slot-width"), Some("25px"));
    let invalid = StyleSheet::parse("#root { slot-width: token(missing-proof-token); }").unwrap();
    assert!(
        builder(&invalid, &registry, &theme)
            .resolve_layout_attributes(&doc.root)
            .is_err()
    );
    assert_eq!(doc, before, "borrowed/owned/error must not edit author IR");
}

#[test]
fn resolved_branch_borrows_real_descendants_and_full_callbacks_see_the_complete_source() {
    use std::{cell::Cell, rc::Rc};

    let mut factories = WidgetFactoryRegistry::new();
    let observed = Rc::new(Cell::new(0usize));
    let seen = observed.clone();
    factories
        .register("Probe", move |e, _| {
            seen.set(e.text.as_ptr() as usize);
            Ok(Box::new(Label::new(e.text.clone())))
        })
        .unwrap();
    let doc = UiDocument::parse(
        "<Frame background='token(color.surface)'><Probe>actual body</Probe></Frame>",
    )
    .unwrap();
    let css = StyleSheet::default();
    doc.build(&css, &factories).unwrap();
    assert_eq!(observed.get(), doc.root.children[0].text.as_ptr() as usize);
    assert!(
        !factories
            .authoring_contract("Frame")
            .unwrap()
            .subtree_on_attribute_override
    );

    let mut transformed = false;
    doc.build_with_theme_and_widget_transform(
        &css,
        &factories,
        &Theme::default(),
        &mut |node, widget| {
            if node.tag == "Frame" {
                assert_eq!(node.children, doc.root.children);
                assert_ne!(
                    node.attribute("background"),
                    doc.root.attribute("background")
                );
                transformed = true;
            }
            Ok(widget)
        },
    )
    .unwrap();
    assert!(transformed);

    let mut descriptor = WidgetDescriptor::custom("OpaqueContainer");
    descriptor.child_policy = WidgetChildPolicy::Single;
    descriptor.style_properties.push("background".into());
    factories
        .register_composite_descriptor(descriptor, |ctx, node, _| {
            assert_eq!(node.children[0].text, "actual body");
            assert_ne!(node.attribute("background"), Some("token(color.surface)"));
            ctx.build_widget(&node.children[0])
        })
        .unwrap();
    factories
        .register_style_adapter(
            "OpaqueContainer",
            WidgetStyleAdapter::new(|_, _, _| Ok(PreparedWidgetStyle::new(|_| {}))),
        )
        .unwrap();
    assert!(
        factories
            .authoring_contract("OpaqueContainer")
            .unwrap()
            .subtree_on_attribute_override
    );
    let doc = UiDocument::parse("<OpaqueContainer background='token(color.surface)'><Probe>actual body</Probe></OpaqueContainer>").unwrap();
    doc.build(&css, &factories).unwrap();
}
