# AcceptedRoot command and recovery API

The authoring and save writer APIs in this contract apply to `cell_project` with
`memory-first-authoring` enabled. Current Session format admission and retained
Root reads apply regardless of whether that writer feature is enabled.
ProjectSession remains the only author-state, ID, revision and history authority.
Native and Web call the same Core; there is no editor dependency or GUI-only reducer.
Compilation and Core tests are not browser, native GUI or DedicatedWorker acceptance.

## Public entry points

The existing `ProjectSessionCommandPort` accepts an author command:

```rust
accept_session_edit(
    command_id,
    command,
    label,
    expected_published_revision,
    expected_edit,
) -> ProjectSessionFuture<ProjectSessionEditResult>
```

The provider binds its Principal. `expected_edit` is the exact
`ProjectEditCursor { session, seq }`; the Published revision is not replaced by
the revision observed at dispatch. Acceptance returns `AcceptedInSession`, a
real changes list, exact from/to cursors, actual Published revision and the one
Project history state. It advances EditSeq, not Head or ProjectRevision.

Same command ID with the same input is idempotent within retained receipts.
Changing input under the same ID or reusing an older accepted ID is rejected.
Confirmed inputs remain one unmerged command per EditSeq. Drafts remain caller
previews and never acquire authority by using this API.

`accept_prepared_session_edit(plan, expected_edit)` consumes an opaque sealed
`ImportResourceGraph` prepared by the same provider. Core checks the reviewed
author epoch, adapter registry, Principal, exact Head, live seal and staged objects
before using the same candidate installation, history and recovery path. Ordinary
commands cannot forge a sealed graph. This returns `AcceptedInSession`, never a
durable `Applied` receipt; only an explicit or scheduled save publishes Head.

## Current accepted variants

### Ordinary reviewed author commands

With `memory-first-authoring`, Core exposes
`prepare_session_edit(&ProjectSessionEditRequest)` and
`apply_prepared_session_edit(ProjectPreparedSessionEdit)`. The Command Port exposes
`prepare_session_edit(command_id, command, label, published_revision, edit_cursor)`
and `apply_prepared_session_edit(plan)`. Native/Web bind their Principal and recheck
write-lease health and external changes. Unimplemented providers return Unsupported.

`ProjectPreparedSessionEdit<G = SystemIdGenerator>` has private fields and is neither
Clone nor serializable. Its read-only `preview()`, `authorization_requirements()`,
`project()`, `expected_edit()` and `expected_published_revision()` expose the complete
actual changes, allocated identities, semantic mapping and permission requirements.
The plan freezes the original Project/EditSession/cursor, Published revision,
Principal, exact Head, author/adapter epoch, entrypoint-policy generation and ID
reservation epoch. An unrelated save reservation cannot roll back the live allocator.

Preparation executes reducers on an isolated author snapshot and cloned allocator.
It validates documents, dependencies, relations, permissions, history and recovery
budgets; it changes no live Root, cursor, history, IDs or Head and stages no objects.
The explicit review checks complete before/after author-body metadata bounds:
64 MiB per document and 512 MiB per working set, including retained tombstone copies.
It checks these before cold encoding and after candidate transitions at both prepare
and apply. Small typed deltas cannot bypass the complete-body budget. Domain source
resolution retains its existing 16 MiB descriptor and 64 MiB cumulative read limits.
Cold byte projection is permitted for explicit review. Domain-created initial bodies
are frozen once in the new asset's working copy, with real WorkingCopyChanged diff,
so apply and subsequent reads do not recreate persistent inner identities.

Apply consumes that original candidate, not a serialized preview. It checks the
original binding, current permissions, sources, exact old document values and Head
again, stages bounded immutable objects, then uses the same acceptance/history/
recovery kernel. It does not rerun action/catalog reducers or reallocate identities.
Typed delta history/recovery is preserved; the GUI's ordinary hot `accept_session_edit`
path is unchanged. New initial copies under create capability are restricted to new
assets, revision zero and dirty state; existing author copies cannot be overwritten.

Supported commands are ApplySemanticAction, reviewed Undo/Redo and ordinary accepted Catalog commands
listed below. Save, checkpoints, external-manifest refresh and sealed
ImportResourceGraph retain separate capabilities and return Unsupported here.
Ordinary reviews cannot be passed to the sealed-import or durable apply interfaces.
One consumed plan is one author transaction and returns the actual
ProjectSessionEditResult; it is not a durable Applied receipt. Stale plans are rejected
without rebasing or replanning. Unknown transport results require observation of the
original authority/receipt; do not prepare a replacement or blindly retry. Late
successful results remain owned by the original Project/EditSession.

