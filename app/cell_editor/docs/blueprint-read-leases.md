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

Busy, source conflict and cancellation permit at most three automatic re-reads
after the first failure. A new author cursor, Published target or explicit refresh
provides a new budget. Permission denial and other terminal failures do not retry
blindly against the same source.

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
