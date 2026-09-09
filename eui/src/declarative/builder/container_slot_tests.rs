use super::*;
use crate::FontAtlas;
use crate::declarative::DeclarativeUi;
use math::Rect;

fn ui(xml: &str, css: &str) -> DeclarativeUi {
    DeclarativeUi::new_with_theme(
        xml,
        css,
        &WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        Theme::dark(),
        FontAtlas::default(),
    )
    .unwrap()
}
fn bounds(ui: &DeclarativeUi, id: WidgetId) -> Rect {
    ui.runtime()
        .scene()
        .with_widget(id, |widget| widget.bounds())
        .unwrap()
}
fn validate(xml: &str, css: &str) -> LayoutValidationReport {
    validate_layout_document(
        &UiDocument::parse(xml).unwrap(),
        &StyleSheet::parse(css).unwrap(),
        &WidgetFactoryRegistry::new(),
        &Theme::dark(),
    )
}

#[test]
fn explicit_grid_cells_share_percentage_basis_and_asymmetric_padding() {
    for tag in ["GridPanel", "UniformGridPanel"] {
        let xml = format!(
            "<{tag} padding='1 2 3 4' cell-size='100 60' gap='8 6'><Button id='child' row='1' column='1' slot-width='50%' slot-height='50%' slot-align-x='end' slot-align-y='center'/></{tag}>"
        );
        assert!(validate(&xml, "").is_valid());
        let mut ui = ui(&xml, "");
        let child = ui.output().id("child").unwrap();
        ui.runtime_mut().update(Vec2::new(400.0, 300.0));
        assert_eq!(
            bounds(&ui, child),
            Rect::from_min_max(Vec2::new(160.0, 84.0), Vec2::new(210.0, 114.0)),
            "{tag}"
        );
    }
}

#[test]
fn pure_validation_and_build_reject_unknown_grid_basis_and_wrong_slot_fields() {
    for xml in [
        "<GridPanel><Button slot-width='50%'/></GridPanel>",
        "<GridPanel><Button row='65536'/></GridPanel>",
        "<GridPanel><Button column='65536'/></GridPanel>",
        "<UniformGridPanel><Button row='65536'/></UniformGridPanel>",
        "<UniformGridPanel columns='65537'><Button/></UniformGridPanel>",
        "<UniformGridPanel><Button slot-height='50%'/></UniformGridPanel>",
        "<GridPanel cell-size='-1 20'><Button slot-width='50%'/></GridPanel>",
        "<WrapBox><Button slot-align-x='end'/></WrapBox>",
        "<WrapBox><Button slot-grow='1'/></WrapBox>",
        "<DockPanel><Center><Button slot-grow='1'/></Center></DockPanel>",
        "<DockPanel><Center slot-width='40'><Button/></Center></DockPanel>",
        "<GridPanel gap='NaN'><Button/></GridPanel>",
        "<WrapBox gap='-2'><Button/></WrapBox>",
        "<WrapBox gap='2' spacing='3'><Button/></WrapBox>",
    ] {
        assert!(!validate(xml, "").is_valid(), "validator accepted {xml}");
        assert!(
            UiDocument::parse(xml)
                .unwrap()
                .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
                .is_err(),
            "builder accepted {xml}"
        );
    }
}

#[test]
fn new_parent_theme_slots_update_atomically_and_keep_actual_parent_identity() {
    for (tag, open, close) in [
        (
            "GridPanel",
            "<GridPanel id='parent' cell-size='140 60'>",
            "</GridPanel>",
        ),
        (
            "UniformGridPanel",
            "<UniformGridPanel id='parent' cell-size='140 60'>",
            "</UniformGridPanel>",
        ),
        ("WrapBox", "<WrapBox id='parent'>", "</WrapBox>"),
        (
            "DockPanel",
            "<DockPanel id='parent'><Top size='100' min-size='0'>",
            "</Top></DockPanel>",
        ),
    ] {
        let xml = format!(
            "{open}<Button id='child' slot-width='token(metric.control-height)' slot-height='24' slot-min-width='token(metric.corner-radius)' slot-max-width='100'/>{close}"
        );
        let report = validate(&xml, "");
        assert!(report.is_valid(), "{tag}: {:?}", report.diagnostics);
        let mut ui = ui(&xml, "");
        let child = ui.output().id("child").unwrap();
        assert_eq!(ui.output().slot_parent(child), ui.output().id("parent"));
        let mut theme = ui.theme();
        theme.metrics.control_height = 80.0;
        ui.set_theme(theme).unwrap();
        ui.runtime_mut().update(Vec2::new(400.0, 300.0));
        assert_eq!(bounds(&ui, child).size(), Vec2::new(80.0, 24.0), "{tag}");
        let old = bounds(&ui, child);
        let mut bad = theme;
        bad.metrics.corner_radius = 110.0;
        assert!(ui.set_theme(bad).is_err(), "{tag}");
        assert_eq!(bounds(&ui, child), old);
        assert_eq!(
            ui.theme().metrics.corner_radius,
            theme.metrics.corner_radius
        );
        assert!(ui.output().slot_style_diagnostics().contains_key(&child));
        ui.set_theme(theme).unwrap();
        assert!(ui.output().slot_style_diagnostics().is_empty());
        assert_eq!(
            ui.output().style_source(child, "slot-width"),
            StyleSource::ThemeToken("metric.control-height".into())
        );
    }
}

