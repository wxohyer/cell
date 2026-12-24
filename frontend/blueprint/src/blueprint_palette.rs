//! 蓝图模板节点库；搜索和展开使用标准 EUI 控件。
use eui::{Button, WidgetSurface};

use crate::input_intent::{self as editor_input, KeyIntent, PointerPhase};
use crate::{blueprint_actions::BlueprintEditContext, blueprint_surface::CanvasGeometry};
use blueprint_editor::function_library_contract::{
    CallableKind, CallableSpec, ImplementationRef, LibraryTarget,
};
use blueprint_editor::{
    BlueprintNodeRegistry, LibraryCatalogEntry, NodeTemplate, PinDirection, PinType,
};
use eui::widgets::ScrollView;
use eui::{
    Collapse, CollapseItem, CollapseStyle, DeclarativeError, EventContext, IconRef, Renderer,
    TextInput, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventPhase, Widget,
    WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc, sync::Arc};

/// 从节点库拖出的冻结条目与目标画布租约，供 Host 生成创建命令。
#[derive(Clone, Debug)]
pub struct PaletteDrop {
    pub context: BlueprintEditContext,
    pub template: NodeTemplate,
    pub point: Option<Vec2>,
    pub geometry: CanvasGeometry,
    /// 用户选中的精确不可变条目；Host 经 CreateLibraryCall 和普通 Project Command 接入路径处理。
    pub library: Option<LibraryCatalogEntry>,
}
/// 节点库共享的只读目录、可写能力、拖放预览与请求队列，不拥有作者文档。
#[derive(Default)]
struct State {
    context: Option<BlueprintEditContext>,
    geometry: Option<CanvasGeometry>,
    writable: bool,
    availability: Option<crate::blueprint_availability::BlueprintAvailability>,
    availability_epoch: u64,
    appearance: Option<PaletteAppearance>,
    generation: u64,
    preview: Option<(WidgetId, NodeTemplate, Vec2)>,
    preview_label: Option<String>,
    library_catalog: Vec<LibraryCatalogEntry>,
    catalog_revision: u64,
    paint_epoch: u64,
    pointer: Option<(WidgetId, Vec2)>,
    drops: Vec<PaletteDrop>,
    roots: Vec<(WidgetId, WidgetId)>,
}
/// 只缓存目录的稳定展示；拖放和点击始终读取 State 中最新的完整来源与能力。
#[derive(Clone, Debug, PartialEq, Eq)]
struct PaletteAppearance {
    reason: Option<String>,
    node_enabled: bool,
    library_enabled: bool,
}
impl PaletteAppearance {
    fn from_availability(value: &crate::blueprint_availability::BlueprintAvailability) -> Self {
        Self {
            reason: value.reason(value.context, "blueprint.node_create"),
            node_enabled: value
                .reason(value.context, "blueprint.node_create")
                .is_none(),
            library_enabled: value
                .reason(value.context, "blueprint.library_call_create")
                .is_none(),
        }
    }
}
/// 节点库共享状态句柄，供 Host 同步目录、上下文和消费拖放请求。
#[derive(Clone, Default)]
pub struct BlueprintPalette {
    state: Rc<RefCell<State>>,
}
impl BlueprintPalette {
    pub fn set_operation_availability(
        &self,
        value: crate::blueprint_availability::BlueprintAvailability,
    ) {
        let mut state = self.state.borrow_mut();
        if state.availability.as_ref() != Some(&value) {
            let appearance = (!value.pending).then(|| PaletteAppearance::from_availability(&value));
            let changed = appearance
                .as_ref()
                .is_some_and(|next| state.appearance.as_ref() != Some(next));
            if let Some(next) = appearance {
                if state
                    .appearance
                    .as_ref()
                    .is_some_and(|old| old.reason.is_some())
                    != next.reason.is_some()
                {
                    state.availability_epoch = state.availability_epoch.wrapping_add(1);
                }
                state.appearance = Some(next);
            }
            state.availability = Some(value);
            state.generation = state.generation.wrapping_add(1);
            state.drops.clear();
            let cleared_preview = state.preview.take().is_some();
            state.preview_label = None;
            if changed || cleared_preview {
                state.paint_epoch = state.paint_epoch.wrapping_add(1);
            }
        }
    }

