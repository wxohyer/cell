use super::register_declarative_factories;
use crate::{
    ActivityBar, ActivityIcon, ActivityTarget, CommandInput, LogView, ProjectBrowser,
    ProjectBrowserViewMode, ProjectExplorer, ProjectExplorerState, SideBarHost, Workbench,
    WorkbenchPanelPosition, WorkbenchSide, WorkbenchViewGrid,
};
use eui::{IconRef, Widget, WidgetFactoryRegistry};

use eui::{StyleSheet, UiDocument};


#[test]
fn axis_triple_field_preserves_declared_input_ids_and_requires_three_axes() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let source = r#"<AxisTripleField>
        <X><InputNumber id="position-x" value="0"/></X>
        <Y><InputNumber id="position-y" value="1"/></Y>
        <Z><InputNumber id="position-z" value="2"/></Z>
    </AxisTripleField>"#;
    let mut output = UiDocument::parse(source)
        .unwrap()
        .build(&StyleSheet::default(), &registry)
        .unwrap();
    let root = output.take_root();
    assert!(root.as_any().is::<eui::HBox>());
    for name in ["position-x", "position-y", "position-z"] {
        assert!(output.id(name).is_some());
    }
    let invalid = UiDocument::parse(
        r#"<AxisTripleField><X><InputNumber/></X><Z><InputNumber/></Z></AxisTripleField>"#,
    )
    .unwrap();
    assert!(invalid.build(&StyleSheet::default(), &registry).is_err());
}

#[test]
fn embedded_axis_fields_share_available_width_and_keep_numeric_identity() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let mut output = UiDocument::parse(
        r#"<AxisTripleField labels="inside">
        <X><InputNumber id="x"/></X><Y><InputNumber id="y"/></Y><Z><InputNumber id="z"/></Z>
    </AxisTripleField>"#,
    )
    .unwrap()
    .build(&StyleSheet::default(), &registry)
    .unwrap();
    let mut root = output.take_root();
    for width in [200., 300., 480.] {
        root.arrange_in_slot(math::Rect::from_min_max(
            math::Vec2::ZERO,
            math::Vec2::new(width, 30.),
        ));
        let row = root.as_any().downcast_ref::<eui::HBox>().unwrap();
        for (index, child) in row.children().iter().enumerate() {
            let input = child.as_any().downcast_ref::<eui::InputNumber>().unwrap();
            assert_eq!(input.prefix(), ["X", "Y", "Z"][index]);
            assert_eq!(input.id(), output.id(["x", "y", "z"][index]).unwrap());
            assert!((child.bounds().width() - (width - 8.) / 3.).abs() < 0.1);
            assert_eq!(child.bounds().height(), 30.);
        }
    }
}

#[test]
fn declared_viewport_tool_layer_uses_one_anchor_panel_and_all_tool_regions() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"<ViewportTools>
             <Content><ImageViewport alt="Preview"/></Content>
             <ToolLayer><AnchorPanel>
               <FloatingToolPanel>
                 <EditToolbar width="320"><Button text="Move"/></EditToolbar>
               </FloatingToolPanel>
               <Button text="Navigate" slot-x="point(1, -12px)" slot-y="point(0, 12px)"/>
             </AnchorPanel></ToolLayer>
           </ViewportTools>"#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let mut root = output.take_root();
    let viewport = root
        .as_any_mut()
        .downcast_mut::<crate::ViewportTools>()
        .unwrap();
    viewport
        .arrange_checked(math::Rect::from_min_max(
            math::Vec2::ZERO,
            math::Vec2::new(800., 600.),
        ))
        .unwrap();
    assert_eq!(viewport.tool_region_bounds().len(), 2);
    assert_eq!(viewport.panel().id(), viewport.panel_id());
}

