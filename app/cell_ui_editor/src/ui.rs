use std::{
    collections::{BTreeMap, HashMap},
    time::{Duration, Instant},
};

use eui::{
    BuildOutput, ButtonEvent, DeclarativeError, Inspector, InspectorCategory, InspectorEvent,
    InspectorProperty, InspectorValue, Panel, SizeBox, StyleSheet, TreeNode, TreeNodeId, TreeView,
    UiDocument, UiFrame, UiRuntime, UiScene, UiValue, WidgetFactoryRegistry, WidgetId,
};
use input::UiInputFrame;
use math::{Color32, Vec2};

use crate::runtime::{BenchmarkStep, CellUiEditorApplication, ProcessedUiFrame};
use crate::{ComponentTemplate, EditorModel, NodeId, WidgetKind};

const SHELL_XML: &str = include_str!("../ui/cell_ui_editor.eui.xml");
const SHELL_CSS: &str = include_str!("../ui/cell_ui_editor.eui.css");
const INITIAL_SIZE: Vec2 = Vec2::new(1440.0, 860.0);

#[derive(Clone, Copy)]
struct LayoutIds {
    root: WidgetId,
    tree: WidgetId,
    inspector: WidgetId,
}

pub struct UiEditor {
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
    ids: LayoutIds,
    editor: EditorModel,
    tree_nodes: HashMap<TreeNodeId, NodeId>,
    size: Vec2,
    status: String,
    device: &'static str,
    preview: bool,
    performance_stages: Vec<(String, Duration)>,
}

impl UiEditor {
    pub fn new() -> Self {
        Self::new_with_size(INITIAL_SIZE)
    }

    fn new_with_size(size: Vec2) -> Self {
        let editor = EditorModel::default();
        let status = "就绪 · 编辑器界面由 EUI XML 声明".to_string();
        let (runtime, output, view_model, ids, tree_nodes) =
            build_runtime(&editor, size, &status, "桌面 · 960 × 600")
                .expect("failed to build declarative Cell UI Editor");
        Self {
            runtime,
            output,
            view_model,
            ids,
            editor,
            tree_nodes,
            size,
            status,
            device: "桌面",
            preview: false,
            performance_stages: Vec::new(),
        }
    }

    fn rebuild(&mut self) {
        let device_label = match self.device {
            "平板" => "平板 · 768 × 1024",
            "手机" => "手机 · 390 × 844",
            _ => "桌面 · 960 × 600",
        };
        let resources = (self.runtime.font_atlas(), self.runtime.image_atlas());
        match build_runtime_profiled(
            &self.editor,
            self.size,
            &self.status,
            device_label,
            Some(resources),
        ) {
            Ok(((runtime, output, model, ids, nodes), stages)) => {
                self.runtime = runtime;
                self.output = output;
                self.view_model = model;
                self.ids = ids;
                self.tree_nodes = nodes;
                self.performance_stages = stages;
            }
            Err(error) => self.status = format!("构建失败：{error}"),
        }
    }

    fn set_status(&mut self, value: impl Into<String>) {
        self.status = value.into();
        self.view_model
            .insert("ui.status".into(), UiValue::Text(self.status.clone()));
    }

    fn select_node_incremental(&mut self, node: NodeId, tree_id: Option<TreeNodeId>) -> bool {
        let Some(selected) = self.editor.document.node(node) else {
            return false;
        };
        let selected_name = selected.name.clone();
        self.editor.selected = node;
        self.set_status(format!("已选择 {selected_name}"));

        let categories = inspector_categories(&self.editor);
        let subtitle = self
            .editor
            .document
            .node(node)
            .map(|selected| format!("{} · {}", selected.kind.tag(), selected.name));
        let scene = self.runtime.scene_mut();
        if let Some(tree_id) = tree_id
            && let Some(tree) = scene
                .widget_mut(self.ids.tree)
                .and_then(|widget| widget.as_any_mut().downcast_mut::<TreeView>())
        {
            tree.set_selected(Some(tree_id));
        }
        self.output.apply_bindings(scene, &self.view_model);
        if let Some(inspector) = scene
            .widget_mut(self.ids.inspector)
            .and_then(|widget| widget.as_any_mut().downcast_mut::<Inspector>())
        {
            inspector.set_categories(categories);
            if let Some(subtitle) = subtitle {
                inspector.set_subtitle(subtitle);
            }
        }
        true
    }

