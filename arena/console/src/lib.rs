use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cell_core::control::{
    ArgumentSpec, CommandOutput, CommandSpec, ControlError, ControlService, ControlValue,
    EntryFlags, ValueConstraints, ValueKind, VariableSpec,
};

/// Terminal-specific host state around the shared runtime control service.
pub struct ConsoleDemo {
    pub control: ControlService,
    exit_requested: Arc<AtomicBool>,
}

impl ConsoleDemo {
    pub fn new() -> Result<Self, ControlError> {
        let mut control = ControlService::default();
        let exit_requested = Arc::new(AtomicBool::new(false));

        control.registry_mut().register_variable(
            VariableSpec::new("console.show_target", true)
                .with_description("Show the selected target in the terminal prompt"),
        )?;
        control.registry_mut().register_variable(
            VariableSpec::new("console.log_level", "info")
                .with_description("Minimum terminal log level used by future log adapters")
                .with_constraints(ValueConstraints::choices([
                    "trace", "debug", "info", "warn", "error",
                ])),
        )?;
        control.registry_mut().register_variable(
            VariableSpec::observed("app.build", env!("CARGO_PKG_VERSION"))
                .with_description("Version of the running console adapter"),
        )?;

        control.registry_mut().register_command(
            CommandSpec::new("console.echo")
                .with_description("Echo text through a registered control command")
                .with_argument(ArgumentSpec::variadic("text", ValueKind::Text)),
            |invocation| {
                let message = invocation
                    .arguments
                    .iter()
                    .map(ControlValue::display_text)
                    .collect::<Vec<_>>()
                    .join(" ");
                Ok(CommandOutput::completed(message))
            },
        )?;

        let exit_flag = exit_requested.clone();
        control.registry_mut().register_command(
            CommandSpec::new("app.exit")
                .with_description("Exit the terminal adapter")
                .with_flags(EntryFlags::default().developer_only()),
            move |_| {
                exit_flag.store(true, Ordering::Release);
                Ok(CommandOutput::completed("exit requested"))
            },
        )?;

        Ok(Self {
            control,
            exit_requested,
        })
    }

    pub fn exit_requested(&self) -> bool {
        self.exit_requested.load(Ordering::Acquire)
    }

    pub fn show_target(&self) -> bool {
        self.control
            .registry()
            .variable("console.show_target")
            .ok()
            .and_then(|variable| match variable.value {
                ControlValue::Bool(value) => Some(value),
                _ => None,
            })
            .unwrap_or(true)
    }
}

impl Default for ConsoleDemo {
    fn default() -> Self {
        Self::new().expect("built-in console demo controls must be valid")
    }
}

#[cfg(test)]
mod tests {
    use cell_core::control::{ControlStatus, Permission, Principal};

    use super::*;

    fn developer() -> Principal {
        Principal::local("terminal", Permission::Admin)
    }

    #[test]
    fn registered_variable_changes_terminal_prompt_state() {
        let mut demo = ConsoleDemo::new().unwrap();
        assert!(demo.show_target());
        let response = demo
            .control
            .execute_line(developer(), "local", "console.show_target false");
        assert_eq!(response.status, ControlStatus::Succeeded);
        assert!(!demo.show_target());
    }

    #[test]
    fn registered_exit_command_updates_host_state() {
        let mut demo = ConsoleDemo::new().unwrap();
        demo.control.execute_line(developer(), "local", "app.exit");
        assert!(demo.exit_requested());
    }
}