#[test]
fn wrap_uses_definite_content_width_and_gap_to_form_rows() {
    let mut ui = ui(
        "<WrapBox padding='1 2 3 4' gap='8 6'><Button id='a' slot-width='50%' slot-height='20'/><Button id='b' slot-width='50%' slot-height='20'/></WrapBox>",
        "",
    );
    let a = ui.output().id("a").unwrap();
    let b = ui.output().id("b").unwrap();
    ui.runtime_mut().update(Vec2::new(206.0, 120.0));
    assert_eq!(
        bounds(&ui, a),
        Rect::from_min_max(Vec2::new(4.0, 1.0), Vec2::new(104.0, 21.0))
    );
    assert_eq!(
        bounds(&ui, b),
        Rect::from_min_max(Vec2::new(4.0, 29.0), Vec2::new(104.0, 49.0))
    );
}

#[test]
fn dock_percentage_uses_region_and_four_sided_padding_survives_themes() {
    let mut ui = ui(
        "<DockPanel id='dock' padding='1 2 3 4' splitter-size='0'><Top size='100' min-size='0'><Button id='child' slot-width='50%' slot-height='50%'/></Top><Center><Button slot-width='100%' slot-height='100%'/></Center></DockPanel>",
        "",
    );
    let child = ui.output().id("child").unwrap();
    for theme in [Theme::dark(), Theme::light()] {
        ui.set_theme(theme).unwrap();
        ui.runtime_mut().update(Vec2::new(400.0, 300.0));
        assert_eq!(
            bounds(&ui, child),
            Rect::from_min_max(Vec2::new(4.0, 1.0), Vec2::new(201.0, 51.0))
        );
    }
}

#[test]
fn legacy_dock_fraction_remains_sequential_fraction_of_remaining_space() {
    let xml = "<DockPanel padding='0' splitter-size='0'><Top size='0.5fr' min-size='0'><Button/></Top><Bottom size='0.5fr' min-size='0'><Button/></Bottom><Left size='0.5fr' min-size='0'><Button/></Left><Right size='0.5fr' min-size='0'><Button/></Right><Center><Button/></Center></DockPanel>";
    let mut output = UiDocument::parse(xml)
        .unwrap()
        .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
        .unwrap();
    let mut root = output.take_root();
    root.layout(Vec2::ZERO, Vec2::new(800.0, 600.0));
    let dock = root.as_any().downcast_ref::<DockPanel>().unwrap();
    assert_eq!(dock.content_bounds().size(), Vec2::new(200.0, 150.0));
    assert!(dock.slot(dock.top().unwrap().id()).is_none());
}

#[test]
fn metadata_only_offers_implemented_parent_slot_fields() {
    let registry = WidgetFactoryRegistry::new();
    for tag in ["GridPanel", "UniformGridPanel", "WrapBox", "DockPanel"] {
        assert_eq!(
            registry.layout_descriptor(tag).unwrap().capability,
            WidgetLayoutCapability::Slot
        );
        assert!(
            registry
                .slot_fields(tag)
                .iter()
                .any(|field| field.name == "slot-width" && field.bindable)
        );
        assert!(
            !registry
                .slot_fields(tag)
                .iter()
                .any(|field| field.name == "slot-grow")
        );
    }
    assert!(
        !registry
            .slot_fields("WrapBox")
            .iter()
            .any(|field| field.name == "slot-align-x")
    );
    for tag in ["GridPanel", "UniformGridPanel", "DockPanel"] {
        assert!(
            registry
                .slot_fields(tag)
                .iter()
                .any(|field| field.name == "slot-align-x")
        );
    }
}

#[test]
fn grid_theme_binding_reads_the_live_parent_cell_basis() {
    let mut ui = ui(
        "<GridPanel id='parent' cell-size='100 60'><Button id='child' slot-width='50%' slot-height='20' slot-margin='token(metric.spacing)'/></GridPanel>",
        "",
    );
    let parent = ui.output().id("parent").unwrap();
    let child = ui.output().id("child").unwrap();
    ui.runtime_mut().update(Vec2::new(400.0, 300.0));
    let previous = bounds(&ui, child);
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(parent, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<GridPanel>()
                .unwrap()
                .set_cell_size(None)
                .unwrap();
        });
    let theme = ui.theme();
    assert!(ui.set_theme(theme).is_err());
    assert_eq!(bounds(&ui, child), previous);
    assert!(ui.output().slot_style_diagnostics()[&child].contains("cell-size"));
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(parent, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<GridPanel>()
                .unwrap()
                .set_cell_size(Some(Vec2::new(160.0, 60.0)))
                .unwrap();
        });
    ui.set_theme(theme).unwrap();
    ui.runtime_mut().update(Vec2::new(400.0, 300.0));
    assert!(ui.output().slot_style_diagnostics().is_empty());
    assert_eq!(bounds(&ui, child).width(), 80.0);
}

#[test]
fn grid_index_limits_include_the_boundary_without_allocating_tracks() {
    assert!(
        validate(
            "<GridPanel><Button row='65535' column='65535'/></GridPanel>",
            ""
        )
        .is_valid()
    );
    assert!(
        validate(
            "<UniformGridPanel columns='65536'><Button/></UniformGridPanel>",
            ""
        )
        .is_valid()
    );
}
