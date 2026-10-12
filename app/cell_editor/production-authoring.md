# Production session authoring

## Activation

`cell_editor` enables `memory-first-authoring` by default. The historical
`memory-authoring-test` name is a compatibility alias for the same production
capability set, not an experimental runtime mode. Both names enable the formal
Project, Blueprint, UI, and Scene `memory-first-authoring` dependency features.
No environment variable or test setter is required by the local GUI.

`ProjectController::activate_production_authoring()` probes the bound provider and
returns `ProjectAuthoringMode::Session`, `PublishedOnly`, or `ReadOnly`.
`ProjectOpened` invokes it automatically, and successful recovery registration
reactivates the current binding. `production_authoring_mode()` exposes the result.

Only explicit `Unsupported` with no advertised author cursor selects the existing
Published path. Busy, authorization, recovery, and other capability errors remain
blocking errors. A provider advertising an author cursor without supporting the
edit cursor is not silently downgraded. Remote providers are not assumed to have
local session capabilities.

## One author authority and one history

ProjectSession owns accepted author bodies, document versions, edit cursors,
history, recovery, and publication. Controller snapshots are disposable read-only
projections. They never become a second document authority.

Global Undo/Redo uses the bound Session history independently of the active tab.
Actual receipts determine which Blueprint, UI, Scene, Material, and RenderRecipe projections need an
update. Generic semantic actions enter the same Accepted Root. Unsupported
commands retain pending work and cannot publish it implicitly through an unrelated
Published command.

Scene structural authoring uses the formal `prepare_scene_session_edit` planner,
then `accept_session_edit`; the app does not duplicate Scene reducers. Structural
planning may materialize the current host body, but does not save it. Creation
selection uses `created_scene_entities_from_changes` rather than a fabricated
Applied publication receipt.

Material base/full-definition and RenderRecipe confirmations construct the same
domain semantic actions, then use `prepare_session_edit` and
`apply_prepared_session_edit` with the original author revision and edit cursor.
HDR import keeps the formal `ProjectHdrTextureImport` preparation and submits its
sealed plan through `accept_prepared_session_edit` at the original cursor. These
paths return `AcceptedInSession` and enter the same global author history; explicit
Save publishes them. Preparation, Draft updates, cancellation, and no-change
confirmations do not add author history.

## Incremental path and explicit materialization

Supported Blueprint scalar, declaration name/default, and member-move operations
use typed Domain working state and reversible deltas. Incremental MoveMany also
uses the shared organization reducer and records translated group-card geometry.
Direct scalar receipt delivery does not reread or encode the whole author document.
Complete author references, document versions, and Session cursors remain guards.

A cold opener may decode, validate, and encode the document once to establish its
working schema and size budget. Zero full codec/snapshot counters describe the
warm supported path, not cold loading, explicit compilation/export, or Save.
Other organization and structural operations retain a controlled materialization
fallback; this infrastructure does not claim all operations are incremental.
GUI typed COW projection copies can still scale with graph size.

For a proven embedded Blueprint scalar, complete UI/Scene author leases containing
the old inline body are retired without automatically rereading the host on each
graph edit. Explicit activation of the host author surface reacquires its complete
lease. Stale host leases must not be reused as new complete author bodies.

## Save, late receipts, and lifecycle

Project, Blueprint, UI, Scene, and automatic Save intents use the independent
`session_saves` lane and the generic frozen-prefix SaveAll API. Save publication
does not replace later accepted scalar bodies with the frozen body.

Blueprint/UI/Scene Save receipts rebase Published metadata and view leases rather
than entering the ordinary whole-projection invalidation path. Bounded save-only revision bridges
allow correctly authorized late Accepted receipts to update the current projection.
Session handle identity is checked in addition to ProjectId; an old binding cannot
install its projection into a replacement binding.

Material and RenderRecipe additionally retire their cached author projections after
successful Save and global Undo/Redo. Their existing authorized read lanes reload
the body, author cursor, saved revision, and dirty metadata for the still-wanted
view. A Published revision that did not change during Undo/Redo does not qualify an
old author snapshot, and Save never relabels old bytes as a fresh published source.

Closing a document retires its view, not the Session working body. Project-switch,
window-close, recovery reconciliation, and unknown-write handling continue through
the production lifecycle/recovery integration. Unknown recovery requires the
authoritative Core report; UI cursor or history counts are not substitutes.

An unknown Material, Recipe, or HDR session acceptance retains the original
Session, command, baseline, and import evidence where applicable. It has no durable
prepared-outcome ticket and cannot use publication recovery or history reset.
Unchanged Head or absent durable output cannot prove that a session edit was not
accepted; no cleanup, replay, or second acceptance is inferred from that evidence.
The existing ticket verification and explicit publication recovery remain scoped
to actual PublishedOnly commands.

## Integration checkpoint

The production wiring and owned controller code are implemented. The main agent
reported the default `cargo check --locked -p cell_editor --all-targets` passing.
The final App all-targets tests and native application acceptance are still being
collected by the main agent at this checkpoint; compilation is not GUI or runtime
acceptance. Three production controller regressions cover automatic activation,
global author Undo without an active author tab, and Save lease/graph retention.

Use the default production features for the final gates:

```sh
export CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-refactor/target
export TMPDIR=/Volumes/App/codex/cell-blueprint-refactor/tmp

cargo check --locked -p cell_editor --all-targets
cargo test --locked -p cell_editor --all-targets --no-fail-fast
cargo build --locked -p cell_editor --bin cell_editor_desktop
```

Do not repeat the main agent's running gates. Keep compile, regression, native
launch, interaction, and save/reopen evidence separate.

### Busy structural preparation

Scene structural preparation can contend with recovery IO while reading its
frozen author cursor. The composition root bounds Busy retries of the read-only
planner on the original provider, project revision and complete edit cursor.
Candidate IDs are disposable until acceptance. Terminal authorization, identity,
conflict and cancellation errors are not retried; target generation is checked
before and after preparation, and the accepting command is invoked only once.
Structural planning may materialize the bounded host document; this is not part
of the warm scalar no-codec performance claim.
