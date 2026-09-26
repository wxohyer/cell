//! Declarative shell and fixed fields for the Scene Effect binding dialog.
//! Dynamic anchor and clip rows remain disposable frontend Draft presentation.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeError, Theme, WidgetFactoryRegistry, WidgetId, WidgetRef};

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
    }
}