    fn tree_id_for_node(&self, node: NodeId) -> Option<TreeNodeId> {
        self.tree_nodes
            .iter()
            .find_map(|(tree, mapped)| (*mapped == node).then_some(*tree))
    }

    fn target_container(&self) -> NodeId {
        let selected = self.editor.selected;
        let document = &self.editor.document;
        let mut target = if document
            .node(selected)
            .is_some_and(|node| node.kind.is_container())
        {
            selected
        } else {
            document.parent_of(selected).unwrap_or(document.root)
        };
        if document
            .node(target)
            .is_some_and(|node| node.kind == WidgetKind::Canvas && !node.children.is_empty())
        {
            let child = document.node(target).unwrap().children[0];
            if document
                .node(child)
                .is_some_and(|node| node.kind.is_container())
            {
                target = child;
            }
        }
        target
    }

    fn execute(&mut self, command: &str) -> bool {
        if let Some(name) = command.strip_prefix("palette.") {
            let Some(kind) = parse_kind(name) else {
                return false;
            };
            let parent = self.target_container();
            match self.editor.edit(|doc| doc.add_node(parent, kind)) {
                Ok(id) => {
                    self.editor.selected = id;
                    self.set_status(format!("已添加 {} · XML 控件树已重建", kind.tag()));
                }
                Err(error) => self.set_status(error),
            }
            return true;
        }
        if let Some(name) = command.strip_prefix("template.") {
            let Some(template) = parse_template(name) else {
                return false;
            };
            let parent = self.target_container();
            match self.editor.edit(|doc| doc.add_template(parent, template)) {
                Ok(id) => {
                    self.editor.selected = id;
                    self.set_status(format!("已添加组件模板：{}", template.label()));
                }
                Err(error) => self.set_status(error),
            }
            return true;
        }
        let selected = self.editor.selected;
        match command {
            "document.save" => {
                let result = self.editor.document.save_assets(
                    "app/cell_ui_editor/generated/dashboard.eui.xml",
                    "app/cell_ui_editor/generated/dashboard.eui.css",
                );
                match result {
                    Ok(()) => {
                        self.editor.dirty = false;
                        self.set_status("已保存 generated/dashboard.eui.xml 与 .css");
                    }
                    Err(error) => self.set_status(format!("保存失败：{error}")),
                }
            }
            "document.undo" => {
                let changed = self.editor.undo();
                self.set_status(if changed {
                    "已撤销"
                } else {
                    "没有可撤销操作"
                });
            }
            "document.redo" => {
                let changed = self.editor.redo();
                self.set_status(if changed {
                    "已恢复"
                } else {
                    "没有可恢复操作"
                });
            }
            "document.duplicate" => match self.editor.edit(|doc| doc.duplicate_node(selected)) {
                Ok(id) => {
                    self.editor.selected = id;
                    self.set_status("已复制当前控件");
                }
                Err(error) => self.set_status(error),
            },
            "document.delete" => {
                let parent = self
                    .editor
                    .document
                    .parent_of(selected)
                    .unwrap_or(self.editor.document.root);
                if self.editor.edit(|doc| doc.remove_node(selected)) {
                    self.editor.selected = parent;
                    self.set_status("已删除当前控件");
                } else {
                    self.set_status("根控件不能删除");
                }
            }
            "node.up" => {
                let changed = self.editor.edit(|doc| doc.move_sibling(selected, -1));
                self.set_status(if changed {
                    "控件已上移"
                } else {
                    "控件无法继续上移"
                });
            }
            "node.down" => {
                let changed = self.editor.edit(|doc| doc.move_sibling(selected, 1));
                self.set_status(if changed {
                    "控件已下移"
                } else {
                    "控件无法继续下移"
                });
            }
            "node.indent" => {
                let changed = self.editor.edit(|doc| doc.indent(selected));
                self.set_status(if changed {
                    "控件已缩进"
                } else {
                    "前一个控件不是容器"
                });
            }
            "node.outdent" => {
                let changed = self.editor.edit(|doc| doc.outdent(selected));
                self.set_status(if changed {
                    "已减少缩进"
                } else {
                    "控件已在顶层"
                });
            }
            "device.desktop" | "device.tablet" | "device.mobile" => {
                self.device = match command {
                    "device.tablet" => "平板",
                    "device.mobile" => "手机",
                    _ => "桌面",
                };
                self.set_status(format!("预览设备已切换为{}", self.device));
            }
            "preview.toggle" => {
                self.preview = !self.preview;
                self.set_status(if self.preview {
                    "交互预览已开启"
                } else {
                    "设计模式已开启"
                });
            }
            other => self.set_status(format!("预览命令：{other}")),
        }
        true
    }