#[test]
fn declared_viewport_rejects_missing_primary_floating_host() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    {
        let layer = "<AnchorPanel><Button text=\"Fixed\"/></AnchorPanel>";
        let xml = format!(
            "<ViewportTools><Content><ImageViewport/></Content><ToolLayer>{layer}</ToolLayer></ViewportTools>"
        );
        let document = UiDocument::parse(&xml).unwrap();
        assert!(document.build(&StyleSheet::default(), &registry).is_err());
    }
}

#[test]
fn registered_factories_build_activity_and_sidebar_hosts() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"
        <DockPanel>
          <Left size="48">
            <ActivityBar selected-key="explorer">
              <ActivityItem key="explorer" label="Explorer" icon="E"/>
              <ActivityItem key="settings" label="Settings" icon="S" group="global"/>
            </ActivityBar>
          </Left>
          <Center>
            <SideBarHost selected-key="explorer">
              <SideBarPage key="explorer" title="EXPLORER"><Label text="Files"/></SideBarPage>
            </SideBarHost>
          </Center>
        </DockPanel>
        "#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    assert!(root.as_any().downcast_ref::<eui::DockPanel>().is_some());
}

#[test]
fn activity_and_sidebar_icon_refs_preserve_legacy_glyph_sources() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let mut output = UiDocument::parse(
        r#"<ActivityBar selected-key="resource">
             <ActivityItem key="resource" label="Resource" icon-ref="test/folder"/>
             <ActivityItem key="legacy" label="Legacy" icon="L"/>
             <ActivityItem key="empty" label="Empty" icon-ref=""/>
           </ActivityBar>"#,
    )
    .unwrap()
    .build(&StyleSheet::default(), &registry)
    .unwrap();
    let root = output.take_root();
    let activity = root.as_any().downcast_ref::<ActivityBar>().unwrap();
    assert!(
        matches!(&activity.items()[0].icon, ActivityIcon::Ref(value) if value.as_str() == "test/folder")
    );
    assert!(matches!(&activity.items()[1].icon, ActivityIcon::Glyph(value) if value == "L"));
    assert!(
        matches!(&activity.items()[2].icon, ActivityIcon::Glyph(value) if value.is_empty())
    );

    let mut output = UiDocument::parse(
        r#"<SideBarHost selected-key="resource">
             <SideBarPage key="resource" title="Resource" icon-ref="test/folder">
               <Label id="content" text="Stateful content"/>
             </SideBarPage>
           </SideBarHost>"#,
    )
    .unwrap()
    .build(&StyleSheet::default(), &registry)
    .unwrap();
    assert!(output.id("content").is_some());
    assert!(output.bindings().is_empty());
    let mut root = output.take_root();
    let host = root.as_any_mut().downcast_mut::<SideBarHost>().unwrap();
    assert!(
        matches!(&host.pages()[0].icon, Some(ActivityIcon::Ref(value)) if value.as_str() == "test/folder")
    );
    let page = host.take_page("resource").unwrap();
    assert!(
        matches!(&page.icon, Some(ActivityIcon::Ref(value)) if value.as_str() == "test/folder")
    );
    assert_eq!(page.key, "resource");
}

#[test]
fn workbench_view_icon_ref_survives_detaching_the_built_view() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let mut output = UiDocument::parse(
        r#"<WorkbenchViewGrid>
             <ViewGroup key="main" selected-key="resource">
               <View key="resource" title="Resource" icon-ref="test/file" closable="true">
                 <Label id="content" text="Content"/>
               </View>
             </ViewGroup>
           </WorkbenchViewGrid>"#,
    )
    .unwrap()
    .build(&StyleSheet::default(), &registry)
    .unwrap();
    assert!(output.id("content").is_some());
    assert!(output.bindings().is_empty());
    let mut root = output.take_root();
    let grid = root
        .as_any_mut()
        .downcast_mut::<WorkbenchViewGrid>()
        .unwrap();
    let view = grid.detach_view("resource").unwrap();
    assert_eq!(view.key, "resource");
    assert_eq!(view.icon.as_ref().map(IconRef::as_str), Some("test/file"));
    assert!(view.closable);
}

