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

#[test]
fn dynamic_patch_updates_preserve_runtime_field_and_whole_style_ownership() {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let mut ui = eui::DeclarativeUi::new_with_theme(r#"<VBox><LogView id="fields" row-height="token(metric.control-height)" message-font-size="token(typography.text-size)"/><LogView id="whole" row-height="token(metric.control-height)"/></VBox>"#, "", &factories, BTreeMap::new(), Theme::default(), FontAtlas::default()).unwrap();
    let fields = ui.output().id("fields").unwrap();
    let whole = ui.output().id("whole").unwrap();
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(fields, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<LogView>()
                .unwrap()
                .apply_style_patch(LogViewStylePatch {
                    row_height: Some(41.0),
                    ..Default::default()
                });
        })
        .unwrap();
    let owned = ui
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(whole, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<LogView>()
                .unwrap()
                .style_mut()
                .clone()
        })
        .unwrap();
    for mut theme in [Theme::light(), Theme::default()] {
        theme.metrics.control_height = 37.0;
        theme.typography.text.font_size = 17.0;
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(fields, |widget| {
                let style = widget.as_any().downcast_ref::<LogView>().unwrap().style();
                assert_eq!(style.row_height, 41.0);
                assert_eq!(style.message_font_size, 17.0);
                assert_eq!(style.message_text, theme.palette.text);
            })
            .unwrap();
        ui.runtime()
            .scene()
            .with_widget(whole, |widget| {
                assert_eq!(
                    widget.as_any().downcast_ref::<LogView>().unwrap().style(),
                    &owned
                )
            })
            .unwrap();
    }
}

#[test]
fn theme_cross_field_validation_fails_before_any_workbench_mutation() {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let mut ui = eui::DeclarativeUi::new_with_theme(r#"<Workbench id="workbench" primary-min-size="token(metric.control-height)" primary-max-size="35"><PrimarySideBar><Label/></PrimarySideBar><EditorArea><Label/></EditorArea><SecondarySideBar><Label/></SecondarySideBar><PanelRegion><Label/></PanelRegion></Workbench>"#, "", &factories, BTreeMap::new(), Theme::default(), FontAtlas::default()).unwrap();
    let id = ui.output().id("workbench").unwrap();
    let before = ui
        .runtime()
        .scene()
        .with_widget(id, |widget| {
            widget
                .as_any()
                .downcast_ref::<eui_components::Workbench>()
                .unwrap()
                .snapshot()
        })
        .unwrap();
    let mut theme = Theme::light();
    theme.metrics.control_height = 40.0;
    let error = ui
        .set_theme(theme)
        .expect_err("cross-field range must be validated before commit");
    assert!(error.to_string().contains("min-size"));
    assert_eq!(ui.theme().palette.text, Theme::default().palette.text);
    ui.runtime()
        .scene()
        .with_widget(id, |widget| {
            let workbench = widget
                .as_any()
                .downcast_ref::<eui_components::Workbench>()
                .unwrap();
            assert_eq!(workbench.snapshot(), before);
            assert_eq!(workbench.style().primary_min_size, 32.0);
        })
        .unwrap();
}

#[test]
fn sidebar_field_patch_keeps_its_internal_tabs_theme_managed() {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let mut ui = eui::DeclarativeUi::new_with_theme(r#"<SideBarHost id="host" background="token(color.surface)" preferred-width="280"><SideBarPage key="one" title="One"><Label/></SideBarPage></SideBarHost>"#, "", &factories, BTreeMap::new(), Theme::default(), FontAtlas::default()).unwrap();
    let id = ui.output().id("host").unwrap();
    for theme in [Theme::light(), Theme::default()] {
        ui.set_theme(theme).unwrap();
        ui.runtime()
            .scene()
            .with_widget(id, |widget| {
                let host = widget
                    .as_any()
                    .downcast_ref::<eui_components::SideBarHost>()
                    .unwrap();
                assert_eq!(host.style().preferred_width, 280.0);
                assert_eq!(host.style().background, theme.palette.surface);
                assert_eq!(host.tabs().style().bar_background, theme.palette.surface);
                let expected_active_text = match theme.mode {
                    eui::ThemeMode::Dark => theme.palette.accent,
                    eui::ThemeMode::Light => theme.palette.text,
                };
                assert_eq!(host.tabs().style().active_text_color, expected_active_text);
            })
            .unwrap();
    }
}

#[test]
fn remaining_styled_composites_preserve_css_patches_across_theme_switches() {
    let mut factories = WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories).unwrap();
    let xml = r#"
        <VBox>
            <ConsoleDrawer id="console" preferred-height="360" background="token(color.surface)"/>
            <StatOverlay id="stats" width="280" border="token(color.accent)"/>
            <WorkbenchViewGrid id="grid" splitter-size="6" tab-bar-height="32">
                <ViewGroup key="main"><View key="v1" title="One"><Label/></View></ViewGroup>
            </WorkbenchViewGrid>
            <EditorWorkspaceShell id="shell" left-width="240" chrome-background="token(color.elevated)">
                <LeftPane title="Left"><Label/></LeftPane>
                <CenterPane title="Center"><Label/></CenterPane>
                <RightPane title="Right"><Label/></RightPane>
            </EditorWorkspaceShell>
        </VBox>
    "#;
    let mut ui = eui::DeclarativeUi::new_with_theme(
        xml,
        "",
        &factories,
        BTreeMap::new(),
        Theme::default(),
        FontAtlas::default(),
    )
    .unwrap();
    let console_id = ui.output().id("console").unwrap();
    let stats_id = ui.output().id("stats").unwrap();
    let grid_id = ui.output().id("grid").unwrap();
    let shell_id = ui.output().id("shell").unwrap();

    for theme in [Theme::light(), Theme::default()] {
        ui.set_theme(theme).unwrap();
        let scene = ui.runtime().scene();
        scene
            .with_widget_as::<eui_components::ConsoleDrawer, _>(console_id, |c| {
                assert_eq!(c.style().preferred_height, 360.0);
                assert_eq!(c.style().background, theme.palette.surface);
                assert_eq!(c.style().border, theme.palette.border);
            })
            .unwrap();
        scene
            .with_widget_as::<eui_components::StatOverlay, _>(stats_id, |s| {
                assert_eq!(s.style().width, 280.0);
                assert_eq!(s.style().border, theme.palette.accent);
                assert_eq!(s.style().background, theme.palette.elevated);
            })
            .unwrap();
        scene
            .with_widget_as::<eui_components::WorkbenchViewGrid, _>(grid_id, |g| {
                assert_eq!(g.style().splitter_size, 6.0);
                assert_eq!(g.style().tabs.tab_bar_height, 32.0);
                assert_eq!(g.style().background, theme.palette.canvas);
            })
            .unwrap();
        scene
            .with_widget_as::<eui_components::EditorWorkspaceShell, _>(shell_id, |w| {
                assert_eq!(w.style().left_width, 240.0);
                assert_eq!(w.style().chrome_background, theme.palette.elevated);
                assert_eq!(w.style().border, theme.palette.border);
            })
            .unwrap();
    }
}
