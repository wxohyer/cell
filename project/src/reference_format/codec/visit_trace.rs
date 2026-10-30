//! cfg-only原Hot256访问归因；有限静态scope/callsite，不保存作品或请求正文。
use std::{cell::RefCell, collections::BTreeMap, panic::Location};

struct Trace {
    scope: &'static str,
    calls: BTreeMap<(&'static str, &'static str, u32), u64>,
}
thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}
pub(crate) struct Guard;
pub(crate) struct Scope(Option<&'static str>);
pub(crate) fn begin() -> Guard {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        assert!(trace.is_none(), "Hot visit diagnostic must not nest");
        *trace = Some(Trace {
            scope: "other",
            calls: BTreeMap::new(),
        });
    });
    Guard
}
pub(crate) fn scope(label: &'static str) -> Scope {
    Scope(TRACE.with(|trace| {
        trace
            .borrow_mut()
            .as_mut()
            .map(|trace| std::mem::replace(&mut trace.scope, label))
    }))
}
pub(crate) fn record(caller: &'static Location<'static>, failed: bool) {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        let Some(trace) = trace.as_mut() else { return };
        let mut key = (trace.scope, caller.file(), caller.line());
        if !trace.calls.contains_key(&key) && trace.calls.len() >= 127 {
            key = ("other", "other-call-sites", 0);
        }
        let count = trace.calls.entry(key).or_default();
        *count = count.saturating_add(1);
        if failed {
            eprintln!(
                "HOT_VISIT_FAIL static_scope={} caller={}:{}",
                trace.scope,
                caller.file(),
                caller.line()
            );
            let mut rows = trace.calls.iter().collect::<Vec<_>>();
            rows.sort_unstable_by_key(|(_, count)| std::cmp::Reverse(**count));
            for ((scope, file, line), count) in rows.into_iter().take(24) {
                eprintln!("HOT_VISIT_COUNT scope={scope} caller={file}:{line} attempts={count}");
            }
        }
    });
}
impl Drop for Guard {
    fn drop(&mut self) {
        TRACE.with(|trace| {
            trace.borrow_mut().take();
        });
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        if let Some(previous) = self.0 {
            TRACE.with(|trace| {
                if let Some(trace) = trace.borrow_mut().as_mut() {
                    trace.scope = previous;
                }
            });
        }
    }
}
