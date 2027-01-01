//! 挂载到 Workbench 共用 UiScene 的稳定动态属性行。
//!
//! 挂载/重排/事件路由核心与属性面板共用 `eui::KeyedRowPanel`，
//! 本类型只做模板行适配，不再维护第二套 reconcile。
use eui::{
    BuildOutput, DeclarativeError, KeyedRow, KeyedRowPanel, UiAction, UiActionKind, UiScene,
    WidgetId,
};

use crate::TemplateInstance;

// 模板行与 Inspector 使用同一种身份，多选目标的排序和去重由 RowKey 统一处理。
pub use crate::inspector::RowKey as FieldRowKey;

/// 管理一个专用 VBox 中模板行的挂载元数据及顺序。
/// 重排直接移动保留控件，未变化字段继续保留焦点、光标和输入法状态。
pub struct KeyedFieldRows<T: Ord + Clone> {
    panel: KeyedRowPanel<FieldRowKey<T>, TemplateInstance>,
}

impl<T: Ord + Clone> KeyedFieldRows<T> {
    pub fn new(container: WidgetId) -> Self {
        Self {
            panel: KeyedRowPanel::with_stretch(container, false),
        }
    }

    /// 让字段行填满专用 VBox 的宽度，使行内编辑器随 Workbench 面板缩放。
    pub fn new_stretched(container: WidgetId) -> Self {
        Self {
            panel: KeyedRowPanel::with_stretch(container, true),
        }
    }

    pub fn row(&mut self, key: &FieldRowKey<T>) -> Option<&mut TemplateInstance> {
        self.panel.row(key)
    }

    pub fn outputs_mut(&mut self) -> Vec<&mut BuildOutput> {
        self.panel
            .rows_mut()
            .map(TemplateInstance::output_mut)
            .collect()
    }

    pub fn owner_for_widget(&self, source: WidgetId) -> Option<&FieldRowKey<T>> {
        self.panel.owner_for_widget(source)
    }

    pub fn command_for(&self, action: &UiAction) -> Option<(&FieldRowKey<T>, &str)> {
        if action.kind != UiActionKind::Activated {
            return None;
        }
        let owner = self.owner_for_widget(action.source)?;
        // command_for 需要模板的不可变借用；经 panel 的只读行访问取得。
        let command = self.panel.row_ref(owner)?.command_for(action.source)?;
        Some((owner, command))
    }

