//! EUI Studio 元素检查器（Inspect It）：
//! 类似 Chrome DevTools 的 `⌘⇧C` 悬停拾取、蓝色盒模型高亮叠加层与节点属性/语义诊断导出。
//! 全部能力基于公开的 `UiScene` / `Widget` / `Renderer` API 实现，桌面、Web 与无头测试行为一致。

use std::sync::Arc;

use eui::{
    Renderer, SharedFontAtlas, SharedUiMesh, StrokeStyle, UiScene, Widget, WidgetId,
};
use math::{Color32, CornerRadii, Rect, Vec2};

/// 单个被检查控件的只读诊断快照（供检查器抽屉展示、叠加层绘制与 JSON 复制使用）。
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetInspectInfo {
    pub id: WidgetId,
    pub test_id: Option<String>,
    pub type_name: String,
    pub bounds: Rect,
    pub layout_support: String,
    pub visibility: String,
    pub focus_policy: String,
    pub invalidation: String,
    pub ancestors: Vec<String>,
    pub role: Option<String>,
    pub label: Option<String>,
    pub value: Option<String>,
    pub enabled: bool,
    pub focused: bool,
    pub expanded: Option<bool>,
    pub checked: Option<String>,
    pub actions: Vec<String>,
}

impl WidgetInspectInfo {
    /// 类似 DevTools 的短选择器标签，如 `Button#demo-loading-btn` 或 `Frame`。
    pub fn selector(&self) -> String {
        match &self.test_id {
            Some(tid) if !tid.is_empty() => format!("{}#{tid}", self.type_name),
            _ => self.type_name.clone(),
        }
    }

    /// 叠加在元素边界上方的小胶囊文案，如 `Button#submit  108×32`。
    pub fn badge_label(&self) -> String {
        format!(
            "{}  {}×{}",
            self.selector(),
            self.bounds.width().round() as i32,
            self.bounds.height().round() as i32
        )
    }

    /// 格式化祖先链面包屑路径。
    pub fn path_string(&self) -> String {
        let mut parts = self.ancestors.clone();
        parts.push(self.selector());
        parts.join(" → ")
    }

    /// 生成可复制到剪贴板的紧凑 JSON 诊断信息（零额外依赖）。
    pub fn to_json_pretty(&self) -> String {
        let test_id = match &self.test_id {
            Some(s) => format!("\"{}\"", escape_json(s)),
            None => "null".to_owned(),
        };
        let role = match &self.role {
            Some(s) => format!("\"{}\"", escape_json(s)),
            None => "null".to_owned(),
        };
        let label = match &self.label {
            Some(s) => format!("\"{}\"", escape_json(s)),
            None => "null".to_owned(),
        };
        let value = match &self.value {
            Some(s) => format!("\"{}\"", escape_json(s)),
            None => "null".to_owned(),
        };
        let expanded = match self.expanded {
            Some(v) => v.to_string(),
            None => "null".to_owned(),
        };
        let checked = match &self.checked {
            Some(s) => format!("\"{}\"", escape_json(s)),
            None => "null".to_owned(),
        };
        let actions = self
            .actions
            .iter()
            .map(|a| format!("\"{}\"", escape_json(a)))
            .collect::<Vec<_>>()
            .join(", ");
        let path = self
            .ancestors
            .iter()
            .chain(std::iter::once(&self.selector()))
            .map(|p| format!("\"{}\"", escape_json(p)))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            concat!(
                "{{\n",
                "  \"selector\": \"{}\",\n",
                "  \"type\": \"{}\",\n",
                "  \"test_id\": {},\n",
                "  \"id\": \"{}\",\n",
                "  \"bounds\": {{ \"x\": {:.1}, \"y\": {:.1}, \"width\": {:.1}, \"height\": {:.1} }},\n",
                "  \"layout_support\": \"{}\",\n",
                "  \"visibility\": \"{}\",\n",
                "  \"focus_policy\": \"{}\",\n",
                "  \"invalidation\": \"{}\",\n",
                "  \"enabled\": {},\n",
                "  \"focused\": {},\n",
                "  \"semantics\": {{\n",
                "    \"role\": {},\n",
                "    \"label\": {},\n",
                "    \"value\": {},\n",
                "    \"expanded\": {},\n",
                "    \"checked\": {},\n",
                "    \"actions\": [{}]\n",
                "  }},\n",
                "  \"path\": [{}]\n",
                "}}"
            ),
            escape_json(&self.selector()),
            escape_json(&self.type_name),
            test_id,
            self.id,
            self.bounds.min.x,
            self.bounds.min.y,
            self.bounds.width(),
            self.bounds.height(),
            escape_json(&self.layout_support),
            escape_json(&self.visibility),
            escape_json(&self.focus_policy),
            escape_json(&self.invalidation),
            self.enabled,
            self.focused,
            role,
            label,
            value,
            expanded,
            checked,
            actions,
            path,
        )
    }
}

