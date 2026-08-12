use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, rc::Rc};

use blueprint::{ExecutionContext, Value};
use eui::{
    FontAtlas, Renderer, ResolvedStyle, SharedFontAtlas, SharedImageAtlas, StrokeStyle, StyleSheet,
    UiElement, UiTextureAtlas,
};
use math::{Color32, Rect, UiMesh, Vec2};

use crate::{
    BlueprintUiBridge,
    layout::{EditorLayout, LEFT_WIDTH, contains, rect},
    model::{ComponentTemplate, EditorModel, NodeId, UiNode, WidgetKind},
};

const ACCENT: Color32 = Color32::from_rgb(77, 157, 224);
const PANEL: Color32 = Color32::from_rgb(27, 30, 36);
const SURFACE: Color32 = Color32::from_rgb(20, 23, 28);
const BORDER: Color32 = Color32::from_rgb(50, 56, 66);
const TEXT: Color32 = Color32::from_rgb(224, 230, 239);
const MUTED: Color32 = Color32::from_rgb(127, 138, 154);

#[derive(Clone, Copy, Debug)]
enum DragState {
    None,
    Palette(WidgetKind),
    Template(ComponentTemplate),
    Move {
        id: NodeId,
        pointer_start: Vec2,
        position_start: Vec2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditField {
    Name,
    Text,
    Class,
    Binding,
    BindProperty,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DevicePreset {
    Desktop,
    Tablet,
    Mobile,
}

impl DevicePreset {
    fn next(self) -> Self {
        match self {
            Self::Desktop => Self::Tablet,
            Self::Tablet => Self::Mobile,
            Self::Mobile => Self::Desktop,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tablet => "Tablet",
            Self::Mobile => "Mobile",
        }
    }

    fn size(self) -> Vec2 {
        match self {
            Self::Desktop => Vec2::new(960.0, 600.0),
            Self::Tablet => Vec2::new(768.0, 1024.0),
            Self::Mobile => Vec2::new(390.0, 844.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodeTab {
    Xml,
    Css,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InspectorTab {
    Layout,
    Logic,
}

pub struct UiEditor {
    pub model: EditorModel,
    font_atlas: SharedFontAtlas,
    image_atlas: SharedImageAtlas,
    pointer: Option<Vec2>,
    drag: DragState,
    editing: Option<EditField>,
    edit_buffer: String,
    status: String,
    save_path: PathBuf,
    device: DevicePreset,
    dpi: f32,
    code_tab: CodeTab,
    theme_variant: usize,
    inspector_tab: InspectorTab,
    preview_active: bool,
    view_model: BTreeMap<String, Value>,
    bridge: BlueprintUiBridge,
    blueprint_context: ExecutionContext,
}

impl Default for UiEditor {
    fn default() -> Self {
        Self::new()
    }
}

impl UiEditor {
    pub fn new() -> Self {
        Self {
            model: EditorModel::default(),
            font_atlas: Rc::new(RefCell::new(FontAtlas::from_bytes(include_bytes!(
                "../../../eui/assets/fonts/simsun.ttf"
            )))),
            image_atlas: UiTextureAtlas::default_shared(),
            pointer: None,
            drag: DragState::None,
            editing: None,
            edit_buffer: String::new(),
            status: "版本 1 · 从控件库拖入控件，修改会立即反映在预览中".into(),
            save_path: default_save_path(),
            device: DevicePreset::Desktop,
            dpi: 1.0,
            code_tab: CodeTab::Xml,
            theme_variant: 0,
            inspector_tab: InspectorTab::Layout,
            preview_active: false,
            view_model: sample_view_model(),
            bridge: BlueprintUiBridge::default(),
            blueprint_context: ExecutionContext::default(),
        }
    }

    pub fn font_atlas(&self) -> SharedFontAtlas {
        Rc::clone(&self.font_atlas)
    }

    pub fn image_atlas(&self) -> SharedImageAtlas {
        Rc::clone(&self.image_atlas)
    }

    pub fn pointer_moved(&mut self, pointer: Vec2, size: Vec2) {
        self.pointer = Some(pointer);
        let DragState::Move {
            id,
            pointer_start,
            position_start,
        } = self.drag
        else {
            return;
        };
        let layout = EditorLayout::new(size);
        let (_, scale) = document_view(&self.model, layout.viewport, self.device.size());
        let delta = (pointer - pointer_start) / scale.max(0.01);
        let position = clamp_node_position(
            &self.model.document,
            id,
            position_start + delta,
            self.device.size(),
        );
        self.model.document.node_mut(id).unwrap().position = position;
        self.model.dirty = true;
    }

    pub fn pointer_left(&mut self) {
        self.pointer = None;
    }

    pub fn primary_pressed(&mut self, size: Vec2) {
        let Some(pointer) = self.pointer else { return };
        let layout = EditorLayout::new(size);
        if self.handle_toolbar(pointer, layout) || self.handle_hierarchy_controls(pointer, layout) {
            return;
        }
        if let Some(kind) = palette_cards(layout)
            .into_iter()
            .find(|(_, bounds)| contains(*bounds, pointer))
            .map(|(kind, _)| kind)
        {
            self.commit_edit();
            self.drag = DragState::Palette(kind);
            self.status = format!("拖放 {} 到画布", kind.tag());
            return;
        }
        if let Some(template) = template_cards(layout)
            .into_iter()
            .find(|(_, bounds)| contains(*bounds, pointer))
            .map(|(template, _)| template)
        {
            self.commit_edit();
            self.drag = DragState::Template(template);
            self.status = format!("拖放组件模板：{}", template.label());
            return;
        }
        if let Some((id, _, _bounds)) = hierarchy_rows(&self.model, layout)
            .into_iter()
            .find(|(_, _, bounds)| contains(*bounds, pointer))
        {
            self.commit_edit();
            self.model.selected = id;
            self.status = format!("已选择 {}", self.model.document.node(id).unwrap().name);
            return;
        }
        if contains(layout.inspector, pointer) && self.handle_inspector(pointer, layout) {
            return;
        }
        if contains(layout.code, pointer) {
            let tabs = code_tabs(layout);
            if contains(tabs.xml, pointer) {
                self.code_tab = CodeTab::Xml;
                return;
            }
            if contains(tabs.css, pointer) {
                self.code_tab = CodeTab::Css;
                return;
            }
        }
        if contains(layout.viewport, pointer) {
            self.commit_edit();
            if let Some(id) = self.hit_preview(pointer, layout) {
                if self.preview_active {
                    let node = self.model.document.node(id).unwrap().clone();
                    if node.kind == WidgetKind::Button
                        && let Some(command) = node.attributes.get("on-click")
                    {
                        self.bridge.emit_command(id, command.clone());
                        let count = self.bridge.flush_into(&mut self.blueprint_context);
                        self.status =
                            format!("Blueprint Command · {} · 已投递 {} 个事件", command, count);
                        return;
                    }
                    if node.kind == WidgetKind::Slider
                        && let Some(path) = node.attributes.get("bind")
                    {
                        let value = self.slider_value_at(id, pointer, layout);
                        self.view_model.insert(path.clone(), Value::Float(value));
                        self.bridge
                            .emit_binding_changed(id, path.clone(), Value::Float(value));
                        self.bridge.flush_into(&mut self.blueprint_context);
                        self.status = format!("Binding → Blueprint · {path} = {value:.2}");
                        return;
                    }
                }
                self.model.selected = id;
                if id != self.model.document.root {
                    let position_start = self.model.document.node(id).unwrap().position;
                    if self
                        .model
                        .document
                        .parent_of(id)
                        .and_then(|parent| self.model.document.node(parent))
                        .is_some_and(|parent| {
                            matches!(parent.kind, WidgetKind::Canvas | WidgetKind::Panel)
                        })
                    {
                        self.model.edit(|_| {});
                        self.drag = DragState::Move {
                            id,
                            pointer_start: pointer,
                            position_start,
                        };
                    }
                }
            } else {
                self.model.selected = self.model.document.root;
            }
        }
    }

    pub fn primary_released(&mut self, size: Vec2) {
        let drag = self.drag;
        self.drag = DragState::None;
        let Some(pointer) = self.pointer else { return };
        let layout = EditorLayout::new(size);
        match drag {
            DragState::Palette(kind) if contains(layout.viewport, pointer) => {
                let parent = self.insertion_parent();
                let (document_rect, scale) =
                    document_view(&self.model, layout.viewport, self.device.size());
                let document_point = (pointer - document_rect.min) / scale.max(0.01);
                let id = self
                    .model
                    .edit(|document| document.add_node(parent, kind))
                    .ok();
                if let Some(id) = id {
                    if self.model.document.node(parent).is_some_and(|node| {
                        matches!(node.kind, WidgetKind::Canvas | WidgetKind::Panel)
                    }) {
                        let parent_origin = if parent == self.model.document.root {
                            Vec2::ZERO
                        } else {
                            self.model
                                .document
                                .layout(Rect::from_min_max(
                                    Vec2::ZERO,
                                    self.model
                                        .document
                                        .node(self.model.document.root)
                                        .unwrap()
                                        .size,
                                ))
                                .into_iter()
                                .find(|(candidate, _)| *candidate == parent)
                                .map(|(_, bounds)| bounds.min)
                                .unwrap_or(Vec2::ZERO)
                        };
                        let size = self.model.document.node(id).unwrap().size;
                        let position = clamp_node_position(
                            &self.model.document,
                            id,
                            document_point - parent_origin - size * 0.5,
                            self.device.size(),
                        );
                        self.model.document.node_mut(id).unwrap().position = position;
                    }
                    self.model.selected = id;
                    self.status = format!("已添加 {} · Node {}", kind.tag(), id);
                }
            }
            DragState::Palette(_) => self.status = "已取消添加控件".into(),
            DragState::Template(template) if contains(layout.viewport, pointer) => {
                let parent = self.insertion_parent();
                let (document_rect, scale) =
                    document_view(&self.model, layout.viewport, self.device.size());
                let document_point = (pointer - document_rect.min) / scale.max(0.01);
                match self
                    .model
                    .edit(|document| document.add_template(parent, template))
                {
                    Ok(id) => {
                        if self.model.document.node(parent).is_some_and(|node| {
                            matches!(node.kind, WidgetKind::Canvas | WidgetKind::Panel)
                        }) {
                            let size = self.model.document.node(id).unwrap().size;
                            let position = clamp_node_position(
                                &self.model.document,
                                id,
                                document_point - size * 0.5,
                                self.device.size(),
                            );
                            self.model.document.node_mut(id).unwrap().position = position;
                        }
                        self.model.selected = id;
                        self.status = format!("已实例化组件模板：{}", template.label());
                    }
                    Err(error) => self.status = error,
                }
            }
            DragState::Template(_) => self.status = "已取消添加组件模板".into(),
            DragState::Move { id, .. } => self.status = format!("已移动 Node {id}"),
            DragState::None => {}
        }
    }

    fn insertion_parent(&self) -> NodeId {
        let selected = self.model.selected;
        if self
            .model
            .document
            .node(selected)
            .is_some_and(|node| node.kind.is_container())
        {
            selected
        } else {
            self.model
                .document
                .parent_of(selected)
                .unwrap_or(self.model.document.root)
        }
    }

    fn handle_toolbar(&mut self, pointer: Vec2, layout: EditorLayout) -> bool {
        let buttons = toolbar_buttons(layout);
        if contains(buttons.save, pointer) {
            self.save();
        } else if contains(buttons.undo, pointer) {
            self.undo();
        } else if contains(buttons.redo, pointer) {
            self.redo();
        } else if contains(buttons.duplicate, pointer) {
            self.duplicate_selected();
        } else if contains(buttons.delete, pointer) {
            self.delete_selected();
        } else if contains(buttons.device, pointer) {
            self.device = self.device.next();
            self.status = format!(
                "设备预览：{} · {:.0} × {:.0}",
                self.device.label(),
                self.device.size().x,
                self.device.size().y
            );
        } else if contains(buttons.dpi, pointer) {
            self.dpi = if self.dpi < 1.5 { 2.0 } else { 1.0 };
            self.status = format!("预览像素密度：{}×", self.dpi as u32);
        } else if contains(buttons.theme, pointer) {
            self.cycle_theme();
        } else if contains(buttons.preview, pointer) {
            self.preview_active = !self.preview_active;
            self.status = if self.preview_active {
                "运行预览已开启 · 绑定值已注入，按钮 Command 可触发 Blueprint"
            } else {
                "运行预览已关闭 · 返回设计模式"
            }
            .into();
        } else {
            return false;
        }
        true
    }

    fn handle_hierarchy_controls(&mut self, pointer: Vec2, layout: EditorLayout) -> bool {
        let controls = hierarchy_controls(layout);
        let selected = self.model.selected;
        let changed = if contains(controls.up, pointer) {
            self.model
                .edit(|document| document.move_sibling(selected, -1))
        } else if contains(controls.down, pointer) {
            self.model
                .edit(|document| document.move_sibling(selected, 1))
        } else if contains(controls.outdent, pointer) {
            self.model.edit(|document| document.outdent(selected))
        } else if contains(controls.indent, pointer) {
            self.model.edit(|document| document.indent(selected))
        } else {
            return false;
        };
        if changed {
            self.status = "层级结构已更新".into();
        } else {
            self.status = "当前节点无法执行该层级操作".into();
        }
        true
    }

    fn handle_inspector(&mut self, pointer: Vec2, layout: EditorLayout) -> bool {
        let controls = inspector_controls(layout);
        let tabs = inspector_tabs(layout);
        if contains(tabs.layout, pointer) {
            self.commit_edit();
            self.inspector_tab = InspectorTab::Layout;
            return true;
        }
        if contains(tabs.logic, pointer) {
            self.commit_edit();
            self.inspector_tab = InspectorTab::Logic;
            return true;
        }
        let selected = self.model.selected;
        if self.inspector_tab == InspectorTab::Logic {
            if contains(controls.binding, pointer) {
                self.begin_edit(EditField::Binding);
            } else if contains(controls.bind_property, pointer) {
                self.begin_edit(EditField::BindProperty);
            } else if contains(controls.command, pointer) {
                self.begin_edit(EditField::Command);
            } else {
                return false;
            }
            return true;
        }
        if contains(controls.name, pointer) {
            self.begin_edit(EditField::Name);
        } else if contains(controls.text, pointer) {
            self.begin_edit(EditField::Text);
        } else if contains(controls.class, pointer) {
            self.begin_edit(EditField::Class);
        } else if contains(controls.visible, pointer) {
            self.commit_edit();
            self.model.edit(|document| {
                let node = document.node_mut(selected).unwrap();
                node.visible = !node.visible;
            });
        } else if contains(controls.x_minus, pointer) {
            self.adjust_number("x", -4.0);
        } else if contains(controls.x_plus, pointer) {
            self.adjust_number("x", 4.0);
        } else if contains(controls.y_minus, pointer) {
            self.adjust_number("y", -4.0);
        } else if contains(controls.y_plus, pointer) {
            self.adjust_number("y", 4.0);
        } else if contains(controls.w_minus, pointer) {
            self.adjust_number("width", -8.0);
        } else if contains(controls.w_plus, pointer) {
            self.adjust_number("width", 8.0);
        } else if contains(controls.h_minus, pointer) {
            self.adjust_number("height", -8.0);
        } else if contains(controls.h_plus, pointer) {
            self.adjust_number("height", 8.0);
        } else {
            return false;
        }
        true
    }

    fn begin_edit(&mut self, field: EditField) {
        self.commit_edit();
        let node = self.model.document.node(self.model.selected).unwrap();
        self.edit_buffer = match field {
            EditField::Name => node.name.clone(),
            EditField::Text => node.text.clone(),
            EditField::Class => node.attributes.get("class").cloned().unwrap_or_default(),
            EditField::Binding => node.attributes.get("bind").cloned().unwrap_or_default(),
            EditField::BindProperty => node
                .attributes
                .get("bind-property")
                .cloned()
                .unwrap_or_else(|| default_bind_property(node.kind).into()),
            EditField::Command => node.attributes.get("on-click").cloned().unwrap_or_default(),
        };
        self.editing = Some(field);
        self.status = "输入新值，按 Return 提交，Esc 取消".into();
    }

    fn adjust_number(&mut self, property: &str, delta: f32) {
        self.commit_edit();
        let selected = self.model.selected;
        self.model.edit(|document| {
            let node = document.node_mut(selected).unwrap();
            match property {
                "x" => node.position.x += delta,
                "y" => node.position.y += delta,
                "width" => node.size.x = (node.size.x + delta).max(24.0),
                "height" => node.size.y = (node.size.y + delta).max(20.0),
                _ => {}
            }
        });
        self.status = format!("已更新 {property}");
    }

    fn hit_preview(&self, point: Vec2, layout: EditorLayout) -> Option<NodeId> {
        let (document_rect, scale) =
            document_view(&self.model, layout.viewport, self.device.size());
        let logical = self
            .model
            .document
            .layout(Rect::from_min_max(Vec2::ZERO, self.device.size()));
        logical.into_iter().rev().find_map(|(id, bounds)| {
            let screen = map_document_rect(bounds, document_rect.min, scale);
            (contains(screen, point)
                && self
                    .model
                    .document
                    .node(id)
                    .is_some_and(|node| node.visible))
            .then_some(id)
        })
    }

    fn slider_value_at(&self, id: NodeId, point: Vec2, layout: EditorLayout) -> f64 {
        let (document_rect, scale) =
            document_view(&self.model, layout.viewport, self.device.size());
        let bounds = self
            .model
            .document
            .layout(Rect::from_min_max(Vec2::ZERO, self.device.size()))
            .into_iter()
            .find(|(candidate, _)| *candidate == id)
            .map(|(_, bounds)| map_document_rect(bounds, document_rect.min, scale));
        bounds
            .map(|bounds| ((point.x - bounds.min.x) / bounds.width()).clamp(0.0, 1.0) as f64)
            .unwrap_or(0.0)
    }

    fn preview_node(&self, node: &UiNode) -> UiNode {
        let mut preview = node.clone();
        if !self.preview_active {
            return preview;
        }
        let Some(path) = node.attributes.get("bind") else {
            return preview;
        };
        let Some(value) = self.view_model.get(path) else {
            return preview;
        };
        match node
            .attributes
            .get("bind-property")
            .map(String::as_str)
            .unwrap_or_else(|| default_bind_property(node.kind))
        {
            "text" => preview.text = value.to_string_lossy(),
            "value" => {
                if let Some(number) = value.as_f64() {
                    preview
                        .attributes
                        .insert("preview-value".into(), number.to_string());
                }
            }
            _ => {}
        }
        preview
    }

    pub fn insert_text(&mut self, text: &str) {
        if self.editing.is_some() {
            self.edit_buffer
                .extend(text.chars().filter(|character| !character.is_control()));
        }
    }

    pub fn backspace(&mut self) {
        if self.editing.is_some() {
            self.edit_buffer.pop();
        }
    }

    pub fn select_all_edit(&mut self) {
        if self.editing.is_some() {
            // The editor uses a compact immediate text buffer rather than a
            // platform text widget. Clearing here gives Cmd/Ctrl+A followed by
            // typing the expected replace-all behavior.
            self.edit_buffer.clear();
        }
    }

    pub fn commit_edit(&mut self) {
        let Some(field) = self.editing.take() else {
            return;
        };
        let selected = self.model.selected;
        let value = self.edit_buffer.trim().to_string();
        if !value.is_empty() || field == EditField::Text {
            self.model.edit(|document| {
                let node = document.node_mut(selected).unwrap();
                match field {
                    EditField::Name => node.name = value,
                    EditField::Text => node.text = value,
                    EditField::Class => {
                        if value.is_empty() {
                            node.attributes.remove("class");
                        } else {
                            node.attributes.insert("class".into(), value);
                        }
                    }
                    EditField::Binding => set_optional_attribute(node, "bind", value),
                    EditField::BindProperty => set_optional_attribute(node, "bind-property", value),
                    EditField::Command => set_optional_attribute(node, "on-click", value),
                }
            });
            self.status = "属性已更新".into();
        }
        self.edit_buffer.clear();
    }

    pub fn cancel_edit(&mut self) {
        self.editing = None;
        self.edit_buffer.clear();
        self.drag = DragState::None;
        self.status = "已取消当前操作".into();
    }

    pub fn save(&mut self) {
        self.commit_edit();
        let css_path = self.save_path.with_file_name("dashboard.eui.css");
        match self.model.document.save_assets(&self.save_path, &css_path) {
            Ok(()) => {
                self.model.dirty = false;
                self.status = format!(
                    "已保存 XML + CSS 到 {}",
                    self.save_path.parent().unwrap().display()
                );
            }
            Err(error) => self.status = format!("保存失败：{error}"),
        }
    }

    pub fn undo(&mut self) {
        self.commit_edit();
        self.status = if self.model.undo() {
            "已撤销"
        } else {
            "没有可撤销的操作"
        }
        .into();
    }

    pub fn redo(&mut self) {
        self.commit_edit();
        self.status = if self.model.redo() {
            "已重做"
        } else {
            "没有可重做的操作"
        }
        .into();
    }

    pub fn duplicate_selected(&mut self) {
        self.commit_edit();
        let selected = self.model.selected;
        match self
            .model
            .edit(|document| document.duplicate_node(selected))
        {
            Ok(copy) => {
                self.model.selected = copy;
                self.status = format!("已复制为 Node {copy}");
            }
            Err(error) => self.status = error,
        }
    }

    pub fn delete_selected(&mut self) {
        self.commit_edit();
        let selected = self.model.selected;
        let parent = self
            .model
            .document
            .parent_of(selected)
            .unwrap_or(self.model.document.root);
        if self.model.edit(|document| document.remove_node(selected)) {
            self.model.selected = parent;
            self.status = "控件已删除".into();
        } else {
            self.status = "根节点不能删除".into();
        }
    }

    fn cycle_theme(&mut self) {
        self.commit_edit();
        self.theme_variant = (self.theme_variant + 1) % 3;
        let stylesheet = match self.theme_variant {
            1 => warm_stylesheet(),
            2 => midnight_stylesheet(),
            _ => default_editor_stylesheet(),
        };
        self.model
            .edit(|document| document.stylesheet = stylesheet.into());
        self.code_tab = CodeTab::Css;
        self.status = format!(
            "已切换样式主题：{}",
            ["Ocean", "Warm", "Midnight"][self.theme_variant]
        );
    }

    pub fn build_mesh(&mut self, size: Vec2) -> UiMesh {
        let layout = EditorLayout::new(size);
        let mut font = self.font_atlas.borrow_mut();
        let images = self.image_atlas.borrow();
        let mut renderer = Renderer::new(&mut font, Some(&images));
        let stylesheet = StyleSheet::parse(&self.model.document.stylesheet).ok();
        self.draw_toolbar(&mut renderer, layout);
        self.draw_palette(&mut renderer, layout);
        self.draw_hierarchy(&mut renderer, layout);
        self.draw_viewport(&mut renderer, layout, stylesheet.as_ref());
        self.draw_code(&mut renderer, layout);
        self.draw_inspector(&mut renderer, layout);
        self.draw_status(&mut renderer, layout);
        self.draw_drag(&mut renderer);
        renderer.into_mesh()
    }

    fn draw_toolbar(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.toolbar,
            Some(Color32::from_rgb(21, 24, 29)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_rounded_rect(rect(16.0, 12.0, 34.0, 34.0), 8.0, Some(ACCENT), None);
        renderer.draw_text(
            Vec2::new(28.0, 17.0),
            "C",
            Color32::white(),
            18.0,
            Some(20.0),
        );
        renderer.draw_text(
            Vec2::new(62.0, 10.0),
            "CELL UI EDITOR",
            TEXT,
            16.0,
            Some(180.0),
        );
        renderer.draw_text(
            Vec2::new(62.0, 32.0),
            &format!(
                "{}{}",
                self.model.document.title,
                if self.model.dirty {
                    "  • 未保存"
                } else {
                    ""
                }
            ),
            MUTED,
            11.0,
            Some(220.0),
        );
        let buttons = toolbar_buttons(layout);
        draw_button(renderer, buttons.save, "保存", ACCENT, true);
        draw_button(
            renderer,
            buttons.undo,
            "撤销",
            SURFACE,
            self.model.can_undo(),
        );
        draw_button(
            renderer,
            buttons.redo,
            "重做",
            SURFACE,
            self.model.can_redo(),
        );
        draw_button(
            renderer,
            buttons.duplicate,
            "复制",
            SURFACE,
            self.model.selected != self.model.document.root,
        );
        draw_button(
            renderer,
            buttons.delete,
            "删除",
            Color32::from_rgb(74, 39, 44),
            self.model.selected != self.model.document.root,
        );
        draw_button(
            renderer,
            buttons.device,
            self.device.label(),
            Color32::from_rgb(38, 49, 61),
            true,
        );
        draw_button(
            renderer,
            buttons.dpi,
            &format!("{}×", self.dpi as u32),
            Color32::from_rgb(38, 49, 61),
            true,
        );
        draw_button(
            renderer,
            buttons.theme,
            "主题",
            Color32::from_rgb(52, 43, 66),
            true,
        );
        draw_button(
            renderer,
            buttons.preview,
            if self.preview_active {
                "停止预览"
            } else {
                "运行预览"
            },
            if self.preview_active {
                Color32::from_rgb(39, 121, 79)
            } else {
                Color32::from_rgb(43, 62, 78)
            },
            true,
        );
        renderer.draw_text(
            Vec2::new(layout.screen.max.x - 176.0, 20.0),
            "实时预览  ●",
            Color32::from_rgb(92, 205, 142),
            12.0,
            Some(150.0),
        );
    }

    fn draw_palette(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        panel_header(renderer, layout.palette, "控件库", "拖放到画布");
        let search = rect(12.0, layout.palette.min.y + 66.0, LEFT_WIDTH - 24.0, 32.0);
        renderer.draw_rounded_rect(
            search,
            5.0,
            Some(SURFACE),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_text(
            search.min + Vec2::new(11.0, 7.0),
            "搜索控件…",
            Color32::from_rgb(93, 103, 118),
            11.5,
            Some(search.width() - 20.0),
        );
        for (kind, bounds) in palette_cards(layout) {
            let active = matches!(self.drag, DragState::Palette(candidate) if candidate == kind);
            renderer.draw_rounded_rect(
                bounds,
                6.0,
                Some(if active {
                    Color32::from_rgb(41, 61, 78)
                } else {
                    Color32::from_rgb(34, 38, 45)
                }),
                Some(StrokeStyle::new(if active { ACCENT } else { BORDER }, 1.0)),
            );
            renderer.draw_rounded_rect(
                rect(bounds.min.x + 10.0, bounds.min.y + 9.0, 25.0, 25.0),
                5.0,
                Some(kind_color(kind)),
                None,
            );
            renderer.draw_text(
                Vec2::new(bounds.min.x + 44.0, bounds.min.y + 10.0),
                kind.tag(),
                TEXT,
                11.5,
                Some(bounds.width() - 52.0),
            );
        }
        renderer.draw_text(
            Vec2::new(13.0, layout.palette.min.y + 314.0),
            "组件模板",
            Color32::from_rgb(132, 146, 163),
            10.0,
            Some(90.0),
        );
        for (template, bounds) in template_cards(layout) {
            let active =
                matches!(self.drag, DragState::Template(candidate) if candidate == template);
            renderer.draw_rounded_rect(
                bounds,
                5.0,
                Some(if active {
                    Color32::from_rgb(51, 57, 75)
                } else {
                    Color32::from_rgb(36, 40, 48)
                }),
                Some(StrokeStyle::new(if active { ACCENT } else { BORDER }, 1.0)),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(7.0, 7.0),
                template.label(),
                TEXT,
                9.8,
                Some(bounds.width() - 12.0),
            );
        }
    }

    fn draw_hierarchy(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        panel_header(renderer, layout.hierarchy, "层级", "Widget Tree");
        renderer.push_clip(layout.hierarchy);
        for (id, depth, bounds) in hierarchy_rows(&self.model, layout) {
            let node = self.model.document.node(id).unwrap();
            if id == self.model.selected {
                renderer.draw_rect(bounds, Some(Color32::from_rgb(39, 65, 84)), None);
                renderer.draw_rect(
                    rect(bounds.min.x, bounds.min.y, 3.0, bounds.height()),
                    Some(ACCENT),
                    None,
                );
            }
            let x = bounds.min.x + 11.0 + depth as f32 * 15.0;
            if node.kind.is_container() {
                renderer.draw_text(
                    Vec2::new(x, bounds.min.y + 5.0),
                    "▾",
                    MUTED,
                    10.5,
                    Some(12.0),
                );
            }
            renderer.draw_circle(
                Vec2::new(x + 19.0, bounds.min.y + 12.5),
                4.0,
                Some(kind_color(node.kind)),
                None,
            );
            renderer.draw_text(
                Vec2::new(x + 30.0, bounds.min.y + 4.0),
                &node.name,
                if node.visible { TEXT } else { MUTED },
                11.0,
                Some(layout.hierarchy.width() - x - 36.0),
            );
        }
        let controls = hierarchy_controls(layout);
        for (bounds, label) in [
            (controls.up, "↑"),
            (controls.down, "↓"),
            (controls.outdent, "←"),
            (controls.indent, "→"),
        ] {
            draw_button(
                renderer,
                bounds,
                label,
                SURFACE,
                self.model.selected != self.model.document.root,
            );
        }
        renderer.pop_clip();
    }

    fn draw_viewport(
        &self,
        renderer: &mut Renderer<'_>,
        layout: EditorLayout,
        stylesheet: Option<&StyleSheet>,
    ) {
        renderer.draw_rect(
            layout.viewport,
            Some(Color32::from_rgb(35, 38, 44)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_text(
            layout.viewport.min + Vec2::new(14.0, 10.0),
            if self.preview_active {
                "LIVE PREVIEW"
            } else {
                "DESIGN"
            },
            MUTED,
            10.5,
            Some(80.0),
        );
        let (document_rect, scale) =
            document_view(&self.model, layout.viewport, self.device.size());
        let root_style = self
            .model
            .document
            .node(self.model.document.root)
            .and_then(|node| resolve_node_style(stylesheet, node));
        let canvas_background = style_color(root_style.as_ref(), "background")
            .unwrap_or(Color32::from_rgb(246, 247, 250));
        renderer.draw_rounded_rect(
            document_rect,
            4.0,
            Some(canvas_background),
            Some(StrokeStyle::new(Color32::from_rgb(82, 90, 102), 1.0)),
        );
        let document_layout = self
            .model
            .document
            .layout(Rect::from_min_max(Vec2::ZERO, self.device.size()));
        renderer.push_clip(document_rect);
        for (id, bounds) in &document_layout {
            if *id == self.model.document.root {
                continue;
            }
            let node = self.model.document.node(*id).unwrap();
            if node.visible {
                let preview = self.preview_node(node);
                draw_preview_node(
                    renderer,
                    &preview,
                    map_document_rect(*bounds, document_rect.min, scale),
                    resolve_node_style(stylesheet, &preview).as_ref(),
                );
            }
        }
        renderer.pop_clip();
        if let Some((_, bounds)) = document_layout
            .iter()
            .find(|(id, _)| *id == self.model.selected)
        {
            let selected = map_document_rect(*bounds, document_rect.min, scale);
            renderer.draw_rect(selected, None, Some(StrokeStyle::new(ACCENT, 2.0)));
            for corner in [
                selected.min,
                Vec2::new(selected.max.x, selected.min.y),
                selected.max,
                Vec2::new(selected.min.x, selected.max.y),
            ] {
                renderer.draw_rect(
                    Rect::from_min_max(corner - Vec2::splat(3.5), corner + Vec2::splat(3.5)),
                    Some(Color32::white()),
                    Some(StrokeStyle::new(ACCENT, 1.0)),
                );
            }
            renderer.draw_rounded_rect(
                rect(selected.min.x, selected.min.y - 21.0, 110.0, 18.0),
                3.0,
                Some(ACCENT),
                None,
            );
            renderer.draw_text(
                Vec2::new(selected.min.x + 6.0, selected.min.y - 19.0),
                self.model
                    .document
                    .node(self.model.selected)
                    .unwrap()
                    .kind
                    .tag(),
                Color32::white(),
                9.5,
                Some(98.0),
            );
        }
        renderer.draw_text(
            Vec2::new(document_rect.max.x - 84.0, document_rect.max.y + 8.0),
            &format!("{:.0}%", scale * 100.0),
            MUTED,
            10.5,
            Some(70.0),
        );
        renderer.draw_text(
            Vec2::new(document_rect.min.x, document_rect.max.y + 8.0),
            &format!(
                "{}  {:.0}×{:.0}  {}× DPI",
                self.device.label(),
                self.device.size().x,
                self.device.size().y,
                self.dpi as u32
            ),
            MUTED,
            10.5,
            Some(260.0),
        );
    }

    fn draw_code(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.code,
            Some(Color32::from_rgb(18, 20, 25)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        let tabs = code_tabs(layout);
        for (tab, bounds, label) in [
            (CodeTab::Xml, tabs.xml, "XML"),
            (CodeTab::Css, tabs.css, "CSS"),
        ] {
            renderer.draw_rounded_rect(
                bounds,
                4.0,
                Some(if self.code_tab == tab {
                    Color32::from_rgb(44, 59, 74)
                } else {
                    Color32::from_rgb(25, 28, 34)
                }),
                Some(StrokeStyle::new(
                    if self.code_tab == tab { ACCENT } else { BORDER },
                    1.0,
                )),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(10.0, 5.0),
                label,
                if self.code_tab == tab { TEXT } else { MUTED },
                10.0,
                Some(bounds.width() - 16.0),
            );
        }
        renderer.draw_text(
            layout.code.min + Vec2::new(112.0, 11.0),
            if self.code_tab == CodeTab::Xml {
                "结构由编辑器实时生成"
            } else {
                "EUI CSS 已解析并应用到画布"
            },
            MUTED,
            10.5,
            Some(180.0),
        );
        renderer.push_clip(layout.code);
        let source = if self.code_tab == CodeTab::Xml {
            self.model.document.to_xml()
        } else {
            self.model.document.stylesheet.clone()
        };
        for (index, line) in source.lines().take(7).enumerate() {
            renderer.draw_text(
                layout.code.min + Vec2::new(15.0, 34.0 + index as f32 * 17.0),
                &format!("{:>2}  {}", index + 1, line),
                if line.trim_start().starts_with('<') {
                    Color32::from_rgb(136, 188, 232)
                } else {
                    Color32::from_rgb(190, 198, 210)
                },
                10.5,
                Some(layout.code.width() - 28.0),
            );
        }
        renderer.pop_clip();
    }

    fn draw_inspector(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        panel_header(renderer, layout.inspector, "Inspector", "Schema 属性编辑");
        let node = self.model.document.node(self.model.selected).unwrap();
        renderer.draw_rounded_rect(
            rect(
                layout.inspector.min.x + 16.0,
                layout.inspector.min.y + 67.0,
                42.0,
                42.0,
            ),
            8.0,
            Some(kind_color(node.kind)),
            None,
        );
        renderer.draw_text(
            Vec2::new(layout.inspector.min.x + 69.0, layout.inspector.min.y + 68.0),
            node.kind.tag(),
            TEXT,
            14.0,
            Some(180.0),
        );
        renderer.draw_text(
            Vec2::new(layout.inspector.min.x + 69.0, layout.inspector.min.y + 91.0),
            &format!("Node {} · {} children", node.id, node.children.len()),
            MUTED,
            10.5,
            Some(190.0),
        );
        let controls = inspector_controls(layout);
        let tabs = inspector_tabs(layout);
        for (tab, bounds, label) in [
            (InspectorTab::Layout, tabs.layout, "布局样式"),
            (InspectorTab::Logic, tabs.logic, "绑定逻辑"),
        ] {
            renderer.draw_rounded_rect(
                bounds,
                4.0,
                Some(if self.inspector_tab == tab {
                    Color32::from_rgb(42, 59, 73)
                } else {
                    SURFACE
                }),
                Some(StrokeStyle::new(
                    if self.inspector_tab == tab {
                        ACCENT
                    } else {
                        BORDER
                    },
                    1.0,
                )),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(13.0, 7.0),
                label,
                if self.inspector_tab == tab {
                    TEXT
                } else {
                    MUTED
                },
                10.5,
                Some(bounds.width() - 20.0),
            );
        }
        if self.inspector_tab == InspectorTab::Logic {
            draw_section_label(
                renderer,
                Vec2::new(layout.inspector.min.x + 16.0, controls.binding.min.y - 26.0),
                "DATA BINDING",
            );
            draw_property(
                renderer,
                "Path",
                controls.binding,
                if self.editing == Some(EditField::Binding) {
                    &self.edit_buffer
                } else {
                    node.attributes
                        .get("bind")
                        .map(String::as_str)
                        .unwrap_or("—")
                },
                self.editing == Some(EditField::Binding),
            );
            draw_property(
                renderer,
                "Property",
                controls.bind_property,
                if self.editing == Some(EditField::BindProperty) {
                    &self.edit_buffer
                } else {
                    node.attributes
                        .get("bind-property")
                        .map(String::as_str)
                        .unwrap_or_else(|| default_bind_property(node.kind))
                },
                self.editing == Some(EditField::BindProperty),
            );
            draw_section_label(
                renderer,
                Vec2::new(layout.inspector.min.x + 16.0, controls.command.min.y - 25.0),
                "BLUEPRINT COMMAND",
            );
            draw_property(
                renderer,
                "On Click",
                controls.command,
                if self.editing == Some(EditField::Command) {
                    &self.edit_buffer
                } else {
                    node.attributes
                        .get("on-click")
                        .map(String::as_str)
                        .unwrap_or("—")
                },
                self.editing == Some(EditField::Command),
            );
            let card_y = controls.command.max.y + 30.0;
            renderer.draw_rounded_rect(
                rect(
                    layout.inspector.min.x + 16.0,
                    card_y,
                    layout.inspector.width() - 32.0,
                    122.0,
                ),
                7.0,
                Some(SURFACE),
                Some(StrokeStyle::new(BORDER, 1.0)),
            );
            renderer.draw_text(
                Vec2::new(layout.inspector.min.x + 29.0, card_y + 13.0),
                "ViewModel Preview",
                Color32::from_rgb(144, 186, 218),
                11.0,
                Some(190.0),
            );
            let bound_value = node
                .attributes
                .get("bind")
                .and_then(|path| self.view_model.get(path))
                .map(Value::to_string_lossy)
                .unwrap_or_else(|| "没有匹配的模拟值".into());
            renderer.draw_text(
                Vec2::new(layout.inspector.min.x + 29.0, card_y + 38.0),
                &bound_value,
                TEXT,
                11.0,
                Some(layout.inspector.width() - 58.0),
            );
            renderer.draw_text(
                Vec2::new(layout.inspector.min.x + 29.0, card_y + 69.0),
                "事件命名空间",
                MUTED,
                10.0,
                Some(110.0),
            );
            renderer.draw_text(
                Vec2::new(layout.inspector.min.x + 29.0, card_y + 88.0),
                "ui.command.* / ui.binding.*",
                Color32::from_rgb(170, 180, 195),
                10.5,
                Some(240.0),
            );
            return;
        }
        draw_section_label(
            renderer,
            Vec2::new(layout.inspector.min.x + 16.0, controls.name.min.y - 26.0),
            "IDENTITY",
        );
        draw_property(
            renderer,
            "ID",
            controls.name,
            if self.editing == Some(EditField::Name) {
                &self.edit_buffer
            } else {
                &node.name
            },
            self.editing == Some(EditField::Name),
        );
        draw_property(
            renderer,
            "Text",
            controls.text,
            if self.editing == Some(EditField::Text) {
                &self.edit_buffer
            } else if node.text.is_empty() {
                "—"
            } else {
                &node.text
            },
            self.editing == Some(EditField::Text),
        );
        draw_property(
            renderer,
            "Visible",
            controls.visible,
            if node.visible { "True" } else { "False" },
            false,
        );
        draw_property(
            renderer,
            "Class",
            controls.class,
            if self.editing == Some(EditField::Class) {
                &self.edit_buffer
            } else {
                node.attributes
                    .get("class")
                    .map(String::as_str)
                    .unwrap_or("—")
            },
            self.editing == Some(EditField::Class),
        );
        draw_section_label(
            renderer,
            Vec2::new(layout.inspector.min.x + 16.0, controls.x_minus.min.y - 25.0),
            "LAYOUT",
        );
        draw_number_row(
            renderer,
            "X",
            controls.x_minus,
            controls.x_plus,
            node.position.x,
        );
        draw_number_row(
            renderer,
            "Y",
            controls.y_minus,
            controls.y_plus,
            node.position.y,
        );
        draw_number_row(
            renderer,
            "Width",
            controls.w_minus,
            controls.w_plus,
            node.size.x,
        );
        draw_number_row(
            renderer,
            "Height",
            controls.h_minus,
            controls.h_plus,
            node.size.y,
        );
        renderer.draw_rounded_rect(
            rect(
                layout.inspector.min.x + 16.0,
                controls.h_plus.max.y + 34.0,
                layout.inspector.width() - 32.0,
                74.0,
            ),
            6.0,
            Some(SURFACE),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_text(
            Vec2::new(layout.inspector.min.x + 29.0, controls.h_plus.max.y + 46.0),
            "提示",
            Color32::from_rgb(144, 186, 218),
            10.5,
            Some(60.0),
        );
        renderer.draw_text(
            Vec2::new(layout.inspector.min.x + 29.0, controls.h_plus.max.y + 65.0),
            "点击文本属性后直接键入；",
            MUTED,
            10.5,
            Some(240.0),
        );
        renderer.draw_text(
            Vec2::new(layout.inspector.min.x + 29.0, controls.h_plus.max.y + 83.0),
            "使用层级底部按钮调整嵌套。",
            MUTED,
            10.5,
            Some(245.0),
        );
    }

    fn draw_status(&self, renderer: &mut Renderer<'_>, layout: EditorLayout) {
        renderer.draw_rect(
            layout.status,
            Some(Color32::from_rgb(19, 22, 27)),
            Some(StrokeStyle::new(BORDER, 1.0)),
        );
        renderer.draw_circle(
            Vec2::new(14.0, layout.status.min.y + 14.0),
            3.5,
            Some(if self.model.dirty {
                Color32::from_rgb(238, 178, 78)
            } else {
                Color32::from_rgb(86, 196, 131)
            }),
            None,
        );
        renderer.draw_text(
            Vec2::new(25.0, layout.status.min.y + 6.0),
            &self.status,
            Color32::from_rgb(168, 178, 192),
            10.5,
            Some(layout.status.width() - 210.0),
        );
        renderer.draw_text(
            Vec2::new(layout.status.max.x - 165.0, layout.status.min.y + 6.0),
            &format!("{} widgets", self.model.document.nodes.len()),
            MUTED,
            10.5,
            Some(150.0),
        );
    }

    fn draw_drag(&self, renderer: &mut Renderer<'_>) {
        let Some(pointer) = self.pointer else {
            return;
        };
        let (label, color) = match self.drag {
            DragState::Palette(kind) => (kind.tag(), kind_color(kind)),
            DragState::Template(template) => (template.label(), Color32::from_rgb(129, 108, 188)),
            DragState::None | DragState::Move { .. } => return,
        };
        let bounds = Rect::from_min_max(
            pointer + Vec2::new(14.0, 12.0),
            pointer + Vec2::new(142.0, 46.0),
        );
        renderer.draw_rounded_rect(
            bounds,
            6.0,
            Some(Color32::from_rgba_unmultiplied(34, 49, 62, 235)),
            Some(StrokeStyle::new(ACCENT, 1.0)),
        );
        renderer.draw_circle(
            Vec2::new(bounds.min.x + 17.0, bounds.min.y + 17.0),
            5.0,
            Some(color),
            None,
        );
        renderer.draw_text(
            bounds.min + Vec2::new(30.0, 8.0),
            label,
            TEXT,
            11.5,
            Some(90.0),
        );
    }
}

#[derive(Clone, Copy)]
struct ToolbarButtons {
    save: Rect,
    undo: Rect,
    redo: Rect,
    duplicate: Rect,
    delete: Rect,
    device: Rect,
    dpi: Rect,
    theme: Rect,
    preview: Rect,
}
fn toolbar_buttons(_layout: EditorLayout) -> ToolbarButtons {
    let x = 300.0;
    ToolbarButtons {
        save: rect(x, 13.0, 74.0, 32.0),
        undo: rect(x + 84.0, 13.0, 62.0, 32.0),
        redo: rect(x + 154.0, 13.0, 62.0, 32.0),
        duplicate: rect(x + 226.0, 13.0, 62.0, 32.0),
        delete: rect(x + 298.0, 13.0, 62.0, 32.0),
        device: rect(x + 378.0, 13.0, 82.0, 32.0),
        dpi: rect(x + 468.0, 13.0, 48.0, 32.0),
        theme: rect(x + 524.0, 13.0, 58.0, 32.0),
        preview: rect(x + 592.0, 13.0, 84.0, 32.0),
    }
}

fn palette_cards(layout: EditorLayout) -> Vec<(WidgetKind, Rect)> {
    WidgetKind::PALETTE
        .into_iter()
        .enumerate()
        .map(|(index, kind)| {
            let column = index % 2;
            let row = index / 2;
            (
                kind,
                rect(
                    12.0 + column as f32 * 119.0,
                    layout.palette.min.y + 116.0 + row as f32 * 50.0,
                    111.0,
                    40.0,
                ),
            )
        })
        .collect()
}

fn template_cards(layout: EditorLayout) -> Vec<(ComponentTemplate, Rect)> {
    ComponentTemplate::ALL
        .into_iter()
        .enumerate()
        .map(|(index, template)| {
            (
                template,
                rect(
                    12.0 + index as f32 * 79.0,
                    layout.palette.min.y + 334.0,
                    73.0,
                    29.0,
                ),
            )
        })
        .collect()
}

#[derive(Clone, Copy)]
struct CodeTabs {
    xml: Rect,
    css: Rect,
}

fn code_tabs(layout: EditorLayout) -> CodeTabs {
    CodeTabs {
        xml: rect(
            layout.code.min.x + 12.0,
            layout.code.min.y + 7.0,
            42.0,
            23.0,
        ),
        css: rect(
            layout.code.min.x + 59.0,
            layout.code.min.y + 7.0,
            42.0,
            23.0,
        ),
    }
}

fn hierarchy_rows(model: &EditorModel, layout: EditorLayout) -> Vec<(NodeId, usize, Rect)> {
    model
        .document
        .flattened()
        .into_iter()
        .enumerate()
        .map(|(index, (id, depth))| {
            (
                id,
                depth,
                rect(
                    0.0,
                    layout.hierarchy.min.y + 62.0 + index as f32 * 27.0,
                    layout.hierarchy.width(),
                    26.0,
                ),
            )
        })
        .filter(|(_, _, bounds)| bounds.max.y < layout.hierarchy.max.y - 42.0)
        .collect()
}

#[derive(Clone, Copy)]
struct HierarchyControls {
    up: Rect,
    down: Rect,
    outdent: Rect,
    indent: Rect,
}
fn hierarchy_controls(layout: EditorLayout) -> HierarchyControls {
    let y = layout.hierarchy.max.y - 36.0;
    HierarchyControls {
        up: rect(12.0, y, 48.0, 28.0),
        down: rect(66.0, y, 48.0, 28.0),
        outdent: rect(146.0, y, 48.0, 28.0),
        indent: rect(200.0, y, 48.0, 28.0),
    }
}

#[derive(Clone, Copy)]
struct InspectorControls {
    name: Rect,
    text: Rect,
    visible: Rect,
    class: Rect,
    binding: Rect,
    bind_property: Rect,
    command: Rect,
    x_minus: Rect,
    x_plus: Rect,
    y_minus: Rect,
    y_plus: Rect,
    w_minus: Rect,
    w_plus: Rect,
    h_minus: Rect,
    h_plus: Rect,
}
fn inspector_controls(layout: EditorLayout) -> InspectorControls {
    let x = layout.inspector.min.x + 104.0;
    let width = layout.inspector.width() - 121.0;
    let base = layout.inspector.min.y + 196.0;
    let numeric = |row: usize| {
        let y = base + 208.0 + row as f32 * 42.0;
        (
            rect(x, y, 32.0, 30.0),
            rect(x + width - 32.0, y, 32.0, 30.0),
        )
    };
    let (x_minus, x_plus) = numeric(0);
    let (y_minus, y_plus) = numeric(1);
    let (w_minus, w_plus) = numeric(2);
    let (h_minus, h_plus) = numeric(3);
    InspectorControls {
        name: rect(x, base, width, 31.0),
        text: rect(x, base + 42.0, width, 31.0),
        visible: rect(x, base + 84.0, width, 31.0),
        class: rect(x, base + 126.0, width, 31.0),
        binding: rect(x, base, width, 31.0),
        bind_property: rect(x, base + 42.0, width, 31.0),
        command: rect(x, base + 126.0, width, 31.0),
        x_minus,
        x_plus,
        y_minus,
        y_plus,
        w_minus,
        w_plus,
        h_minus,
        h_plus,
    }
}

#[derive(Clone, Copy)]
struct InspectorTabs {
    layout: Rect,
    logic: Rect,
}

fn inspector_tabs(layout: EditorLayout) -> InspectorTabs {
    InspectorTabs {
        layout: rect(
            layout.inspector.min.x + 16.0,
            layout.inspector.min.y + 122.0,
            132.0,
            30.0,
        ),
        logic: rect(
            layout.inspector.min.x + 154.0,
            layout.inspector.min.y + 122.0,
            140.0,
            30.0,
        ),
    }
}

fn document_view(_model: &EditorModel, viewport: Rect, size: Vec2) -> (Rect, f32) {
    let available = viewport.size() - Vec2::new(72.0, 76.0);
    let scale = (available.x / size.x)
        .min(available.y / size.y)
        .clamp(0.12, 1.0);
    let render_size = size * scale;
    let min = viewport.min
        + Vec2::new(
            (viewport.width() - render_size.x) * 0.5,
            43.0 + ((viewport.height() - 43.0 - render_size.y) * 0.5).max(0.0),
        );
    (Rect::from_min_max(min, min + render_size), scale)
}

fn map_document_rect(bounds: Rect, origin: Vec2, scale: f32) -> Rect {
    Rect::from_min_max(origin + bounds.min * scale, origin + bounds.max * scale)
}

fn clamp_node_position(
    document: &crate::model::EditorDocument,
    id: NodeId,
    position: Vec2,
    root_size: Vec2,
) -> Vec2 {
    let Some(node) = document.node(id) else {
        return position;
    };
    let parent_size = document
        .parent_of(id)
        .and_then(|parent| {
            if parent == document.root {
                Some(root_size)
            } else {
                document.node(parent).map(|node| node.size)
            }
        })
        .unwrap_or(root_size);
    Vec2::new(
        position
            .x
            .clamp(0.0, (parent_size.x - node.size.x - 36.0).max(0.0)),
        position
            .y
            .clamp(0.0, (parent_size.y - node.size.y - 36.0).max(0.0)),
    )
}

fn draw_preview_node(
    renderer: &mut Renderer<'_>,
    node: &UiNode,
    bounds: Rect,
    style: Option<&ResolvedStyle>,
) {
    let foreground = style_color(style, "color").unwrap_or(Color32::from_rgb(39, 47, 58));
    let background = style_color(style, "background");
    let border = style_color(style, "border-color");
    let border_width = style_f32(style, "border-width").unwrap_or(1.0);
    let corner_radius = style_f32(style, "corner-radius").unwrap_or(5.0);
    match node.kind {
        WidgetKind::Canvas => {}
        WidgetKind::Panel | WidgetKind::VBox | WidgetKind::HBox => {
            renderer.draw_rounded_rect(
                bounds,
                corner_radius,
                Some(background.unwrap_or(Color32::from_rgb(237, 240, 244))),
                Some(StrokeStyle::new(
                    border.unwrap_or(Color32::from_rgb(201, 207, 216)),
                    border_width,
                )),
            );
        }
        WidgetKind::Label => {
            renderer.draw_text(
                bounds.min + Vec2::new(2.0, 4.0),
                &node.text,
                foreground,
                style_f32(style, "font-size").unwrap_or((bounds.height() * 0.48).clamp(10.0, 18.0)),
                Some(bounds.width() - 4.0),
            );
        }
        WidgetKind::Button => {
            renderer.draw_rounded_rect(
                bounds,
                corner_radius.max(4.0),
                Some(background.unwrap_or(Color32::from_rgb(55, 132, 194))),
                Some(StrokeStyle::new(
                    border.unwrap_or(Color32::from_rgb(35, 106, 166)),
                    border_width,
                )),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(13.0, (bounds.height() - 14.0) * 0.5),
                &node.text,
                style_color(style, "color").unwrap_or(Color32::white()),
                12.0,
                Some(bounds.width() - 24.0),
            );
        }
        WidgetKind::TextInput => {
            renderer.draw_rounded_rect(
                bounds,
                5.0,
                Some(background.unwrap_or(Color32::white())),
                Some(StrokeStyle::new(
                    border.unwrap_or(Color32::from_rgb(178, 186, 198)),
                    border_width,
                )),
            );
            renderer.draw_text(
                bounds.min + Vec2::new(10.0, (bounds.height() - 14.0) * 0.5),
                &node.text,
                foreground,
                11.5,
                Some(bounds.width() - 20.0),
            );
        }
        WidgetKind::Slider => {
            let y = bounds.min.y + bounds.height() * 0.5;
            let value = node
                .attributes
                .get("preview-value")
                .and_then(|value| value.parse::<f32>().ok())
                .unwrap_or(0.58)
                .clamp(0.0, 1.0);
            renderer.draw_rounded_rect(
                rect(bounds.min.x, y - 2.0, bounds.width(), 4.0),
                2.0,
                Some(Color32::from_rgb(196, 203, 213)),
                None,
            );
            renderer.draw_rounded_rect(
                rect(bounds.min.x, y - 2.0, bounds.width() * value, 4.0),
                2.0,
                Some(background.unwrap_or(ACCENT)),
                None,
            );
            renderer.draw_circle(
                Vec2::new(bounds.min.x + bounds.width() * value, y),
                7.0,
                Some(Color32::white()),
                Some(StrokeStyle::new(background.unwrap_or(ACCENT), 2.0)),
            );
        }
    }
}

fn resolve_node_style(stylesheet: Option<&StyleSheet>, node: &UiNode) -> Option<ResolvedStyle> {
    stylesheet?
        .resolve(&UiElement {
            tag: node.kind.tag().into(),
            attributes: node.attributes.clone(),
            children: Vec::new(),
            text: node.text.clone(),
        })
        .ok()
}

fn style_color(style: Option<&ResolvedStyle>, property: &str) -> Option<Color32> {
    Color32::from_hex_str(style?.get(property)?).ok()
}

fn style_f32(style: Option<&ResolvedStyle>, property: &str) -> Option<f32> {
    style?.get(property)?.parse().ok()
}

fn panel_header(renderer: &mut Renderer<'_>, bounds: Rect, title: &str, subtitle: &str) {
    renderer.draw_rect(bounds, Some(PANEL), Some(StrokeStyle::new(BORDER, 1.0)));
    renderer.draw_text(
        bounds.min + Vec2::new(15.0, 12.0),
        title,
        TEXT,
        14.0,
        Some(120.0),
    );
    renderer.draw_text(
        bounds.min + Vec2::new(15.0, 36.0),
        subtitle,
        MUTED,
        10.5,
        Some(180.0),
    );
}

fn draw_button(
    renderer: &mut Renderer<'_>,
    bounds: Rect,
    label: &str,
    fill: Color32,
    enabled: bool,
) {
    renderer.draw_rounded_rect(
        bounds,
        5.0,
        Some(if enabled {
            fill
        } else {
            Color32::from_rgb(31, 34, 40)
        }),
        Some(StrokeStyle::new(
            if enabled {
                Color32::from_rgb(67, 76, 89)
            } else {
                Color32::from_rgb(45, 49, 57)
            },
            1.0,
        )),
    );
    renderer.draw_text(
        bounds.min + Vec2::new(12.0, (bounds.height() - 14.0) * 0.5),
        label,
        if enabled {
            TEXT
        } else {
            Color32::from_rgb(91, 99, 111)
        },
        11.5,
        Some(bounds.width() - 20.0),
    );
}

fn draw_section_label(renderer: &mut Renderer<'_>, origin: Vec2, text: &str) {
    renderer.draw_text(
        origin,
        text,
        Color32::from_rgb(119, 145, 167),
        10.0,
        Some(100.0),
    );
}

fn draw_property(
    renderer: &mut Renderer<'_>,
    label: &str,
    bounds: Rect,
    value: &str,
    editing: bool,
) {
    renderer.draw_text(
        Vec2::new(bounds.min.x - 87.0, bounds.min.y + 8.0),
        label,
        Color32::from_rgb(164, 173, 186),
        10.5,
        Some(78.0),
    );
    renderer.draw_rounded_rect(
        bounds,
        4.0,
        Some(SURFACE),
        Some(StrokeStyle::new(if editing { ACCENT } else { BORDER }, 1.0)),
    );
    renderer.draw_text(
        bounds.min + Vec2::new(8.0, 7.0),
        value,
        TEXT,
        10.5,
        Some(bounds.width() - 16.0),
    );
}

fn draw_number_row(renderer: &mut Renderer<'_>, label: &str, minus: Rect, plus: Rect, value: f32) {
    renderer.draw_text(
        Vec2::new(minus.min.x - 87.0, minus.min.y + 8.0),
        label,
        Color32::from_rgb(164, 173, 186),
        10.5,
        Some(78.0),
    );
    draw_button(renderer, minus, "−", SURFACE, true);
    draw_button(renderer, plus, "+", SURFACE, true);
    renderer.draw_text(
        Vec2::new(minus.max.x + 8.0, minus.min.y + 8.0),
        &format!("{value:.0}"),
        TEXT,
        10.5,
        Some((plus.min.x - minus.max.x - 16.0).max(10.0)),
    );
}

fn kind_color(kind: WidgetKind) -> Color32 {
    match kind {
        WidgetKind::Canvas => Color32::from_rgb(111, 128, 151),
        WidgetKind::Panel => Color32::from_rgb(103, 151, 180),
        WidgetKind::VBox | WidgetKind::HBox => Color32::from_rgb(92, 165, 145),
        WidgetKind::Label => Color32::from_rgb(169, 128, 200),
        WidgetKind::Button => Color32::from_rgb(66, 147, 210),
        WidgetKind::TextInput => Color32::from_rgb(213, 144, 77),
        WidgetKind::Slider => Color32::from_rgb(199, 105, 120),
    }
}

fn default_save_path() -> PathBuf {
    let current = std::env::current_dir().ok();
    if let Some(workspace) = current.filter(|path| path.join("Cargo.toml").is_file()) {
        return workspace.join("target/cell_ui_editor/dashboard.eui.xml");
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/cell_ui_editor/dashboard.eui.xml")
}

fn set_optional_attribute(node: &mut UiNode, key: &str, value: String) {
    if value.is_empty() {
        node.attributes.remove(key);
    } else {
        node.attributes.insert(key.into(), value);
    }
}

fn default_bind_property(kind: WidgetKind) -> &'static str {
    match kind {
        WidgetKind::Label | WidgetKind::Button | WidgetKind::TextInput => "text",
        WidgetKind::Slider => "value",
        _ => "text",
    }
}

fn sample_view_model() -> BTreeMap<String, Value> {
    BTreeMap::from([
        (
            "dashboard.title".into(),
            Value::Text("实时绑定 · 欢迎回来".into()),
        ),
        ("dashboard.progress".into(), Value::Float(0.72)),
        ("profile.name".into(), Value::Text("Cell Creator".into())),
        ("auth.email".into(), Value::Text("creator@cell.dev".into())),
    ])
}

fn default_editor_stylesheet() -> &'static str {
    r#"Canvas { background: #f7f8fb; color: #26303d; }
.card { background: #ffffff; border-color: #d9dee7; border-width: 1; corner-radius: 10; }
.toolbar { background: #eef2f7; border-color: #d6dce6; corner-radius: 8; }
.title { color: #1f2a37; font-size: 22; }
.muted { color: #738094; }
.primary { background: #3784c2; color: #ffffff; }
.secondary { background: #e8edf3; color: #344052; }
.danger { background: #b64d5c; color: #ffffff; }
"#
}

fn warm_stylesheet() -> &'static str {
    r#"Canvas { background: #fff8ef; color: #46372d; }
.card { background: #fffdf9; border-color: #e8cfb4; border-width: 1; corner-radius: 12; }
.toolbar { background: #f6e7d5; border-color: #dec1a2; corner-radius: 8; }
.title { color: #6b3f27; font-size: 22; }
.muted { color: #8e7563; }
.primary { background: #c56d3d; color: #ffffff; }
.secondary { background: #f0dfcc; color: #5f4737; }
.danger { background: #b94f55; color: #ffffff; }
"#
}

fn midnight_stylesheet() -> &'static str {
    r#"Canvas { background: #161b24; color: #e5eaf2; }
.card { background: #222a36; border-color: #3c485b; border-width: 1; corner-radius: 10; }
.toolbar { background: #202936; border-color: #3b4759; corner-radius: 8; }
.title { color: #f1f5fb; font-size: 22; }
.muted { color: #9aa8bb; }
.primary { background: #4f9bd3; color: #ffffff; }
.secondary { background: #344154; color: #e9eef6; }
.danger { background: #b95062; color: #ffffff; }
"#
}