    fn apply_inspector_event(&mut self, event: &InspectorEvent) -> bool {
        let InspectorEvent::ValueChanged { key, value } = event else {
            return false;
        };
        let selected = self.editor.selected;
        let changed = self.editor.edit(|document| {
            let Some(node) = document.node_mut(selected) else {
                return false;
            };
            match (key.as_str(), value) {
                ("name", InspectorValue::Text(value)) => node.name = value.clone(),
                ("text", InspectorValue::Text(value)) => node.text = value.clone(),
                ("visible", InspectorValue::Boolean(value)) => node.visible = *value,
                ("position", InspectorValue::Vector2(value)) => {
                    node.position = Vec2::new(value[0] as f32, value[1] as f32)
                }
                ("size", InspectorValue::Vector2(value)) => {
                    node.size = Vec2::new(value[0].max(1.0) as f32, value[1].max(1.0) as f32)
                }
                ("class", InspectorValue::Text(value)) => set_attribute(node, "class", value),
                ("bind", InspectorValue::Text(value)) => set_attribute(node, "bind", value),
                ("on-click", InspectorValue::Text(value)) => set_attribute(node, "on-click", value),
                _ => return false,
            }
            true
        });
        if changed {
            self.set_status(format!("属性 {key} 已更新"));
        }
        changed
    }
}

