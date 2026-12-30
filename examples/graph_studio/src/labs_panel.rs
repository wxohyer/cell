//! Workbench Labs Sidebar (`Collapse` groups) & Bottom Telemetry/Preset Panel builder.
//!
//! Organizes all `graph_studio` interactive controls into 4 retained `eui::CollapseItem` groups
//! inside a `Workbench` `PrimarySideBar` (`ScrollView`):
//! 1. **测试与场景 (`Scenes & Quick Tests`)**: all scene pages & quick test buttons bundled cleanly.
//! 2. **外观 (`Appearance`)**: sub-tabs for Node/Wire, dedicated Flow/Orb, and Muted vs Classic Grid.
//! 3. **交互 (`Interaction`)**: camera rubber-band/spring physics, Tablet 4-Piece Kit, and `PinFieldFeedback`.
//! 4. **压测与性能 (`Stress & Perf`)**: 6 node-count tiers (`200..=10,000`), 8 A/B optimization toggles,
//!    and unified `StudioPreset` JSON export/import.

use cell_graphics::paint_image::ExternalImageId;
use eui::widgets::ScrollView;
use eui::{
    Button, Checkbox, Collapse, CollapseItem, CollapseSize, HBox, Label, Slider, TabPage, TabView,
    UiScene, VBox, Widget, WidgetId,
};
use eui_components::{
    SideBarHost, Workbench, WorkbenchChrome, WorkbenchLayoutState, WorkbenchRegion,
};
use graph_canvas::{
    GridStyleTokens, InteractionTokens, NodeStyleTokens, PerfToggleConfig, WireQualityConfig,
    WireStyleTokens,
};

use crate::canvas_widget::StudioCanvasWidget;

/// Complete widget ID registry for the `Workbench` shell, `Labs` `Collapse` groups, and `Panel`.
pub struct StudioWorkbenchWidgets {
    pub workbench_id: WidgetId,
    pub canvas_widget_id: WidgetId,
    pub collapse_id: WidgetId,

    // --- Group 0: 测试与场景 (Scenes & Quick Tests) ---
    pub btn_page_wire_lab: WidgetId,
    pub btn_page_theme: WidgetId,
    pub btn_page_blueprint: WidgetId,
    pub btn_page_shader: WidgetId,
    pub btn_page_geometry: WidgetId,
    pub btn_page_text_zoom: WidgetId,
    pub btn_toggle_theme: WidgetId,
    pub btn_cycle_grid: WidgetId,
    pub btn_cycle_quality: WidgetId,
    pub btn_cycle_text_track: WidgetId,
    pub btn_toggle_tablet: WidgetId,
    pub btn_toggle_error: WidgetId,
    pub btn_test_bounce: WidgetId,
    pub btn_reset_view: WidgetId,
    pub btn_toggle_panel: WidgetId,

    // --- Group 1: 外观 (Appearance) ---
    // Tab 1A: Node & Wire
    pub sld_node_radius: WidgetId,
    pub sld_node_squircle: WidgetId,
    pub sld_node_shadow: WidgetId,
    pub sld_node_border: WidgetId,
    pub sld_node_highlight: WidgetId,
    pub btn_node_header_style: WidgetId,
    pub sld_wire_base_w: WidgetId,
    pub sld_wire_scale: WidgetId,
    pub sld_wire_exec_mult: WidgetId,
    pub sld_wire_tension: WidgetId,
    pub sld_wire_feather: WidgetId,
    pub sld_wire_flatness: WidgetId,
    pub sld_wire_max_depth: WidgetId,
    pub chk_wire_obb: WidgetId,
    pub chk_wire_dual_depth: WidgetId,
    pub lbl_wire_readout: WidgetId,
    // Tab 1B: Flow / Orb (独立子页)
    pub chk_orb_enabled: WidgetId,
    pub sld_orb_radius: WidgetId,
    pub sld_orb_tail: WidgetId,
    pub sld_orb_speed: WidgetId,
    pub sld_orb_glow: WidgetId,
    pub chk_orb_split_appearance: WidgetId,
    pub lbl_orb_readout: WidgetId,
    // Tab 1C: Background Grid (弱化网格 & 原版对照)
    pub btn_grid_muted_vs_classic: WidgetId,
    pub btn_grid_pattern_in_tab: WidgetId,
    pub sld_grid_minor: WidgetId,
    pub sld_grid_major: WidgetId,
    pub chk_grid_axes: WidgetId,
    pub sld_grid_axis_alpha: WidgetId,
    pub sld_grid_vignette: WidgetId,
    pub sld_grid_spacing: WidgetId,
    pub sld_grid_subdiv: WidgetId,
    pub sld_grid_lod_span: WidgetId,
    pub lbl_grid_readout: WidgetId,

