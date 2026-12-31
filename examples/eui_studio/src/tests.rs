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
fn registry_has_9_categories_unique_routes_and_30_contiguous_ready_tabs() {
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
    assert_eq!(tabs, (0..43).collect::<Vec<_>>(), "应精确包含 43 个连续 Tab 页");
    assert_eq!(ready_entries().count(), 43);
    assert_eq!(ENTRIES.len(), 43);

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
        "CodeView",
        "CommandInput",
        "CommandPalette",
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
        "Timeline",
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
        ("composites", "editor-components/workbench-shell"),
        ("diagnostics", "editor-components/console-project"),
        ("icons", "general/icon"),
        ("vectors", "labs/vectors-formulas"),
        ("slot-layout", "layout/flex-grid"),
        ("formulas", "labs/vectors-formulas"),
        ("plots", "data-display/plot"),
        ("border-beam", "labs/vectors-formulas"),
        ("BorderBeam", "labs/vectors-formulas"),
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
    assert_eq!(
        first_ready_search_match("玻璃").map(|e| e.route),
        Some("labs/frame-effects")
    );
}

#[test]
fn frame_effects_lab_enforces_mutex_and_generates_declarative_xml() {
    use crate::frame_effects_lab::{EffectId, FrameEffectsState};

    let mut fx = FrameEffectsState::default();
    assert!(fx.glass.enabled);
    assert!(!fx.background_blur.enabled);

    // Enabling BackgroundBlur automatically turns off Glass and returns an explanation toast
    let toast = fx.set_enabled(EffectId::BackgroundBlur, true);
    assert!(toast.is_some());
    assert!(fx.background_blur.enabled);
    assert!(!fx.glass.enabled);

    let xml = fx.to_xml_snippet();
    assert!(xml.contains("backdrop-blur-mode="));
    assert!(!xml.contains("glass-enabled=\"true\""));

    // Navigating to labs/frame-effects renders cleanly
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("labs/frame-effects"));
    assert_eq!(active_tab_route(&studio), Some("labs/frame-effects"));
    let frame = studio.runtime_mut().update(Vec2::new(1600.0, 1000.0));
    assert!(!frame.mesh.indices.is_empty());
    assert!(
        !frame.mesh.backdrop_requests.is_empty(),
        "Frame 特效实验室首帧应包含真实的 Glass 背景快照请求"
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
        Some(&UiValue::Text("#0D1017".into()))
    );

    // 切换至 Light + Compact，确认当前页不丢失且 Token 实时更新
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Compact));
    assert_eq!(studio.active_route(), "data-entry/text-input");
    assert_eq!(active_tab_route(&studio), Some("data-entry/text-input"));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#E7EDF5".into()))
    );
    assert_eq!(
        studio.declarative().view_model().get("tokens.metric.spacing"),
        Some(&UiValue::Text("8 px".into()))
    );
}

#[test]
fn unknown_route_navigation_does_not_change_active_page() {
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("general/button"));
    assert!(!studio.navigate_to_route("nonexistent/page"));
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
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    assert!(studio.set_icon_gallery_size(32.0));
    assert!((current_size(&studio) - 32.0).abs() < 1e-3);
    assert!(studio.set_appearance(ThemeChoice::Dark, ThemeDensity::Comfortable));
    let dark_text = studio.declarative().theme().palette.text;
    let icon_color = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(icon0, |w| w.as_any().downcast_ref::<eui::Icon>().unwrap().style().color)
        .unwrap();
    assert_eq!(icon_color, dark_text, "调整尺寸后切回深色主题，图标颜色仍应刷新为深色文字色");
}

#[test]
fn system_theme_hook_updates_studio_when_choice_is_system() {
    let mut studio = EuiStudio::new();
    assert!(!studio.on_system_theme_changed(eui::ThemeMode::Light));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#0D1017".into()))
    );

    assert!(studio.set_appearance(ThemeChoice::System, ThemeDensity::Comfortable));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#E7EDF5".into()))
    );

    assert!(studio.on_system_theme_changed(eui::ThemeMode::Dark));
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.canvas"),
        Some(&UiValue::Text("#0D1017".into()))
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

#[test]
fn phase3_pages_are_navigable_and_interactive() {
    let mut studio = EuiStudio::new();
    let phase3_routes = [
        "editor-components/workbench-shell",
        "editor-components/inspector-palette",
        "editor-components/viewport-tools",
        "editor-components/console-project",
        "labs/vectors-formulas",
        "data-display/grid-tree",
        "labs/math-formula",
        "labs/border-beam",
        "labs/svg-vector",
    ];
    for route in phase3_routes {
        assert!(studio.navigate_to_route(route), "三期路由 {route} 应可导航");
        assert_eq!(studio.active_route(), route);
        assert_eq!(active_tab_route(&studio), Some(route));
    }
    assert!(studio.toggle_workbench_region("primary"));
    assert!(studio.toggle_workbench_region("panel"));
    assert!(studio.toggle_inspector_lock());
    assert!(studio.append_demo_log(eui_components::LogKind::Info, "test log"));
    assert!(studio.set_project_view_mode(eui_components::ProjectBrowserViewMode::List));
    assert!(studio.set_project_view_mode(eui_components::ProjectBrowserViewMode::Tiles));
    assert!(studio.set_lab_formula("euler"));
    assert_eq!(
        studio.declarative().view_model().get("demo.lab.formula"),
        Some(&UiValue::Text(r"e^{i\pi} + 1 = 0".into()))
    );
}

#[test]
fn icon_gallery_lists_all_builtin_categories_in_wrapbox_and_copies_path() {
    let mut studio = EuiStudio::new();
    let pack = cell_icons::builtin::pack().expect("embedded builtin icon pack");
    let total = pack.icons.len();
    assert!(total >= 200, "内置图标包应包含全部图标，实际 {total}");

    // 确认所有分类的 WrapBox 容器均存在
    for cat in ["actions", "editor", "menu", "navigation", "resources", "status", "widgets"] {
        let wrap_id = studio
            .declarative()
            .output()
            .id(&format!("icon-wrap-{cat}"))
            .unwrap_or_else(|| panic!("应存在分类 WrapBox: icon-wrap-{cat}"));
        let child_count = studio
            .declarative()
            .runtime()
            .scene()
            .with_widget(wrap_id, |w| {
                w.as_any()
                    .downcast_ref::<eui::WrapBox>()
                    .map(|wb| wb.children().len())
            })
            .flatten()
            .unwrap_or(0);
        assert!(child_count > 0, "分类 {cat} 下应有图标节点");
    }

    // 确认全部 0..total 个图标控件均已实例化
    assert!(
        studio
            .declarative()
            .output()
            .id(&format!("gallery-icon-{}", total - 1))
            .is_some()
    );

    // 导航至图标页，验证宽屏与窄屏下 WrapBox 自动换行（窄屏行数增多、高度增大）
    assert!(studio.navigate_to_route("general/icon"));
    let input = eui::UiInputFrame::default();
    let _ = EuiApplication::update(&mut studio, &input, Vec2::new(1600.0, 1000.0));
    let actions_wrap = studio
        .declarative()
        .output()
        .id("icon-wrap-actions")
        .unwrap();
    let wide_h = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(actions_wrap, |w| w.bounds().height())
        .unwrap();
    let _ = EuiApplication::update(&mut studio, &input, Vec2::new(960.0, 1000.0));
    let narrow_h = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(actions_wrap, |w| w.bounds().height())
        .unwrap();
    assert!(
        narrow_h > wide_h,
        "WrapBox 在窄屏下应自动换行并增高：wide={wide_h}, narrow={narrow_h}"
    );

    // 验证点击图标按钮拷贝完整 icon-ref path 到剪贴板
    let copy_btn = studio
        .declarative()
        .output()
        .id("copy-icon-btn-0")
        .expect("copy-icon-btn-0 must exist");
    let mut frame = studio.runtime_mut().update(Vec2::new(1440.0, 900.0));
    frame.actions.push(eui::UiAction {
        source: copy_btn,
        kind: eui::UiActionKind::Activated,
        value: eui::UiActionValue::None,
        sensitive: false,
    });
    let _ = studio.process_frame(frame, Vec2::new(1440.0, 900.0));
    let copied = studio
        .take_clipboard_text()
        .expect("点击图标按钮应将完整路径写入剪贴板");
    assert!(
        copied.starts_with("cell/"),
        "拷贝内容应为完整 icon-ref 路径，实际：{copied}"
    );
}

