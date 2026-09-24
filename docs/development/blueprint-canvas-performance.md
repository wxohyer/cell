# Blueprint Canvas Node-Move Performance

## Problem

The Blueprint Canvas is a retained EUI widget, but a node drag makes the canvas dirty every
pointer update. Before this change, each dirty paint rebuilt every visible connection and every
visible node. Each connection also sampled its Bezier curve again. With a large graph, moving one
node therefore repeated work for graph elements whose author data and screen geometry did not
change.

This document covers the Cell Editor Blueprint Canvas only. It does not alter the `blueprint_editor`
model, runtime graph, ProjectSession, or author-document format.

## Design

During a node-move Draft, the canvas divides paint work into three layers in painter order:

1. **Static wires**: every connection not attached to the moved node.
2. **Dynamic wires**: only connections attached to the moved node.
3. **Static node slices around the moved node**: unaffected nodes before and after the moved node
   are retained separately, preserving the ordinary Blueprint paint order exactly.

The static wire and node layers are retained EUI meshes. The first drag frame captures them; later
frames replay them through `Renderer::draw_mesh`. The cache key contains the immutable document
identity, view epoch, canvas bounds, camera origin/scale, selected node, and moved-node identity.
Any document snapshot, selection, size, camera, or resource-atlas change rebuilds the cache.

The cache is intentionally a presentation cache:

- node movement still updates only the existing interaction Draft until release;
- release still emits one revision-bound Blueprint move intent and one Project command;
- cancellation, a changed document revision, project switch, and an unavailable edit context
  discard the Draft and stop using its cache;
- cached meshes are validated against EUI font/image atlas versions before reuse.

The cache does not rasterize node text into a new asset and does not persist GPU or CPU image data.
It uses EUI's existing mesh-retention path, so native and wasm32 retain the same content and
sampling rules.

## Scope and trade-offs

This pass optimizes the dominant drag path: a single-node move in a large graph. It does not cache
wire-creation previews, released wire fusion, node/property edits, or camera navigation because
those paths have changing geometry or different feedback requirements. Those frames continue to
render accurately over the static layers.

The cache duplicates the static canvas mesh while a move is active. Its lifetime is bounded to the
view and is replaced whenever its key changes. This trades a bounded temporary CPU mesh for
avoiding repeated curve sampling, text layout, node tessellation, and mesh construction on every
pointer update.

## Acceptance

The implementation must satisfy all of the following:

- In a dense graph, repeated updates of one node move reuse static wire/node meshes after the first
  drag paint.
- Dynamic geometry contains only the moved node and its incident wires; nodes and wires not
  attached to it remain in the cached layers.
- A drag still has no author mutation before release, emits one move intent on release, and
  cancellation restores the authoritative position.
- Cache keys reject stale document/camera/selection data and atlas changes.
- Existing Blueprint interaction, document-tab, native and wasm build checks remain green.
