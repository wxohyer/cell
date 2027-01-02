//! 编辑器共用的双列属性行、属性页外壳和动态行挂载容器。

use eui::{
    DeclarativeError, HBox, SizeBox, UiScene, VBox, Widget, WidgetChildPolicy, WidgetDescriptor,
    WidgetExt, WidgetFactoryRegistry, WidgetId, WidgetRef, WidgetVisibility,
    layout::{Align, LinearSlot},
};
use math::Vec2;

/// 动态行挂载核心已下沉 eui 与前端字段行共用；此处保留属性面板命名。
pub use eui::{KeyedRow as InspectorRow, KeyedRowPanel as InspectorPanel};

/// 为工作台属性页和单独挂载的动态行生成同一套样式。领域样式排在后面，
/// 可补充轴前缀、弹窗等专用细节。结果为静态字符串，可直接用于编译期模块注册。
#[macro_export]
macro_rules! inspector_styles {
    ($($extra:expr),* $(,)?) => {
        concat!(r#"
.inspector-scroll { background: #00000000; border-color: none; border-width: 0; shadow: none; }
.inspector-title { padding: 10 12; font-size: 12; color: token(color.muted); }
.inspector-group {
  min-width: 0; header-height: 30; header-padding: 6 10; body-padding: 0;
  font-size: 12; arrow-size: 10; arrow-stroke-width: 1; arrow-gap: 8; corner-radius: 0; border-width: 0;
  background: #00000000; header-background: token(color.field);
  header-hover-background: token(color.elevated); body-background: #00000000; color: token(color.text);
}
.inspector-subgroup { header-height: 28; header-padding: 6 18; header-hover-background: token(color.surface); }
.inspector-label { font-size: 12; color: token(color.text); padding: 0; }
.inspector-text {
  min-height: 24; padding: 3 5; font-size: 12; border-width: 1; corner-radius: 2;
}
.inspector-number {
  height: 24; padding: 3 5; font-size: 12; border-width: 1; corner-radius: 2;
}
.inspector-choice { min-height: 24; font-size: 12; }
.inspector-checkbox { width: 18; height: 18; padding: 0; }
.inspector-note { font-size: 10; color: token(color.muted); padding: 0; }
.inspector-reset { font-size: 10; padding: 0; background: token(color.field); color: token(color.muted); border-color: token(color.border); corner-radius: 2; }
"#, $("\n", $extra),*)
    };
}

/// 供工作台合并各领域样式时只安装一次公共规则。
pub const BASE_STYLES: &str = inspector_styles!();

/// 用原生 EUI 节点生成属性页外壳。各领域提供分组，滚动、弹窗和输入共用宿主的控件树。
#[macro_export]
macro_rules! inspector_panel_xml {
    ($tab:literal, $title:literal, $id:literal, $style:literal, $empty:literal, $groups:expr $(,)?) => {
        $crate::inspector_panel_xml!(
            @header $tab, $title, $id, $style,
            concat!(
                "<Label id=\"", $id, "-inspector\" class=\"inspector-title ", $style,
                "-inspector-title\" text=\"", $empty, "\" slot-cross-align=\"stretch\"/>"
            ),
            $groups
        )
    };
    (@header $tab:literal, $title:literal, $id:literal, $style:literal, $header:expr, $groups:expr $(,)?) => {
        concat!(
            "<Tab key=\"",
            $tab,
            "\" title=\"",
            $title,
            "\">",
            "<ScrollView id=\"",
            $id,
            "-inspector-scroll\" class=\"inspector-scroll ",
            $style,
            "-inspector-scroll\" padding=\"0\" horizontal-scroll=\"false\">",
            "<VBox id=\"",
            $id,
            "-inspector-rows\" padding=\"0\" spacing=\"0\">",
            $header,
            $groups,
            "</VBox></ScrollView></Tab>"
        )
    };
}

fn error(message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: "InspectorRow".into(),
        message: message.into(),
    }
}

// 只穿透单子项的布局包装，将行名交给字段本身。复合控件内部按钮保留各自的无障碍名称。
fn bind_field(widget: &mut dyn eui::Widget, name: eui::semantics::FieldLabel) {
    if let Some(holder) = widget.as_any_mut().downcast_mut::<SizeBox>() {
        if let Some(field) = holder.child_mut() {
            bind_field(field.as_mut(), name);
        }
    } else if let Some(line) = widget.as_any_mut().downcast_mut::<HBox>() {
        if let [field] = line.children_mut() {
            bind_field(field.as_mut(), name);
        }
    } else if let Some(column) = widget.as_any_mut().downcast_mut::<VBox>() {
        if let [field] = column.children_mut() {
            bind_field(field.as_mut(), name);
        }
    } else {
        widget.set_field_label(name);
    }
}

/// 注册双列属性行。标签和编辑器均由声明式工厂构建，以保留主题和输入所引用的控件身份。
pub fn register_row_factory(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut descriptor = WidgetDescriptor::custom("InspectorRow");
    descriptor.child_policy = WidgetChildPolicy::Multiple;
    descriptor.properties = vec!["stacked".into(), "label-width".into()];
    registry.register_composite_descriptor(descriptor, |context, element, _style| {
        // 第三子项可选：行尾动作区（如重置钮），不参与字段标签绑定。
        let (label, editor, actions) = match element.children.as_slice() {
            [label, editor] => (label, editor, None),
            [label, editor, actions] => (label, editor, Some(actions)),
            _ => return Err(error("InspectorRow requires a label and an editor")),
        };
        let mut caption = SizeBox::new();
        let label_width = match element.attribute("label-width") {
            Some(source) => source
                .parse::<f32>()
                .ok()
                .filter(|width| width.is_finite() && *width >= 0.)
                .ok_or_else(|| error("InspectorRow label-width must be a non-negative number"))?,
            None => 74.,
        };
        caption.set_width(Some(label_width));
        caption.set_padding(Vec2::ZERO);
        let mut label = context.build_widget(label)?;
        let mut field = context.build_widget(editor)?;
        let actions = actions.map(|actions| context.build_widget(actions)).transpose()?;
        // 标签的悬停提示保留原标签与编辑字段之间的无障碍关联。
        let caption_label = if label.as_any().is::<eui::Tooltip>() {
            label
                .as_any_mut()
                .downcast_mut::<eui::Tooltip>()
                .unwrap()
                .child_mut()
        } else {
            label.as_mut()
        };
        if let Some(label) = caption_label.as_any_mut().downcast_mut::<eui::Label>() {
            let name = label.field_label();
            if editor.tag == "AxisTripleField" {
                // AxisTripleField 总是按 X、Y、Z 输出。外置轴名与编辑器同排，内置轴名使用编辑器前缀。
                if let Some(axes) = field.as_any_mut().downcast_mut::<HBox>() {
                    for (axis, part) in ["X", "Y", "Z"].into_iter().zip(axes.children_mut()) {
                        if let Some(pair) = part.as_any_mut().downcast_mut::<HBox>()
                            && let [_, editor] = pair.children_mut()
                        {
                            bind_field(editor.as_mut(), name.clone().with_component(axis));
                        } else {
                            bind_field(part.as_mut(), name.clone().with_component(axis));
                        }
                    }
                }
            } else {
                bind_field(field.as_mut(), name);
            }
        }
        if element.attribute("stacked") == Some("true") {
            let mut column = VBox::new();
            column.set_padding(Vec2::new(12., 4.));
            column.set_spacing(5.);
            column.add_child(label);
            let field = match actions {
                Some(actions) => {
                    let mut line = HBox::new();
                    line.set_padding(Vec2::ZERO);
                    line.set_spacing(4.);
                    line.add_child_with_slot(
                        field,
                        LinearSlot {
                            grow: 1.,
                            cross_align: Align::Stretch,
                            ..Default::default()
                        },
                    )
                    .map_err(|cause| error(cause.to_string()))?;
                    line.add_child_with_slot(
                        actions,
                        LinearSlot {
                            cross_align: Align::Center,
                            ..Default::default()
                        },
                    )
                    .map_err(|cause| error(cause.to_string()))?;
                    Box::new(line) as WidgetRef
                }
                None => field,
            };
            column
                .add_child_with_slot(
                    field,
                    LinearSlot {
                        cross_align: Align::Stretch,
                        ..Default::default()
                    },
                )
                .map_err(|cause| error(cause.to_string()))?;
            return Ok(Box::new(column));
        }
        caption.set_child(label);
        let mut line = HBox::new();
        line.set_padding(Vec2::new(12., 3.));
        line.set_spacing(6.);
        line.add_child_with_slot(
            Box::new(caption),
            LinearSlot {
                cross_align: Align::Center,
                ..Default::default()
            },
        )
        .map_err(|cause| error(cause.to_string()))?;
        line.add_child_with_slot(
            field,
            LinearSlot {
                grow: 1.,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .map_err(|cause| error(cause.to_string()))?;
        if let Some(actions) = actions {
            line.add_child_with_slot(
                actions,
                LinearSlot {
                    cross_align: Align::Center,
                    ..Default::default()
                },
            )
            .map_err(|cause| error(cause.to_string()))?;
        }
        let mut row = SizeBox::new().with_child(line);
        row.set_height(Some(32.));
        row.set_padding(Vec2::ZERO);
        Ok(Box::new(row))
    })?;
    registry.register_layout_descriptor(
        "InspectorRow",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )
}

/// 命令式构建属性行的共享骨架：粒子等非声明式检查器与声明式
/// `InspectorRow` 同一视觉规范（标签宽 74、行高 32、内边距 12/3），
/// 不再各手抄一份。返回行根控件，调用方挂入自己的 VBox。
pub const INSPECTOR_LABEL_WIDTH: f32 = 74.;
pub const INSPECTOR_ROW_HEIGHT: f32 = 32.;

pub fn inspector_title_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|theme, s| {
        s.font_size = 12.;
        s.text_color = theme.palette.muted;
        s.padding = Vec2::ZERO;
    });
    label
}

pub fn inspector_note_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|theme, s| {
        s.font_size = 10.;
        s.text_color = theme.palette.muted;
        s.padding = Vec2::ZERO;
    });
    label
}