#[test]
fn active_nav_highlight_tracks_navigation_and_theme_switch() {
    let mut studio = EuiStudio::new();
    let overview_btn = studio
        .declarative()
        .output()
        .id("nav-btn-overview-components")
        .expect("overview nav btn must exist");
    let button_btn = studio
        .declarative()
        .output()
        .id("nav-btn-general-button")
        .expect("button nav btn must exist");

    let btn_weight = |s: &EuiStudio, id: eui::WidgetId| {
        s.declarative()
            .runtime()
            .scene()
            .with_widget(id, |w| {
                w.as_any()
                    .downcast_ref::<eui::Button>()
                    .map(|b| b.style().font_weight)
            })
            .flatten()
            .unwrap()
    };

    assert_eq!(btn_weight(&studio, overview_btn), eui::FontWeight::SEMIBOLD);
    assert_eq!(btn_weight(&studio, button_btn), eui::FontWeight::REGULAR);

    assert!(studio.navigate_to_route("general/button"));
    assert_eq!(btn_weight(&studio, overview_btn), eui::FontWeight::REGULAR);
    assert_eq!(btn_weight(&studio, button_btn), eui::FontWeight::SEMIBOLD);

    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    assert_eq!(btn_weight(&studio, button_btn), eui::FontWeight::SEMIBOLD);
    assert_eq!(
        studio.declarative().view_model().get("tokens.color.accent"),
        Some(&UiValue::Text("#2563EB".into()))
    );
    assert_eq!(
        studio.declarative().view_model().get("tokens.metric.radius"),
        Some(&UiValue::Text("8 px".into()))
    );
}

#[test]
fn sidebar_collapse_keeps_groups_open_left_aligns_and_refreshes_children_on_theme_switch() {
    let mut studio = EuiStudio::new();

    // 在浅色模式下依次访问多个分组下的按钮，确认不会在切回深色时残留浅色背景。
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    for route in [
        "general/button",
        "general/icon",
        "general/typography",
        "general/divider",
        "navigation/breadcrumb",
        "navigation/tabs-segmented",
        "navigation/dropdown-menu",
    ] {
        assert!(studio.navigate_to_route(route));
    }

    let nav_id = studio.declarative().output().id("sidebar-navigation").unwrap();
    let active_keys: Vec<String> = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(nav_id, |w| {
            w.as_any()
                .downcast_ref::<eui::Collapse>()
                .unwrap()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect()
        })
        .unwrap();
    assert!(active_keys.iter().any(|k| k == "overview"));
    assert!(active_keys.iter().any(|k| k == "general"));
    assert!(active_keys.iter().any(|k| k == "navigation"));

    // 切换回深色模式：所有曾经点击过的侧栏按钮都必须同步到深色 shell 外壳色与居左对齐。
    assert!(studio.set_appearance(ThemeChoice::Dark, ThemeDensity::Comfortable));
    let dark_surface = studio.declarative().theme().palette.shell;
    let dark_muted = studio.declarative().theme().palette.muted;
    for slug in [
        "general-button",
        "general-icon",
        "general-typography",
        "general-divider",
        "navigation-breadcrumb",
    ] {
        let btn_id = studio
            .declarative()
            .output()
            .id(&format!("nav-btn-{slug}"))
            .unwrap();
        let (bg, fg, align) = studio
            .declarative()
            .runtime()
            .scene()
            .with_widget(btn_id, |w| {
                let b = w.as_any().downcast_ref::<eui::Button>().unwrap();
                (b.style().normal.background, b.style().normal.text_color, b.text_align())
            })
            .unwrap();
        assert_eq!(bg, dark_surface, "{slug} 切回深色后背景应刷新");
        assert_eq!(fg, dark_muted, "{slug} 切回深色后文字色应刷新");
        assert_eq!(
            align,
            eui::widgets::HorizontalAlignment::Left,
            "{slug} 侧栏按钮应默认居左对齐"
        );
    }
}

#[test]
#[ignore]
fn export_visual_snapshots_for_review() {
    let out_dir = std::env::temp_dir().join("eui_studio_shots");
    std::fs::create_dir_all(&out_dir).unwrap();
    let size = Vec2::new(1440.0, 900.0);
    let mut studio = EuiStudio::new();

    let dump = |s: &mut EuiStudio, name: &str| {
        for _ in 0..4 {
            let _ = EuiApplication::update(s, &eui::UiInputFrame::default(), size);
        }
        let bg = s.declarative().theme().palette.canvas;
        let snap = s.runtime_mut().scene_mut().mesh_snapshot(size);
        let (w, h, rgba) = snap.rasterize_rgba(bg.into());
        let path = out_dir.join(format!("{name}.ppm"));
        let mut bytes = format!("P6\n{w} {h}\n255\n").into_bytes();
        bytes.reserve((w * h * 3) as usize);
        for px in rgba.chunks_exact(4) {
            bytes.extend_from_slice(&px[..3]);
        }
        std::fs::write(path, bytes).unwrap();
    };

    dump(&mut studio, "01_overview_dark");
    assert!(studio.navigate_to_route("general/button"));
    dump(&mut studio, "02_button_dark");
    assert!(studio.navigate_to_route("data-display/plot"));
    dump(&mut studio, "03_plot_dark");
    assert!(studio.navigate_to_route("data-entry/slider"));
    dump(&mut studio, "04_slider_dark");
    assert!(studio.navigate_to_route("overview/design-language"));
    dump(&mut studio, "05_design_dark");

    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    assert!(studio.navigate_to_route("overview/components"));
    dump(&mut studio, "06_overview_light");
    assert!(studio.navigate_to_route("general/button"));
    dump(&mut studio, "07_button_light");

    // 复现用户截图场景：浅色模式点选多个分组按钮后切回深色，同时停留在 tabs-segmented。
    assert!(studio.navigate_to_route("general/icon"));
    assert!(studio.navigate_to_route("navigation/breadcrumb"));
    assert!(studio.navigate_to_route("navigation/tabs-segmented"));
    assert!(studio.set_appearance(ThemeChoice::Dark, ThemeDensity::Comfortable));
    dump(&mut studio, "08_collapse_dark_after_light");
    assert!(studio.navigate_to_route("data-display/collapse-badge"));
    dump(&mut studio, "09_collapse_badge_page");
    assert!(studio.navigate_to_route("labs/frame-effects"));
    dump(&mut studio, "10_frame_effects_lab");
    assert!(studio.navigate_to_route("feedback/ux-primitives"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("11_ux_primitives_dark.png"), bg.into())
        .unwrap();
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("12_ux_primitives_light.png"), bg.into())
        .unwrap();

    // Form + RichText (Dark + Light, with validation errors triggered)
    assert!(studio.set_appearance(ThemeChoice::Dark, ThemeDensity::Comfortable));
    assert!(studio.navigate_to_route("data-display/form-richtext"));
    studio.handle_command("demo:button:form-validate");
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("13_form_richtext_dark.png"), bg.into())
        .unwrap();
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("14_form_richtext_light.png"), bg.into())
        .unwrap();

    // TreeGrid sort + ancestor-preserving filter (Dark)
    assert!(studio.set_appearance(ThemeChoice::Dark, ThemeDensity::Comfortable));
    assert!(studio.navigate_to_route("data-display/grid-tree"));
    studio.handle_command("demo:button:tg-sort-name");
    studio.handle_command("demo:button:tg-filter-glass");
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("15_treegrid_sort_filter_dark.png"), bg.into())
        .unwrap();

    // ListView + TreeView + RadioGroup (Dark)
    assert!(studio.navigate_to_route("data-display/list-tree"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("16_list_tree_dark.png"), bg.into())
        .unwrap();

    // Tooltip + Visibility + Canvas + Window + ContextMenu (Dark)
    assert!(studio.navigate_to_route("feedback/overlays-more"));
    studio.handle_command("demo:button:toggle-window");
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("17_overlays_more_dark.png"), bg.into())
        .unwrap();

    // Toolbar + SplitButton (Dark + Light)
    assert!(studio.navigate_to_route("navigation/toolbar-split-button"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("18_toolbar_split_dark.png"), bg.into())
        .unwrap();
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("19_toolbar_split_light.png"), bg.into())
        .unwrap();
}

