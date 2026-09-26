//! Declarative shell and fixed fields for the Scene Effect binding dialog.
//! Dynamic anchor and clip rows remain disposable frontend Draft presentation.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeError, Theme, Widget, WidgetFactoryRegistry, WidgetId, WidgetRef};
use math::Vec2;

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

pub struct EffectBindingNumberRow {
    pub root: WidgetRef,
    pub template: TemplateInstance,
    pub input: WidgetId,
}

pub struct EffectBindingChoiceRow {
    pub root: WidgetRef,
    pub template: TemplateInstance,
    pub select: WidgetId,
}

impl EffectBindingChoiceRow {
    pub fn template(
        theme: &Theme,
        label: &str,
        options: Vec<(String, String)>,
        index: Option<usize>,
    ) -> Result<TemplateInstance, DeclarativeError> {
        let factories = WidgetFactoryRegistry::new();
        let mut template =
            CHOICE_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
        let label_id =
            template
                .id("effect-choice-label")
                .ok_or_else(|| DeclarativeError::Build {
                    tag: "SceneEffectChoiceRow".into(),
                    message: "missing label".into(),
                })?;
        let select =
            template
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
                    select.style_mut().size = Vec2::new(555., 30.);
                    select.style_mut().popup_width = 570.;
                }))
                .unwrap()
        );
        Ok(template)
    }

    pub fn build(
        theme: &Theme,
        label: &str,
        options: Vec<(String, String)>,
        index: Option<usize>,
    ) -> Result<Self, DeclarativeError> {
        let mut template = Self::template(theme, label, options, index)?;
        let select = template.id("effect-choice-select").unwrap();
        Ok(Self {
            root: template.take_root(),
            template,
            select,
        })
    }
}

impl EffectBindingNumberRow {
    pub fn template(
        theme: &Theme,
        label: &str,
        value: &str,
    ) -> Result<TemplateInstance, DeclarativeError> {
        let factories = WidgetFactoryRegistry::new();
        let mut template =
            NUMBER_ROW_TEMPLATE.with(|parsed| parsed.instantiate(&factories, theme))?;
        let label_id =
            template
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
                    input.style_mut().min_size = Vec2::new(210., 28.);
                }))
                .unwrap()
        );
        Ok(template)
    }

    pub fn build(theme: &Theme, label: &str, value: &str) -> Result<Self, DeclarativeError> {
        let mut template = Self::template(theme, label, value)?;
        let input = template.id("effect-number-input").unwrap();
        Ok(Self {
            root: template.take_root(),
            template,
            input,
        })
    }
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
        let row = EffectBindingNumberRow::build(&Theme::dark(), "偏移 X", "4").unwrap();
        assert!(row.input != row.root.id());
        let choice = EffectBindingChoiceRow::build(
            &Theme::dark(),
            "锚点",
            vec![("0".into(), "Entity".into())],
            Some(0),
        )
        .unwrap();
        assert!(choice.select != choice.root.id());
    }
}