`session_is_fully_published(project, expected_edit)` is a memory-only trusted-host
query. It checks complete Project and edit-session/cursor identity, no unpublished
root or dirty working copy, exact saved-through sequence, and no active/unknown
publication or recovery barrier. Recovery-synced sequence or a document-save prefix
alone cannot prove this. It performs no body reads, codec, hashing, storage, history
or cursor update. Busy/Unsupported and stale identities never imply release safety.

An App may detach only the exact provider instance. It must consume outstanding
recovery receipts before releasing that source, then ask Core at its current
cursor. A false/unknown proof retains the original authority without forcing a
save. Rebinding the same provider reactivates its scheduler rather than creating
another author authority. Late publication receipts match the provider pointer
as well as Project and edit-session identity.

| Variants | Preparation and history |
| --- | --- |
| `ApplySemanticAction` | Existing domain reducer, typed local delta when supported, full candidate fallback otherwise; reversible history. |
| `Undo`, `Redo` | Existing global history, current policy and domain/entrypoint validation. |
| `RenameEntry`, `MoveEntries`, `SetEntrypoint` | Existing resource reducer and complete candidate authorization/relations; reversible history. |
| `UpdateProjectSettings` | Existing settings preparation and manifest-source checks; repeated accepted settings use the true Published baseline. |
| `CreateFolder`, `CreateAsset`, `DeleteEntries`, `RestoreEntries` | Existing resource reducer, retirement/tombstone identities, dependency checks and reversible history. |
| `DuplicateAssets` | Existing whole identity/exact-version copy preparation, source reads and domain remapping. |
| `ImportFiles` | Existing file-kind classification, canonical-domain adapter checks, allocated asset/version identities and candidate bodies. |
| `ReplaceAssetContent` | Shared single-`content` preparation built on the existing working-copy version commit builder; explicit target only. |
| `ExtractDomainArtifact` | Existing domain-owned source/artifact preparation, source and create authorization, saved-owner preservation and one reversible candidate. |
| `CreateCheckpoint` | Shared checkpoint preparation; no transient Undo entry and no Redo clearing. |

Preparers are reused through `prepare_change_set`, dependency completion,
relation validation, deletion-reference checks, authorization and changed-document
validation. Core does not bypass the durable pending-root guard or create a second
Catalog semantics layer. Non-target working copies are not rewritten by metadata
or content-replacement commands. Extraction intentionally changes its owner and
creates its artifact; copying uses the existing complete identity map.

`ReplaceAssetContent` previously had an enum declaration but no reducer. Its
shared implementation supports only role `content`. Multi-blob replacement
requires the existing complete candidate-graph contract and is explicitly rejected,
not converted into an incomplete update. Other dirty documents are untouched.

## Checkpoint contract

## Reviewed History and Save

Undo/Redo use the same ordinary opaque review API. Preparation captures the original
ChangeSet/target and direction, complete affected assets and `requirements_for_history`,
including restore/delete and source reads. Apply checks that this exact target is still
the stack top, but executes the frozen step itself; it never selects different content
or replans. It reauthorizes current policy and uses the same real history movement,
EditResult, typed bases, body/frame budgets, recovery and late-receipt ownership.

The Save Command Port exposes:

```rust
prepare_session_save(command_id, asset: Option<AssetId>, label,
    expected_published_revision, expected_edit) -> Future<ProjectPreparedSessionSave>
apply_prepared_session_save(plan) -> Future<ProjectSessionSaveResult>
```

`ProjectPreparedSessionSave<G = SystemIdGenerator>` is opaque, non-Clone and not
serializable. It provides `preview()`, `authorization_requirements()`, `project()`,
`expected_edit()`, `expected_published_revision()`, `asset()` and `is_reconciliation()`.
Some(asset) commits only that document; None is project save. Preparation freezes
the existing engine's complete candidate, checkpoint/IDs, requirements and source
lease without changing Root, cursor, history, Head, live allocator or save-flight state.
IDs are drawn only from a cloned allocator and remain inside this one reviewed candidate.
Apply checks the original cursor/state, policy/adapters, principal and ID-reservation
epoch, then advances the live allocator and reservation epoch once and creates the
existing save flight. It publishes that candidate directly, never calls the commit
builder again. Native/Web release the session guard during publication; suffix edits
and completion use the original frozen save engine.

