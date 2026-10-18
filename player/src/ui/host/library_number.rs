//! Number-only access from Runtime's borrowed object proof to the original UI model.
//! This adapter does not grant a library capability or accept caller-supplied handles.
use super::*;
use cell_runtime::LibraryObjectContext;
use eui::layout::LayoutError;

fn rejected(kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
    LibraryCallError::new(kind, code, message)
}

fn host_error(error: RuntimeUiHostError) -> LibraryCallError {
    match error {
        RuntimeUiHostError::Budget => rejected(
            LibraryCallErrorKind::Budget,
            "cell.library.ui.budget",
            "UI runtime value budget is exhausted",
        ),
        RuntimeUiHostError::Paused => rejected(
            LibraryCallErrorKind::Permission,
            "cell.library.ui.paused",
            "UI library access requires the active execution scope",
        ),
        RuntimeUiHostError::NotReady => rejected(
            LibraryCallErrorKind::Unavailable,
            "cell.library.ui.not_ready",
            "UI runtime instance is not mounted or is closing",
        ),
        RuntimeUiHostError::InvalidHandle => rejected(
            LibraryCallErrorKind::Permission,
            "cell.library.ui.source",
            "UI object does not match the live bound source",
        ),
        _ => rejected(
            LibraryCallErrorKind::Protocol,
            "cell.library.ui.host",
            "UI runtime rejected the numeric operation",
        ),
    }
}

fn layout_error(error: LayoutError) -> LibraryCallError {
    let (kind, code, message) = match error.field.as_str() {
        "runtime.sensitive" => (
            LibraryCallErrorKind::Permission,
            "cell.library.ui.sensitive",
            "protected UI values are not available to library calls",
        ),
        "runtime.capacity" => (
            LibraryCallErrorKind::Budget,
            "cell.library.ui.budget",
            "UI runtime value budget is exhausted",
        ),
        "runtime.type" | "runtime.unsupported" => (
            LibraryCallErrorKind::Input,
            "cell.library.ui.type",
            "the bound UI model does not have a supported numeric value",
        ),
        "runtime.value" => (
            LibraryCallErrorKind::Input,
            "cell.library.ui.value",
            "UI library numeric values must be finite and representable",
        ),
        "runtime.closed" | "runtime.target" | "runtime.source" | "runtime.lease" => (
            LibraryCallErrorKind::Permission,
            "cell.library.ui.source",
            "the bound UI model source is no longer live",
        ),
        _ => (
            LibraryCallErrorKind::Protocol,
            "cell.library.ui.driver",
            "UI runtime rejected the numeric operation",
        ),
    };
    let mut result = rejected(kind, code, message);
    result.field = Some(match error.field.as_str() {
        "runtime.sensitive"
        | "runtime.capacity"
        | "runtime.type"
        | "runtime.unsupported"
        | "runtime.value"
        | "runtime.closed"
        | "runtime.target"
        | "runtime.source"
        | "runtime.lease" => error.field,
        _ => "runtime.driver".into(),
    });
    result
}

