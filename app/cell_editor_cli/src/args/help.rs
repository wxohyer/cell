//! Cell Editor CLI 帮助文案定义。

pub const HELP: &str = "Cell Editor CLI — connect to a GUI/session or host an independent project

Usage:
  cell_editor_cli [--json] [--instance ID | --session ID | --project PATH [--source author|saved]] COMMAND [OPTIONS]

Commands:
  mcp                        Run standard MCP (2025-11-25) JSON-RPC stdio server (--instance, --session, or --project [--write])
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
  project recovery-info      Verify the previous commit without modifying the project
  import3d prepare           Prepare bounded glTF/GLB import (checked JSON input)
  import3d gltf              Import a glTF/GLB model in a terminal document project (JSON input)
  import3d glb               Alias for import3d gltf (JSON input)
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
  --write                    Required explicit access for session serve, mcp, command execute, project save, and project compact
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
Preview perform and function execution grants remain unavailable.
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
