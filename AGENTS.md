# Cell project guidance

## Scope

These instructions apply to the entire workspace. Keep detailed design knowledge in
the repository documentation and keep this file limited to rules that should apply
to every task.

## Before changing code

- Run `git status --short` and preserve existing user changes, including untracked files.
- Read the root `README.md`, then follow the nearest module `README.md` and `docs/`
  links for the area being changed.
- Treat `Cargo.toml` and source code as the authority for current APIs and dependency
  versions. Documentation must not claim planned behavior is already implemented.
- For crashes, obtain a stack trace, log, dump, or reproducible case before changing
  a likely-looking panic site.

## Architecture boundaries

- `math` and `core` are foundation crates and must not depend on UI, rendering, or apps.
- `blueprint` owns runtime graph semantics; `editor` may depend on `blueprint`, never
  the reverse.
- `app/*` packages are composition roots. Formal crates must not depend on `app/*` or
  `arena/*`.
- `arena/*` contains experiments and verification programs. Promote mature behavior
  into a formal crate before using it in production paths.
- Keep editor state, runtime execution, rendering shapes, and platform event loops in
  separate modules.
- Preserve desktop and `wasm32` compatibility unless a task explicitly narrows scope.

## Dependencies

- Declare shared third-party versions in the root `[workspace.dependencies]` table.
- Child crates inherit shared dependencies with `{ workspace = true }` and retain only
  crate-specific features locally.
- Document optional internal dependencies and the feature that enables each edge.
- Do not introduce a new cross-crate dependency merely to share one small type; first
  consider a focused foundation type or an application-level adapter.

## Validation

- Documentation-only changes: run `python3 scripts/check_docs.py` and `git diff --check`.
- Focused Rust changes: run `cargo fmt --all -- --check` and the affected package tests.
- Cross-crate changes: run `cargo test --workspace --all-targets` when practical.
- Web changes: also run the relevant `wasm32-unknown-unknown` check.
- GUI behavior is not verified by compilation alone; run and inspect the relevant app
  when the requested outcome is visual or interactive.
- Report compilation, automated tests, runtime inspection, and generated artifacts as
  separate claims.

## Documentation

- `README.md` is navigation and quick-start material, not a changelog or backlog.
- `docs/architecture/` owns cross-crate architecture; crate-local `docs/` owns detailed
  module design and usage.
- Record durable architectural decisions in `docs/adr/`. Track unfinished work in an
  issue or milestone rather than authoritative architecture text.
- Prefer relative links, one source of truth per concept, and kebab-case filenames.
- Update documentation in the same change when public behavior, commands, boundaries,
  or supported platforms change.
