//! CLI syntax only. Parsing never opens a file, connects to a Host, or executes a request.

use cell_editor::{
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

pub const HELP: &str = "Cell Editor CLI — connect to a GUI/session or host an independent project

Usage:
  cell_editor_cli [--json] [--instance ID | --session ID | --project PATH [--source author|saved]] COMMAND [OPTIONS]

Commands:
  instances                  List running GUI Editor instances
  session list               List running headless author sessions
  session serve              Serve --project PATH --write in the foreground
  session status             Read accepted, recovery-synced and saved prefixes
  session close              Request checked, fully-published session shutdown (JSON input)
  session discard            Explicitly discard all unpublished author state (JSON input)
  recovery list              List validated recovery choices and diagnostics
  recovery restore           Restore one explicitly selected recovery choice (JSON input)
  recovery reconcile         Reconcile an original uncertain save/discard/restore (JSON input)
  attach                     Inspect the selected connection
  project info               Read current project state
  project settings           Query formal author settings/manifest_hash (JSON input)
  project folders            Query the selected directory set only (JSON input)
  project create             GUI lifecycle JSON, or --project PATH --name NAME terminal create
  project recover-creation   Original recovery context JSON; connected or closed --project PATH
  project open               GUI lifecycle JSON, or --project PATH terminal document open
  project compact            Compact unreferenced native document project segments
  import3d prepare           Prepare bounded glTF/GLB import (checked JSON input)
  import3d glb               Import a self-contained GLB in a terminal document project (JSON input)
  import3d cancel [HANDLE]   Cancel an original unconsumed glTF prepared import
  function-package prepare   Prepare a bounded .cellfn import (checked JSON input)
  function-package cancel [HANDLE]  Cancel the original .cellfn prepared import
  function-package catalog   Read the original project function catalog (JSON input)
  package import prepare     Prepare a bounded .cellpack graph (checked JSON input)
  package import apply [HANDLE]  Apply the original opaque package plan once
  package import cancel [HANDLE] Cancel an original unconsumed package plan
  package export             Export resource exchange; requires --output ABS.cellpack
  capabilities               Discover the selected Host's capabilities
  agent observe              Bounded original Run output/diagnostic delta (JSON)
  agent run check            Explicit exact-Run assertions; never starts/replays Run
  agent workflow validate|explain  Offline bounded batch structure/source checks
  agent workflow run         Strict sequential original requests (aggregate reply)
  agent workflow recover     Observe original operations; never replay writes
  agent edit plan            Typed single-command intent; original prepare/review
  agent edit apply [HANDLE]   Original checked apply; explicit context required
  agent edit cancel HANDLE   Release only an unapplied ordinary candidate
  agent save                 Explicit project save with original checked context
  agent contract             Offline Agent result contract (no Host or project)
  agent capabilities         Compact effective CLI/Host capabilities
  agent schema               Authorized domain/operation schema (JSON input)
  agent query                Projected domain read, with bounded pagination (JSON input)
  validate                   Validate the saved main closure for a fixed profile
  publish                    Build/deliver saved main; requires --output ABS_PATH
  asset list                 Query authorized assets (JSON input)
  document query             Query a domain document (JSON input)
  document discover          Discover domain operations (JSON input)
  project entrypoint         Query a project entrypoint (JSON input)
  entrypoint                 Alias for project entrypoint
  operation get ID           Observe one original operation receipt
  operation wait ID          Wait for the original operation receipt
  operation ack ID           Explicitly release a completed receipt payload
  command prepare            Prepare a checked project command (JSON input)
  command execute            Execute a local document project --write command (JSON input)
  command result get         Read a native document command's original outcome (JSON input)
  command result ack         Acknowledge a native document command's complete receipt (JSON input)
  command apply [HANDLE]     Apply an opaque plan with its original context (JSON input)
  project save               Save through the selected session (JSON input)
  project save-settings      Save only project settings through the session (JSON input)
  document save              Save one document through the session (JSON input)
  history undo               Undo through the selected session (JSON input)
  history redo               Redo through the selected session (JSON input)
  run start|test-ui           Start original runtime from author source (typed JSON)
  run observe|pause|resume|stop|cancel-start  Original run/sequence controls (typed JSON)
  run graph-trial             Headless only: exact neutral trial selection (checked JSON)
  runtime ui                 Original typed UI/interface/grant-revoke intent (JSON)
  runtime debug              Original typed debugger control and exact leases (JSON)
  function-package execution grant|revoke  Explicit original package permission request
  recipe inspect             Original saved Recipe CPU report (optional pathtrace)
  recipe render              Original shared RenderJob PNG/EXR (optional pathtrace)
  batch                      Run bounded steps from explicit --file PATH (or -)
  request                    Read one typed read/checked-author Request
  help, --help, -h           Show help without connecting
  version, --version, -V     Show version without connecting

Options (separate option and value with a space):
  --json                     Structured output; logs remain on stderr
  --agent                    Versioned Agent reply; retains original result/exit code
  --instance ID              Select an exact GUI Editor startup ID
  --session ID               Select an exact live headless session startup ID
  --write                    Required explicit access for session serve
  --project PATH             Open a native project read-only, without a GUI
  --document-project         Explicitly select the default document-project command path
  --source author|saved      Project source (default: author); requires --project
  --profile PROFILE          native.raster (default) or web.raster; publication only
  --output PATH              Absolute UTF-8 output; publish .cellapp or package export .cellpack
  --overwrite                Explicitly allow replacement; publish/package export only
  --name NAME                Standalone project create only
  --recipe-asset ID          Saved Recipe selector; original Options codec
  --out NEW_DIRECTORY        Recipe-only new output directory (no overwrite mode)
  --job-timeout-secs N        Recipe job deadline seconds, 1..3600 (default 900)
  --abi compact4|extended8    Original Recipe ABI request; Recipe only
  --format png|exr           Original image container; exr requires recipe render
  --oidn-library ABS_PATH     Original explicit native dependency selector
  --file PATH                JSON input file; '-' means stdin (default)
  --timeout-ms N             Wait budget, 0..30000 ms (default: 30000)
  --no-wait                  Return the original operation receipt without waiting

--json, --instance, --session, --project and --source may appear before or after the command. --file and
--no-wait are available only for JSON-input commands. --timeout-ms is available
for those commands or operation wait, and cannot be combined with --no-wait.
Project and input paths retain the operating system's native path encoding.
Recipe facade project/out/OIDN paths require lossless UTF-8 for machine results.

Runtime commands require the optional CLI runtime feature and an explicit existing
--instance or --session connection. Feature-off named commands return Unsupported
before input/Provider. --project never starts a run.
Original runtime/execution controls retain exact run/owner/object/grant/debug leases.
Raw checked Start/TestUi may pin an exact author context when the Host declares it;
other controls reject Checked wrappers. Named legacy run inputs remain unchanged.
Author edits cannot invalidate Stop merely by advancing the author cursor.
Start retains explicit expected_revision.
run observe requires an explicit run value (null is permitted). Named run bodies
omit intent/method. runtime ui accepts {intent} with an original UI/interface/revoke
RuntimeIntent; runtime debug accepts {control} with an original DebugIntent.
Execution grant/revoke bodies retain all source/package fields and omit action/method;
verification never automatically grants an import.
run graph-trial requires --session and {expected_context,selection}; selection has
exact project,asset,project_revision,document_revision,definition,graph,selected
fields, with selected required and nullable. No GUI trial context is synthesized.
Raw/batch expose only these same original runtime requests when feature-enabled.
Serve service/observe/poll runs at zero simulation time. Only scheduled 60Hz normal
turns advance the original runtime; no socket request mints an extra VM turn.
Original operation receipts, wait/no-wait/ack, typed faults and partial-tick proof
remain unchanged. Run controls never Save, discard, or mutate author history.

Recipe modes are independent Saved --project operations only, before any local
transport/Provider. Enable CLI pathtrace; oidn forwards the original optional OIDN
feature and still requires its explicit library. Default features return Unsupported
before opening the project or reading a body. Recipe accepts no connected/session,
author source, JSON/file input, --no-wait or transport --timeout-ms. Its separate
--job-timeout-secs is passed as seconds to the original Options parser/job deadline.
No size/SPP/batch/exposure/material/denoise overrides or Player profile are exposed.
Inspect/render return the original report_path and warnings, never parsed stdout.
The original new-directory/no-clobber/report completion marker contract is preserved.
Known <=512MiB subset admission is not a full loader/RSS/driver/lifetime budget proof.
Library callers use recipe::execute[_with_cancellation] and retain the returned
original RenderFailure until drain/exit; a CLI Pending is never fabricated.
Publication output paths must be UTF-8; invalid native bytes are rejected, not replaced.

Connected validate/publish require JSON expected_context and expected_revision,
unchanged from the original read; flags select profile/output. They use Checked
and the original operation receipts, never Save or Run. validate builds and fully
reads back the saved-main closure but does not deliver a file. publish reports
build and delivery separately; default no-clobber requires explicit --overwrite.
--project validate/publish instead mean CurrentSaved: one lazy ReadOnly binding,
one captured current published baseline, and the same product service/delivery.
They default to --source saved, reject author/file/JSON/wait controls, and never
reuse a previous CLI startup context. Old explicit source failures are not refreshed.

Standalone project create/open, project info, asset list and document query use the
document format. --source author reads current author documents; saved reads the
saved publication. command execute and project save require --project PATH --write.
session serve --project PATH --write
holds a writable Session until clean shutdown. SIGINT/SIGTERM drain commands and
refuse shutdown while dirty or unknown; save through --session then signal again.
Serve stdout is lifecycle JSONL with --json: session_started (session metadata),
session_close_refused (error, continues serving), session_stopped (clean release).
Each event uses the normal cell.automation_cli_reply envelope.
--session requires an exact ID from session list/startup output; GUI discovery never
selects a headless Host. Batch connects one existing GUI/session; --project is
unsupported. Its cell.automation_cli_batch/version 1 input uses steps with id,
request and optional bind (destination pointer -> {step,pointer}). References copy
complete prior successful results into missing object keys only; no baseline is
overwritten. The first nonzero result stops; earlier edits are not rolled back,
and saving requires an explicit step. Batch limits: 4 MiB input/resolved request,
64 steps, 256 bindings, 64 MiB total output. SessionClose must be last.
Import prepare/cancel require original complete expected_context; prepare retains
expected_revision. Apply uses the same command apply handle/context contract.
No source bytes are read by this frontend or put in JSON. Cancelling is not Undo;
Applying/Unknown handles stay owned by the original engine and are never replayed.
.cellfn import/catalog does not grant execution. Imports use fixed original budgets.
Connected package export body has selection, source (author|saved), original
expected_context/expected_revision; flags provide output. Saved .cellpack uses
saved bodies with the same current Catalog metadata, not D5's historical saved root.
Local --project package export means CurrentSaved, requires only {selection:[...]}
from --file/stdin, and rejects historical/native body fields and wait controls.
Selection is 1..2048 typed entries. Explicit local author source is unsupported.
Project settings returns the formal author view, manifest_hash and original context;
--project --source saved reads logical selected_saved settings; published settings require an explicit typed source query.
Project folders uses the same explicit project/revision/cursor query; --source saved selects logical selected_saved.
Published folders require an explicit project_folders_source request; folders_only is not a complete Saved Explorer.
Standalone create returns the empty project's identity and initial revision.
Standalone open returns the selected read-only project revision.
GUI create/open uses original locator/access/expected_session_generation JSON;
selected headless sessions cannot rebind. GUI lifecycle in batch must be last.
Preview perform, function execution grants and MCP remain unavailable.
Session close/discard and settings save require the complete original
expected_context and expected_revision. Recovery restore/reconcile require the
complete original expected_context and explicit candidate/original operation. Discard is project-wide: unpublished
state and author Undo/Redo are retired under a new author epoch. Recovery restore
requires the explicitly selected identity returned by recovery list; the CLI never
chooses a newest candidate or refreshes a stale baseline. Close never implies
save or discard; an unresolved result leaves the original service available.
Recovery reconcile targets the exact original uncertain save/discard/restore
operation with its unchanged context, receives its own operation receipt, and
reports reconciled_operation. After a lost connection, observe the known original
operation IDs; never replay the original write to resolve uncertainty.
Connected authoring commands
require the original query context and a Host declaring strict_author_context.
Prepare/save/history retain the original expected_revision field. Apply takes
{expected_context} with HANDLE, or {prepared,expected_context} without HANDLE.
The CLI never supplies a missing context or falls back to legacy writes.
Pending/Unknown receipts are not completed edits; query the original operation,
never replay it or acknowledge it automatically. Use operation ack ID only after
retaining the complete result; Pending/Unknown cannot be acknowledged. Ack is
explicit (also raw/batch operation_ack), needs no Checked context. The named ack
command has no wait/no-wait controls. A wait timeout or --no-wait
with a pending receipt returns the undetermined-result exit code (7).
";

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

/// Parse arguments after argv[0], retaining file paths as native `OsString`s.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<CliArgs, ParseError> {
    let mut args = args.into_iter();
    let mut json = false;
    let mut instance = None;
    let mut session = None;
    let mut write = false;
    let mut project = None;
    let mut document_project = false;
    let mut source = None;
    let mut agent = false;
    let mut input = None;
    let mut timeout_ms = None;
    let mut no_wait = false;
    let mut profile = None;
    let mut output = None;
    let mut overwrite = false;
    let mut name = None;
    let mut creation_profile = None;
    let mut recipe_asset = None;
    let mut recipe_out = None;
    let mut recipe_timeout = None;
    let mut recipe_abi = None;
    let mut recipe_format = None;
    let mut recipe_oidn = None;
    let mut help = false;
    let mut version = false;
    let mut words = Vec::new();

    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--json") => set_flag(&mut json, "--json")?,
            Some("--agent") => set_flag(&mut agent, "--agent")?,
            Some("--instance") => {
                if instance.is_some() {
                    return Err(ParseError::invalid("--instance may be specified only once"));
                }
                instance = Some(text_value(&mut args, "--instance")?);
            }
            Some("--project") => {
                if project.is_some() {
                    return Err(ParseError::invalid("--project may be specified only once"));
                }
                project = Some(PathBuf::from(option_value(&mut args, "--project", false)?));
            }
            Some("--document-project") => set_flag(&mut document_project, "--document-project")?,
            Some("--source") => {
                if source.is_some() {
                    return Err(ParseError::invalid("--source may be specified only once"));
                }
                source = Some(match text_value(&mut args, "--source")?.as_str() {
                    "author" => ProjectSource::Author,
                    "saved" => ProjectSource::Saved,
                    _ => return Err(ParseError::invalid("--source requires author or saved")),
                });
            }
            Some("--recipe-asset") => {
                if recipe_asset.is_some() {
                    return Err(ParseError::invalid(
                        "--recipe-asset may be specified only once",
                    ));
                }
                recipe_asset = Some(option_value(&mut args, "--recipe-asset", false)?);
            }
            Some("--out") => {
                if recipe_out.is_some() {
                    return Err(ParseError::invalid("--out may be specified only once"));
                }
                recipe_out = Some(PathBuf::from(option_value(&mut args, "--out", false)?));
            }
            Some("--job-timeout-secs") => {
                if recipe_timeout.is_some() {
                    return Err(ParseError::invalid(
                        "--job-timeout-secs may be specified only once",
                    ));
                }
                recipe_timeout = Some(option_value(&mut args, "--job-timeout-secs", false)?);
            }
            Some("--abi") => {
                if recipe_abi.is_some() {
                    return Err(ParseError::invalid("--abi may be specified only once"));
                }
                recipe_abi = Some(option_value(&mut args, "--abi", false)?);
            }
            Some("--format") => {
                if recipe_format.is_some() {
                    return Err(ParseError::invalid("--format may be specified only once"));
                }
                recipe_format = Some(option_value(&mut args, "--format", false)?);
            }
            Some("--oidn-library") => {
                if recipe_oidn.is_some() {
                    return Err(ParseError::invalid(
                        "--oidn-library may be specified only once",
                    ));
                }
                recipe_oidn = Some(PathBuf::from(option_value(
                    &mut args,
                    "--oidn-library",
                    false,
                )?));
            }
            Some("--name") => {
                if name.is_some() {
                    return Err(ParseError::invalid("--name may be specified only once"));
                }
                name = Some(text_value(&mut args, "--name")?);
            }
            Some("--creation-profile") => {
                if creation_profile.is_some() {
                    return Err(ParseError::invalid(
                        "--creation-profile may be specified only once",
                    ));
                }
                let value = text_value(&mut args, "--creation-profile")?;
                if value.is_empty()
                    || value.len() > 128
                    || !value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                {
                    return Err(ParseError::invalid(
                        "--creation-profile requires an exact registered ASCII profile ID (1..128 bytes)",
                    ));
                }
                creation_profile = Some(value);
            }
            Some("--profile") => {
                if profile.is_some() {
                    return Err(ParseError::invalid("--profile may be specified only once"));
                }
                profile = Some(
                    text_value(&mut args, "--profile")?
                        .parse::<PublicationProfile>()
                        .map_err(ParseError::invalid)?,
                );
            }
            Some("--output") => {
                if output.is_some() {
                    return Err(ParseError::invalid("--output may be specified only once"));
                }
                output = Some(PathBuf::from(option_value(&mut args, "--output", false)?));
            }
            Some("--overwrite") => set_flag(&mut overwrite, "--overwrite")?,
            Some("--file") => {
                if input.is_some() {
                    return Err(ParseError::invalid("--file may be specified only once"));
                }
                let path = option_value(&mut args, "--file", true)?;
                input = Some(if path == "-" {
                    InputSource::Stdin
                } else {
                    InputSource::File(PathBuf::from(path))
                });
            }
            Some("--timeout-ms") => {
                if timeout_ms.is_some() {
                    return Err(ParseError::invalid(
                        "--timeout-ms may be specified only once",
                    ));
                }
                let value = text_value(&mut args, "--timeout-ms")?;
                if !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(ParseError::invalid(
                        "--timeout-ms requires an integer from 0 to 30000",
                    ));
                }
                timeout_ms = Some(
                    value
                        .parse::<u64>()
                        .ok()
                        .filter(|value| *value <= MAX_TIMEOUT_MS)
                        .ok_or_else(|| {
                            ParseError::invalid("--timeout-ms must be between 0 and 30000")
                        })?,
                );
            }
            Some("--no-wait") => set_flag(&mut no_wait, "--no-wait")?,
            Some("--help" | "-h") => set_flag(&mut help, "--help")?,
            Some("--version" | "-V") => set_flag(&mut version, "--version")?,
            Some("--session") => {
                if session.is_some() {
                    return Err(ParseError::invalid("--session may be specified only once"));
                }
                session = Some(text_value(&mut args, "--session")?);
            }
            Some("--write") => set_flag(&mut write, "--write")?,
            _ if arg.as_encoded_bytes().starts_with(b"-") => {
                // The command itself is unavailable; do not reinterpret its
                // future options (for example `session recover --discard`) as a
                // current command or give it a dispatchable fallback.
                if let Err(error) = parse_command(&words)
                    && error.kind == ParseErrorKind::Unavailable
                {
                    return Err(error);
                }
                return Err(ParseError::invalid(format!(
                    "unknown option {}; use --help (option values use a separate argument)",
                    arg.to_string_lossy()
                )));
            }
            _ => {
                let word = arg.into_string().map_err(|_| {
                    ParseError::invalid("command names and operation IDs must be valid UTF-8")
                })?;
                if word.is_empty() {
                    return Err(ParseError::invalid("empty command argument"));
                }
                words.push(word);
            }
        }
    }

    if help && version {
        return Err(ParseError::invalid(
            "--help and --version cannot be combined",
        ));
    }
    if version && !words.is_empty() {
        return Err(ParseError::invalid(
            "--version cannot be combined with a command",
        ));
    }
    let mut command = if version {
        Command::Version
    } else {
        parse_command(&words)?
    };
    if help {
        command = Command::Help;
    }

    let is_recipe = matches!(command, Command::RecipeInspect | Command::RecipeRender);
    let has_recipe_options = recipe_asset.is_some()
        || recipe_out.is_some()
        || recipe_timeout.is_some()
        || recipe_abi.is_some()
        || recipe_format.is_some()
        || recipe_oidn.is_some();
    if has_recipe_options && !is_recipe && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "Recipe selectors are only available for recipe inspect/render",
        ));
    }
    let recipe = if is_recipe {
        if project.is_none() || instance.is_some() || session.is_some() {
            return Err(ParseError::invalid(
                "recipe inspect/render requires one independent --project Saved reader; connected/session mode is unavailable",
            ));
        }
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "recipe inspect/render supports saved Recipe sources only",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "recipe accepts no JSON/body/response-wait controls; --job-timeout-secs is the original seconds deadline",
            ));
        }
        source = Some(ProjectSource::Saved);
        Some(RecipeArgs {
            asset: recipe_asset
                .ok_or_else(|| ParseError::invalid("recipe requires --recipe-asset ID"))?,
            out: recipe_out
                .ok_or_else(|| ParseError::invalid("recipe requires --out NEW_DIRECTORY"))?,
            job_timeout_secs: recipe_timeout,
            abi: recipe_abi,
            format: recipe_format,
            oidn_library: recipe_oidn,
        })
    } else {
        None
    };
    if command.requires_runtime() {
        if !cfg!(feature = "runtime") {
            return Err(ParseError::unavailable(
                "runtime commands require the optional CLI runtime feature; no input or project was opened",
            ));
        }
        if project.is_some() || (instance.is_none() && session.is_none()) {
            return Err(ParseError::unavailable(
                "runtime commands require an explicit --instance or --session connection; --project is read-only",
            ));
        }
        if command == Command::HeadlessGraphTrial && session.is_none() {
            return Err(ParseError::unavailable(
                "run graph-trial requires an explicit headless --session; GUI trial context is unavailable",
            ));
        }
    }
    if creation_profile.is_some()
        && !(matches!(command, Command::ProjectCreate) && project.is_some())
        && command != Command::Help
    {
        return Err(ParseError::invalid(
            "--creation-profile is only for closed project create --project PATH",
        ));
    }
    let publication = matches!(command, Command::Validate | Command::Publish);
    if profile.is_some() && !publication && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "--profile is only available for validate/publish",
        ));
    }
    if (output.is_some() || overwrite)
        && !matches!(
            command,
            Command::Publish | Command::ResourcePackageExport | Command::Help
        )
    {
        return Err(ParseError::invalid(
            "--output/--overwrite are only available for publish/package export",
        ));
    }
    if matches!(command, Command::Publish) {
        let path = output
            .as_ref()
            .ok_or_else(|| ParseError::invalid("publish requires --output ABS_PATH"))?;
        let text = path.to_str().ok_or_else(|| {
            ParseError::invalid("publication output requires a lossless UTF-8 native path")
        })?;
        NativeOutput {
            path: text.into(),
            overwrite,
        }
        .validate()
        .map_err(|error| ParseError::invalid(error.to_string()))?;
    }
    if matches!(command, Command::ResourcePackageExport) {
        let path = output
            .as_ref()
            .and_then(|path| path.to_str())
            .ok_or_else(|| {
                ParseError::invalid("package export requires lossless UTF-8 --output ABS.cellpack")
            })?;
        PackageOutput {
            path: path.into(),
            overwrite,
        }
        .validate()
        .map_err(|error| ParseError::invalid(error.to_string()))?;
    }
    if command == Command::ProjectRecoverCreation
        && project.is_some()
        && (source.is_some() || write || no_wait || timeout_ms.is_some())
    {
        return Err(ParseError::invalid(
            "closed creation recovery is terminal, without source/write/wait controls",
        ));
    }

    if name.is_some()
        && !(matches!(command, Command::ProjectCreate) && project.is_some())
        && !matches!(command, Command::Help)
    {
        return Err(ParseError::invalid(
            "--name is only for standalone project create --project PATH",
        ));
    }
    if matches!(command, Command::ProjectCreate) && project.is_some() {
        if name.is_none() {
            return Err(ParseError::invalid(
                "standalone project create requires --name NAME",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() || source.is_some() || write {
            return Err(ParseError::invalid(
                "standalone create is a terminal Provider operation, without input/source/write/wait controls",
            ));
        }
    }
    if matches!(command, Command::ResourcePackageExport) && project.is_some() {
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "independent package export supports CurrentSaved only; explicit author is unavailable",
            ));
        }
        if no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "CurrentSaved package export completes locally without cross-process wait controls",
            ));
        }
        source = Some(ProjectSource::Saved);
    }
    if publication && project.is_some() {
        if source == Some(ProjectSource::Author) {
            return Err(ParseError::unavailable(
                "independent publication supports CurrentSaved only; --source author is unavailable",
            ));
        }
        if input.is_some() || no_wait || timeout_ms.is_some() {
            return Err(ParseError::invalid(
                "CurrentSaved publication accepts no --file/JSON or wait controls; it completes on this read-only binding",
            ));
        }
        source = Some(ProjectSource::Saved);
    }
    if matches!(command, Command::Batch) {
        if project.is_some() {
            return Err(ParseError::unavailable(
                "batch only connects an existing GUI/headless session; --project remains read-only",
            ));
        }
        if input.is_none() {
            return Err(ParseError::invalid(
                "batch requires explicit --file PATH (or --file -)",
            ));
        }
    }
    if input.is_some() && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--file is only available for JSON-input commands",
        ));
    }
    if no_wait && !command.accepts_input() {
        return Err(ParseError::invalid(
            "--no-wait is only available for JSON-input commands that may return an operation",
        ));
    }
    if timeout_ms.is_some() && !command.accepts_timeout() {
        return Err(ParseError::invalid(
            "--timeout-ms is only available for JSON-input commands or operation wait",
        ));
    }
    if no_wait && timeout_ms.is_some() {
        return Err(ParseError::invalid(
            "--no-wait and --timeout-ms cannot be combined",
        ));
    }
    if usize::from(instance.is_some())
        + usize::from(session.is_some())
        + usize::from(project.is_some())
        > 1
    {
        return Err(ParseError::invalid(
            "--instance, --session and --project are mutually exclusive",
        ));
    }
    if source.is_some() && project.is_none() {
        return Err(ParseError::invalid("--source requires --project"));
    }
    if matches!(command, Command::Instances | Command::SessionList)
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "discovery commands do not accept a target selector",
        ));
    }
    if (document_project || (project.is_some() && command.is_document_project_command()))
        && !matches!(command, Command::Help | Command::Version)
    {
        if project.is_none() {
            return Err(ParseError::invalid(
                "--document-project requires --project PATH",
            ));
        }
        if no_wait || timeout_ms.is_some() || creation_profile.is_some() {
            return Err(ParseError::invalid(
                "--document-project uses a terminal result and creates an empty project",
            ));
        }
        match command {
            Command::DocumentExecute
            | Command::Import3dGlb
            | Command::ProjectSave
            | Command::ProjectCompact
            | Command::DocumentResultAck => {
                if !write || source == Some(ProjectSource::Saved) {
                    return Err(ParseError::invalid(
                        "document project commands require --write and the author source",
                    ));
                }
            }
            Command::DocumentResultGet => {}
            Command::ProjectCreate
            | Command::ProjectOpen
            | Command::ProjectInfo
            | Command::AssetList
            | Command::DocumentQuery => {
                if write || (command == Command::ProjectOpen && input.is_some()) {
                    return Err(ParseError::invalid(
                        "document project create/open/info/list/query uses a terminal invocation without --write",
                    ));
                }
            }
            _ => {
                return Err(ParseError::unavailable(
                    "command unavailable for document projects",
                ));
            }
        }
    } else if matches!(
        command,
        Command::DocumentExecute
            | Command::Import3dGlb
            | Command::DocumentResultGet
            | Command::DocumentResultAck
            | Command::ProjectCompact
    ) {
        return Err(ParseError::invalid(
            "document project command requires --project PATH",
        ));
    } else if command == Command::SessionServe {
        if project.is_none() || !write {
            return Err(ParseError::invalid(
                "foreground session serve requires --project PATH --write",
            ));
        }
        if source.is_some() {
            return Err(ParseError::invalid(
                "foreground open accepts no source/JSON/wait controls; use C3 reads for a reader",
            ));
        }
    } else if write && !matches!(command, Command::Help) {
        return Err(ParseError::invalid(
            "--write is only available for session serve",
        ));
    }
    if words.is_empty()
        && !help
        && !version
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "a command is required after a target selector",
        ));
    }

    if agent
        && (matches!(
            command,
            Command::AgentWorkflowRun
                | Command::AgentWorkflowRecover
                | Command::Batch
                | Command::SessionServe
                | Command::RecipeInspect
                | Command::RecipeRender
        ))
    {
        return Err(ParseError::unavailable(
            "--agent is a single-reply profile; batch, serving and Recipe retain their original result contracts",
        ));
    }
    if command == Command::AgentContract
        && (instance.is_some() || session.is_some() || project.is_some())
    {
        return Err(ParseError::invalid(
            "agent contract is offline and accepts no target selector",
        ));
    }
    Ok(CliArgs {
        json,
        agent,
        instance,
        session,
        project,
        document_project,
        write,
        source: source.unwrap_or_default(),
        command,
        input: input.unwrap_or(InputSource::Stdin),
        timeout_ms: timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS),
        no_wait,
        profile: profile.unwrap_or_default(),
        output,
        overwrite,
        name,
        creation_profile,
        recipe,
    })
}

