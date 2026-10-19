//! Optional observation of one synchronous Input turn. This carries no events,
//! authority or persistent identity; it only correlates and bounds trace lines.
use std::{cell::Cell, fmt};

const LIMIT: u8 = 63; // Reserve one final line for a truncation receipt.
#[derive(Clone, Copy, Default)]
struct Context {
    batch: Option<u64>,
    event: Option<usize>,
    emitted: u8,
    omitted: usize,
}
thread_local! { static CURRENT: Cell<Context> = const { Cell::new(Context { batch: None, event: None, emitted: 0, omitted: 0 }) }; }

pub struct InputDiagnosticScope(Context);

/// Observes an existing host batch. None/disabled logging performs no output.
/// A nested turn restores its parent context on return, including during unwind.
pub fn scoped_batch(batch: Option<u64>) -> InputDiagnosticScope {
    let batch = batch.filter(|_| log::log_enabled!(target: "cell_input_trace", log::Level::Debug));
    InputDiagnosticScope(CURRENT.with(|current| {
        current.replace(Context {
            batch,
            ..Default::default()
        })
    }))
}

pub fn event_index(index: usize) {
    CURRENT.with(|current| {
        let mut context = current.get();
        context.event = Some(index);
        current.set(context);
    });
}

pub fn enabled() -> bool {
    CURRENT.with(|current| current.get().batch.is_some())
}

/// Call only at an actual routing/result point. Details must omit text, values
/// and clipboard contents; this function does not inspect or mutate UI state.
pub fn emit(stage: &'static str, details: fmt::Arguments<'_>) {
    CURRENT.with(|current| {
        let mut context = current.get();
        let Some(batch) = context.batch else { return };
        if context.emitted == LIMIT {
            context.omitted = context.omitted.saturating_add(1);
        } else {
            context.emitted += 1;
            log::debug!(target: "cell_input_trace", "stage={stage} batch={batch} event_index={:?} {details}", context.event);
        }
        current.set(context);
    });
}

impl Drop for InputDiagnosticScope {
    fn drop(&mut self) {
        let ended = CURRENT.with(|current| current.replace(self.0));
        if let Some(batch) = ended.batch
            && ended.omitted > 0
        {
            log::debug!(target: "cell_input_trace", "stage=trace_truncated batch={batch} omitted={}", ended.omitted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_and_nested_turns_restore_parent_correlation_without_history() {
        let outer = Context {
            batch: Some(7),
            event: Some(2),
            emitted: 63,
            omitted: 0,
        };
        CURRENT.with(|current| current.set(outer));
        emit("extra", format_args!("safe_kind=pointer_down"));
        assert_eq!(CURRENT.with(|current| current.get().emitted), 63);
        assert_eq!(CURRENT.with(|current| current.get().omitted), 1);
        {
            let _nested = scoped_batch(None);
            assert!(!enabled());
            event_index(5);
            emit("disabled", format_args!("safe_kind=pointer_up"));
        }
        assert_eq!(CURRENT.with(|current| current.get().batch), Some(7));
        assert_eq!(CURRENT.with(|current| current.get().event), Some(2));
        CURRENT.with(|current| current.set(Context::default()));
    }

    #[test]
    fn one_turn_has_at_most_63_records_and_one_truncation_receipt() {
        CURRENT.with(|current| {
            current.set(Context {
                batch: Some(9),
                ..Default::default()
            })
        });
        for _ in 0..100 {
            emit("target", format_args!("kind=pointer_up"));
        }
        let ended = CURRENT.with(|current| current.replace(Context::default()));
        assert_eq!(ended.emitted, 63);
        assert_eq!(ended.omitted, 37);
    }

    #[test]
    fn disabled_scope_does_not_format_details_or_retain_batch() {
        struct NeverFormat;
        impl fmt::Display for NeverFormat {
            fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
                panic!("disabled diagnostics must not evaluate display");
            }
        }
        let _scope = scoped_batch(None);
        emit("disabled", format_args!("{}", NeverFormat));
        assert!(!enabled());
        assert_eq!(CURRENT.with(|current| current.get().emitted), 0);
    }

    #[test]
    fn unwinding_an_inner_scope_restores_the_outer_input_position() {
        CURRENT.with(|current| {
            current.set(Context {
                batch: Some(12),
                event: Some(4),
                ..Default::default()
            })
        });
        let result = std::panic::catch_unwind(|| {
            let _inner = scoped_batch(None);
            event_index(99);
            panic!("test controlled unwind");
        });
        assert!(result.is_err());
        assert_eq!(CURRENT.with(|current| current.get().batch), Some(12));
        assert_eq!(CURRENT.with(|current| current.get().event), Some(4));
        CURRENT.with(|current| current.set(Context::default()));
    }
}
