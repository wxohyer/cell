//! A cell edit is the same declaration draft, with no name/type controls mounted.

use super::*;
use crate::form_projection as projection;
use eui::{Checkbox, InputNumber, UiScene, WidgetExt, WidgetId, WidgetVisibility};

const NUMBERS: [&str; 4] = [
    "member-number-0",
    "member-number-1",
    "member-number-2",
    "member-number-3",
];

fn visible(scene: &mut UiScene, id: WidgetId, show: bool) {
    let state = if show {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    };
    projection::update::<eui::Visibility>(
        scene,
        id,
        |w| w.visibility() != state,
        |w| w.set_visibility(state),
    );
}

impl BlueprintAuthorForm {
    pub(crate) fn default_only(&self) -> bool {
        self.layout == FormLayout::MemberDefault
    }

    pub(crate) fn variable_type(&self) -> PinType {
        self.draft.ty
    }

    fn number_labels(&self) -> &'static [&'static str] {
        match self.draft.ty {
            PinType::Number => &["Float"],
            PinType::Vector => &["X", "Y", "Z"],
            PinType::Color => &["R", "G", "B", "A"],
            _ => &[],
        }
    }

    pub(crate) fn focus_default(&mut self, scene: &mut UiScene) {
        let focus = match self.draft.ty {
            PinType::Boolean => self.template.id("member-bool"),
            PinType::Number | PinType::Vector | PinType::Color => self.template.id(NUMBERS[0]),
            _ if self.complex.is_some() => self
                .complex
                .as_mut()
                .and_then(|c| c.output_mut().id("slot-path")),
            _ => self.template.id("member-initial"),
        };
        if let Some(id) = focus {
            scene.request_focus(id);
            projection::edit::<TextInput, _>(scene, id, TextInput::select_all);
        }
    }

    pub(crate) fn is_default_number(&self, id: WidgetId) -> bool {
        NUMBERS[..self.number_labels().len()]
            .iter()
            .any(|key| self.template.id(key) == Some(id))
    }

    pub(super) fn default_number_pending(&self, scene: &UiScene) -> bool {
        self.default_only()
            && NUMBERS[..self.number_labels().len()].iter().any(|key| {
                projection::read::<InputNumber, _>(
                    scene,
                    self.template.id(key).unwrap(),
                    InputNumber::has_unconfirmed_edit,
                ) == Some(true)
            })
    }

    /// Return whether the declaration text field (including its IME support) is active.
    pub(super) fn sync_default_controls(&self, scene: &mut UiScene, enabled: bool) -> bool {
        let id = |key: &str| self.template.id(key).unwrap();
        let boolean = self.draft.ty == PinType::Boolean;
        visible(scene, id("member-bool-visible"), boolean);
        if boolean {
            let checked = self.draft.initial == "true";
            projection::update::<Checkbox>(
                scene,
                id("member-bool"),
                |w| w.is_checked() != checked || w.is_enabled() != enabled,
                |w| {
                    w.set_checked(checked);
                    w.set_enabled(enabled);
                },
            );
        }
        let labels = self.number_labels();
        let mut values = self.draft.initial.split(',');
        for (index, key) in NUMBERS.iter().enumerate() {
            let label = labels.get(index);
            visible(scene, id(&format!("{key}-visible")), label.is_some());
            if let Some(&label) = label
                && let Some(value) = values
                    .next()
                    .and_then(|text| text.trim().parse::<f64>().ok())
            {
                projection::update::<InputNumber>(
                    scene,
                    id(key),
                    |w| w.value() != value || w.prefix() != label || w.is_read_only() == enabled,
                    |w| {
                        w.set_prefix(label);
                        w.set_value(value);
                        w.set_read_only(!enabled);
                    },
                );
            }
        }
        if self.draft.ty == PinType::Integer {
            // InputNumber stores f64. Keep all 64 integer bits, even past 2^53.
            let error = self
                .draft
                .initial
                .parse::<i64>()
                .is_err()
                .then_some("请输入 64 位整数");
            projection::update::<TextInput>(
                scene,
                id("member-initial"),
                |w| w.error() != error || w.prefix() != Some("Int"),
                |w| {
                    w.set_prefix("Int");
                    if let Some(error) = error {
                        w.set_error(error);
                    } else {
                        w.clear_error();
                    }
                },
            );
        }
        matches!(
            self.draft.ty,
            PinType::Integer | PinType::String | PinType::Text | PinType::Name
        )
    }

    pub(super) fn default_value_action(
        &mut self,
        action: &UiAction,
    ) -> Result<Option<MemberFormEvent>, String> {
        let from = |key: &str| self.template.id(key) == Some(action.source);
        let number = NUMBERS[..self.number_labels().len()]
            .iter()
            .position(|key| from(key));
        if action.kind == UiActionKind::Submitted && (from("member-initial") || number.is_some()) {
            return self
                .request(false)
                .map(|request| Some(MemberFormEvent::Submit(request)));
        }
        if self.draft.ty == PinType::Boolean
            && from("member-bool")
            && action.kind == UiActionKind::ValueChanged
            && let UiActionValue::Bool(value) = action.value
        {
            self.draft.initial = value.to_string();
        } else if let Some(index) = number
            && matches!(
                action.kind,
                UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented
            )
            && let UiActionValue::Number(value) = action.value
        {
            let mut components = self
                .draft
                .initial
                .split(',')
                .map(str::trim)
                .collect::<Vec<_>>();
            let text = value.to_string();
            *components.get_mut(index).ok_or("默认值缺少分量")? = &text;
            // Keep the candidate until request() validates it (including the f32 color
            // range). Blur followed by Apply must not submit a stale previous value.
            self.draft.initial = components.join(", ");
        } else {
            return Ok(None);
        }
        self.dirty = true;
        Ok(Some(MemberFormEvent::Changed))
    }
}