#[test]
#[ignore = "visual review helper; run explicitly when inspecting Toolbar & SplitButton"]
fn export_toolbar_split_snapshots() {
    let out_dir = std::env::temp_dir().join("eui_studio_shots");
    std::fs::create_dir_all(&out_dir).unwrap();
    let size = Vec2::new(1600.0, 1000.0);
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("navigation/toolbar-split-button"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("18_toolbar_split_dark.png"), bg.into())
        .unwrap();

    // Also snapshot with SplitButton dropdown menu & Toolbar overflow menu opened
    if let Some(id) = studio.declarative().output().id("demo-split-primary") {
        let _ = studio.runtime_mut().scene_mut().with_widget_mut(id, |w| {
            if let Some(s) = w.as_any_mut().downcast_mut::<eui::SplitButton>() {
                s.set_open(true);
            }
        });
    }
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("18b_toolbar_split_menu_open_dark.png"), bg.into())
        .unwrap();
    if let Some(id) = studio.declarative().output().id("demo-split-primary") {
        let _ = studio.runtime_mut().scene_mut().with_widget_mut(id, |w| {
            if let Some(s) = w.as_any_mut().downcast_mut::<eui::SplitButton>() {
                s.set_open(false);
            }
        });
    }

    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
    snap.write_png(out_dir.join("19_toolbar_split_light.png"), bg.into())
        .unwrap();
}

#[test]
#[ignore = "visual review helper; run explicitly when inspecting new eui/eui_components batch"]
fn export_new_controls_snapshots() {
    let out_dir = std::env::temp_dir().join("eui_studio_shots");
    std::fs::create_dir_all(&out_dir).unwrap();
    let size = Vec2::new(1600.0, 1000.0);
    let mut studio = EuiStudio::new();

    assert!(studio.navigate_to_route("navigation/input-action-controls"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    studio
        .runtime_mut()
        .scene_mut()
        .mesh_snapshot(size)
        .write_png(out_dir.join("20_input_action_controls_dark.png"), bg.into())
        .unwrap();

    assert!(studio.navigate_to_route("editor-components/palette-timeline-code"));
    for _ in 0..4 {
        let _ = studio.runtime_mut().update(size);
    }
    let bg = studio.declarative().theme().palette.canvas;
    studio
        .runtime_mut()
        .scene_mut()
        .mesh_snapshot(size)
        .write_png(out_dir.join("21_palette_timeline_code_dark.png"), bg.into())
        .unwrap();
}

#[test]
fn floating_window_and_image_widgets_are_built_and_openable() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("feedback/overlays-more"));
    for _ in 0..2 {
        let _ = studio.runtime_mut().update(size);
    }
    let grid_id = studio
        .declarative()
        .output()
        .id("overlays-more-grid")
        .expect("overlays-more-grid must exist");
    let open_btn_id = studio
        .declarative()
        .output()
        .id("demo-open-window-btn")
        .expect("demo-open-window-btn must exist");
    let grid_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(grid_id, |w| w.bounds())
        .unwrap();
    let btn_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(open_btn_id, |w| w.bounds())
        .unwrap();
    assert!(
        btn_bounds.width() > 60.0 && btn_bounds.height() > 16.0,
        "demo-open-window-btn must have non-empty bounds: {btn_bounds:?}"
    );
    assert!(
        btn_bounds.max.y <= grid_bounds.max.y + 0.5,
        "demo-open-window-btn ({btn_bounds:?}) must not be clipped by overlays-more-grid ({grid_bounds:?})"
    );
    let win_id = studio
        .declarative()
        .output()
        .id("demo-floating-window")
        .expect("demo-floating-window must exist");
    assert!(studio.handle_command("demo:button:toggle-window"));
    let frame0 = studio.runtime_mut().update(size);
    let frame0_surfaces = frame0
        .mesh
        .surfaces
        .iter()
        .chain(
            frame0
                .overlay_mesh
                .as_ref()
                .map(|m| m.surfaces.as_slice())
                .unwrap_or(&[])
                .iter(),
        )
        .filter(|e| e.instance.rect[2] > 100.0 && e.instance.rect[3] > 60.0)
        .collect::<Vec<_>>();
    assert!(
        frame0_surfaces
            .iter()
            .all(|e| e.instance.concentric_cfg[3] >= 0.99),
        "floating window surface must be fully opaque on Frame 0 without requiring animation ticks"
    );
    let frame = studio.runtime_mut().update(size);
    let overlay_surfaces = frame
        .overlay_mesh
        .as_ref()
        .map(|m| m.surfaces.as_slice())
        .unwrap_or(&[]);
    let all_surfaces: Vec<_> = frame
        .mesh
        .surfaces
        .iter()
        .chain(overlay_surfaces.iter())
        .collect();
    assert!(
        !all_surfaces.is_empty(),
        "floating Window must emit a single-pass SDF SurfaceInstance"
    );
    let win_surface = all_surfaces.last().unwrap().instance;
    assert!(
        win_surface.shape_cfg[0] > 0.3,
        "floating Window Surface should use continuous Squircle corners: {:?}",
        win_surface.shape_cfg
    );
    assert!(
        win_surface.edge_cfg[1] > 0.5,
        "floating Window Surface should have a crisp 1px top hairline: {:?}",
        win_surface.edge_cfg
    );
    assert!(
        win_surface.shadow_offset[3] > 0.5,
        "floating Window Surface should emit 3rd-gen erf() shadow: {:?}",
        win_surface.shadow_offset
    );
    let (open, bounds) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(win_id, |w| {
            let win = w.as_any().downcast_ref::<eui::Window>().unwrap();
            (win.is_open(), eui::Widget::bounds(win))
        })
        .unwrap();
    assert!(open, "floating window should open on toggle command");
    assert!(
        bounds.width() > 100.0 && bounds.height() > 80.0,
        "floating window bounds must be non-empty: {bounds:?}"
    );
    assert!(
        bounds.max.x <= size.x && bounds.max.y <= size.y,
        "floating window must sit inside 1440x900 viewport: {bounds:?}"
    );
    // Re-opening on a narrower viewport (1024x700) must clamp demo-floating-window into view.
    assert!(studio.handle_command("demo:button:toggle-window"));
    let narrow = Vec2::new(1024.0, 700.0);
    let _ = studio.update(&Default::default(), narrow);
    assert!(studio.handle_command("demo:button:toggle-window"));
    let _ = studio.update(&Default::default(), narrow);
    let narrow_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(win_id, |w| w.bounds())
        .unwrap();
    assert!(
        narrow_bounds.max.x <= narrow.x && narrow_bounds.max.y <= narrow.y,
        "floating window ({narrow_bounds:?}) must clamp inside narrow viewport {narrow:?}"
    );
    let img_id = studio
        .declarative()
        .output()
        .id("demo-image-cover")
        .expect("demo-image-cover must exist");
    let has_img = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(img_id, |w| {
            w.as_any().downcast_ref::<eui::widgets::image::Image>().is_some()
        })
        .unwrap_or(false);
    assert!(has_img, "demo-image-cover must be an Image widget");

    // MotionTheme 联调：打开后自动唤醒弹簧帧驱动，推进若干帧后平稳收敛并自动休眠（0% 空转）
    assert!(
        studio.runtime().needs_frame(),
        "opening floating Window under Expressive/Tool motion must wake needs_frame"
    );
    let mut settled = false;
    for _ in 0..90 {
        studio.runtime_mut().advance_time(1.0 / 60.0);
        let _ = studio.runtime_mut().update(size);
        if !studio.runtime().needs_frame() {
            settled = true;
            break;
        }
    }
    assert!(settled, "floating Window Surface springs must auto-sleep after settling");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn hot_reload_from_disk_preserves_route_and_rejects_broken_xml() {
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("data-display/list-tree"));
    let ui_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ui");
    assert!(studio.try_reload_from_disk(&ui_dir).is_ok());
    assert_eq!(studio.active_route(), "data-display/list-tree");
    assert_eq!(active_tab_route(&studio), Some("data-display/list-tree"));

    // Invalid directory must fail cleanly while keeping the existing live UI intact.
    let bad_dir = std::env::temp_dir().join("eui_studio_nonexistent_ui_dir");
    assert!(studio.try_reload_from_disk(&bad_dir).is_err());
    assert_eq!(studio.active_route(), "data-display/list-tree");
    assert_eq!(active_tab_route(&studio), Some("data-display/list-tree"));
}

