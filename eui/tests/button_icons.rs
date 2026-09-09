use eui::{Button, DeclarativeUi, FontAtlas, Theme, WidgetFactoryRegistry};
use std::collections::BTreeMap;

#[test]
fn button_icon_reference_parses_and_empty_reference_clears() {
    for (source, expected) in [
        (
            r#"<Button id="button" icon-ref="cell/actions/save">Save</Button>"#,
            Some("cell/actions/save"),
        ),
        (r#"<Button id="button" icon-ref="">Save</Button>"#, None),
        (r#"<Button id="button">Save</Button>"#, None),
    ] {
        let ui = DeclarativeUi::new_with_theme(
            source,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            FontAtlas::default(),
        )
        .unwrap();
        let id = ui.output().id("button").unwrap();
        let actual = ui
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .unwrap()
                    .icon_ref()
                    .map(ToString::to_string)
            })
            .unwrap();
        assert_eq!(actual.as_deref(), expected);
    }
    assert!(
        DeclarativeUi::new_with_theme(
            r#"<Button icon-ref="invalid">Save</Button>"#,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            Theme::default(),
            FontAtlas::default()
        )
        .is_err()
    );
}