Clean selected/no-copy and fully published project saves are validated noops. A clean
document does not publish unrelated pending metadata or advance saved-through. Unknown
or dropped publication remains rooted in the original flight. Only preparing the exact
original command ID, asset scope, label, Published baseline and frozen cursor can return
a reconciliation plan; it retains that original candidate and can reconcile old/new
Head without rebuilding or republishing. Other requests are rejected. Existing normal
save/history APIs and CatalogRoot-only publication semantics remain separate and unchanged.

`prepare_checkpoint_change` is shared by durable and accepted entry points.
It checks `project.checkpoint`, asset reads and relation evidence. It snapshots
existing materialized `current_revision` pointers; it does not commit dirty author
bytes. The real diff is `CheckpointCreated`.

Accepted checkpoints advance EditSeq and make the author root unpublished, even
when history is empty and all document copies are clean. Reload therefore cannot
silently discard a checkpoint-only root. A checkpoint does not enter transient
Undo or clear Redo. Recovery records its non-history effect explicitly.

A checkpoint accepted while a frozen save is invisible retains the saved version
identities it actually observed. Recovery verifies those immutable saved records;
it does not reissue CreateCheckpoint against a newer Head.

## Immutable objects and publication

Object-bearing candidates retain the original prepared version records and CAS
writes. The shared bounded immutable-store implementation verifies digest, length
and exact existing bytes. It never repairs a corrupt existing object by clobbering
it. New version roots, primary bodies and auxiliary references are checked.

Sealed imports stage auxiliary blocks in the publication journal object store.
Before author installation, Core verifies their new-version references, exact
lengths and digests, then promotes them to the canonical resource object store.
The combined candidate byte budget is 512 MiB; each read is bounded by its exact
block length. Existing corrupt canonical objects are rejected, never overwritten.
The canonical objects are flushed before the author state/history becomes visible.
Recovery permits new import/copy parent folders only when they contain newly
created assets; it cannot create unrelated folders or modify existing folders.

History and recovery budgets are checked before installation. Object staging and
flush must succeed before Core installs the candidate and commits its ID frontier.
This staging writes immutable CAS only: no Head or Content publication occurs.
A failed stage can leave an unreferenced immutable object, but cannot discard or
replace earlier accepted author state/history/IDs. Errors preserve their typed
commit/storage/session classification rather than being flattened into text.

Current author state, complete Undo/Redo and recovery sidecars provide retention
roots. The retention inventory is conservative and does not authorize deletion.

## ProjectSave and frozen suffixes

```rust
save_all_session_edits(
    command_id,
    label,
    expected_published_revision,
    expected_edit,
) -> ProjectSessionFuture<ProjectSessionSaveResult>
```

This is **ProjectSave**, not document-save. Core freezes an isolated full candidate
at the exact cursor and reserves IDs from the live allocator. Heavy validation,
encoding and publication run outside the live Session guard. Later accepted edits
are captured and reinstalled after the published prefix; the allocator is never
reset from the frozen worker. Catalog, objects and author bodies share this prefix.

Dirty-document publication preserves reversible UndoSave. UndoSave retains author
bytes and restores dirty/version state. Metadata-only publication does not create
an empty UndoSave item. Later ordinary edits are undone before the inserted save
step. A crossing Undo retains its original target and both Redo entries.

One active save and its unknown outcome remain rooted until the original request
reconciles exact old/new Head. A conflict never clobbers an external Head. Proven
save-only revision aliases require the exact live cursor and actual installed
prefix; receipts always report the actual Published revision. Callers must consume
late success and refresh/rebase their displays rather than pretending an alias is
an old Published receipt.

## Document save

```rust
save_document_session_edits(
    command_id,
    asset,
    label,
    expected_published_revision,
    expected_edit,
) -> ProjectSessionFuture<ProjectSessionSaveResult>
```

Document save uses the same freeze/publish/complete lane with
`CommitWorkingCopy { asset }`. Only that asset receives a committed content
revision and a clean working-copy marker. Other confirmed working copies remain
dirty, keep their author bytes and history, and are not promoted to saved asset
revisions. The ordinary project-root publication retains those working copies
as author state, matching the existing single-asset commit contract.

