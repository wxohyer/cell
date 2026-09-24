use std::{cell::RefCell, rc::Rc, time::Duration};

use blueprint::{ExecutionContext, Executor, FlowExecution, FlowStatus, ScreenMessage};
use blueprint_editor::{
    BlueprintEditor, BlueprintNode, CompiledBlueprint, NodeCategory, NodeId, NodeProperty,
    NodeTemplate, PinDirection, PinType, PrintStringColor, RunState,
};
use cell_graphics::UiMesh;
use eui::{
    DetailsPanel, EventState, FontAtlas, InspectorCategory, InspectorEvent, InspectorProperty,
    InspectorResponse, InspectorValue, Message, MessageConfig, MessageKind, PointerState, Renderer,
    SharedFontAtlas, SharedImageAtlas, StrokeStyle, TextEditState, UiTextureAtlas, Widget,
};
use input::{InputFrame, UiInputEventKind, UiInputKey, UiPointerButton};
use math::{Color32, Rect, Vec2};
use render::{UiGridState, UiGridStyle};

use crate::{
    controls,
    layout::{EditorLayout, contains, rect},
    shape::{BlueprintShapeLayer, template_color},
};

#[derive(Clone, Copy, Debug)]
enum DragState {
    None,
    Node {
        id: NodeId,
        pointer_offset: Vec2,
    },
    Library {
        template: NodeTemplate,
    },
    Wire {
        from_node: NodeId,
        from_pin: usize,
        data_type: PinType,
    },
}

pub struct BlueprintUi {
    vector_registry: cell_icons::IconRegistry,
    vector_cache: cell_graphics::vector_cache::VectorCache,
    pub editor: BlueprintEditor,
    font_atlas: SharedFontAtlas,
    image_atlas: SharedImageAtlas,
    pointer: Option<Vec2>,
    drag: DragState,
    status_message: String,
    title_editing: bool,
    title_draft: String,
    details_panel: DetailsPanel,
    details_node: Option<NodeId>,
    details_pointer_down: bool,
    running: Option<RunningBlueprint>,
    screen_messages: Message,
}

struct RunningBlueprint {
    compiled: CompiledBlueprint,
    context: ExecutionContext,
    execution: FlowExecution,
}

impl BlueprintUi {
    pub fn new() -> Self {
        let font = FontAtlas::default();
        let mut details_panel = DetailsPanel::new("Details Panel");
        details_panel.set_subtitle("所选蓝图节点的属性");
        details_panel.set_empty_message("在画布中选择一个节点以查看属性");
        let mut screen_messages = Message::new();
        screen_messages.set_max_count(8);
        screen_messages.set_top(18.0);
        let mut vector_registry = cell_icons::IconRegistry::default();
        let mut pack = cell_icons::builtin::pack().expect("built-in icon manifest");
        // This application currently uses one canvas symbol. Do not normalize the whole UI catalog.
        pack.icons
            .retain(|icon| icon.key == cell_icons::builtin::editor::NODE);
        pack.aliases.clear();
        vector_registry
            .register_pack(pack)
            .expect("built-in node symbol");
        Self {
            vector_registry,
            vector_cache: cell_graphics::vector_cache::VectorCache::new(1024 * 1024),
            editor: BlueprintEditor::default(),
            font_atlas: Rc::new(RefCell::new(font)),
            image_atlas: UiTextureAtlas::default_shared(),
            pointer: None,
            drag: DragState::None,
            status_message: "已载入示例蓝图 · 拖动节点或从左侧添加新节点".into(),
            title_editing: false,
            title_draft: String::new(),
            details_panel,
            details_node: None,
            details_pointer_down: false,
            running: None,
            screen_messages,
        }
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        Rc::clone(&self.font_atlas)
    }

    /// Rasterize glyphs at the window's device-pixel density while keeping all
    /// Blueprint layout and interaction coordinates in logical pixels.
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> bool {
        self.font_atlas.borrow_mut().set_scale_factor(scale_factor)
    }

    pub fn image_atlas(&self) -> SharedImageAtlas {
        Rc::clone(&self.image_atlas)
    }

    /// Consume the single semantic input snapshot produced for this frame.
    /// Platform events and DPI conversion remain owned by the `input` crate.
    pub fn apply_input(&mut self, input: &InputFrame, size: Vec2) {
        let ui = input.ui();
        for event in ui.events() {
            match &event.kind {
                UiInputEventKind::PointerLeave | UiInputEventKind::WindowFocus(false) => {
                    self.pointer_left()
                }
                UiInputEventKind::PointerMove => {
                    if let Some(position) = event.pointer_position {
                        self.pointer_moved(position, size);
                    }
                }
                UiInputEventKind::PointerButton {
                    button: UiPointerButton::Primary,
                    pressed,
                } => {
                    if let Some(position) = event.pointer_position {
                        self.pointer_moved(position, size);
                    }
                    if *pressed {
                        self.primary_pressed(size, input.bool(controls::DISCONNECT_MODIFIER));
                    } else {
                        self.primary_released(size);
                    }
                }
                UiInputEventKind::Text(text) => self.insert_text(text),
                UiInputEventKind::Key {
                    key: UiInputKey::Backspace,
                    pressed: true,
                    ..
                } => self.backspace(),
                UiInputEventKind::Key {
                    key: UiInputKey::Enter,
                    pressed: true,
                    ..
                } => self.commit_title(),
                _ => {}
            }
        }

        let pan = input.axis2d(controls::PAN_POINTER)
            + input.axis2d(controls::PAN_PIXEL_SCROLL)
            + input.axis2d(controls::PAN_TRACKPAD);
        if pan.length_squared() > f32::EPSILON {
            self.pan_canvas(pan);
        }

        let wheel = input.axis1d(controls::ZOOM_WHEEL);
        if wheel.abs() > f32::EPSILON {
            self.zoom_canvas(2.0_f32.powf(wheel * 0.12), size);
        }
        let pinch = input.axis1d(controls::ZOOM_PINCH);
        if pinch.abs() > f32::EPSILON {
            self.zoom_canvas((1.0 + pinch).clamp(0.5, 1.5), size);
        }

        if input.just_triggered(controls::CANCEL) {
            self.cancel_interaction();
        }
        if input.just_triggered(controls::RUN) && !self.is_title_editing() {
            self.run_blueprint();
        }
        if input.just_triggered(controls::RESET_VIEW) && !self.is_title_editing() {
            self.reset_view();
        }
    }

    pub fn pointer_moved(&mut self, pointer: Vec2, size: Vec2) {
        self.pointer = Some(pointer);
        let layout = EditorLayout::new(size);
        self.screen_messages.set_available_bounds(layout.canvas);
        self.screen_messages.update_interaction(EventState {
            pointer: Some(PointerState {
                position: pointer,
                pressed: false,
                released: false,
            }),
            ..Default::default()
        });
        match self.drag {
            DragState::Node { id, pointer_offset } => {
                let canvas_pointer = self
                    .editor
                    .view
                    .screen_to_canvas(pointer, layout.canvas.min);
                self.editor.move_node(id, canvas_pointer - pointer_offset);
            }
            DragState::None | DragState::Library { .. } | DragState::Wire { .. } => {}
        }
        self.update_details_panel(
            Some(PointerState {
                position: pointer,
                pressed: self.details_pointer_down,
                released: false,
            }),
            None,
        );
    }

    pub fn pointer_left(&mut self) {
        self.pointer = None;
        self.screen_messages
            .update_interaction(EventState::default());
        self.update_details_panel(None, None);
    }