#[test]
fn inspect_it_picks_widget_opens_drawer_exports_json_and_builds_overlay() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    let _ = studio.runtime_mut().update(size);
    assert!(studio.navigate_to_route("data-display/list-tree"));
    for _ in 0..3 {
        let _ = studio.runtime_mut().update(size);
    }

    // 1. Enter pick mode via button command
    assert!(studio.handle_command("inspect:toggle"));
    assert!(studio.inspect_picking_for_test());

    // 2. Hit-test ListView directly by center point and select it
    let list_id = studio
        .declarative()
        .output()
        .id("demo-listview-main")
        .expect("demo-listview-main must exist");
    let center = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(list_id, |w| {
            let b = eui::Widget::bounds(w);
            Vec2::new((b.min.x + b.max.x) * 0.5, (b.min.y + b.max.y) * 0.5)
        })
        .unwrap();
    let hit = crate::inspect_tool::inspect_widget_at(
        studio.declarative().runtime().scene(),
        center,
        &[],
    )
    .expect("hit-test must locate ListView");
    assert_eq!(hit.test_id.as_deref(), Some("demo-listview-main"));
    assert_eq!(hit.type_name, "ListView");
    assert_eq!(hit.layout_support, "Slot");
    assert!(hit.to_json_pretty().contains("\"selector\": \"ListView#demo-listview-main\""));

    studio.select_inspected_widget(hit.clone());
    studio.handle_command("inspect:copy-json");
    assert!(studio
        .clipboard_pending_for_test()
        .is_some_and(|s| s.contains("ListView#demo-listview-main")));

    // 3. Overlay mesh builds non-empty geometry with highlight rect & badge pill
    let overlay = crate::inspect_tool::compose_inspect_overlay(
        None,
        studio.font_atlas_for_test(),
        size,
        &hit,
        true,
    );
    assert!(!overlay.indices.is_empty());
    assert!(!overlay.glyphs.is_empty());

    // 4. Close inspector cleanly
    assert!(studio.handle_command("inspect:close"));
    assert!(!studio.inspect_picking_for_test());
    assert!(studio.inspect_selected_for_test().is_none());
}

#[test]
fn popover_and_popconfirm_anchor_near_triggers_and_close_on_navigation_or_escape() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("feedback/drawer-popover"));
    for _ in 0..3 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }

    let trigger_pop = studio
        .declarative()
        .output()
        .id("demo-popover-trigger")
        .expect("demo-popover-trigger must exist");
    let popover_id = studio
        .declarative()
        .output()
        .id("demo-popover")
        .expect("demo-popover must exist");
    let trigger_pc = studio
        .declarative()
        .output()
        .id("demo-popconfirm-trigger")
        .expect("demo-popconfirm-trigger must exist");
    let popconfirm_id = studio
        .declarative()
        .output()
        .id("demo-popconfirm")
        .expect("demo-popconfirm must exist");

    // 1. 打开 Popover：应锚定在触发按钮附近，而非左上角 (0, 0)
    assert!(studio.handle_command("overlay:toggle:popover"));
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    let (pop_vis, pop_bounds, pop_anchor) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(popover_id, |w| {
            let p = w.as_any().downcast_ref::<eui::Popover>().unwrap();
            (p.is_visible(), eui::Widget::bounds(p), p.anchor_rect())
        })
        .unwrap();
    let trigger_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(trigger_pop, |w| eui::Widget::bounds(w))
        .unwrap();
    assert!(pop_vis, "Popover 应处于展开态");
    assert!(pop_anchor.is_some(), "Popover 应绑定触发按钮锚点矩形");
    assert!(
        pop_bounds.min.x > 100.0 && pop_bounds.min.y > 50.0,
        "Popover 不应停留在左上角，实际 bounds={pop_bounds:?}, trigger={trigger_bounds:?}"
    );
    assert!(
        pop_bounds.max.x <= size.x && pop_bounds.max.y <= size.y,
        "Popover 应限制在窗口边界内：{pop_bounds:?}"
    );

    // 2. 打开 Popconfirm：应互斥关闭旧 Popover，并锚定在 Popconfirm 触发按钮附近
    assert!(studio.handle_command("overlay:open:popconfirm"));
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    let pop_vis_after = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(popover_id, |w| {
            w.as_any().downcast_ref::<eui::Popover>().unwrap().is_visible()
        })
        .unwrap();
    let (pc_vis, pc_bounds, pc_anchor) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(popconfirm_id, |w| {
            let pc = w.as_any().downcast_ref::<eui::Popconfirm>().unwrap();
            (pc.is_visible(), eui::Widget::bounds(pc), pc.anchor_rect())
        })
        .unwrap();
    let _ = trigger_pc;
    assert!(!pop_vis_after, "打开 Popconfirm 时应关闭互斥的 Popover");
    assert!(pc_vis, "Popconfirm 应处于展开态");
    assert!(pc_anchor.is_some(), "Popconfirm 应绑定触发按钮锚点矩形");
    assert!(
        pc_bounds.min.x > 100.0 && pc_bounds.min.y > 50.0,
        "Popconfirm 不应停留在左上角，实际 bounds={pc_bounds:?}"
    );

    // 3. 路由切换应自动关闭旧浮层
    assert!(studio.navigate_to_route("general/button"));
    let pc_vis_after_nav = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(popconfirm_id, |w| {
            w.as_any().downcast_ref::<eui::Popconfirm>().unwrap().is_visible()
        })
        .unwrap();
    assert!(!pc_vis_after_nav, "路由切换后 Popconfirm 必须自动关闭");

    // 4. 回到页面打开 Popover 后按 Escape 应关闭 Popover
    assert!(studio.navigate_to_route("feedback/drawer-popover"));
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    assert!(studio.handle_command("overlay:toggle:popover"));
    let mut collector = input::UiInputCollector::default();
    collector.key_input(input::UiInputKey::Escape, true, false);
    let ui_frame = collector.next_frame_with_delta(None, 0.0);
    studio.process_ui_input(&ui_frame);
    let pop_vis_after_esc = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(popover_id, |w| {
            w.as_any().downcast_ref::<eui::Popover>().unwrap().is_visible()
        })
        .unwrap();
    assert!(!pop_vis_after_esc, "按 Escape 应关闭已展开的 Popover");
}

#[test]
fn dark_theme_primary_button_and_popconfirm_use_high_contrast_light_text() {
    let studio = EuiStudio::new();
    let palette = studio.declarative().theme().palette;
    assert_eq!(
        palette.on_accent,
        math::Color32::from_rgb(0xff, 0xff, 0xff),
        "深色主题强调色前景色应为纯白高对比度"
    );
    assert_eq!(
        palette.accent,
        math::Color32::from_rgb(0x25, 0x63, 0xeb),
        "深色主题强调色应满足 WCAG AA >= 4.5 对比度"
    );

    let btn_id = studio
        .declarative()
        .output()
        .id("demo-loading-btn")
        .expect("demo-loading-btn must exist");
    let fg = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(btn_id, |w| {
            w.as_any()
                .downcast_ref::<eui::Button>()
                .unwrap()
                .style()
                .normal
                .text_color
        })
        .unwrap();
    assert_eq!(fg, palette.on_accent, "深色主题主按钮文字应读取 palette.on_accent");
}

#[test]
fn button_loading_demo_can_reset_explicitly_and_on_route_change() {
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("general/button"));
    let btn_id = studio
        .declarative()
        .output()
        .id("demo-loading-btn")
        .expect("demo-loading-btn must exist");
    let is_loading = |s: &EuiStudio| {
        s.declarative()
            .runtime()
            .scene()
            .with_widget(btn_id, |w| {
                w.as_any().downcast_ref::<eui::Button>().unwrap().is_loading()
            })
            .unwrap()
    };

    assert!(!is_loading(&studio));
    assert!(studio.handle_command("demo:button:toggle-loading"));
    assert!(is_loading(&studio));

    // 通过专用重置按钮复位
    assert!(studio.handle_command("demo:button:reset-loading"));
    assert!(!is_loading(&studio));
    assert_eq!(
        studio.declarative().view_model().get("demo.button.loading_text"),
        Some(&UiValue::Text("加载状态：空闲".into()))
    );

    // 再次进入加载态后切到其他页面，应自动复位
    assert!(studio.handle_command("demo:button:toggle-loading"));
    assert!(is_loading(&studio));
    assert!(studio.navigate_to_route("overview/components"));
    assert!(!is_loading(&studio), "离开 Button 页时应自动复位加载态");
}

