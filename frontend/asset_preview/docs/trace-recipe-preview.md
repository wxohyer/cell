# RenderRecipe Trace producer

`trace_recipe_data` / `trace_recipe_preview` are enabled by `asset_preview/pathtrace`.
They consume the Host's immutable, CPU-admitted Model/Recipe preparation result and encode
one finite Core `RenderJob` batch into an existing `UiGpuFrame`. They do not read a
ProjectSession, author documents, create a GPU device, submit a queue, poll or wait.
This producer is an optional rendering capability; document mounting and application
admission remain Host work.

## Immutable input and authority

The Host calls `TraceRecipePreviewData::new_from_host` with one factory result:
complete Recipe key/Definition, `ConfiguredModelTraceInput`, `PreparedScene`, B/P origins,
Core camera/settings, exact output, its already admitted total CPU retention upper bound,
and borrowed caller O (`additional_old_trace_cpu_bytes`). The owned upper getter subtracts
O with a constructor-checked bound; it remains conservative and is not exact RSS.
Its opaque keepalive retains the factory's frozen authorized input and budget owners.
The factory must guarantee that configured and prepared scenes belong together.
Structural validation checks model/environment expression, B/P, full small-parameter
mapping and readback size; it does not rehash, reread or reprepare geometry to authenticate
a Host. This object is neither author state nor a permission token.

Only Stage None with Source/None lighting is supported. Environment strength and rotation
are applied once by Trace settings; configured input retains strength 1 / rotation 0.
Camera mapping reuses Core `(recipe_origin - B) - P`. This producer currently accepts
Denoise Off only; OIDN yields an explicit capability error, never a silently raw success.

## Host frame sequence

1. Freeze and admit source/configured/prepared owners through the existing shared CPU ledger.
2. Call `set_data`, optionally `set_waker` and `set_paused`. Revoke with `invalidate`, or
   clear with `set_data(None)` when the document closes. Hidden views should cancel/clear
   according to the Host's policy and continue retirement until receipts drain.
3. Poll the existing device, then call `retire_with_image_admission`. The first closure
   reserves CPU bytes before readback arrays allocate; the second registers the frozen
   `Arc<TraceImage>` in the same ledger. Failure becomes a visible terminal error.
4. Schedule fair turns using `TraceRecipeAllowance`. `start_job` admits additional old/new
   job coexistence; `encode_batch` permits at most one bounded Core batch. The retained
   input upper bound is not free allowance. `retained_inputs` exposes held owners for
   accounting; owners sharing configured/prepared Arcs must not be blindly counted twice.
   Each job has four bounded DTO references: current resolve parameters, raw working
   source, one pending publication source and completed front source. Including desired
   input plus active/retiring jobs, at most nine references are enumerated before Arc
   deduplication. Each retained DTO keeps its factory's admitted CPU owner alive.
5. Call `encode` with the window frame and image ID. Submit its shared encoder through the
   Host's tracked submission. The captured complete `EncodedJobBatch` only converts to a
   completion receipt after the submitted-work callback runs. Dropping an unsubmitted
   encoder marks abandonment and the next retirement reports failure.
6. Continue the ordinary Host wake/poll/redraw loop, including while paused or retiring.
   Pausing prevents new samples; already submitted work and final images still drain.

At most one active and one retiring job are retained. A rapid third source waits until
an old job drains. Retired jobs force a reset before cancellation, so old maps unmap
without allocating/publishing a CPU image. New cold sources immediately revoke the external
image on the next encode. The Host must still remove the image if a removed producer
will never receive another frame.

### Web pipeline preparation before Job creation

On wasm, the producer first requests the renderer's opaque
`PathTracer::prepare_pipeline(domain, prepared_scene, Compact4)` owner. Its key is
derived from the original `PreparedScene`; the frontend does not choose a shader,
alter parameters or compile a second pipeline. Different views of the same key
join the renderer's one pending producer/cache entry. Native keeps its existing
Job creation path.

An unresolved owner reports Preparing and cannot create a Job or encode a sample.
It receives the existing Host waker; the renderer's actual async completion wakes
the ordinary retirement/frame sequence. Pending pipeline compilation is not
reported as a need for continuous GPU polling. After `poll` reports Ready, the
producer retains the owner across normal `RenderJob::new` / controlled-plan Job
creation, whose pipeline lookup must hit the ready cache. The active and retiring
Jobs keep that Ready lease alive.

The current and unwanted preparation owners share the original two ownership
slots with active/retiring Jobs. Their original input DTOs appear in
`retained_inputs`, and the Web control-layout upper bound includes the renderer's
bounded Rust preparation owner/state/task layout. An invalid layout fails the
existing 512 MiB admission rather than overflowing its two-slot accounting.
Opaque wgpu, browser/compiler and driver allocations retain the renderer's stated
budget limitations; this is not a complete browser RSS claim.

Changing input/generation, cancelling or closing a view marks its preparation
unwanted. A stale Ready or failure cannot be rebound to the new view; both exact
DTO/generation and original device-domain identity gate consumption. Unwanted
owners remain in their bounded slot until actual settlement, and their completion
is consumed without surfacing the old error in the new view. Dropping the entire
view cancels its interests; the renderer's detached task still owns and drains the
underlying Promise/reservation. Cancellation never implies Promise completion or
an early resource-charge release.