fn set_flag(seen: &mut bool, name: &str) -> Result<(), ParseError> {
    if *seen {
        return Err(ParseError::invalid(format!(
            "{name} may be specified only once"
        )));
    }
    *seen = true;
    Ok(())
}

fn option_value(
    args: &mut impl Iterator<Item = OsString>,
    name: &str,
    allow_stdin: bool,
) -> Result<OsString, ParseError> {
    let value = args
        .next()
        .ok_or_else(|| ParseError::invalid(format!("{name} requires a value")))?;
    if value.is_empty()
        || (value.as_encoded_bytes().starts_with(b"-") && !(allow_stdin && value == "-"))
    {
        return Err(ParseError::invalid(format!(
            "{name} requires a value; prefix a path beginning with '-' with './'"
        )));
    }
    Ok(value)
}

fn text_value(args: &mut impl Iterator<Item = OsString>, name: &str) -> Result<String, ParseError> {
    option_value(args, name, false)?
        .into_string()
        .map_err(|_| ParseError::invalid(format!("{name} requires valid UTF-8")))
}

fn parse_command(words: &[String]) -> Result<Command, ParseError> {
    let words: Vec<_> = words.iter().map(String::as_str).collect();
    let command = match words.as_slice() {
        [] | ["help"] => Command::Help,
        ["version"] => Command::Version,
        ["agent", "contract"] => Command::AgentContract,
        ["agent", "capabilities"] => Command::AgentCapabilities,
        ["agent", "schema"] => Command::AgentSchema,
        ["agent", "query"] => Command::AgentQuery,
        ["agent", "edit", "plan"] => Command::AgentEditPlan,
        ["agent", "edit", "apply"] => Command::AgentEditApply { prepared: None },
        ["agent", "edit", "apply", prepared] => Command::AgentEditApply {
            prepared: Some((*prepared).into()),
        },
        ["agent", "edit", "cancel", prepared] => Command::AgentEditCancel {
            prepared: (*prepared).into(),
        },
        ["agent", "save"] => Command::AgentSave,
        ["agent", "workflow", "validate"] => Command::AgentWorkflowValidate,
        ["agent", "workflow", "explain"] => Command::AgentWorkflowExplain,
        ["agent", "workflow", "run"] => Command::AgentWorkflowRun,
        ["agent", "workflow", "recover"] => Command::AgentWorkflowRecover,
        ["agent", "observe"] => Command::AgentObserve,
        ["agent", "run", "check"] => Command::AgentRunCheck,
        ["instances"] => Command::Instances,
        ["session", "list"] => Command::SessionList,
        ["session", "serve"] => Command::SessionServe,
        ["session", "status"] => Command::SessionStatus,
        ["session", "close"] => Command::SessionClose,
        ["session", "discard"] => Command::SessionDiscard,
        ["recovery", "list"] => Command::RecoveryList,
        ["recovery", "restore"] => Command::RecoveryRestore,
        ["recovery", "reconcile"] => Command::RecoveryReconcile,
        ["attach"] => Command::Attach,
        ["project", "settings"] => Command::ProjectSettings,
        ["project", "folders"] => Command::ProjectFolders,
        ["project", "create"] => Command::ProjectCreate,
        ["project", "recover-creation"] => Command::ProjectRecoverCreation,
        ["project", "open"] => Command::ProjectOpen,
        ["project", "compact"] => Command::ProjectCompact,
        ["import3d", "prepare"] => Command::Import3dPrepare,
        ["import3d", "glb"] => Command::Import3dGlb,
        ["import3d", "cancel"] => Command::Import3dCancel { prepared: None },
        ["import3d", "cancel", prepared] => Command::Import3dCancel {
            prepared: Some((*prepared).into()),
        },
        ["function-package", "prepare"] => Command::FunctionPackagePrepare,
        ["function-package", "catalog"] => Command::FunctionPackageCatalog,
        ["function-package", "cancel"] => Command::FunctionPackageCancel { prepared: None },
        ["function-package", "cancel", prepared] => Command::FunctionPackageCancel {
            prepared: Some((*prepared).into()),
        },
        ["package", "import", "prepare"] => Command::ResourcePackagePrepare,
        ["package", "import", "apply"] => Command::CommandApply { prepared: None },
        ["package", "import", "apply", prepared] => Command::CommandApply {
            prepared: Some((*prepared).into()),
        },
        ["package", "import", "cancel"] => Command::ResourcePackageCancel { prepared: None },
        ["package", "import", "cancel", prepared] => Command::ResourcePackageCancel {
            prepared: Some((*prepared).into()),
        },
        ["package", "export"] => Command::ResourcePackageExport,
        ["project", "info"] => Command::ProjectInfo,
        ["capabilities"] => Command::Capabilities,
        ["validate"] => Command::Validate,
        ["publish"] => Command::Publish,
        ["asset", "list"] => Command::AssetList,
        ["document", "query"] => Command::DocumentQuery,
        ["document", "discover"] => Command::DocumentDiscover,
        ["project", "entrypoint"] | ["entrypoint"] => Command::Entrypoint,
        ["operation", "get", operation] => Command::OperationGet {
            operation: (*operation).to_owned(),
        },
        ["operation", "wait", operation] => Command::OperationWait {
            operation: (*operation).to_owned(),
        },
        ["operation", "ack", operation] => Command::OperationAck {
            operation: (*operation).to_owned(),
        },
        [
            "run",
            action @ ("start" | "test-ui" | "observe" | "pause" | "resume" | "stop"
            | "cancel-start"),
        ] => Command::Run {
            action: match *action {
                "start" => RunCommand::Start,
                "test-ui" => RunCommand::TestUi,
                "observe" => RunCommand::Observe,
                "pause" => RunCommand::Pause,
                "resume" => RunCommand::Resume,
                "stop" => RunCommand::Stop,
                "cancel-start" => RunCommand::CancelStart,
                _ => unreachable!(),
            },
        },
        ["run", "graph-trial"] => Command::HeadlessGraphTrial,
        ["runtime", "ui"] => Command::RuntimeUi,
        ["runtime", "debug"] => Command::RuntimeDebug,
        ["function-package", "execution", "grant"] => {
            Command::FunctionPackageExecution { grant: true }
        }
        ["function-package", "execution", "revoke"] => {
            Command::FunctionPackageExecution { grant: false }
        }
        ["request"] => Command::Request,
        ["batch"] => Command::Batch,
        ["recipe", "inspect"] => Command::RecipeInspect,
        ["recipe", "render"] => Command::RecipeRender,
        ["command", "prepare"] => Command::CommandPrepare,
        ["command", "execute"] => Command::DocumentExecute,
        ["command", "result", "get"] => Command::DocumentResultGet,
        ["command", "result", "ack"] => Command::DocumentResultAck,
        ["command", "apply"] => Command::CommandApply { prepared: None },
        ["command", "apply", prepared] => Command::CommandApply {
            prepared: Some((*prepared).to_owned()),
        },
        ["project", "save"] => Command::ProjectSave,
        ["project", "save-settings"] => Command::ProjectSaveSettings,
        ["document", "save"] => Command::DocumentSave,
        ["history", "undo"] => Command::HistoryUndo,
        ["history", "redo"] => Command::HistoryRedo,
        [
            "session" | "headless" | "mcp" | "run" | "export" | "render" | "preview",
            ..,
        ]
        | [
            "prepare" | "apply" | "save" | "saveall" | "undo" | "redo" | "history" | "ack",
            ..,
        ]
        | ["command", "prepare" | "apply", ..]
        | [
            "project",
            "create" | "open" | "save" | "close" | "import" | "export",
            ..,
        ]
        | ["document", "save" | "edit", ..]
        | [
            "asset",
            "create" | "delete" | "rename" | "move" | "import" | "export",
            ..,
        ]
        | ["operation", "cancel", ..]
        | ["batch", ..] => {
            return Err(ParseError::unavailable(
                "this command is unavailable; use project reads or connected checked authoring commands",
            ));
        }
        ["operation", "get" | "wait" | "ack"] => {
            return Err(ParseError::invalid("operation get/wait/ack requires an ID"));
        }
        _ => {
            return Err(ParseError::invalid(
                "unknown command or unexpected arguments; use --help",
            ));
        }
    };
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Result<CliArgs, ParseError> {
        parse(values.iter().map(OsString::from))
    }

    #[test]
    fn selectors_and_flags_preserve_the_same_command_in_either_position() {
        let before = arguments(&["--json", "--instance", "editor-a", "project", "info"]).unwrap();
        let after = arguments(&["project", "--json", "info", "--instance", "editor-a"]).unwrap();
        assert_eq!(before, after);
        assert_eq!(before.command, Command::ProjectInfo);
        assert_eq!(before.instance.as_deref(), Some("editor-a"));
    }

    #[test]
    fn independent_selectors_preserve_default_source_and_native_path() {
        let default = arguments(&["--project", "Project.cell", "project", "info"]).unwrap();
        assert_eq!(default.project, Some(PathBuf::from("Project.cell")));
        assert_eq!(default.source, ProjectSource::Author);
        let before = arguments(&[
            "--source",
            "saved",
            "--project",
            "Project.cell",
            "document",
            "query",
        ])
        .unwrap();
        let after = arguments(&[
            "document",
            "--project",
            "Project.cell",
            "query",
            "--source",
            "saved",
        ])
        .unwrap();
        assert_eq!(before, after);
        assert_eq!(before.source, ProjectSource::Saved);
        for input in [
            vec![
                "--instance",
                "a",
                "--project",
                "Project.cell",
                "project",
                "info",
            ],
            vec!["--source", "author", "project", "info"],
            vec!["--instance", "a", "--source", "saved", "project", "info"],
            vec![
                "--project",
                "Project.cell",
                "--source",
                "other",
                "project",
                "info",
            ],
            vec![
                "--project",
                "Project.cell",
                "--source",
                "author",
                "--source",
                "saved",
                "project",
                "info",
            ],
            vec![
                "--project",
                "Project.cell",
                "--project",
                "Other.cell",
                "project",
                "info",
            ],
            vec!["--project", "Project.cell", "instances"],
            vec!["--project", "Project.cell"],
            vec!["--project"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn headless_session_syntax_requires_explicit_writer_and_exact_selector() {
        let serve =
            arguments(&["session", "serve", "--project", "Project.cell", "--write"]).unwrap();
        assert_eq!(serve.command, Command::SessionServe);
        assert_eq!(serve.project, Some(PathBuf::from("Project.cell")));
        assert_eq!(
            arguments(&["session", "list"]).unwrap().command,
            Command::SessionList
        );
        let before =
            arguments(&["--session", "exact-startup", "--json", "project", "info"]).unwrap();
        let after =
            arguments(&["project", "info", "--session", "exact-startup", "--json"]).unwrap();
        assert_eq!(before, after);
        assert_eq!(before.session.as_deref(), Some("exact-startup"));
        for input in [
            vec!["session", "serve", "--project", "Project.cell"],
            vec!["session", "serve", "--write"],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--source",
                "author",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--file",
                "-",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--no-wait",
            ],
            vec![
                "session",
                "serve",
                "--project",
                "Project.cell",
                "--write",
                "--timeout-ms",
                "0",
            ],
            vec!["--write", "project", "info"],
            vec!["--session", "s", "--instance", "g", "project", "info"],
            vec!["--session", "s", "--project", "p", "project", "info"],
            vec!["--session", "s", "--source", "saved", "project", "info"],
            vec!["--session", "s", "--session", "s", "attach"],
            vec!["--session", "s", "instances"],
            vec!["--session", "s", "session", "list"],
            vec!["--session", "s"],
            vec!["--session"],
            vec!["--session=s", "project", "info"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn runtime_syntax_has_one_optional_connected_surface_and_preserves_wait_controls() {
        for (words, expected) in [
            (
                vec!["run", "start"],
                Command::Run {
                    action: RunCommand::Start,
                },
            ),
            (
                vec!["run", "test-ui"],
                Command::Run {
                    action: RunCommand::TestUi,
                },
            ),
            (
                vec!["run", "cancel-start"],
                Command::Run {
                    action: RunCommand::CancelStart,
                },
            ),
            (vec!["runtime", "ui"], Command::RuntimeUi),
            (vec!["runtime", "debug"], Command::RuntimeDebug),
            (vec!["run", "graph-trial"], Command::HeadlessGraphTrial),
            (
                vec!["function-package", "execution", "grant"],
                Command::FunctionPackageExecution { grant: true },
            ),
        ] {
            let mut command = vec!["--session", "exact"];
            command.extend(words);
            if cfg!(feature = "runtime") {
                let parsed = arguments(&command).unwrap();
                assert_eq!(parsed.command, expected);
                assert!(parsed.command.accepts_input());
                command.extend(["--file", "-", "--no-wait"]);
                let parsed = arguments(&command).unwrap();
                assert!(parsed.no_wait);
            } else {
                assert_eq!(arguments(&command).unwrap_err().exit_code(), 5);
            }
        }
    }

    #[test]
    fn unavailable_modes_never_produce_dispatchable_arguments() {
        for input in [vec!["preview", "perform"], vec!["mcp"]] {
            let error = arguments(&input).unwrap_err();
            assert_eq!(error.kind, ParseErrorKind::Unavailable, "{input:?}");
            assert_eq!(error.exit_code(), 5);
        }
    }

    #[test]
    fn checked_authoring_commands_require_json_input_but_retain_optional_plan_handle() {
        for (words, expected) in [
            (vec!["command", "prepare"], Command::CommandPrepare),
            (vec!["project", "save"], Command::ProjectSave),
            (vec!["document", "save"], Command::DocumentSave),
            (vec!["history", "undo"], Command::HistoryUndo),
            (vec!["history", "redo"], Command::HistoryRedo),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert!(parsed.command.accepts_input());
        }
        let parsed = arguments(&[
            "command",
            "apply",
            "opaque-plan",
            "--file",
            "-",
            "--no-wait",
        ])
        .unwrap();
        assert_eq!(
            parsed.command,
            Command::CommandApply {
                prepared: Some("opaque-plan".into())
            }
        );
        assert!(parsed.no_wait);
    }

    #[test]
    fn lifecycle_and_recovery_syntax_keep_read_and_checked_input_boundaries() {
        for (words, expected, input) in [
            (vec!["session", "status"], Command::SessionStatus, false),
            (vec!["recovery", "list"], Command::RecoveryList, false),
            (vec!["session", "close"], Command::SessionClose, true),
            (vec!["session", "discard"], Command::SessionDiscard, true),
            (
                vec!["project", "save-settings"],
                Command::ProjectSaveSettings,
                true,
            ),
            (vec!["recovery", "restore"], Command::RecoveryRestore, true),
            (
                vec!["recovery", "reconcile"],
                Command::RecoveryReconcile,
                true,
            ),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert_eq!(parsed.command.accepts_input(), input);
            let mut with_input = words.clone();
            with_input.extend(["--file", "-", "--no-wait"]);
            if input {
                let parsed = arguments(&with_input).unwrap();
                assert!(parsed.no_wait);
            } else {
                assert_eq!(
                    arguments(&with_input).unwrap_err().kind,
                    ParseErrorKind::InvalidArguments
                );
            }
        }
        for input in [
            vec!["recovery", "restore", "newest"],
            vec!["recovery", "restore", "--latest"],
            vec!["session", "close", "--discard"],
            vec!["session", "close", "--save"],
            vec!["session", "discard", "--force"],
            vec!["recovery", "list", "--no-wait"],
        ] {
            assert!(arguments(&input).is_err(), "{input:?}");
        }
    }

    #[test]
    fn batch_requires_explicit_input_and_only_existing_session_selectors() {
        let parsed =
            arguments(&["--session", "startup", "batch", "--file", "-", "--no-wait"]).unwrap();
        assert_eq!(parsed.command, Command::Batch);
        assert!(parsed.no_wait);
        assert_eq!(
            arguments(&["batch", "--file", "batch.json", "--timeout-ms", "0"])
                .unwrap()
                .timeout_ms,
            0
        );
        for input in [
            vec!["batch"],
            vec!["batch", "--file"],
            vec!["batch", "--file", "-", "--write"],
            vec!["batch", "--file", "-", "--no-wait", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
        assert_eq!(
            arguments(&[
                "--project",
                "Project.cell",
                "batch",
                "--file",
                "absent.json"
            ])
            .unwrap_err()
            .kind,
            ParseErrorKind::Unavailable
        );
    }

    #[test]
    fn explicit_ack_is_a_bounded_id_command_without_input_or_wait_controls() {
        let parsed = arguments(&["--session", "startup", "operation", "ack", "original"]).unwrap();
        assert_eq!(
            parsed.command,
            Command::OperationAck {
                operation: "original".into()
            }
        );
        assert!(!parsed.command.accepts_input());
        for input in [
            vec!["operation", "ack"],
            vec!["operation", "ack", "original", "--file", "-"],
            vec!["operation", "ack", "original", "--no-wait"],
            vec!["operation", "ack", "original", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[test]
    fn publication_flags_are_fixed_and_source_modes_are_explicit() {
        let local = arguments(&["--project", "Saved.cell", "validate"]).unwrap();
        assert_eq!(local.source, ProjectSource::Saved);
        assert_eq!(local.profile, PublicationProfile::NativeRaster);
        let connected = arguments(&[
            "publish",
            "--profile",
            "web.raster",
            "--output",
            "/Volumes/App/codex/Cell-editor-cli/c5a/test.cellapp",
            "--overwrite",
        ])
        .unwrap();
        assert_eq!(connected.command, Command::Publish);
        assert_eq!(connected.profile, PublicationProfile::WebRaster);
        assert!(connected.overwrite);
        for input in [
            vec!["publish"],
            vec!["validate", "--output", "/tmp/no.cellapp"],
            vec!["validate", "--overwrite"],
            vec!["project", "info", "--profile", "native.raster"],
            vec!["validate", "--profile", "pathtrace"],
            vec![
                "validate",
                "--profile",
                "web.raster",
                "--profile",
                "native.raster",
            ],
            vec!["publish", "--output", "relative.cellapp"],
            vec![
                "publish",
                "--output",
                "/tmp/a.cellapp",
                "--output",
                "/tmp/b.cellapp",
            ],
            vec![
                "publish",
                "--output",
                "/tmp/a.cellapp",
                "--overwrite",
                "--overwrite",
            ],
            vec!["--project", "Saved.cell", "validate", "--file", "-"],
            vec!["--project", "Saved.cell", "validate", "--no-wait"],
            vec!["--project", "Saved.cell", "validate", "--timeout-ms", "0"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
        assert_eq!(
            arguments(&["--project", "Saved.cell", "--source", "author", "validate"])
                .unwrap_err()
                .kind,
            ParseErrorKind::Unavailable
        );
        assert_eq!(
            arguments(&["--project", "Saved.cell", "project", "info"])
                .unwrap()
                .source,
            ProjectSource::Author,
            "C3 read default is unchanged"
        );
    }

    #[cfg(unix)]
    #[test]
    fn publication_output_rejects_native_non_utf8_instead_of_lossy_conversion() {
        use std::os::unix::ffi::OsStringExt;
        let path =
            OsString::from_vec(b"/Volumes/App/codex/Cell-editor-cli/c5a/\xff.cellapp".to_vec());
        let error =
            parse([OsString::from("publish"), OsString::from("--output"), path]).unwrap_err();
        assert_eq!(error.kind, ParseErrorKind::InvalidArguments);
        assert!(error.message.contains("UTF-8"));
    }

    #[test]
    fn c5b_named_imports_use_explicit_handles_and_original_apply_alias() {
        for (words, expected) in [
            (vec!["import3d", "prepare"], Command::Import3dPrepare),
            (
                vec!["function-package", "prepare"],
                Command::FunctionPackagePrepare,
            ),
            (
                vec!["function-package", "catalog"],
                Command::FunctionPackageCatalog,
            ),
            (
                vec!["package", "import", "prepare"],
                Command::ResourcePackagePrepare,
            ),
            (
                vec!["package", "import", "apply", "opaque"],
                Command::CommandApply {
                    prepared: Some("opaque".into()),
                },
            ),
            (
                vec!["package", "import", "cancel", "opaque"],
                Command::ResourcePackageCancel {
                    prepared: Some("opaque".into()),
                },
            ),
            (vec!["project", "settings"], Command::ProjectSettings),
        ] {
            let parsed = arguments(&words).unwrap();
            assert_eq!(parsed.command, expected);
            assert!(parsed.command.accepts_input());
        }
    }

    #[test]
    fn cellpack_output_is_a_separate_strict_wrapper_and_local_source_is_explicit() {
        let local = arguments(&[
            "--project",
            "P.cell",
            "package",
            "export",
            "--output",
            "/Volumes/App/codex/Cell-editor-cli/c5b/a.cellpack",
            "--file",
            "selection.json",
        ])
        .unwrap();
        assert_eq!(local.source, ProjectSource::Saved);
        assert!(!local.overwrite);
        for words in [
            vec!["package", "export"],
            vec!["package", "export", "--output", "/tmp/a.cellapp"],
            vec!["publish", "--output", "/tmp/a.cellpack"],
            vec![
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--profile",
                "native.raster",
            ],
            vec![
                "--project",
                "P.cell",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--no-wait",
            ],
            vec![
                "--project",
                "P.cell",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack",
                "--timeout-ms",
                "0",
            ],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
        assert_eq!(
            arguments(&[
                "--project",
                "P.cell",
                "--source",
                "author",
                "package",
                "export",
                "--output",
                "/tmp/a.cellpack"
            ])
            .unwrap_err()
            .kind,
            ParseErrorKind::Unavailable
        );
    }

    #[test]
    fn local_document_create_requires_an_empty_project() {
        assert!(
            arguments(&[
                "project",
                "create",
                "--project",
                "/Volumes/App/codex/Profile.cell",
                "--name",
                "Pair",
                "--creation-profile",
                "cell.blueprint.scalar-pair.v1",
            ])
            .is_err()
        );
        let empty = arguments(&[
            "project",
            "create",
            "--project",
            "/Volumes/App/codex/Empty.cell",
            "--name",
            "Empty",
        ])
        .unwrap();
        assert_eq!(empty.creation_profile, None);
        assert!(empty.local_document_project());
        for words in [
            vec!["project", "info", "--creation-profile", "valid.v1"],
            vec!["project", "create", "--creation-profile", "valid.v1"],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--creation-profile",
                "bad/profile",
            ],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--creation-profile",
                "one",
                "--creation-profile",
                "two",
            ],
            vec![
                "project",
                "create",
                "--project",
                "P.cell",
                "--name",
                "P",
                "--profile",
                "native.raster",
            ],
        ] {
            assert!(arguments(&words).is_err(), "{:?}", words);
        }
    }

    #[test]
    fn local_create_and_open_default_to_terminal_document_projects() {
        let create = arguments(&[
            "project",
            "create",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5b/New.cell",
            "--name",
            "New",
        ])
        .unwrap();
        assert_eq!(create.command, Command::ProjectCreate);
        assert_eq!(create.name.as_deref(), Some("New"));
        assert!(create.local_document_project());
        let open = arguments(&[
            "project",
            "open",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5b/New.cell",
        ])
        .unwrap();
        assert_eq!(open.command, Command::ProjectOpen);
        assert!(open.local_document_project());
        for words in [
            vec!["--project", "P.cell", "project", "create"],
            vec![
                "--project",
                "P.cell",
                "project",
                "create",
                "--name",
                "New",
                "--file",
                "-",
            ],
            vec!["--project", "P.cell", "project", "open", "--write"],
            vec![
                "--project",
                "P.cell",
                "project",
                "open",
                "--write",
                "--source",
                "saved",
            ],
            vec!["project", "open", "--write"],
            vec!["project", "create", "--name", "GUIusesJSON"],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
    }

    #[test]
    fn recipe_only_selects_an_independent_saved_reader_and_separates_job_deadline() {
        let base = [
            "recipe",
            "inspect",
            "--project",
            "/Volumes/App/codex/Cell-editor-cli/c5c/Input.cell",
            "--recipe-asset",
            "asset:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "--out",
            "/Volumes/App/codex/Cell-editor-cli/c5c/NewOutput",
        ];
        let parsed = arguments(&base).unwrap();
        assert_eq!(parsed.command, Command::RecipeInspect);
        assert_eq!(parsed.source, ProjectSource::Saved);
        assert!(parsed.recipe.is_some());
        for extra in [
            vec!["--file", "-"],
            vec!["--no-wait"],
            vec!["--timeout-ms", "900"],
            vec!["--overwrite"],
            vec!["--size", "16"],
            vec!["--spp", "2"],
            vec!["--exposure", "0"],
            vec!["--denoise", "off"],
            vec!["--profile", "native.raster"],
        ] {
            let mut words = base.to_vec();
            words.extend(extra);
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{words:?}"
            );
        }
        let mut author = base.to_vec();
        author.extend(["--source", "author"]);
        assert_eq!(
            arguments(&author).unwrap_err().kind,
            ParseErrorKind::Unavailable
        );
        let mut connected = base.to_vec();
        connected.extend(["--session", "id"]);
        assert_eq!(
            arguments(&connected).unwrap_err().kind,
            ParseErrorKind::InvalidArguments
        );
        let mut seconds = base.to_vec();
        seconds.extend(["--job-timeout-secs", "7"]);
        assert_eq!(
            arguments(&seconds)
                .unwrap()
                .recipe
                .unwrap()
                .job_timeout_secs
                .as_deref(),
            Some(std::ffi::OsStr::new("7"))
        );
    }

    #[test]
    fn input_and_wait_controls_are_validated_before_dispatch() {
        let query = arguments(&["asset", "list", "--file", "-", "--no-wait"]).unwrap();
        assert_eq!(query.input, InputSource::Stdin);
        assert!(query.no_wait);
        let wait = arguments(&["--timeout-ms", "0", "operation", "wait", "op-1"]).unwrap();
        assert_eq!(wait.timeout_ms, 0);
        for input in [
            vec!["asset", "list", "--timeout-ms", "30001"],
            vec!["asset", "list", "--timeout-ms", "+1"],
            vec!["asset", "list", "--timeout-ms", "1.5"],
            vec!["request", "--no-wait", "--timeout-ms", "0"],
            vec!["operation", "wait", "op-1", "--no-wait"],
            vec!["operation", "get", "op-1", "--timeout-ms", "1"],
            vec!["project", "info", "--file", "request.json"],
            vec!["instances", "--instance", "editor-a"],
            vec!["request", "--file", "--json"],
            vec!["--instance", "a", "attach", "--instance", "a"],
        ] {
            assert_eq!(
                arguments(&input).unwrap_err().kind,
                ParseErrorKind::InvalidArguments,
                "{input:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn file_paths_retain_non_utf8_native_bytes() {
        use std::os::unix::ffi::OsStringExt;
        let path = OsString::from_vec(b"/project/inputs/\xff-request.json".to_vec());
        let parsed = parse([
            OsString::from("request"),
            OsString::from("--file"),
            path.clone(),
        ])
        .unwrap();
        assert_eq!(parsed.input, InputSource::File(PathBuf::from(path.clone())));
        let parsed = parse([
            OsString::from("--project"),
            path.clone(),
            OsString::from("project"),
            OsString::from("info"),
        ])
        .unwrap();
        assert_eq!(parsed.project, Some(PathBuf::from(path)));
    }
    #[test]
    fn removed_project_format_migration_commands_are_unknown() {
        for words in [
            vec!["project", "format"],
            vec![
                "--project",
                "/Volumes/App/codex/Old.cell",
                "project",
                "format",
            ],
            vec!["project", "format", "plan"],
            vec!["project", "format", "recover"],
        ] {
            assert_eq!(
                arguments(&words).unwrap_err().kind,
                ParseErrorKind::InvalidArguments
            );
        }
    }
}
