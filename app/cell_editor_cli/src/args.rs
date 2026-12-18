//! Cell Editor CLI 参数模型与命令类型门面：拆分帮助文本、解析实现与单元测试子模块。

//! CLI syntax only. Parsing never opens a file, connects to a Host, or executes a request.

use cell_editor_host::{
    publication_delivery::NativeOutput, publication_service::PublicationProfile,
    resource_exchange_delivery::NativeOutput as PackageOutput,
};
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

pub const DEFAULT_TIMEOUT_MS: u64 = 30_000;
pub const MAX_TIMEOUT_MS: u64 = 30_000;

/// Presentation-only preflight for parse failures. Option values (including a
/// file named `agent`) cannot select a different renderer for a legacy command.
pub fn requests_agent_output(arguments: &[OsString]) -> bool {
    if arguments.iter().any(|arg| arg == "--agent") {
        return true;
    }
    let mut words = arguments.iter();
    while let Some(arg) = words.next() {
        match arg.to_str() {
            Some(
                "--instance" | "--session" | "--project" | "--source" | "--profile" | "--output"
                | "--creation-profile" | "--name" | "--file" | "--timeout-ms" | "--recipe-asset"
                | "--out" | "--job-timeout-secs" | "--abi" | "--format" | "--oidn-library",
            ) => {
                words.next();
            }
            Some(word) if word.starts_with('-') => {}
            Some(word) => return word == "agent",
            None => return false,
        }
    }
    false
}

mod help;
mod parser;

pub use help::HELP;
pub use parser::parse;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliArgs {
    pub json: bool,
    pub agent: bool,
    pub instance: Option<String>,
    pub session: Option<String>,
    pub project: Option<PathBuf>,
    pub document_project: bool,
    pub write: bool,
    pub source: ProjectSource,
    pub command: Command,
    pub input: InputSource,
    pub timeout_ms: u64,
    pub no_wait: bool,
    pub profile: PublicationProfile,
    pub output: Option<PathBuf>,
    pub overwrite: bool,
    pub name: Option<String>,
    pub creation_profile: Option<String>,
    pub recipe: Option<RecipeArgs>,
}

impl CliArgs {
    pub fn local_document_project(&self) -> bool {
        self.project.is_some() && self.command.is_document_project_command()
    }
}