#[test]
fn cmd_k_shortcut_focuses_search_without_inserting_k_into_query() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);

    studio
        .declarative_mut_for_test()
        .view_model_mut()
        .insert("search.query".into(), UiValue::Text("Slider".into()));
    studio.declarative_mut_for_test().apply_bindings();

    let mut collector = input::UiInputCollector::default();
    collector.modifiers_input(input::UiModifiers {
        command: true,
        ..Default::default()
    });
    collector.key_input(input::UiInputKey::Character("k".into()), true, false);
    let ui_frame = collector.next_frame_with_delta(None, 0.0);
    studio.process_ui_input(&ui_frame);
    let frame = EuiApplication::update(&mut studio, &ui_frame, size);
    let _ = studio.process_frame(frame, size);

    let search_id = studio
        .declarative()
        .output()
        .id("global-search")
        .expect("global-search must exist");
    assert_eq!(
        studio.declarative().runtime().scene().focused_widget(),
        Some(search_id),
        "⌘K 应聚焦全局搜索框"
    );
    let text = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(search_id, |w| {
            w.as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text()
                .to_owned()
        })
        .unwrap();
    assert_eq!(text, "Slider", "⌘K 不得把字母 k 写入搜索框");
}

#[test]
fn modal_close_button_is_right_aligned_away_from_title() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.handle_command("modal:open:basic"));
    studio.declarative_mut_for_test().apply_bindings();
    for _ in 0..3 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }

    let title_id = studio
        .declarative()
        .output()
        .id("demo-modal-basic-title")
        .expect("demo-modal-basic-title must exist");
    let close_id = studio
        .declarative()
        .output()
        .id("demo-modal-basic-close")
        .expect("demo-modal-basic-close must exist");
    let title_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(title_id, |w| eui::Widget::bounds(w))
        .unwrap();
    let close_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(close_id, |w| eui::Widget::bounds(w))
        .unwrap();
    assert!(
        close_bounds.min.x > title_bounds.max.x + 40.0,
        "关闭按钮应右对齐远离标题：title={title_bounds:?}, close={close_bounds:?}"
    );
}

#[test]
fn sidebar_long_title_fits_inside_sidebar_with_right_padding() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("feedback/overlays-more"));
    let mut collector = input::UiInputCollector::default();
    for _ in 0..4 {
        let tick = collector.next_frame_with_delta(None, 0.25);
        let _ = EuiApplication::update(&mut studio, &tick, size);
    }

    let btn_id = studio
        .declarative()
        .output()
        .id("nav-btn-feedback-overlays-more")
        .expect("nav-btn-feedback-overlays-more must exist");
    let (bounds, pad_x) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(btn_id, |w| {
            let b = w.as_any().downcast_ref::<eui::Button>().unwrap();
            (eui::Widget::bounds(b), b.style().padding.x)
        })
        .unwrap();
    assert!(pad_x >= 14.0, "侧栏长标题按钮应保留足够左右留白，实际 pad_x={pad_x}");
    assert!(
        bounds.width() > 100.0 && bounds.width() <= 264.0,
        "侧栏按钮宽度应在侧栏容器范围内：{bounds:?}"
    );
}

#[test]
fn viewport_tools_page_shows_checkerboard_guides_and_live_hud_status() {
    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("editor-components/viewport-tools"));
    for _ in 0..3 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }

    let vp_id = studio
        .declarative()
        .output()
        .id("demo-image-viewport")
        .expect("demo-image-viewport must exist");
    let (checkerboard, has_bg, guide_count) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(vp_id, |w| {
            let vp = w
                .as_any()
                .downcast_ref::<eui_components::ImageViewport>()
                .unwrap();
            (vp.checkerboard(), vp.background().is_some(), vp.guides().len())
        })
        .unwrap();
    assert!(checkerboard, "空视口应启用棋盘格底纹");
    assert!(has_bg, "空视口应配置主题背景回退");
    assert!(guide_count >= 4, "空视口应显示三分线/中心参考引导线");
    let vt_id = studio
        .declarative()
        .output()
        .id("demo-viewport-tools")
        .expect("demo-viewport-tools must exist");
    let (vt_bounds, vt_err) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(vt_id, |w| {
            let vt = w
                .as_any()
                .downcast_ref::<eui_components::ViewportTools>()
                .unwrap();
            (eui::Widget::bounds(vt), vt.last_layout_error().cloned())
        })
        .unwrap();
    let vp_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(vp_id, |w| eui::Widget::bounds(w))
        .unwrap();
    let hud_id = studio
        .declarative()
        .output()
        .id("demo-viewport-empty-hud")
        .expect("demo-viewport-empty-hud must exist");
    let hud_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(hud_id, |w| eui::Widget::bounds(w))
        .unwrap();
    assert!(
        vt_err.is_none(),
        "ViewportTools 不应有布局错误：{vt_err:?}"
    );
    assert!(
        vt_bounds.width() > 300.0 && vt_bounds.height() >= 300.0,
        "ViewportTools 应有可见非零宽高：vt={vt_bounds:?}, vp={vp_bounds:?}, hud={hud_bounds:?}"
    );
    assert!(
        vp_bounds.width() > 300.0 && vp_bounds.height() >= 300.0,
        "ImageViewport 应填满视口区域：vp={vp_bounds:?}"
    );
    assert!(
        hud_bounds.width() > 100.0 && hud_bounds.height() > 40.0,
        "空场景说明 HUD 应有可见非零尺寸：hud={hud_bounds:?}"
    );

    assert!(studio.handle_command("demo:vp:rotate"));
    assert!(studio.handle_command("demo:vp:render"));
    assert_eq!(
        studio.declarative().view_model().get("demo.viewport.hud_status"),
        Some(&UiValue::Text("当前工具：旋转 Gizmo (E) · 已渲染 1 帧".into()))
    );
}

#[test]
fn tooltip_follows_dark_and_light_themes_in_studio() {
    let mut studio = EuiStudio::new();
    let tip_id = studio
        .declarative()
        .output()
        .id("demo-tooltip-top")
        .expect("demo-tooltip-top must exist");

    let dark_palette = studio.declarative().theme().palette;
    let dark_style = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(tip_id, |w| {
            *w.as_any().downcast_ref::<eui::Tooltip>().unwrap().style()
        })
        .unwrap();
    assert_eq!(dark_style.background, dark_palette.surface);
    assert_eq!(dark_style.text_color, dark_palette.text);
    assert_eq!(dark_style.border_color, Some(dark_palette.border));

    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Comfortable));
    let light_palette = studio.declarative().theme().palette;
    let light_style = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(tip_id, |w| {
            *w.as_any().downcast_ref::<eui::Tooltip>().unwrap().style()
        })
        .unwrap();
    assert_eq!(light_style.background, light_palette.surface);
    assert_eq!(light_style.text_color, light_palette.text);
    assert_eq!(light_style.border_color, Some(light_palette.border));
    assert_ne!(dark_style.background, light_style.background);
    assert_ne!(dark_style.text_color, light_style.text_color);
}

#[test]
#[ignore]
fn export_tooltip_visual_snapshots() {
    let out_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/selftest_shots");
    std::fs::create_dir_all(&out_dir).unwrap();
    let size = Vec2::new(1440.0, 900.0);
    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("feedback/overlays-more"));

    let open_ids = ["demo-tooltip-top", "demo-tooltip-bottom", "demo-tooltip-multiline"];
    for id_name in open_ids {
        let wid = studio.declarative().output().id(id_name).unwrap();
        let _ = studio
            .declarative_mut_for_test()
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(wid, |w| {
                let tip = w.as_any_mut().downcast_mut::<eui::Tooltip>().unwrap();
                tip.set_open(true);
            });
    }

    for (choice, filename) in [
        (ThemeChoice::Dark, "tooltip_dark.png"),
        (ThemeChoice::Light, "tooltip_light.png"),
    ] {
        let _ = studio.set_appearance(choice, ThemeDensity::Comfortable);
        for _ in 0..4 {
            let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
        }
        let bg = studio.declarative().theme().palette.canvas;
        let snap = studio.runtime_mut().scene_mut().mesh_snapshot(size);
        snap.write_png(out_dir.join(filename), bg.into()).unwrap();
    }
}