    pub fn new() -> Self {
        Self::default()
    }
    /// 构造绑定当前共享状态的节点库独立 Widget 实例。
    pub fn widget(&self) -> eui::WidgetRef {
        Box::new(Palette::new(self.state.clone()))
    }
    /// 组合根提供只读目录；替换目录退役旧拖放租约，不改变蓝图文档或作者修订。
    pub fn set_library_catalog(&self, catalog: Vec<LibraryCatalogEntry>) {
        let mut state = self.state.borrow_mut();
        if state.library_catalog.len() == catalog.len()
            && state
                .library_catalog
                .iter()
                .zip(&catalog)
                .all(|(old, new)| {
                    Arc::ptr_eq(&old.library, &new.library) && old.reference == new.reference
                })
        {
            return;
        }
        state.library_catalog = catalog;
        state.catalog_revision = state.catalog_revision.wrapping_add(1);
        state.generation = state.generation.wrapping_add(1);
        state.paint_epoch = state.paint_epoch.wrapping_add(1);
        state.preview = None;
        state.preview_label = None;
        state.drops.clear();
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        let state = self.state.clone();
        registry.register_composite_descriptor(
            WidgetDescriptor::custom("BlueprintNodeLibrary"),
            move |_, _, _| Ok(Box::new(Palette::new(state.clone()))),
        )?;
        registry.register_layout_descriptor(
            "BlueprintNodeLibrary",
            eui::WidgetLayoutDescriptor {
                capability: eui::WidgetLayoutCapability::Slot,
                ..Default::default()
            },
        )?;
        Ok(())
    }
    pub fn set_context(
        &self,
        context: Option<BlueprintEditContext>,
        geometry: Option<CanvasGeometry>,
        writable: bool,
    ) {
        let mut s = self.state.borrow_mut();
        let appearance_changed = s.availability.is_none()
            && (s.context.is_some() != context.is_some()
                || s.writable != writable
                || s.geometry.is_some() != geometry.is_some());
        if s.context != context || s.writable != writable || s.geometry != geometry {
            // 几何是拖放租约，不是节点库外观；平移使旧拖放失效，不应重绘每个固定尺寸行。
            s.generation = s.generation.wrapping_add(1);
            s.drops.clear();
            let cleared_preview = s.preview.take().is_some();
            s.preview_label = None;
            if appearance_changed || cleared_preview {
                s.paint_epoch = s.paint_epoch.wrapping_add(1);
            }
        }
        s.context = context;
        s.geometry = geometry;
        s.writable = writable;
    }
    pub fn cancel(&self) {
        let mut s = self.state.borrow_mut();
        s.generation = s.generation.wrapping_add(1);
        s.drops.clear();
        s.preview = None;
        s.preview_label = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
    }
    pub fn invalidate_changed_views(&self, scene: &mut eui::UiScene) {
        let ids: Vec<_> = self
            .state
            .borrow()
            .roots
            .iter()
            .map(|(root, _)| *root)
            .collect();
        for id in ids {
            let catalog_changed = scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Palette>()
                        .is_some_and(Palette::catalog_changed)
                })
                .unwrap_or(false);
            if catalog_changed {
                scene.with_widget_mut(id, |widget| {
                    if let Some(palette) = widget.as_any_mut().downcast_mut::<Palette>() {
                        palette.refresh_catalog();
                    }
                });
                continue;
            }
            if scene.with_widget(id, |w| w.is_dirty()).unwrap_or(false) {
                scene.with_widget_mut_preserving_structure(id, |_| {});
            }
        }
    }
    pub fn take_drops(&self) -> Vec<PaletteDrop> {
        std::mem::take(&mut self.state.borrow_mut().drops)
    }
    pub fn handle_action(&self, action: &UiAction, scene: &mut eui::UiScene) -> bool {
        if action.kind == UiActionKind::Activated {
            let state = self.state.borrow();
            let query = state.roots.iter().find_map(|(id, _)| {
                scene
                    .with_widget(*id, |widget| {
                        let palette = widget.as_any().downcast_ref::<Palette>()?;
                        let button = palette.search_canvas.as_ref()?;
                        (button.id() == action.source
                            && button.is_enabled()
                            && palette.query == palette.search.text().trim().to_lowercase())
                        .then(|| palette.search.text().to_owned())
                    })
                    .flatten()
            });
            let Some(query) = query else { return false };
            let geometry = state
                .geometry
                .filter(|g| state.writable && Some(g.context) == state.context);
            drop(state);
            if let Some(geometry) = geometry {
                geometry.search_from_palette(scene, &query);
            }
            return true;
        }
        if action.kind != UiActionKind::ValueChanged {
            return false;
        }
        let UiActionValue::Text(query) = &action.value else {
            return false;
        };
        let root = self
            .state
            .borrow()
            .roots
            .iter()
            .find(|(_, search)| *search == action.source)
            .map(|(root, _)| *root);
        let Some(root) = root else {
            return false;
        };
        self.cancel();
        scene.with_widget_mut(root, |widget| {
            if let Some(p) = widget.as_any_mut().downcast_mut::<Palette>() {
                p.filter(query);
            }
        });
        true
    }
}
fn groups() -> Vec<(&'static str, Vec<NodeTemplate>)> {
    use NodeTemplate::*;
    let mut groups = vec![
        (
            "常用",
            vec![BeginPlay, Branch, Delay, PrintString, Boolean, FormatText],
        ),
        (
            "数据",
            vec![
                Boolean, Integer, Float, String, Text, Name, Color, Vector, Object,
            ],
        ),
        ("数学", vec![Add, Multiply, MathExpression]),
        ("工具", vec![PrintString, Delay, FormatText, Append]),
    ];
    // 保留已有分组及顺序；新模板遵循共享注册表分类，不维护第二份手工白名单。
    for template in NodeTemplate::ALL {
        if matches!(
            template,
            NodeTemplate::FunctionEntry
                | NodeTemplate::Return
                | NodeTemplate::LibraryCall
                | NodeTemplate::InputEvent
        ) {
            continue;
        }
        if groups
            .iter()
            .any(|(_, templates)| templates.contains(&template))
        {
            continue;
        }
        let category = template.category().label();
        if let Some((_, templates)) = groups.iter_mut().find(|(label, _)| *label == category) {
            templates.push(template);
        } else {
            groups.push((category, vec![template]));
        }
    }
    groups
}
/// The built-in catalog is immutable. A keystroke must not reconstruct it once per row.
pub(crate) fn search_registry() -> &'static BlueprintNodeRegistry {
    static REGISTRY: std::sync::LazyLock<BlueprintNodeRegistry> =
        std::sync::LazyLock::new(BlueprintNodeRegistry::new);
    &REGISTRY
}

