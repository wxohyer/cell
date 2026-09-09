use super::*;
use std::{cell::Cell, rc::Rc};

fn element(tag: &str, children: Vec<UiElement>) -> UiElement {
    UiElement {
        source_key: None,
        tag: tag.into(),
        attributes: BTreeMap::new(),
        children,
        text: String::new(),
    }
}

fn build(document: &UiDocument) -> BuildOutput {
    document
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .unwrap()
}

#[test]
fn parser_assigns_preorder_keys_independent_of_names_and_attributes() {
    let source =
        r#"<Panel id="root"><Label name="same"/><Panel><Label name="same"/></Panel></Panel>"#;
    let document = UiDocument::parse(source).unwrap();
    let root = &document.root;
    assert_eq!(root.source_key, Some(SourceElementKey::new(0)));
    assert_eq!(root.children[0].source_key, Some(SourceElementKey::new(1)));
    assert_eq!(root.children[1].source_key, Some(SourceElementKey::new(2)));
    assert_eq!(
        root.children[1].children[0].source_key,
        Some(SourceElementKey::new(3))
    );
    assert_eq!(root.id(), Some("root"));
    assert!(!root.attributes.contains_key("source-key"));
    assert_eq!(document, UiDocument::parse(source).unwrap());
}

#[test]
fn clones_preserve_provenance_while_xml_id_styles_keep_their_original_meaning() {
    let document = UiDocument::parse(r#"<Label id="heading" text="Title"/>"#).unwrap();
    let cloned = document.clone();
    let key = cloned.root.source_key.unwrap();
    assert_eq!(key, document.root.source_key.unwrap());
    let mut output = cloned
        .build(
            &StyleSheet::parse("#heading { color: #ff0000; }").unwrap(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap();
    let widget = output.id("heading").unwrap();
    assert_eq!(output.source_widget(key), Some(widget));
    assert_eq!(
        output.style_source(widget, "color"),
        StyleSource::Literal("#ff0000".into())
    );
    let root = output.take_root();
    assert_eq!(root.id(), widget);
    assert_eq!(output.source_widget(key), Some(widget));
}

#[test]
fn identically_named_elements_without_xml_ids_have_distinct_source_widgets() {
    let document = UiDocument::parse(
        r#"<HBox><Label name="same">Same</Label><Label name="same">Same</Label></HBox>"#,
    )
    .unwrap();
    let output = build(&document);
    let first = output
        .source_widget(document.root.children[0].source_key.unwrap())
        .unwrap();
    let second = output
        .source_widget(document.root.children[1].source_key.unwrap())
        .unwrap();
    assert_ne!(first, second);
    assert_eq!(output.source_widgets().len(), 3);
    assert!(output.id("same").is_none());
}

#[test]
fn manual_ir_keys_are_preserved_and_fallbacks_skip_all_declared_keys() {
    let mut child = element("Label", vec![]);
    child.source_key = Some(SourceElementKey::new(0));
    let document = UiDocument {
        root: element("HBox", vec![child, element("Button", vec![])]),
    };
    let first = build(&document);
    let second = build(&document);
    assert_eq!(first.source_widgets().len(), 3);
    for key in [0, 1, 2] {
        assert!(first.source_widget(SourceElementKey::new(key)).is_some());
        assert!(second.source_widget(SourceElementKey::new(key)).is_some());
    }
    // Build-local fallback assignment must not mutate the caller's author IR.
    assert!(document.root.source_key.is_none());
    assert!(document.root.children[1].source_key.is_none());
}

#[test]
fn maximum_explicit_key_does_not_block_low_fallback_values() {
    let mut child = element("Label", vec![]);
    child.source_key = Some(SourceElementKey::new(u64::MAX));
    let document = UiDocument {
        root: element("Panel", vec![child]),
    };
    let output = build(&document);
    assert!(
        output
            .source_widget(SourceElementKey::new(u64::MAX))
            .is_some()
    );
    assert!(output.source_widget(SourceElementKey::new(0)).is_some());
}

#[test]
fn duplicate_author_keys_are_rejected_before_custom_factories_run() {
    let mut registry = WidgetFactoryRegistry::new();
    let calls = Rc::new(Cell::new(0));
    let observed = calls.clone();
    registry
        .register("Counted", move |_, _| {
            observed.set(observed.get() + 1);
            Ok(Box::new(Label::new("counted")))
        })
        .unwrap();
    let mut child = element("Counted", vec![]);
    child.source_key = Some(SourceElementKey::new(42));
    let document = UiDocument {
        root: element("HBox", vec![child.clone(), child]),
    };
    let result = document.build(&StyleSheet::default(), &registry);
    assert!(
        matches!(result, Err(DeclarativeError::DuplicateSourceKey(key)) if key == SourceElementKey::new(42))
    );
    assert_eq!(calls.get(), 0);
}

#[test]
fn duplicate_xml_ids_still_use_the_existing_id_error() {
    let document =
        UiDocument::parse(r#"<HBox><Label id="same"/><Label id="same"/></HBox>"#).unwrap();
    let result = document.build(&StyleSheet::default(), &WidgetFactoryRegistry::new());
    assert!(matches!(result, Err(DeclarativeError::DuplicateId(id)) if id == "same"));
}

#[test]
fn custom_composites_preserve_cloned_descendant_source_keys() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("SourceStack");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry
        .register_composite_descriptor(descriptor, |context, element, _| {
            let mut panel = Panel::new();
            for child in &element.children {
                panel.add_child(context.build_widget(&child.clone())?);
            }
            Ok(Box::new(panel))
        })
        .unwrap();
    let document = UiDocument::parse(
        r#"<SourceStack id="root"><SourceStack id="nested"><Label id="leaf"/></SourceStack></SourceStack>"#,
    ).unwrap();
    let output = document.build(&StyleSheet::default(), &registry).unwrap();
    for (key, id) in [(0, "root"), (1, "nested"), (2, "leaf")] {
        assert_eq!(
            output.source_widget(SourceElementKey::new(key)),
            output.id(id)
        );
    }
    assert_eq!(output.source_widgets().len(), 3);
}

#[test]
fn generated_composite_wrappers_get_distinct_fallbacks() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("GeneratedStack");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry
        .register_composite_descriptor(descriptor, |context, source, _| {
            let generated = element("Panel", source.children.clone());
            let mut root = Panel::new();
            root.add_child(context.build_widget(&generated)?);
            Ok(Box::new(root))
        })
        .unwrap();
    let document =
        UiDocument::parse(r#"<GeneratedStack id="root"><Label id="leaf"/></GeneratedStack>"#)
            .unwrap();
    let output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert_eq!(
        output.source_widget(SourceElementKey::new(0)),
        output.id("root")
    );
    assert_eq!(
        output.source_widget(SourceElementKey::new(1)),
        output.id("leaf")
    );
    let wrapper = output.source_widget(SourceElementKey::new(2)).unwrap();
    assert_ne!(Some(wrapper), output.id("root"));
    assert_ne!(Some(wrapper), output.id("leaf"));
}

#[test]
fn factory_delegation_of_one_source_to_one_widget_does_not_look_like_duplication() {
    let mut registry = WidgetFactoryRegistry::new();
    registry
        .register_composite_descriptor(
            WidgetDescriptor::custom("DelegatedLabel"),
            |context, source, _| {
                let mut delegated = source.clone();
                delegated.tag = "Label".into();
                context.build_widget(&delegated)
            },
        )
        .unwrap();
    let document = UiDocument::parse("<DelegatedLabel/>").unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    assert_eq!(
        output.source_widget(document.root.source_key.unwrap()),
        Some(root.id())
    );
    assert_eq!(output.source_widgets().len(), 1);
}

#[test]
fn building_a_cloned_source_twice_into_distinct_widgets_is_rejected() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("DuplicateStack");
    descriptor.child_policy = WidgetChildPolicy::Single;
    registry
        .register_composite_descriptor(descriptor, |context, source, _| {
            let mut root = Panel::new();
            root.add_child(context.build_widget(&source.children[0])?);
            root.add_child(context.build_widget(&source.children[0].clone())?);
            Ok(Box::new(root))
        })
        .unwrap();
    let document = UiDocument::parse("<DuplicateStack><Label/></DuplicateStack>").unwrap();
    let result = document.build(&StyleSheet::default(), &registry);
    assert!(
        matches!(result, Err(DeclarativeError::DuplicateSourceKey(key)) if key == document.root.children[0].source_key.unwrap())
    );
}

#[test]
fn structural_elements_reserve_keys_without_claiming_widget_identity() {
    let mut registry = WidgetFactoryRegistry::new();
    let mut descriptor = WidgetDescriptor::custom("ContentHost");
    descriptor.child_policy = WidgetChildPolicy::Single;
    registry
        .register_composite_descriptor(descriptor, |context, source, _| {
            let region = &source.children[0];
            let generated = element("Panel", region.children.clone());
            let mut root = Panel::new();
            root.add_child(context.build_widget(&generated)?);
            Ok(Box::new(root))
        })
        .unwrap();
    let document =
        UiDocument::parse("<ContentHost><Content><Label/></Content></ContentHost>").unwrap();
    let output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert!(output.source_widget(SourceElementKey::new(0)).is_some());
    assert!(output.source_widget(SourceElementKey::new(1)).is_none());
    assert!(output.source_widget(SourceElementKey::new(2)).is_some());
    assert!(output.source_widget(SourceElementKey::new(3)).is_some());
}

#[test]
fn parser_rejects_node_and_depth_overflow_before_building_the_tree() {
    let at_node_limit = format!("<HBox>{}</HBox>", "<Label/>".repeat(MAX_DOCUMENT_NODES - 1));
    assert!(UiDocument::parse(&at_node_limit).is_ok());
    let too_many = format!("<HBox>{}</HBox>", "<Label/>".repeat(MAX_DOCUMENT_NODES));
    assert!(
        matches!(UiDocument::parse(&too_many), Err(DeclarativeError::Xml(message)) if message.contains("budget"))
    );
    let at_depth_limit = format!(
        "{}<Label/>{}",
        "<Frame>".repeat(MAX_DOCUMENT_DEPTH),
        "</Frame>".repeat(MAX_DOCUMENT_DEPTH)
    );
    assert!(UiDocument::parse(&at_depth_limit).is_ok());
    let too_deep = format!(
        "{}<Label/>{}",
        "<Frame>".repeat(MAX_DOCUMENT_DEPTH + 1),
        "</Frame>".repeat(MAX_DOCUMENT_DEPTH + 1)
    );
    assert!(
        matches!(UiDocument::parse(&too_deep), Err(DeclarativeError::Xml(message)) if message.contains("budget"))
    );
}

#[test]
fn manual_ir_source_preparation_checks_budgets_before_cloning_or_factories() {
    let mut registry = WidgetFactoryRegistry::new();
    let calls = Rc::new(Cell::new(0));
    let observed = calls.clone();
    let mut descriptor = WidgetDescriptor::custom("CountedRoot");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry
        .register_composite_descriptor(descriptor, move |_, _, _| {
            observed.set(observed.get() + 1);
            Ok(Box::new(Panel::new()))
        })
        .unwrap();
    let too_many = UiDocument {
        root: element(
            "CountedRoot",
            (0..MAX_DOCUMENT_NODES)
                .map(|_| element("Label", vec![]))
                .collect(),
        ),
    };
    assert!(
        matches!(too_many.build(&StyleSheet::default(), &registry), Err(DeclarativeError::Build { message, .. }) if message.contains("source element") && message.contains("budget"))
    );
    assert_eq!(calls.get(), 0);

    let mut deep = element("Label", vec![]);
    for _ in 0..=MAX_DOCUMENT_DEPTH {
        deep = element("Frame", vec![deep]);
    }
    let too_deep = UiDocument { root: deep };
    assert!(
        matches!(too_deep.build(&StyleSheet::default(), &registry), Err(DeclarativeError::Build { message, .. }) if message.contains("source element") && message.contains("budget"))
    );
}
