use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

fn context() -> UiResourceAuthorContext {
    let mut ids = SequenceIdGenerator::new(989_000);
    UiResourceAuthorContext {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: cell_project::ProjectRevision::new(4),
        document_revision: 7,
        session_generation: 3,
        node: ids.generate(),
        edit_cursor: None,
    }
}

#[test]
fn plot_catalog_token_requires_the_exact_accepted_read_and_reload_retires_it() {
    let context = context();
    let mut author = PlotAuthorUi::default();
    author.context = Some(context);
    assert_eq!(author.valid_context(0), None);
    author.sequence = 42;
    author.accepted = Some(42);
    assert_eq!(author.valid_context(41), None);
    assert_eq!(author.valid_context(42), Some(context));
    author.reload().unwrap();
    assert_eq!(author.sequence, 43);
    assert_eq!(author.valid_context(42), None);
    assert_eq!(author.valid_context(43), None);
    author.accepted = Some(43);
    author.context = None;
    assert_eq!(author.valid_context(43), None);
}

#[test]
fn plot_catalog_reload_resets_retry_failure_and_handles_exhaustion_without_wrapping() {
    let mut author = PlotAuthorUi::default();
    author.failed = true;
    author.retries = 120;
    author.accepted = Some(2);
    author.reload().unwrap();
    assert!(!author.failed);
    assert_eq!(author.retries, 0);
    assert_eq!(author.accepted, None);
    assert!(!author.needs_frame());
    author.sequence = u64::MAX;
    assert!(author.reload().is_err());
    assert_eq!(author.sequence, u64::MAX);
}