#[test]
fn composite_icon_source_conflicts_and_invalid_refs_fail_building() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    for source in [
        r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon="B" icon-ref="test/bad"/></ActivityBar>"#,
        r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon-path="M0 0H10" icon-ref="test/bad"/></ActivityBar>"#,
        r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon="B" icon-path="M0 0H10"/></ActivityBar>"#,
        r#"<ActivityBar><ActivityItem key="bad" label="Bad" icon-ref="INVALID/key"/></ActivityBar>"#,
        r#"<ActivityBar><ActivityItem key="bad" label="Bad" bind="icon" bind-property="icon-ref"/></ActivityBar>"#,
        r#"<SideBarHost><SideBarPage key="bad" title="Bad" icon-ref="test/bad" icon-mode="stroke"><Label/></SideBarPage></SideBarHost>"#,
        r#"<SideBarHost><SideBarPage key="bad" title="Bad" bind="icon" bind-property="icon-ref"><Label/></SideBarPage></SideBarHost>"#,
        r#"<WorkbenchViewGrid><ViewGroup key="main"><View key="bad" title="Bad" icon-ref="INVALID/key"><Label/></View></ViewGroup></WorkbenchViewGrid>"#,
        r#"<WorkbenchViewGrid><ViewGroup key="main"><View key="bad" title="Bad" bind="icon" bind-property="icon-ref"><Label/></View></ViewGroup></WorkbenchViewGrid>"#,
    ] {
        assert!(
            UiDocument::parse(source)
                .unwrap()
                .build(&StyleSheet::default(), &registry)
                .is_err(),
            "unexpectedly accepted {source}"
        );
    }
}

#[test]
fn project_explorer_factory_builds_empty_loading_and_read_only_states() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    for (state, expected) in [
        ("loading", ProjectExplorerState::Loading),
        ("read-only", ProjectExplorerState::ReadOnly),
        ("error", ProjectExplorerState::Error),
    ] {
        let document = UiDocument::parse(&format!(
            r#"<ProjectExplorer state="{state}" title="PROJECT" message="state"/>"#
        ))
        .unwrap();
        let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
        let root = output.take_root();
        let explorer = root.as_any().downcast_ref::<ProjectExplorer>().unwrap();
        assert_eq!(explorer.model().state, expected);
        assert_eq!(explorer.model().title, "PROJECT");
    }
}

#[test]
fn project_browser_factory_builds_two_view_presentation_state() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"<ProjectBrowser state="read-only" title="PROJECT" message="library"
             source-tree-visible="false" asset-view-visible="true"
             view-mode="list" maximized="true"
             source-width="240" tile-width="96"/>"#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    let browser = root.as_any().downcast_ref::<ProjectBrowser>().unwrap();
    let state = browser.snapshot();
    assert!(!state.source_tree_visible);
    assert!(state.asset_view_visible);
    assert_eq!(state.view_mode, ProjectBrowserViewMode::List);
    assert!(state.maximized);
}

#[test]
fn activity_items_and_side_bar_pages_share_svg_icon_metadata() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let activity = UiDocument::parse(
        r#"<ActivityBar selected-key="explorer">
             <ActivityItem key="explorer" label="Explorer"
               target="panel" icon-path="M3 5 H10 L12 7 H21 V19 H3 Z" icon-stroke-width="1.7"/>
           </ActivityBar>"#,
    )
    .unwrap();
    let mut output = activity.build(&StyleSheet::default(), &registry).unwrap();
    let activity_root = output.take_root();
    let activity = activity_root
        .as_any()
        .downcast_ref::<ActivityBar>()
        .unwrap();
    assert!(matches!(
        activity.items()[0].icon,
        ActivityIcon::SvgStroke { .. }
    ));
    assert_eq!(activity.items()[0].target, ActivityTarget::Panel);

    let sidebar = UiDocument::parse(
        r#"<SideBarHost selected-key="explorer">
             <SideBarPage key="explorer" title="EXPLORER" movable="false"
               icon-path="M3 5 H10 L12 7 H21 V19 H3 Z" icon-stroke-width="1.7">
               <Label text="Files"/>
             </SideBarPage>
           </SideBarHost>"#,
    )
    .unwrap();
    let mut output = sidebar.build(&StyleSheet::default(), &registry).unwrap();
    let sidebar_root = output.take_root();
    let sidebar = sidebar_root.as_any().downcast_ref::<SideBarHost>().unwrap();
    assert!(matches!(
        sidebar.pages()[0].icon,
        Some(ActivityIcon::SvgStroke { .. })
    ));
    assert!(!sidebar.pages()[0].movable);
}

