use cell_permission::PrincipalId;

use super::id::command_id;
use super::{CommandId, ControlError, ControlValue, EntryFlags, Permission, RequestId, ValueKind};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgumentSpec {
    pub name: String,
    pub kind: ValueKind,
    pub required: bool,
    pub variadic: bool,
}

impl ArgumentSpec {
    pub fn required(name: impl Into<String>, kind: ValueKind) -> Self {
        Self {
            name: name.into(),
            kind,
            required: true,
            variadic: false,
        }
    }

    pub fn optional(name: impl Into<String>, kind: ValueKind) -> Self {
        Self {
            name: name.into(),
            kind,
            required: false,
            variadic: false,
        }
    }

    pub fn variadic(name: impl Into<String>, kind: ValueKind) -> Self {
        Self {
            name: name.into(),
            kind,
            required: false,
            variadic: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub id: CommandId,
    pub name: String,
    pub description: String,
    pub arguments: Vec<ArgumentSpec>,
    pub permission: Permission,
    pub flags: EntryFlags,
}

impl CommandSpec {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            id: command_id(&name),
            name,
            description: String::new(),
            arguments: Vec::new(),
            permission: Permission::Operate,
            flags: EntryFlags::default(),
        }
    }

    pub fn with_id(mut self, id: CommandId) -> Self {
        self.id = id;
        self
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    pub fn with_argument(mut self, argument: ArgumentSpec) -> Self {
        self.arguments.push(argument);
        self
    }

    pub fn with_permission(mut self, permission: Permission) -> Self {
        self.permission = permission;
        self
    }

    pub fn with_flags(mut self, flags: EntryFlags) -> Self {
        self.flags = flags;
        self
    }

    pub(crate) fn validate(&self) -> Result<(), ControlError> {
        let mut optional_seen = false;
        for (index, argument) in self.arguments.iter().enumerate() {
            if argument.variadic && index + 1 != self.arguments.len() {
                return Err(ControlError::InvalidSyntax(format!(
                    "variadic argument `{}` must be last",
                    argument.name
                )));
            }
            if !argument.required {
                optional_seen = true;
            } else if optional_seen {
                return Err(ControlError::InvalidSyntax(format!(
                    "required argument `{}` cannot follow an optional argument",
                    argument.name
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CommandInvocation {
    pub request_id: RequestId,
    pub principal_id: PrincipalId,
    pub principal: String,
    pub target: String,
    pub arguments: Vec<ControlValue>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandState {
    Completed,
    Accepted { task_id: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    pub state: CommandState,
    pub message: String,
}

impl CommandOutput {
    pub fn completed(message: impl Into<String>) -> Self {
        Self {
            state: CommandState::Completed,
            message: message.into(),
        }
    }

    pub fn accepted(task_id: u64, message: impl Into<String>) -> Self {
        Self {
            state: CommandState::Accepted { task_id },
            message: message.into(),
        }
    }
}

pub(crate) type CommandHandler =
    Box<dyn FnMut(&CommandInvocation) -> Result<CommandOutput, ControlError> + Send + 'static>;

pub(crate) struct CommandEntry {
    spec: CommandSpec,
    handler: CommandHandler,
}

impl CommandEntry {
    pub fn new(spec: CommandSpec, handler: CommandHandler) -> Result<Self, ControlError> {
        spec.validate()?;
        Ok(Self { spec, handler })
    }

    pub fn spec(&self) -> &CommandSpec {
        &self.spec
    }

    pub fn invoke(
        &mut self,
        request_id: RequestId,
        principal_id: PrincipalId,
        principal: String,
        target: String,
        raw_arguments: &[String],
    ) -> Result<CommandOutput, ControlError> {
        let mut parsed = Vec::with_capacity(raw_arguments.len());
        let mut raw_index = 0;

        for spec in &self.spec.arguments {
            if spec.variadic {
                while raw_index < raw_arguments.len() {
                    parsed.push(ControlValue::parse_as(
                        spec.kind,
                        &raw_arguments[raw_index],
                    )?);
                    raw_index += 1;
                }
                break;
            }

            if let Some(raw) = raw_arguments.get(raw_index) {
                parsed.push(ControlValue::parse_as(spec.kind, raw)?);
                raw_index += 1;
            } else if spec.required {
                return Err(ControlError::InvalidSyntax(format!(
                    "missing required argument `{}` for {}",
                    spec.name, self.spec.name
                )));
            }
        }

        if raw_index < raw_arguments.len() {
            return Err(ControlError::InvalidSyntax(format!(
                "too many arguments for {}",
                self.spec.name
            )));
        }

        (self.handler)(&CommandInvocation {
            request_id,
            principal_id,
            principal,
            target,
            arguments: parsed,
        })
    }
}
