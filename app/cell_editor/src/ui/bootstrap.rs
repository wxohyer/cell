//! 编辑器壳体初始化、主题切换、工作台状态栏更新与控件 ID 绑定。

use super::*;

impl CellEditor {
    /// Change the Workbench theme together with every mounted frontend template.
    pub fn set_theme(&mut self, theme: eui::Theme) -> Result<(), eui::DeclarativeError> {
        let mut mounted_rows = self.scene_ui.inspector_outputs_mut();
        mounted_rows.extend(self.inspector_host.blueprint.outputs_mut());
        mounted_rows.extend(self.inspector_host.ui.outputs_mut());
        mounted_rows.extend(self.inspector_host.material.outputs_mut());
        mounted_rows.extend(self.recipe_inspector.outputs_mut());
        mounted_rows.extend(self.project_settings.template_outputs_mut());
        if let Some(output) = self.debugger_ui.template_output_mut() {
            mounted_rows.push(output);
        }
        mounted_rows.extend(self.behavior_reuse.outputs_mut());
        if let Some(tree) = &mut self.variable_tree {
            mounted_rows.extend(tree.outputs_mut());
        }
        if let Some(tree) = &mut self.function_tree {
            mounted_rows.extend(tree.outputs_mut());
        }
        if let Some(form) = &mut self.blueprint_variables {
            mounted_rows.extend(form.outputs_mut());
        }
        if let Some(form) = &mut self.blueprint_functions {
            mounted_rows.extend(form.outputs_mut());
        }
        mounted_rows.extend(self.ui_resource_author.outputs_mut());
        mounted_rows.push(self.run_output.output_mut());
        self.editor_documents
            .set_theme(&mut self.declarative, theme, &mut mounted_rows)?;
        #[cfg(not(target_arch = "wasm32"))]
        self.saved_scene_gpu.set_theme(&theme);
        if let Some(live) = self.application_run_ui.shared.borrow_mut().as_mut() {
            live.host
                .set_theme(theme)
                .map_err(|error| eui::DeclarativeError::Build {
                    tag: "ApplicationRun".into(),
                    message: error.to_string(),
                })?;
        }
        if let Some(view) = self.application_run_ui.view {
            crate::application_run_surface::ApplicationRunSurface::invalidate_changed_view(
                self.declarative.runtime_mut().scene_mut(),
                view,
            );
        }
        Ok(())
    }

    pub fn new() -> Self {
        Self::new_with_platform(PlatformCapabilities::current())
    }

    pub(super) fn new_with_platform(platform: PlatformCapabilities) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        return Self::new_with_platform_and_picker(platform, Box::new(PlatformProjectPicker));
        #[cfg(target_arch = "wasm32")]
        return Self::new_with_platform_inner(platform);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn new_with_platform_and_picker(
        platform: PlatformCapabilities,
        project_picker: Box<dyn ProjectPicker>,
    ) -> Self {
        Self::new_with_platform_inner(platform, project_picker)
    }