impl CellUiEditorApplication for UiEditor {
    fn init() -> Self {
        Self::new()
    }
    fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }
    fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }
    fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }
    fn update(&mut self, size: Vec2) -> UiFrame {
        if (size - self.size).length_squared() > f32::EPSILON {
            self.size = size;
            if let Some(root) = self
                .runtime
                .scene_mut()
                .widget_mut(self.ids.root)
                .and_then(|w| w.as_any_mut().downcast_mut::<SizeBox>())
            {
                root.set_width(Some(size.x));
                root.set_height(Some(size.y));
            }
        }
        self.runtime.update(size)
    }
    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> ProcessedUiFrame {
        let mut rebuild = false;
        let mut rerender = false;
        for (id, event) in &frame.button_events {
            if matches!(event, ButtonEvent::Clicked)
                && let Some(command) = self.output.commands().command_for(*id).map(str::to_owned)
            {
                rebuild |= self.execute(&command);
            }
        }
        for (_, event) in &frame.menu_events {
            if let Some(command) = event.clicked.as_deref() {
                rebuild |= self.execute(command);
            }
        }
        for (_, event) in &frame.tree_events {
            if event.selection_changed
                && let Some(tree_id) = event.selected
                && let Some(node) = self.tree_nodes.get(&tree_id).copied()
            {
                rerender |= self.select_node_incremental(node, None);
            }
        }
        for (_, response) in &frame.inspector_events {
            for event in &response.events {
                rebuild |= self.apply_inspector_event(event);
            }
        }
        let mesh_changed = rebuild || rerender || frame.mesh_changed;
        let mesh = if rebuild {
            self.rebuild();
            self.runtime.render(size)
        } else if rerender {
            self.runtime.render(size)
        } else {
            frame.mesh
        };
        ProcessedUiFrame { mesh, mesh_changed }
    }
    fn prepare_benchmark(&mut self, scenario: &str) {
        let Some(target_count) = benchmark_node_count(scenario) else {
            return;
        };
        let parent = self
            .editor
            .document
            .nodes
            .values()
            .find(|node| node.name == "content")
            .map(|node| node.id)
            .unwrap_or(self.editor.document.root);
        while self.editor.document.nodes.len() < target_count {
            let id = self
                .editor
                .document
                .add_node(parent, WidgetKind::Label)
                .expect("benchmark parent accepts children");
            if let Some(node) = self.editor.document.node_mut(id) {
                node.text = format!("Benchmark row {}", id.0);
                node.size = Vec2::new(280.0, 24.0);
            }
        }
        if let Some(selected) = benchmark_editable_node(&self.editor.document) {
            self.editor.selected = selected;
        }
        self.rebuild();
    }
    fn benchmark_step(&mut self, scenario: &str, sequence: u64) -> BenchmarkStep {
        let action = benchmark_action(scenario);
        let acted = match action {
            "tree_scroll" => {
                self.runtime.pointer_moved(Vec2::new(180.0, 420.0));
                let direction = if (sequence / 30).is_multiple_of(2) {
                    -1.0
                } else {
                    1.0
                };
                self.runtime.scroll(Vec2::new(0.0, direction * 38.0));
                true
            }
            "selection" if sequence.is_multiple_of(5) => {
                let ids = self
                    .editor
                    .document
                    .nodes
                    .keys()
                    .copied()
                    .collect::<Vec<_>>();
                if let Some(selected) = ids.get((sequence as usize / 5) % ids.len()).copied() {
                    let tree_id = self.tree_id_for_node(selected);
                    self.select_node_incremental(selected, tree_id)
                } else {
                    false
                }
            }
            "property_edit" if sequence.is_multiple_of(10) => {
                if let Some(selected) = benchmark_editable_node(&self.editor.document) {
                    self.editor.selected = selected;
                }
                let changed = self.apply_inspector_event(&InspectorEvent::ValueChanged {
                    key: "text".into(),
                    value: InspectorValue::Text(format!(
                        "Benchmark property value {}",
                        (sequence / 10) % 2
                    )),
                });
                if changed {
                    self.rebuild();
                }
                changed
            }
            "idle" | "selection" | "property_edit" => false,
            unknown => {
                if sequence == 0 {
                    log::warn!("unknown cell_ui_editor performance scenario action: {unknown}");
                }
                false
            }
        };
        BenchmarkStep {
            acted,
            document_nodes: self.editor.document.nodes.len(),
        }
    }
    fn take_performance_stages(&mut self) -> Vec<(String, Duration)> {
        std::mem::take(&mut self.performance_stages)
    }
    fn set_scale_factor(&mut self, value: f32) {
        self.runtime.set_scale_factor(value);
    }
    fn handle_wheel_input(&mut self, delta: f32, _cursor: Option<Vec2>) {
        self.runtime.scroll(Vec2::new(0.0, -delta * 38.0));
    }
}

fn benchmark_action(scenario: &str) -> &str {
    scenario.split('/').nth(1).unwrap_or("idle")
}

fn benchmark_node_count(scenario: &str) -> Option<usize> {
    scenario
        .split('/')
        .find_map(|part| part.strip_suffix("_nodes")?.parse::<usize>().ok())
        .map(|count| count.clamp(1, 10_000))
}

fn benchmark_editable_node(document: &crate::EditorDocument) -> Option<NodeId> {
    document
        .nodes
        .values()
        .find(|node| node.kind == WidgetKind::Label)
        .map(|node| node.id)
}

type RuntimeBuild = (
    UiRuntime,
    BuildOutput,
    BTreeMap<String, UiValue>,
    LayoutIds,
    HashMap<TreeNodeId, NodeId>,
);

fn build_runtime(
    editor: &EditorModel,
    size: Vec2,
    status: &str,
    device: &str,
) -> Result<RuntimeBuild, DeclarativeError> {
    build_runtime_profiled(editor, size, status, device, None).map(|(runtime, _)| runtime)
}

