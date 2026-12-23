use std::collections::BTreeSet;

use eui::{ThemeDensity, UiValue};
use eui_winit::EuiApplication;
use math::Vec2;

use crate::{
    registry::{
        CATEGORIES, ENTRIES, PageStatus, first_ready_search_match, prev_next_ready, ready_entries,
        resolve_legacy_showcase_page,
    },
    shell::{EuiStudio, ThemeChoice, active_tab_route},
};

#[test]
fn declarative_document_builds_cleanly_and_renders_first_frame() {
    let mut studio = EuiStudio::new();
    let frame = studio.runtime_mut().update(Vec2::new(1600.0, 1000.0));
    assert!(!frame.mesh.indices.is_empty(), "1600x1000 首帧应有有效渲染几何");
    let narrow = studio.runtime_mut().update(Vec2::new(1024.0, 768.0));
    assert!(!narrow.mesh.indices.is_empty(), "1024x768 窄屏也应正常布局渲染");
    assert_eq!(studio.active_route(), "overview/components");
    assert_eq!(active_tab_route(&studio), Some("overview/components"));
}

#[test]
fn registry_has_9_categories_unique_routes_and_25_contiguous_ready_tabs() {
    assert_eq!(CATEGORIES.len(), 9, "导航应固定为 9 大分类");

    let mut routes = BTreeSet::new();
    let mut tabs = Vec::new();
    for entry in ENTRIES {
        assert!(
            routes.insert(entry.route),
            "重复路由 ID: {}",
            entry.route
        );
        match entry.status {
            PageStatus::Ready => {
                let idx = entry.tab_index.expect("Ready 页面必须拥有 tab_index");
                tabs.push(idx);
            }
            PageStatus::Planned => {
                assert!(
                    entry.tab_index.is_none(),
                    "Planned 页面不得绑定 tab_index: {}",
                    entry.route
                );
            }
        }
    }
    tabs.sort_unstable();
    assert_eq!(tabs, (0..25).collect::<Vec<_>>(), "Phase 1 + 2 应精确包含 25 个连续 Tab 页");
    assert_eq!(ready_entries().count(), 25);

    // 验证首尾 Prev/Next 链接
    let (prev0, next0) = prev_next_ready("overview/components");
    assert!(prev0.is_none());
    assert_eq!(next0.map(|e| e.route), Some("overview/design-language"));
}

#[test]
fn registry_reconciles_bidirectionally_with_eui_components_exports() {
    let expected_exports: BTreeSet<&str> = [
        "ActivityBar",
        "AlignmentStripWidget",
        "AnchorPresetPicker",
        "CanvasOverscroll",
        "CommandInput",
        "ConsoleDrawer",
        "EditToolbar",
        "EditorWorkspaceShell",
        "FloatingToolPanel",
        "ImageViewport",
        "Inspector",
        "LogView",
        "PaletteCardGrid",
        "PaletteList",
        "Plot",
        "ProjectBrowser",
        "ProjectExplorer",
        "ScopedMessageHost",
        "SideBarHost",
        "StatOverlay",
        "VariableInspector",
        "ViewNavigation",
        "ViewSwitcher",
        "ViewportTools",
        "ViewportTransformInput",
        "Workbench",
        "WorkbenchBottomBar",
        "WorkbenchTitleBar",
        "WorkbenchViewGrid",
    ]
    .into_iter()
    .collect();

    let registered_exports: BTreeSet<&str> = ENTRIES
        .iter()
        .flat_map(|entry| entry.eui_component_exports.iter().copied())
        .collect();

    let missing: Vec<_> = expected_exports.difference(&registered_exports).copied().collect();
    let extra: Vec<_> = registered_exports.difference(&expected_exports).copied().collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "eui_components 导出对账失败: missing={missing:?}, extra={extra:?}"
    );
}

#[test]
fn legacy_ui_showcase_page_env_maps_all_16_routes() {
    let cases = [
        ("overview", "overview/components"),
        ("  FOUNDATIONS ", "overview/design-language"),
        ("general", "general/button"),
        ("navigation", "navigation/tabs-segmented"),
        ("data-entry", "data-entry/text-input"),
        ("data-display", "data-display/plot"),
        ("descriptions", "data-display/descriptions"),
        ("feedback", "feedback/progress"),
        ("progress", "feedback/progress"),
        ("tooltip", "feedback/progress"),
        ("layout", "layout/dock-panel"),
        ("composites", "overview/components"),
        ("diagnostics", "overview/components"),
        ("icons", "general/icon"),
        ("vectors", "overview/components"),
        ("slot-layout", "layout/flex-grid"),
        ("formulas", "data-display/plot"),
        ("plots", "data-display/plot"),
        ("border-beam", "general/button"),
        ("BorderBeam", "general/button"),
    ];
    for (legacy, expected_route) in cases {
        let resolved = resolve_legacy_showcase_page(legacy)
            .unwrap_or_else(|| panic!("旧路由 '{legacy}' 应能成功映射"));
        assert_eq!(resolved.route, expected_route, "旧路由 '{legacy}' 映射不匹配");
    }
}