/// Raw selectors are forwarded to the original Recipe Options parser. This
/// frontend owns no Recipe sampling, size, exposure or denoise parameters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecipeArgs {
    pub asset: OsString,
    pub out: PathBuf,
    pub job_timeout_secs: Option<OsString>,
    pub abi: Option<OsString>,
    pub format: Option<OsString>,
    pub oidn_library: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ProjectSource {
    #[default]
    Author,
    Saved,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InputSource {
    Stdin,
    File(PathBuf),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Help,
    Mcp,
    AgentContract,
    AgentCapabilities,
    AgentSchema,
    AgentQuery,
    AgentEditPlan,
    AgentEditApply { prepared: Option<String> },
    AgentEditCancel { prepared: String },
    AgentSave,
    AgentWorkflowValidate,
    AgentWorkflowExplain,
    AgentWorkflowRun,
    AgentWorkflowRecover,
    AgentObserve,
    AgentRunCheck,
    Version,
    Instances,
    SessionList,
    SessionServe,
    SessionStatus,
    SessionClose,
    SessionDiscard,
    RecoveryList,
    RecoveryRestore,
    RecoveryReconcile,
    Attach,
    ProjectInfo,
    Capabilities,
    Validate,
    Publish,
    AssetList,
    DocumentQuery,
    DocumentDiscover,
    Entrypoint,
    ProjectSettings,
    ProjectFolders,
    Import3dPrepare,
    Import3dGlb,
    Import3dCancel { prepared: Option<String> },
    FunctionPackagePrepare,
    FunctionPackageCancel { prepared: Option<String> },
    FunctionPackageCatalog,
    ResourcePackagePrepare,
    ResourcePackageCancel { prepared: Option<String> },
    ResourcePackageExport,
    ProjectCreate,
    ProjectRecoverCreation,
    ProjectOpen,
    ProjectCompact,
    ProjectRecoveryInfo,
    CommandPrepare,
    DocumentExecute,
    DocumentResultGet,
    DocumentResultAck,
    CommandApply { prepared: Option<String> },
    ProjectSave,
    ProjectSaveSettings,
    DocumentSave,
    HistoryUndo,
    HistoryRedo,
    OperationGet { operation: String },
    OperationWait { operation: String },
    OperationAck { operation: String },
    Request,
    Batch,
    RecipeInspect,
    RecipeRender,
    Run { action: RunCommand },
    RuntimeUi,
    RuntimeDebug,
    HeadlessGraphTrial,
    FunctionPackageExecution { grant: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunCommand {
    Start,
    TestUi,
    Observe,
    Pause,
    Resume,
    Stop,
    CancelStart,
}
impl RunCommand {
    pub fn wire_intent(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::TestUi => "test_ui",
            Self::Observe => "observe",
            Self::Pause => "pause",
            Self::Resume => "resume",
            Self::Stop => "stop",
            Self::CancelStart => "cancel_start",
        }
    }
}

impl Command {
    fn is_document_project_command(&self) -> bool {
        matches!(
            self,
            Self::ProjectCreate
                | Self::ProjectOpen
                | Self::ProjectCompact
                | Self::ProjectRecoveryInfo
                | Self::ProjectInfo
                | Self::AssetList
                | Self::DocumentQuery
                | Self::DocumentExecute
                | Self::Import3dGlb
                | Self::DocumentResultGet
                | Self::DocumentResultAck
                | Self::ProjectSave
        )
    }

    pub fn is_agent(&self) -> bool {
        matches!(
            self,
            Self::AgentContract
                | Self::AgentCapabilities
                | Self::AgentSchema
                | Self::AgentQuery
                | Self::AgentEditPlan
                | Self::AgentEditApply { .. }
                | Self::AgentEditCancel { .. }
                | Self::AgentSave
                | Self::AgentWorkflowValidate
                | Self::AgentWorkflowExplain
                | Self::AgentObserve
                | Self::AgentRunCheck
        )
    }
    pub fn requires_runtime(&self) -> bool {
        matches!(
            self,
            Self::Run { .. }
                | Self::RuntimeUi
                | Self::RuntimeDebug
                | Self::HeadlessGraphTrial
                | Self::FunctionPackageExecution { .. }
        )
    }
    pub fn accepts_input(&self) -> bool {
        matches!(
            self,
            Self::Run { .. }
                | Self::RuntimeUi
                | Self::RuntimeDebug
                | Self::HeadlessGraphTrial
                | Self::FunctionPackageExecution { .. }
                | Self::AgentSchema
                | Self::AgentQuery
                | Self::AgentEditPlan
                | Self::AgentEditApply { .. }
                | Self::AgentSave
                | Self::AgentWorkflowValidate
                | Self::AgentWorkflowExplain
                | Self::AgentWorkflowRun
                | Self::AgentWorkflowRecover
                | Self::AgentObserve
                | Self::AgentRunCheck
                | Self::ProjectSettings
                | Self::ProjectFolders
                | Self::Import3dPrepare
                | Self::Import3dGlb
                | Self::Import3dCancel { .. }
                | Self::FunctionPackagePrepare
                | Self::FunctionPackageCancel { .. }
                | Self::FunctionPackageCatalog
                | Self::ResourcePackagePrepare
                | Self::ResourcePackageCancel { .. }
                | Self::ResourcePackageExport
                | Self::ProjectCreate
                | Self::ProjectRecoverCreation
                | Self::ProjectOpen
                | Self::Validate
                | Self::Publish
                | Self::AssetList
                | Self::DocumentQuery
                | Self::DocumentDiscover
                | Self::Entrypoint
                | Self::Request
                | Self::Batch
                | Self::CommandPrepare
                | Self::DocumentExecute
                | Self::DocumentResultGet
                | Self::DocumentResultAck
                | Self::CommandApply { .. }
                | Self::ProjectSave
                | Self::ProjectSaveSettings
                | Self::SessionClose
                | Self::SessionDiscard
                | Self::RecoveryRestore
                | Self::RecoveryReconcile
                | Self::DocumentSave
                | Self::HistoryUndo
                | Self::HistoryRedo
        )
    }

    fn accepts_timeout(&self) -> bool {
        self.accepts_input() || matches!(self, Self::OperationWait { .. })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParseErrorKind {
    InvalidArguments,
    Unavailable,
}

impl ParseErrorKind {
    pub const fn exit_code(self) -> i32 {
        match self {
            Self::InvalidArguments => 2,
            Self::Unavailable => 5,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub message: String,
}

impl ParseError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: ParseErrorKind::InvalidArguments,
            message: message.into(),
        }
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            kind: ParseErrorKind::Unavailable,
            message: message.into(),
        }
    }

    pub const fn exit_code(&self) -> i32 {
        self.kind.exit_code()
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

#[cfg(test)]
mod tests;