    // --- Group 2: 交互 (Interaction) ---
    pub sld_cam_padding: WidgetId,
    pub sld_cam_stiffness: WidgetId,
    pub sld_cam_overscroll: WidgetId,
    pub sld_cam_omega: WidgetId,
    pub chk_cam_stretch: WidgetId,
    pub sld_cam_stretch_max: WidgetId,
    pub chk_trackpad_momentum: WidgetId,
    pub chk_edge_auto_pan: WidgetId,
    pub chk_marquee_select: WidgetId,
    pub chk_tablet_mode: WidgetId,
    pub chk_tablet_tap: WidgetId,
    pub chk_tablet_picker: WidgetId,
    pub sld_tablet_reticle: WidgetId,
    pub sld_tablet_snap: WidgetId,
    pub chk_field_attract: WidgetId,
    pub sld_field_data_r: WidgetId,
    pub sld_field_exec_r: WidgetId,
    pub sld_field_pull: WidgetId,
    pub sld_field_color_mix: WidgetId,
    pub chk_field_repel: WidgetId,
    pub sld_field_repel_r: WidgetId,
    pub sld_field_brush_limit: WidgetId,
    pub sld_field_pressure: WidgetId,
    pub btn_select_all: WidgetId,
    pub btn_clear_selection: WidgetId,
    pub chk_dim_unselected: WidgetId,
    pub lbl_interaction_readout: WidgetId,

    // --- Group 3: 压测与性能 (Stress & Perf) ---
    pub btn_stress_n200: WidgetId,
    pub btn_stress_n500: WidgetId,
    pub btn_stress_n1000: WidgetId,
    pub btn_stress_n2000: WidgetId,
    pub btn_stress_n5000: WidgetId,
    pub btn_stress_n10000: WidgetId,
    pub btn_cycle_density: WidgetId,
    // 8 A/B optimization toggles
    pub chk_perf_culling: WidgetId,
    pub chk_perf_early_z: WidgetId,
    pub chk_perf_orb_split: WidgetId,
    pub chk_perf_adaptive: WidgetId,
    pub chk_perf_incremental: WidgetId,
    pub chk_perf_text_fade: WidgetId,
    pub btn_perf_text_track: WidgetId,
    pub sld_perf_lod_zoom: WidgetId,
    pub lbl_perf_readout: WidgetId,
    // Preset JSON Import / Export
    pub btn_preset_export: WidgetId,
    pub btn_preset_import: WidgetId,
    pub btn_preset_dark: WidgetId,
    pub btn_preset_light: WidgetId,
    pub lbl_preset_status: WidgetId,

    // --- Bottom Panel Readouts ---
    pub lbl_panel_telemetry: WidgetId,
    pub lbl_panel_preset_json: WidgetId,
}

fn add_btn(row: &mut HBox, title: &str) -> WidgetId {
    let b = Button::new(title);
    let id = b.id();
    row.push(b);
    id
}

fn add_chk(col: &mut VBox, title: &str, checked: bool) -> WidgetId {
    let mut c = Checkbox::new(title);
    c.set_checked(checked);
    let id = c.id();
    col.push(c);
    id
}

fn add_slider_row(col: &mut VBox, title: &str, min: f32, max: f32, value: f32) -> WidgetId {
    let mut row = HBox::new();
    row.set_spacing(6.0);
    row.push(Label::new(title));
    let mut sld = Slider::new(min, max);
    sld.set_value(value);
    let id = sld.id();
    row.push(sld);
    col.push(row);
    id
}

