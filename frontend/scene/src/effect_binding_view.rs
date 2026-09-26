//! Declarative fixed shell for the Scene effect binding dialog.
//! Dynamic anchor and clip rows remain a disposable draft supplied by the host.
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{DeclarativeError, Theme, WidgetFactoryRegistry, WidgetId, WidgetRef};

thread_local! {
    static TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "effect-binding", 1,
        include_str!("../ui/effect_binding.eui.xml"),
        include_str!("../ui/effect_binding.eui.css"),
    ).expect("valid Scene effect binding template");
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
    }
}