    pub fn primary_pressed(&mut self, size: Vec2, alt_down: bool) {
        let Some(pointer) = self.pointer else {
            return;
        };
        let layout = EditorLayout::new(size);
        self.screen_messages.set_available_bounds(layout.canvas);
        if self.screen_messages.hit_test(pointer) {
            self.screen_messages.update_interaction(EventState {
                pointer: Some(PointerState {
                    position: pointer,
                    pressed: true,
                    released: false,
                }),
                ..Default::default()
            });
            return;
        }

        if !contains(layout.right_panel, pointer) {
            let response = self.details_panel.blur();
            self.apply_details_response(response);
        }

        if self.handle_toolbar_press(pointer, layout) {
            return;
        }

        if contains(layout.left_panel, pointer) {
            if let Some((template, _)) = library_cards(layout)
                .into_iter()
                .find(|(_, bounds)| contains(*bounds, pointer))
            {
                self.drag = DragState::Library { template };
                self.status_message = format!("拖放“{}”到画布", template.title());
            }
            return;
        }

        if contains(layout.right_panel, pointer) {
            self.details_pointer_down = true;
            self.update_details_panel(
                Some(PointerState {
                    position: pointer,
                    pressed: true,
                    released: false,
                }),
                None,
            );
            return;
        }

        if !contains(layout.canvas, pointer) {
            return;
        }

        if alt_down {
            let hit = BlueprintShapeLayer::hit_pin(
                &self.editor,
                layout.canvas,
                pointer,
                PinDirection::Output,
            )
            .or_else(|| {
                BlueprintShapeLayer::hit_pin(
                    &self.editor,
                    layout.canvas,
                    pointer,
                    PinDirection::Input,
                )
            });
            if let Some((node_id, pin_index)) = hit {
                let removed = self
                    .editor
                    .disconnect_pin(node_id, pin_index)
                    .unwrap_or_default();
                self.editor.selected_node = Some(node_id);
                self.drag = DragState::None;
                self.status_message = if removed == 0 {
                    format!("节点 #{node_id} 的端口没有连接")
                } else {
                    format!("已断开节点 #{node_id} 端口的 {removed} 条连接")
                };
                return;
            }
        }

        self.title_editing = false;
        if let Some((node_id, pin_index)) =
            BlueprintShapeLayer::hit_pin(&self.editor, layout.canvas, pointer, PinDirection::Output)
        {
            let data_type = self
                .editor
                .node(node_id)
                .and_then(|node| node.pin(pin_index))
                .map(|pin| pin.data_type)
                .unwrap_or(PinType::Any);
            self.editor.selected_node = Some(node_id);
            self.drag = DragState::Wire {
                from_node: node_id,
                from_pin: pin_index,
                data_type,
            };
            self.status_message = format!("连接 {} 类型端口…", data_type.label());
            return;
        }

        let canvas_pointer = self
            .editor
            .view
            .screen_to_canvas(pointer, layout.canvas.min);
        if let Some(id) = self.editor.select_at(canvas_pointer) {
            let position = self.editor.node(id).map(|node| node.position).unwrap();
            self.drag = DragState::Node {
                id,
                pointer_offset: canvas_pointer - position,
            };
            self.status_message = format!("已选择节点 #{}", id);
        } else {
            self.drag = DragState::None;
            self.status_message = "画布 · 双指滑动平移，捏合缩放".into();
        }
    }