#[test]
fn wireframe_toggle_button_precedes_inspect_and_toggles_overlay_debug_mode() {
    use eui_winit::UiDebugMode;

    let mut studio = EuiStudio::new();
    let _ = studio.runtime_mut().update(Vec2::new(1600.0, 1000.0));

    let wire_id = studio
        .declarative()
        .output()
        .id("wireframe-toggle-btn")
        .expect("wireframe-toggle-btn must exist");
    let inspect_id = studio
        .declarative()
        .output()
        .id("inspect-toggle-btn")
        .expect("inspect-toggle-btn must exist");

    let wire_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(wire_id, |w| w.bounds())
        .unwrap();
    let inspect_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(inspect_id, |w| w.bounds())
        .unwrap();
    assert!(
        wire_bounds.max.x <= inspect_bounds.min.x + 0.5,
        "网格渲染按钮应位于检查按钮左侧: wire={wire_bounds:?}, inspect={inspect_bounds:?}"
    );

    assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
    assert!(studio.handle_command("debug:wireframe-toggle"));
    assert_eq!(studio.ui_debug_mode(), UiDebugMode::Overlay);

    let palette = studio.declarative().theme().palette;
    let active_bg = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(wire_id, |w| {
            w.as_any().downcast_ref::<eui::Button>().unwrap().style().normal.background
        })
        .unwrap();
    assert_eq!(active_bg, palette.accent);

    assert!(studio.handle_command("debug:wireframe-toggle"));
    assert_eq!(studio.ui_debug_mode(), UiDebugMode::Normal);
    let inactive_bg = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(wire_id, |w| {
            w.as_any().downcast_ref::<eui::Button>().unwrap().style().normal.background
        })
        .unwrap();
    assert_eq!(inactive_bg, [0u8, 0, 0, 0].into());
}

#[test]
fn motion_selector_sits_next_to_theme_hot_switches_and_syncs_system_reduced_motion() {
    use crate::shell::MotionChoice;

    let mut studio = EuiStudio::new();
    let _ = studio.runtime_mut().update(Vec2::new(1600.0, 1000.0));

    let theme_id = studio
        .declarative()
        .output()
        .id("theme-selector")
        .expect("theme-selector must exist");
    let motion_id = studio
        .declarative()
        .output()
        .id("motion-selector")
        .expect("motion-selector must exist");
    let density_id = studio
        .declarative()
        .output()
        .id("density-selector")
        .expect("density-selector must exist");

    let bounds = |id| {
        studio
            .declarative()
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap()
    };
    let theme_b = bounds(theme_id);
    let motion_b = bounds(motion_id);
    let density_b = bounds(density_id);
    assert!(
        theme_b.max.x <= motion_b.min.x + 1.0 && motion_b.max.x <= density_b.min.x + 1.0,
        "motion-selector 应位于 theme-selector 与 density-selector 之间: theme={theme_b:?}, motion={motion_b:?}, density={density_b:?}"
    );
    assert!(motion_b.width() >= 150.0 && motion_b.height() >= 30.0);

    // 跟随系统模式下响应 macOS 减弱动态效果
    assert_eq!(studio.motion_choice(), MotionChoice::FollowSystem);
    let _ = EuiApplication::on_system_reduced_motion_changed(&mut studio, false);
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Tool);
    assert!(EuiApplication::on_system_reduced_motion_changed(&mut studio, true));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Reduced);
    assert!(EuiApplication::on_system_reduced_motion_changed(&mut studio, false));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Tool);

    // 显式切到「弹簧」立即热生效，且切换主题/密度或系统减弱动态均不覆盖
    assert!(studio.set_motion_choice(MotionChoice::Expressive));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Expressive);
    assert!(studio.set_appearance(ThemeChoice::Light, ThemeDensity::Compact));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Expressive);
    assert!(!EuiApplication::on_system_reduced_motion_changed(&mut studio, true));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Expressive);

    // 显式切到「减弱」立即热生效
    assert!(studio.set_motion_choice(MotionChoice::Reduced));
    assert_eq!(studio.declarative().theme().motion.preset, eui::MotionPreset::Reduced);
}

#[test]
fn surface_lab_route_and_controls_work() {
    use crate::surface_lab::{StudioSurfaceStage, SurfaceLabBackground, SurfaceLabState};

    let mut studio = EuiStudio::new();
    assert!(
        studio.navigate_to_route("labs/surface"),
        "labs/surface must be registered and navigable"
    );

    let stage_id = studio
        .declarative()
        .output()
        .id("studio-surface-stage")
        .expect("studio-surface-stage widget must exist");
    let has_stage = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(stage_id, |w| {
            w.as_any().downcast_ref::<StudioSurfaceStage>().is_some()
        })
        .unwrap_or(false);
    assert!(has_stage, "studio-surface-stage must downcast to StudioSurfaceStage");

    // Verify all 5 scientific backgrounds and preset/export helpers
    let mut state = SurfaceLabState::default();
    assert_eq!(SurfaceLabBackground::ALL.len(), 5);
    for bg in SurfaceLabBackground::ALL {
        state.background = bg;
        state.sync_ambient_color();
        assert_eq!(state.style.shadow.ambient_rgb, bg.ambient_shadow_rgb());
    }
    assert!(state.apply_preset("warm_paper"));
    assert_eq!(state.background, SurfaceLabBackground::WarmPaper);
    assert!(state.apply_preset("neon_focus"));
    assert_eq!(state.background, SurfaceLabBackground::SoftAurora);
    assert!(state.to_rust_snippet().contains("SurfaceStyle"));
    assert!(state.to_json_string().contains("\"radii\""));
}

#[test]
fn surface_lab_three_tier_showcase_gallery_xml_sugar_and_telemetry_work() {
    use crate::surface_lab::StudioSurfaceStage;
    use eui::declarative::{DeclarativeUi, UiDocument, WidgetFactoryRegistry};
    use eui_winit::{EuiApplication, HostFrameStats};
    use math::Vec2;

    let mut studio = EuiStudio::new();
    assert!(studio.navigate_to_route("labs/surface"));
    let size = Vec2::new(1440.0, 900.0);

    // 1) Live XML declarative sugar cards inside surface.eui.xml must exist and lay out with non-zero bounds
    let _ = studio.runtime_mut().update(size);
    let frame = studio.runtime_mut().update(size);
    for sugar_id in ["surface-sugar-card-a", "surface-sugar-card-b"] {
        let id = studio
            .declarative()
            .output()
            .id(sugar_id)
            .unwrap_or_else(|| panic!("{sugar_id} must exist in surface.eui.xml"));
        let bounds = studio
            .declarative()
            .runtime()
            .scene()
            .with_widget(id, |w| w.bounds())
            .unwrap();
        assert!(
            bounds.width() > 100.0 && bounds.height() > 24.0,
            "{sugar_id} must have valid non-zero layout bounds, got {bounds:?}"
        );
    }
    // Default Obsidian Hero view must stay 0%-idle (no always-on BorderBeam redraws).
    assert!(
        frame.mesh.border_beams.is_empty(),
        "default Obsidian Hero view must emit 0 BorderBeams so idle GPU sleep stays at 0%"
    );

    // 2) Switch to BorderBeam preset -> stage requests continuous frame & copy-xml produces valid parseable XML
    assert!(studio.handle_command("demo:surface:preset:border_beam"));
    let stage_id = studio.declarative().output().id("studio-surface-stage").unwrap();
    let needs_frame = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(stage_id, |w| w.widget_policy().needs_frame)
        .unwrap();
    assert!(needs_frame, "BorderBeam preset must mark stage needs_frame = true");

    assert!(studio.handle_command("demo:surface:copy-xml"));
    let xml_snippet = studio
        .take_clipboard_text()
        .expect("copy-xml must populate clipboard text");
    assert!(xml_snippet.contains("<Column") && xml_snippet.contains("border-beam("));
    let _parsed_doc = UiDocument::parse(&xml_snippet)
        .unwrap_or_else(|e| panic!("exported XML snippet must parse cleanly: {e}"));
    DeclarativeUi::new(
        &xml_snippet,
        "",
        &WidgetFactoryRegistry::new(),
        std::collections::BTreeMap::new(),
        math::Color32::from_rgb(16, 20, 28),
        eui::FontAtlas::default(),
    )
    .unwrap_or_else(|e| panic!("exported XML snippet must build cleanly: {e}"));

    // 3) Soft UI Convex & Inset presets encode SoftUiDualShadow into SurfaceInstance
    assert!(studio.handle_command("demo:surface:preset:soft_inset"));
    let frame_soft = studio.runtime_mut().update(size);
    let has_inset_soft_ui = frame_soft
        .mesh
        .surfaces
        .iter()
        .any(|s| s.instance.surface_fx[3] > 0.1 && s.instance.focus_ring_geom[2] > 0.1);
    assert!(
        has_inset_soft_ui,
        "soft_inset preset must emit a SurfaceInstance with negative depth (inset SoftUiDualShadow)"
    );

    // 4) Switch to 2x3 Gallery mode -> emits >= 6 SurfaceInstances, BorderBeams, and coalesced O(1) BackdropGroup
    assert!(studio.handle_command("demo:surface:mode:gallery"));
    let frame_gallery = studio.runtime_mut().update(size);
    assert!(
        frame_gallery.mesh.surfaces.len() >= 6,
        "2x3 Gallery must emit at least 6 SurfaceInstances, got {}",
        frame_gallery.mesh.surfaces.len()
    );
    assert!(
        !frame_gallery.mesh.border_beams.is_empty(),
        "Gallery card #6 must emit a live BorderBeam"
    );
    // Verify Class B sibling cards in Gallery emit backdrop effect params
    assert!(
        !frame_gallery.mesh.effect_params.is_empty(),
        "Gallery Class B cards must emit backdrop effect_params"
    );

    // 5) observe_host_frame feeds live Early-Z telemetry into ViewModel and Stage
    let mut stats = HostFrameStats::default();
    stats.cpu_frame_ms = 4.2;
    stats.ui.early_z.total_orders = 128;
    stats.ui.early_z.opaque_quad_count = 14;
    stats.ui.early_z.transparent_index_count = 360;
    stats.ui.early_z.surface_count = 8;
    stats.ui.early_z.border_beam_count = 2;
    stats.ui.early_z.fully_clipped_opaque_quads = 3;
    stats.ui.early_z.gpu_early_z_active = false;
    studio.observe_host_frame(stats);
    let pass_val = studio
        .declarative()
        .view_model()
        .get("demo.surface.telemetry_pass")
        .cloned();
    assert_eq!(
        pass_val,
        Some(eui::UiValue::Text("SEG · P1:14 · P2:120△".to_owned()))
    );
    stats.ui.early_z.gpu_early_z_active = true;
    studio.observe_host_frame(stats);
    let pass_val_gpu = studio
        .declarative()
        .view_model()
        .get("demo.surface.telemetry_pass")
        .cloned();
    assert_eq!(
        pass_val_gpu,
        Some(eui::UiValue::Text("GPU · P1:14 · P2:120△".to_owned()))
    );
    let stage_ok = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(stage_id, |w| {
            w.as_any().downcast_ref::<StudioSurfaceStage>().is_some()
        })
        .unwrap();
    assert!(stage_ok);
}