#[test]
fn registered_factory_builds_a_configurable_log_view() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"<LogView id="output" follow-tail="false" row-height="24" message-font-size="12"/>"#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert!(output.id("output").is_some());
    let root = output.take_root();
    let log = root.as_any().downcast_ref::<LogView>().unwrap();
    assert!(!log.follows_tail());
    assert_eq!(log.style().row_height, 24.0);
    assert_eq!(log.style().message_font_size, 12.0);
}

#[test]
fn registered_factories_cover_every_public_composite() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    for tag in [
        "ActivityBar",
        "CommandInput",
        "ConsoleDrawer",
        "EditorWorkspaceShell",
        "LogView",
        "SideBarHost",
        "StatOverlay",
        "Workbench",
        "WorkbenchViewGrid",
    ] {
        assert!(
            registry.contains(tag),
            "missing declarative composite {tag}"
        );
    }

    let document = UiDocument::parse(
        r#"<CommandInput id="command" bind="console.command"><Suggestion value="list" label="list" secondary="catalog"/></CommandInput>"#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    let command = root.as_any().downcast_ref::<CommandInput>().unwrap();
    assert_eq!(command.suggestions().len(), 1);
}

#[test]
fn registered_factory_builds_a_configurable_workbench() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"
        <Workbench id="workbench" primary-side="right" panel-position="left"
                   secondary-visible="false" panel-size="240">
          <ActivityBarSlot>
            <ActivityBar selected-key="explorer">
              <ActivityItem key="explorer" label="Explorer" icon="E"/>
            </ActivityBar>
          </ActivityBarSlot>
          <TitleBar>
            <LeadingSlot>
              <Menu id="title-menu" mode="horizontal" selectable="false">
                <SubMenu key="file" label="File"><MenuItem key="file.open" label="Open"/></SubMenu>
              </Menu>
            </LeadingSlot>
          </TitleBar>
          <BottomBar><RightSlot><Label id="status-right" text="Ready"/></RightSlot></BottomBar>
          <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
          <EditorArea><Label text="Editor"/></EditorArea>
          <SecondarySideBar><Label text="Secondary"/></SecondarySideBar>
          <PanelRegion><Label text="Panel"/></PanelRegion>
        </Workbench>
        "#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert!(output.id("workbench").is_some());
    let root = output.take_root();
    let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();
    assert_eq!(workbench.layout_state().primary_side, WorkbenchSide::Right);
    assert_eq!(
        workbench.layout_state().panel_position,
        WorkbenchPanelPosition::Left
    );
    assert!(!workbench.layout_state().secondary_side_bar_visible);
    assert_eq!(workbench.layout_state().panel_size, 240.0);
    assert!(workbench.activity_bar().is_some());
    assert!(workbench.title_bar_menu().is_some());
    assert!(workbench.bottom_bar().right().is_some());
    assert!(output.id("title-menu").is_some());
    assert!(output.id("status-right").is_some());
}

#[test]
fn declarative_workbench_parses_secondary_side_bar_maximized() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"
        <Workbench id="workbench" secondary-side-bar-maximized="true">
          <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
          <EditorArea><Label text="Editor"/></EditorArea>
          <SecondarySideBar><Label text="Secondary"/></SecondarySideBar>
          <PanelRegion><Label text="Panel"/></PanelRegion>
        </Workbench>
        "#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let root = output.take_root();
    let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();
    assert!(workbench.layout_state().secondary_side_bar_maximized);
    assert!(workbench.layout_state().secondary_side_bar_visible);
}

