use super::*;
use cell_semantics::SemanticValue as V;
use cell_ui::binding::{UiBindableProperty, UiPropertyBinding, UiPropertyBindingId};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Changes {
    rows: usize,
    shape: Shape,
    installed: u64,
    validation_work: u64,
    validation_stage: u64,
}

fn native(format_bytes: usize) -> Result<u64, ProjectCommandError> {
    add((size_of::<UiPropertyBinding>() + format_bytes + 128) as u64, 0)
}

impl Changes {
    pub(super) fn old(&mut self, b: &UiPropertyBinding) -> Result<(), ProjectCommandError> {
        self.shape = self.shape.checked_add(Shape::from_value(b)?)?;
        Ok(())
    }

    fn new_row(
        &mut self,
        root: &UiOwningWorking,
        function_opt: Option<&str>,
        format_bytes: usize,
        s: Shape,
    ) -> Result<(), ProjectCommandError> {
        if format_bytes > cell_ui::binding::MAX_BINDING_FORMAT_BYTES {
            return Err(budget("UI property binding format exceeds 64 bytes"));
        }
        self.shape = self.shape.checked_add(s)?;
        self.installed = add(self.installed, native(format_bytes)?)?;
        let mut work = 512u64;
        if let Some(function) = function_opt {
            let id = function
                .parse::<blueprint_definition::ExportId>()
                .map_err(invalid)?;
            let signature = root
                .definition()
                .and_then(|d| d.interface(id))
                .ok_or_else(|| invalid("missing current UI property binding function"))?;
            work = add(
                work,
                64 * (signature.inputs.len() as u64 + signature.outputs.len() as u64 * 2 + 1),
            )?;
        }
        self.validation_work = add(self.validation_work, work)?;
        self.validation_stage = add(self.validation_stage, 256)?;
        Ok(())
    }

    pub(super) fn retire(&mut self, b: &UiPropertyBinding) -> Result<(), ProjectCommandError> {
        self.rows += 1;
        self.old(b)
    }

    pub(super) fn raw(
        &mut self,
        root: &UiOwningWorking,
        v: &Value,
        reverse: bool,
    ) -> Result<(), ProjectCommandError> {
        self.rows += 1;
        let (old, new) = if reverse {
            ("after", "before")
        } else {
            ("before", "after")
        };
        for (key, install) in [(old, false), (new, true)] {
            let row = v
                .get(key)
                .ok_or_else(|| invalid("UI property binding edit is missing row image"))?;
            if row.is_null() {
                continue;
            }
            let fmt_bytes = row
                .get("format")
                .and_then(Value::as_str)
                .map_or(0, str::len);
            let shaped = Shape::from_value(row)?;
            if install {
                let func_opt = row
                    .get("source")
                    .filter(|s| s.get("kind").and_then(Value::as_str) == Some("pure_function"))
                    .and_then(|s| s.get("function"))
                    .and_then(Value::as_str);
                self.new_row(root, func_opt, fmt_bytes, shaped)?;
            } else {
                self.shape = self.shape.checked_add(shaped)?;
            }
        }
        Ok(())
    }

    pub(super) fn quote(
        self,
        root: &UiOwningWorking,
        input: u64,
        prepare: bool,
    ) -> Result<Transition, ProjectCommandError> {
        if self.rows == 0 {
            return Ok(records::zero());
        }
        let paths = root.bindings.paths_upper(self.rows)?;
        let mut q = Local {
            records: self.rows as u64,
            input,
            payload: self.shape.compact_bytes,
            paths,
            validation: eui::declarative::AuthoringValidationUpper {
                work_units: self.validation_work,
                staged_bytes: self.validation_stage,
            },
            lookup: 0,
        }
        .quote_shaped(prepare, self.shape)?;
        q.retained_resident_bytes = Some(add(
            paths.retained_shallow_bytes,
            add(self.installed, (size_of::<UiOwningWorking>() + 256) as u64)?,
        )?);
        Ok(q)
    }
}

pub(in crate::owning_working::authoring_effect) fn binding_prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<Peak, ProjectCommandError> {
    let mut c = Changes {
        rows: 1,
        ..Changes::default()
    };
    let target = effect::node_ref(root.asset, &r.target)?;
    let existing_id = match r.operation.as_str() {
        "ui.property_binding_remove" => match r.arguments.get("ui.binding") {
            Some(V::Text(id_or_prop)) => {
                if let Ok(parsed) = id_or_prop.parse::<UiPropertyBindingId>() {
                    Some(parsed)
                } else if let Some(prop) = UiBindableProperty::parse(id_or_prop) {
                    root.bindings.id_for_target_property(target, prop)
                } else {
                    return Err(invalid("UI property binding ID or property name invalid"));
                }
            }
            _ => return Err(invalid("UI property binding argument missing")),
        },
        "ui.property_binding_set" => {
            let Some(V::Object(row)) = r.arguments.get("ui.binding") else {
                return Err(invalid("UI property binding object missing"));
            };
            let fmt_bytes = match row.get("ui.format") {
                Some(V::Text(s)) => s.len(),
                None | Some(V::Null) => 0,
                _ => return Err(invalid("invalid UI property binding format")),
            };
            let func_opt = match row.get("ui.source") {
                Some(V::Object(src)) => match src.get("ui.kind") {
                    Some(V::Text(k)) if k == "pure_function" => match src.get("ui.function") {
                        Some(V::Text(f)) => Some(f.as_str()),
                        _ => return Err(invalid("missing UI property binding function")),
                    },
                    Some(V::Text(k)) if k == "variable" => None,
                    _ => return Err(invalid("invalid UI property binding source kind")),
                },
                _ => return Err(invalid("missing UI property binding source")),
            };
            // Account for auto-filled convenience fields (version, id, target, behavior_slot, definition)
            let mut req_shape = Shape::request_values(r, input)?;
            req_shape.fields = req_shape.fields.saturating_add(5);
            req_shape.strings = req_shape.strings.saturating_add(4);
            req_shape.compact_bytes = req_shape.compact_bytes.saturating_add(256);
            c.new_row(root, func_opt, fmt_bytes, req_shape)?;
            match row.get("ui.id") {
                Some(V::Text(s)) => Some(s.parse::<UiPropertyBindingId>().map_err(invalid)?),
                None => row
                    .get("ui.property")
                    .and_then(|v| match v {
                        V::Text(s) => UiBindableProperty::parse(s),
                        _ => None,
                    })
                    .and_then(|prop| root.bindings.id_for_target_property(target, prop)),
                _ => return Err(invalid("invalid UI property binding ID")),
            }
        }
        _ => return Err(invalid("unexpected UI property binding request")),
    };
    if let Some(id) = existing_id
        && let Some(row) = root.bindings.get(&id)
    {
        c.old(row)?;
    }
    Ok(c.quote(root, input, true)?.peak)
}

pub(in crate::owning_working::authoring_effect) fn binding_transition(
    root: &UiOwningWorking,
    plan: &Value,
    reverse: bool,
    input: u64,
) -> Result<Transition, ProjectCommandError> {
    let edit = plan
        .get("edit")
        .ok_or_else(|| invalid("missing UI property binding edit"))?;
    let mut c = Changes::default();
    c.raw(root, edit, reverse)?;
    c.quote(root, input, false)
}
