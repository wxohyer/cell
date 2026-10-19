//! Native foreground lifecycle only; author execution stays in the shared Host.
use cell_editor::automation::BridgeError;
use cell_editor_cli::{args::CliArgs, output::CliOutcome};

pub fn run(args: &CliArgs) -> CliOutcome {
    match run_native(args) {
        Ok(value) => CliOutcome::value(value),
        Err(error) => CliOutcome::error(error),
    }
}

#[cfg(unix)]
fn run_native(args: &CliArgs) -> Result<serde_json::Value, BridgeError> {
    use cell_editor::headless::HeadlessHost;
    use cell_editor_cli::output;
    use std::io::Write;
    use std::sync::atomic::Ordering;

    // Install before opening a writer. A stop signal records intent only; the
    // main loop consumes every accepted result and asks the authority to close.
    let _signals = signals::StopSignals::install()?;
    let path = args.project.clone().ok_or_else(|| {
        BridgeError::new("invalid_request", "session serve requires --project PATH")
    })?;
    let mut host = HeadlessHost::open(path)?;
    let started = CliOutcome::value(serde_json::json!({
        "event": "session_started",
        "session": host.startup_info(),
    }));
    let mut stdout = std::io::stdout().lock();
    if let Err(error) =
        output::write(&started, args.json, &mut stdout).and_then(|()| stdout.flush())
    {
        // A consumer losing stdout does not authorize dropping accepted author
        // state. The server remains reachable and can still be saved/stopped.
        eprintln!("output_failed: {error}; session remains available until clean shutdown");
    }
    drop(stdout);
    let mut closing = false;
    let mut last_tick_error = None;
    loop {
        if signals::STOP_REQUESTED.swap(false, Ordering::Relaxed) {
            host.request_close();
            closing = true;
        }
        if let Err(error) = host.tick() {
            let message = format!("{}: {}", error.code, error.message);
            if last_tick_error.as_deref() != Some(message.as_str()) {
                eprintln!("{message}; session retained to resolve the original result");
                last_tick_error = Some(message);
            }
        } else {
            last_tick_error = None;
        }
        if closing || host.is_close_requested() {
            match host.try_close() {
                Ok(true) => {
                    return Ok(serde_json::json!({
                        "event": "session_stopped",
                        "instance": host.instance().instance,
                    }));
                }
                Ok(false) => {}
                Err(error) => {
                    eprintln!(
                        "{}: {}; session remains available; resolve/save through --session and signal again",
                        error.code, error.message
                    );
                    let refused = CliOutcome::value(serde_json::json!({
                        "event": "session_close_refused",
                        "instance": host.instance().instance,
                        "error": error,
                    }));
                    let mut stdout = std::io::stdout().lock();
                    if let Err(error) = output::write(&refused, args.json, &mut stdout)
                        .and_then(|()| stdout.flush())
                    {
                        eprintln!("output_failed: {error}; session retained");
                    }
                    closing = false;
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[cfg(not(unix))]
fn run_native(_: &CliArgs) -> Result<serde_json::Value, BridgeError> {
    Err(BridgeError::unsupported(
        "native Unix session serving is unavailable on this platform",
    ))
}

#[cfg(unix)]
mod signals {
    use super::BridgeError;
    use std::sync::atomic::{AtomicBool, Ordering};

    pub(super) static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

    extern "C" fn stop_requested(_: libc::c_int) {
        STOP_REQUESTED.store(true, Ordering::Relaxed);
    }

    pub(super) struct StopSignals {
        interrupt: libc::sigaction,
        terminate: libc::sigaction,
    }

    impl StopSignals {
        pub(super) fn install() -> Result<Self, BridgeError> {
            // SAFETY: sigaction values are initialized before use; handlers only
            // store an atomic flag and never touch the Host or allocate memory.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                let mut interrupt = std::mem::zeroed();
                let mut terminate = std::mem::zeroed();
                action.sa_sigaction = stop_requested as *const () as libc::sighandler_t;
                libc::sigemptyset(&mut action.sa_mask);
                STOP_REQUESTED.store(false, Ordering::Relaxed);
                if libc::sigaction(libc::SIGINT, &action, &mut interrupt) != 0 {
                    return Err(signal_error());
                }
                if libc::sigaction(libc::SIGTERM, &action, &mut terminate) != 0 {
                    libc::sigaction(libc::SIGINT, &interrupt, std::ptr::null_mut());
                    return Err(signal_error());
                }
                Ok(Self {
                    interrupt,
                    terminate,
                })
            }
        }
    }

    impl Drop for StopSignals {
        fn drop(&mut self) {
            // SAFETY: restore the valid dispositions captured during install.
            unsafe {
                libc::sigaction(libc::SIGINT, &self.interrupt, std::ptr::null_mut());
                libc::sigaction(libc::SIGTERM, &self.terminate, std::ptr::null_mut());
            }
        }
    }

    fn signal_error() -> BridgeError {
        BridgeError::new(
            "storage_unavailable",
            format!(
                "cannot install clean-stop signals: {}",
                std::io::Error::last_os_error()
            ),
        )
    }
}