pub(crate) fn matches(template: NodeTemplate, query: &str) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let aliases = match template {
        NodeTemplate::Add => "+ ＋ 加法 相加 求和 sum",
        NodeTemplate::Subtract => "- − － 减法 相减 求差",
        NodeTemplate::Multiply => "* × ＊ 乘法 相乘 乘积",
        NodeTemplate::Divide => "/ ÷ ／ 除法 相除 商",
        NodeTemplate::Not => "! ！ 逻辑非 取反",
        NodeTemplate::Compare => "= == 等于 比较",
        _ => "",
    };
    let d = search_registry().definition(template);
    let text = format!(
        "{} {} {} {:?} {}",
        template.title(),
        d.label,
        d.description,
        template,
        d.aliases.join(" ")
    )
    .to_lowercase();
    query.split_whitespace().all(|word| {
        if matches!(
            word,
            "+" | "＋"
                | "-"
                | "−"
                | "－"
                | "*"
                | "×"
                | "＊"
                | "/"
                | "÷"
                | "／"
                | "!"
                | "！"
                | "="
                | "=="
        ) {
            aliases.split_whitespace().any(|alias| alias == word)
        } else {
            aliases.contains(word) || text.contains(word)
        }
    })
}
fn library_function(entry: &LibraryCatalogEntry) -> Option<&CallableSpec> {
    (entry.library.identity() == entry.reference.identity.library).then_some(())?;
    entry.library.functions.iter().find(|function| {
        function.id == entry.reference.identity.function_id
            && function.version == entry.reference.identity.contract_version
    })
}
fn library_problem(entry: &LibraryCatalogEntry) -> Option<&'static str> {
    if library_function(entry).is_none() {
        return Some("缺失的函数声明");
    }
    if let ImplementationRef::Builtin { targets, .. } = &entry.reference.implementation {
        let target = if cfg!(target_arch = "wasm32") {
            LibraryTarget::Web
        } else {
            LibraryTarget::Native
        };
        if !targets.contains(&target) {
            return Some("当前平台不可用");
        }
    }
    None
}
fn object_node_kind(entry: &LibraryCatalogEntry) -> Option<&'static str> {
    match &entry.reference.implementation {
        ImplementationRef::Wasm {
            abi_version: 2,
            profile,
            entry_key,
            ..
        } if profile == blueprint_editor::function_library_contract::NODE_V2_WASM_PROFILE => {
            Some(if *entry_key == 0 {
                "构造对象"
            } else {
                "对象方法"
            })
        }
        _ => None,
    }
}
fn library_matches(entry: &LibraryCatalogEntry, query: &str) -> bool {
    let function = library_function(entry);
    let mut text = format!(
        "{} {} {} {} {} {} {}",
        entry.library.id,
        entry.library.name,
        entry.library.version,
        entry.reference.identity.function_id,
        function.map_or("", |function| function.name.as_str()),
        function.map_or("", |function| function.category.as_str()),
        function.map_or("", |function| function.description.as_str()),
    );
    if let Some(function) = function {
        if let Some(kind) = object_node_kind(entry) {
            text.push_str(&format!(" {kind} object"));
            for output in &function.outputs {
                text.push_str(&format!(" {} {}", output.key, output.name));
            }
        }
        for input in &function.inputs {
            text.push_str(&format!(
                " {} {} {:?}",
                input.key, input.name, input.value_type
            ));
        }
        text.push_str(match function.call_kind {
            CallableKind::Function => " 函数 function",
            CallableKind::Task => " 任务 task",
        });
    }
    text.push_str(match &entry.reference.implementation {
        ImplementationRef::Builtin { .. } => " 内置 builtin",
        ImplementationRef::Wasm { .. } => " 外部 wasm",
    });
    let text = text.to_lowercase();
    query.split_whitespace().all(|word| text.contains(word))
}
/// A pure template with one declared output has an unambiguous result type.
/// Dynamic variables, library calls and flow nodes stay untyped until bound.
pub(crate) fn template_result_type(template: NodeTemplate) -> Option<PinType> {
    let mut result = None;
    for pin in template.pins() {
        if pin.data_type == PinType::Flow {
            return None;
        }
        if pin.direction == PinDirection::Output && result.replace(pin.data_type).is_some() {
            return None;
        }
    }
    result
}