The dedicated CPU lifecycle regressions cover cancellation before settlement,
stale generation/input/domain, two-slot pressure, wanted/stale failures and the
single Ready transition. They do not fabricate a GPU pipeline or completion; actual
Web cold compilation, Host wake/idle behavior, shared-key compilation and Native
regressions are separate integration gates.

Terminal device-budget invalidation releases the Producer's active/retiring owners even
when a publication receipt is still pending. A live domain must still drain both batch
and publication receipts. An invalid active job enters Failed; encoding a new input on
that same invalid domain also fails before job creation or admission waiting. The Host
can recover after supplying a valid device domain by clearing `set_data(None)` and then
installing the current authorized input again. Dropping Producer ownership does not claim
immediate physical GPU-resource release: FramePins and the device domain keep their existing
resource-lifetime responsibility. The regression simulates budget invalidation on one test
Host after actual GPU completion with an unconsumed publication; it does not induce physical
device loss or prove replacement-device recovery.

## Changes and display provenance

Full project/author version, baseline, lease, Model/environment keys and configured/prepared
Arc identity define the reusable input phase. Camera, seed, depth, environment sampling
parameters and recipe size reset sampling through Core; exposure/profile/SPP/batch budget
reuse the phase and exposure/profile preserve the sampling epoch. A same key with a
changed complete Definition, including signed camera-origin zero, is rejected and cleared.
The reducer is CPU-only and works before a GPU frame exists.

Recipe size determines the trace image. View bounds/DPR only determine the bounded
external resolve target (at most 2048/device limit) with Core aspect-preserving presentation.
Resolve uses EV directly and shared display profiles into a premultiplied RGBA8 sRGB target.
An old completed front can remain visible during a hot camera reset; status therefore
reports actual Core `PresentedView` separately from the desired key and working-epoch SPP.
`presented_source` is the full key of the raw front's exact retained DTO. A pending
publication keeps its own DTO/tag even if another camera request replaces the working
source. Its completed `host_view_tag` transfers that owner to the front independently of
the current working epoch; the previous owner is released when another front replaces it.
Exposure/profile and target/batch changes update current resolve/job parameters while
preserving the raw-source tag and owner. This keeps A-front → B-pending → C-working
transitions attributable without an unbounded source map.
Working SPP must never be labelled as the old front image's SPP. Complete requires Core's
completed sample count and final admitted CPU image. Neither an encode nor a desired key
proves submission or visible pixels.

## Scope of evidence

The CPU tests use the formal sealed Model bridge and preparation without App/Arena dependencies.
Their structural fixtures simulate trusted Host input; actual ProjectSession authorization,
GUI mounting, Native/Web interaction and save/reopen are separate Host acceptance work.
The new producer does not supply OIDN execution, file export or a second GPU/CPU scheduler.

The view-only toolbar, aggregate CPU accounting and fair Host integration are described in
[Recipe document Trace mode](trace-recipe-document.md). `encode_with_batch_cap` applies a Host
quantum to one actual tile and restores the Recipe request; `last_encode_had_batch` remains
available after errors so the Host can retain a permit for work already recorded. Read-only
job/image residency accessors support the same bounded ledger.

A real encoded batch has a one-shot receipt-consumption latch. When a completed partial tile
has another Core batch to encode, retirement reports one change even if no whole SPP changed.
This supports event-driven Host continuation without treating repeated `needs_encode` reads
as progress or enabling perpetual idle feedback.

## Controlled static Recipe plan

The Host may hand off the opaque shared `RecipeRenderPlan` alongside its exact PreparedScene Arc.
The DTO validates Arc identity and camera/settings/size/SPP; a controlled PreparedScene without
that plan is rejected. This currently admits only the renderer's fixed normal-view R1 profile.
Other rough authored values remain explicitly unsupported. A controlled sampling change needs
a newly qualified source plan; exposure/profile changes reuse the completed raw image.

This producer does not enable Core presentation on a restricted Job. It uploads the completed
CPU image through the shared Host frame into a detached sRGB target, with CPU/upload admission
before conversion. Registration waits for submission completion and the captured source owner;
an abandoned upload enters Failed and retires rather than replacing the old front. View size
does not change the fixed sampling dimensions. Uploads defer if the Host already pumped that
frame. Actual vector capacity is checked against the admitted display layout.

NoWake readback signals remain unsubscribed. Once an actual map is encoded the producer retains
a process-unique Host polling ticket through active/retiring pending work. Document and application
demand merges preserve these tickets alongside thumbnail maps, including hidden Recipe retirement;
this requests only polling, not hidden sampling. Display completion/abandonment wakes the Host
after storing its outcome. Managed total budget and browser GPU acceptance remain separate gates.

The Host's `retire_gpu_receipts` hook consumes these results after polling even when a map
finishes later than its submission notification. Drawing suspension does not prevent retirement;
the Host keeps one pending redraw for resumption. A newer finished ticket does not hide an older
submitted map: polling accepts pending nonzero tickets up to the successfully armed upper bound.

The fixed CPU-image target keeps its original dimensions. The document gives `ImageViewport`
its aspect ratio for centered fitting, so a wide view does not stretch a square Recipe image.
This changes paint only, adds no viewport-size CPU/GPU image, and leaves sampling dimensions
and input coordinates unchanged. Ordinary Core presentation and Raster retain their own sizing.
