pub mod author_commands;
pub mod behavior;
mod discovery;
pub mod layout_delta;
pub mod layout_document;
pub mod property_discovery;
pub mod resource_instance;
pub mod slot_inspector;
use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

use math::{Rect, Vec2};
use serde::{Deserialize, Serialize};

mod project_adapter;

pub use layout_delta::{LayoutProperty, LayoutPropertyDelta, LayoutPropertyValue};
pub use project_adapter::{FontEditStats, LabelFontPatch, UiProjectAdapter, widget_ref};

cell_id::define_id!(pub struct UiNodeId("uinode"));
cell_id::define_id!(pub struct UiInstanceId("uiinst"));
cell_id::define_id!(pub struct UiPublicSlotId("uislot"));
pub type NodeId = UiNodeId;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Canvas,
    Panel,
    VBox,
    HBox,
    Label,
    Button,
    TextInput,
    Slider,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentTemplate {
    Card,
    LoginForm,
    Toolbar,
}

impl ComponentTemplate {
    pub const ALL: [Self; 3] = [Self::Card, Self::LoginForm, Self::Toolbar];

    pub fn label(self) -> &'static str {
        match self {
            Self::Card => "信息卡片",
            Self::LoginForm => "登录表单",
            Self::Toolbar => "操作栏",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Card => "标题、正文与操作按钮",
            Self::LoginForm => "账号、密码与登录按钮",
            Self::Toolbar => "水平排列的快捷操作",
        }
    }
}

impl WidgetKind {
    pub const PALETTE: [Self; 8] = [
        Self::Canvas,
        Self::Panel,
        Self::VBox,
        Self::HBox,
        Self::Label,
        Self::Button,
        Self::TextInput,
        Self::Slider,
    ];