    pub fn primary_released(&mut self, size: Vec2) {
        let drag = self.drag;
        self.drag = DragState::None;
        let Some(pointer) = self.pointer else {
            return;
        };
        let layout = EditorLayout::new(size);
        self.screen_messages.set_available_bounds(layout.canvas);
        if self.screen_messages.hit_test(pointer) {
            self.screen_messages.update_interaction(EventState {
                pointer: Some(PointerState {
                    position: pointer,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            });
            return;
        }
        if self.details_pointer_down {
            self.details_pointer_down = false;
            self.update_details_panel(
                Some(PointerState {
                    position: pointer,
                    pressed: false,
                    released: true,
                }),
                None,
            );
            return;
        }
        match drag {
            DragState::Node { .. } => {
                self.details_node = None;
            }
            DragState::Library { template } if contains(layout.canvas, pointer) => {
                let position = self
                    .editor
                    .view
                    .screen_to_canvas(pointer, layout.canvas.min)
                    - template.default_size() * 0.5;
                let id = self.editor.add_node(template, position);
                self.status_message = format!("已添加 {} · 节点 #{}", template.title(), id);
            }
            DragState::Wire {
                from_node,
                from_pin,
                ..
            } if contains(layout.canvas, pointer) => {
                if let Some((to_node, to_pin)) = BlueprintShapeLayer::hit_pin(
                    &self.editor,
                    layout.canvas,
                    pointer,
                    PinDirection::Input,
                ) {
                    match self.editor.connect(from_node, from_pin, to_node, to_pin) {
                        Ok(()) => {
                            self.status_message =
                                format!("已连接节点 #{} → 节点 #{}", from_node, to_node);
                        }
                        Err(error) => {
                            self.status_message = format!("无法连接端口：{error:?}");
                        }
                    }
                } else {
                    self.status_message = "连接已取消".into();
                }
            }
            DragState::None | DragState::Library { .. } | DragState::Wire { .. } => {}
        }
    }

    pub fn pan_canvas(&mut self, delta: Vec2) {
        self.editor.view.pan_screen(delta);
        self.status_message = format!(
            "画布位置 ({:.0}, {:.0})",
            self.editor.view.origin.x, self.editor.view.origin.y
        );
    }

    pub fn zoom_canvas(&mut self, factor: f32, size: Vec2) {
        let layout = EditorLayout::new(size);
        let focus = self
            .pointer
            .filter(|point| contains(layout.canvas, *point))
            .unwrap_or_else(|| layout.canvas.min + layout.canvas.size() * 0.5);
        self.editor.view.zoom_at(focus, layout.canvas.min, factor);
        self.status_message = format!("画布缩放 {}%", (self.editor.view.zoom * 100.0).round());
    }

    pub fn reset_view(&mut self) {
        self.editor.view.reset();
        self.status_message = "已重置画布视图".into();
    }

    pub fn run_blueprint(&mut self) {
        self.title_editing = false;
        self.editor.begin_run();
        let compiled = match self.editor.compile_runtime_graph() {
            Ok(compiled) => compiled,
            Err(error) => {
                let message = format!("编译失败 · {error:?}");
                self.status_message = message.clone();
                self.editor.fail_run(message);
                return;
            }
        };
        let execution = FlowExecution::new(&compiled.entry);
        self.running = Some(RunningBlueprint {
            compiled,
            context: ExecutionContext::default(),
            execution,
        });
        self.tick(0.0);
    }

    pub fn tick(&mut self, elapsed_seconds: f64) {
        if !elapsed_seconds.is_finite() {
            return;
        }
        let elapsed_seconds = elapsed_seconds.max(0.0);
        self.screen_messages.advance(elapsed_seconds as f32);
        if !self.editor.run_state.is_running() {
            return;
        }
        let elapsed = Duration::from_secs_f64(elapsed_seconds);
        let (result, emitted_messages) = {
            let Some(running) = self.running.as_mut() else {
                return;
            };
            let result = Executor::new(&running.compiled.graph).advance_flow(
                &mut running.execution,
                &mut running.context,
                elapsed,
            );
            let messages = std::mem::take(&mut running.context.screen_messages);
            (result, messages)
        };
        for message in emitted_messages {
            self.push_screen_message(message);
        }
        match result {
            Ok(FlowStatus::Delayed(remaining)) => {
                self.status_message = format!("延迟中 · 剩余 {:.2} s", remaining.as_secs_f64());
            }
            Ok(FlowStatus::Complete(value)) => {
                let message = format!("执行完成 · result = {}", value.to_string_lossy());
                self.status_message = message.clone();
                self.editor.complete_run(message);
                self.running = None;
            }
            Err(error) => {
                self.status_message = format!("执行失败 · {error}");
                self.editor.fail_run(error);
                self.running = None;
            }
        }
    }

    fn push_screen_message(&mut self, message: ScreenMessage) {
        let color = Color32::from_rgba_unmultiplied(
            (message.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (message.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (message.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            (message.color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
        );
        let mut config = MessageConfig::new(message.text, MessageKind::Info)
            .with_duration(message.duration.as_secs_f32())
            .with_text_color(color);
        config.key = message.key;
        self.screen_messages.open(config);
    }

    pub fn stop_blueprint(&mut self) {
        self.running = None;
        self.editor.stop_run();
        self.status_message = "蓝图执行已终止".into();
    }

    pub fn cancel_interaction(&mut self) {
        self.details_pointer_down = false;
        if self.details_panel.has_text_focus() {
            self.details_panel.clear_focus();
            self.status_message = "已结束属性编辑".into();
        } else if self.title_editing {
            self.title_editing = false;
            self.title_draft.clear();
            self.status_message = "已取消标题编辑".into();
        } else if !matches!(self.drag, DragState::None) {
            self.drag = DragState::None;
            self.status_message = "已取消当前操作".into();
        } else {
            self.stop_blueprint();
        }
    }

    pub fn insert_text(&mut self, text: &str) {
        if self.details_panel.has_text_focus() {
            self.update_details_panel(
                None,
                Some(TextEditState {
                    insert: Some(text.to_owned()),
                    ..Default::default()
                }),
            );
            return;
        }
        if !self.title_editing {
            return;
        }
        self.title_draft
            .extend(text.chars().filter(|character| !character.is_control()));
    }

    pub fn is_title_editing(&self) -> bool {
        self.title_editing || self.details_panel.has_text_focus()
    }

    pub fn backspace(&mut self) {
        if self.details_panel.has_text_focus() {
            self.update_details_panel(
                None,
                Some(TextEditState {
                    backspace: 1,
                    ..Default::default()
                }),
            );
            return;
        }
        if self.title_editing {
            self.title_draft.pop();
        }
    }

    pub fn commit_title(&mut self) {
        if self.details_panel.has_text_focus() {
            self.update_details_panel(
                None,
                Some(TextEditState {
                    submit: true,
                    ..Default::default()
                }),
            );
            return;
        }
        if !self.title_editing {
            return;
        }
        let title = self.title_draft.trim();
        if !title.is_empty()
            && let Some(id) = self.editor.selected_node
            && let Some(node) = self.editor.node_mut(id)
        {
            node.title = title.to_string();
            self.status_message = format!("节点标题已更新为“{title}”");
        }
        self.title_editing = false;
        self.title_draft.clear();
    }

    pub fn grid_state(&self, size: Vec2) -> UiGridState {
        let layout = EditorLayout::new(size);
        UiGridState::new(
            layout.canvas,
            self.editor.view.origin,
            self.editor.view.zoom,
        )
        .with_style(UiGridStyle {
            background: Color32::from_rgb(40, 49, 59),
            minor_line: Color32::from_rgb(70, 81, 94),
            major_line: Color32::from_rgb(113, 128, 146),
            axis_x: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            axis_y: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            minor_opacity: 0.24,
            major_opacity: 0.34,
            axis_opacity: 0.0,
            major_interval: 4.0,
            minor_line_width: 0.48,
            minor_line_total_width: 0.9,
            major_line_width: 0.68,
            major_line_total_width: 1.4,
        })
    }

    fn prepare_node_icon(
        &mut self,
        viewport: Rect,
    ) -> Option<std::sync::Arc<cell_graphics::svg::VectorGeometry>> {
        let visible = self.editor.nodes.iter().any(|node| {
            if node.template != NodeTemplate::BeginPlay {
                return false;
            }
            let min = self
                .editor
                .view
                .canvas_to_screen(node.position, viewport.min);
            let max = min + node.size * self.editor.view.zoom;
            max.x > viewport.min.x
                && min.x < viewport.max.x
                && max.y > viewport.min.y
                && min.y < viewport.max.y
        });
        if !visible {
            return None;
        }
        let result = self
            .vector_registry
            .vector_source(&cell_icons::builtin::editor::NODE)
            .map_err(|e| e.to_string())
            .and_then(|(doc, mode)| {
                let (w, h) = doc.size();
                let density =
                    16.0 * self.editor.view.zoom * self.font_atlas.borrow().scale_factor()
                        / w.max(h) as f32;
                self.vector_cache
                    .prepare(&doc, density, mode == cell_icons::ColorMode::Symbolic)
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(geometry) => Some(geometry),
            Err(error) => {
                self.status_message = format!("节点图形：{error}");
                None
            }
        }
    }

    pub fn build_mesh(&mut self, size: Vec2) -> UiMesh {
        self.sync_details_panel();
        let layout = EditorLayout::new(size);
        self.screen_messages.set_available_bounds(layout.canvas);
        self.details_panel
            .layout(layout.right_panel.min, layout.right_panel.size());
        let node_icon = self.prepare_node_icon(layout.canvas);
        let mut font = self.font_atlas.borrow_mut();
        let images = self.image_atlas.borrow();
        let mut renderer = Renderer::new(&mut font, Some(&images));

        renderer.push_clip(layout.canvas);
        for connection in &self.editor.connections {
            BlueprintShapeLayer::draw_connection(
                &mut renderer,
                &self.editor,
                layout.canvas,
                connection,
            );
        }
        if let (
            DragState::Wire {
                from_node,
                from_pin,
                data_type,
            },
            Some(pointer),
        ) = (self.drag, self.pointer)
            && let Some(node) = self.editor.node(from_node)
            && let Some(start) = BlueprintShapeLayer::pin_screen_position(
                &self.editor,
                layout.canvas,
                node,
                from_pin,
            )
        {
            BlueprintShapeLayer::draw_wire(&mut renderer, start, pointer, data_type, 0.78);
        }
        for node in &self.editor.nodes {
            BlueprintShapeLayer::draw_node(
                &mut renderer,
                &self.editor,
                layout.canvas,
                node,
                self.editor.selected_node == Some(node.id),
                if node.template == NodeTemplate::BeginPlay {
                    node_icon.as_ref()
                } else {
                    None
                },
            );
        }
        renderer.pop_clip();

        self.draw_toolbar(&mut renderer, layout);
        self.draw_library(&mut renderer, layout);
        self.details_panel.render(&mut renderer);
        self.details_panel.render_overlay(&mut renderer);
        self.draw_canvas_overlays(&mut renderer, layout);
        self.draw_message_overlay(&mut renderer, layout);
        self.draw_status_bar(&mut renderer, layout);
        self.draw_drag_preview(&mut renderer);

        renderer.into_mesh()
    }

    fn sync_details_panel(&mut self) {
        let selected = self.editor.selected_node;
        if self.details_node == selected {
            return;
        }
        self.details_node = selected;
        if let Some(node) = self.editor.selected_node().cloned() {
            self.details_panel.set_categories(details_categories(&node));
            self.details_panel.set_subtitle(format!(
                "{} · Node #{:03}",
                node.template.category().label(),
                node.id
            ));
        } else {
            self.details_panel.clear();
            self.details_panel.set_subtitle("所选蓝图节点的属性");
        }
    }

    fn update_details_panel(
        &mut self,
        pointer: Option<PointerState>,
        text_edit: Option<TextEditState>,
    ) {
        let response = self.details_panel.update_interaction(EventState {
            pointer,
            focus: self.details_panel.has_text_focus(),
            text_edit,
            ..Default::default()
        });
        self.apply_details_response(response);
    }

    fn apply_details_response(&mut self, response: InspectorResponse) {
        let Some(selected_id) = self.editor.selected_node else {
            return;
        };
        for event in response.events {
            match event {
                InspectorEvent::ValueChanged { key, value } => {
                    let Some(node) = self.editor.node_mut(selected_id) else {
                        continue;
                    };
                    let changed = apply_node_property(node, &key, value);
                    if changed {
                        self.status_message = format!("DetailsPanel · 已更新 {}", key);
                    }
                }
                InspectorEvent::Submitted { key } => {
                    self.details_panel.clear_focus();
                    self.status_message = format!("DetailsPanel · 已提交 {}", key);
                }
                InspectorEvent::CategoryToggled { .. } => {}
            }
        }
    }

    fn handle_toolbar_press(&mut self, pointer: Vec2, layout: EditorLayout) -> bool {
        let (run, stop, reset, zoom_out, zoom_in) = toolbar_buttons(layout);
        if contains(run, pointer) {
            self.run_blueprint();
        } else if contains(stop, pointer) {
            self.stop_blueprint();
        } else if contains(reset, pointer) {
            self.reset_view();
        } else if contains(zoom_out, pointer) {
            self.zoom_canvas(0.85, layout.screen.size());
        } else if contains(zoom_in, pointer) {
            self.zoom_canvas(1.18, layout.screen.size());
        } else {
            return false;
        }
        true
    }

    #[allow(dead_code)]
    fn handle_property_press(&mut self, pointer: Vec2, layout: EditorLayout) {
        let Some(selected_id) = self.editor.selected_node else {
            return;
        };
        let controls = property_controls(layout);
        if contains(controls.title, pointer) {
            if let Some(node) = self.editor.node(selected_id) {
                self.title_draft = node.title.clone();
                self.title_editing = true;
                self.status_message = "编辑节点标题 · 按 Return 保存".into();
            }
            return;
        }
        if contains(controls.enabled, pointer) {
            if let Some(node) = self.editor.node_mut(selected_id) {
                node.enabled = !node.enabled;
                self.status_message = if node.enabled {
                    "节点已启用".into()
                } else {
                    "节点已禁用".into()
                };
            }
            return;
        }
        let decrement = contains(controls.decrement, pointer);
        let increment = contains(controls.increment, pointer);
        if increment
            && self
                .editor
                .node(selected_id)
                .is_some_and(|node| node.template == NodeTemplate::FormatText)
        {
            if self.editor.add_format_text_argument(selected_id) {
                self.status_message = "已为 Format Text 添加参数 Pin".into();
            }
            return;
        }
        if let Some(node) = self.editor.node_mut(selected_id)
            && let NodeProperty::PrintString(settings) = &mut node.property
        {
            if contains(controls.print_to_screen, pointer) {
                settings.print_to_screen = !settings.print_to_screen;
            } else if contains(controls.print_to_log, pointer) {
                settings.print_to_log = !settings.print_to_log;
            } else if contains(controls.duration_decrement, pointer) {
                settings.duration = (settings.duration - 0.5).max(0.0);
            } else if contains(controls.duration_increment, pointer) {
                settings.duration += 0.5;
            } else if contains(controls.color, pointer) {
                settings.color = settings.color.next();
            } else if contains(controls.key, pointer) {
                settings.key = if settings.key.is_empty() {
                    "PrintString".into()
                } else {
                    String::new()
                };
            } else if !decrement && !increment {
                return;
            }
            if !decrement && !increment {
                self.status_message = format!("Print String · {}", settings.display_summary());
                return;
            }
        }
        if !decrement && !increment {
            return;
        }
        if let Some(node) = self.editor.node_mut(selected_id) {
            let direction = if increment { 1.0 } else { -1.0 };
            match &mut node.property {
                NodeProperty::Float(value) => *value += direction,
                NodeProperty::Integer(value) => *value += direction as i64,
                NodeProperty::Duration(value) => *value = (*value + direction * 0.1).max(0.0),
                NodeProperty::Boolean(value) => *value = !*value,
                NodeProperty::Color(value) => {
                    *value = if value[0] > 0.9 {
                        [0.0, 0.66, 1.0, 1.0]
                    } else {
                        [1.0, 1.0, 1.0, 1.0]
                    };
                }
                NodeProperty::Vector(value) => value[0] += direction,
                NodeProperty::Object(value) => {
                    *value = if value == "None" {
                        "Object /Game/Example".into()
                    } else {
                        "None".into()
                    };
                }
                NodeProperty::Text(value) => {
                    *value = match value.as_str() {
                        "Value: {0}" => "{0} {1}".into(),
                        "{0} {1}" => "Hello, {0}!".into(),
                        _ => "Value: {0}".into(),
                    };
                }
                NodeProperty::PrintString(settings) => {
                    settings.text = match settings.text.as_str() {
                        "Hello Cell" => "Blueprint is running".into(),
                        "Blueprint is running" => "Execution complete".into(),
                        _ => "Hello Cell".into(),
                    };
                }
                NodeProperty::None => {}
            }
            self.status_message = format!("属性值 · {}", node.property.display_value());
        }
    }

    fn draw_toolbar(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.toolbar,
            Some(Color32::from_rgb(21, 24, 29)),
            Some(StrokeStyle::new(Color32::from_rgb(50, 55, 64), 1.0)),
        );
        let logo = rect(16.0, 12.0, 32.0, 32.0);
        renderer.draw_rounded_rect(
            logo,
            7.0,
            Some(Color32::from_rgb(40, 124, 180)),
            Some(StrokeStyle::new(Color32::from_rgb(81, 177, 231), 1.0)),
        );
        renderer.draw_circle(
            Vec2::new(27.0, 28.0),
            4.0,
            Some(Color32::from_rgb(225, 247, 255)),
            None,
        );
        renderer.draw_circle(
            Vec2::new(39.0, 21.0),
            3.2,
            Some(Color32::from_rgb(225, 247, 255)),
            None,
        );
        renderer.draw_polyline(
            &[Vec2::new(30.0, 26.0), Vec2::new(36.0, 22.5)],
            StrokeStyle::new(Color32::from_rgb(225, 247, 255), 2.0),
            false,
        );
        renderer.draw_text(
            Vec2::new(60.0, 11.0),
            "CELL BLUEPRINT",
            Color32::from_rgb(229, 235, 244),
            16.0,
            Some(164.0),
        );
        renderer.draw_text(
            Vec2::new(60.0, 32.0),
            "示例 / MainGraph",
            Color32::from_rgb(126, 136, 151),
            11.5,
            Some(164.0),
        );

        let (run, stop, reset, zoom_out, zoom_in) = toolbar_buttons(layout);
        draw_button(renderer, run, "执行", Color32::from_rgb(38, 118, 76), true);
        let play = [
            Vec2::new(run.min.x + 12.0, run.min.y + 9.0),
            Vec2::new(run.min.x + 12.0, run.max.y - 9.0),
            Vec2::new(run.min.x + 23.0, run.min.y + run.height() * 0.5),
        ];
        renderer.draw_polygon(&play, Some(Color32::white()), None);
        draw_button(renderer, stop, "终止", Color32::from_rgb(71, 48, 51), false);
        renderer.draw_rect(
            rect(stop.min.x + 11.0, stop.min.y + 10.0, 10.0, 10.0),
            Some(Color32::from_rgb(237, 113, 119)),
            None,
        );
        draw_button(
            renderer,
            reset,
            "适应视图",
            Color32::from_rgb(39, 44, 52),
            false,
        );
        draw_compact_button(renderer, zoom_out, "−");
        draw_compact_button(renderer, zoom_in, "+");
        renderer.draw_text(
            Vec2::new(zoom_out.min.x - 50.0, 21.0),
            &format!("{}%", (self.editor.view.zoom * 100.0).round()),
            Color32::from_rgb(159, 169, 184),
            12.0,
            Some(44.0),
        );
    }

    fn draw_library(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.left_panel,
            Some(Color32::from_rgb(27, 30, 36)),
            Some(StrokeStyle::new(Color32::from_rgb(49, 54, 63), 1.0)),
        );
        renderer.push_clip(layout.left_panel);
        renderer.draw_text(
            Vec2::new(16.0, 72.0),
            "节点库",
            Color32::from_rgb(225, 230, 238),
            15.0,
            Some(100.0),
        );
        renderer.draw_text(
            Vec2::new(177.0, 75.0),
            &format!("{} 项", NodeTemplate::ALL.len()),
            Color32::from_rgb(118, 128, 143),
            10.5,
            Some(42.0),
        );
        let search = rect(12.0, 98.0, LEFT_WIDTH - 24.0, 32.0);
        renderer.draw_rounded_rect(
            search,
            5.0,
            Some(Color32::from_rgb(19, 21, 26)),
            Some(StrokeStyle::new(Color32::from_rgb(58, 64, 74), 1.0)),
        );
        renderer.draw_circle(
            Vec2::new(27.0, 113.0),
            5.0,
            None,
            Some(StrokeStyle::new(Color32::from_rgb(109, 119, 134), 1.4)),
        );
        renderer.draw_polyline(
            &[Vec2::new(31.0, 117.0), Vec2::new(35.0, 121.0)],
            StrokeStyle::new(Color32::from_rgb(109, 119, 134), 1.4),
            false,
        );
        renderer.draw_text(
            Vec2::new(43.0, 106.0),
            "搜索节点…",
            Color32::from_rgb(105, 114, 127),
            12.0,
            Some(160.0),
        );

        let mut previous_category = None;
        for (template, bounds) in library_cards(layout) {
            if previous_category != Some(template.category()) {
                renderer.draw_text(
                    Vec2::new(15.0, bounds.min.y - 18.0),
                    template.category().label(),
                    Color32::from_rgb(124, 135, 151),
                    10.5,
                    Some(150.0),
                );
                previous_category = Some(template.category());
            }
            let is_dragged = matches!(
                self.drag,
                DragState::Library { template: dragged } if dragged == template
            );
            renderer.draw_rounded_rect(
                bounds,
                5.0,
                Some(if is_dragged {
                    Color32::from_rgb(42, 61, 77)
                } else {
                    Color32::from_rgb(34, 38, 45)
                }),
                Some(StrokeStyle::new(
                    if is_dragged {
                        Color32::from_rgb(70, 159, 218)
                    } else {
                        Color32::from_rgb(51, 57, 67)
                    },
                    1.0,
                )),
            );
            renderer.draw_rect(
                rect(bounds.min.x, bounds.min.y, 3.0, bounds.height()),
                Some(template_color(template, true)),
                None,
            );
            renderer.draw_circle(
                Vec2::new(bounds.min.x + 17.0, bounds.min.y + bounds.height() * 0.5),
                5.0,
                Some(template_color(template, true)),
                None,
            );
            renderer.draw_text(
                Vec2::new(bounds.min.x + 31.0, bounds.min.y + 8.0),
                template.title(),
                Color32::from_rgb(202, 209, 219),
                11.7,
                Some(bounds.width() - 40.0),
            );
        }
        renderer.pop_clip();
    }

    #[allow(dead_code)]
    fn draw_properties(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.right_panel,
            Some(Color32::from_rgb(27, 30, 36)),
            Some(StrokeStyle::new(Color32::from_rgb(49, 54, 63), 1.0)),
        );
        renderer.push_clip(layout.right_panel);
        renderer.draw_text(
            layout.right_panel.min + Vec2::new(18.0, 16.0),
            "细节",
            Color32::from_rgb(225, 230, 238),
            15.0,
            Some(100.0),
        );
        renderer.draw_text(
            layout.right_panel.min + Vec2::new(18.0, 42.0),
            "所选节点的属性",
            Color32::from_rgb(113, 123, 137),
            11.0,
            Some(180.0),
        );

        let Some(node) = self.editor.selected_node() else {
            renderer.draw_rounded_rect(
                rect(
                    layout.right_panel.min.x + 16.0,
                    132.0,
                    RIGHT_WIDTH - 32.0,
                    96.0,
                ),
                7.0,
                Some(Color32::from_rgb(22, 24, 29)),
                Some(StrokeStyle::new(Color32::from_rgb(50, 55, 64), 1.0)),
            );
            renderer.draw_text(
                Vec2::new(layout.right_panel.min.x + 36.0, 158.0),
                "未选择节点",
                Color32::from_rgb(155, 164, 177),
                13.0,
                Some(190.0),
            );
            renderer.pop_clip();
            return;
        };

        renderer.draw_rounded_rect(
            rect(layout.right_panel.min.x + 16.0, 118.0, 36.0, 36.0),
            7.0,
            Some(template_color(node.template, node.enabled)),
            None,
        );
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 62.0, 116.0),
            node.template.title(),
            Color32::from_rgb(225, 231, 239),
            13.0,
            Some(190.0),
        );
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 62.0, 139.0),
            &format!(
                "{} · Node #{:03}",
                node.template.category().label(),
                node.id
            ),
            Color32::from_rgb(113, 124, 139),
            10.5,
            Some(190.0),
        );

        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 17.0, 177.0),
            "节点",
            Color32::from_rgb(134, 145, 160),
            10.5,
            Some(80.0),
        );
        let controls = property_controls(layout);
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 18.0, controls.title.min.y - 18.0),
            "标题",
            Color32::from_rgb(165, 173, 185),
            11.0,
            Some(60.0),
        );
        renderer.draw_rounded_rect(
            controls.title,
            4.0,
            Some(Color32::from_rgb(18, 20, 25)),
            Some(StrokeStyle::new(
                if self.title_editing {
                    Color32::from_rgb(61, 157, 220)
                } else {
                    Color32::from_rgb(57, 63, 73)
                },
                1.0,
            )),
        );
        renderer.draw_text(
            controls.title.min + Vec2::new(9.0, 7.0),
            if self.title_editing {
                &self.title_draft
            } else {
                &node.title
            },
            Color32::from_rgb(207, 214, 224),
            11.5,
            Some(controls.title.width() - 18.0),
        );

        renderer.draw_text(
            controls.enabled.min + Vec2::new(0.0, 4.0),
            "启用节点",
            Color32::from_rgb(173, 181, 192),
            11.5,
            Some(120.0),
        );
        let switch = rect(
            controls.enabled.max.x - 38.0,
            controls.enabled.min.y,
            38.0,
            21.0,
        );
        renderer.draw_rounded_rect(
            switch,
            11.0,
            Some(if node.enabled {
                Color32::from_rgb(42, 133, 91)
            } else {
                Color32::from_rgb(67, 71, 79)
            }),
            None,
        );
        renderer.draw_circle(
            Vec2::new(
                if node.enabled {
                    switch.max.x - 10.5
                } else {
                    switch.min.x + 10.5
                },
                switch.min.y + 10.5,
            ),
            8.0,
            Some(Color32::from_rgb(236, 239, 243)),
            None,
        );

        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 17.0, 300.0),
            "默认属性",
            Color32::from_rgb(134, 145, 160),
            10.5,
            Some(100.0),
        );
        let value_area = rect(
            layout.right_panel.min.x + 16.0,
            325.0,
            RIGHT_WIDTH - 32.0,
            72.0,
        );
        renderer.draw_rounded_rect(
            value_area,
            5.0,
            Some(Color32::from_rgb(23, 26, 31)),
            Some(StrokeStyle::new(Color32::from_rgb(48, 54, 63), 1.0)),
        );
        renderer.draw_text(
            value_area.min + Vec2::new(10.0, 10.0),
            "值",
            Color32::from_rgb(145, 155, 169),
            10.5,
            Some(50.0),
        );
        renderer.draw_text(
            value_area.min + Vec2::new(10.0, 35.0),
            &node.property.display_value(),
            Color32::from_rgb(213, 220, 230),
            12.0,
            Some(150.0),
        );
        draw_compact_button(renderer, controls.decrement, "−");
        draw_compact_button(renderer, controls.increment, "+");

        if let NodeProperty::PrintString(settings) = &node.property {
            draw_property_value(
                renderer,
                controls.print_to_screen,
                "Print to Screen",
                if settings.print_to_screen {
                    "On"
                } else {
                    "Off"
                },
            );
            draw_property_value(
                renderer,
                controls.print_to_log,
                "Print to Log",
                if settings.print_to_log { "On" } else { "Off" },
            );
            draw_property_value(
                renderer,
                controls.duration_row,
                "Duration",
                &format!("{:.1} s", settings.duration),
            );
            draw_compact_button(renderer, controls.duration_decrement, "−");
            draw_compact_button(renderer, controls.duration_increment, "+");
            draw_property_value(
                renderer,
                controls.color,
                "Text Color",
                settings.color.label(),
            );
            draw_property_value(
                renderer,
                controls.key,
                "Key",
                if settings.key.is_empty() {
                    "None"
                } else {
                    &settings.key
                },
            );
        }

        let details_y = if matches!(node.property, NodeProperty::PrintString(_)) {
            570.0
        } else {
            426.0
        };
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 17.0, details_y),
            "说明",
            Color32::from_rgb(134, 145, 160),
            10.5,
            Some(80.0),
        );
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 18.0, details_y + 24.0),
            node.template.description(),
            Color32::from_rgb(155, 164, 177),
            11.5,
            Some(RIGHT_WIDTH - 38.0),
        );
        let property_hint = if node.template == NodeTemplate::FormatText {
            "点击 + 添加参数 Pin · 点击 − 切换格式文本"
        } else {
            "点击标题可编辑 · Return 保存\n点击开关或 ± 修改属性"
        };
        renderer.draw_text(
            Vec2::new(layout.right_panel.min.x + 18.0, details_y + 66.0),
            property_hint,
            Color32::from_rgb(104, 116, 132),
            10.5,
            Some(RIGHT_WIDTH - 38.0),
        );
        renderer.pop_clip();
    }

    fn draw_canvas_overlays(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        let hint = rect(
            layout.canvas.min.x + 16.0,
            layout.canvas.min.y + 14.0,
            282.0,
            28.0,
        );
        renderer.draw_rounded_rect(
            hint,
            14.0,
            Some(Color32::from_rgba_unmultiplied(16, 19, 24, 220)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(84, 94, 108, 150),
                1.0,
            )),
        );
        renderer.draw_text(
            hint.min + Vec2::new(12.0, 7.0),
            "双指平移  ·  捏合缩放  ·  拖动端口连线",
            Color32::from_rgb(152, 164, 180),
            10.5,
            Some(hint.width() - 24.0),
        );

        let zoom = rect(
            layout.canvas.max.x - 116.0,
            layout.canvas.max.y - 40.0,
            100.0,
            25.0,
        );
        renderer.draw_rounded_rect(
            zoom,
            4.0,
            Some(Color32::from_rgba_unmultiplied(17, 20, 25, 224)),
            Some(StrokeStyle::new(Color32::from_rgb(59, 65, 74), 1.0)),
        );
        renderer.draw_text(
            zoom.min + Vec2::new(10.0, 6.0),
            &format!("缩放  {}%", (self.editor.view.zoom * 100.0).round()),
            Color32::from_rgb(156, 166, 180),
            10.5,
            Some(84.0),
        );
    }

    fn draw_message_overlay(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        let _ = layout;
        self.screen_messages.render_overlay(renderer);
    }

    fn draw_status_bar(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.status_bar,
            Some(Color32::from_rgb(18, 21, 26)),
            Some(StrokeStyle::new(Color32::from_rgb(46, 51, 59), 1.0)),
        );
        let status_color = match self.editor.run_state {
            RunState::Running => Color32::from_rgb(88, 216, 139),
            RunState::Failed(_) => Color32::from_rgb(235, 93, 100),
            _ => Color32::from_rgb(69, 160, 218),
        };
        renderer.draw_circle(
            Vec2::new(14.0, layout.status_bar.min.y + 14.0),
            3.5,
            Some(status_color),
            None,
        );
        renderer.draw_text(
            Vec2::new(25.0, layout.status_bar.min.y + 7.0),
            &self.status_message,
            Color32::from_rgb(145, 155, 169),
            10.5,
            Some(layout.screen.width() - 290.0),
        );
        renderer.draw_text(
            Vec2::new(layout.screen.max.x - 245.0, layout.status_bar.min.y + 7.0),
            &format!(
                "{} 节点  ·  {} 连线  ·  {}",
                self.editor.nodes.len(),
                self.editor.connections.len(),
                self.editor.run_state.label()
            ),
            Color32::from_rgb(105, 116, 132),
            10.5,
            Some(230.0),
        );
    }

    fn draw_drag_preview(&self, renderer: &mut Renderer<'_>) {
        let (DragState::Library { template }, Some(pointer)) = (self.drag, self.pointer) else {
            return;
        };
        let preview = rect(pointer.x + 14.0, pointer.y + 14.0, 168.0, 42.0);
        renderer.draw_rounded_rect(
            preview,
            6.0,
            Some(Color32::from_rgba_unmultiplied(33, 39, 47, 235)),
            Some(StrokeStyle::new(Color32::from_rgb(67, 158, 219), 1.4)),
        );
        renderer.draw_rect(
            rect(preview.min.x, preview.min.y, 4.0, preview.height()),
            Some(template_color(template, true)),
            None,
        );
        renderer.draw_text(
            preview.min + Vec2::new(14.0, 12.0),
            template.title(),
            Color32::from_rgb(224, 231, 240),
            11.5,
            Some(144.0),
        );
    }
}