fn escape_json(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn short_type_name(full: &str) -> String {
    let base = full.split('<').next().unwrap_or(full);
    base.rsplit("::").next().unwrap_or(base).to_owned()
}

fn selector_for_widget(scene: &UiScene, widget: &dyn Widget) -> String {
    let ty = short_type_name(widget.type_name());
    match scene.test_id_for(widget.id()) {
        Some(tid) if !tid.is_empty() => format!("{ty}#{tid}"),
        _ => ty,
    }
}

fn translated_rect(rect: Rect, translation: Vec2) -> Rect {
    Rect::from_min_max(rect.min + translation, rect.max + translation)
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    rect.width() > 0.0
        && rect.height() > 0.0
        && point.x >= rect.min.x
        && point.x <= rect.max.x
        && point.y >= rect.min.y
        && point.y <= rect.max.y
}

fn snapshot_widget(
    scene: &UiScene,
    widget: &dyn Widget,
    translation: Vec2,
    ancestors: &[String],
) -> WidgetInspectInfo {
    let id = widget.id();
    let policy = widget.widget_policy();
    let sem = widget
        .as_bounded_semantics()
        .map(|s| s.semantics());
    WidgetInspectInfo {
        id,
        test_id: scene.test_id_for(id).map(str::to_owned),
        type_name: short_type_name(widget.type_name()),
        bounds: translated_rect(widget.bounds(), translation),
        layout_support: format!("{:?}", policy.layout_support),
        visibility: format!("{:?}", policy.visibility),
        focus_policy: format!("{:?}", policy.focus_policy),
        invalidation: format!("{:?}", widget.invalidation()),
        ancestors: ancestors.to_vec(),
        role: sem.as_ref().map(|s| format!("{:?}", s.role)),
        label: sem.as_ref().and_then(|s| s.label.clone()),
        value: sem.as_ref().and_then(|s| s.value.clone()),
        enabled: policy.enabled,
        focused: scene.focused_widget() == Some(id),
        expanded: sem.as_ref().and_then(|s| s.expanded),
        checked: sem
            .as_ref()
            .and_then(|s| s.checked.map(|c| format!("{c:?}"))),
        actions: sem
            .as_ref()
            .map(|s| s.actions.iter().map(|a| format!("{a:?}")).collect())
            .unwrap_or_default(),
    }
}

/// 从 `scene.root()` 深度优先拾取 `point` 处最上层、最深层的可见控件（排除指定子树）。
pub fn inspect_widget_at(
    scene: &UiScene,
    point: Vec2,
    exclude: &[WidgetId],
) -> Option<WidgetInspectInfo> {
    fn visit(
        scene: &UiScene,
        widget: &dyn Widget,
        translation: Vec2,
        point: Vec2,
        exclude: &[WidgetId],
        ancestors: &mut Vec<String>,
    ) -> Option<WidgetInspectInfo> {
        let id = widget.id();
        if exclude.contains(&id) {
            return None;
        }
        let policy = widget.widget_policy();
        if !policy.visibility.is_visible() {
            return None;
        }
        let world_bounds = translated_rect(widget.bounds(), translation);
        let inside_self = rect_contains(world_bounds, point);

        let child_translation = translation + widget.children_translation();

        // 覆盖式遍历子节点，保留最后一个（后绘制、更靠上层）命中的控件或浮层。
        ancestors.push(selector_for_widget(scene, widget));
        let mut child_hit = None;
        widget.visit_children(&mut |child| {
            if let Some(hit) = visit(scene, child, child_translation, point, exclude, ancestors) {
                child_hit = Some(hit);
            }
        });
        ancestors.pop();

        if child_hit.is_some() {
            return child_hit;
        }
        inside_self.then(|| snapshot_widget(scene, widget, translation, ancestors))
    }

    let mut ancestors = Vec::new();
    visit(scene, scene.root(), Vec2::ZERO, point, exclude, &mut ancestors)
}

/// 按 `WidgetId` 读取实时控件诊断快照（尺寸/状态变化后可刷新抽屉）。
pub fn inspect_widget_by_id(scene: &UiScene, target: WidgetId) -> Option<WidgetInspectInfo> {
    fn visit(
        scene: &UiScene,
        widget: &dyn Widget,
        translation: Vec2,
        target: WidgetId,
        ancestors: &mut Vec<String>,
    ) -> Option<WidgetInspectInfo> {
        if widget.id() == target {
            return Some(snapshot_widget(scene, widget, translation, ancestors));
        }
        let child_translation = translation + widget.children_translation();
        let mut found = None;
        ancestors.push(selector_for_widget(scene, widget));
        widget.visit_children(&mut |child| {
            if found.is_none() {
                found = visit(scene, child, child_translation, target, ancestors);
            }
        });
        ancestors.pop();
        found
    }

    let mut ancestors = Vec::new();
    visit(scene, scene.root(), Vec2::ZERO, target, &mut ancestors)
}

/// 生成包含 DevTools 高亮框与尺寸胶囊标签的独立叠加网格，并合并到现有 `overlay_mesh` 中。
pub fn compose_inspect_overlay(
    existing_overlay: Option<SharedUiMesh>,
    font: &SharedFontAtlas,
    viewport: Vec2,
    target: &WidgetInspectInfo,
    is_picking: bool,
) -> SharedUiMesh {
    let overlay = build_inspect_overlay_mesh(font, viewport, target, is_picking);
    if let Some(prev) = existing_overlay {
        let mut merged = (*prev).clone();
        merged.append(&overlay);
        Arc::new(merged)
    } else {
        overlay
    }
}

fn build_inspect_overlay_mesh(
    font: &SharedFontAtlas,
    viewport: Vec2,
    target: &WidgetInspectInfo,
    is_picking: bool,
) -> SharedUiMesh {
    let mut font_atlas = font.borrow_mut();
    let mut renderer = Renderer::new(&mut font_atlas, None);
    let rect = target.bounds;
    if rect.width() > 0.0 && rect.height() > 0.0 {
        let fill = if is_picking {
            Color32::from_rgba_unmultiplied(0x3b, 0x82, 0xf6, 46)
        } else {
            Color32::from_rgba_unmultiplied(0x3b, 0x82, 0xf6, 26)
        };
        let stroke = if is_picking {
            Color32::from_rgba_unmultiplied(0x3b, 0x82, 0xf6, 235)
        } else {
            Color32::from_rgba_unmultiplied(0x60, 0xa5, 0xfa, 210)
        };
        renderer.draw_rounded_rect_aa(
            rect,
            CornerRadii::same(2.0),
            Some(fill),
            Some(StrokeStyle::new(stroke, 1.5)),
        );

        // 顶部/底部胶囊标签（优先放上方，避免顶出视口）
        let label = target.badge_label();
        let font_size = 11.5;
        let layout = renderer.layout_text(&label, font_size, Vec2::ZERO, None);
        let pad_x = 7.0;
        let pad_y = 3.0;
        let pill_w = layout.bounds.width() + pad_x * 2.0;
        let pill_h = layout.bounds.height().max(font_size) + pad_y * 2.0;
        let margin = 4.0;
        let pill_x = rect
            .min
            .x
            .clamp(margin, (viewport.x - pill_w - margin).max(margin));
        let pill_y = if rect.min.y - pill_h - margin >= 2.0 {
            rect.min.y - pill_h - margin
        } else if rect.max.y + pill_h + margin <= viewport.y {
            rect.max.y + margin
        } else {
            (rect.min.y + margin).clamp(margin, (viewport.y - pill_h - margin).max(margin))
        };
        let pill_rect = Rect::from_min_max(
            Vec2::new(pill_x, pill_y),
            Vec2::new(pill_x + pill_w, pill_y + pill_h),
        );
        renderer.draw_rounded_rect_aa(
            pill_rect,
            CornerRadii::same(4.0),
            Some(Color32::from_rgba_unmultiplied(0x0f, 0x17, 0x2a, 238)),
            Some(StrokeStyle::new(stroke, 1.0)),
        );
        let text_origin = Vec2::new(
            pill_x + pad_x - layout.bounds.min.x,
            pill_y + (pill_h - layout.bounds.height()) * 0.5 - layout.bounds.min.y,
        );
        let _ = renderer.draw_text(
            text_origin,
            &label,
            Color32::from_rgb(0xf8, 0xfa, 0xfc),
            font_size,
            None,
        );
    }
    renderer.into_mesh().into()
}