`saved_through` describes the durable project-author prefix; it must not be used
to infer that every document is clean. Displays read the actual per-asset metadata.
The live memory baseline remains available while any non-target copy is dirty.
Later accepted edits, recovery and exact uncertain-outcome reconciliation reuse
the project-save protocol. An already-clean target is a validated no-op and does
not advance Head or the saved prefix. ProjectSave and autosave continue using
`save_all_session_edits`.

## Exact lifecycle status and explicit project-wide discard

`ProjectSessionQueryPort::query_session_lifecycle(project, expected_revision, expected_cursor)`
returns `ProjectSessionLifecycleStatus`. Core checks the current Principal's
`project.view`, full project identity and exact Published revision/edit cursor.
This is a memory observation, available even when publication is uncertain; it
does not load author bodies or infer a clean prefix from elapsed time.

The DTO contains `project`, `published_revision`, `cursor`, `saved_through`,
`recovery_synced`, `unpublished`, `fully_published`, `save_in_flight`,
`publication_uncertain` and `recovery_required`. All three cursors belong to the
same edit session; only the actual author, publication and recovery acknowledgments
provide their sequence values. A recovery-synced prefix or a scoped Document save
does not prove the entire Session is fully published. Unimplemented providers
return Unsupported; a caller cannot substitute an empty dirty-document list.

In particular, a Document save may report `saved_through == cursor` for its durable
frozen author-root prefix while other active or archived/tombstone author bodies
remain dirty in that persisted root. It does not assert that every body field has
a saved AssetRevision. Settings scope may retain an older saved-through prefix.
The independent `fully_published` proof requires all active and tombstone working
copies to be clean, no unpublished root, and no pending/unknown publication or
recovery barrier. Do not derive close permission from equal prefix cursors.

The same all-author-copy predicate covers lifecycle status, no-op discard,
completion, unsaved/reload guards and both active and archived bodies in the
complete Diff. If a Project save has only archived dirty bodies left, with no
pending Catalog/Settings/active-body work, another Project save returns Unsupported
rather than a false clean Validated result. Explicit project-wide discard, or
restoring the deleted asset and saving it, resolves that remaining author state.

`ProjectSessionCommandPort::discard_all_session_edits(command_id, label, project,
expected_revision, expected_cursor)` is an explicit lifecycle write, backed by
`ProjectCommand::DiscardAllSessionEdits` and the original frozen SaveFlight lane.
It requires current `project.view` and `project.session.discard`, authorizes affected saved/current/retired
asset reads under current policy, and computes a complete bounded before/after
comparison. The CLI/Host does not delete recovery files or rewrite Catalog/Head.

The candidate uses the exact Published Catalog and saved asset revisions. A
partial Document save may persist non-target dirty author bodies in ordinary
Session working-copy refs; those retained bytes are not saved AssetRevisions.
Discard removes dirty active/tombstone copies, reads exact saved revisions, and
freezes one validated domain initial body for Published assets with no saved
revision; there is no stored baseline author body for such an asset. The frozen
initial bytes persist and reopen without reallocating inner identities. Discard
preserves actual Published metadata. A Settings partial save may
also leave a retained author root; discard publishes ordinary Session refs for
the saved candidate rather than preserving the unrelated dirty root.

Core checks saved Content and `project.json` hashes before preparation and after
publication, including exact reconciliation, without modifying those sources.
It registers saved CAS objects as existing-only
dependencies of the original Publisher. It freezes exact before/after commit
Heads and uses the same publication journal. The complete comparison has cumulative
budgets of 100,000 before/after nodes, 512 MiB body/source/projection bytes and
64 MiB Catalog bytes. `PROJECT_SESSION_DISCARD_MAX_RECEIPT_BYTES` limits the full
typed discard receipt to 8 MiB. Diff bytes are charged before append under a
tighter sub-budget; the complete result is encoded and checked before publication,
with 32 KiB reserved for later bounded diagnostics. Nothing is truncated. A candidate
whose bodies fit the source budget but whose complete Diff/result exceeds 8 MiB
fails BudgetExceeded without changing Head or author state. Budget, source,
reference, domain or current-invariant failure rejects before publication.

A real successful discard confirms its own exact formal publication before
installing the candidate, clears the entire author Undo/Redo branch and creates
a fresh edit-session epoch. `ProjectSessionDiscardResult` returns the original
command plus exact `from`/`to` cursors. A fully published no-op returns Validated
and preserves cursor, history and epoch. Old contexts/prepared plans remain stale
after a real discard; clients must make a new authorized read for later commands.
The new `to` epoch identity is frozen before publication for this exact receipt
preflight and is installed only on confirmed success. The first cleanup diagnostic
is bounded to 2 KiB across reconciliation, preserving the reserved receipt space.