#[test]
fn search_supports_cn_en_and_aliases() {
    assert_eq!(
        first_ready_search_match("按钮").map(|e| e.route),
        Some("general/button")
    );
    assert_eq!(
        first_ready_search_match("slider").map(|e| e.route),
        Some("data-entry/slider")
    );
    assert_eq!(
        first_ready_search_match("函数绘图").map(|e| e.route),
        Some("data-display/plot")
    );
    assert_eq!(
        first_ready_search_match("toast").map(|e| e.route),
        Some("feedback/message")
    );
    assert_eq!(
        first_ready_search_match("弹窗").map(|e| e.route),
        Some("feedback/modal")
    );
}

#[test]
fn theme_and_density_switch_preserves_active_page_and_tokens() {
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("data-entry/text-input"));
    assert_eq!(studio.active_route(), "data-entry/text-input");
    assert_eq!(active_tab_route(&studio), Some("data-entry/text-input"));

    // 确认初始 Dark Token
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#15181E".into()))
    );

    // 切换至 Light + Compact，确认当前页不丢失且 Token 实时更新
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Compact));
    assert_eq!(studio.active_route(), "data-entry/text-input");
    assert_eq!(active_tab_route(&studio), Some("data-entry/text-input"));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#EDF1F6".into()))
    );
    assert_eq!(
        studio.declarative().view_model().get("tokens.metric.spacing"),
        Some(&UiValue::Text("8 px".into()))
    );
}

#[test]
fn planned_page_navigation_does_not_enter_empty_page() {
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("general/button"));
    assert!(!studio.navigate_to_route("editor-components/workbench-shell"));
    assert_eq!(studio.active_route(), "general/button");
    assert_eq!(active_tab_route(&studio), Some("general/button"));
}

#[test]
fn modal_two_way_binding_opens_and_captures_dismissed() {
    let mut studio = EuiStudio::new();
    let modal_id = studio
        .declarative()
        .output()
        .id("demo-modal-basic")
        .expect("demo-modal-basic must exist");

    let is_open = |s: &EuiStudio| {
        s.declarative()
            .runtime()
            .scene()
            .with_widget(modal_id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Modal>()
                    .map(eui::Modal::is_open)
            })
            .flatten()
            .unwrap()
    };

    assert!(!is_open(&studio));
    studio
        .declarative_mut_for_test()
        .view_model_mut()
        .insert("modal.basic.open".into(), UiValue::Bool(true));
    studio.declarative_mut_for_test().apply_bindings();
    assert!(is_open(&studio));

    let mut frame = studio.runtime_mut().update(Vec2::new(1440.0, 900.0));
    frame.actions.push(eui::UiAction {
        source: modal_id,
        kind: eui::UiActionKind::Dismissed,
        value: eui::UiActionValue::None,
        sensitive: false,
    });
    assert!(studio.declarative_mut_for_test().capture_bindings(&frame));
    assert_eq!(
        studio.declarative().view_model().get("modal.basic.open"),
        Some(&UiValue::Bool(false))
    );
}

#[test]
fn icon_gallery_size_updates_icons_dynamically() {
    let mut studio = EuiStudio::new();
    let icon0 = studio
        .declarative()
        .output()
        .id("gallery-icon-0")
        .expect("gallery-icon-0 must exist");

    let current_size = |s: &EuiStudio| {
        s.declarative()
            .runtime()
            .scene()
            .with_widget(icon0, |w| {
                w.as_any()
                    .downcast_ref::<eui::Icon>()
                    .map(eui::Icon::current_size)
            })
            .flatten()
            .unwrap()
    };

    assert!((current_size(&studio) - 20.0).abs() < 1e-3);
    assert!(studio.set_icon_gallery_size(32.0));
    assert!((current_size(&studio) - 32.0).abs() < 1e-3);
}

#[test]
fn system_theme_hook_updates_studio_when_choice_is_system() {
    let mut studio = EuiStudio::new();
    assert!(!studio.on_system_theme_changed(eui::ThemeMode::Light));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#15181E".into()))
    );

    assert!(studio.set_appearance(ThemeChoice::System, ThemeDensity::Comfortable));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#EDF1F6".into()))
    );

    assert!(studio.on_system_theme_changed(eui::ThemeMode::Dark));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#15181E".into()))
    );
}

#[test]
fn phase2_pages_are_navigable_and_interactive() {
    let mut studio = EuiStudio::new();
    let phase2_routes = [
        "general/typography",
        "general/divider",
        "layout/dock-panel",
        "layout/flex-grid",
        "layout/splitter",
        "navigation/breadcrumb",
        "navigation/tabs-segmented",
        "navigation/dropdown-menu",
        "data-entry/pickers",
        "data-display/descriptions",
        "data-display/collapse-badge",
        "feedback/drawer-popover",
    ];
    for route in phase2_routes {
        assert!(studio.navigate_to_route(route), "二期路由 {route} 应可导航");
        assert_eq!(studio.active_route(), route);
        assert_eq!(active_tab_route(&studio), Some(route));
    }
    assert!(studio.set_demo_grid_columns(3));
    assert!(studio.set_drawer_open("right", true));
    assert!(studio.set_drawer_open("right", false));
    assert!(studio.set_popconfirm_open(true));
    assert!(studio.set_popconfirm_open(false));
}
