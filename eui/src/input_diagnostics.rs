//! 对一次同步 Input 回合的可选观察。
//! 不承载事件、权威或持久身份，仅关联并限制追踪日志行。
use std::{cell::Cell, fmt};

const LIMIT: u8 = 63; // 为截断回执预留最后一行。
/// 线程内同步诊断批次和事件位置，累计已输出/省略行数，不存文本或交互身份。
#[derive(Clone, Copy, Default)]
struct Context {
    batch: Option<u64>,
    event: Option<usize>,
    emitted: u8,
    omitted: usize,
}
thread_local! { static CURRENT: Cell<Context> = const { Cell::new(Context { batch: None, event: None, emitted: 0, omitted: 0 }) }; }

/// 同步输入诊断的作用域保护器，退出时恢复先前线程上下文，不持有输入权威。
pub struct InputDiagnosticScope(Context);

/// 观察已有宿主批次；None 或禁用日志时不输出。
/// 嵌套回合退出时恢复父上下文，包括异常展开。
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

/// 仅在实际路由/结果位置调用。详情不得含文本、值或剪贴板内容；
/// 本函数不读取或修改 UI 状态。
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