An uncertain discard keeps the original SaveFlight, frozen request, old/new Head
and author binding rooted. `reconcile_discard_all_session_edits` requires that
existing original request identity; it cannot start a new discard or republish.
Exact confirmed new Head permits installing the same candidate; exact confirmed
old Head returns the original failure without publishing again. A third Head,
damaged journal or unknown outcome keeps the Session and blocks safe retirement.
The current project view grant also protects project name, main and Settings
before/after fields at freeze, preparation and post-Head installation. If Head is
already known Published but a post-publication source, current permission
or configuration check prevents installation, Core returns RecoveryRequired and
retains that original flight; it cannot describe the known publication as NotApplied.
The same-flight reconciliation claim allows one original worker only. While that
worker is active, `save_in_flight` and `publication_uncertain` are both true; dropping
the claim restores Uncertain and never starts another publication.
This guard preserves uncertainty; Hosts must still consume every already handed-off
operation instead of using Drop as cancellation.

This is the C4b Core contract; app integration, tests, runtime evidence and limits
are tracked separately in [C4b evidence](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c4b-evidence.md).
Compilation or source registration alone is not GUI, browser or recovery acceptance.

## Recovery and read-only reconciliation

`flush_session_recovery` acknowledges only its frozen recovery prefix.
`restore_session_recovery(paths)` installs a fully checked memory candidate once;
it does not publish Head. Restore validates complete identity, operations, current
permissions, domain bodies, real object evidence, entrypoint rules and relations.
Normal Execute, Undo/Redo and non-history checkpoint effects retain their policies.
Delete reversal requires restore permission, not an invented create permission.

Inline sidecar frames keep the existing 16 MiB limit and logs the 64 MiB limit.
When the same delta/history encoding is larger, `object_payload` stores it in
bounded immutable publication CAS (maximum 512 MiB). The small envelope preserves
the same seq/command ID, digest, length and resource-object roots. Payload CAS is
written and flushed before the sidecar is acknowledged. Restore checks its digest,
length, matching identity, exact roots and rejects chained/ambiguous payloads,
then runs the same author/history verifier. It never re-executes the command.
Old inline frames remain readable. A storage-free frame replay cannot materialize
an indirect payload and explicitly rejects it; provider/Core restore supplies
the verified object reader.

For a lost restore reply, the formal read-only Query Port is:

```rust
reconcile_session_recovery(RecoveryReconciliationRequest)
    -> ProjectSessionFuture<RecoveryRestoreReport>
```

The request binds project, Published revision, original before cursor, exact
expected cursor, base Head, first sequence, segment count and trailing bytes.
Core requires recorded successful-installation provenance, revalidates the exact
selected log and objects, and compares complete live state/history/prefixes.
The report is not synthesized from cursor arithmetic. Imported `cell.import`
images require clean, verified primary bytes and the appropriate canonical
adapter checks when applicable. This query changes no author/ID/history or Head.
The host separately retains original provider/binding identity and must not ACK
before the actual recovered projection is installed.

## Explicit remaining boundaries

- `CommitWorkingCopy` is a publication command, not an `AcceptedInSession` edit.
  Its single-asset scope is exposed through `save_document_session_edits`; it must
  not be redirected to ProjectSaveAll.
- `RefreshProjectSettings` retains its durable external-manifest proof path; an
  accepted-root external proof integration is not claimed.
- Opaque `ImportResourceGraph`/sealed package staging remains its existing separate
  contract, not automatically covered by accepting `ImportFiles`.
- `RestoreCheckpoint` had no reducer and is not implemented or advertised here.
- Remote/custom providers without trusted acceptance/reconciliation support return
  explicit Unsupported; local Native/Web implementation does not prove browser
  runtime or GUI acceptance.

## Source and evidence

Shared implementation: [Catalog preparation](../src/session_catalog.rs),
[object staging](../src/session_objects.rs), [content replacement](../src/content_replace.rs),
[acceptance](../src/session_edit.rs), [frozen save](../src/session_save.rs),
[recovery codec](../src/session_recovery.rs), [restore](../src/session_restore.rs),
[read-only reconciliation](../src/session_reconcile.rs).

