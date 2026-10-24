#![cfg(all(feature = "allocation-diagnostics", not(target_arch = "wasm32")))]

use cell_perf::allocation::*;
use std::alloc::{GlobalAlloc, Layout, System};

#[global_allocator]
static ALLOCATOR: ObservedAllocator<System> = ObservedAllocator::new(System);

fn panicking_collector(_: StackSampleTicket) -> StackSampleOutcome {
    panic!("intentional collector panic, isolated subprocess");
}

#[test]
fn collector_panic_aborts_without_unwinding_through_global_allocator() {
    const CHILD: &str = "CELL_PERF_COLLECTOR_ABORT_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        // Keep panic reporting from allocating or writing unrelated test output.
        std::panic::set_hook(Box::new(|_| {}));
        let _window = AllocationWindow::start_with_diagnostics(DiagnosticsConfig {
            phases: true,
            observer_phase: 10,
            correlation: 0,
            stack: Some(StackSamplingConfig {
                probability_denominator: 1,
                large_threshold_bytes: 4096,
                seed: 0,
                max_selected: 1,
                collector: panicking_collector,
            }),
        })
        .unwrap();
        let _pointer = unsafe { ALLOCATOR.alloc(Layout::from_size_align(16, 8).unwrap()) };
        // Distinguish an incorrectly returning collector path from actual abort.
        std::process::exit(77);
    }
    let executable = std::env::current_exe().unwrap();
    let result = std::process::Command::new(executable)
        .arg("--exact")
        .arg("collector_panic_aborts_without_unwinding_through_global_allocator")
        .arg("--nocapture")
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_ne!(result.status.code(), Some(77));
    // A caught/ordinary test panic would exit 101, not an abort signal.
    assert_ne!(result.status.code(), Some(101));
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(result.status.signal(), Some(6)); // SIGABRT, including macOS/Linux.
    }
}
