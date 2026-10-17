//! Trusted helper startup limits; this is not an OS access sandbox.
//!
//! Apply in the dedicated binary before reading any Job or starting a backend.
//! Nothing here accepts guest data, environment configuration, paths or handles.
//! RLIMIT fields are read back. macOS CPU delivery is signal-based: restoring
//! SIGXCPU makes it effective for the trusted helper, but does not provide an
//! uncatchable CPU kill against native code that changes signal disposition.
use std::{io, mem, ptr};

/// Aggregate process CPU, separate from C1's 10s prepare/12s wall deadlines.
pub const CPU_SECONDS: u64 = 30;
/// Future descriptor allocation ceiling, not an inherited-descriptor whitelist.
pub const OPEN_FILES: u64 = 128;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppliedLimit {
    pub soft: u64,
    pub hard: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppliedResourcePolicy {
    pub core: AppliedLimit,
    pub cpu: AppliedLimit,
    pub open_files: AppliedLimit,
    /// macOS unprivileged per-UID process ceiling. Linux includes threads in
    /// RLIMIT_NPROC and must retain the helper's backend thread creation.
    pub macos_processes: Option<AppliedLimit>,
}

/// Installs only stricter limits. A partial failure is terminal: the caller
/// must exit, never run a guest or continue with a reduced subset of policy.
pub fn apply_trusted_helper_policy() -> io::Result<AppliedResourcePolicy> {
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "helper resource policy unsupported on this OS",
    ));

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let core = lower_limit(libc::RLIMIT_CORE as u32, 0)?;
        restore_cpu_signal()?;
        let cpu = lower_limit(libc::RLIMIT_CPU as u32, CPU_SECONDS)?;
        let open_files = lower_limit(libc::RLIMIT_NOFILE as u32, OPEN_FILES)?;
        #[cfg(target_os = "macos")]
        let macos_processes = {
            // The observed no-fork behavior is for an unprivileged UID. Do not
            // silently advertise it when the helper has root credentials.
            if unsafe { libc::getuid() == 0 || libc::geteuid() == 0 } {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "helper requires unprivileged credentials",
                ));
            }
            Some(lower_limit(libc::RLIMIT_NPROC as u32, 1)?)
        };
        #[cfg(target_os = "linux")]
        let macos_processes = None;
        Ok(AppliedResourcePolicy {
            core,
            cpu,
            open_files,
            macos_processes,
        })
    }
}

