use cell_id::{CellId, NamespacedIdGenerator};

const CONTROL_DEFINITION_NAMESPACE: [u8; 16] = *b"CellControlDefV1";

cell_id::define_id!(
    /// Stable identity of a registered setting definition.
    pub struct SettingId("setting")
);

cell_id::define_id!(
    /// Stable identity of a registered command definition.
    pub struct CommandId("command")
);

cell_id::define_id!(
    /// Identity of an interactive control or Console session.
    pub struct SessionId("session")
);

pub(crate) fn setting_id(name: &str) -> SettingId {
    definition_ids().derive(format!("setting:{name}"))
}

pub(crate) fn command_id(name: &str) -> CommandId {
    definition_ids().derive(format!("command:{name}"))
}

fn definition_ids() -> NamespacedIdGenerator {
    NamespacedIdGenerator::new(
        CellId::from_bytes(CONTROL_DEFINITION_NAMESPACE)
            .expect("control definition ID namespace is non-nil"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_definition_ids_are_stable_and_typed() {
        assert_eq!(setting_id("render.vsync"), setting_id("render.vsync"));
        assert_ne!(setting_id("render.vsync"), setting_id("render.scale"));
        assert!(
            setting_id("render.vsync")
                .to_string()
                .starts_with("setting:")
        );
        assert!(
            command_id("render.reload")
                .to_string()
                .starts_with("command:")
        );
    }
}