Regression sources: `project/src/session_catalog_tests.rs`,
`project/src/session_object_tests.rs`,
`project/src/session_save_concurrency_tests.rs`,
`project/src/session_reconcile_tests.rs` (baseline `cce021c8`, removed).
Current run evidence is recorded in the task checkpoint, not inferred from this
API document or from older test totals.

## Settings-root publication scope

`prepare_session_save_scoped(..., ProjectSessionSaveScope::Settings, ...)` and
`save_settings_session_edits(...)` use the explicit `SaveSettings` request.
The existing `asset=None` API still means project save; it never means settings.
The ordinary opaque plan and Native/Web freeze/publish/complete lane are reused.

Only project settings, the `main` entrypoint and their manifest/hash/timestamp
bookkeeping enter the Published candidate. It starts from the actual Published
Root. Other entrypoints, created/deleted/moved/renamed Catalog entries, dirty
working copies and all document/saved revisions stay in the author Root. Main
must exist and satisfy its policy in the Published candidate; a pending new asset
is rejected rather than implicitly committed. Preparation mutates neither live
Root, cursor, history, allocator nor save-flight state. Apply rechecks the exact
Head/cursor/configuration/permission and consumes the original frozen candidate.

The Head-protected Session image can reference one bounded immutable retained
author Root and its history. Reopen restores that Root and its real unsaved prefix;
this does not make its Catalog entries publicly saved. A scoped receipt does not
advance `saved_through` across unrelated unpublished work. Metadata-only save
adds no empty Undo item; the original settings edit remains undoable against the
new Published baseline. Existing content UndoSave remains its separate contract.
Only a matching persisted retained Root may admit suffix recovery; a live edit,
different cursor or history is rejected. Partial recovery retains the actual saved
prefix instead of inferring it from the recovery segment's first sequence.

Unknown publication keeps the original flight/request. Reconciliation recognizes
the old or new Head and never republishes. Scope, command ID, principal, label,
Published revision and cursor must match the original request. Native/Core tests
are separate from browser and App integration acceptance.

## Current Session schema 1 retained-root contract

`cell.session` remains a fixed-role format, with explicit `schema_version = 1`
and the actual Published revision. It does not carry a format-generation marker.
A schema 1 record with no `retained_author`, or with `retained_author: null`, is a
legal ordinary record of this same current baseline. It is not a legacy format
and does not trigger conversion or an alternate decoder.

When present, `retained_author` must contain exactly four required fields:
`blob`, `len`, `session` and `seq`. The two-field prototype is rejected. The
pointer and payload use `deny_unknown_fields`; direct struct deserialization
rejects duplicate fields rather than letting a JSON Value silently select one.
The reader verifies immutable digest, exact length and the 512 MiB retained-root
budget before accepting the payload. Its Project identity must match the
Published Catalog, session and sequence must match the outer pointer, and the
inner revision/generation/current header must match this publication. The saved
prefix cannot exceed the sequence. Missing/corrupt objects, invalid identities,
unsupported headers, unknown fields and nested/chained retained pointers fail
without discarding or converting the original input.

These read and rejection rules do not depend on `memory-first-authoring`.
A build without that writer API still reads the retained author state, its
history and exact unsaved prefix; it must not treat that state as fully saved or
silently promote it to the Published Catalog. Writer feature selection does not
choose a different file format or create a second author authority.

This is the explicitly selected current schema 1 contract. It does not promise
that an older binary can read the new optional pointer: an older strict reader
may reject the additional field. No automatic migration of an old format or of
the two-field prototype is provided, and missing generation/version metadata is
never supplied by defaults. Other format families retain their registered
versions. Registry/scanner success is static declaration evidence, not GC,
reopen, recovery or runtime acceptance.

## Serialization inventory scope

The format checker inventories actual production Rust items. It removes only
items or modules whose cfg proves that they are test-only, including compound
`cfg(all(test, ...))` conditions. Production items after a test module remain
visible; strings, comments, lifetimes and const-generic groups do not determine
item boundaries. Source offsets and line counts are preserved. Unknown cfg and
`cfg(any(test, feature = ...))` retain their possible production branches.

This conservative lexical inventory is not Rust type or data-flow analysis.
The checker self-test covers production/exclusion cases, source offsets and
malformed-input refusal. Each production Serde call still requires an exact
owner/function/call/count review describing its actual codec, nested DTO,
projection, fingerprint or third-party purpose. Test-only fixtures are not
production entrypoints. Registry checks do not replace Core, GC or runtime gates.
