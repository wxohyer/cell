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
    assert_eq!(resolved.children, doc.root.children);
    assert_eq!(resolved.text, doc.root.text);
    assert_eq!(resolved.attribute("slot-width"), Some("25px"));
    let invalid = StyleSheet::parse("#root { slot-width: token(missing-proof-token); }").unwrap();
    assert!(
        builder(&invalid, &registry, &theme)
            .resolve_layout_attributes(&doc.root)
            .is_err()
    );
    assert_eq!(doc, before, "borrowed/owned/error must not edit author IR");
}