pub fn inspector_row_label(text: &str) -> eui::Label {
    let mut label = eui::Label::new(text);
    label.set_theme_style(|_, s| {
        s.font_size = 12.;
        s.padding = Vec2::ZERO;
    });
    label
}

/// 与 `.inspector-group` 样式一致的命令式分组折叠。
pub fn inspector_collapse() -> eui::Collapse {
    let mut collapse = eui::Collapse::new();
    collapse.set_bordered(false);
    collapse.set_theme_style(|theme, s| {
        s.min_width = 0.;
        s.header_height = 30.;
        s.header_padding = Vec2::new(10., 6.);
        s.body_padding = Vec2::ZERO;
        s.font_size = 12.;
        s.arrow_size = 10.;
        s.arrow_stroke_width = 1.;
        s.arrow_gap = 8.;
        s.corner_radii = math::CornerRadii::same(0.);
        s.border_width = 0.;
        s.background = math::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        s.header_background = theme.palette.field;
        s.header_hover_background = theme.palette.elevated;
        s.body_background = math::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        s.text_color = theme.palette.text;
    });
    collapse
}

/// 双列属性行（标签 + 编辑器），与声明式 `InspectorRow` 同布局。
pub fn inspector_row(caption_text: &str, editor: WidgetRef) -> WidgetRef {
    let mut caption = SizeBox::new();
    caption.set_width(Some(INSPECTOR_LABEL_WIDTH));
    caption.set_padding(Vec2::ZERO);
    caption.set_child(Box::new(inspector_row_label(caption_text)));
    let mut line = HBox::new();
    line.set_padding(Vec2::new(12., 3.));
    line.set_spacing(6.);
    line.add_child_with_slot(
        Box::new(caption),
        LinearSlot {
            cross_align: Align::Center,
            ..Default::default()
        },
    )
    .expect("caption slot");
    line.add_child_with_slot(
        editor,
        LinearSlot {
            grow: 1.,
            cross_align: Align::Stretch,
            ..Default::default()
        },
    )
    .expect("editor slot");
    let mut row = SizeBox::new().with_child(line);
    row.set_height(Some(INSPECTOR_ROW_HEIGHT));
    row.set_padding(Vec2::ZERO);
    Box::new(row)
}

