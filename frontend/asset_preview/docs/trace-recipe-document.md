# RenderRecipe document Trace mode

`RenderRecipeDocument` defaults to Raster. With `asset_preview/pathtrace`, its existing
view toolbar offers 光栅 / 光追 and 暂停 / 恢复 / 取消. These are view-session intents:
they do not create author Commands, Drafts, History, dirty state or persisted mode fields.
Feature-off builds keep the existing Raster document and its original controls.

## Qualification and lifecycle

The document requests Trace only through `PreviewProjectPort`. Clear carries the document's
asset ID; the Controller only clears its lane when that asset is still wanted. An inactive
B document cannot cancel the active A document while the Host synchronizes all records.
A returned immutable
`TraceRecipePreviewData` must pass the same full baseline, project/author identity,
view lease and expected candidate guard as Raster. Comparison-only cached baseline
never qualifies a Trace request or frame.

- **Ready:** accept only the current qualified DTO; resume according to the user's pause state.
- **PendingBusy:** preserve desired input and its bounded current/front/retiring owners,
  pause sampling, withdraw queued GPU intent and remove the external image. A later
  fresh Ready may restore that exact candidate. No cached baseline is used as authority.
- **Unavailable, read error or changed baseline:** revoke the producer and clear the
  host request as applicable. Submitted old work retires through the producer's receipt path.
- **Hide or Raster:** revoke Trace and withdraw its scheduling intent. The Host still drains
  hidden jobs and includes their ownership in the shared CPU budget until retirement.
- **Cancel:** clear desired input and host request, retain only necessary retirement,
  and stay cancelled across syncs. Clicking Trace starts again; Pause/Resume preserves samples.

Denoise Off is the initial capability. An OIDN request reports an explicit unsupported
message and does not display raw output as a successful OIDN result.

## One Host CPU budget

The document owns only a bounded accounting snapshot, not a resource authority or a
second allocation pool. All checked additions share a 512 MiB ceiling. Its own reported
upper bound includes:

1. Every distinct retained DTO's `retained_owned_cpu_upper_bytes`, after Arc deduplication.
   This excludes the factory's borrowed caller `additional_old_trace_cpu_bytes` (O), so
   reporting it cannot recursively add old O. Shared phase bytes can conservatively be
   counted more than once for distinct DTOs; there is no guessed phase decomposition.
2. Actual retained Core CPU-image capacities plus conservative Arc headers.
3. Two bounded job-control reservations, including one future job while another retires.
   Each covers direct job/control layout plus 64 KiB for bounded handle/receipt metadata;
   opaque graphics-driver/runtime allocation is not described as managed memory or RSS.
4. The largest next CPU-readback layout among all retained inputs, including its Arc header.
5. A 16 MiB frame CPU-packing reserve. A Host frame configured above that admitted maximum
   is explicitly rejected for new Trace work.

Before CPU image arrays allocate, the producer's admission closure checks current inputs,
other documents, retained images and the new image peak. Freeze checks actual capacity
against that reservation before creating the immutable Arc. Retired maps can drain without
allocation even if a fresh admission snapshot is unavailable.

The Host must aggregate **all retained Recipe documents**, including hidden ones:

- Sum each `trace_external_cpu_upper_bytes()` with checked arithmetic and pass the total
  once to the Controller's external CPU setter before source-factory work.
- Before document sync, retirement and encoding, give each document the sum for all others
  using `set_trace_other_document_cpu_upper_bytes`. That value affects local GPU/readback
  admission but is excluded from the own getter, preventing another recursive sum.
- The document never overwrites the Controller's global external total itself. Overflow or
  a combined peak above 512 MiB refuses work explicitly; a retained upper bound is not free budget.

## Shared GPU frame and wake contract

The Host supplies its waker through `set_host_waker`. The document passes it to the producer
and to the Interactive client registered through the existing
`DeviceResources::shared(GpuWorkScheduler::default)` service. Hidden, unqualified, paused
or suspended views withdraw queued intent. A submitted permit remains owned by its callback.

After its ordinary device poll, the Host calls `retire_trace_after_host_poll` for all retained
Recipe documents, including hidden ones. That method does not poll or wait. Encode also
consumes ready receipts through the same bounded path; repeated consumption is harmless.
A real encoded partial-batch receipt becomes a one-shot work change when it is ready and
Core has another finite batch to encode. Repeated retirement does not report progress merely
because `needs_encode` remains true. The Host can therefore advance from actual completion
wakes without forced redraw loops, even when Core's whole-SPP `changed` remains false.
Visible message changes mark feedback; unchanged Complete/Paused/Cancelled frames do not
re-arm feedback after flush. The completed front resolves on the next signalled shared frame. FrameDemand requests finite preparation/retirement or an
explicitly deferred fair turn; no fabricated readback ticket is used. Existing shared-frame
readback signals and the waker trigger completion servicing.

CPU admission and an actual Interactive permit are both required before starting/encoding
new work. Paused Core housekeeping, such as a queued final readback, may obtain the same
bounded permit while new samples stay paused. The producer temporarily caps `job.tile_pixels` to the smaller of the Recipe request
and `client.priority().pixel_quantum()` (currently 262144 for Interactive), then restores the
requested value. SPP, seed and author batch size are unchanged. Status reports requested,
fair maximum and most recent actual sampling-pixel count.

The permit is captured by the shared encoder only when a real Core batch was encoded,
including an error after that encoding. Submitted completion releases it; dropping an
unsubmitted encoder releases it through captured ownership. A no-batch frame drops it
immediately. The document creates no device, queue or submission and performs no blocking
poll or readback.

## Display and evidence

Recipe size controls sampling. The viewport/DPR controls only the producer's aspect-preserving
resolve target. EV/profile changes only resolve existing samples. Status reports current
working epoch/SPP separately from the raw front's exact source candidate and epoch; no old
front is relabelled as the current candidate's completed sampling.

CPU tests mount the actual toolbar and route accessibility activation through UiScene into
the normal UiAction handler, then inspect author-state invariants. They cover Busy/Ready,
revocation, full-key guards, OIDN rejection, own/peer CPU sums, overflow and the production
permit-retention helpers. Feature-off tests retain the original document coverage.
The explicit ignored Metal integration test adds actual mounted Widget actions, same-device
shared-frame submission/polling, the 513×512/2-SPP quantum split (262144 + 512), CPU peer-budget
refusal, permit completion/abandonment, EV/profile output pixels, and source retirement. Its
continuation requires actual Host wake plus one-shot retirement progress; stable Complete,
Paused and Cancelled encode/flush cycles have no feedback or FrameDemand. This trusted Host
fixture does not establish Native application mounting, Web runtime or Project authorization;
those require the integrated App acceptance.