fn build_runtime_profiled(
    editor: &EditorModel,
    size: Vec2,
    status: &str,
    device: &str,
    resources: Option<(eui::SharedFontAtlas, eui::SharedImageAtlas)>,
) -> Result<(RuntimeBuild, Vec<(String, Duration)>), DeclarativeError> {
    let mut stages = Vec::new();
    let mut measure = |name: &str, started: Instant| {
        stages.push((format!("rebuild.{name}"), started.elapsed()));
    };

    let started = Instant::now();
    let authored = editor.document.to_xml();
    measure("document_xml", started);

    let started = Instant::now();
    let fragment = authored.lines().skip(1).collect::<Vec<_>>().join("\n");
    let xml = SHELL_XML.replace("{{DOCUMENT}}", &fragment);
    measure("shell_assembly", started);

    let started = Instant::now();
    let document = UiDocument::parse(&xml)?;
    measure("xml_parse", started);

    let started = Instant::now();
    let combined_css = format!("{SHELL_CSS}\n{}", editor.document.stylesheet);
    let styles = StyleSheet::parse(&combined_css)?;
    measure("css_parse", started);

    let started = Instant::now();
    let mut output = document.build(&styles, &WidgetFactoryRegistry::new())?;
    measure("widget_build", started);
    let ids = LayoutIds::from_output(&output)?;

    let started = Instant::now();
    let model = BTreeMap::from([
        ("ui.status".into(), UiValue::Text(status.into())),
        ("ui.device".into(), UiValue::Text(device.into())),
        (
            "source.xml".into(),
            UiValue::Text(compact_source(&authored)),
        ),
        (
            "source.css".into(),
            UiValue::Text(compact_source(&editor.document.stylesheet)),
        ),
        (
            "dashboard.title".into(),
            UiValue::Text("欢迎使用 Cell UI Editor".into()),
        ),
    ]);
    measure("view_model", started);

    let started = Instant::now();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.style_mut().background = Some(Color32::from_rgb(17, 23, 34));
    root.add_child(output.take_root());
    measure("root_setup", started);

    let started = Instant::now();
    let mut scene = if let Some((font, images)) = resources {
        UiScene::with_shared_resources(root, font, images)
    } else {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));
        UiScene::with_font(root, font)
    };
    measure("resource_setup", started);

    let started = Instant::now();
    output.apply_bindings(&mut scene, &model);
    measure("scene_bindings", started);
    if let Some(widget) = scene
        .widget_mut(ids.root)
        .and_then(|w| w.as_any_mut().downcast_mut::<SizeBox>())
    {
        widget.set_width(Some(size.x));
        widget.set_height(Some(size.y));
    }
    let started = Instant::now();
    let mut node_map = HashMap::new();
    let (tree_root, selected_tree) = make_tree(
        &editor.document,
        editor.document.root,
        editor.selected,
        &mut node_map,
    );
    if let Some(tree) = scene
        .widget_mut(ids.tree)
        .and_then(|w| w.as_any_mut().downcast_mut::<TreeView>())
    {
        tree.add_root(tree_root);
        tree.set_selected(selected_tree);
    }
    measure("tree_build", started);

    let started = Instant::now();
    if let Some(inspector) = scene
        .widget_mut(ids.inspector)
        .and_then(|w| w.as_any_mut().downcast_mut::<Inspector>())
    {
        inspector.set_categories(inspector_categories(editor));
        if let Some(node) = editor.document.node(editor.selected) {
            inspector.set_subtitle(format!("{} · {}", node.kind.tag(), node.name));
        }
    }
    measure("inspector_build", started);
    Ok((
        (UiRuntime::new(scene), output, model, ids, node_map),
        stages,
    ))
}

impl LayoutIds {
    fn from_output(output: &BuildOutput) -> Result<Self, DeclarativeError> {
        let id = |name: &str| {
            output.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "CellUiEditor".into(),
                message: format!("required id '{name}' is missing"),
            })
        };
        let _authored_root = id("root")?;
        Ok(Self {
            root: id("root-shell")?,
            tree: id("hierarchy-tree")?,
            inspector: id("property-inspector")?,
        })
    }
}