/// 共享补丁助手：先只读比较，值未变不写，避免无谓重绘。各领域检查器
/// （场景/粒子/UI）共用，不再各复制一份 show/checked/select。
pub fn patch_widget<W: Widget + 'static>(
    scene: &mut UiScene,
    id: WidgetId,
    needed: impl FnOnce(&W) -> bool,
    apply: impl FnOnce(&mut W),
) -> Option<bool> {
    if scene.with_widget(id, |widget| {
        widget.as_any().downcast_ref::<W>().is_some_and(needed)
    }) != Some(true)
    {
        return None;
    }
    scene.with_widget_mut_preserving_structure(id, |widget| {
        let widget = widget.as_any_mut().downcast_mut::<W>().unwrap();
        apply(widget);
        widget.invalidation().needs_layout()
    })
}

pub fn set_visible(scene: &mut UiScene, id: WidgetId, visible: bool) {
    let visibility = if visible {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    };
    patch_widget::<eui::Visibility>(
        scene,
        id,
        |widget| widget.visibility() != visibility,
        |widget| widget.set_visibility(visibility),
    );
}

pub fn set_button_enabled(scene: &mut UiScene, id: WidgetId, enabled: bool) {
    patch_widget::<eui::Button>(
        scene,
        id,
        |button| button.is_enabled() != enabled,
        |button| button.set_enabled(enabled),
    );
}

