//! `UiAuthorViews` 的模式切换、工具栏、缩放适应、属性检查器提交与预览自动化控制。

use super::*;

impl UiAuthorViews {
    pub fn preview_label_text(&self, target: UiNodeId) -> Option<String> {
        let state = self.state.borrow();
        let node = state.document.as_ref()?.nodes.get(&target)?;
        let preview = state.preview.as_ref()?;
        let widget = preview.build_output().id(&node.name)?;
        preview
            .scene()
            .with_widget(widget, |w| {
                w.as_any()
                    .downcast_ref::<eui::Label>()
                    .map(|label| label.text().to_string())
            })
            .flatten()
    }
    pub fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(State {
                plot: PlotState::default(),
                canvas: CanvasViewportState::default(),
                preview_input: PreviewInputState::default(),
                resources: AuthorResources::default(),
                chrome: AuthorChromeState::default(),
                document: None,
                author_cursor: None,
                revision: 0,
                author_target_generation: 0,
                selected: None,
                selected_nodes: vec![],
                read_only: false,
                busy: false,
                actions: vec![],
                mode: UiAuthorMode::Design,
                surface: UiAuthorSurface::Layout,
                preview: None,
                preview_awaits_viewport: false,
                inspector_number_preview: None,
                error: None,
                host_error: None,
                preset_keep_rect: true,
                epoch: 1,
                inspector: UiInspectorProjection::default(),
                input_actions: UiAuthorInputActions::default(),
            })),
        }
    }
    pub fn canvas_widget(&self) -> eui::WidgetRef {
        Box::new(AuthorView::new(Kind::Canvas, self.state.clone()))
    }

    pub fn grid_image(&self) -> eui::ExternalImageId {
        self.state.borrow().chrome.grid_image
    }

    pub fn enable_gpu_grid(&self) {
        let mut state = self.state.borrow_mut();
        if !state.chrome.gpu_grid_enabled.replace(true) {
            state.chrome.canvas_paint_epoch = state.chrome.canvas_paint_epoch.wrapping_add(1);
        }
    }

    pub fn painted_canvas_grid(&self) -> Option<PaintedUiCanvasGrid> {
        self.state.borrow().chrome.painted_canvas_grid.get()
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
        state.inspector_number_preview = None;
        state.set_inspector_draft(&[]);
        state.inspector.structure();
        state.author_target_generation = state.author_target_generation.wrapping_add(1);
        state.canvas.interaction_generation = state.canvas.interaction_generation.wrapping_add(1);
        state.canvas.pan_inertia.cancel();
        AuthorView::clear_preview_interaction(&mut state);
        state.epoch = state.epoch.wrapping_add(1);
        true
    }

    /// 仅退役画布 Draft 和预览交互，保留已确认的动作队列。
    pub fn cancel_canvas_drafts(&self, scene: &mut eui::UiScene) {
        {
            let mut s = self.state.borrow_mut();
            s.inspector_number_preview = None;
            s.set_inspector_draft(&[]);
        }
        let ids = self.state.borrow().chrome.view_ids.clone();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<AuthorView>()
                    && Rc::ptr_eq(&view.state, &self.state)
                    && matches!(view.kind, Kind::Canvas)
                {
                    view.interaction.clear();
                    view.last_primary_click = None;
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
            show_layout_bounds: state.canvas.show_layout_bounds,
            canvas_size_label: match state.canvas.size_mode {
                UiCanvasSizeMode::Fullscreen => "全屏 ▾".into(),
                UiCanvasSizeMode::Fixed { width, height } => format!("{width}×{height} ▾"),
            },
        }
    }

    pub fn toggle_layout_bounds(&self) {
        let mut state = self.state.borrow_mut();
        state.canvas.show_layout_bounds = !state.canvas.show_layout_bounds;
        state.epoch = state.epoch.wrapping_add(1);
    }

    pub fn set_show_layout_bounds(&self, enabled: bool) {
        let mut state = self.state.borrow_mut();
        if state.canvas.show_layout_bounds != enabled {
            state.canvas.show_layout_bounds = enabled;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    pub fn selected_nodes(&self) -> Vec<UiNodeId> {
        self.state.borrow().selected_nodes.clone()
    }

    pub fn canvas_size_mode(&self) -> UiCanvasSizeMode {
        self.state.borrow().canvas.size_mode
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
        self.state.borrow().canvas.zoom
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
        fit_canvas_state(&mut state)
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
        self.state.borrow_mut().chrome.inspector_name_input = id;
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
            .plot
            .catalog
            .as_ref()
            .is_some_and(|(old, value)| *old == token && **value == *catalog)
        {
            return true;
        }
        state.inspector.structure();
        state.plot.catalog = Some((token, catalog));
        state.plot.catalog_error = None;
        state.plot.draft = None;
        state.epoch = state.epoch.wrapping_add(1);
        true
    }
    pub fn clear_plot_function_catalog(&self) {
        let mut state = self.state.borrow_mut();
        let catalog = state.plot.catalog.take();
        let error = state.plot.catalog_error.take();
        if catalog.is_some() || error.is_some() {
            state.inspector.structure();
            state.plot.draft = None;
            state.epoch = state.epoch.wrapping_add(1);
        }
    }
    pub fn has_plot_function_catalog(&self, token: u64) -> bool {
        let state = self.state.borrow();
        state
            .plot
            .catalog
            .as_ref()
            .is_some_and(|(current, catalog)| {
                *current == token && state.selected == Some(catalog.target)
            })
    }
    pub fn set_plot_catalog_error(&self, error: String) {
        let mut state = self.state.borrow_mut();
        if state.plot.catalog_error.as_ref() != Some(&error) {
            state.inspector.structure();
            state.plot.catalog = None;
            state.plot.draft = None;
            state.plot.catalog_error = Some(error);
            state.epoch = state.epoch.wrapping_add(1);
        }
    }

    /// Inspector InputNumber 拖动期间更新暂态 UI 画布预览；不修改作者文档、不入动作队列。
    pub fn preview_inspector_number_field(
        &self,
        lease: &UiInspectorLease,
        field_key: &str,
        value: f64,
    ) -> bool {
        if !value.is_finite() {
            return false;
        }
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
            return false;
        }
        let Some(doc) = s.document.clone() else {
            return false;
        };
        let value_str = value.to_string();
        let viewport = s.canvas.viewport;
        if let Some(slot_key) = field_key.strip_prefix("slot.") {
            let Some(edits) = s
                .selected_nodes
                .iter()
                .map(|node| {
                    let slot = doc.layout(*node)?;
                    Some((
                        *node,
                        ui_editor::slot_inspector::parse_slot_field(*slot, slot_key, &value_str)?,
                    ))
                })
                .collect::<Option<Vec<_>>>()
                .filter(|edits| !edits.is_empty())
            else {
                return false;
            };
            let revision = s.revision;
            if let Some(active) = s.inspector_number_preview.as_mut()
                && active.revision == revision
                && active.preview.apply_layout_slots(&edits, viewport).is_ok()
            {
                active.submitted = false;
                s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
                return true;
            }
            let mut candidate = (*doc).clone();
            if candidate
                .set_layouts(edits, &s.resources.registry, LayoutBudget::default())
                .is_err()
            {
                return false;
            }
            let Ok(mut preview) = LayoutPreview::build_with_shared_resources_and_theme(
                &candidate,
                s.revision,
                &s.resources.registry,
                LayoutBudget::default(),
                s.resources.font.clone(),
                s.resources.images.clone(),
                s.resources.theme,
            ) else {
                return false;
            };
            if preview.arrange(viewport).is_err() {
                return false;
            }
            s.inspector_number_preview = Some(InspectorNumberPreview {
                revision: s.revision,
                preview,
                submitted: false,
            });
            s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
            return true;
        }
        let attr_key = if let Some(key) = field_key.strip_prefix("attribute.") {
            Some(key.to_owned())
        } else if field_key == "container.columns" {
            let columns = value_str.trim().parse::<u32>().ok();
            if columns.is_some_and(|c| (1..=65536).contains(&c)) {
                Some("columns".to_owned())
            } else {
                return false;
            }
        } else {
            None
        };
        let Some(attr_key) = attr_key else {
            return false;
        };
        let targets = if s.selected_nodes.is_empty() {
            vec![lease.selected]
        } else {
            s.selected_nodes.clone()
        };
        let mut candidate = (*doc).clone();
        let mut updated_nodes = Vec::with_capacity(targets.len());
        for target in targets {
            let Some(node) = doc.nodes.get(&target) else {
                return false;
            };
            if field_key.starts_with("attribute.")
                && !crate::inspector_schema::attribute_is_supported(
                    &s.resources.registry,
                    &node.tag,
                    &attr_key,
                )
            {
                return false;
            }
            let Ok(delta) = ui_editor::LayoutPropertyDelta::prepare(
                &candidate,
                target,
                ui_editor::LayoutProperty::Attribute(attr_key.clone()),
                ui_editor::LayoutPropertyValue::Attribute(Some(value_str.clone())),
            ) else {
                return false;
            };
            if delta.apply(&mut candidate).is_err() {
                return false;
            }
            if let Some(updated) = candidate.nodes.get(&target) {
                updated_nodes.push(updated.clone());
            }
        }
        let revision = s.revision;
        let State {
            inspector_number_preview,
            resources: AuthorResources { registry, .. },
            chrome,
            ..
        } = &mut *s;
        if let Some(active) = inspector_number_preview.as_mut()
            && active.revision == revision
            && active
                .preview
                .apply_attribute_preview(&updated_nodes, &attr_key, registry, viewport)
                .is_ok()
        {
            active.submitted = false;
            chrome.canvas_paint_epoch = chrome.canvas_paint_epoch.wrapping_add(1);
            return true;
        }
        let Ok(mut preview) = LayoutPreview::build_with_shared_resources_and_theme(
            &candidate,
            s.revision,
            &s.resources.registry,
            LayoutBudget::default(),
            s.resources.font.clone(),
            s.resources.images.clone(),
            s.resources.theme,
        ) else {
            return false;
        };
        if preview.arrange(viewport).is_err() {
            return false;
        }
        s.inspector_number_preview = Some(InspectorNumberPreview {
            revision: s.revision,
            preview,
            submitted: false,
        });
        s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
        true
    }

    /// 清除 Inspector InputNumber 拖动暂态预览并恢复权威预览。
    pub fn clear_inspector_number_preview(&self) {
        let mut s = self.state.borrow_mut();
        if s.inspector_number_preview.take().is_some() {
            s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
        }
    }

    /// 清除已进入待提交状态的 Inspector 数值预览（如同步完成或同步拒绝时）。
    pub fn clear_submitted_inspector_number_preview(&self) {
        let mut s = self.state.borrow_mut();
        if s.inspector_number_preview
            .as_ref()
            .is_some_and(|preview| preview.submitted)
        {
            s.inspector_number_preview = None;
            s.chrome.canvas_paint_epoch = s.chrome.canvas_paint_epoch.wrapping_add(1);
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
            s.inspector_number_preview = None;
            return Ok(false);
        }
        let action: Result<Option<UiAuthorAction>, String> = match field_key {
            key if key.starts_with("plot.") => {
                s.inspector_number_preview = None;
                let action = plot_bindings::submit(&mut s, key, value)?;
                s.inspector.structure();
                if let Some(action) = action {
                    s.actions.push(action);
                }
                return Ok(true);
            }
            "anchor.preset_mode" => {
                s.inspector_number_preview = None;
                s.preset_keep_rect = !s.preset_keep_rect;
                s.inspector
                    .record(UiInspectorChange::Fields(vec!["anchor.preset_mode".into()]));
                s.epoch = s.epoch.wrapping_add(1);
                return Ok(true);
            }
            "widget.parent" => reparent_command(&s, value).map(Some),
            "anchor.preset" | "slot.width_unit" | "slot.height_unit" => {
                let label = match field_key {
                    "anchor.preset" => "锚点预设",
                    "slot.width_unit" => "宽度单位",
                    _ => "高度单位",
                };
                lower_layout_tool(&s, label, value, lease.geometry).map(|edits| {
                    Some(UiAuthorAction::SetSlots {
                        edits,
                        revision: s.revision,
                        generation: lease.geometry,
                    })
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
                property_edit(label, value)
                    .ok_or_else(|| "字段格式无效；原值未变".to_owned())
                    .map(|(property, value)| {
                        Some(UiAuthorAction::SetProperty {
                            node: lease.selected,
                            revision: s.revision,
                            property,
                            value,
                        })
                    })
            }
            key if key.starts_with("attribute.") => attribute_edits(&s, key, Some(value)).map(
                |edits| {
                    Some(UiAuthorAction::SetProperties {
                        edits,
                        revision: s.revision,
                    })
                },
            ),
            key if let Some(slot_key) = key.strip_prefix("slot.") => {
                let doc = s.document.as_ref().ok_or_else(|| "未打开 UI 文档".to_owned());
                doc.and_then(|doc| {
                    s.selected_nodes
                        .iter()
                        .map(|node| {
                            let slot = doc.layout(*node)?;
                            Some((
                                *node,
                                ui_editor::slot_inspector::parse_slot_field(
                                    *slot, slot_key, value,
                                )?,
                            ))
                        })
                        .collect::<Option<Vec<_>>>()
                        .filter(|edits| !edits.is_empty())
                        .ok_or_else(|| "字段格式或布局数值无效；所有选中项均保持原值".to_owned())
                        .map(|edits| {
                            Some(UiAuthorAction::SetSlots {
                                edits,
                                revision: s.revision,
                                generation: None,
                            })
                        })
                })
            }
            _ => {
                s.inspector_number_preview = None;
                return Ok(false);
            }
        };
        match action {
            Ok(Some(action)) => {
                let revision = s.revision;
                if let Some(preview) = s.inspector_number_preview.as_mut() {
                    if preview.revision == revision {
                        preview.submitted = true;
                    } else {
                        s.inspector_number_preview = None;
                    }
                }
                s.actions.push(action);
                s.epoch = s.epoch.wrapping_add(1);
                Ok(true)
            }
            Ok(None) => {
                s.inspector_number_preview = None;
                Ok(true)
            }
            Err(error) => {
                s.inspector_number_preview = None;
                Err(error)
            }
        }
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
        if state.resources.theme_signature == signature {
            return Ok(false);
        }
        theme.validate().map_err(|error| error.to_string())?;
        if let Some(preview) = &mut state.preview {
            preview
                .set_theme(theme)
                .map_err(|error| error.to_string())?;
        }
        // 属性拖动或等待回执期间，画布展示的是这棵临时预览树。
        if let Some(draft) = &mut state.inspector_number_preview {
            draft
                .preview
                .set_theme(theme)
                .map_err(|error| error.to_string())?;
        }
        state.resources.theme = theme;
        state.resources.theme_signature = signature;
        state.epoch = state.epoch.wrapping_add(1);
        Ok(true)
    }

    /// 观察真实 Host 激活状态，不主动激活操作系统窗口。
    pub fn set_preview_host_window_focused(&self, focused: bool) {
        let mut state = self.state.borrow_mut();
        if state.preview_input.host_window_focused != focused {
            state.preview_input.host_window_focused = focused;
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
        (state.canvas.bounds, state.canvas.pan, state.canvas.zoom)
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
            || state.canvas.bounds.width() <= 0.0
            || state.canvas.bounds.height() <= 0.0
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
        state.preview_input.host_window_focused = host_window_focused;
        if transfers_focus {
            state.preview_input.focused = true;
        }
        state.collect_platform(frame);
        state.epoch = state.epoch.wrapping_add(1);
        Ok(())
    }

    pub fn canvas_widget_id(&self, scene: &eui::UiScene) -> Option<WidgetId> {
        self.state.borrow().chrome.view_ids.iter().copied().find(|id| {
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
                    if let Some(canvas) = widget.as_any_mut().downcast_mut::<AuthorView>() {
                        canvas.local_dirty = true;
                    }
                })
                .is_some()
        })
    }

    /// 观察画布局部交互草稿。属性输入草稿由 `UiWidgetInspector` 检查。
    pub fn has_unconfirmed_canvas_draft(&self, scene: &eui::UiScene) -> bool {
        self.state.borrow().chrome.view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            Rc::ptr_eq(&view.state, &self.state)
                                && matches!(view.kind, Kind::Canvas)
                                && (view.interaction.drag().is_some()
                                    || view.interaction.reorder_drag().is_some_and(|d| d.active)
                                    || view.transient.is_some())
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
        self.state.borrow().chrome.view_ids.iter().any(|id| {
            scene
                .with_widget(*id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<AuthorView>()
                        .is_some_and(|view| {
                            view.interaction.drag().is_some()
                                || view.interaction.reorder_drag().is_some()
                                || view.interaction.inline_text_edit().is_some()
                        })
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
            state.chrome.inspector_name_input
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

#[cfg(test)]
mod number_preview_tests {
    use super::*;
    use ui_editor::layout_document::{StoredLength, UiLayoutNode};

    fn setup_views() -> (UiAuthorViews, UiNodeId, UiInspectorLease) {
        let views = UiAuthorViews::new();
        let registry = ui_editor::layout_document::author_registry();
        let mut doc = LayoutDocument::new("PreviewTest", UiLayoutNode::new("Canvas"));
        let mut label = UiLayoutNode::new("Label");
        label.name = "title".into();
        label.text = "Hello".into();
        let node = doc
            .add_node(
                doc.root,
                0,
                label,
                StoredSlot::Canvas {
                    x: 20.0,
                    y: 30.0,
                    width: StoredLength::Pixels(120.0),
                    height: StoredLength::Pixels(40.0),
                    z_index: 0,
                },
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        views.set_document(Some(Arc::new(doc)), 1);
        views.set_selection(Some(node));
        let lease = UiInspectorLease {
            revision: 1,
            selected: node,
            selected_nodes: vec![node],
            geometry: views.geometry_generation(),
        };
        (views, node, lease)
    }

    #[test]
    fn theme_switch_updates_the_visible_number_draft_in_place() {
        let (views, node, lease) = setup_views();
        let draft = || {
            let state = views.state.borrow();
            let preview = &state.inspector_number_preview.as_ref().unwrap().preview;
            let geometry = preview.geometry().unwrap();
            (
                preview.scene().theme().mode,
                geometry.generation,
                geometry.nodes[&node].actual_bounds,
            )
        };
        assert!(views.preview_inspector_number_field(&lease, "slot.canvas.x", 20.0));
        let (_, _, original) = draft();
        assert!(views.preview_inspector_number_field(&lease, "slot.canvas.x", 88.0));
        let (_, generation, bounds) = draft();
        assert!(views.set_theme(eui::Theme::light()).unwrap());
        let (mode, current, updated) = draft();
        assert_eq!(mode, eui::ThemeMode::Light);
        assert!(current.same_instance(generation));
        assert_eq!(updated, bounds);
        // 实际位置包含 Canvas 内边距，槽位置从 20 改为 88。
        assert_eq!(updated.min.x - original.min.x, 88.0 - 20.0);
        assert!(views.drain_actions().is_empty());
    }

    #[test]
    fn number_preview_updates_canvas_only_and_survives_submit_busy_without_flash_back() {
        let (views, _node, lease) = setup_views();
        let epoch_before = views.state.borrow().epoch;
        let canvas_epoch_before = views.state.borrow().chrome.canvas_paint_epoch;

        assert!(views.preview_inspector_number_field(&lease, "slot.canvas.x", 88.0));
        assert_eq!(views.state.borrow().epoch, epoch_before);
        assert!(views.state.borrow().chrome.canvas_paint_epoch > canvas_epoch_before);
        let first_gen = views
            .state
            .borrow()
            .inspector_number_preview
            .as_ref()
            .unwrap()
            .preview
            .geometry()
            .unwrap()
            .generation;

        // 第二次拖动原地更新，不重建预览树，也不触发外层面板刷新。
        assert!(views.preview_inspector_number_field(&lease, "slot.canvas.x", 120.0));
        assert_eq!(views.state.borrow().epoch, epoch_before);
        let second_gen = views
            .state
            .borrow()
            .inspector_number_preview
            .as_ref()
            .unwrap()
            .preview
            .geometry()
            .unwrap()
            .generation;
        assert!(first_gen.same_instance(second_gen));

        // 提交后标记为 submitted，busy(true) 期间保持预览避免回闪。
        assert_eq!(
            views.submit_inspector_field(lease.clone(), "slot.canvas.x", "120"),
            Ok(true)
        );
        assert!(
            views
                .state
                .borrow()
                .inspector_number_preview
                .as_ref()
                .is_some_and(|p| p.submitted)
        );
        views.set_busy(true);
        assert!(
            views
                .state
                .borrow()
                .inspector_number_preview
                .as_ref()
                .is_some_and(|p| p.submitted)
        );

        // 异步拒绝/结束且无新文档时，set_busy(false) 自动清理已提交预览。
        views.set_busy(false);
        assert!(views.state.borrow().inspector_number_preview.is_none());
    }

    #[test]
    fn attribute_number_preview_updates_in_place_without_rebuilding_preview_tree() {
        let (views, _node, lease) = setup_views();
        let epoch_before = views.state.borrow().epoch;

        assert!(views.preview_inspector_number_field(&lease, "attribute.font-size", 18.0));
        assert_eq!(views.state.borrow().epoch, epoch_before);
        let first_gen = views
            .state
            .borrow()
            .inspector_number_preview
            .as_ref()
            .unwrap()
            .preview
            .geometry()
            .unwrap()
            .generation;

        assert!(views.preview_inspector_number_field(&lease, "attribute.font-size", 24.0));
        assert_eq!(views.state.borrow().epoch, epoch_before);
        let second_gen = views
            .state
            .borrow()
            .inspector_number_preview
            .as_ref()
            .unwrap()
            .preview
            .geometry()
            .unwrap()
            .generation;
        assert!(first_gen.same_instance(second_gen));
    }
}
