//! `UiAuthorViews` 的模式切换、工具栏、缩放适应、属性检查器提交与预览自动化控制。

use super::*;

impl UiAuthorViews {
    pub fn preview_label_text(&self, target: UiNodeId) -> Option<String> {
        let state = self.state.borrow();
        let node = state.document.as_ref()?.nodes.get(&target)?;
        let preview = state.preview.as_ref()?;
        let widget = preview.build_output().id(&node.name)?;
        preview.scene().with_widget(widget, |w| {
            w.as_any()
                .downcast_ref::<eui::Label>()
                .unwrap()
                .text()
                .to_string()
        })
    }
    pub fn new() -> Self {
        let registry = ui_editor::layout_document::author_registry();
        let palette = ui_editor::layout_document::author_widget_tags(&registry);
        Self {
            state: Rc::new(RefCell::new(State {
                plot_draft: None,
                plot_catalog: None,
                plot_catalog_error: None,
                document: None,
                author_cursor: None,
                revision: 0,
                author_target_generation: 0,
                palette_parent_cache: Cell::new(None),
                selected: None,
                selected_nodes: vec![],
                read_only: false,
                busy: false,
                actions: vec![],
                mode: UiAuthorMode::Design,
                surface: UiAuthorSurface::Layout,
                preview: None,
                preview_awaits_viewport: false,
                registry,
                theme: eui::Theme::default(),
                theme_signature: format!("{:?}", eui::Theme::default()),
                viewport: Vec2::new(800., 600.),
                canvas_size_mode: UiCanvasSizeMode::Fullscreen,
                show_layout_bounds: false,
                canvas_wheel_routed: false,
                pan: canvas_ruler_offset(UiAuthorMode::Design),
                pan_inertia: math::PanInertia::default(),
                zoom: 1.,
                canvas_interaction_generation: 0,
                error: None,
                host_error: None,
                preset_keep_rect: true,
                palette,
                epoch: 1,
                canvas_paint_epoch: 0,
                view_ids: vec![],
                inspector_name_input: None,
                inspector: UiInspectorProjection::default(),
                preview_pointer: None,
                preview_modifiers: eui::UiModifiers::default(),
                preview_focused: false,
                preview_host_window_focused: false,
                platform: eui::UiFrame::default(),
                input_actions: UiAuthorInputActions::default(),
                completions: vec![],
                canvas_origin: Vec2::ZERO,
                canvas_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
                canvas_viewport_known: false,
                font: Rc::new(RefCell::new(eui::FontAtlas::default())),
                images: Rc::new(RefCell::new(eui::UiTextureAtlas::default())),
            })),
        }
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(AuthorView::new(Kind::Canvas, self.state.clone()))
    }

    pub fn mode(&self) -> UiAuthorMode {
        self.state.borrow().mode
    }

    pub fn surface(&self) -> UiAuthorSurface {
        self.state.borrow().surface
    }