pub fn set_checked(scene: &mut UiScene, id: WidgetId, value: bool, enabled: bool) {
    patch_widget::<eui::Checkbox>(
        scene,
        id,
        |checkbox| checkbox.is_checked() != value || checkbox.is_enabled() != enabled,
        |checkbox| {
            checkbox.set_checked(value);
            checkbox.set_enabled(enabled);
        },
    );
}

/// 数值行同步：启用态与值（保留草稿/有错误时不覆盖）一次补丁。
pub fn set_number(
    scene: &mut UiScene,
    id: WidgetId,
    value: Option<f64>,
    enabled: bool,
    preserve_draft: bool,
) {
    patch_widget::<eui::InputNumber>(
        scene,
        id,
        |input| {
            input.is_enabled() != enabled
                || (!preserve_draft
                    && input.error().is_none()
                    && value.is_some_and(|value| input.value() != value))
        },
        |input| {
            input.set_enabled(enabled);
            if !preserve_draft
                && input.error().is_none()
                && let Some(value) = value
            {
                input.set_value(value);
            }
        },
    );
}

/// 取消一组数值控件的未确认草稿并退休编辑会话。
pub fn cancel_number_drafts(scene: &mut UiScene, ids: impl IntoIterator<Item = WidgetId>) {
    for id in ids {
        patch_widget::<eui::InputNumber>(
            scene,
            id,
            |input| input.has_unconfirmed_edit() || input.error().is_some(),
            |input| {
                input.cancel_edit();
                input.clear_error();
            },
        );
        scene.retire_widget_edit_session(id, true);
    }
}