fn details_categories(node: &BlueprintNode) -> Vec<InspectorCategory> {
    let node_category = InspectorCategory::new("node", "节点")
        .with_property(
            InspectorProperty::new(
                "node.type",
                "类型",
                InspectorValue::ReadOnly(node.template.title().into()),
            )
            .with_favorite(true),
        )
        .with_property(
            InspectorProperty::new(
                "node.title",
                "标题",
                InspectorValue::Text(node.title.clone()),
            )
            .with_description("画布和搜索中显示的友好名称")
            .with_default(InspectorValue::Text(node.template.title().into())),
        )
        .with_property(
            InspectorProperty::new(
                "node.enabled",
                "启用",
                InspectorValue::Boolean(node.enabled),
            )
            .with_description("禁用后编译器会跳过该节点")
            .with_default(InspectorValue::Boolean(true))
            .with_favorite(true),
        );

    let transform_category = InspectorCategory::new("layout", "布局")
        .with_property(
            InspectorProperty::new(
                "node.position",
                "位置",
                InspectorValue::Vector2([node.position.x as f64, node.position.y as f64]),
            )
            .with_step(1.0)
            .with_description("节点在无限画布中的逻辑坐标")
            .with_default(InspectorValue::Vector2([0.0, 0.0])),
        )
        .with_property(
            InspectorProperty::new(
                "node.size",
                "尺寸",
                InspectorValue::ReadOnly(format!("{:.0} × {:.0}", node.size.x, node.size.y)),
            )
            .with_advanced(true),
        );

    let mut defaults = InspectorCategory::new("defaults", "默认属性");
    defaults.properties.extend(match &node.property {
        NodeProperty::Float(value) => vec![
            InspectorProperty::new("default.float", "值", InspectorValue::Number(*value))
                .with_step(0.1)
                .with_default(InspectorValue::Number(1.0)),
        ],
        NodeProperty::Integer(value) => vec![
            InspectorProperty::new(
                "default.integer",
                "值",
                InspectorValue::Number(*value as f64),
            )
            .with_default(InspectorValue::Number(1.0)),
        ],
        NodeProperty::Text(value) => vec![
            InspectorProperty::new("default.text", "文本", InspectorValue::Text(value.clone()))
                .with_default(InspectorValue::Text("Hello Cell".into())),
        ],
        NodeProperty::Boolean(value) => vec![
            InspectorProperty::new("default.boolean", "值", InspectorValue::Boolean(*value))
                .with_default(InspectorValue::Boolean(true)),
        ],
        NodeProperty::Color(value) => vec![
            InspectorProperty::new(
                "default.color",
                "颜色 RGB",
                InspectorValue::Vector3([value[0] as f64, value[1] as f64, value[2] as f64]),
            )
            .with_range(Some(0.0), Some(1.0))
            .with_step(0.05)
            .with_default(InspectorValue::Vector3([1.0, 1.0, 1.0])),
        ],
        NodeProperty::Vector(value) => vec![
            InspectorProperty::new(
                "default.vector",
                "向量 XYZ",
                InspectorValue::Vector3(*value),
            )
            .with_step(0.1)
            .with_default(InspectorValue::Vector3([0.0, 0.0, 0.0])),
        ],
        NodeProperty::Object(value) => vec![InspectorProperty::new(
            "default.object",
            "对象",
            InspectorValue::Text(value.clone()),
        )],
        NodeProperty::Duration(value) => vec![
            InspectorProperty::new(
                "default.duration",
                "持续时间",
                InspectorValue::Number(*value),
            )
            .with_range(Some(0.0), None)
            .with_step(0.1)
            .with_default(InspectorValue::Number(0.2)),
        ],
        NodeProperty::PrintString(settings) => vec![
            InspectorProperty::new(
                "print.text",
                "文本",
                InspectorValue::Text(settings.text.clone()),
            )
            .with_default(InspectorValue::Text("Hello Cell".into()))
            .with_favorite(true),
            InspectorProperty::new(
                "print.screen",
                "输出到屏幕",
                InspectorValue::Boolean(settings.print_to_screen),
            )
            .with_default(InspectorValue::Boolean(true)),
            InspectorProperty::new(
                "print.log",
                "输出到日志",
                InspectorValue::Boolean(settings.print_to_log),
            )
            .with_default(InspectorValue::Boolean(true)),
            InspectorProperty::new(
                "print.duration",
                "显示时间",
                InspectorValue::Number(settings.duration),
            )
            .with_range(Some(0.0), None)
            .with_step(0.1)
            .with_default(InspectorValue::Number(2.0))
            .with_advanced(true),
            InspectorProperty::new(
                "print.color",
                "文字颜色",
                InspectorValue::Choice {
                    selected: match settings.color {
                        PrintStringColor::Cyan => 0,
                        PrintStringColor::Yellow => 1,
                        PrintStringColor::Red => 2,
                        PrintStringColor::White => 3,
                    },
                    options: vec!["青色".into(), "黄色".into(), "红色".into(), "白色".into()],
                },
            )
            .with_advanced(true),
            InspectorProperty::new(
                "print.key",
                "消息 Key",
                InspectorValue::Text(settings.key.clone()),
            )
            .with_default(InspectorValue::Text(String::new()))
            .with_advanced(true),
        ],
        NodeProperty::None => vec![InspectorProperty::new(
            "default.none",
            "值",
            InspectorValue::ReadOnly("此节点没有默认值".into()),
        )],
    });

    let description = InspectorCategory::new("description", "说明")
        .with_expanded(false)
        .with_property(
            InspectorProperty::new(
                "node.description",
                "用途",
                InspectorValue::ReadOnly(node.template.description().into()),
            )
            .with_advanced(true),
        );

    vec![node_category, transform_category, defaults, description]
}