    pub(super) fn new_with_platform_inner(
        platform: PlatformCapabilities,
        #[cfg(not(target_arch = "wasm32"))] project_picker: Box<dyn ProjectPicker>,
    ) -> Self {
        let mut factories = WidgetFactoryRegistry::new();
        register_declarative_factories(&mut factories)
            .expect("failed to register Cell Editor factories");
        let hierarchy_views = crate::hierarchy_views::HierarchyViews::new();
        hierarchy_views
            .register_factories(&mut factories)
            .expect("Hierarchy TreeView factories");
        let author_views = crate::ui_author_view::UiAuthorViews::new();
        author_views
            .register_factories(&mut factories)
            .expect("UI author view factories");
        crate::ui_test_layer::UiTestLayer::register(&mut factories).expect("UI test layer factory");
        recovery_layer::RecoveryLayer::register(&mut factories).expect("recovery overlay layer");
        appearance_card::AppearanceCard::register(&mut factories).expect("appearance card factory");
        start_page::StartPage::register(&mut factories).expect("start page factory");
        crate::blueprint_messages::register(&mut factories).expect("Blueprint message overlay");
        crate::blueprint_messages::BlueprintMessages::register_screen_tag(
            &mut factories,
            "SingleEventMessages",
        )
        .expect("Single-event message overlay");
        crate::blueprint_messages::BlueprintMessages::register_global_tag(
            &mut factories,
            "ProjectImportMessages",
            2,
            48.0,
        )
        .expect("Project import message overlay");
        let blueprint_palette = crate::blueprint_palette::BlueprintPalette::new();
        blueprint_palette.set_operation_availability(Default::default());
        blueprint_palette
            .set_library_catalog(crate::builtin_function_libraries::catalog().to_vec());
        blueprint_palette
            .register_factories(&mut factories)
            .expect("Blueprint node library factory");
        let blueprint_views = crate::blueprint_surface::BlueprintViews::new();
        blueprint_views.set_operation_availability(Default::default());
        blueprint_views
            .register_factories(&mut factories)
            .expect("Blueprint view factories");
        let preferences = crate::global_preferences::GlobalPreferences::load()
            .inspect_err(|error| log::warn!("无法读取编辑器偏好：{error}"))
            .unwrap_or_default();
        crate::i18n::set_locale(&preferences.language);
        let system_reduced_motion = eui_winit::system_prefers_reduced_motion();
        let initial_motion_preset = preferences.resolved_motion_preset(
            system_reduced_motion,
            crate::runtime_options::frozen().motion_preset_override,
        );
        let theme = preferences.appearance.theme_with_motion(initial_motion_preset);
        let shell_layout = if platform.kind == eui_winit::PlatformKind::Web {
            LAYOUT_XML.to_owned()
        } else {
            LAYOUT_XML
                .lines()
                .filter(|line| !line.contains("key=\"file.import-project\""))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let registry = crate::editor_registry::EditorRegistry::new();
        let mut layout = shell_layout.replace(
            "<!-- editor-inspector-templates -->",
            &registry.inspector_markup(),
        );
        for (marker, markup) in [
            (
                "<!-- scene-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Scene),
            ),
            (
                "<!-- model-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Model),
            ),
            (
                "<!-- ui-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Ui),
            ),
            (
                "<!-- ui-library-template -->",
                registry.library_markup(EditorKind::Ui),
            ),
            (
                "<!-- blueprint-hierarchy-template -->",
                registry.hierarchy_markup(EditorKind::Blueprint),
            ),
            (
                "<!-- blueprint-library-template -->",
                registry.library_markup(EditorKind::Blueprint),
            ),
        ] {
            assert_eq!(
                layout.matches(marker).count(),
                1,
                "missing Workbench slot: {marker}"
            );
            layout = layout.replace(marker, markup);
        }
        let styles = format!("{LAYOUT_CSS}\n{}", registry.inspector_styles());
        let mut declarative = DeclarativeUi::new_with_theme(
            &layout,
            &styles,
            &factories,
            BTreeMap::from([
                (
                    "editor.workspace-caption".into(),
                    UiValue::Text("Cell Editor · Unified Workbench".into()),
                ),
                (
                    "editor.properties-empty".into(),
                    UiValue::Text("请选择一个对象".into()),
                ),
                (
                    "editor.primary-structure".into(),
                    UiValue::Text("Scene Hierarchy · Entity / Component / Prefab".into()),
                ),
                (
                    "editor.active-status".into(),
                    UiValue::Text(
                        "Scene Editor · Hierarchy、Component、Prefab 与 Transform".into(),
                    ),
                ),
                (
                    "project.dialog-title".into(),
                    UiValue::Text("打开 Web 项目".into()),
                ),
                (
                    "project.dialog-message".into(),
                    UiValue::Text("浏览器项目由 IndexedDB 与 OPFS Provider 持久化".into()),
                ),
            ]),
            theme,
            FontAtlas::default(),
        )
        .expect("failed to build Cell Editor layout");
        let mut icons = cell_icons::IconRegistry::default();
        icons
            .register_pack(cell_icons::builtin::pack().expect("embedded Cell icon manifest"))
            .expect("validated Cell icon package");
        declarative
            .runtime_mut()
            .scene_mut()
            .set_icon_resources(eui::IconResourceContext::shared(icons));
        author_views.set_resources(
            declarative.runtime().scene().font_atlas(),
            declarative.runtime().scene().image_atlas(),
        );
        let ids = CellEditorIds::from_output(declarative.output())
            .expect("Cell Editor layout is missing required ids");
        // 保留环境变量作为桌面单次性能诊断覆盖；桌面与 Web 均读取并应用持久化偏好。
        #[cfg(not(target_arch = "wasm32"))]
        let surface_cache_enabled = preferences
            .ui_surface_cache_enabled(std::env::var("CELL_UI_SURFACE_CACHE").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let surface_cache_enabled = preferences.ui_surface_cache_enabled(None);
        #[cfg(not(target_arch = "wasm32"))]
        let split_mesh_enabled =
            preferences.ui_split_mesh_enabled(std::env::var("CELL_UI_SPLIT_MESH").ok().as_deref());
        #[cfg(target_arch = "wasm32")]
        let split_mesh_enabled = preferences.ui_split_mesh_enabled(None);
        let scene = declarative.runtime_mut().scene_mut();
        scene.set_surface_cache_enabled(surface_cache_enabled);
        scene.set_split_mesh_output(split_mesh_enabled);
        // TitleBar and BottomBar are owned slots, not standalone XML controls.
        // Cache their normal paint separately from the live document canvas;
        // menus/portals, control hover and changing status text still invalidate.
        let [title, status] = scene
            .with_widget(ids.workbench, |widget| {
                let shell = widget.as_any().downcast_ref::<Workbench>().unwrap();
                [
                    eui::Widget::id(shell.title_bar()),
                    eui::Widget::id(shell.bottom_bar()),
                ]
            })
            .expect("mounted workbench");
        for owner in [title, status] {
            scene.set_surface_policy(owner, eui::UiSurfacePolicy::Cached);
        }
        log::debug!(target: "cell_ui_surface", "enabled={surface_cache_enabled} hierarchy={:?} inspector={:?} panel={:?} activity={:?} title={title:?} status={status:?}", ids.primary_side_bar, ids.secondary_side_bar, ids.panel, ids.activity_bar);
        let project_controller = ProjectController::new();
        declarative.view_model_mut().insert(
            "editor.active-status".into(),
            UiValue::Text(project_controller.active_editor_status()),
        );
        declarative.apply_bindings();
        let restored_browser_state = project_controller.restored_browser_state();
        let browser_state_generation = project_controller.application_session_generation();
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(ids.project_browser, |widget| {
                let browser = widget
                    .as_any_mut()
                    .downcast_mut::<ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser");
                browser
                    .set_model(project_controller.model().clone())
                    .expect("project session projection must form a valid browser model");
                browser.set_file_manager_host(
                    "project",
                    project_controller.file_manager_label(),
                    project_controller.application_session_generation(),
                );
                if let Some(state) = &restored_browser_state {
                    browser.restore(&state.browser);
                }
            });
        let scene_ui = crate::scene_ui::SceneUi::new(declarative.output())
            .expect("Cell Editor Scene layout must have stable ids");
        let inspector_host = inspector_host::InspectorHost::new(declarative.output())
            .expect("Cell Editor property inspectors");
        let recipe_inspector = asset_preview::render_recipe_inspector::RenderRecipeInspector::new(
            declarative.output(),
        )
        .expect("Cell Editor Recipe Inspector");
        let mut editor_documents = crate::editor_documents::EditorDocuments::new(
            declarative
                .output()
                .id("editor-document-grid")
                .expect("document tabs"),
        );
        editor_documents.set_effect_modal(ids.effect_binding_modal);
        editor_documents.apply_scene_quality_preference(preferences.render_quality.profile());
        let (output_root, run_output) =
            crate::run_output::RunOutputPanel::new(&declarative.theme());
        let output_slot = declarative
            .output()
            .id("run-output-panel")
            .expect("output panel");
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(output_slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(output_root, crate::run_output::RunOutputPanel::mount_slot())
                    .expect("mount output");
            });
        let (mut model_tree, model_hierarchy) =
            asset_preview::model_hierarchy::ModelHierarchyPanel::new();
        declarative.theme().apply_to_subtree(model_tree.as_mut());
        let model_slot = declarative
            .output()
            .id("model-hierarchy")
            .expect("model hierarchy slot");
        declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(model_slot, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::OverlayPanel>()
                    .unwrap()
                    .add_child(
                        model_tree,
                        eui::OverlaySlot {
                            horizontal: eui::Align::Stretch,
                            vertical: eui::Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .expect("mount model hierarchy");
            });
        let mut app = Self {
            status_fps: None,
            realtime_rendering: Default::default(),
            render_quality: preferences.render_quality,
            ui_offscreen_rendering: surface_cache_enabled,
            ui_split_mesh_output: split_mesh_enabled,
            authoring_observations: crate::authoring_diagnostics::UiObservations::from_environment(
            ),
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation: None,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation_wake: None,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            mcp_enabled: preferences.mcp_enabled,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            mcp_allow_write: preferences.mcp_allow_write,
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation_editor_ui: Default::default(),
            #[cfg(all(unix, not(target_arch = "wasm32")))]
            automation_screenshot: Default::default(),
            declarative,
            run_output,
            author_views,
            recipe_inspector,
            recipe_author_ui: Default::default(),
            material_overlay: Default::default(),
            blueprint_views,
            blueprint_timeline: blueprint_timeline::BlueprintTimelineDock::new(),
            inspector_host,
            model_hierarchy,
            model_controls: model_controls::ModelControlsDock::new(),
            particle_workbench: particle_workbench::ParticleWorkbenchDock::new(),
            hierarchy_views,
            hierarchy_sources: [None; 3],
            hierarchy_tree_cache: [None; 3],
            #[cfg(test)]
            hierarchy_tree_rebuilds: [0; 3],
            blueprint_palette,
            blueprint_maximize_project: None,
            scene_focus_owner: None,
            blueprint_navigation: Default::default(),
            ids,
            platform,
            project_controller,
            browser_state_generation,
            workbench_layout: Default::default(),
            project_panel_collapsed: true,
            #[cfg(any(not(target_arch = "wasm32"), feature = "read-scale-benchmark"))]
            automation_lifecycle: Default::default(),
            #[cfg(all(target_arch = "wasm32", feature = "read-scale-benchmark"))]
            browser_lifecycle: browser_lifecycle::BrowserLifecycleBridge::from_environment(),
            scene_ui,
            scene_create_lease: None,
            scene_parameter_draft: None,
            author_publication_quiet: recovery_integration::AuthorPublicationQuiet::default(),
            scene_parameter_blocked: false,
            font_recovery: Default::default(),
            application_run_ui: Default::default(),
            project_settings: Default::default(),
            project_switch: None,
            debugger_ui: Default::default(),
            breakpoint_binding: Default::default(),
            breakpoint_canvas: Default::default(),
            behavior_reuse: Default::default(),
            variable_tree: None,
            function_tree: None,
            blueprint_variables: None,
            blueprint_functions: None,
            detached_declarations: Vec::new(),
            blueprint_member_submission: None,
            ui_resource_author: Default::default(),
            plot_author: Default::default(),
            model_titlebar_owner: None,
            editor_titlebar: None,
            editor_documents,
            start_page_pinned: false,
            #[cfg(not(target_arch = "wasm32"))]
            saved_open_preview: None,
            #[cfg(not(target_arch = "wasm32"))]
            saved_scene_gpu: Default::default(),
            structure_editor: None,
            presented_document: None,
            preview_error: None,
            pending_preview_status: None,
            shared_event_navigation: Default::default(),
            pending_ui_logic_navigation: None,
            pending_ui_entry_focus: None,
            scene_gltf_picker: crate::scene_file_picker::GltfPicker::default(),
            package_picker: Default::default(),
            effect_alias_import: None,
            function_package_picker: Default::default(),
            function_execution_approvals: Default::default(),
            function_libraries: function_libraries::FunctionLibraryUi::new(),
            function_catalog_scope: None,
            function_catalog_retries: 0,
            scene_import_feedback_pending: false,
            image_picker: crate::image_file_picker::ImagePicker::default(),
            hdr_texture_picker: crate::image_file_picker::SourcePicker::hdr_texture(),
            audio_picker: crate::image_file_picker::ImagePicker::audio(),
            audio_import_generation: None,
            audio_device: crate::audio_device::AudioDevice::shared(),
            audio_preview: Default::default(),
            audio_inspector: Default::default(),
            effect_audio: Default::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_picker: Default::default(),
            #[cfg(target_arch = "wasm32")]
            project_import_running: false,
            gaussian_picker: crate::image_file_picker::ImagePicker::gaussian(),
            asset_thumbnail_host: crate::asset_thumbnail::AssetThumbnailHost::default(),
            completed_asset_thumbnail: None,
            thumbnail_activity: crate::thumbnail_activity::ThumbnailActivity::default(),
            browser_thumbnail_projection: None,
            scene_drop_configuration: None,
            #[cfg(feature = "scene-demo")]
            scene_demo_request: crate::scene_demo::startup_request(),
            inspector_owner: InspectorOwner::Editor,
            commands: CellEditorCommandRegistry::new(),
            pending_trash_purge: None,
            pending_recent_project: None,
            pending_settings_navigation: None,
            global_settings: Default::default(),
            basic_edits: basic_edit::BasicEditState::default(),
            input_state: EditorInputState::default(),
            quick_create_shortcuts: Default::default(),
            disconnect_cursor_visible: false,
            node_drag_cursor_visible: false,
            #[cfg(not(target_arch = "wasm32"))]
            project_picker,
            #[cfg(target_arch = "wasm32")]
            project_dialog: None,
            #[cfg(target_arch = "wasm32")]
            web_project_items: Vec::new(),
        };
        app.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(app.ids.title_menu, |widget| {
                if let Some(menu) = widget.as_any_mut().downcast_mut::<eui::Menu>() {
                    menu.set_activation_focus_policy(eui::ActivationFocusPolicy::Preserve);
                }
            });
        app.with_workbench_mut(|workbench| {
            let chrome = workbench.chrome_mut();
            chrome.application_name = APPLICATION_NAME.into();
            chrome.status_left = "就绪".into();
            chrome.status_right = "Cell Editor".into();
            if platform.supports_native_menu() {
                workbench.set_title_bar_menu(None);
            }
            workbench.apply_style_patch(WorkbenchStylePatch {
                title_bar_leading_inset: Some(platform.title_bar_leading_inset()),
                ..WorkbenchStylePatch::default()
            });
        });
        app.set_status_fps_visible(preferences.show_status_fps);
        app.apply_global_rendering_preferences(&preferences);
        app.global_settings
            .set_system_reduced_motion(system_reduced_motion);
        app.global_settings.record_startup_preferences(&preferences);
        app.install_global_preferences(preferences);
        app.restore_project_panel(restored_browser_state.as_ref());
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.primary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                if let Some(palette) = host.take_page("ui-palette-view") {
                    host.merge_page_into(
                        "ui-hierarchy-view",
                        palette,
                        eui_components::SideBarViewPlacement::Bottom,
                    );
                }
            },
        );
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.primary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                if let Some(library) = host.take_page("blueprint-library-view") {
                    host.merge_page_into(
                        "blueprint-hierarchy-view",
                        library,
                        eui_components::SideBarViewPlacement::Bottom,
                    );
                }
            },
        );
        app.declarative.runtime_mut().scene_mut().with_widget_mut(
            app.ids.secondary_side_bar,
            |widget| {
                let host = widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::SideBarHost>()
                    .unwrap();
                let functions = host
                    .take_page("blueprint-functions")
                    .expect("functions view");
                host.merge_page_into(
                    "blueprint-variables",
                    functions,
                    eui_components::SideBarViewPlacement::Bottom,
                );
                // Declaration editors are only mounted by explicit View commands.
                for key in ["variable-declarations", "function-declarations"] {
                    app.detached_declarations
                        .push(host.remove_page(key).expect("declaration page"));
                }
            },
        );
        app.scene_ui.hierarchy = app
            .hierarchy_views
            .tree_id(crate::hierarchy_views::HierarchyKind::Scene)
            .expect("scene tree");
        app.sync_primary_structure();
        app.refresh_inspector_binding();
        app.sync_command_states();
        app.refresh_scene_ui();
        app.sync_start_page();
        app.declarative.apply_bindings();
        app
    }

    pub(super) fn with_workbench_mut(&mut self, apply: impl FnOnce(&mut Workbench)) -> bool {
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.workbench, |widget| {
                let Some(workbench) = widget.as_any_mut().downcast_mut::<Workbench>() else {
                    return false;
                };
                apply(workbench);
                true
            })
            .unwrap_or(false)
    }

    pub(super) fn set_status_left(&mut self, text: String) {
        let changed = self
            .declarative
            .runtime()
            .scene()
            .with_widget(self.ids.workbench, |w| {
                w.as_any()
                    .downcast_ref::<Workbench>()
                    .is_some_and(|workbench| workbench.chrome().status_left != text)
            })
            .unwrap_or(false);
        if changed {
            self.declarative
                .runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(self.ids.workbench, |w| {
                    w.as_any_mut()
                        .downcast_mut::<Workbench>()
                        .unwrap()
                        .set_status_left(text);
                });
        }
    }

    pub(super) fn reset_global_activity(&mut self) -> bool {
        let key = Self::hierarchy_key(
            self.structure_editor
                .unwrap_or(crate::editor_registry::EditorKind::Scene),
        );
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut(self.ids.activity_bar, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<ActivityBar>()
                    .is_some_and(|activity| activity.set_active_key(Some(key)))
            })
            .unwrap_or(false)
    }
}