fn lowered(old: libc::rlimit, ceiling: u64) -> libc::rlimit {
    let cap = ceiling as libc::rlim_t;
    libc::rlimit {
        rlim_cur: old.rlim_cur.min(cap),
        rlim_max: old.rlim_max.min(cap),
    }
}
fn lower_limit(resource: u32, ceiling: u64) -> io::Result<AppliedLimit> {
    let mut old: libc::rlimit = unsafe { mem::zeroed() };
    // libc uses c_int on Darwin and __rlimit_resource_t on Linux.
    if unsafe { libc::getrlimit(resource as _, &mut old) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let requested = lowered(old, ceiling);
    if unsafe { libc::setrlimit(resource as _, &requested) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut actual: libc::rlimit = unsafe { mem::zeroed() };
    if unsafe { libc::getrlimit(resource as _, &mut actual) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if actual.rlim_cur != requested.rlim_cur || actual.rlim_max != requested.rlim_max {
        return Err(io::Error::other("helper resource limit readback differs"));
    }
    Ok(AppliedLimit {
        soft: actual.rlim_cur as u64,
        hard: actual.rlim_max as u64,
    })
}
fn restore_cpu_signal() -> io::Result<()> {
    let mut action: libc::sigaction = unsafe { mem::zeroed() };
    action.sa_sigaction = libc::SIG_DFL;
    if unsafe { libc::sigemptyset(&mut action.sa_mask) } != 0
        || unsafe { libc::sigaction(libc::SIGXCPU, &action, ptr::null_mut()) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut signals: libc::sigset_t = unsafe { mem::zeroed() };
    if unsafe { libc::sigemptyset(&mut signals) } != 0
        || unsafe { libc::sigaddset(&mut signals, libc::SIGXCPU) } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let result = unsafe { libc::pthread_sigmask(libc::SIG_UNBLOCK, &signals, ptr::null_mut()) };
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::process::ExitStatusExt,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn ceilings_never_raise_a_stricter_inherited_soft_or_hard_limit() {
        for (soft, hard, cap, wanted) in [
            (16, 32, 128, (16, 32)),
            (64, 256, 128, (64, 128)),
            (256, 256, 128, (128, 128)),
            (0, 0, 128, (0, 0)),
        ] {
            let got = lowered(
                libc::rlimit {
                    rlim_cur: soft,
                    rlim_max: hard,
                },
                cap,
            );
            assert_eq!((got.rlim_cur, got.rlim_max), wanted);
        }
    }

    fn child(mode: &str) -> std::process::ExitStatus {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "process::resource_policy::tests::resource_child",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("CELL_RESOURCE_POLICY_CHILD", mode)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("resource child exceeded external wall supervision: {mode}");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    #[test]
    fn real_child_cpu_default_signal_and_fd_ceiling_are_effective() {
        assert!(child("fd").success());
        assert!(child("stricter_fd").success());
        let cpu = child("cpu");
        assert!(matches!(cpu.signal(), Some(libc::SIGXCPU | libc::SIGKILL)));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn real_macos_child_process_ceiling_keeps_threads_and_refuses_one_fork() {
        assert!(child("macos_processes").success());
    }

    /// Never runs resource mutations in the supervising test process.
    #[test]
    fn resource_child() {
        let Ok(mode) = std::env::var("CELL_RESOURCE_POLICY_CHILD") else {
            return;
        };
        match mode.as_str() {
            "fd" | "stricter_fd" => {
                if mode == "stricter_fd" {
                    lower_limit(libc::RLIMIT_NOFILE as u32, 32).unwrap();
                }
                let applied = apply_trusted_helper_policy().unwrap();
                assert_eq!(applied.core, AppliedLimit { soft: 0, hard: 0 });
                assert!(applied.cpu.hard <= CPU_SECONDS);
                assert!(applied.open_files.hard <= OPEN_FILES);
                if mode == "stricter_fd" {
                    assert_eq!(applied.open_files, AppliedLimit { soft: 32, hard: 32 });
                }
                let mut descriptors = Vec::new();
                loop {
                    let fd = unsafe { libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY) };
                    if fd < 0 {
                        assert_eq!(
                            io::Error::last_os_error().raw_os_error(),
                            Some(libc::EMFILE)
                        );
                        break;
                    }
                    descriptors.push(fd);
                    assert!(descriptors.len() <= OPEN_FILES as usize);
                }
                for fd in descriptors {
                    unsafe {
                        libc::close(fd);
                    }
                }
                // Raising the newly lowered hard limit is refused for the
                // ordinary helper credentials used by the central harness.
                let raised = libc::rlimit {
                    rlim_cur: (OPEN_FILES + 1) as _,
                    rlim_max: (OPEN_FILES + 1) as _,
                };
                if unsafe { libc::geteuid() } != 0 {
                    assert_ne!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &raised) }, 0);
                }
            }
            "cpu" => {
                lower_limit(libc::RLIMIT_CORE as u32, 0).unwrap();
                unsafe {
                    libc::signal(libc::SIGXCPU, libc::SIG_IGN);
                }
                restore_cpu_signal().unwrap();
                lower_limit(libc::RLIMIT_CPU as u32, 1).unwrap();
                loop {
                    std::hint::black_box(17u64.wrapping_mul(19));
                }
            }
            #[cfg(target_os = "macos")]
            "macos_processes" => {
                apply_trusted_helper_policy().unwrap();
                assert_eq!(thread::spawn(|| 7).join().unwrap(), 7);
                let pid = unsafe { libc::fork() };
                if pid == 0 {
                    unsafe {
                        libc::_exit(0);
                    }
                }
                let errno = io::Error::last_os_error().raw_os_error();
                if pid > 0 {
                    unsafe {
                        libc::waitpid(pid, ptr::null_mut(), 0);
                    }
                }
                assert_eq!(pid, -1);
                assert_eq!(errno, Some(libc::EAGAIN));
            }
            _ => panic!("unknown isolated resource test"),
        }
    }
}