fn apply_node_property(node: &mut BlueprintNode, key: &str, value: InspectorValue) -> bool {
    match (key, value) {
        ("node.title", InspectorValue::Text(value)) if !value.trim().is_empty() => {
            node.title = value;
            true
        }
        ("node.enabled", InspectorValue::Boolean(value)) => {
            node.enabled = value;
            true
        }
        ("node.position", InspectorValue::Vector2(value))
            if value[0].is_finite() && value[1].is_finite() =>
        {
            node.position = Vec2::new(value[0] as f32, value[1] as f32);
            true
        }
        ("default.float", InspectorValue::Number(value)) if value.is_finite() => {
            if let NodeProperty::Float(current) = &mut node.property {
                *current = value;
                true
            } else {
                false
            }
        }
        ("default.integer", InspectorValue::Number(value)) if value.is_finite() => {
            if let NodeProperty::Integer(current) = &mut node.property {
                *current = value.round() as i64;
                true
            } else {
                false
            }
        }
        ("default.text", InspectorValue::Text(value)) => {
            if let NodeProperty::Text(current) = &mut node.property {
                *current = value;
                true
            } else {
                false
            }
        }
        ("default.boolean", InspectorValue::Boolean(value)) => {
            if let NodeProperty::Boolean(current) = &mut node.property {
                *current = value;
                true
            } else {
                false
            }
        }
        ("default.color", InspectorValue::Vector3(value)) => {
            if let NodeProperty::Color(current) = &mut node.property {
                current[0] = value[0].clamp(0.0, 1.0) as f32;
                current[1] = value[1].clamp(0.0, 1.0) as f32;
                current[2] = value[2].clamp(0.0, 1.0) as f32;
                true
            } else {
                false
            }
        }
        ("default.vector", InspectorValue::Vector3(value)) => {
            if let NodeProperty::Vector(current) = &mut node.property {
                *current = value;
                true
            } else {
                false
            }
        }
        ("default.object", InspectorValue::Text(value)) => {
            if let NodeProperty::Object(current) = &mut node.property {
                *current = value;
                true
            } else {
                false
            }
        }
        ("default.duration", InspectorValue::Number(value)) if value.is_finite() => {
            if let NodeProperty::Duration(current) = &mut node.property {
                *current = value.max(0.0);
                true
            } else {
                false
            }
        }
        ("print.text", InspectorValue::Text(value)) => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.text = value;
                true
            } else {
                false
            }
        }
        ("print.screen", InspectorValue::Boolean(value)) => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.print_to_screen = value;
                true
            } else {
                false
            }
        }
        ("print.log", InspectorValue::Boolean(value)) => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.print_to_log = value;
                true
            } else {
                false
            }
        }
        ("print.duration", InspectorValue::Number(value)) if value.is_finite() => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.duration = value.max(0.0);
                true
            } else {
                false
            }
        }
        ("print.color", InspectorValue::Choice { selected, .. }) => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.color = match selected {
                    0 => PrintStringColor::Cyan,
                    1 => PrintStringColor::Yellow,
                    2 => PrintStringColor::Red,
                    _ => PrintStringColor::White,
                };
                true
            } else {
                false
            }
        }
        ("print.key", InspectorValue::Text(value)) => {
            if let NodeProperty::PrintString(settings) = &mut node.property {
                settings.key = value;
                true
            } else {
                false
            }
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
struct PropertyControls {
    title: Rect,
    enabled: Rect,
    decrement: Rect,
    increment: Rect,
    print_to_screen: Rect,
    print_to_log: Rect,
    duration_row: Rect,
    duration_decrement: Rect,
    duration_increment: Rect,
    color: Rect,
    key: Rect,
}

#[allow(dead_code)]
fn property_controls(layout: EditorLayout) -> PropertyControls {
    let x = layout.right_panel.min.x + 16.0;
    PropertyControls {
        title: rect(x, 213.0, RIGHT_WIDTH - 32.0, 31.0),
        enabled: rect(x + 2.0, 263.0, RIGHT_WIDTH - 36.0, 22.0),
        decrement: rect(layout.right_panel.max.x - 74.0, 346.0, 25.0, 25.0),
        increment: rect(layout.right_panel.max.x - 43.0, 346.0, 25.0, 25.0),
        print_to_screen: rect(x, 405.0, RIGHT_WIDTH - 32.0, 25.0),
        print_to_log: rect(x, 433.0, RIGHT_WIDTH - 32.0, 25.0),
        duration_row: rect(x, 461.0, RIGHT_WIDTH - 32.0, 25.0),
        duration_decrement: rect(layout.right_panel.max.x - 74.0, 461.0, 25.0, 25.0),
        duration_increment: rect(layout.right_panel.max.x - 43.0, 461.0, 25.0, 25.0),
        color: rect(x, 489.0, RIGHT_WIDTH - 32.0, 25.0),
        key: rect(x, 517.0, RIGHT_WIDTH - 32.0, 25.0),
    }
}

#[allow(dead_code)]
fn draw_property_value(renderer: &mut Renderer<'_>, bounds: Rect, label: &str, value: &str) {
    renderer.draw_text(
        bounds.min + Vec2::new(2.0, 5.0),
        label,
        Color32::from_rgb(157, 166, 179),
        10.5,
        Some(150.0),
    );
    renderer.draw_text(
        Vec2::new(bounds.max.x - 88.0, bounds.min.y + 5.0),
        value,
        Color32::from_rgb(211, 218, 228),
        10.5,
        Some(86.0),
    );
}

fn toolbar_buttons(layout: EditorLayout) -> (Rect, Rect, Rect, Rect, Rect) {
    let right = layout.screen.max.x;
    (
        rect(LEFT_WIDTH + 18.0, 12.0, 82.0, 32.0),
        rect(LEFT_WIDTH + 108.0, 12.0, 82.0, 32.0),
        rect(LEFT_WIDTH + 204.0, 12.0, 96.0, 32.0),
        rect(right - RIGHT_WIDTH - 86.0, 14.0, 28.0, 28.0),
        rect(right - RIGHT_WIDTH - 50.0, 14.0, 28.0, 28.0),
    )
}

fn library_cards(layout: EditorLayout) -> Vec<(NodeTemplate, Rect)> {
    let mut cards = Vec::new();
    let mut y = 158.0;
    for category in NodeCategory::ALL {
        let templates: Vec<_> = NodeTemplate::ALL
            .into_iter()
            .filter(|template| template.category() == category)
            .collect();
        if templates.is_empty() {
            continue;
        }
        y += 18.0;
        for template in templates {
            cards.push((
                template,
                rect(layout.left_panel.min.x + 12.0, y, LEFT_WIDTH - 24.0, 35.0),
            ));
            y += 41.0;
        }
        y += 5.0;
    }
    cards
}

fn draw_button(
    renderer: &mut Renderer<'_>,
    bounds: Rect,
    text: &str,
    background: Color32,
    accent: bool,
) {
    renderer.draw_rounded_rect(
        bounds,
        5.0,
        Some(background),
        Some(StrokeStyle::new(
            if accent {
                Color32::from_rgb(61, 161, 104)
            } else {
                Color32::from_rgb(65, 71, 81)
            },
            1.0,
        )),
    );
    renderer.draw_text(
        Vec2::new(bounds.min.x + 31.0, bounds.min.y + 9.0),
        text,
        Color32::from_rgb(224, 230, 238),
        11.5,
        Some(bounds.width() - 37.0),
    );
}

fn draw_compact_button(renderer: &mut Renderer<'_>, bounds: Rect, text: &str) {
    renderer.draw_rounded_rect(
        bounds,
        4.0,
        Some(Color32::from_rgb(36, 40, 47)),
        Some(StrokeStyle::new(Color32::from_rgb(63, 69, 79), 1.0)),
    );
    renderer.draw_text(
        bounds.min + Vec2::new(8.0, 4.0),
        text,
        Color32::from_rgb(208, 215, 224),
        14.0,
        Some(bounds.width() - 8.0),
    );
}

const LEFT_WIDTH: f32 = crate::layout::LEFT_WIDTH;
const RIGHT_WIDTH: f32 = crate::layout::RIGHT_WIDTH;

#[cfg(test)]
mod tests {
    use super::*;
    use input::{InputEvent, InputManager, ScrollUnit};
    use winit::event::{ElementState, MouseButton};
    use winit::keyboard::KeyCode;

    #[test]
    fn library_exposes_every_template() {
        let layout = EditorLayout::new(Vec2::new(1280.0, 760.0));
        let cards = library_cards(layout);
        assert_eq!(cards.len(), NodeTemplate::ALL.len());
    }

    #[test]
    fn mesh_contains_editor_chrome_and_nodes() {
        let mut ui = BlueprintUi::new();
        let mesh = ui.build_mesh(Vec2::new(1280.0, 760.0));
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.glyphs.is_empty());
        assert_eq!(ui.details_panel.categories_len(), 4);
        assert_eq!(
            ui.details_panel.bounds(),
            EditorLayout::new(Vec2::new(1280.0, 760.0)).right_panel
        );
    }

    #[test]
    fn device_scale_factor_updates_font_raster_density() {
        let mut ui = BlueprintUi::new();
        assert!(ui.set_scale_factor(2.0));
        assert_eq!(ui.font_atlas().borrow().scale_factor(), 2.0);
        assert!(!ui.set_scale_factor(2.0));
    }

    #[test]
    fn details_panel_event_updates_selected_node() {
        let mut ui = BlueprintUi::new();
        let selected = ui.editor.selected_node.expect("sample selection");
        let was_enabled = ui.editor.node(selected).unwrap().enabled;
        ui.apply_details_response(InspectorResponse {
            events: vec![InspectorEvent::ValueChanged {
                key: "node.enabled".into(),
                value: InspectorValue::Boolean(!was_enabled),
            }],
        });
        assert_eq!(ui.editor.node(selected).unwrap().enabled, !was_enabled);
    }

    #[test]
    fn library_drag_adds_a_node_to_the_canvas() {
        let size = Vec2::new(1280.0, 760.0);
        let layout = EditorLayout::new(size);
        let mut ui = BlueprintUi::new();
        let initial_count = ui.editor.nodes.len();
        let (_, card) = library_cards(layout)[0];
        ui.pointer_moved(card.min + card.size() * 0.5, size);
        ui.primary_pressed(size, false);
        ui.pointer_moved(layout.canvas.min + layout.canvas.size() * 0.5, size);
        ui.primary_released(size);
        assert_eq!(ui.editor.nodes.len(), initial_count + 1);
    }

    #[test]
    fn alt_click_on_pin_breaks_all_connections() {
        let size = Vec2::new(1280.0, 760.0);
        let layout = EditorLayout::new(size);
        let mut ui = BlueprintUi::new();
        let begin = ui
            .editor
            .nodes
            .iter()
            .find(|node| node.template == NodeTemplate::BeginPlay)
            .unwrap();
        let pin =
            BlueprintShapeLayer::pin_screen_position(&ui.editor, layout.canvas, begin, 0).unwrap();
        let initial_count = ui.editor.connections.len();

        ui.pointer_moved(pin, size);
        ui.primary_pressed(size, true);

        assert_eq!(ui.editor.connections.len(), initial_count - 1);
        assert!(ui.status_message.contains("已断开"));
    }

    #[test]
    fn run_toolbar_executes_the_blueprint_runtime() {
        let mut ui = BlueprintUi::new();
        ui.run_blueprint();
        assert!(matches!(
            &ui.editor.run_state,
            RunState::Completed(message) if message.contains('3')
        ));
        assert_eq!(ui.screen_messages.items().len(), 1);
        assert_eq!(ui.screen_messages.items()[0].content(), "3");
        ui.tick(2.1);
        assert!(ui.screen_messages.is_empty());
    }

    #[test]
    fn semantic_input_actions_pan_and_zoom_the_canvas() {
        let size = Vec2::new(1280.0, 760.0);
        let mut manager = InputManager::new();
        controls::configure(&mut manager).unwrap();
        let mut ui = BlueprintUi::new();

        let initial_origin = ui.editor.view.origin;
        manager.handle_input_event(InputEvent::mouse_button(
            MouseButton::Right,
            ElementState::Pressed,
        ));
        manager.handle_input_event(InputEvent::PointerDelta(Vec2::new(12.0, -7.0)));
        ui.apply_input(&manager.next_frame(), size);
        let after_pointer = initial_origin - Vec2::new(12.0, -7.0) / ui.editor.view.zoom;
        assert_eq!(ui.editor.view.origin, after_pointer);

        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(5.0, 9.0),
            ScrollUnit::Pixel,
        ));
        ui.apply_input(&manager.next_frame(), size);
        let after_scroll = after_pointer - Vec2::new(5.0, 9.0) / ui.editor.view.zoom;
        assert_eq!(ui.editor.view.origin, after_scroll);

        let initial_zoom = ui.editor.view.zoom;
        manager.handle_input_event(InputEvent::pointer_scroll(
            Vec2::new(0.0, 1.0),
            ScrollUnit::Line,
        ));
        ui.apply_input(&manager.next_frame(), size);
        assert!(ui.editor.view.zoom > initial_zoom);
    }

    #[test]
    fn ron_keyboard_binding_runs_the_blueprint() {
        let mut manager = InputManager::new();
        controls::configure(&mut manager).unwrap();
        let mut ui = BlueprintUi::new();

        manager.handle_input_event(InputEvent::keyboard(KeyCode::Space, ElementState::Pressed));
        ui.apply_input(&manager.next_frame(), Vec2::new(1280.0, 760.0));

        assert!(matches!(ui.editor.run_state, RunState::Completed(_)));
        assert_eq!(ui.screen_messages.items()[0].content(), "3");
    }
    #[test]
    fn visible_node_vector_reuses_geometry_for_pan_and_skips_offscreen_work() {
        let mut ui = BlueprintUi::new();
        let layout = EditorLayout::new(Vec2::new(1280.0, 760.0));
        let first = ui
            .prepare_node_icon(layout.canvas)
            .expect("visible BeginPlay");
        let count = ui.vector_cache.stats().tessellations;
        ui.editor.view.origin += Vec2::new(3.0, 2.0);
        let second = ui.prepare_node_icon(layout.canvas).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(ui.vector_cache.stats().tessellations, count);
        ui.editor.view.origin += Vec2::splat(100000.0);
        assert!(ui.prepare_node_icon(layout.canvas).is_none());
        assert_eq!(ui.vector_cache.stats().tessellations, count);
    }
}
