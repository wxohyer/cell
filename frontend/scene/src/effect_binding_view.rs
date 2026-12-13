//! Scene 特效绑定对话框的声明式外壳与固定字段。
//! 动态锚点和 Clip 行仍是前端可丢弃的草稿展示。
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeError, Theme, Widget, WidgetFactoryRegistry, WidgetId, WidgetRef};

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding", 1,
        include_str!("../ui/effect_binding.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect binding template");
    static FORM_EDIT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding-form-edit", 1,
        include_str!("../ui/effect_binding_form_edit.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect edit form template");
    static FORM_EMPTY_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding-form-empty", 1,
        include_str!("../ui/effect_binding_form_empty.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect empty form template");
    static NUMBER_ROW_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding-number-row", 1,
        include_str!("../ui/effect_binding_number_row.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect number row template");
    static CHOICE_ROW_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding-choice-row", 1,
        include_str!("../ui/effect_binding_choice_row.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect choice row template");
    static TEXT_ROW_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding-text-row", 1,
        include_str!("../ui/effect_binding_text_row.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect text row template");
}

fn visit_id(
    widget: &mut dyn Widget,
    id: WidgetId,
    action: &mut dyn FnMut(&mut dyn Widget),
) -> bool {
    if widget.id() == id {
        action(widget);
        return true;
    }
    let mut found = false;
    widget.visit_all_children_mut(&mut |child| {
        if !found {
            found = visit_id(child, id, action);
        }
    });
    found
}

pub fn effect_choice_row(
    theme: &Theme,
    label: &str,
    options: Vec<(String, String)>,
    index: Option<usize>,
) -> Result<TemplateInstance, DeclarativeError> {
    let factories = WidgetFactoryRegistry::new();
    let mut template = CHOICE_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
    let label_id = template
        .id("effect-choice-label")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "SceneEffectChoiceRow".into(),
            message: "missing label".into(),
        })?;
    let select = template
        .id("effect-choice-select")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "SceneEffectChoiceRow".into(),
            message: "missing select".into(),
        })?;
    assert!(
        template
            .with_unmounted_root_mut(|root| visit_id(root, label_id, &mut |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(label);
            }))
            .unwrap()
    );
    assert!(
        template
            .with_unmounted_root_mut(|root| visit_id(root, select, &mut |widget| {
                let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                select.set_option_items(
                    options
                        .clone()
                        .into_iter()
                        .map(|(key, text)| eui::SelectOption::new(key, text))
                        .collect(),
                );
                select.set_value(index.map(|index| index.to_string()).as_deref());
                select.set_show_search(true);
            }))
            .unwrap()
    );
    Ok(template)
}

pub fn effect_number_row(
    theme: &Theme,
    label: &str,
    value: &str,
) -> Result<TemplateInstance, DeclarativeError> {
    let factories = WidgetFactoryRegistry::new();
    let mut template = NUMBER_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
    let label_id = template
        .id("effect-number-label")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "SceneEffectNumberRow".into(),
            message: "missing label".into(),
        })?;
    let input = template
        .id("effect-number-input")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "SceneEffectNumberRow".into(),
            message: "missing input".into(),
        })?;
    assert!(
        template
            .with_unmounted_root_mut(|root| visit_id(root, label_id, &mut |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(label);
            }))
            .unwrap()
    );
    assert!(
        template
            .with_unmounted_root_mut(|root| visit_id(root, input, &mut |widget| {
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::TextInput>()
                    .unwrap();
                input.set_text(value);
            }))
            .unwrap()
    );
    Ok(template)
}

pub fn effect_text_row(theme: &Theme, value: &str) -> Result<TemplateInstance, DeclarativeError> {
    let factories = WidgetFactoryRegistry::new();
    let mut template = TEXT_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
    let id = template
        .id("effect-text-label")
        .ok_or_else(|| DeclarativeError::Build {
            tag: "SceneEffectTextRow".into(),
            message: "missing label".into(),
        })?;
    assert!(
        template
            .with_unmounted_root_mut(|root| visit_id(root, id, &mut |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Label>()
                    .unwrap()
                    .set_text(value);
            }))
            .unwrap()
    );
    Ok(template)
}

/// 特效绑定模态窗口的根、模板和固定控件句柄，供对话框状态机挂载。
pub struct EffectBindingShell {
    pub root: WidgetRef,
    pub template: TemplateInstance,
    pub fields: WidgetId,
    pub title: WidgetId,
    pub status: WidgetId,
    pub confirm: WidgetId,
    pub cancel: WidgetId,
}

