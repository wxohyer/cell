# Editor Resources

Project authority adapters for [`cell_resources`](../../resources/README.md).
The CPU cache, sealed preparations, admission receipts and Effect validation have
one implementation in that neutral crate. This crate keeps only:

- `ProjectResourceReadPort`, binding exact immutable resource reads to the current
  ProjectSession revision and preserving all source authorization checks;
- `into_project_error` / `from_project_error`, preserving error categories,
  operation and provider message at the editor boundary;
- the author-command error adapter for shared Effect validation;
- temporary re-exports for existing editor/preview consumers, removed as those
  callers migrate to direct `cell_resources` dependencies during P3.

Scene Project author/catalog adapters and progressive Scene traversal still live
under `editor/scene`. They must be split at their actual author boundary in P3b;
this stage does not claim an independent runtime Scene loader.

Validate the neutral algorithms with `cargo test --locked -p cell_resources`,
then `cargo test --locked -p editor_resources -p scene_editor` for Project
integration and the workspace dependency checker. Runtime visual acceptance is
separate from these checks.