fn make_tree(
    document: &crate::EditorDocument,
    node_id: NodeId,
    selected: NodeId,
    map: &mut HashMap<TreeNodeId, NodeId>,
) -> (TreeNode, Option<TreeNodeId>) {
    let node = document.node(node_id).expect("tree node exists");
    let mut tree = TreeNode::new(format!("{}  {}", node.kind.tag(), node.name));
    map.insert(tree.id, node_id);
    let mut selected_tree = (node_id == selected).then_some(tree.id);
    for child in &node.children {
        let (child_tree, found) = make_tree(document, *child, selected, map);
        selected_tree = selected_tree.or(found);
        tree.add_child(child_tree);
    }
    (tree, selected_tree)
}

fn inspector_categories(editor: &EditorModel) -> Vec<InspectorCategory> {
    let Some(node) = editor.document.node(editor.selected) else {
        return Vec::new();
    };
    vec![
        InspectorCategory::new("identity", "标识")
            .with_property(InspectorProperty::new(
                "kind",
                "控件",
                InspectorValue::ReadOnly(node.kind.tag().into()),
            ))
            .with_property(InspectorProperty::new(
                "name",
                "名称",
                InspectorValue::Text(node.name.clone()),
            ))
            .with_property(InspectorProperty::new(
                "visible",
                "可见",
                InspectorValue::Boolean(node.visible),
            )),
        InspectorCategory::new("layout", "布局")
            .with_property(
                InspectorProperty::new(
                    "position",
                    "位置",
                    InspectorValue::Vector2([node.position.x as f64, node.position.y as f64]),
                )
                .with_step(1.0),
            )
            .with_property(
                InspectorProperty::new(
                    "size",
                    "尺寸",
                    InspectorValue::Vector2([node.size.x as f64, node.size.y as f64]),
                )
                .with_range(Some(1.0), Some(4096.0)),
            ),
        InspectorCategory::new("content", "内容与样式")
            .with_property(InspectorProperty::new(
                "text",
                "文本",
                InspectorValue::Text(node.text.clone()),
            ))
            .with_property(InspectorProperty::new(
                "class",
                "样式类",
                InspectorValue::Text(node.attributes.get("class").cloned().unwrap_or_default()),
            )),
        InspectorCategory::new("logic", "绑定与命令")
            .with_property(InspectorProperty::new(
                "bind",
                "绑定",
                InspectorValue::Text(node.attributes.get("bind").cloned().unwrap_or_default()),
            ))
            .with_property(InspectorProperty::new(
                "on-click",
                "点击命令",
                InspectorValue::Text(node.attributes.get("on-click").cloned().unwrap_or_default()),
            )),
    ]
}