fn icon(template: NodeTemplate) -> (IconRef, Color32) {
    use cell_icons::builtin::editor as i;
    match template {
        NodeTemplate::BeginPlay => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::InputEvent => (i::INPUT_KEYBOARD, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::PrintString => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        NodeTemplate::Boolean => (i::BOOLEAN, muted()),
        NodeTemplate::Branch => (i::BRANCH, muted()),
        NodeTemplate::HostTask | NodeTemplate::CallTask => (i::FUNCTION_ASYNC, muted()),
        NodeTemplate::Delay | NodeTemplate::WaitEvent => (i::DELAY, muted()),
        NodeTemplate::GetVariable | NodeTemplate::SetVariable => (i::INSTANCE_VARIABLE, muted()),
        NodeTemplate::GetLocal | NodeTemplate::SetLocal => (i::VARIABLE, muted()),
        NodeTemplate::EventParameter
        | NodeTemplate::EmitEvent
        | NodeTemplate::SubscribePublicSignal => (i::EVENT, Color32::from_rgb(213, 122, 135)),
        NodeTemplate::Compare | NodeTemplate::Not => (i::BRANCH, muted()),
        NodeTemplate::GetPublicProperty
        | NodeTemplate::SetPublicProperty
        | NodeTemplate::GetBinding => (i::FUNCTION, muted()),
        NodeTemplate::PublicCall => (i::FUNCTION, Color32::from_rgb(142, 201, 243)),
        NodeTemplate::MathExpression => (i::MATH_EXPRESSION, muted()),
        _ => (
            crate::blueprint_paint::flow_control_icon(template).unwrap_or(i::FUNCTION),
            muted(),
        ),
    }
}
fn muted() -> Color32 {
    Color32::from_rgb(143, 153, 171)
}
fn empty_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
/// 组合搜索框、滚动区和节点行的节点库 Widget，管理本地过滤与绘制状态。
struct Palette {
    theme: eui::Theme,
    id: WidgetId,
    bounds: Rect,
    search: TextInput,
    search_canvas: Option<Button>,
    scroll: ScrollView,
    state: Rc<RefCell<State>>,
    query: String,
    saved: Vec<String>,
    dirty: bool,
    painted: u64,
    catalog_revision: u64,
    availability_epoch: u64,
}
impl Palette {
    fn new(state: Rc<RefCell<State>>) -> Self {
        let search = eui_components::palette_search_input("搜索节点类型…", 28., true);
        let id = WidgetId::new_v4();
        state.borrow_mut().roots.push((id, search.id()));
        let scroll = eui_components::palette_scroll_view();
        let mut p = Self {
            theme: Default::default(),
            id,
            bounds: empty_rect(),
            search,
            search_canvas: None,
            scroll,
            state,
            query: String::new(),
            saved: vec!["常用".into()],
            dirty: true,
            painted: 0,
            catalog_revision: 0,
            availability_epoch: 0,
        };
        p.rebuild();
        p
    }
    fn blocked_reason(&self) -> Option<String> {
        let s = self.state.borrow();
        s.appearance.as_ref().and_then(|a| a.reason.clone())
    }
    fn collapse(&self) -> &Collapse {
        self.scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<Collapse>()
            .unwrap()
    }
    fn single_result(&self) -> Option<&Row> {
        let [item] = self.collapse().items() else {
            return None;
        };
        let [row] = item
            .content()
            .as_any()
            .downcast_ref::<eui_components::PaletteList<Row>>()?
            .items()
        else {
            return None;
        };
        item.is_expanded().then_some(row)
    }
    fn search_hint(&self) -> &'static str {
        if self.search_canvas.is_some() {
            "没有匹配的节点类型"
        } else if self.query.is_empty() {
            "节点类型 · 拖入画布或点击添加"
        } else if self.single_result().is_some() {
            "节点类型 · Enter 添加"
        } else {
            "节点类型 · Tab 选行，Enter 添加"
        }
    }
    fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        if self.query == query {
            return;
        }
        if self.query.is_empty() {
            self.saved = self
                .collapse()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.query = query;
        self.rebuild();
        self.scroll.set_scroll_offset(Vec2::ZERO);
        self.dirty = true;
    }
    fn catalog_changed(&self) -> bool {
        self.catalog_revision != self.state.borrow().catalog_revision
    }
    fn refresh_catalog(&mut self) {
        if !self.catalog_changed() {
            return;
        }
        if self.query.is_empty() {
            self.saved = self
                .collapse()
                .active_keys()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        self.rebuild();
        self.dirty = true;
    }
    fn colors(&self) -> crate::blueprint_theme::CanvasColors {
        crate::blueprint_theme::CanvasColors::from_theme(&self.theme)
    }
    fn group_style(&self) -> CollapseStyle {
        let mut style = eui_components::palette_collapse_style(
            &self.theme,
            120.,
            Vec2::new(8., 4.),
            Vec2::new(0., 8.),
        );
        style.text_color = self.colors().palette.muted;
        style.arrow_color = self.colors().palette.muted;
        style.header_hover_background = self.colors().palette.elevated;
        style
    }
    fn rebuild(&mut self) {
        let style = self.group_style();
        let mut collapse = Collapse::with_style(style);
        // 浏览时保留常用快捷项，检索时每个模板只出现一次。库条目仍按完整身份分列。
        let mut seen = Vec::new();
        for (key, templates) in groups() {
            let templates: Vec<_> = templates
                .into_iter()
                .filter(|t| self.query.is_empty() || !seen.contains(t))
                .filter(|t| matches(*t, &self.query))
                .collect();
            if !self.query.is_empty() {
                seen.extend_from_slice(&templates);
            }
            if templates.is_empty() {
                continue;
            }
            let count = templates.len();
            let body = eui_components::PaletteList::new(
                templates
                    .into_iter()
                    .map(|template| {
                        let mut row = Row::new(template, self.state.clone());
                        row.owner = self.id;
                        row.colors = self.colors();
                        row
                    })
                    .collect(),
            );
            let mut item = CollapseItem::new(key, key, body)
                .with_expanded(!self.query.is_empty() || self.saved.iter().any(|v| v == key));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique template group");
        }
        let mut library_groups: BTreeMap<String, Vec<LibraryCatalogEntry>> = BTreeMap::new();
        for entry in &self.state.borrow().library_catalog {
            if library_matches(entry, &self.query) {
                let category = library_function(entry)
                    .map_or("待修复", |function| function.category.as_str());
                library_groups
                    .entry(category.to_owned())
                    .or_default()
                    .push(entry.clone());
            }
        }
        for (category, mut entries) in library_groups {
            entries.sort_by(|a, b| {
                (
                    &a.library.id,
                    &a.reference.identity.function_id,
                    &a.reference.identity.contract_version,
                )
                    .cmp(&(
                        &b.library.id,
                        &b.reference.identity.function_id,
                        &b.reference.identity.contract_version,
                    ))
            });
            let key = format!("library:{category}");
            let label = format!("函数库 · {category}");
            let count = entries.len();
            let body = eui_components::PaletteList::new(
                entries
                    .into_iter()
                    .map(|entry| {
                        let mut row = Row::library(entry, self.state.clone());
                        row.owner = self.id;
                        row.colors = self.colors();
                        row
                    })
                    .collect(),
            );
            let mut item = CollapseItem::new(&key, label, body)
                .with_expanded(!self.query.is_empty() || self.saved.contains(&key));
            item.set_extra(count.to_string());
            collapse.add_item(item).expect("unique library category");
        }
        self.search_canvas = collapse.items().is_empty().then(|| {
            let mut button = Button::new("转到画布搜索");
            button.set_theme_style(|_, style| style.font_size = 12.);
            button.apply_theme(&self.theme);
            button
        });
        self.catalog_revision = self.state.borrow().catalog_revision;
        self.scroll.set_content(Box::new(collapse));
    }
}
impl Drop for Palette {
    fn drop(&mut self) {
        self.state
            .borrow_mut()
            .roots
            .retain(|(id, _)| *id != self.id);
    }
}
impl Widget for Palette {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        self.theme = *theme;
        crate::blueprint_theme::theme_input(&mut self.search, theme);
        let mut style = self.group_style();
        style.min_width = self.collapse().style().min_width;
        if *self.collapse().style() != style {
            let collapse = self
                .scroll
                .content_mut()
                .unwrap()
                .as_any_mut()
                .downcast_mut::<Collapse>()
                .unwrap();
            *collapse.style_mut() = style;
            self.dirty = true;
        }
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(240., 480.)
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.search);
        if let Some(button) = &self.search_canvas {
            v(button);
        }
        v(&self.scroll);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.search);
        if let Some(button) = &mut self.search_canvas {
            v(button);
        }
        v(&mut self.scroll);
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
        self.availability_epoch = self.state.borrow().availability_epoch;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if self.dirty
            || self.catalog_changed()
            || self.availability_epoch != self.state.borrow().availability_epoch
        {
            eui::WidgetInvalidation::Layout
        } else if self.dirty
            || self.catalog_changed()
            || self.painted != self.state.borrow().paint_epoch
        {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        // 仅允许一个明确且已展开的结果直接确认。多项由 Tab 聚焦行后确认。
        if ctx.phase() == UiEventPhase::Capture
            && ctx.target() == self.search.id()
            && editor_input::key(event) == Some(KeyIntent::Confirm)
            && !self.search.has_pending_composition()
        {
            let text = self.search.text().to_owned();
            if self.query != text.trim().to_lowercase() {
                self.filter(&text);
                ctx.request_layout();
            }
            if !self.query.is_empty()
                && let Some(drop) = self.single_result().and_then(Row::intent)
            {
                self.state.borrow_mut().drops.push(drop);
            }
            ctx.stop_propagation();
            return;
        }
        // ScrollView 转换子事件前，此祖先先收到未滚动坐标。
        if let Some(pointer) = editor_input::pointer(event) {
            self.state.borrow_mut().pointer = Some((self.id, pointer.position));
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        self.search.render(r);
        r.draw_icon(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
            self.colors().palette.muted,
        );
        self.scroll.render(r);
        r.draw_text(
            self.bounds.min + Vec2::new(8., 42.),
            self.search_hint(),
            self.colors().palette.muted,
            11.,
            Some((self.bounds.width() - 16.).max(0.)),
        );
        if let Some(button) = &self.search_canvas {
            r.render_widget(button);
        }
        if let Some(reason) = self.blocked_reason() {
            r.draw_text(
                self.bounds.min + Vec2::new(8., 63.),
                &reason,
                self.colors().palette.muted,
                11.,
                Some((self.bounds.width() - 16.).max(0.)),
            );
        }
        r.pop_clip();
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn eui::OverlayWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::OverlayWidget for Palette {
    fn overlay_descriptor(&self) -> Option<eui::OverlayDescriptor> {
        let (owner, _, point) = self.state.borrow().preview?;
        if owner != self.id {
            return None;
        }
        Some(eui::OverlayDescriptor {
            kind: eui::OverlayKind::DragPreview,
            bounds: Rect::from_min_max(point + Vec2::new(14., 14.), point + Vec2::new(206., 48.)),
            pointer_policy: eui::OverlayPointerPolicy::PassThrough,
            dismiss_policy: eui::OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }
    fn render_overlay(&self, r: &mut Renderer) {
        let Some((owner, template, p)) = self.state.borrow().preview else {
            return;
        };
        if owner != self.id {
            return;
        }
        let bounds = Rect::from_min_max(p + Vec2::new(14., 14.), p + Vec2::new(206., 48.));
        r.draw_rounded_rect(
            bounds,
            5.,
            Some(self.colors().palette.surface),
            Some(eui::StrokeStyle::new(self.colors().palette.accent, 1.)),
        );
        let (icon, tint) = icon(template);
        r.draw_icon(
            &icon,
            Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
            self.colors().tint(tint),
        );
        r.draw_text(
            p + Vec2::new(48., 23.),
            self.state
                .borrow()
                .preview_label
                .as_deref()
                .unwrap_or(template.title()),
            self.colors().palette.text,
            12.,
            None,
        );
    }
}

impl eui::WidgetSurface for Palette {
    fn arrange_in_slot(&mut self, r: Rect) {
        self.refresh_catalog();
        self.bounds = r;
        self.search.arrange_in_slot(Rect::from_min_max(
            r.min + Vec2::new(8., 8.),
            Vec2::new((r.max.x - 8.).max(r.min.x + 8.), r.min.y + 36.),
        ));
        if let Some(content) = self.scroll.content_mut()
            && let Some(collapse) = content.as_any_mut().downcast_mut::<Collapse>()
        {
            collapse.style_mut().min_width = r.width().max(0.);
        }
        let blocked = self.blocked_reason().is_some();
        let mut top = if blocked { 88. } else { 64. };
        if let Some(button) = &mut self.search_canvas {
            button.set_enabled(!blocked);
            let min = r.min + Vec2::new(8., top);
            button.arrange_in_slot(Rect::from_min_max(
                min,
                min + Vec2::new((r.width() - 16.).max(0.), 28.),
            ));
            top += 36.;
        }
        self.scroll.layout(
            r.min + Vec2::new(0., top),
            Vec2::new(r.width(), (r.height() - top).max(0.)),
        );
        self.dirty = true;
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(
            &cell_icons::builtin::navigation::SEARCH,
            Rect::from_min_max(
                self.bounds.min + Vec2::new(15., 15.),
                self.bounds.min + Vec2::new(29., 29.),
            ),
        );
        if let Some((owner, t, p)) = self.state.borrow().preview
            && owner == self.id
        {
            c.request(
                &icon(t).0,
                Rect::from_min_max(p + Vec2::new(22., 22.), p + Vec2::new(40., 40.)),
            );
        }
    }
}

/// 单条节点库条目的本地拖动状态，绑定原目录和画布代际。
#[derive(Clone)]
struct Drag {
    drop: PaletteDrop,
    start: Vec2,
    moved: bool,
    generation: u64,
}
/// 节点模板或库调用的保留卡片，负责命中、绘制及拖动候选。
struct Row {
    colors: crate::blueprint_theme::CanvasColors,
    id: WidgetId,
    owner: WidgetId,
    bounds: Rect,
    template: NodeTemplate,
    library: Option<LibraryCatalogEntry>,
    subtitle: Option<String>,
    catalog_revision: u64,
    state: Rc<RefCell<State>>,
    drag: Option<Drag>,
    focused: bool,
    dirty: bool,
    painted: u64,
}
impl Row {
    fn new(template: NodeTemplate, state: Rc<RefCell<State>>) -> Self {
        Self {
            id: WidgetId::new_v4(),
            bounds: empty_rect(),
            template,
            colors: Default::default(),
            library: None,
            subtitle: None,
            catalog_revision: 0,
            state,
            owner: WidgetId::new_v4(),
            drag: None,
            focused: false,
            dirty: true,
            painted: 0,
        }
    }
    fn library(entry: LibraryCatalogEntry, state: Rc<RefCell<State>>) -> Self {
        let mut row = Self::new(NodeTemplate::LibraryCall, state);
        let function = library_function(&entry);
        let call = function.map_or("未解析", |function| match function.call_kind {
            CallableKind::Function => "函数",
            CallableKind::Task => object_node_kind(&entry).unwrap_or("任务"),
        });
        let source = match &entry.reference.implementation {
            ImplementationRef::Builtin { .. } => "内置",
            ImplementationRef::Wasm { .. } => "WASM",
        };
        row.subtitle = Some(format!(
            "{} · {} {} · {}",
            entry.library.name, source, entry.library.version, call
        ));
        row.catalog_revision = row.state.borrow().catalog_revision;
        row.library = Some(entry);
        row
    }
    fn title(&self) -> &str {
        self.library
            .as_ref()
            .map_or(self.template.title(), |entry| {
                library_function(entry)
                    .map_or("缺失的函数声明", |function| function.name.as_str())
            })
    }
    fn visually_enabled(&self) -> bool {
        let state = self.state.borrow();
        if state.availability.is_none() {
            drop(state);
            return self.intent().is_some();
        }
        let enabled = state.appearance.as_ref().is_some_and(|appearance| {
            if self.library.is_some() {
                appearance.library_enabled
            } else {
                appearance.node_enabled
            }
        });
        enabled
            && self
                .library
                .as_ref()
                .is_none_or(|entry| library_problem(entry).is_none())
    }
    fn height(&self) -> f32 {
        if self.library.is_some() { 50. } else { 34. }
    }
    fn visual_template(&self) -> NodeTemplate {
        if self
            .library
            .as_ref()
            .and_then(library_function)
            .is_some_and(|function| function.call_kind == CallableKind::Task)
        {
            NodeTemplate::CallTask
        } else {
            self.template
        }
    }
    fn intent(&self) -> Option<PaletteDrop> {
        let s = self.state.borrow();
        if !s.writable
            || s.availability.as_ref().is_some_and(|a| {
                a.reason(
                    s.context,
                    if self.library.is_some() {
                        "blueprint.library_call_create"
                    } else {
                        "blueprint.node_create"
                    },
                )
                .is_some()
            })
        {
            return None;
        }
        if self.template == NodeTemplate::LibraryCall && self.library.is_none() {
            return None;
        }
        if let Some(entry) = &self.library {
            if s.catalog_revision != self.catalog_revision
                || library_function(entry).is_none()
                || library_problem(entry).is_some()
            {
                return None;
            }
        }
        let context = s.context?;
        let geometry = s.geometry.filter(|g| g.context == context)?;
        Some(PaletteDrop {
            context,
            template: self.template,
            point: None,
            geometry,
            library: self.library.clone(),
        })
    }
    fn begin(&mut self, point: Vec2) {
        self.drag = self.intent().map(|drop| Drag {
            drop,
            start: point,
            moved: false,
            generation: self.state.borrow().generation,
        });
    }
    fn finish(&mut self, point: Vec2) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let mut s = self.state.borrow_mut();
        s.preview = None;
        s.preview_label = None;
        s.paint_epoch = s.paint_epoch.wrapping_add(1);
        if s.generation != drag.generation
            || !s.writable
            || s.context != Some(drag.drop.context)
            || s.geometry != Some(drag.drop.geometry)
        {
            return;
        }
        drag.drop.point = drag.moved.then_some(point);
        s.drops.push(drag.drop);
    }
    fn icon_rect(&self) -> Rect {
        Rect::from_min_max(
            self.bounds.min + Vec2::new(14., 8.),
            self.bounds.min + Vec2::new(32., 26.),
        )
    }
    fn add_rect(&self) -> Rect {
        Rect::from_min_max(
            Vec2::new(self.bounds.max.x - 24., self.bounds.min.y + 10.),
            Vec2::new(self.bounds.max.x - 10., self.bounds.min.y + 24.),
        )
    }
}
impl Widget for Row {
    fn apply_theme(&mut self, theme: &eui::Theme) {
        let colors = crate::blueprint_theme::CanvasColors::from_theme(theme);
        self.dirty |= self.colors != colors;
        self.colors = colors;
    }
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(180., self.height())
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(p, p + size);
        self.dirty = true;
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        // 行几何固定；权限与拖放反馈只影响绘制。
        if self.dirty || self.painted != self.state.borrow().paint_epoch {
            eui::WidgetInvalidation::Paint
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.painted = self.state.borrow().paint_epoch;
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn render(&self, r: &mut Renderer) {
        r.push_clip(self.bounds);
        if self.focused {
            r.draw_rounded_rect(
                self.bounds,
                math::CornerRadii::same(4.),
                None,
                Some(eui::StrokeStyle::new(self.colors.palette.accent, 1.)),
            );
        }
        let (icon, tint) = icon(self.visual_template());
        let color = template_result_type(self.template)
            .map_or_else(|| self.colors.tint(tint), |ty| self.colors.pin(ty));
        r.draw_icon(&icon, self.icon_rect(), color);
        r.push_clip(Rect::from_min_max(
            self.bounds.min,
            Vec2::new(
                (self.bounds.max.x - 30.).max(self.bounds.min.x),
                self.bounds.max.y,
            ),
        ));
        r.draw_text(
            self.bounds.min + Vec2::new(42., 9.),
            self.title(),
            if self.visually_enabled() {
                self.colors.palette.text
            } else {
                self.colors.palette.muted
            },
            12.,
            None,
        );
        if let Some(subtitle) = &self.subtitle {
            let diagnostic = self.library.as_ref().and_then(library_problem);
            r.draw_text(
                self.bounds.min + Vec2::new(42., 29.),
                diagnostic.unwrap_or(subtitle),
                self.colors.palette.muted,
                10.,
                None,
            );
        }
        r.pop_clip();
        r.draw_icon(
            &cell_icons::builtin::actions::ADD,
            self.add_rect(),
            self.colors.palette.muted,
        );
        r.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let eui::UiEventKind::Focus(focus) = &event.kind {
            self.focused = focus.kind == eui::UiFocusEventKind::In;
            self.dirty = true;
            ctx.request_paint();
        }
        if self
            .drag
            .as_ref()
            .is_some_and(|d| d.generation != self.state.borrow().generation)
        {
            self.drag = None;
            ctx.release_pointer();
        }
        if let Some(pointer) = editor_input::pointer(event) {
            let point = self
                .state
                .borrow()
                .pointer
                .filter(|(owner, _)| *owner == self.owner)
                .map_or(pointer.position, |(_, point)| point);
            match pointer.phase {
                PointerPhase::Begin => {
                    self.begin(point);
                    if self.drag.is_some() {
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::Update => {
                    let preview_label = self.title().to_owned();
                    let preview_template = self.visual_template();
                    if let Some(d) = &mut self.drag {
                        let v = point - d.start;
                        d.moved |= v.x * v.x + v.y * v.y > 16.;
                        let mut s = self.state.borrow_mut();
                        if s.generation == d.generation && d.moved {
                            s.preview = Some((self.owner, preview_template, point));
                            s.preview_label = Some(preview_label);
                            s.paint_epoch = s.paint_epoch.wrapping_add(1);
                            ctx.request_paint();
                        }
                        ctx.stop_propagation();
                    }
                }
                PointerPhase::End => {
                    self.finish(point);
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                PointerPhase::Cancel => {
                    self.drag = None;
                    let mut s = self.state.borrow_mut();
                    s.preview = None;
                    s.preview_label = None;
                    s.paint_epoch = s.paint_epoch.wrapping_add(1);
                    ctx.release_pointer();
                }
                _ => {}
            }
        } else if editor_input::is_focus_out(event) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.preview_label = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        } else if editor_input::key(event) == Some(KeyIntent::Confirm) {
            if let Some(drop) = self.intent() {
                self.state.borrow_mut().drops.push(drop);
                ctx.stop_propagation();
            }
        } else if editor_input::key(event) == Some(KeyIntent::Cancel) {
            self.drag = None;
            let mut s = self.state.borrow_mut();
            s.preview = None;
            s.preview_label = None;
            s.paint_epoch = s.paint_epoch.wrapping_add(1);
            ctx.release_pointer();
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: if true {
                eui::FocusPolicy::Strong
            } else {
                eui::FocusPolicy::None
            },
            enabled: self.intent().is_some(),
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_bounded_semantics(&self) -> Option<&dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn eui::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::BoundedSemanticsWidget for Row {
    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Button,
            label: Some(format!(
                "添加 {}{}",
                self.title(),
                self.subtitle
                    .as_ref()
                    .map(|value| format!("，{value}"))
                    .unwrap_or_default()
            )),
            read_only: self.intent().is_none(),
            ..Default::default()
        }
    }
}

impl eui::WidgetSurface for Row {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, c: &mut eui::IconRequestCollector) {
        c.request(&icon(self.visual_template()).0, self.icon_rect());
        c.request(&cell_icons::builtin::actions::ADD, self.add_rect());
    }
}

