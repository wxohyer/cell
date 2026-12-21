use super::*;
use cell_semantics::SemanticValue as V;
use cell_ui::plot::{PlotCurveBinding, PlotSeriesId};
use serde_json::Value;
#[derive(Default)]
pub(super) struct Changes {
    rows: usize,
    old_params: usize,
    new_params: usize,
    shape: Shape,
    installed: u64,
    validation_work: u64,
    validation_stage: u64,
}
fn native(n: usize, text: usize) -> Result<u64, ProjectCommandError> {
    type Entry = (
        blueprint_definition::PortId,
        blueprint_definition::VariableId,
    );
    let btree = if n == 0 {
        0
    } else {
        (1 + (n - 1) / 5) * (11 * size_of::<Entry>() + 12 * size_of::<usize>() + 256)
    };
    add(
        (size_of::<PlotCurveBinding>() + btree + text + 128) as u64,
        0,
    )
}
impl Changes {
    pub(super) fn old(&mut self, c: &PlotCurveBinding) -> Result<(), ProjectCommandError> {
        self.old_params += c.parameters.len();
        self.shape = self.shape.checked_add(Shape::from_value(c)?)?;
        Ok(())
    }
    fn new_row(
        &mut self,
        root: &UiOwningWorking,
        function: &str,
        n: usize,
        label: usize,
        s: Shape,
    ) -> Result<(), ProjectCommandError> {
        if n > 32 {
            return Err(budget("too many Plot parameters"));
        }
        self.new_params += n;
        self.shape = self.shape.checked_add(s)?;
        self.installed = add(self.installed, native(n, label)?)?;
        let id = function
            .parse::<blueprint_definition::ExportId>()
            .map_err(invalid)?;
        let signature = root
            .definition()
            .and_then(|d| d.interface(id))
            .ok_or_else(|| invalid("missing current Plot function"))?;
        let inputs = signature.inputs.len() as u64;
        let outputs = signature.outputs.len() as u64;
        // The ABI verifier walks the selected interface and builds two
        // ordered PortId sets. Variable declarations are indexed lookups.
        let sets = (1 + inputs / 5 + 1 + n as u64 / 5)
            * (11 * size_of::<blueprint_definition::PortId>() + 12 * size_of::<usize>() + 128)
                as u64;
        self.validation_work = add(
            self.validation_work,
            64 * (inputs + outputs * 2 + n as u64 * 16 + 1) + sets,
        )?;
        self.validation_stage = add(self.validation_stage, sets)?;
        Ok(())
    }
    pub(super) fn retire(&mut self, c: &PlotCurveBinding) -> Result<(), ProjectCommandError> {
        self.rows += 1;
        self.old(c)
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
                .ok_or_else(|| invalid("Plot edit is missing row image"))?;
            if row.is_null() {
                continue;
            }
            let n = row
                .get("parameters")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("Plot parameter map missing"))?
                .len();
            let text = row
                .get("label")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid("Plot label missing"))?
                .len();
            // The incoming tree is borrowed and prepaid. No typed curve is
            // built just to price its identity and parameter map.
            let shaped = Shape::from_value(row)?;
            if install {
                self.new_row(
                    root,
                    row.get("function")
                        .and_then(Value::as_str)
                        .ok_or_else(|| invalid("missing Plot function"))?,
                    n,
                    text,
                    shaped,
                )?;
            } else {
                self.old_params += n;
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
        let paths = root
            .curves
            .paths_upper(self.rows, self.old_params, self.new_params)?;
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
pub(in crate::owning_working::authoring_effect) fn curve_prepare(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
    input: u64,
) -> Result<Peak, ProjectCommandError> {
    let mut c = Changes {
        rows: 1,
        ..Changes::default()
    };
    let id = match r.operation.as_str() {
        "ui.plot_curve_remove" => match r.arguments.get("ui.series") {
            Some(V::Text(id)) => Some(id.as_str()),
            _ => return Err(invalid("Plot series ID missing")),
        },
        "ui.plot_curve_create" | "ui.plot_curve_set" => {
            let Some(V::Object(row)) = r.arguments.get("ui.curve") else {
                return Err(invalid("Plot curve object missing"));
            };
            let n = match row.get("ui.parameters") {
                Some(V::Object(map)) => match map.get("ui.map_entries") {
                    Some(V::List(entries)) => entries.len(),
                    None => map.len(),
                    _ => return Err(invalid("invalid Plot parameter map")),
                },
                Some(V::List(entries)) => entries.len(),
                _ => return Err(invalid("missing Plot parameters")),
            };
            let label = match row.get("ui.label") {
                Some(V::Text(s)) => s.len(),
                _ => return Err(invalid("missing Plot label")),
            };
            let Some(V::Text(function)) = row.get("ui.function") else {
                return Err(invalid("missing Plot function"));
            };
            c.new_row(root, function, n, label, Shape::request_values(r, input)?)?;
            match row.get("ui.id") {
                Some(V::Text(s)) => Some(s.as_str()),
                None => None,
                _ => return Err(invalid("invalid Plot series ID")),
            }
        }
        _ => return Err(invalid("unexpected Plot request")),
    };
    if let Some(id) = id {
        let id = id.parse::<PlotSeriesId>().map_err(invalid)?;
        if let Some(row) = root.curves.get(&id) {
            c.old(row)?;
        }
    }
    Ok(c.quote(root, input, true)?.peak)
}
pub(in crate::owning_working::authoring_effect) fn curve_transition(
    root: &UiOwningWorking,
    plan: &Value,
    reverse: bool,
    input: u64,
) -> Result<Transition, ProjectCommandError> {
    let mut changes = Changes::default();
    changes.raw(
        root,
        plan.get("edit")
            .ok_or_else(|| invalid("missing Plot edit"))?,
        reverse,
    )?;
    changes.quote(root, input, false)
}