pub fn has_unconfirmed_number_draft(scene: &UiScene, ids: impl IntoIterator<Item = WidgetId>) -> bool {
    ids.into_iter().any(|id| {
        scene
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .is_some_and(eui::InputNumber::has_unconfirmed_edit)
            })
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::UiScene;
    use eui::{Label, StyleSheet, TextInput, UiDocument, Widget};

    #[test]
    fn panel_shell_uses_native_scroll_and_keeps_section_ids() {
        let shell = inspector_panel_xml!(
            "sample",
            "Sample",
            "sample",
            "sample",
            "Select",
            "<VBox id=\"fields\"/>"
        );
        let document = UiDocument::parse(&format!("<TabView>{shell}</TabView>")).unwrap();
        let mut result = document
            .build(&StyleSheet::default(), &WidgetFactoryRegistry::new())
            .unwrap();
        let scroll = result.id("sample-inspector-scroll").unwrap();
        let fields = result.id("fields").unwrap();
        let scene = UiScene::from_boxed(result.take_root());
        assert!(
            scene
                .with_widget(scroll, |w| w.as_any().is::<eui::widgets::ScrollView>())
                .unwrap()
        );
        assert!(
            scene
                .with_widget(fields, |w| w.as_any().is::<VBox>())
                .unwrap()
        );
    }

    #[test]
    fn standard_layout_preserves_declarative_child_identities() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(r#"<InspectorRow><Label id="caption" text="X"/><TextInput id="editor"/></InspectorRow>"#).unwrap();
        let mut result = document.build(&StyleSheet::default(), &registry).unwrap();
        let editor = result.id("editor").unwrap();
        let root = result.take_root();
        let scene = UiScene::from_boxed(root);
        assert!(
            scene
                .with_widget(editor, |w| w.as_any().is::<TextInput>())
                .unwrap()
        );
    }

    #[test]
    fn field_names_follow_the_mounted_caption_in_full_and_bounded_trees() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(r#"<VBox>
          <InspectorRow><Label id="caption"/><SizeBox><InputNumber id="number" value="3"/></SizeBox></InspectorRow>
          <InspectorRow><Label text="模式"/><Select id="choice"><Option value="a" label="A"/></Select></InspectorRow>
          <InspectorRow><Label text="启用"/><HBox><Checkbox id="check"/></HBox></InspectorRow>
          <InspectorRow><Label text="选项"/><Checkbox id="named" text="使用阴影"/></InspectorRow>
          </VBox>"#).unwrap();
        let mut out = document.build(&StyleSheet::default(), &registry).unwrap();
        let [caption, number, choice, check, named] =
            ["caption", "number", "choice", "check", "named"].map(|s| out.id(s).unwrap());
        let mut scene = UiScene::from_boxed(out.take_root());
        scene.update(Vec2::new(400., 320.), Default::default());
        scene.request_focus(number);
        scene.update(Vec2::new(400., 320.), Default::default());
        for text in ["金属度", "粗糙度"] {
            scene.with_widget_mut_preserving_structure(caption, |w| {
                w.as_any_mut()
                    .downcast_mut::<Label>()
                    .unwrap()
                    .set_text(text)
            });
            let tree = scene.semantics_tree().unwrap();
            for (id, name) in [
                (number, text),
                (choice, "模式"),
                (check, "启用"),
                (named, "使用阴影"),
            ] {
                let node = tree.find(id).unwrap();
                assert_eq!(node.semantics.label.as_deref(), Some(name));
                let snap = scene
                    .semantics_subtree_bounded(id, Default::default())
                    .unwrap();
                assert_eq!(snap.nodes[0].semantics.label, node.semantics.label);
                assert_eq!(snap.nodes[0].owner, id);
            }
            assert_eq!(
                tree.find(number).unwrap().semantics.value.as_deref(),
                Some("3")
            );
            assert_eq!(scene.focused_widget(), Some(number));
            assert_eq!(
                scene
                    .semantics_subtree_bounded(
                        number,
                        eui::SemanticsLimits {
                            string_bytes: text.len() - 1,
                            ..Default::default()
                        }
                    )
                    .unwrap_err(),
                eui::SemanticsSnapshotError::BudgetExceeded
            );
        }
    }

    #[test]
    fn labelled_axis_editors_expose_the_field_and_their_own_component() {
        let mut registry = WidgetFactoryRegistry::new();
        crate::register_declarative_factories(&mut registry).unwrap();
        for mode in ["inside", "outside"] {
            let stacked = mode == "inside";
            let xml = format!(
                r#"<InspectorRow stacked="{stacked}"><Tooltip title="位置说明"><Label text="位置"/></Tooltip><AxisTripleField labels="{mode}">
                <Z><InputNumber id="z"/></Z><X><InputNumber id="x"/></X><Y><InputNumber id="y"/></Y>
            </AxisTripleField></InspectorRow>"#
            );
            let mut out = UiDocument::parse(&xml)
                .unwrap()
                .build(&StyleSheet::default(), &registry)
                .unwrap();
            let ids = ["x", "y", "z"].map(|s| out.id(s).unwrap());
            let mut scene = UiScene::from_boxed(out.take_root());
            let width = if stacked { 246. } else { 380. };
            scene.update(Vec2::new(width, 160.), Default::default());
            if stacked {
                let bounds = ids.map(|id| scene.with_widget(id, |widget| widget.bounds()).unwrap());
                assert_eq!(bounds[0].min.y, bounds[1].min.y);
                assert_eq!(bounds[1].min.y, bounds[2].min.y);
                assert!(bounds[0].max.x <= bounds[1].min.x);
                assert!(bounds[1].max.x <= bounds[2].min.x);
                assert!(bounds[2].max.x <= width, "{bounds:?}");
            }
            for (id, label) in ids.into_iter().zip(["位置 X", "位置 Y", "位置 Z"]) {
                let snap = scene
                    .semantics_subtree_bounded(id, Default::default())
                    .unwrap();
                assert_eq!(snap.nodes[0].semantics.label.as_deref(), Some(label));
                assert_eq!(
                    scene
                        .semantics_subtree_bounded(
                            id,
                            eui::SemanticsLimits {
                                string_bytes: label.len() - 1,
                                ..Default::default()
                            }
                        )
                        .unwrap_err(),
                    eui::SemanticsSnapshotError::BudgetExceeded
                );
            }
        }
    }

    #[test]
    fn intrinsic_select_editor_is_mounted_in_the_value_column_and_receives_input() {
        let mut registry = WidgetFactoryRegistry::new();
        register_row_factory(&mut registry).unwrap();
        let document = UiDocument::parse(
            r#"<InspectorRow><Label text="Mode"/><Select id="mode"><Option value="a" label="A"/></Select></InspectorRow>"#,
        ).unwrap();
        let mut out = document.build(&StyleSheet::default(), &registry).unwrap();
        let id = out.id("mode").unwrap();
        let mut scene = UiScene::from_boxed(out.take_root());
        let viewport = Vec2::new(340., 200.);
        scene.update(viewport, Default::default());
        let bounds = scene.with_widget(id, |w| w.bounds()).unwrap();
        let pointer = (bounds.min + bounds.max) * 0.5;
        assert!(bounds.min.x >= 80. && bounds.width() > 20. && bounds.height() > 0.);
        scene.update(
            viewport,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: pointer,
                    pressed: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        scene.update(
            viewport,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: pointer,
                    released: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<eui::Select>()
                .unwrap()
                .is_open()),
            Some(true)
        );
    }

    #[test]
    fn structural_failures_keep_previous_view_and_remove_only_retired_routes() {
        let group = VBox::new();
        let mut panel = InspectorPanel::new(group.id());
        let mut scene = UiScene::new(group);
        let build = |name: &&str| {
            let text = Label::new(*name);
            let id = text.id();
            Ok(InspectorRow::new(Box::new(text), vec![], id))
        };
        panel.reconcile(&mut scene, &["name", "X"], build).unwrap();
        let x = *panel.row(&"X").unwrap();
        let title = *panel.row(&"name").unwrap();
        assert_eq!(panel.owner_for_widget(title), Some(&"name"));
        assert!(
            panel
                .reconcile(&mut scene, &["X", "broken"], |_| Err(error("bad row")))
                .is_err()
        );
        assert_eq!(panel.owner_for_widget(title), Some(&"name"));
        panel
            .reconcile(&mut scene, &["X", "name"], |_| {
                panic!("kept rows must not be built")
            })
            .unwrap();
        assert_eq!(panel.row(&"X").copied(), Some(x));
        panel.reconcile(&mut scene, &["X"], build).unwrap();
        assert!(scene.with_widget(title, |_| ()).is_none());
        assert_eq!(panel.owner_for_widget(title), None);
        assert_eq!(panel.owner_for_widget(x), Some(&"X"));
    }
}