#[test]
fn declared_title_bar_controls_follow_placement_and_omit_unlisted_targets() {
    use math::Vec2;

    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"<Workbench>
          <TitleBar>
            <LayoutControl target="secondary-side-bar" placement="leading"/>
            <LayoutControl target="primary-side-bar" placement="trailing"/>
          </TitleBar>
          <PrimarySideBar><Label/></PrimarySideBar>
          <EditorArea><Label/></EditorArea>
          <SecondarySideBar><Label/></SecondarySideBar>
          <PanelRegion><Label/></PanelRegion>
        </Workbench>"#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    let mut root = output.take_root();
    root.layout(Vec2::ZERO, Vec2::new(1200.0, 800.0));
    let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();
    let [primary, panel, secondary] = *workbench.title_bar().control_bounds();
    assert!(primary.min.x > 1100.0);
    assert_eq!(panel.width(), 0.0);
    assert_eq!(secondary.min.x, 11.0);
    for bounds in [primary, secondary] {
        let center = (bounds.min + bounds.max) * 0.5;
        assert!(!workbench.is_title_bar_drag_region(center));
    }
}

#[test]
fn workbench_rejects_children_outside_current_slot_contract() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    for slot in ["TitleBarMenu", "CommandCenter", "UnknownSlot"] {
        let document =
            UiDocument::parse(&format!("<Workbench><{slot}><Label/></{slot}></Workbench>"))
                .unwrap();
        let error = document
            .build(&StyleSheet::default(), &registry)
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("Workbench child must be TitleBar")
        );
    }
}

#[test]
fn workbench_css_patch_resolves_theme_tokens_without_freezing_other_roles() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"
        <Workbench class="styled-workbench">
          <PrimarySideBar><Label text="Primary"/></PrimarySideBar>
          <EditorArea><Label text="Editor"/></EditorArea>
          <SecondarySideBar><Label text="Secondary"/></SecondarySideBar>
          <PanelRegion><Label text="Panel"/></PanelRegion>
        </Workbench>
        "#,
    )
    .unwrap();
    let styles = StyleSheet::parse(
        r#"
        .styled-workbench {
          title-background: token(color.elevated);
          title-bar-leading-inset: 78;
          region-border-width: 1;
          region-corner-radius: 7;
          splitter-hover-color: token(color.accent);
          splitter-size: 3;
          layout-control-width: 30;
        }
        "#,
    )
    .unwrap();
    let light = eui::Theme::light();
    let mut output = document
        .build_with_theme(&styles, &registry, &light)
        .unwrap();
    let mut root = output.take_root();
    root.apply_theme(&light);
    let workbench = root.as_any().downcast_ref::<Workbench>().unwrap();

    assert_eq!(workbench.style().title_background, light.palette.elevated);
    assert_eq!(workbench.style().title_bar_leading_inset, 78.0);
    assert_eq!(workbench.style().region_border_width, 1.0);
    assert_eq!(workbench.style().region_corner_radius, 7.0);
    assert_eq!(workbench.style().splitter_hover, light.palette.accent);
    assert_eq!(workbench.style().splitter_size, 3.0);
    assert_eq!(workbench.style().layout_control_width, 30.0);
    assert_eq!(workbench.style().background, light.palette.surface);
}

