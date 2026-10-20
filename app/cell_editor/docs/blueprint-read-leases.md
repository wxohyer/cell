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

## Retained tabs

The same Published revision alone cannot prove that a cached author body is still
current. On reactivation, a memory author snapshot checks the current cursor and
available document metadata. A changed document, including Core Undo/Redo, forces
a fresh authorized read; unchanged metadata may renew the view lease. These checks
do not decode, hash, encode or write the author body.

Tests live in `src/project_controller/blueprint_read_lease_tests.rs`. Focused native
coverage is not whole-App or real-window acceptance. Execution/display separation,
format migration and the remaining UI refactor have separate implementation gates.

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