#[test]
fn surface_lab_switches_do_not_bounce_back_and_dependent_sliders_activate_tiers() {
    use crate::surface_lab::{SurfaceBackdropMode, SurfaceLabState};
    use std::collections::BTreeMap;

    let mut state = SurfaceLabState::default();
    let mut vm: BTreeMap<String, eui::UiValue> = BTreeMap::new();
    state.push_to_view_model(&mut vm);

    // 1) Turning shadow_en off must stay off even while stale shadow_key_op is still 85.0 in vm.
    assert!(state.shadow_enabled);
    assert!(state.style.shadow.strength > 0.5);
    vm.insert("demo.surface.shadow_en".into(), eui::UiValue::Bool(false));
    assert!(state.pull_from_view_model(&vm));
    assert!(!state.shadow_enabled, "shadow_en must remain false after toggling off");
    assert_eq!(state.style.shadow.strength, 0.0);

    // 2) Turning shadow_ambient_tint off must stay off even while stale shadow_tint_mix > 0 in vm.
    state.push_to_view_model(&mut vm);
    assert!(state.ambient_tint_enabled);
    vm.insert(
        "demo.surface.shadow_ambient_tint".into(),
        eui::UiValue::Bool(false),
    );
    assert!(state.pull_from_view_model(&vm));
    assert!(
        !state.ambient_tint_enabled,
        "shadow_ambient_tint must remain false after toggling off"
    );
    assert_eq!(state.style.shadow.ambient_tint_mix, 0.0);

    // 3) Turning lock_radii on from asymmetric radii must lock all 4 corners to r_tl without bouncing.
    state.apply_preset("asymmetric");
    assert!(!state.lock_radii);
    assert_ne!(state.style.radii.tl, state.style.radii.tr);
    let expected_tl = state.style.radii.tl;
    state.push_to_view_model(&mut vm);
    vm.insert("demo.surface.lock_radii".into(), eui::UiValue::Bool(true));
    assert!(state.pull_from_view_model(&vm));
    assert!(state.lock_radii);
    assert_eq!(state.style.radii.tl, expected_tl);
    assert_eq!(state.style.radii.tr, expected_tl);
    assert_eq!(state.style.radii.br, expected_tl);
    assert_eq!(state.style.radii.bl, expected_tl);

    // 4) Dragging dependent sliders activates their tier and stroke_w supports up to 16px.
    state = SurfaceLabState::default();
    state.push_to_view_model(&mut vm);
    vm.insert("demo.surface.soft_ui_depth".into(), eui::UiValue::Number(110.0));
    vm.insert("demo.surface.glass_refract".into(), eui::UiValue::Number(74.0));
    vm.insert("demo.surface.beam_speed".into(), eui::UiValue::Number(60.0));
    vm.insert("demo.surface.stroke_w".into(), eui::UiValue::Number(12.5));
    assert!(state.pull_from_view_model(&vm));
    assert!(state.soft_ui_enabled);
    assert!((state.soft_ui_depth - 1.10).abs() < 1e-4);
    assert_eq!(state.backdrop_mode, SurfaceBackdropMode::GlassRefraction);
    assert!((state.glass_refraction - 0.74).abs() < 1e-4);
    assert!(state.border_beam_enabled);
    assert!((state.border_beam_speed - 0.60).abs() < 1e-4);
    assert!((state.style.stroke.width - 12.5).abs() < 1e-4);
}

#[test]
fn inspect_tool_picks_surface_in_hero_and_gallery_modes() {
    use crate::surface_lab::{StudioSurfaceStage, SurfaceLabState, SurfaceStageMode};
    use eui::Widget;

    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("labs/surface"));
    let _ = studio.runtime_mut().update(size);
    let _ = studio.runtime_mut().update(size);

    let stage_id = studio
        .declarative()
        .output()
        .id("studio-surface-stage")
        .expect("studio-surface-stage must exist");

    // 1) Hero mode: picking the center of the Hero card hits `Surface` (not `StudioSurfaceStage`)
    let (stage_bounds, hero_bounds, hero_id) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(stage_id, |w| {
            let stage = w
                .as_any()
                .downcast_ref::<StudioSurfaceStage>()
                .expect("must downcast to StudioSurfaceStage");
            (w.bounds(), stage.surface().bounds(), stage.surface().id())
        })
        .unwrap();
    let hero_center = Vec2::new(
        (hero_bounds.min.x + hero_bounds.max.x) * 0.5,
        (hero_bounds.min.y + hero_bounds.max.y) * 0.5,
    );
    let hit = crate::inspect_tool::inspect_widget_at(
        studio.declarative().runtime().scene(),
        hero_center,
        &[],
    )
    .expect("inspect_widget_at must hit Hero Surface");
    assert_eq!(hit.id, hero_id);
    assert_eq!(hit.type_name, "Surface");
    assert_eq!(hit.bounds, hero_bounds);
    assert_eq!(hit.role.as_deref(), Some("Group"));
    assert!(
        hit.label
            .as_deref()
            .is_some_and(|l| l.contains("Obsidian Precision")),
        "Hero Surface label must reflect active preset, got {:?}",
        hit.label
    );
    assert_eq!(
        hit.ancestors.last().map(String::as_str),
        Some("StudioSurfaceStage#studio-surface-stage")
    );

    // 2) Stage empty background outside Hero card still hits `StudioSurfaceStage`
    let bg_point = Vec2::new(stage_bounds.min.x + 12.0, stage_bounds.min.y + 12.0);
    let bg_hit = crate::inspect_tool::inspect_widget_at(
        studio.declarative().runtime().scene(),
        bg_point,
        &[],
    )
    .expect("inspect_widget_at must hit stage background");
    assert_eq!(bg_hit.id, stage_id);
    assert_eq!(bg_hit.type_name, "StudioSurfaceStage");

    // 3) Gallery mode: picking a gallery card hits that card's `Surface`
    let mut gallery_state = SurfaceLabState::default();
    gallery_state.stage_mode = SurfaceStageMode::Gallery;
    studio
        .runtime_mut()
        .scene_mut()
        .with_widget_mut(stage_id, |w| {
            let stage = w
                .as_any_mut()
                .downcast_mut::<StudioSurfaceStage>()
                .expect("must downcast mut to StudioSurfaceStage");
            stage.set_state(gallery_state);
        });
    let _ = studio.runtime_mut().update(size);

    let (card_bounds, card_id) = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(stage_id, |w| {
            let stage = w
                .as_any()
                .downcast_ref::<StudioSurfaceStage>()
                .expect("must downcast to StudioSurfaceStage");
            let card = &stage.gallery_surfaces()[0];
            (card.bounds(), card.id())
        })
        .unwrap();
    let card_center = Vec2::new(
        (card_bounds.min.x + card_bounds.max.x) * 0.5,
        (card_bounds.min.y + card_bounds.max.y) * 0.5,
    );
    let gallery_hit = crate::inspect_tool::inspect_widget_at(
        studio.declarative().runtime().scene(),
        card_center,
        &[],
    )
    .expect("inspect_widget_at must hit Gallery Surface card");
    assert_eq!(gallery_hit.id, card_id);
    assert_eq!(gallery_hit.type_name, "Surface");
    assert_eq!(gallery_hit.bounds, card_bounds);
    assert_eq!(gallery_hit.role.as_deref(), Some("Group"));
}