impl Default for CellEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl CellEditorIds {
    pub(super) fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellEditor".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        Ok(Self {
            #[cfg(all(test, not(target_arch = "wasm32")))]
            application_layers: id("application-layers")?,
            effect_binding_modal: id("effect-binding-modal")?,
            workbench: id("workbench")?,
            activity_bar: id("activity-bar")?,
            primary_side_bar: id("primary-side-bar")?,
            secondary_side_bar: id("secondary-side-bar")?,
            panel: id("panel-host")?,
            project_browser: id("project-browser")?,
            #[cfg(all(test, not(target_arch = "wasm32")))]
            editor_focus_target: id("editor-document-grid")?,
            start_page_layer: id("start-page-layer")?,
            start_page: id("start-page")?,
            title_menu: id("title-menu")?,
            project_modal: id("project-modal")?,
            project_settings_modal: id("project-settings-modal")?,
            effect_alias_modal: id("effect-alias-modal")?,
            effect_alias_label: id("effect-alias-label")?,
            effect_alias_choice: id("effect-alias-choice")?,
            effect_alias_next: id("effect-alias-next")?,
            effect_alias_cancel: id("effect-alias-cancel")?,
            global_settings: global_settings::GlobalSettingsIds::from_output(output)?,
            project_switch_modal: id("project-switch-modal")?,
            debugger_panel: id("runtime-debugger-panel")?,
            behavior_reuse_panel: id("behavior-reuse-panel")?,
            blueprint_variables_panel: id("blueprint-variables-panel")?,
            blueprint_functions_panel: id("blueprint-functions-panel")?,
            variable_declarations_panel: id("variable-declarations-panel")?,
            function_declarations_panel: id("function-declarations-panel")?,
            function_library_panel: id("function-library-panel")?,
            ui_test_layer: id("ui-test-layer")?,
            ui_resource_author_panel: id("ui-resource-author-panel")?,
            project_name_input: id("project-name-input")?,
            #[cfg(any(test, target_arch = "wasm32"))]
            project_list: id("project-list")?,
            #[cfg(target_arch = "wasm32")]
            project_dialog_cancel: id("project-dialog-cancel")?,
            #[cfg(target_arch = "wasm32")]
            project_dialog_confirm: id("project-dialog-confirm")?,
        })
    }
}
