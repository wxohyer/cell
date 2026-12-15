# Blueprint author read leases

ProjectSession is the sole author authority. Blueprint snapshots are disposable
read-only projections; they do not own document revisions or history.

## Delivery

A Loaded receipt retains its original Session handle, Project/Asset/Graph target,
Published revision and optional author cursor. Delivery checks the exact provider
instance and current target. Memory-author sessions also check the snapshot cursor
and, when available without materialization, current document revision and dirty
metadata. An obsolete read cannot overwrite a newer projection or clear another
target's successful read attempt.

Readonly and Published-only reads use the same target guards. Unsupported point
metadata does not fabricate a new lease: the complete captured author cursor must
still match. Nothing in a read receipt acknowledges an author write or a save.

If an edit of graph A completes after navigation to graph B in the same document,
the retained declaration projection can establish the previous document revision.
The controller consumes the write once and requests a fresh authorized read of B.
It keeps B selected and delivers no graph A edit acknowledgement to B.

For a verified local edit of a standalone Blueprint, the controller can advance
the visible browser generation and dirty flags from the installed snapshot.
Changes to the catalog, a mismatched generation or a transition back to clean
require the regular browser refresh.

## Failure and retry

Busy, source conflict and cancellation share the original first attempt plus at
most three automatic follow-up attempts. A failure before decoding uses the
existing reader retry. Once decoding succeeds, a late closing-proof Busy retains
the exact snapshot Arc, Session, key, captured cursor and binding/view generation;
follow-up attempts repeat only qualification, without another body read, domain
projection, decode, Command or Save. Earlier undecoded reader failures and these
closing attempts consume the same four-attempt frontier, not parallel budgets.

Original tasks, publication and exact-source background I/O drain before a closing
attempt. Waiting and short retry deadlines consume no attempts. If the fourth
reader has decoded its body but not checked its closing proof, I/O completion may
still finish that same fourth attempt. A fourth actual Busy closes the frontier.
Each qualification rechecks current asset-view authorization, the original cursor
and available author-image identity/revision/dirty metadata before installation.
Permission denial and other terminal failures do not retry blindly.

A proven new author cursor, binding, Published target or explicit refresh provides
a new budget. Within one binding, unknown `None` and known `Some(cursor)` are not
evidence that the author epoch changed; only two known, different full cursors
prove that transition. A missing cursor must not renew the same retry frontier.
Retiring a candidate cannot clear another key or view generation's read request.

A read failure retains the last valid body, selection and submitted pose. Editing
is suspended until a valid source is delivered. The read error is not a rejected
Project Command and must not discard an already confirmed gesture or replay it.

## Temporary presentation suspension

The presentation boundary distinguishes `Qualified(context)`, `BusySuspended`
and `Invalid`. Busy has no context payload and cannot provide an author baseline.
The existing Session handle, binding/view generations, complete owner/graph,
original Accepted command/cursor and exact weak display-source identity must
still match before a live lease/cursor Busy may suspend the view. Current
ReadOnly, permission denial, conflict and known source/cursor changes invalidate
the presentation. Cached Writable or a successful earlier read never replaces
the failing live qualification.

EditorDocuments computes this status once for the active Blueprint presentation
in a sync, after target selection, and uses it for both metadata retirement and
view installation. Busy preserves already mounted Inspector rows and their local
text, selection, focus, baseline and Draft leases. It publishes no new Inspector
snapshot, metadata or body, does not reconcile against an empty row list, and
does not acknowledge/rebase Draft leases. Confirmation is rejected without
queueing a command. Invalid owner/view/source retires local rows and modal
Drafts; previously dispatched commands still belong to their original Session.

After release, the original live lease/access/cursor/source checks run again.
Only the original ACK successor can renew a Draft lease for an Accepted result;
a new confirmation still uses the normal Project Command admission path.

The default-off `resource-mutex-test-support` feature enables a Native-only,
project-bound test handshake that holds the actual Desktop resource mutex.
It exposes no resource reference, writer or mutation callback. Owner Drop and a
five-second hold deadline release the guard. App tests pause only the original
post-Accepted root-read timing and then call the real inner Port, recording the
actual root/old-lease/cursor Busy errors. The legacy injected-Busy branch must
remain unused. Real widgets are exercised through production EditorDocuments
and Inspector sync. This test seam is not enabled by ordinary product defaults.

These source changes have not been compiled or executed by implementation;
independent QA owns the red/green run. The mutex test is separate from Save
Writing. The prepared-Save path already exits its resource scope before
`frozen.publish`, but this does not prove Draft confirmation during actual
Writing or the joint P07 admission protocol. No writer algorithm, fake Writing
ACK, lock-release shortcut or publication replacement is added here. Real
Writing I/O-gate, system IME and Web GUI acceptance remain separate gates.

## Retained tabs

The same Published revision alone cannot prove that a cached author body is still
current. On reactivation, a memory author snapshot checks the current cursor and
available document metadata. A changed document, including Core Undo/Redo, forces
a fresh authorized read; unchanged metadata may renew the view lease. These checks
do not decode, hash, encode or write the author body.

Tests live in `src/project_controller/blueprint_read_lease_tests.rs`. Focused native
coverage is not whole-App or real-window acceptance. Execution/display separation
and the remaining UI refactor have separate implementation gates. Current documents
use the initial 1.0 format without a format migration path.

## Fixed-type literal receipts in embedded behavior

A UI/Scene behavior snapshot may carry frozen binding categories even when the
edited node is an ordinary literal. Its complete attachment-shell proof still
checks slot targets, requirements, imports, other graphs and binding identities.
A matching Float, Integer, Boolean, String/Text/Name, Color or Vector literal may
then use the authoritative scalar receipt; the existing node identity, exact
before value and fixed output type remain unchanged, and float values must be
finite. A `blueprint.value` mirror must match the canonical semantic projection
of the same complete target's unique `behavior.node_property` before/after pair;
a missing, duplicated, foreign or mismatched pair is not an incremental receipt.
Unknown diff fields are not ignored. LibraryCall edits still preserve their exact import/function identity.
FormatText, Object, declarations, variable/binding references and other call or
ABI changes require the complete image path.

This keeps the inactive UI Layout body as display-only payload after a Logic
scalar, retires its author lease, and reacquires one authorized owner image when
Layout is activated. It does not relax author cursor/provider checks, fabricate
a fresh body revision, or retry an unknown write result. The deferred UI behavior
regressions retain exact read counts, history, publication and save assertions.

Saving while that Layout projection is already deferred preserves the exact
Session/binding-generation/save-command/saved-through handoff and rekeys its read
intent. Publication does not eagerly read an inactive Layout or mark its old body
as current. Activation uses the existing authorized reader once, with the usual
late-delivery and newer-author-change guards. Non-deferred publication recovery,
Busy budgets and permission failures retain their original behavior.