impl StudioWorkbenchWidgets {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        canvas_image_id: ExternalImageId,
        node_style: &NodeStyleTokens,
        wire_style: &WireStyleTokens,
        wire_quality: &WireQualityConfig,
        grid_style: &GridStyleTokens,
        interaction: &InteractionTokens,
        perf: &PerfToggleConfig,
    ) -> (Self, Workbench) {
        // ============================================================
        // Group 0: 测试与场景 (Scenes & Quick Tests — all test buttons!)
        // ============================================================
        let mut g0 = VBox::new();
        g0.set_spacing(6.0);
        g0.push(Label::new("场景页 (Scenes):"));

        let mut sc_r1 = HBox::new();
        sc_r1.set_spacing(4.0);
        let btn_page_wire_lab = add_btn(&mut sc_r1, "Wire Lab");
        let btn_page_theme = add_btn(&mut sc_r1, "Theme");
        let btn_page_text_zoom = add_btn(&mut sc_r1, "Text Lab");
        g0.push(sc_r1);

        let mut sc_r2 = HBox::new();
        sc_r2.set_spacing(4.0);
        let btn_page_blueprint = add_btn(&mut sc_r2, "Blueprint");
        let btn_page_shader = add_btn(&mut sc_r2, "Shader");
        let btn_page_geometry = add_btn(&mut sc_r2, "Geometry");
        g0.push(sc_r2);

        g0.push(Label::new("快捷测试按钮 (Quick Tests):"));

        let mut qt_r1 = HBox::new();
        qt_r1.set_spacing(4.0);
        let btn_toggle_theme = add_btn(&mut qt_r1, "Light/Dark");
        let btn_cycle_grid = add_btn(&mut qt_r1, "Grid");
        let btn_cycle_quality = add_btn(&mut qt_r1, "Quality");
        g0.push(qt_r1);

        let mut qt_r2 = HBox::new();
        qt_r2.set_spacing(4.0);
        let btn_cycle_text_track = add_btn(&mut qt_r2, "Text");
        let btn_toggle_tablet = add_btn(&mut qt_r2, "Tablet:OFF");
        let btn_toggle_error = add_btn(&mut qt_r2, "Error");
        g0.push(qt_r2);

        let mut qt_r3 = HBox::new();
        qt_r3.set_spacing(4.0);
        let btn_test_bounce = add_btn(&mut qt_r3, "Bounce");
        let btn_reset_view = add_btn(&mut qt_r3, "Reset");
        let btn_toggle_panel = add_btn(&mut qt_r3, "Panel");
        g0.push(qt_r3);

        // ============================================================
        // Group 1: 外观 (Appearance) — Sub-tabs: Node/Wire | Flow/Orb | Grid
        // ============================================================
        let mut app_tabs = TabView::new();

        // Tab 1A: Node & Wire
        let mut tab_nw = VBox::new();
        tab_nw.set_spacing(5.0);
        tab_nw.push(Label::new("节点壳体 (96B Surface):"));
        let sld_node_radius = add_slider_row(&mut tab_nw, "圆角", 0.0, 24.0, node_style.corner_radius_px);
        let sld_node_squircle = add_slider_row(&mut tab_nw, "曲率", 0.0, 1.0, node_style.squircle_curvature);
        let sld_node_shadow = add_slider_row(&mut tab_nw, "阴影", 0.0, 2.5, node_style.shadow_depth);
        let sld_node_border = add_slider_row(&mut tab_nw, "边框", 0.5, 4.0, node_style.border_width_px);
        let sld_node_highlight = add_slider_row(&mut tab_nw, "高光", 0.0, 1.0, node_style.inner_highlight);
        let mut hdr_row = HBox::new();
        hdr_row.set_spacing(6.0);
        let btn_node_header_style = add_btn(&mut hdr_row, "标题栏: 色条 (ColorBar)");
        tab_nw.push(hdr_row);

        tab_nw.push(Label::new("连线 (OBB sdSegment):"));
        let sld_wire_base_w = add_slider_row(&mut tab_nw, "基础宽", 0.8, 4.0, wire_style.base_half_width_px);
        let sld_wire_scale = add_slider_row(&mut tab_nw, "宽倍率", 0.5, 2.5, wire_style.width_scale);
        let sld_wire_exec_mult = add_slider_row(&mut tab_nw, "Exec倍", 1.0, 2.5, wire_style.exec_width_multiplier);
        let sld_wire_tension = add_slider_row(&mut tab_nw, "张力", 0.15, 1.0, wire_style.curve_tension);
        let sld_wire_feather = add_slider_row(&mut tab_nw, "羽化σ", 0.3, 3.5, wire_style.feather_sigma_px);
        let sld_wire_flatness = add_slider_row(&mut tab_nw, "误差px", 0.25, 3.5, wire_quality.flatness_tol_px);
        let sld_wire_max_depth = add_slider_row(&mut tab_nw, "深度", 1.0, 8.0, f32::from(wire_quality.max_depth));
        let chk_wire_obb = add_chk(&mut tab_nw, "OBB 线框透视 (Wireframe)", wire_style.show_obb_wireframe);
        let chk_wire_dual_depth = add_chk(
            &mut tab_nw,
            "双阶段深度去重 (vs 单Pass混合)",
            wire_style.use_dual_stage_depth_dedup,
        );
        let lbl_wire = Label::new(Self::format_wire_readout(wire_style, wire_quality));
        let lbl_wire_readout = lbl_wire.id();
        tab_nw.push(lbl_wire);
        app_tabs.push_page(TabPage::new("节点/线", tab_nw));

        // Tab 1B: Dedicated Flow / Orb sub-tab (流光与光球独立子页)
        let mut tab_orb = VBox::new();
        tab_orb.set_spacing(6.0);
        tab_orb.push(Label::new("流光 / 光球参数 (Teardrop Orb):"));
        let chk_orb_enabled = add_chk(&mut tab_orb, "启用脉冲光球 (Orb Enabled)", wire_style.orb_enabled);
        let sld_orb_radius = add_slider_row(&mut tab_orb, "半径px", 1.0, 28.0, wire_style.orb_radius_px);
        let sld_orb_tail = add_slider_row(&mut tab_orb, "拖尾", 0.02, 0.85, wire_style.orb_tail_length);
        let sld_orb_speed = add_slider_row(&mut tab_orb, "流速", 0.0, 4.0, wire_style.orb_speed_scale);
        let sld_orb_glow = add_slider_row(&mut tab_orb, "光强", 0.0, 2.5, wire_style.orb_glow_intensity);
        let chk_orb_split_appearance = add_chk(
            &mut tab_orb,
            "芯线/光球分层解耦 (Orb Split)",
            wire_quality.orb_layer_split,
        );
        let lbl_orb = Label::new(Self::format_orb_readout(wire_style));
        let lbl_orb_readout = lbl_orb.id();
        tab_orb.push(lbl_orb);
        app_tabs.push_page(TabPage::new("光球", tab_orb));

        // Tab 1C: Background Grid (弱化网格 & 原版对比)
        let mut tab_grid = VBox::new();
        tab_grid.set_spacing(5.0);
        tab_grid.push(Label::new("背景网格 (默认弱化低干扰):"));
        let mut gr_btns = HBox::new();
        gr_btns.set_spacing(4.0);
        let btn_grid_muted_vs_classic = add_btn(&mut gr_btns, "对比原版高对比网格");
        let btn_grid_pattern_in_tab = add_btn(&mut gr_btns, "样式:Dots");
        tab_grid.push(gr_btns);
        let sld_grid_minor = add_slider_row(&mut tab_grid, "次透明", 0.0, 0.6, grid_style.minor_opacity);
        let sld_grid_major = add_slider_row(&mut tab_grid, "主透明", 0.0, 0.9, grid_style.major_opacity);
        let chk_grid_axes = add_chk(&mut tab_grid, "显示原点坐标轴 (0,0)", grid_style.show_origin_axes);
        let sld_grid_axis_alpha = add_slider_row(&mut tab_grid, "轴透明", 0.0, 0.6, grid_style.axis_opacity);
        let sld_grid_vignette = add_slider_row(&mut tab_grid, "边缘暗角", 0.0, 0.4, grid_style.vignette_strength);
        let sld_grid_spacing = add_slider_row(&mut tab_grid, "基础间距", 12.0, 64.0, grid_style.base_spacing);
        let sld_grid_subdiv = add_slider_row(&mut tab_grid, "主次细分", 2.0, 10.0, grid_style.major_subdivisions);
        let sld_grid_lod_span = add_slider_row(&mut tab_grid, "跨档平滑", 0.5, 2.0, grid_style.lod_crossfade_span);
        let lbl_grid = Label::new(Self::format_grid_readout(grid_style));
        let lbl_grid_readout = lbl_grid.id();
        tab_grid.push(lbl_grid);
        app_tabs.push_page(TabPage::new("网格", tab_grid));

        // ============================================================
        // Group 2: 交互 (Interaction)
        // ============================================================
        let mut g2 = VBox::new();
        g2.set_spacing(5.0);
        g2.push(Label::new("画布阻尼与弹簧回弹:"));
        let sld_cam_padding = add_slider_row(&mut g2, "边界留白", 60.0, 480.0, interaction.camera.content_padding_world);
        let sld_cam_stiffness = add_slider_row(&mut g2, "阻尼刚度", 32.0, 220.0, interaction.camera.rubber_band_stiffness_px);
        let sld_cam_overscroll = add_slider_row(&mut g2, "越界上限", 40.0, 260.0, interaction.camera.max_overscroll_px);
        let sld_cam_omega = add_slider_row(&mut g2, "回弹ω", 6.0, 32.0, interaction.camera.bounce_spring_omega);
        let chk_cam_stretch = add_chk(&mut g2, "越界微缩放 (±1.8%)", interaction.camera.micro_stretch_enabled);
        let sld_cam_stretch_max = add_slider_row(&mut g2, "微缩幅", 0.0, 0.04, interaction.camera.micro_stretch_max);
        let chk_trackpad_momentum = add_chk(&mut g2, "触控板惯性 ScrollPhase", interaction.trackpad_momentum_enabled);
        let chk_edge_auto_pan = add_chk(&mut g2, "拖节点边缘自动平移", interaction.edge_auto_pan_enabled);
        let chk_marquee_select = add_chk(&mut g2, "Shift+拖 框选 (Marquee)", interaction.marquee_select_enabled);

        g2.push(Label::new("平板防遮挡四件套:"));
        let chk_tablet_mode = add_chk(&mut g2, "启用平板防遮挡模式", false);
        let chk_tablet_tap = add_chk(&mut g2, "Tap-to-Connect 点选连线", interaction.touch.tap_to_connect_enabled);
        let chk_tablet_picker = add_chk(&mut g2, "拖到节点弹出端口列表", interaction.touch.node_body_port_picker_enabled);
        let sld_tablet_reticle = add_slider_row(&mut g2, "准星偏移", 20.0, 100.0, interaction.touch.reticle_offset_px);
        let sld_tablet_snap = add_slider_row(&mut g2, "磁吸半径", 18.0, 72.0, interaction.touch.magnetic_snap_radius_px);

        g2.push(Label::new("端口距离场微交互 (PinField):"));
        let chk_field_attract = add_chk(&mut g2, "兼容端口磁吸融合", interaction.pin_field.attraction_enabled);
        let sld_field_data_r = add_slider_row(&mut g2, "数据半径", 6.0, 40.0, interaction.pin_field.data_attract_radius_world);
        let sld_field_exec_r = add_slider_row(&mut g2, "流半径", 16.0, 80.0, interaction.pin_field.exec_attract_radius_world);
        let sld_field_pull = add_slider_row(&mut g2, "磁吸力度", 0.0, 1.0, interaction.pin_field.data_magnetic_pull);
        let sld_field_color_mix = add_slider_row(&mut g2, "目标混色", 0.0, 1.0, interaction.pin_field.target_color_mix);
        let chk_field_repel = add_chk(&mut g2, "不兼容端口排斥警告", interaction.pin_field.repulsion_enabled);
        let sld_field_repel_r = add_slider_row(&mut g2, "排斥半径", 6.0, 48.0, interaction.pin_field.repulsion_range_world);
        let sld_field_brush_limit = add_slider_row(&mut g2, "弹开上限", 2.0, 30.0, interaction.pin_field.brush_limit_world);
        let sld_field_pressure = add_slider_row(&mut g2, "排斥压力", 0.0, 1.0, interaction.pin_field.pressure);

        g2.push(Label::new("选择与显示状态:"));
        let mut sel_row = HBox::new();
        sel_row.set_spacing(4.0);
        let btn_select_all = add_btn(&mut sel_row, "全选可见");
        let btn_clear_selection = add_btn(&mut sel_row, "清除选择");
        g2.push(sel_row);
        let chk_dim_unselected = add_chk(&mut g2, "压暗未选中项 (Dimmed)", false);
        let lbl_inter = Label::new(Self::format_interaction_readout(interaction));
        let lbl_interaction_readout = lbl_inter.id();
        g2.push(lbl_inter);

        // ============================================================
        // Group 3: 压测与性能 (Stress & Perf) — 6 Node Tiers + 8 A/B Toggles + Preset JSON
        // ============================================================
        let mut g3 = VBox::new();
        g3.set_spacing(5.0);
        g3.push(Label::new("节点规模压测档位 (Nodes):"));
        let mut st_r1 = HBox::new();
        st_r1.set_spacing(4.0);
        let btn_stress_n200 = add_btn(&mut st_r1, "200n");
        let btn_stress_n500 = add_btn(&mut st_r1, "500n");
        let btn_stress_n1000 = add_btn(&mut st_r1, "1k n");
        g3.push(st_r1);

        let mut st_r2 = HBox::new();
        st_r2.set_spacing(4.0);
        let btn_stress_n2000 = add_btn(&mut st_r2, "2k n");
        let btn_stress_n5000 = add_btn(&mut st_r2, "5k n");
        let btn_stress_n10000 = add_btn(&mut st_r2, "10k n");
        g3.push(st_r2);

        let mut den_row = HBox::new();
        den_row.set_spacing(4.0);
        let btn_cycle_density = add_btn(&mut den_row, "连线密度: 2.5x");
        g3.push(den_row);

        g3.push(Label::new("8 项 A/B 性能优化开关:"));
        let chk_perf_culling = add_chk(&mut g3, "1. 视口 AABB 剔除", perf.viewport_culling);
        let chk_perf_early_z = add_chk(&mut g3, "2. Early-Z 深度预通道", perf.early_z_enabled);
        let chk_perf_orb_split = add_chk(&mut g3, "3. 芯线/光球分层解耦", perf.orb_layer_split);
        let chk_perf_adaptive = add_chk(&mut g3, "4. 自适应细分 (vs 固定段数)", perf.adaptive_subdivision);
        let chk_perf_incremental = add_chk(&mut g3, "5. 增量脏上传 k/N (vs 全量)", perf.incremental_dirty_upload);
        let chk_perf_text_fade = add_chk(&mut g3, "6. 文字 <8-9px LOD 淡出", perf.text_lod_fade_enabled);
        let mut tt_row = HBox::new();
        tt_row.set_spacing(4.0);
        let btn_perf_text_track = add_btn(&mut tt_row, "7. 文字轨: MSDF");
        g3.push(tt_row);
        let sld_perf_lod_zoom = add_slider_row(&mut g3, "8. 控件LOD", 0.15, 1.20, perf.lod_widget_min_zoom);
        let lbl_perf = Label::new(Self::format_perf_readout(perf));
        let lbl_perf_readout = lbl_perf.id();
        g3.push(lbl_perf);

        g3.push(Label::new("预设 JSON 导入 / 导出 (StudioPreset):"));
        let mut pr_r1 = HBox::new();
        pr_r1.set_spacing(4.0);
        let btn_preset_export = add_btn(&mut pr_r1, "导出 JSON");
        let btn_preset_import = add_btn(&mut pr_r1, "导入 JSON");
        g3.push(pr_r1);
        let mut pr_r2 = HBox::new();
        pr_r2.set_spacing(4.0);
        let btn_preset_dark = add_btn(&mut pr_r2, "默认暗色");
        let btn_preset_light = add_btn(&mut pr_r2, "默认亮色");
        g3.push(pr_r2);
        let lbl_pstat = Label::new("Preset: Default Dark (Muted Grid)");
        let lbl_preset_status = lbl_pstat.id();
        g3.push(lbl_pstat);

        // ============================================================
        // Assemble 4 Collapse groups inside ScrollView -> PrimarySideBar
        // ============================================================
        let mut collapse = Collapse::new();
        collapse.set_accordion(false);
        collapse.set_size(CollapseSize::Small);
        collapse.set_bordered(true);
        let collapse_id = collapse.id();
        let _ = collapse.add_item(
            CollapseItem::new("tests_scenes", "测试与场景 · Scenes & Tests", g0).with_expanded(true),
        );
        let _ = collapse.add_item(
            CollapseItem::new("appearance", "外观 · Appearance", app_tabs).with_expanded(true),
        );
        let _ = collapse.add_item(
            CollapseItem::new("interaction", "交互 · Interaction", g2).with_expanded(false),
        );
        let _ = collapse.add_item(
            CollapseItem::new("stress_perf", "压测与性能 · Stress & Perf", g3).with_expanded(false),
        );

        let mut labs_scroll = ScrollView::with_content(Box::new(collapse));
        labs_scroll.set_allow_horizontal_scroll(false);

        let mut primary_host = SideBarHost::new();
        primary_host.add_page("labs", "Labs", Box::new(labs_scroll));

        // ============================================================
        // Center Editor: Dedicated StudioCanvasWidget (guaranteed full remaining rect!)
        // ============================================================
        let canvas_widget = StudioCanvasWidget::new(canvas_image_id);
        let canvas_widget_id = canvas_widget.id();

        // ============================================================
        // Bottom Panel: Detailed Telemetry + Preset JSON Viewer
        // ============================================================
        let mut panel_tele = VBox::new();
        panel_tele.set_spacing(6.0);
        let lbl_pt = Label::new("Telemetry initializing...");
        let lbl_panel_telemetry = lbl_pt.id();
        panel_tele.push(lbl_pt);

        let mut panel_json = VBox::new();
        panel_json.set_spacing(6.0);
        let lbl_pj = Label::new("Click '导出 JSON' in Stress & Perf to inspect live StudioPreset JSON.");
        let lbl_panel_preset_json = lbl_pj.id();
        panel_json.push(lbl_pj);
        let json_scroll = ScrollView::with_content(Box::new(panel_json));

        let mut bottom_panel = SideBarHost::new();
        bottom_panel.add_page("telemetry", "Telemetry", Box::new(panel_tele));
        bottom_panel.add_page("preset", "Preset JSON", Box::new(json_scroll));
        bottom_panel.set_active_key("telemetry");

        let secondary_host = SideBarHost::new();

        // ============================================================
        // Assemble Workbench Shell
        // ============================================================
        let mut workbench = Workbench::new(
            Box::new(primary_host),
            Box::new(canvas_widget),
            Box::new(secondary_host),
            Box::new(bottom_panel),
        )
        .with_chrome(WorkbenchChrome {
            application_name: "Graph Studio".into(),
            command_center_text: "Graph Studio Workbench".into(),
            status_left: "Graph Studio ready · Muted Grid · Early-Z ON".into(),
            status_right: "graph_canvas".into(),
        });

        let mut layout = WorkbenchLayoutState::default();
        layout.title_bar_visible = false;
        layout.activity_bar_visible = false;
        layout.primary_side_bar_visible = true;
        layout.primary_side_bar_size = 340.0;
        layout.secondary_side_bar_visible = false;
        layout.panel_visible = false;
        layout.panel_size = 180.0;
        layout.status_bar_visible = true;
        workbench.restore(&layout);
        workbench.set_region_visible(WorkbenchRegion::SecondarySideBar, false);
        workbench.set_region_visible(WorkbenchRegion::Panel, false);

        let workbench_id = workbench.id();

        let widgets = Self {
            workbench_id,
            canvas_widget_id,
            collapse_id,
            btn_page_wire_lab,
            btn_page_theme,
            btn_page_blueprint,
            btn_page_shader,
            btn_page_geometry,
            btn_page_text_zoom,
            btn_toggle_theme,
            btn_cycle_grid,
            btn_cycle_quality,
            btn_cycle_text_track,
            btn_toggle_tablet,
            btn_toggle_error,
            btn_test_bounce,
            btn_reset_view,
            btn_toggle_panel,
            sld_node_radius,
            sld_node_squircle,
            sld_node_shadow,
            sld_node_border,
            sld_node_highlight,
            btn_node_header_style,
            sld_wire_base_w,
            sld_wire_scale,
            sld_wire_exec_mult,
            sld_wire_tension,
            sld_wire_feather,
            sld_wire_flatness,
            sld_wire_max_depth,
            chk_wire_obb,
            chk_wire_dual_depth,
            lbl_wire_readout,
            chk_orb_enabled,
            sld_orb_radius,
            sld_orb_tail,
            sld_orb_speed,
            sld_orb_glow,
            chk_orb_split_appearance,
            lbl_orb_readout,
            btn_grid_muted_vs_classic,
            btn_grid_pattern_in_tab,
            sld_grid_minor,
            sld_grid_major,
            chk_grid_axes,
            sld_grid_axis_alpha,
            sld_grid_vignette,
            sld_grid_spacing,
            sld_grid_subdiv,
            sld_grid_lod_span,
            lbl_grid_readout,
            sld_cam_padding,
            sld_cam_stiffness,
            sld_cam_overscroll,
            sld_cam_omega,
            chk_cam_stretch,
            sld_cam_stretch_max,
            chk_trackpad_momentum,
            chk_edge_auto_pan,
            chk_marquee_select,
            chk_tablet_mode,
            chk_tablet_tap,
            chk_tablet_picker,
            sld_tablet_reticle,
            sld_tablet_snap,
            chk_field_attract,
            sld_field_data_r,
            sld_field_exec_r,
            sld_field_pull,
            sld_field_color_mix,
            chk_field_repel,
            sld_field_repel_r,
            sld_field_brush_limit,
            sld_field_pressure,
            btn_select_all,
            btn_clear_selection,
            chk_dim_unselected,
            lbl_interaction_readout,
            btn_stress_n200,
            btn_stress_n500,
            btn_stress_n1000,
            btn_stress_n2000,
            btn_stress_n5000,
            btn_stress_n10000,
            btn_cycle_density,
            chk_perf_culling,
            chk_perf_early_z,
            chk_perf_orb_split,
            chk_perf_adaptive,
            chk_perf_incremental,
            chk_perf_text_fade,
            btn_perf_text_track,
            sld_perf_lod_zoom,
            lbl_perf_readout,
            btn_preset_export,
            btn_preset_import,
            btn_preset_dark,
            btn_preset_light,
            lbl_preset_status,
            lbl_panel_telemetry,
            lbl_panel_preset_json,
        };
        (widgets, workbench)
    }

    pub fn format_wire_readout(style: &WireStyleTokens, quality: &WireQualityConfig) -> String {
        format!(
            "W:{:.2}x({:.1}px) σ:{:.2} T:{:.2} Tol:{:.2}px D:{}",
            style.width_scale,
            style.base_half_width_px,
            style.feather_sigma_px,
            style.curve_tension,
            quality.flatness_tol_px,
            quality.max_depth
        )
    }

    pub fn format_orb_readout(style: &WireStyleTokens) -> String {
        format!(
            "Orb:{} R:{:.1}px Tail:{:.2} Spd:{:.2}x Glow:{:.2}x",
            if style.orb_enabled { "ON" } else { "OFF" },
            style.orb_radius_px,
            style.orb_tail_length,
            style.orb_speed_scale,
            style.orb_glow_intensity
        )
    }

    pub fn format_grid_readout(grid: &GridStyleTokens) -> String {
        format!(
            "{:?} · min:{:.2} maj:{:.2} ax:{:.2} vig:{:.2} sp:{:.0}",
            grid.pattern,
            grid.minor_opacity,
            grid.major_opacity,
            if grid.show_origin_axes { grid.axis_opacity } else { 0.0 },
            grid.vignette_strength,
            grid.base_spacing
        )
    }

    pub fn format_interaction_readout(inter: &InteractionTokens) -> String {
        format!(
            "Pad:{:.0} ω:{:.1} · Attract:{}(R:{:.0}/{:.0}) Repel:{}(R:{:.0})",
            inter.camera.content_padding_world,
            inter.camera.bounce_spring_omega,
            if inter.pin_field.attraction_enabled { "ON" } else { "OFF" },
            inter.pin_field.data_attract_radius_world,
            inter.pin_field.exec_attract_radius_world,
            if inter.pin_field.repulsion_enabled { "ON" } else { "OFF" },
            inter.pin_field.repulsion_range_world,
        )
    }

    pub fn format_perf_readout(perf: &PerfToggleConfig) -> String {
        format!(
            "Cull:{} EZ:{} OrbS:{} Adap:{} Inc:{} Fade:{} LOD:{:.2}x",
            if perf.viewport_culling { "1" } else { "0" },
            if perf.early_z_enabled { "1" } else { "0" },
            if perf.orb_layer_split { "1" } else { "0" },
            if perf.adaptive_subdivision { "1" } else { "0" },
            if perf.incremental_dirty_upload { "1" } else { "0" },
            if perf.text_lod_fade_enabled { "1" } else { "0" },
            perf.lod_widget_min_zoom
        )
    }

    /// Synchronizes all checkboxes, sliders, and readouts after importing a `StudioPreset`.
    #[allow(clippy::too_many_arguments)]
    pub fn sync_all_controls(
        &self,
        scene: &mut UiScene,
        node_style: &NodeStyleTokens,
        wire_style: &WireStyleTokens,
        wire_quality: &WireQualityConfig,
        grid_style: &GridStyleTokens,
        interaction: &InteractionTokens,
        perf: &PerfToggleConfig,
        tablet_mode: bool,
    ) {
        let set_sld = |s: &mut UiScene, id: WidgetId, val: f32| {
            let _ = s.with_widget_mut_preserving_structure(id, |w| {
                if let Some(sl) = w.as_any_mut().downcast_mut::<Slider>() {
                    sl.set_value(val);
                }
            });
        };
        let set_chk = |s: &mut UiScene, id: WidgetId, val: bool| {
            let _ = s.with_widget_mut_preserving_structure(id, |w| {
                if let Some(ch) = w.as_any_mut().downcast_mut::<Checkbox>() {
                    ch.set_checked(val);
                }
            });
        };
        let set_lbl = |s: &mut UiScene, id: WidgetId, text: String| {
            let _ = s.with_widget_mut_preserving_structure(id, |w| {
                if let Some(lb) = w.as_any_mut().downcast_mut::<Label>() {
                    lb.set_text(text);
                }
            });
        };

        set_sld(scene, self.sld_node_radius, node_style.corner_radius_px);
        set_sld(scene, self.sld_node_squircle, node_style.squircle_curvature);
        set_sld(scene, self.sld_node_shadow, node_style.shadow_depth);
        set_sld(scene, self.sld_node_border, node_style.border_width_px);
        set_sld(scene, self.sld_node_highlight, node_style.inner_highlight);

        set_sld(scene, self.sld_wire_base_w, wire_style.base_half_width_px);
        set_sld(scene, self.sld_wire_scale, wire_style.width_scale);
        set_sld(scene, self.sld_wire_exec_mult, wire_style.exec_width_multiplier);
        set_sld(scene, self.sld_wire_tension, wire_style.curve_tension);
        set_sld(scene, self.sld_wire_feather, wire_style.feather_sigma_px);
        set_sld(scene, self.sld_wire_flatness, wire_quality.flatness_tol_px);
        set_sld(scene, self.sld_wire_max_depth, f32::from(wire_quality.max_depth));
        set_chk(scene, self.chk_wire_obb, wire_style.show_obb_wireframe);
        set_chk(scene, self.chk_wire_dual_depth, wire_style.use_dual_stage_depth_dedup);

        set_chk(scene, self.chk_orb_enabled, wire_style.orb_enabled);
        set_sld(scene, self.sld_orb_radius, wire_style.orb_radius_px);
        set_sld(scene, self.sld_orb_tail, wire_style.orb_tail_length);
        set_sld(scene, self.sld_orb_speed, wire_style.orb_speed_scale);
        set_sld(scene, self.sld_orb_glow, wire_style.orb_glow_intensity);
        set_chk(scene, self.chk_orb_split_appearance, perf.orb_layer_split);

        set_sld(scene, self.sld_grid_minor, grid_style.minor_opacity);
        set_sld(scene, self.sld_grid_major, grid_style.major_opacity);
        set_chk(scene, self.chk_grid_axes, grid_style.show_origin_axes);
        set_sld(scene, self.sld_grid_axis_alpha, grid_style.axis_opacity);
        set_sld(scene, self.sld_grid_vignette, grid_style.vignette_strength);
        set_sld(scene, self.sld_grid_spacing, grid_style.base_spacing);
        set_sld(scene, self.sld_grid_subdiv, grid_style.major_subdivisions);
        set_sld(scene, self.sld_grid_lod_span, grid_style.lod_crossfade_span);

        set_sld(scene, self.sld_cam_padding, interaction.camera.content_padding_world);
        set_sld(scene, self.sld_cam_stiffness, interaction.camera.rubber_band_stiffness_px);
        set_sld(scene, self.sld_cam_overscroll, interaction.camera.max_overscroll_px);
        set_sld(scene, self.sld_cam_omega, interaction.camera.bounce_spring_omega);
        set_chk(scene, self.chk_cam_stretch, interaction.camera.micro_stretch_enabled);
        set_sld(scene, self.sld_cam_stretch_max, interaction.camera.micro_stretch_max);
        set_chk(scene, self.chk_trackpad_momentum, interaction.trackpad_momentum_enabled);
        set_chk(scene, self.chk_edge_auto_pan, interaction.edge_auto_pan_enabled);
        set_chk(scene, self.chk_marquee_select, interaction.marquee_select_enabled);
        set_chk(scene, self.chk_tablet_mode, tablet_mode);
        set_chk(scene, self.chk_tablet_tap, interaction.touch.tap_to_connect_enabled);
        set_chk(scene, self.chk_tablet_picker, interaction.touch.node_body_port_picker_enabled);
        set_sld(scene, self.sld_tablet_reticle, interaction.touch.reticle_offset_px);
        set_sld(scene, self.sld_tablet_snap, interaction.touch.magnetic_snap_radius_px);

        set_chk(scene, self.chk_field_attract, interaction.pin_field.attraction_enabled);
        set_sld(scene, self.sld_field_data_r, interaction.pin_field.data_attract_radius_world);
        set_sld(scene, self.sld_field_exec_r, interaction.pin_field.exec_attract_radius_world);
        set_sld(scene, self.sld_field_pull, interaction.pin_field.data_magnetic_pull);
        set_sld(scene, self.sld_field_color_mix, interaction.pin_field.target_color_mix);
        set_chk(scene, self.chk_field_repel, interaction.pin_field.repulsion_enabled);
        set_sld(scene, self.sld_field_repel_r, interaction.pin_field.repulsion_range_world);
        set_sld(scene, self.sld_field_brush_limit, interaction.pin_field.brush_limit_world);
        set_sld(scene, self.sld_field_pressure, interaction.pin_field.pressure);

        set_chk(scene, self.chk_perf_culling, perf.viewport_culling);
        set_chk(scene, self.chk_perf_early_z, perf.early_z_enabled);
        set_chk(scene, self.chk_perf_orb_split, perf.orb_layer_split);
        set_chk(scene, self.chk_perf_adaptive, perf.adaptive_subdivision);
        set_chk(scene, self.chk_perf_incremental, perf.incremental_dirty_upload);
        set_chk(scene, self.chk_perf_text_fade, perf.text_lod_fade_enabled);
        set_sld(scene, self.sld_perf_lod_zoom, perf.lod_widget_min_zoom);

        set_lbl(scene, self.lbl_wire_readout, Self::format_wire_readout(wire_style, wire_quality));
        set_lbl(scene, self.lbl_orb_readout, Self::format_orb_readout(wire_style));
        set_lbl(scene, self.lbl_grid_readout, Self::format_grid_readout(grid_style));
        set_lbl(scene, self.lbl_interaction_readout, Self::format_interaction_readout(interaction));
        set_lbl(scene, self.lbl_perf_readout, Self::format_perf_readout(perf));
    }
}