fn set_attribute(node: &mut crate::model::UiNode, key: &str, value: &str) {
    if value.trim().is_empty() {
        node.attributes.remove(key);
    } else {
        node.attributes.insert(key.into(), value.into());
    }
}
fn compact_source(source: &str) -> String {
    source.lines().take(7).collect::<Vec<_>>().join("   ")
}
fn parse_kind(name: &str) -> Option<WidgetKind> {
    Some(match name {
        "Canvas" => WidgetKind::Canvas,
        "Panel" => WidgetKind::Panel,
        "VBox" => WidgetKind::VBox,
        "HBox" => WidgetKind::HBox,
        "Label" => WidgetKind::Label,
        "Button" => WidgetKind::Button,
        "TextInput" => WidgetKind::TextInput,
        "Slider" => WidgetKind::Slider,
        _ => return None,
    })
}
fn parse_template(name: &str) -> Option<ComponentTemplate> {
    Some(match name {
        "Card" => ComponentTemplate::Card,
        "LoginForm" => ComponentTemplate::LoginForm,
        "Toolbar" => ComponentTemplate::Toolbar,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_is_declarative_and_uses_required_widgets() {
        assert!(SHELL_XML.contains("<Menu id=\"main-menu\""));
        assert!(SHELL_XML.contains("<Inspector id=\"property-inspector\""));
        assert!(SHELL_XML.contains("<TreeView id=\"hierarchy-tree\""));
        let mut editor = UiEditor::new_with_size(Vec2::new(1280.0, 800.0));
        assert!(editor.output.id("root").is_some());
        let mesh = editor.runtime.render(Vec2::new(1280.0, 800.0));
        assert!(
            !mesh.vertices.is_empty() || !mesh.glyphs.is_empty(),
            "declarative editor must render a visible first frame"
        );
    }

    #[test]
    fn selection_updates_existing_tree_and_inspector() {
        let mut editor = UiEditor::new_with_size(Vec2::new(1280.0, 800.0));
        editor.prepare_benchmark("cell_ui_editor/selection/1000_nodes");
        let tree_widget_id = editor.ids.tree;
        let selected = editor
            .editor
            .document
            .nodes
            .keys()
            .copied()
            .find(|node| *node != editor.editor.selected)
            .expect("benchmark document has another node");
        let tree_id = editor.tree_id_for_node(selected).expect("tree id exists");

        assert!(editor.select_node_incremental(selected, Some(tree_id)));
        assert_eq!(editor.ids.tree, tree_widget_id);
        let tree = editor
            .runtime
            .scene()
            .widget(editor.ids.tree)
            .and_then(|widget| widget.as_any().downcast_ref::<TreeView>())
            .expect("tree exists");
        assert_eq!(tree.selected(), Some(tree_id));
        let inspector = editor
            .runtime
            .scene()
            .widget(editor.ids.inspector)
            .and_then(|widget| widget.as_any().downcast_ref::<Inspector>())
            .expect("inspector exists");
        assert!(!inspector.categories_len().eq(&0));
    }

    #[test]
    fn pointer_tree_selection_updates_editor_model() {
        let size = Vec2::new(1280.0, 800.0);
        let mut editor = UiEditor::new_with_size(size);
        let _ = editor.runtime.render(size);
        let tree_bounds = editor
            .runtime
            .scene()
            .widget(editor.ids.tree)
            .expect("tree exists")
            .bounds();
        let pointer = Vec2::new(
            tree_bounds.min.x + 70.0,
            tree_bounds.min.y + 7.0 + 2.0 * 30.0 + 14.0,
        );

        editor.runtime.pointer_moved(pointer);
        editor.runtime.pointer_pressed();
        let pressed = editor.update(size);
        let _ = editor.process_frame(pressed, size);
        editor.runtime.pointer_released();
        let released = editor.update(size);
        assert!(
            released
                .tree_events
                .iter()
                .any(|(_, event)| event.selection_changed)
        );
        let _ = editor.process_frame(released, size);

        assert_eq!(
            editor
                .editor
                .document
                .node(editor.editor.selected)
                .map(|node| node.name.as_str()),
            Some("heading")
        );
    }

    #[test]
    fn menu_commands_and_inspector_changes_update_the_authored_document() {
        let mut editor = UiEditor::new_with_size(Vec2::new(1280.0, 800.0));
        let before = editor.editor.document.nodes.len();
        assert!(editor.execute("palette.Label"));
        assert_eq!(editor.editor.document.nodes.len(), before + 1);
        assert_eq!(
            editor
                .editor
                .document
                .node(editor.editor.selected)
                .unwrap()
                .kind,
            WidgetKind::Label
        );
        assert!(editor.apply_inspector_event(&InspectorEvent::ValueChanged {
            key: "text".into(),
            value: InspectorValue::Text("声明式标签".into()),
        }));
        assert_eq!(
            editor
                .editor
                .document
                .node(editor.editor.selected)
                .unwrap()
                .text,
            "声明式标签"
        );
    }

    #[test]
    fn performance_scenarios_prepare_fixed_scale_and_mark_action_frames() {
        let mut editor = UiEditor::new_with_size(Vec2::new(1280.0, 800.0));
        editor.prepare_benchmark("cell_ui_editor/property_edit/100_nodes");
        assert_eq!(editor.editor.document.nodes.len(), 100);

        let action = editor.benchmark_step("cell_ui_editor/property_edit/100_nodes", 0);
        let idle = editor.benchmark_step("cell_ui_editor/property_edit/100_nodes", 1);
        assert!(action.acted);
        assert!(!idle.acted);
        assert_eq!(action.document_nodes, 100);

        assert_eq!(
            benchmark_node_count("cell_ui_editor/selection/99999_nodes"),
            Some(10_000)
        );
        assert_eq!(
            benchmark_action("cell_ui_editor/tree_scroll/1000_nodes"),
            "tree_scroll"
        );
    }
}