impl RuntimeUiHost {
    fn library_number_target(
        &self,
        context: &LibraryObjectContext<'_>,
    ) -> std::result::Result<(OwnerHandle, UiNodeId), LibraryCallError> {
        let scope = context.scope();
        // A debug scope permits StopWorld execution, never shutdown execution.
        if self.host_gate == RuntimeInputGate::Closing {
            return Err(rejected(
                LibraryCallErrorKind::Permission,
                "cell.library.ui.closing",
                "UI library access is unavailable while closing",
            ));
        }
        self.effect_scope(&scope).map_err(host_error)?;
        if context.call().invocation != scope.invocation {
            return Err(rejected(
                LibraryCallErrorKind::Protocol,
                "cell.library.ui.call",
                "UI library call differs from the active invocation",
            ));
        }
        let object = context.object();
        let source = context.source();
        let owner = scope.owner;
        let record = self.record(owner).map_err(host_error)?;
        let invalid = || host_error(RuntimeUiHostError::InvalidHandle);
        let plan = self
            .input
            .binding_plans
            .get(&record.key)
            .ok_or_else(invalid)?;
        if !self
            .owners
            .get(&owner)
            .is_some_and(|meta| meta.kind == OwnerKind::Ui)
            || record.instance != Some(scope.instance)
            || object.owner != owner
            || object.kind != ObjectKind::UiWidget
            || source.kind != ObjectKind::UiWidget
            || record.binding_owner != Some(context.binding_owner())
            || source.owner != context.binding_owner()
            || plan.binding_owner != context.binding_owner()
            || plan.endpoint_source != context.endpoint_source()
            || plan.endpoint_source.kind != ResourceKind::Ui
            || plan.definition_source != context.definition_source()
            || context.binding().context_target() != Some(context.binding_id())
            || plan.bindings.get(&context.binding_id()) != Some(&ResolvedBinding::Local(source))
            || record.source.project != source.owner.project
            || record.source.resource != source.owner.asset
            || record.source.definition != plan.definition_source.definition
            || record.driver.binding_slot() != Some(source.owner.slot.into_raw())
            || frozen_reference(&self.input.frozen, record.key.asset, record.key.pinned).ok()
                != Some(context.endpoint_source())
        {
            return Err(invalid());
        }
        // The physical node comes from Runtime's full OwnerLocalSource. Object
        // handles have their own IDs; match the full map entry, not a name or ID cast.
        let node = UiNodeId::from_raw(source.object);
        if record.objects.get(&node) != Some(&object) {
            return Err(invalid());
        }
        if record.close_pending || record.mount_generation().is_none() {
            return Err(host_error(RuntimeUiHostError::NotReady));
        }
        Ok((owner, node))
    }

    pub fn library_number_get(
        &self,
        context: &LibraryObjectContext<'_>,
    ) -> std::result::Result<f64, LibraryCallError> {
        let (owner, node) = self.library_number_target(context)?;
        self.record(owner)
            .map_err(host_error)?
            .driver
            .get_number(node)
            .map_err(layout_error)
    }

    pub fn library_number_set(
        &mut self,
        context: &LibraryObjectContext<'_>,
        value: f64,
    ) -> std::result::Result<(), LibraryCallError> {
        let (owner, node) = self.library_number_target(context)?;
        // Borrow-check sensitivity and value kind before the owned driver setter
        // can clone any state. Its existing normalization and budget remain authoritative.
        self.record(owner)
            .map_err(host_error)?
            .driver
            .get_number(node)
            .map_err(layout_error)?;
        if !value.is_finite() {
            return Err(layout_error(LayoutError::new(
                "runtime.value",
                "non-finite",
            )));
        }
        self.admit_value_budget(owner).map_err(host_error)?;
        match self
            .record_mut(owner)
            .map_err(host_error)?
            .driver
            .set_value(node, UiValue::Number(value))
            .map_err(layout_error)?
        {
            UiValue::Number(value) if value.is_finite() => Ok(()),
            _ => Err(rejected(
                LibraryCallErrorKind::Protocol,
                "cell.library.ui.normalization",
                "UI numeric setter returned a non-numeric result",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_field_mapping_is_typed_and_never_echoes_value_or_display_text() {
        for (field, kind, code) in [
            (
                "runtime.sensitive",
                LibraryCallErrorKind::Permission,
                "cell.library.ui.sensitive",
            ),
            (
                "runtime.capacity",
                LibraryCallErrorKind::Budget,
                "cell.library.ui.budget",
            ),
            (
                "runtime.type",
                LibraryCallErrorKind::Input,
                "cell.library.ui.type",
            ),
            (
                "runtime.value",
                LibraryCallErrorKind::Input,
                "cell.library.ui.value",
            ),
            (
                "runtime.closed",
                LibraryCallErrorKind::Permission,
                "cell.library.ui.source",
            ),
            (
                "runtime.unknown",
                LibraryCallErrorKind::Protocol,
                "cell.library.ui.driver",
            ),
        ] {
            let mapped = layout_error(LayoutError::new(field, "SECRET runtime.capacity"));
            assert_eq!(mapped.kind, kind);
            assert_eq!(mapped.code, code);
            assert!(!mapped.message.contains("SECRET"));
            assert!(mapped.field.is_some());
        }
        assert_eq!(
            host_error(RuntimeUiHostError::Driver("SECRET runtime.capacity".into())).kind,
            LibraryCallErrorKind::Protocol
        );
    }
}