#[test]
fn anchor_picker_and_alignment_strip_sync_controlled_value_and_slider_input_fits_card() {
    use eui_components::{
        AlignmentChoice, AlignmentStripWidget, AnchorPresetPicker, AnchorPresetPickerWidget,
    };
    use eui_winit::EuiApplication;

    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    let viewport = math::Rect::from_min_max(Vec2::ZERO, size);
    let mut input_state = input::UiInputCollector::default();
    let mut click = |studio: &mut EuiStudio, pt: Vec2| {
        input_state.pointer_moved(pt);
        input_state.primary_pressed();
        let down = input_state.next_frame_with_delta(Some(pt), 0.0);
        let frame = EuiApplication::update(studio, &down, size);
        let _ = EuiApplication::process_frame(studio, frame, size);
        input_state.primary_released();
        let up = input_state.next_frame_with_delta(Some(pt), 0.0);
        let frame = EuiApplication::update(studio, &up, size);
        let _ = EuiApplication::process_frame(studio, frame, size);
    };

    // 1) AnchorPresetPicker & AlignmentStrip controlled selection sync
    assert!(studio.navigate_to_route("editor-components/inspector-palette"));
    for _ in 0..2 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }

    let anchor_id = studio
        .declarative()
        .output()
        .id("demo-anchor-picker")
        .expect("demo-anchor-picker must exist");
    let anchor_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(anchor_id, |w| eui::Widget::bounds(w))
        .unwrap();
    let anchor_center = Vec2::new(
        (anchor_bounds.min.x + anchor_bounds.max.x) * 0.5,
        (anchor_bounds.min.y + anchor_bounds.max.y) * 0.5,
    );
    click(&mut studio, anchor_center);
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);

    // Use the widget's real overlay popup bounds and locate the "居中" cell
    let _ = viewport;
    let popup = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(anchor_id, |w| {
            w.as_overlay()
                .and_then(|o| o.overlay_descriptor())
                .map(|d| d.bounds)
        })
        .flatten()
        .expect("AnchorPresetPicker overlay popup must be open");
    let mut center_pt = None;
    for r in 0..4 {
        for c in 0..3 {
            let pt = Vec2::new(
                popup.min.x + popup.width() * ((c as f32 + 0.5) / 3.0),
                popup.min.y + popup.height() * ((r as f32 + 0.5) / 4.0),
            );
            if AnchorPresetPicker::hit(popup, pt) == Some("居中") {
                center_pt = Some(pt);
            }
        }
    }
    let cell_pt = center_pt.expect("popup must contain 居中 cell");
    click(&mut studio, cell_pt);

    let synced_val = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(anchor_id, |w| {
            w.as_any()
                .downcast_ref::<AnchorPresetPickerWidget>()
                .unwrap()
                .value()
                .to_owned()
        })
        .unwrap();
    assert_eq!(
        synced_val, "居中",
        "AnchorPresetPicker must sync its displayed value"
    );
    assert_eq!(
        studio.declarative().view_model().get("demo.anchor.readout"),
        Some(&eui::UiValue::Text("当前对齐/锚点选择：居中".into()))
    );

    // Also verify AlignmentStrip horizontal controlled sync (click "End" segment)
    let align_h_id = studio
        .declarative()
        .output()
        .id("demo-align-h")
        .expect("demo-align-h must exist");
    let align_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(align_h_id, |w| eui::Widget::bounds(w))
        .unwrap();
    let end_pt = Vec2::new(
        align_bounds.min.x + align_bounds.width() * 0.625,
        (align_bounds.min.y + align_bounds.max.y) * 0.5,
    );
    click(&mut studio, end_pt);

    let synced_align = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(align_h_id, |w| {
            w.as_any()
                .downcast_ref::<AlignmentStripWidget>()
                .unwrap()
                .selected()
        })
        .unwrap();
    assert_eq!(
        synced_align,
        Some(AlignmentChoice::End),
        "AlignmentStrip must sync its controlled selection"
    );

    // 2) Slider page InputNumber must stay compact and never overflow its card
    assert!(studio.navigate_to_route("data-entry/slider"));
    for _ in 0..2 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }
    let input_id = studio
        .declarative()
        .output()
        .id("demo-slider-input")
        .expect("demo-slider-input must exist");
    let input_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(input_id, |w| eui::Widget::bounds(w))
        .unwrap();
    assert!(
        input_bounds.width() <= 96.0 && input_bounds.width() >= 60.0,
        "Slider synced InputNumber should be compact (~92px), got {input_bounds:?}"
    );
}

#[test]
fn dropdown_menu_item_hover_advances_highlight_motion_and_repaints() {
    use eui_winit::EuiApplication;

    let mut studio = EuiStudio::new();
    let size = Vec2::new(1440.0, 900.0);
    assert!(studio.navigate_to_route("navigation/dropdown-menu"));
    for _ in 0..2 {
        let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);
    }

    let dd_id = studio
        .declarative()
        .output()
        .id("demo-dropdown-click")
        .expect("demo-dropdown-click must exist");
    let trigger_bounds = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(dd_id, |w| w.bounds())
        .unwrap();
    let trigger_center = Vec2::new(
        (trigger_bounds.min.x + trigger_bounds.max.x) * 0.5,
        (trigger_bounds.min.y + trigger_bounds.max.y) * 0.5,
    );

    let mut collector = input::UiInputCollector::default();
    collector.pointer_moved(trigger_center);
    collector.primary_pressed();
    let _ = EuiApplication::update(&mut studio, &collector.next_frame_with_delta(Some(trigger_center), 0.0), size);
    collector.primary_released();
    let _ = EuiApplication::update(&mut studio, &collector.next_frame_with_delta(Some(trigger_center), 0.0), size);
    let _ = EuiApplication::update(&mut studio, &eui::UiInputFrame::default(), size);

    let popup = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(dd_id, |w| {
            w.as_overlay()
                .and_then(|o| o.overlay_descriptor())
                .map(|d| d.bounds)
        })
        .flatten()
        .expect("Dropdown popup must be open");
    let first_item_pt = Vec2::new(popup.min.x + popup.width() * 0.5, popup.min.y + 22.0);
    collector.pointer_moved(first_item_pt);
    let _ = EuiApplication::update(
        &mut studio,
        &collector.next_frame_with_delta(Some(first_item_pt), 0.016),
        size,
    );
    let needs_frame = studio
        .declarative()
        .runtime()
        .scene()
        .with_widget(dd_id, |w| w.widget_policy().needs_frame)
        .unwrap();
    assert!(
        needs_frame,
        "Dropdown must request animation frames while menu item hover highlight transitions"
    );

    // Advance frames so hover motion reaches full highlight and settles
    let mut moved_mesh = false;
    for _ in 0..20 {
        let out = EuiApplication::update(
            &mut studio,
            &collector.next_frame_with_delta(Some(first_item_pt), 0.02),
            size,
        );
        moved_mesh |= out.mesh_changed;
    }
    assert!(moved_mesh, "Dropdown hover highlight animation must repaint mesh");
}