    /// 与 Design/Preview 正交的作者表面导航，不确认或取消已发送的 Project 请求。
    pub fn set_surface(&self, surface: UiAuthorSurface) -> bool {
        let mut state = self.state.borrow_mut();
        if state.surface == surface {
            return false;
        }
        state.surface = surface;
        state.set_inspector_draft(&[]);
        state.inspector.structure();
        state.author_target_generation = state.author_target_generation.wrapping_add(1);
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
        state.pan_inertia.cancel();
        AuthorView::clear_preview_interaction(&mut state);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 仅退役画布 Draft 和预览交互，保留已确认的动作队列。
    pub fn cancel_canvas_drafts(&self, scene: &mut eui::UiScene) {
        self.state.borrow_mut().set_inspector_draft(&[]);
        let ids = self.state.borrow().view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>()
                    && Rc::ptr_eq(&view.state, &self.state)
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.drag = None;
                    view.clear_transient();
                    view.local_dirty = true;
                }
            });
        }
    }

    pub fn request_event_handler(&self, intent: UiEventHandlerIntent) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        let document = state.document.as_ref().ok_or("UI 作者文档未加载")?;
        if state.surface != UiAuthorSurface::Layout || state.mode != UiAuthorMode::Design {
            return Err("当前界面不可创建处理逻辑".into());
        }
        if document.root != intent.root
            || state.revision != intent.revision
            || state.selected.unwrap_or(document.root) != intent.target.unwrap_or(document.root)
            || state.selected_nodes.len() > 1
        {
            return Err("事件入口的原目标或作者版本已变化".into());
        }
        let event = behavior_events(document, intent.target)
            .into_iter()
            .find(|event| event.host_event == intent.host_event)
            .ok_or("目标不支持该事件")?;
        if (intent.action != UiEventHandlerAction::Ensure
            || !event.has_handler && !event.shared_source)
            && (state.read_only || state.busy)
        {
            return Err("当前界面不可创建处理逻辑".into());
        }
        if !event.has_handler && !event.runtime_supported {
            return Err(event
                .runtime_note
                .unwrap_or_else(|| "事件安全宿主尚未接通".into()));
        }
        state
            .actions
            .push(UiAuthorAction::EnsureEventHandler(intent));
        Ok(true)
    }

    pub fn is_design_mode(&self) -> bool {
        self.mode() == UiAuthorMode::Design
    }

    /// 通过现有生命周期切换此文档的呈现模式。
    /// 模式切换属于视图操作，作者文档只读或繁忙时也可执行。
    /// Host 调用本入口前必须校验捕获的 TitleBar 目标。
    pub fn activate_titlebar_mode(&self, mode: UiAuthorMode) -> bool {
        self.state.borrow_mut().toolbar_activate(match mode {
            UiAuthorMode::Design => 0,
            UiAuthorMode::Preview => 1,
        });
        true
    }

    pub fn toolbar_state(&self) -> UiAuthorToolbarState {
        let state = self.state.borrow();
        UiAuthorToolbarState {
            save_enabled: state.toolbar_save_enabled(),
            show_layout_bounds: state.show_layout_bounds,
            canvas_size_label: match state.canvas_size_mode {
                UiCanvasSizeMode::Fullscreen => "全屏 ▾".into(),
                UiCanvasSizeMode::Fixed { width, height } => format!("{width}×{height} ▾"),
            },
        }
    }

    pub fn toggle_layout_bounds(&self) {
        let mut state = self.state.borrow_mut();
        state.show_layout_bounds = !state.show_layout_bounds;
        state.epoch = state.epoch.wrapping_add(1);
    }

    pub fn canvas_size_mode(&self) -> UiCanvasSizeMode {
        self.state.borrow().canvas_size_mode
    }

    pub fn set_canvas_size_mode(&self, mode: UiCanvasSizeMode) -> bool {
        let mut state = self.state.borrow_mut();
        set_viewport_mode(&mut state, mode)
    }

    /// 对当前多选控件执行对齐或等距分布，产出单笔原子 `UiAuthorAction::SetSlots`。
    pub fn align_selection(&self, op: UiAlignOp) -> bool {
        let mut state = self.state.borrow_mut();
        apply_align_selection(&mut state, op)
    }

    pub fn zoom_factor(&self) -> f32 {
        self.state.borrow().zoom
    }

    /// 设置绝对缩放比例，保持画布中心对应的文档位置不动。
    /// 无效比例直接拒绝，不改变作品或视图状态。
    pub fn set_zoom_factor(&self, zoom: f32) -> bool {
        if !zoom.is_finite() || !(0.1..=8.0).contains(&zoom) {
            return false;
        }
        let mut state = self.state.borrow_mut();
        set_view_zoom(&mut state, zoom);
        true
    }

    /// 将宿主尺寸的根或选定的固定查看框适配到可见区域，不修改作品。
    pub fn fit_canvas(&self) -> bool {
        let mut state = self.state.borrow_mut();
        // 标尺覆盖设计画布的顶部和左侧；在剩余客户区内适配并居中，
        // 使用与渲染一致的局部平移。
        let inset = canvas_ruler_offset(state.mode);
        let available =
            Vec2::new(state.canvas_bounds.width(), state.canvas_bounds.height()) - inset;
        if available.x <= 0.
            || available.y <= 0.
            || state.viewport.x <= 0.
            || state.viewport.y <= 0.
        {
            return false;
        }
        let margin = if state.canvas_size_mode == UiCanvasSizeMode::Fullscreen {
            0.
        } else {
            24.
        };
        // 尺寸为正但极小的客户区可能容不下常规留边。
        let zoom = ((available.x - margin * 2.).max(available.x.min(1.)) / state.viewport.x)
            .min((available.y - margin * 2.).max(available.y.min(1.)) / state.viewport.y)
            .min(8.);
        state.zoom = zoom;
        state.canvas_interaction_generation = state.canvas_interaction_generation.wrapping_add(1);
        state.pan = inset + (available - state.viewport * zoom) * 0.5;
        state.pan_inertia.cancel();
        AuthorView::clear_preview_interaction(&mut state);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// Host 激活动作前重新校验捕获的文档目标。
    /// 保存仍排队原工具使用的同一种绑定修订的作者动作。
    pub fn activate_titlebar_action(&self, action: UiAuthorToolbarAction) -> bool {
        let mut state = self.state.borrow_mut();
        if action == UiAuthorToolbarAction::Save && !state.toolbar_save_enabled() {
            return false;
        }
        state.toolbar_activate(match action {
            UiAuthorToolbarAction::Save => 2,
            UiAuthorToolbarAction::ZoomOut => 3,
            UiAuthorToolbarAction::ZoomIn => 4,
            UiAuthorToolbarAction::CycleCanvasSize => 5,
        });
        true
    }

    pub(crate) fn set_inspector_name_input(&self, id: Option<WidgetId>) {
        self.state.borrow_mut().inspector_name_input = id;
    }

    /// 来自 App 当前 Project 查询租约的只读投影。
    pub fn set_plot_function_catalog(
        &self,
        revision: u64,
        token: u64,
        catalog: Arc<ui_editor::plot_authoring::PlotFunctionCatalog>,
    ) -> bool {
        let mut state = self.state.borrow_mut();
        if state.revision != revision
            || state.selected != Some(catalog.target)
            || !state
                .document
                .as_ref()
                .and_then(|d| d.attachment.as_ref())
                .is_some_and(|a| {
                    a.slot_id == catalog.behavior_slot
                        && a.source.definition_id() == catalog.definition
                })
        {
            return false;
        }
        if state
            .plot_catalog
            .as_ref()
            .is_some_and(|(old, value)| *old == token && **value == *catalog)
        {
            return true;
        }
        state.inspector.structure();
        state.plot_catalog = Some((token, catalog));
        state.plot_catalog_error = None;
        state.plot_draft = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    pub fn clear_plot_function_catalog(&self) {
        let mut state = self.state.borrow_mut();
        let catalog = state.plot_catalog.take();
        let error = state.plot_catalog_error.take();
        if catalog.is_some() || error.is_some() {
            state.inspector.structure();
            state.plot_draft = None;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn has_plot_function_catalog(&self, token: u64) -> bool {
        let state = self.state.borrow();
        state
            .plot_catalog
            .as_ref()
            .is_some_and(|(current, catalog)| {
                *current == token && state.selected == Some(catalog.target)
            })
    }
    pub fn set_plot_catalog_error(&self, error: String) {
        let mut state = self.state.borrow_mut();
        if state.plot_catalog_error.as_ref() != Some(&error) {
            state.inspector.structure();
            state.plot_catalog = None;
            state.plot_draft = None;
            state.plot_catalog_error = Some(error);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn submit_inspector_field(
        &self,
        lease: UiInspectorLease,
        field_key: &str,
        value: &str,
    ) -> Result<bool, String> {
        let mut s = self.state.borrow_mut();
        if s.revision != lease.revision
            || s.selected != Some(lease.selected)
            || s.selected_nodes != lease.selected_nodes
            || s.surface != UiAuthorSurface::Layout
            || s.mode != UiAuthorMode::Design
            || s.read_only
            || s.busy
            || s.inspector_field(field_key, false).is_none()
        {
            return Ok(false);
        }
        let action = match field_key {
            key if key.starts_with("plot.") => {
                let action = plot_bindings::submit(&mut s, key, value)?;
                s.inspector.structure();
                if let Some(action) = action {
                    s.actions.push(action);
                }
                return Ok(true);
            }
            "anchor.preset_mode" => {
                s.preset_keep_rect = !s.preset_keep_rect;
                s.inspector
                    .record(UiInspectorChange::Fields(vec!["anchor.preset_mode".into()]));
                s.epoch = s.epoch.wrapping_add(1);
                return Ok(true);
            }
            "widget.parent" => Some(reparent_command(&s, value)?),
            "anchor.preset" | "slot.width_unit" | "slot.height_unit" => {
                let label = match field_key {
                    "anchor.preset" => "锚点预设",
                    "slot.width_unit" => "宽度单位",
                    _ => "高度单位",
                };
                let edits = lower_layout_tool(&s, label, value, lease.geometry)?;
                Some(UiAuthorAction::SetSlots {
                    edits,
                    revision: s.revision,
                    generation: lease.geometry,
                })
            }
            "widget.name"
            | "widget.text"
            | "widget.visible"
            | "container.cell_size"
            | "container.columns" => {
                let label = match field_key {
                    "widget.name" => "名称",
                    "widget.text" => "文本",
                    "widget.visible" => "可见",
                    "container.cell_size" => "单元尺寸",
                    _ => "容器列数",
                };
                let (property, value) = property_edit(label, value)
                    .ok_or_else(|| "字段格式无效；原值未变".to_owned())?;
                Some(UiAuthorAction::SetProperty {
                    node: lease.selected,
                    revision: s.revision,
                    property,
                    value,
                })
            }
            key if key.starts_with("attribute.") => Some(UiAuthorAction::SetProperties {
                edits: attribute_edits(&s, key, Some(value))?,
                revision: s.revision,
            }),
            key if key.starts_with("slot.") => {
                let slot_key = key.strip_prefix("slot.").unwrap();
                let doc = s.document.as_ref().ok_or("未打开 UI 文档")?;
                let edits = s
                    .selected_nodes
                    .iter()
                    .map(|node| {
                        let slot = doc.layout(*node)?;
                        Some((
                            *node,
                            ui_editor::slot_inspector::parse_slot_field(*slot, slot_key, value)?,
                        ))
                    })
                    .collect::<Option<Vec<_>>>()
                    .filter(|edits| !edits.is_empty())
                    .ok_or_else(|| "字段格式或布局数值无效；所有选中项均保持原值".to_owned())?;
                Some(UiAuthorAction::SetSlots {
                    edits,
                    revision: s.revision,
                    generation: None,
                })
            }
            _ => return Ok(false),
        };
        if let Some(action) = action {
            s.actions.push(action);
            s.epoch = s.epoch.wrapping_add(1);
        }
        Ok(true)
    }

    pub fn reset_inspector_attribute(
        &self,
        lease: UiInspectorLease,
        key: &str,
    ) -> Result<bool, String> {
        let mut state = self.state.borrow_mut();
        if state.revision != lease.revision
            || state.selected != Some(lease.selected)
            || state.selected_nodes != lease.selected_nodes
            || state.surface != UiAuthorSurface::Layout
            || state.mode != UiAuthorMode::Design
            || state.read_only
            || state.busy
        {
            return Ok(false);
        }
        let edits = attribute_edits(&state, key, None)?;
        let revision = state.revision;
        state
            .actions
            .push(UiAuthorAction::SetProperties { edits, revision });
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    pub fn set_theme(&self, theme: eui::Theme) -> Result<bool, String> {
        let signature = format!("{theme:?}");
        let mut state = self.state.borrow_mut();
        if state.theme_signature == signature {
            return Ok(false);
        }
        theme.validate().map_err(|error| error.to_string())?;
        if let Some(preview) = &mut state.preview {
            preview
                .set_theme(theme)
                .map_err(|error| error.to_string())?;
        }
        state.theme = theme;
        state.theme_signature = signature;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// 观察真实 Host 激活状态，不主动激活操作系统窗口。
    pub fn set_preview_host_window_focused(&self, focused: bool) {
        let mut state = self.state.borrow_mut();
        if state.preview_host_window_focused != focused {
            state.preview_host_window_focused = focused;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn observe_preview_automation(
        &self,
    ) -> Result<
        crate::author_preview::automation::PreviewAutomationObservation,
        eui::layout::LayoutError,
    > {
        let state = self.state.borrow();
        if state.document.is_none() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "no author document",
            ));
        }
        if state.error.is_some() || state.host_error.is_some() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview has errors",
            ));
        }
        let preview = state
            .preview
            .as_ref()
            .ok_or_else(|| eui::layout::LayoutError::new("preview", "preview unavailable"))?;
        if !preview
            .geometry()
            .is_some_and(|geometry| geometry.document_revision == state.revision)
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview revision unavailable",
            ));
        }
        preview.observe_automation()
    }

    /// 画布裁剪范围，以及局部平移和绝对逻辑缩放比例。
    pub fn preview_canvas_transform(&self) -> (Rect, Vec2, f32) {
        let state = self.state.borrow();
        (state.canvas_bounds, state.pan, state.zoom)
    }

    pub fn perform_preview_automation(
        &self,
        target: &crate::author_preview::automation::PreviewAutomationTarget,
        action: eui::SemanticsAction,
        host_window_focused: bool,
    ) -> Result<(), eui::layout::LayoutError> {
        let mut state = self.state.borrow_mut();
        if state.surface != UiAuthorSurface::Layout
            || state.mode != UiAuthorMode::Preview
            || state.document.is_none()
            || state.canvas_bounds.width() <= 0.0
            || state.canvas_bounds.height() <= 0.0
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "requires Preview mode and an author document",
            ));
        }
        if state.error.is_some() || state.host_error.is_some() {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview has errors",
            ));
        }
        if !state
            .preview
            .as_ref()
            .and_then(|preview| preview.geometry())
            .is_some_and(|geometry| geometry.document_revision == state.revision)
        {
            return Err(eui::layout::LayoutError::new(
                "preview",
                "preview revision unavailable",
            ));
        }
        let transfers_focus = action != eui::SemanticsAction::ScrollIntoView;
        let frame = state
            .preview
            .as_mut()
            .ok_or_else(|| eui::layout::LayoutError::new("preview", "preview unavailable"))?
            .perform_automation_with_host_focus(target, action, host_window_focused)?;
        state.preview_host_window_focused = host_window_focused;
        if transfers_focus {
            state.preview_focused = true;
        }
        state.collect_platform(frame);
        state.epoch = state.epoch.wrapping_add(1);
        Ok(())
    }

    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().view_ids.iter().copied().find(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| matches!(view.kind, Kind::Canvas))
                })
                .unwrap_or(false)
        })
    }

    /// 按实时渲染偏好刷新已显示的作者画布，沿用保留布局与其它面板的缓存。
    pub fn request_canvas_repaint(&self, scene: &mut eui::UiScene) -> bool {
        self.canvas_widget_id(scene).is_some_and(|id| {
            scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let canvas = widget.as_any_mut().downcast_mut::<AuthorView>().unwrap();
                    canvas.local_dirty = true;
                })
                .is_some()
        })
    }

    /// 观察画布局部交互草稿。属性输入草稿由 `UiWidgetInspector` 检查。
    pub fn has_unconfirmed_canvas_draft(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            Rc::ptr_eq(&view.state, &self.state)
                                && matches!(view.kind, Kind::Canvas)
                                && (view.drag.is_some() || view.transient.is_some())
                        })
                })
                .unwrap_or(false)
        })
    }

    /// 活跃的临时作者交互优先于空闲选择命令。
    pub fn has_active_edit(&self, scene: &eui::UiScene) -> bool {
        if scene.focused_widget().is_some_and(|id| {
            scene
                .with_widget(id, |widget| widget.as_any().is::<eui::TextInput>())
                .unwrap_or(false)
        }) {
            return true;
        }
        self.state.borrow().view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| view.drag.is_some())
                })
                .unwrap_or(false)
        })
    }

    pub fn begin_rename(&self, scene: &mut eui::UiScene) -> bool {
        let name_input = {
            let state = self.state.borrow();
            if state.surface != UiAuthorSurface::Layout
                || state.mode != UiAuthorMode::Design
                || state.read_only
                || state.busy
                || state.selected_nodes.len() != 1
            {
                return false;
            }
            state.inspector_name_input
        };
        if let Some(id) = name_input
            && scene
                .with_widget_mut_preserving_structure(id, |widget| {
                    let input = widget.as_any_mut().downcast_mut::<eui::TextInput>()?;
                    if input.bounds().width() <= 0. || input.bounds().height() <= 0. {
                        return None;
                    }
                    input.select_all();
                    Some(())
                })
                .flatten()
                .is_some()
        {
            scene.request_focus(id);
            return true;
        }
        false
    }

}