    pub fn tag(self) -> &'static str {
        match self {
            Self::Canvas => "Canvas",
            Self::Panel => "Panel",
            Self::VBox => "VBox",
            Self::HBox => "HBox",
            Self::Label => "Label",
            Self::Button => "Button",
            Self::TextInput => "TextInput",
            Self::Slider => "Slider",
        }
    }

    pub fn is_container(self) -> bool {
        matches!(self, Self::Canvas | Self::Panel | Self::VBox | Self::HBox)
    }

    pub fn default_text(self) -> &'static str {
        match self {
            Self::Label => "标签文本",
            Self::Button => "按钮",
            Self::TextInput => "请输入内容",
            _ => "",
        }
    }

    pub fn default_size(self) -> Vec2 {
        match self {
            Self::Canvas | Self::Panel | Self::VBox | Self::HBox => Vec2::new(320.0, 220.0),
            Self::Label => Vec2::new(150.0, 30.0),
            Self::Button => Vec2::new(132.0, 38.0),
            Self::TextInput => Vec2::new(210.0, 38.0),
            Self::Slider => Vec2::new(210.0, 28.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiNode {
    pub id: NodeId,
    pub kind: WidgetKind,
    pub name: String,
    pub text: String,
    pub position: Vec2,
    pub size: Vec2,
    pub visible: bool,
    pub children: Vec<NodeId>,
    pub attributes: BTreeMap<String, String>,
}

impl UiNode {
    fn new(id: NodeId, kind: WidgetKind) -> Self {
        Self {
            id,
            kind,
            name: kind.tag().to_ascii_lowercase(),
            text: kind.default_text().into(),
            position: Vec2::new(28.0, 28.0),
            size: kind.default_size(),
            visible: true,
            children: Vec::new(),
            attributes: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorDocument {
    pub title: String,
    pub root: NodeId,
    pub nodes: BTreeMap<NodeId, UiNode>,
    pub stylesheet: String,
}

impl Default for EditorDocument {
    fn default() -> Self {
        let mut document = Self::empty("Dashboard");
        let content = document.add_node(document.root, WidgetKind::VBox).unwrap();
        if let Some(node) = document.node_mut(content) {
            node.name = "content".into();
            node.position = Vec2::new(64.0, 52.0);
            node.size = Vec2::new(420.0, 260.0);
            node.attributes.insert("gap".into(), "14".into());
        }
        let heading = document.add_node(content, WidgetKind::Label).unwrap();
        if let Some(node) = document.node_mut(heading) {
            node.name = "heading".into();
            node.text = "欢迎使用 Cell UI Editor".into();
            node.size.x = 320.0;
            node.attributes
                .insert("bind".into(), "dashboard.title".into());
            node.attributes
                .insert("bind-property".into(), "text".into());
        }
        let subtitle = document.add_node(content, WidgetKind::Label).unwrap();
        if let Some(node) = document.node_mut(subtitle) {
            node.name = "subtitle".into();
            node.text = "从左侧拖入控件，在右侧编辑属性".into();
            node.size.x = 340.0;
        }
        let button = document.add_node(content, WidgetKind::Button).unwrap();
        if let Some(node) = document.node_mut(button) {
            node.name = "primary_action".into();
            node.text = "开始编辑".into();
            node.attributes
                .insert("on-click".into(), "dashboard.start".into());
        }
        document
    }
}

impl EditorDocument {
    pub fn empty(title: impl Into<String>) -> Self {
        Self::empty_with_root(title, SystemIdGenerator.generate())
    }

    pub(crate) fn empty_with_root(title: impl Into<String>, root: NodeId) -> Self {
        let mut root_node = UiNode::new(root, WidgetKind::Canvas);
        root_node.name = "root".into();
        root_node.position = Vec2::ZERO;
        root_node.size = Vec2::new(960.0, 600.0);
        root_node
            .attributes
            .insert("stylesheet".into(), "dashboard.eui.css".into());
        let mut nodes = BTreeMap::new();
        nodes.insert(root, root_node);
        Self {
            title: title.into(),
            root,
            nodes,
            stylesheet: default_stylesheet(),
        }
    }

    pub(crate) fn from_document_parts(
        title: String,
        root: NodeId,
        nodes: BTreeMap<NodeId, UiNode>,
        stylesheet: String,
    ) -> Self {
        Self {
            title,
            root,
            nodes,
            stylesheet,
        }
    }

    pub fn node(&self, id: NodeId) -> Option<&UiNode> {
        self.nodes.get(&id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut UiNode> {
        self.nodes.get_mut(&id)
    }

    pub fn parent_of(&self, child: NodeId) -> Option<NodeId> {
        self.nodes
            .values()
            .find(|node| node.children.contains(&child))
            .map(|node| node.id)
    }

    pub fn add_node(&mut self, parent: NodeId, kind: WidgetKind) -> Result<NodeId, String> {
        if !self
            .node(parent)
            .is_some_and(|node| node.kind.is_container())
        {
            return Err("目标节点不能包含子控件".into());
        }
        let id = SystemIdGenerator.generate();
        let mut node = UiNode::new(id, kind);
        let mut suffix = self.nodes.len() + 1;
        loop {
            let name = format!("{}{suffix}", kind.tag().to_ascii_lowercase());
            if self.nodes.values().all(|node| node.name != name) {
                node.name = name;
                break;
            }
            suffix += 1;
        }
        self.nodes.insert(id, node);
        self.nodes.get_mut(&parent).unwrap().children.push(id);
        Ok(id)
    }

    pub fn add_template(
        &mut self,
        parent: NodeId,
        template: ComponentTemplate,
    ) -> Result<NodeId, String> {
        match template {
            ComponentTemplate::Card => {
                let card = self.add_node(parent, WidgetKind::VBox)?;
                let node = self.node_mut(card).unwrap();
                node.name = "info_card".into();
                node.size = Vec2::new(360.0, 220.0);
                node.attributes.insert("class".into(), "card".into());
                node.attributes.insert("gap".into(), "12".into());
                let heading = self.add_node(card, WidgetKind::Label)?;
                self.node_mut(heading).unwrap().text = "卡片标题".into();
                self.node_mut(heading)
                    .unwrap()
                    .attributes
                    .insert("class".into(), "title".into());
                let body = self.add_node(card, WidgetKind::Label)?;
                self.node_mut(body).unwrap().text = "这里展示一段简洁的说明内容。".into();
                self.node_mut(body)
                    .unwrap()
                    .attributes
                    .insert("class".into(), "muted".into());
                let action = self.add_node(card, WidgetKind::Button)?;
                self.node_mut(action).unwrap().text = "查看详情".into();
                self.node_mut(action)
                    .unwrap()
                    .attributes
                    .insert("class".into(), "primary".into());
                self.node_mut(action)
                    .unwrap()
                    .attributes
                    .insert("on-click".into(), "card.open".into());
                Ok(card)
            }
            ComponentTemplate::LoginForm => {
                let form = self.add_node(parent, WidgetKind::VBox)?;
                let node = self.node_mut(form).unwrap();
                node.name = "login_form".into();
                node.size = Vec2::new(380.0, 280.0);
                node.attributes.insert("class".into(), "card".into());
                node.attributes.insert("gap".into(), "14".into());
                let heading = self.add_node(form, WidgetKind::Label)?;
                self.node_mut(heading).unwrap().text = "欢迎回来".into();
                self.node_mut(heading)
                    .unwrap()
                    .attributes
                    .insert("class".into(), "title".into());
                let account = self.add_node(form, WidgetKind::TextInput)?;
                self.node_mut(account).unwrap().text = "邮箱地址".into();
                let password = self.add_node(form, WidgetKind::TextInput)?;
                self.node_mut(password).unwrap().text = "密码".into();
                let submit = self.add_node(form, WidgetKind::Button)?;
                self.node_mut(submit).unwrap().text = "登录".into();
                self.node_mut(submit)
                    .unwrap()
                    .attributes
                    .insert("class".into(), "primary".into());
                self.node_mut(submit)
                    .unwrap()
                    .attributes
                    .insert("on-click".into(), "auth.login".into());
                Ok(form)
            }
            ComponentTemplate::Toolbar => {
                let toolbar = self.add_node(parent, WidgetKind::HBox)?;
                let node = self.node_mut(toolbar).unwrap();
                node.name = "action_toolbar".into();
                node.size = Vec2::new(440.0, 74.0);
                node.attributes.insert("class".into(), "toolbar".into());
                node.attributes.insert("gap".into(), "10".into());
                for (text, class) in [
                    ("新建", "primary"),
                    ("复制", "secondary"),
                    ("删除", "danger"),
                ] {
                    let button = self.add_node(toolbar, WidgetKind::Button)?;
                    let node = self.node_mut(button).unwrap();
                    node.text = text.into();
                    node.attributes.insert("class".into(), class.into());
                }
                Ok(toolbar)
            }
        }
    }

    pub fn duplicate_node(&mut self, id: NodeId) -> Result<NodeId, String> {
        let parent = self.parent_of(id).ok_or("根节点不能复制")?;
        let source = self.node(id).cloned().ok_or("节点不存在")?;
        let copy = self.clone_subtree(&source)?;
        let siblings = &mut self.nodes.get_mut(&parent).unwrap().children;
        let index = siblings
            .iter()
            .position(|candidate| *candidate == id)
            .unwrap()
            + 1;
        siblings.insert(index, copy);
        Ok(copy)
    }

    fn clone_subtree(&mut self, source: &UiNode) -> Result<NodeId, String> {
        let id = SystemIdGenerator.generate();
        let children = source.children.clone();
        let mut copy = source.clone();
        copy.id = id;
        copy.name = format!("{}_copy", source.name);
        copy.position += Vec2::new(18.0, 18.0);
        copy.children.clear();
        self.nodes.insert(id, copy);
        for child in children {
            let child_node = self.node(child).cloned().ok_or("子节点不存在")?;
            let child_copy = self.clone_subtree(&child_node)?;
            self.nodes.get_mut(&id).unwrap().children.push(child_copy);
        }
        Ok(id)
    }

    pub fn remove_node(&mut self, id: NodeId) -> bool {
        if id == self.root {
            return false;
        }
        let Some(parent) = self.parent_of(id) else {
            return false;
        };
        self.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .retain(|child| *child != id);
        self.remove_subtree(id);
        true
    }

    fn remove_subtree(&mut self, id: NodeId) {
        if let Some(node) = self.nodes.remove(&id) {
            for child in node.children {
                self.remove_subtree(child);
            }
        }
    }

    pub fn move_sibling(&mut self, id: NodeId, direction: isize) -> bool {
        let Some(parent) = self.parent_of(id) else {
            return false;
        };
        let siblings = &mut self.nodes.get_mut(&parent).unwrap().children;
        let Some(index) = siblings.iter().position(|candidate| *candidate == id) else {
            return false;
        };
        let target = (index as isize + direction).clamp(0, siblings.len() as isize - 1) as usize;
        if target == index {
            return false;
        }
        let moved = siblings.remove(index);
        siblings.insert(target, moved);
        true
    }

    pub fn reparent(&mut self, id: NodeId, parent: NodeId, index: usize) -> bool {
        if id == self.root
            || id == parent
            || !self
                .node(parent)
                .is_some_and(|node| node.kind.is_container())
            || self.is_descendant(parent, id)
        {
            return false;
        }
        let Some(old_parent) = self.parent_of(id) else {
            return false;
        };
        self.nodes
            .get_mut(&old_parent)
            .expect("parent was resolved")
            .children
            .retain(|child| *child != id);
        let children = &mut self
            .nodes
            .get_mut(&parent)
            .expect("parent was validated")
            .children;
        children.insert(index.min(children.len()), id);
        true
    }

    fn is_descendant(&self, candidate: NodeId, ancestor: NodeId) -> bool {
        let mut current = Some(candidate);
        while let Some(node) = current {
            if node == ancestor {
                return true;
            }
            current = self.parent_of(node);
        }
        false
    }

    pub fn outdent(&mut self, id: NodeId) -> bool {
        let Some(parent) = self.parent_of(id) else {
            return false;
        };
        let Some(grandparent) = self.parent_of(parent) else {
            return false;
        };
        self.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .retain(|child| *child != id);
        let siblings = &mut self.nodes.get_mut(&grandparent).unwrap().children;
        let insert = siblings
            .iter()
            .position(|candidate| *candidate == parent)
            .unwrap()
            + 1;
        siblings.insert(insert, id);
        true
    }

    pub fn indent(&mut self, id: NodeId) -> bool {
        let Some(parent) = self.parent_of(id) else {
            return false;
        };
        let siblings = self.nodes.get(&parent).unwrap().children.clone();
        let Some(index) = siblings.iter().position(|candidate| *candidate == id) else {
            return false;
        };
        let Some(new_parent) = index.checked_sub(1).map(|index| siblings[index]) else {
            return false;
        };
        if !self
            .node(new_parent)
            .is_some_and(|node| node.kind.is_container())
        {
            return false;
        }
        self.nodes
            .get_mut(&parent)
            .unwrap()
            .children
            .retain(|child| *child != id);
        self.nodes.get_mut(&new_parent).unwrap().children.push(id);
        true
    }

    pub fn flattened(&self) -> Vec<(NodeId, usize)> {
        let mut output = Vec::new();
        self.flatten_into(self.root, 0, &mut output);
        output
    }

    fn flatten_into(&self, id: NodeId, depth: usize, output: &mut Vec<(NodeId, usize)>) {
        output.push((id, depth));
        if let Some(node) = self.node(id) {
            for child in &node.children {
                self.flatten_into(*child, depth + 1, output);
            }
        }
    }

    pub fn layout(&self, viewport: Rect) -> Vec<(NodeId, Rect)> {
        let mut output = Vec::new();
        self.layout_node(self.root, viewport, &mut output);
        output
    }

    fn layout_node(&self, id: NodeId, bounds: Rect, output: &mut Vec<(NodeId, Rect)>) {
        let Some(node) = self.node(id) else { return };
        output.push((id, bounds));
        if node.children.is_empty() {
            return;
        }
        let padding = 18.0;
        let inner = Rect::from_min_max(
            bounds.min + Vec2::splat(padding),
            bounds.max - Vec2::splat(padding),
        );
        match node.kind {
            WidgetKind::VBox => {
                let gap = node
                    .attributes
                    .get("gap")
                    .and_then(|value| value.parse::<f32>().ok())
                    .unwrap_or(10.0);
                let mut y = inner.min.y;
                for child in &node.children {
                    let child_node = self.node(*child).unwrap();
                    let height = child_node.size.y.min((inner.max.y - y).max(0.0));
                    let rect = Rect::from_min_max(
                        Vec2::new(inner.min.x, y),
                        Vec2::new(inner.max.x.min(inner.min.x + child_node.size.x), y + height),
                    );
                    self.layout_node(*child, rect, output);
                    y += height + gap;
                }
            }
            WidgetKind::HBox => {
                let gap = node
                    .attributes
                    .get("gap")
                    .and_then(|value| value.parse::<f32>().ok())
                    .unwrap_or(10.0);
                let mut x = inner.min.x;
                for child in &node.children {
                    let child_node = self.node(*child).unwrap();
                    let width = child_node.size.x.min((inner.max.x - x).max(0.0));
                    let rect = Rect::from_min_max(
                        Vec2::new(x, inner.min.y),
                        Vec2::new(x + width, inner.max.y.min(inner.min.y + child_node.size.y)),
                    );
                    self.layout_node(*child, rect, output);
                    x += width + gap;
                }
            }
            WidgetKind::Canvas | WidgetKind::Panel => {
                for child in &node.children {
                    let child_node = self.node(*child).unwrap();
                    let min = inner.min + child_node.position;
                    self.layout_node(
                        *child,
                        Rect::from_min_max(min, min + child_node.size),
                        output,
                    );
                }
            }
            _ => {}
        }
    }

    pub fn to_xml(&self) -> String {
        let mut output = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
        self.write_node(self.root, 0, &mut output);
        output
    }

    fn write_node(&self, id: NodeId, depth: usize, output: &mut String) {
        let node = self.node(id).unwrap();
        let indent = "  ".repeat(depth);
        let _ = write!(
            output,
            "{indent}<{} id=\"{}\"",
            node.kind.tag(),
            escape_xml(&node.name)
        );
        if node.position != Vec2::ZERO {
            let _ = write!(
                output,
                " x=\"{:.0}\" y=\"{:.0}\"",
                node.position.x, node.position.y
            );
        }
        let _ = write!(
            output,
            " width=\"{:.0}\" height=\"{:.0}\"",
            node.size.x, node.size.y
        );
        if !node.visible {
            output.push_str(" visible=\"false\"");
        }
        for (key, value) in &node.attributes {
            let _ = write!(output, " {}=\"{}\"", key, escape_xml(value));
        }
        if node.children.is_empty() && node.text.is_empty() {
            output.push_str("/>\n");
            return;
        }
        output.push('>');
        if !node.text.is_empty() {
            output.push_str(&escape_xml(&node.text));
        }
        if !node.children.is_empty() {
            output.push('\n');
            for child in &node.children {
                self.write_node(*child, depth + 1, output);
            }
            output.push_str(&indent);
        }
        let _ = writeln!(output, "</{}>", node.kind.tag());
    }

    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        if let Some(parent) = path.as_ref().parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_xml())
    }

    pub fn save_assets(
        &self,
        xml_path: impl AsRef<Path>,
        css_path: impl AsRef<Path>,
    ) -> std::io::Result<()> {
        self.save(xml_path)?;
        if let Some(parent) = css_path.as_ref().parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(css_path, &self.stylesheet)
    }
}

fn default_stylesheet() -> String {
    r#"Canvas { background: #f7f8fb; color: #26303d; }
.card { background: #ffffff; border-color: #d9dee7; border-width: 1; corner-radius: 10; }
.toolbar { background: #eef2f7; border-color: #d6dce6; corner-radius: 8; }
.title { color: #1f2a37; font-size: 22; }
.muted { color: #738094; }
.primary { background: #3784c2; color: #ffffff; }
.secondary { background: #e8edf3; color: #344052; }
.danger { background: #b64d5c; color: #ffffff; }
"#
    .into()
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub struct EditorModel {
    pub document: EditorDocument,
    pub selected: NodeId,
    pub dirty: bool,
}

impl Default for EditorModel {
    fn default() -> Self {
        let document = EditorDocument::default();
        let selected = document.root;
        Self {
            document,
            selected,
            dirty: false,
        }
    }
}

impl EditorModel {
    pub fn edit<R>(&mut self, edit: impl FnOnce(&mut EditorDocument) -> R) -> R {
        let result = edit(&mut self.document);
        self.dirty = true;
        result
    }

    #[deprecated(note = "UI edits must use ProjectSession history")]
    pub fn undo(&mut self) -> bool {
        false
    }

    #[deprecated(note = "UI edits must use ProjectSession history")]
    pub fn redo(&mut self) -> bool {
        false
    }

    pub fn can_undo(&self) -> bool {
        false
    }
    pub fn can_redo(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_remove_and_reparent_nodes() {
        let mut document = EditorDocument::empty("Test");
        let box_a = document.add_node(document.root, WidgetKind::VBox).unwrap();
        let label = document.add_node(document.root, WidgetKind::Label).unwrap();
        assert!(document.indent(label));
        assert_eq!(document.parent_of(label), Some(box_a));
        assert!(document.outdent(label));
        assert_eq!(document.parent_of(label), Some(document.root));
        assert!(document.remove_node(box_a));
        assert!(document.node(box_a).is_none());
    }

    #[test]
    fn legacy_editor_model_does_not_own_history() {
        let mut model = EditorModel::default();
        let count = model.document.nodes.len();
        let root = model.document.root;
        model.edit(|document| {
            document.add_node(root, WidgetKind::Button).unwrap();
        });
        assert_eq!(model.document.nodes.len(), count + 1);
        #[allow(deprecated)]
        {
            assert!(!model.undo());
            assert!(!model.redo());
        }
        assert_eq!(model.document.nodes.len(), count + 1);
    }

    #[test]
    fn xml_is_stable_and_escaped() {
        let mut document = EditorDocument::empty("Test");
        let label = document.add_node(document.root, WidgetKind::Label).unwrap();
        document.node_mut(label).unwrap().text = "A & B < C".into();
        let xml = document.to_xml();
        assert!(xml.contains("<Canvas id=\"root\""));
        assert!(xml.contains("A &amp; B &lt; C"));
        assert!(eui::UiDocument::parse(&xml).is_ok());
    }

    #[test]
    fn layout_respects_vbox_order_and_gap() {
        let document = EditorDocument::default();
        let viewport = Rect::from_min_max(Vec2::ZERO, Vec2::new(960.0, 600.0));
        let layout = document.layout(viewport);
        let content = document.node(document.root).unwrap().children[0];
        let children = &document.node(content).unwrap().children;
        let first = layout.iter().find(|(id, _)| id == &children[0]).unwrap().1;
        let second = layout.iter().find(|(id, _)| id == &children[1]).unwrap().1;
        assert!(second.min.y > first.max.y);
    }

    #[test]
    fn component_template_creates_a_complete_subtree() {
        let mut document = EditorDocument::empty("Test");
        let card = document
            .add_template(document.root, ComponentTemplate::Card)
            .unwrap();
        assert_eq!(document.node(card).unwrap().children.len(), 3);
        assert_eq!(
            document.node(card).unwrap().attributes.get("class"),
            Some(&"card".to_string())
        );
    }

    #[test]
    fn default_stylesheet_is_valid_eui_css() {
        let document = EditorDocument::empty("Test");
        assert!(eui::StyleSheet::parse(&document.stylesheet).is_ok());
    }

    #[test]
    fn generated_assets_build_with_eui_binding_and_command_metadata() {
        let document = EditorDocument::default();
        let parsed = eui::UiDocument::parse(&document.to_xml()).unwrap();
        let stylesheet = eui::StyleSheet::parse(&document.stylesheet).unwrap();
        let output = parsed
            .build(&stylesheet, &eui::WidgetFactoryRegistry::new())
            .unwrap();
        assert_eq!(output.bindings().len(), 1);
        assert_eq!(output.bindings()[0].path, "dashboard.title");
        assert_eq!(output.commands().len(), 1);
    }
}
