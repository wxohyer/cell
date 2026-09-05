use eui::{FontAtlas, Theme, UiScene, Widget, WidgetFactoryRegistry};
use eui_components::{LogView, LogViewStyle, LogViewStylePatch};
use math::Color32;
use std::collections::BTreeMap;

#[test]
fn each_declarative_metric_keeps_unrelated_colors_theme_managed() {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let mut ui = eui::DeclarativeUi::new_with_theme(
        r#"<VBox><LogView id="row"/><LogView id="offset" message-offset="90"/><LogView id="sequence" sequence-font-size="13"/><LogView id="kind" kind-font-size="14"/><LogView id="message" message-font-size="15"/></VBox>"#,
        "#row { row-height: 30; }", &factories, BTreeMap::new(), Theme::default(), FontAtlas::default(),
    ).unwrap();
    for theme in [Theme::light(), Theme::default(), Theme::light()] {
        ui.set_theme(theme).unwrap();
        for (name, value) in [
            ("row", 30.0),
            ("offset", 90.0),
            ("sequence", 13.0),
            ("kind", 14.0),
            ("message", 15.0),
        ] {
            let id = ui.output().id(name).unwrap();
            ui.runtime()
                .scene()
                .with_widget(id, |widget| {
                    let style = widget.as_any().downcast_ref::<LogView>().unwrap().style();
                    assert_eq!(
                        style.empty_text,
                        LogViewStyle::from_theme(&theme).empty_text
                    );
                    assert_eq!(style.message_text, theme.palette.text);
                    assert_eq!(
                        match name {
                            "row" => style.row_height,
                            "offset" => style.message_offset,
                            "sequence" => style.sequence_font_size,
                            "kind" => style.kind_font_size,
                            _ => style.message_font_size,
                        },
                        value
                    );
                })
                .unwrap();
        }
    }
}

#[test]
fn partial_color_override_and_explicit_whole_style_ownership_are_distinct() {
    let custom = Color32::from_rgb(12, 34, 56);
    let mut log = LogView::new();
    log.apply_style_patch(LogViewStylePatch {
        row_height: Some(31.0),
        message_text: Some(custom),
        ..Default::default()
    });
    let mut scene = UiScene::new(log);
    scene.set_theme(Theme::light()).unwrap();
    let log = scene.root().as_any().downcast_ref::<LogView>().unwrap();
    assert_eq!(log.style().row_height, 31.0);
    assert_eq!(log.style().message_text, custom);
    assert_eq!(log.style().empty_text, Theme::light().palette.muted);
    let id = log.id();
    let owned = scene
        .with_widget_mut(id, |widget| {
            let log = widget.as_any_mut().downcast_mut::<LogView>().unwrap();
            log.style_mut().row_height = 40.0;
            log.style().clone()
        })
        .unwrap();
    scene.set_theme(Theme::default()).unwrap();
    assert_eq!(
        *scene
            .root()
            .as_any()
            .downcast_ref::<LogView>()
            .unwrap()
            .style(),
        owned
    );
}