    /// 修改活动树前先构建所有缺失行。
    /// 调用方仅在字段集合、顺序或编辑器种类变化时调用此协调入口。
    pub fn reconcile(
        &mut self,
        scene: &mut UiScene,
        desired: &[FieldRowKey<T>],
        mut build: impl FnMut(&FieldRowKey<T>) -> Result<TemplateInstance, DeclarativeError>,
    ) -> Result<bool, DeclarativeError> {
        self.panel.reconcile(scene, desired, |key| {
            let mut template = build(key)?;
            let sources = template
                .output()
                .source_widgets()
                .values()
                .copied()
                .collect();
            Ok(KeyedRow::new(template.take_root(), sources, template))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ParsedTemplate;
    use eui::{TextInput, Theme, UiInput, VBox, Widget, WidgetFactoryRegistry};
    use math::Vec2;

    #[test]
    fn reordered_and_removed_rows_keep_edit_state_and_reject_stale_actions() {
        let mut root = VBox::new();
        let container = VBox::new();
        let container_id = container.id();
        root.add_child(Box::new(container));
        let mut scene = UiScene::new(root);
        let size = Vec2::new(400., 300.);
        scene.update(size, UiInput::default());

        let parsed = ParsedTemplate::parse(
            "test",
            "field",
            1,
            r#"<VBox id="row"><TextInput id="value" text="hello" bind="field.value"/><Button id="apply" text="Apply" on-click="apply-field"/></VBox>"#,
            "",
        )
        .unwrap();
        let factories = WidgetFactoryRegistry::new();
        let view = WidgetId::new_v4();
        let a = FieldRowKey::new(view, ["a".to_owned()], "title", "text");
        let b = FieldRowKey::new(view, ["b".to_owned()], "title", "text");
        let c = FieldRowKey::new(view, ["c".to_owned()], "title", "text");
        assert_eq!(
            FieldRowKey::new(view, ["b", "a", "a"], "mixed", "number"),
            FieldRowKey::new(view, ["a", "b"], "mixed", "number")
        );
        let mut rows = KeyedFieldRows::new(container_id);
        let build = |_: &FieldRowKey<String>| parsed.instantiate(&factories, &Theme::default());
        assert!(
            rows.reconcile(&mut scene, &[a.clone(), b.clone()], build)
                .unwrap()
        );
        let editor = rows.row(&a).unwrap().id("value").unwrap();
        let action = rows.row(&a).unwrap().id("apply").unwrap();
        scene.update(size, UiInput::default());
        scene.with_widget_mut_preserving_structure(editor, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<TextInput>()
                .unwrap()
                .set_cursor(2);
        });
        scene.request_focus(editor);
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(editor));

        assert!(
            rows.reconcile(&mut scene, &[b.clone(), a.clone()], |key| {
                panic!("unchanged key unexpectedly rebuilt: {key:?}")
            })
            .unwrap()
        );
        scene.update(size, UiInput::default());
        assert_eq!(scene.focused_widget(), Some(editor));
        assert_eq!(
            scene.with_widget(editor, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .cursor()
            }),
            Some(2)
        );
        assert!(
            !rows
                .reconcile(&mut scene, &[b.clone(), a.clone()], |_| {
                    panic!("same rows unexpectedly rebuilt")
                })
                .unwrap()
        );
        assert_eq!(
            rows.command_for(&UiAction::new(action, UiActionKind::Activated))
                .map(|(owner, command)| (owner.clone(), command)),
            Some((a.clone(), "apply-field"))
        );
        assert!(
            rows.reconcile(&mut scene, &[b.clone(), c.clone()], |_| {
                parsed.instantiate(&factories, &Theme::default())
            })
            .unwrap()
        );
        scene.update(size, UiInput::default());
        assert!(scene.with_widget(editor, |_| ()).is_none());
        assert_ne!(scene.focused_widget(), Some(editor));
        assert!(rows.owner_for_widget(editor).is_none());
        assert!(
            rows.command_for(&UiAction::new(action, UiActionKind::Activated))
                .is_none()
        );
        let new_action = rows.row(&c).unwrap().id("apply").unwrap();
        assert_ne!(action, new_action);
        assert_eq!(
            rows.command_for(&UiAction::new(new_action, UiActionKind::Activated))
                .map(|(owner, _)| owner),
            Some(&c)
        );
        assert!(scene.duplicate_widget_ids().next().is_none());
    }

    #[test]
    fn failed_new_template_preserves_existing_rows() {
        let container = VBox::new();
        let container_id = container.id();
        let mut scene = UiScene::new(container);
        let parsed = ParsedTemplate::parse("test", "row", 1, "<Label id=\"name\"/>", "").unwrap();
        let factories = WidgetFactoryRegistry::new();
        let view = WidgetId::new_v4();
        let a = FieldRowKey::new(view, ["a"], "name", "label");
        let b = FieldRowKey::new(view, ["b"], "name", "label");
        let mut rows = KeyedFieldRows::new(container_id);
        rows.reconcile(&mut scene, std::slice::from_ref(&a), |_| {
            parsed.instantiate(&factories, &Theme::default())
        })
        .unwrap();
        let original = rows.row(&a).unwrap().id("name").unwrap();
        assert!(
            rows.reconcile(&mut scene, &[a.clone(), b.clone()], |_| {
                Err(DeclarativeError::Build { tag: "test".into(), message: "deliberate field template failure".into() })
            })
            .is_err()
        );
        assert_eq!(rows.row(&a).unwrap().id("name"), Some(original));
        assert!(rows.row(&b).is_none());
        assert_eq!(
            scene.with_widget(container_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<VBox>()
                    .unwrap()
                    .children()
                    .len()
            }),
            Some(1)
        );
    }
}