#[test]
fn workbench_view_grid_builds_nested_groups_and_views() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let document = UiDocument::parse(
        r#"
        <WorkbenchViewGrid id="grid">
          <ViewGroup key="main" selected-key="rust">
            <View key="rust" title="workbench.rs" pinned="true" split-visible="true" split-axis="vertical">
              <Label text="Rust"/><Label text="Rust Split"/>
            </View>
            <View key="xml" title="workbench.xml" preview="true"><Label text="XML"/></View>
          </ViewGroup>
          <ViewGroup key="right" target="main" placement="right" ratio="0.6" locked="true">
            <View key="preview" title="Preview"><Label text="Preview"/></View>
          </ViewGroup>
          <ViewGroup key="bottom" target="main" placement="bottom" ratio="0.65">
            <View key="output" title="Output"><Label text="Output"/></View>
          </ViewGroup>
        </WorkbenchViewGrid>
        "#,
    )
    .unwrap();
    let mut output = document.build(&StyleSheet::default(), &registry).unwrap();
    assert!(output.id("grid").is_some());
    let root = output.take_root();
    let grid = root.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
    assert_eq!(grid.group_count(), 3);
    assert_eq!(grid.group_view_keys("main").unwrap(), vec!["rust", "xml"]);
    assert_eq!(grid.is_group_locked("right"), Some(true));
    assert_eq!(grid.is_view_pinned("rust"), Some(true));
    assert!(grid.split_in_group_state("rust").unwrap().visible);
    assert_eq!(
        grid.snapshot().groups[0].preview_view.as_deref(),
        Some("xml")
    );
}

#[test]
fn document_grid_fills_the_editor_overlay_slot() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let mut root = UiDocument::parse(
        r#"<OverlayPanel padding="0">
            <WorkbenchViewGrid slot-align-x="stretch" slot-align-y="stretch">
                <ViewGroup key="main"/>
            </WorkbenchViewGrid>
        </OverlayPanel>"#,
    )
    .unwrap()
    .build(&StyleSheet::default(), &registry)
    .unwrap()
    .take_root();
    let origin = math::Vec2::new(17., 12.);
    for size in [math::Vec2::new(600., 480.), math::Vec2::new(1320., 810.)] {
        let rect = math::Rect::from_min_max(origin, origin + size);
        root.arrange_in_slot(rect);
        let mut grid = None;
        root.visit_children(&mut |child| grid = Some(child.bounds()));
        assert_eq!(grid, Some(rect));
    }
}

#[test]
fn declarative_workbench_supports_splitter_style_patch() {
    let mut registry = WidgetFactoryRegistry::new();
    register_declarative_factories(&mut registry).unwrap();
    let xml = r#"<Workbench id="wb">
        <PrimarySideBar><SideBarHost><SideBarPage key="p" title="P"><Label text="P"/></SideBarPage></SideBarHost></PrimarySideBar>
        <EditorArea><Label text="E"/></EditorArea>
        <SecondarySideBar><SideBarHost><SideBarPage key="s" title="S"><Label text="S"/></SideBarPage></SideBarHost></SecondarySideBar>
        <PanelRegion><SideBarHost><SideBarPage key="b" title="B"><Label text="B"/></SideBarPage></SideBarHost></PanelRegion>
    </Workbench>"#;
    let css = r#"Workbench { splitter-style: dots; }"#;
    let mut output = UiDocument::parse(xml)
        .unwrap()
        .build(&StyleSheet::parse(css).unwrap(), &registry)
        .unwrap();
    let root = output.take_root();
    let wb = root.as_any().downcast_ref::<Workbench>().unwrap();
    assert_eq!(wb.style().splitter_style, crate::WorkbenchSplitterStyle::Dots);

    let line_css = r#"Workbench { splitter-style: line; }"#;
    let mut output = UiDocument::parse(xml)
        .unwrap()
        .build(&StyleSheet::parse(line_css).unwrap(), &registry)
        .unwrap();
    let root = output.take_root();
    let wb = root.as_any().downcast_ref::<Workbench>().unwrap();
    assert_eq!(wb.style().splitter_style, crate::WorkbenchSplitterStyle::Line);

    let bad_css = r#"Workbench { splitter-style: wavy; }"#;
    assert!(UiDocument::parse(xml)
        .unwrap()
        .build(&StyleSheet::parse(bad_css).unwrap(), &registry)
        .is_err());
}