impl EffectBindingShell {
    pub fn build(theme: &Theme) -> Result<Self, DeclarativeError> {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)?;
        let mut template = TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
        let id = |name: &str| {
            template.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneEffectBinding".into(),
                message: format!("missing field '{name}'"),
            })
        };
        let fields = id("effect-binding-fields")?;
        let title = id("effect-binding-title")?;
        let status = id("effect-binding-status")?;
        let confirm = id("effect-binding-confirm")?;
        let cancel = id("effect-binding-cancel")?;
        debug_assert_eq!(
            template.command_for(confirm),
            Some("effect-binding-confirm")
        );
        debug_assert_eq!(template.command_for(cancel), Some("effect-binding-cancel"));
        Ok(Self {
            root: template.take_root(),
            template,
            fields,
            title,
            status,
            confirm,
            cancel,
        })
    }
}

/// 当前组件/资源绑定表单的模板与字段句柄；随绑定目标切换而重建。
pub struct EffectBindingForm {
    pub root: WidgetRef,
    pub template: TemplateInstance,
    pub component: WidgetId,
    pub resource: WidgetId,
    pub enabled: Option<WidgetId>,
    pub numbers: Option<[WidgetId; 7]>,
    pub dynamic: Option<WidgetId>,
}

impl EffectBindingForm {
    pub fn build(theme: &Theme, editing: bool) -> Result<Self, DeclarativeError> {
        let factories = WidgetFactoryRegistry::new();
        let mut template = if editing {
            FORM_EDIT_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?
        } else {
            FORM_EMPTY_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?
        };
        let id = |name: &str| {
            template.id(name).ok_or_else(|| DeclarativeError::Build {
                tag: "SceneEffectBindingEditFields".into(),
                message: format!("missing field '{name}'"),
            })
        };
        let component = id("effect-binding-component")?;
        let resource = id("effect-binding-resource")?;
        let enabled = editing.then(|| id("effect-binding-enabled")).transpose()?;
        let numbers = editing
            .then(|| {
                Ok::<_, DeclarativeError>([
                    id("effect-binding-seed")?,
                    id("effect-binding-phase")?,
                    id("effect-binding-intensity")?,
                    id("effect-binding-tint-r")?,
                    id("effect-binding-tint-g")?,
                    id("effect-binding-tint-b")?,
                    id("effect-binding-tint-a")?,
                ])
            })
            .transpose()?;
        let dynamic = editing
            .then(|| id("effect-binding-dynamic-rows"))
            .transpose()?;
        Ok(Self {
            root: template.take_root(),
            template,
            component,
            resource,
            enabled,
            numbers,
            dynamic,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_rows_keep_form_dimensions_and_theme_colors() {
        for theme in [Theme::light(), Theme::dark()] {
            let mut number = effect_number_row(&theme, "偏移 X", "4").unwrap();
            let field = number.id("effect-number-input").unwrap();
            assert!(visit_id(number.take_root().as_mut(), field, &mut |w| {
                let input = w.as_any().downcast_ref::<eui::TextInput>().unwrap();
                assert_eq!(input.style().min_size, math::Vec2::new(210., 28.));
                assert_eq!(input.style().background, theme.palette.field);
            }));
            let mut choice = effect_choice_row(&theme, "锚点", vec![], None).unwrap();
            let field = choice.id("effect-choice-select").unwrap();
            assert!(visit_id(choice.take_root().as_mut(), field, &mut |w| {
                let select = w.as_any().downcast_ref::<eui::Select>().unwrap();
                assert_eq!(select.style().size, math::Vec2::new(555., 30.));
                assert_eq!(select.style().popup_width, 570.);
                assert_eq!(select.style().popup_background, theme.palette.elevated);
            }));
        }
    }

    #[test]
    fn two_dialog_shells_have_disjoint_controls_and_dynamic_slots() {
        let first = EffectBindingShell::build(&Theme::dark()).unwrap();
        let second = EffectBindingShell::build(&Theme::dark()).unwrap();
        for (left, right) in [
            (first.fields, second.fields),
            (first.confirm, second.confirm),
            (first.cancel, second.cancel),
        ] {
            assert_ne!(left, right);
        }
        let first_edit = EffectBindingForm::build(&Theme::dark(), true).unwrap();
        let second_edit = EffectBindingForm::build(&Theme::dark(), true).unwrap();
        assert_ne!(first_edit.enabled, second_edit.enabled);
        assert_ne!(first_edit.dynamic, second_edit.dynamic);
        let empty = EffectBindingForm::build(&Theme::dark(), false).unwrap();
        assert!(empty.enabled.is_none());
        assert!(empty.numbers.is_none());
        let mut row = effect_number_row(&Theme::dark(), "偏移 X", "4").unwrap();
        assert_ne!(row.id("effect-number-input").unwrap(), row.take_root().id());
        let mut choice = effect_choice_row(
            &Theme::dark(),
            "锚点",
            vec![("0".into(), "Entity".into())],
            Some(0),
        )
        .unwrap();
        assert_ne!(
            choice.id("effect-choice-select").unwrap(),
            choice.take_root().id()
        );
    }
}
