use crate::DeviceStatus;
use kira::backend::cpal::cpal::ErrorKind;
use std::collections::VecDeque;

const WARNING_CAPACITY: usize = 64;
const WARNING_MESSAGE_CHARACTERS: usize = 512;

/// Main-thread diagnostics. Audio callbacks never allocate these messages.
#[derive(Default)]
pub(crate) struct DeviceDiagnostics {
    pending: VecDeque<String>,
    omitted: u64,
    #[cfg(all(not(target_arch = "wasm32"), not(test)))]
    backend_discarded: u64,
}
impl DeviceDiagnostics {
    fn warning(&mut self, message: String) {
        if self.pending.len() == WARNING_CAPACITY {
            self.pending.pop_front();
            self.omitted = self.omitted.saturating_add(1);
        }
        self.pending
            .push_back(message.chars().take(WARNING_MESSAGE_CHARACTERS).collect());
    }
    pub(crate) fn take(&mut self) -> Vec<String> {
        let mut warnings: Vec<_> = self.pending.drain(..).collect();
        if self.omitted != 0 {
            warnings.push(format!(
                "Audio warnings: {} older warning messages omitted by the bounded queue",
                self.omitted
            ));
            self.omitted = 0;
        }
        warnings
    }
}

/// CPAL explicitly documents these three notifications as continuing playback.
/// All other and future error categories remain conservative failures.
fn warning_index(kind: ErrorKind) -> Option<usize> {
    match kind {
        ErrorKind::Xrun => Some(0),
        ErrorKind::DeviceChanged => Some(1),
        ErrorKind::RealtimeDenied => Some(2),
        _ => None,
    }
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
pub(crate) type AudioBackend = kira::backend::cpal::CpalBackend;

#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) struct AudioBackend(pub(crate) kira::backend::mock::MockBackend);
#[cfg(all(test, not(target_arch = "wasm32")))]
impl kira::backend::Backend for AudioBackend {
    type Settings = kira::backend::mock::MockBackendSettings;
    type Error = String;
    fn setup(settings: Self::Settings, buffer_size: usize) -> Result<(Self, u32), String> {
        kira::backend::mock::MockBackend::setup(settings, buffer_size)
            .map(|(backend, rate)| (Self(backend), rate))
            .map_err(|_| "mock setup failed".into())
    }
    fn start(&mut self, renderer: kira::backend::Renderer) -> Result<(), String> {
        self.0
            .start(renderer)
            .map_err(|_| "mock start failed".into())
    }
}
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn status(_: &mut AudioBackend, _: &mut DeviceDiagnostics) -> DeviceStatus {
    DeviceStatus::Running
}

#[cfg(all(not(target_arch = "wasm32"), not(test)))]
pub(crate) fn status(
    backend: &mut AudioBackend,
    diagnostics: &mut DeviceDiagnostics,
) -> DeviceStatus {
    let mut failure = None;
    // Kira's handled error ring has 64 slots. Bound this drain even if a
    // producer keeps refilling it; warnings must not hide a queued fatal error.
    for _ in 0..64 {
        let Some(error) = backend.pop_error() else {
            break;
        };
        if warning_index(error.kind()).is_some() {
            diagnostics.warning(format!("Audio {:?}: {error}", error.kind()));
        } else if failure.is_none() {
            failure = Some(format!("{:?}: {error}", error.kind()));
        }
    }
    if let Some(discarded) = backend.num_stream_errors_discarded() {
        if discarded > diagnostics.backend_discarded {
            diagnostics.warning(format!("Audio backend diagnostic queue overflow: {} stream notifications were discarded upstream; their error categories are unavailable", discarded - diagnostics.backend_discarded));
        }
        diagnostics.backend_discarded = discarded;
    }
    match failure {
        Some(failure) => DeviceStatus::Failed(failure),
        None => DeviceStatus::Running,
    }
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn unlock(_: &mut AudioBackend) -> Result<(), String> {
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub(crate) use browser::AudioBackend;
#[cfg(target_arch = "wasm32")]
pub(crate) fn status(
    backend: &mut AudioBackend,
    diagnostics: &mut DeviceDiagnostics,
) -> DeviceStatus {
    backend.status(diagnostics)
}
#[cfg(target_arch = "wasm32")]
pub(crate) fn unlock(backend: &mut AudioBackend) -> Result<(), String> {
    backend.unlock()
}

#[cfg(all(target_arch = "wasm32", target_feature = "atomics"))]
compile_error!("cell_audio Web backend currently supports single-threaded wasm only");

#[cfg(target_arch = "wasm32")]
mod browser {
    use super::{DeviceDiagnostics, warning_index};
    use crate::DeviceStatus;
    use cpal::{
        Device, Stream, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    };
    use kira::backend::{Backend, Renderer};
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicU64, Ordering},
        },
    };
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{AudioContext, AudioContextState};

    thread_local! {
        // CPAL's ordinary wasm callbacks run on this same local thread. The
        // callback captures only an integer key, keeping its Send contract.
        static CONTEXTS: RefCell<BTreeMap<u64, AudioContext>> = RefCell::new(BTreeMap::new());
        static NEXT_CONTEXT: Cell<u64> = const { Cell::new(1) };
    }

    pub(crate) struct AudioBackend {
        pending: Option<(Device, StreamConfig)>,
        stream: Option<Stream>,
        enabled: Arc<AtomicBool>,
        failed: Arc<AtomicBool>,
        warnings: Arc<[AtomicU64; 3]>,
        failure: Rc<RefCell<Option<String>>>,
        unlocking: Rc<Cell<bool>>,
        context_key: u64,
    }
    impl Backend for AudioBackend {
        type Settings = ();
        type Error = String;
        fn setup(_: (), _: usize) -> Result<(Self, u32), String> {
            let host = cpal::host_from_id(cpal::HostId::WebAudio).map_err(|e| e.to_string())?;
            let device = host
                .default_output_device()
                .ok_or("no WebAudio output device")?;
            let mut config = device
                .default_output_config()
                .map_err(|e| e.to_string())?
                .config();
            config.channels = 2;
            config.buffer_size = cpal::BufferSize::Fixed(1024);
            let rate = config.sample_rate;
            let context_key = NEXT_CONTEXT.with(|next| {
                let value = next.get();
                next.set(
                    value
                        .checked_add(1)
                        .ok_or("WebAudio context identity exhausted")?,
                );
                Ok::<_, String>(value)
            })?;
            Ok((
                Self {
                    pending: Some((device, config)),
                    stream: None,
                    enabled: Arc::new(AtomicBool::new(false)),
                    failed: Arc::new(AtomicBool::new(false)),
                    warnings: Arc::new(std::array::from_fn(|_| AtomicU64::new(0))),
                    failure: Rc::new(RefCell::new(None)),
                    unlocking: Rc::new(Cell::new(false)),
                    context_key,
                },
                rate,
            ))
        }
        fn start(&mut self, mut renderer: Renderer) -> Result<(), String> {
            let (device, config) = self.pending.take().ok_or("audio backend already started")?;
            let channels = config.channels;
            let enabled = self.enabled.clone();
            let failed = self.failed.clone();
            let warnings = self.warnings.clone();
            let context_key = self.context_key;
            let stream = device
                .build_output_stream(
                    config,
                    move |output: &mut [f32], _| {
                        let running = CONTEXTS.with(|contexts| {
                            contexts.borrow().get(&context_key).is_some_and(|context| {
                                context.state() == AudioContextState::Running
                            })
                        });
                        if enabled.load(Ordering::Acquire) && running {
                            renderer.on_start_processing();
                            renderer.process(output, channels);
                        } else {
                            output.fill(0.0);
                        }
                    },
                    move |error| {
                        if let Some(index) = warning_index(error.kind()) {
                            // No strings, locks or allocations in this callback.
                            let _ = warnings[index].try_update(
                                Ordering::Relaxed,
                                Ordering::Relaxed,
                                |count| Some(count.saturating_add(1)),
                            );
                        } else {
                            failed.store(true, Ordering::Release);
                        }
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            // Starts CPAL's scheduling; Renderer remains gated until the actual context runs.
            self.stream = Some(stream);
            let context = self.context().ok_or("WebAudio context missing")?.clone();
            CONTEXTS.with(|contexts| {
                let mut contexts = contexts.borrow_mut();
                if contexts.len() >= 32 {
                    return Err("WebAudio context budget exceeded (32)".to_string());
                }
                contexts.insert(self.context_key, context);
                Ok(())
            })?;
            self.stream
                .as_ref()
                .ok_or("WebAudio stream missing")?
                .play()
                .map_err(|e| e.to_string())?;
            Ok(())
        }
    }
    impl AudioBackend {
        fn context(&self) -> Option<&AudioContext> {
            match self.stream.as_ref()?.as_inner() {
                cpal::platform::StreamInner::WebAudio(stream) => Some(stream.audio_context()),
                #[allow(unreachable_patterns)]
                _ => None,
            }
        }
        pub(crate) fn status(&self, diagnostics: &mut DeviceDiagnostics) -> DeviceStatus {
            for (index, category) in ["Xrun", "DeviceChanged", "RealtimeDenied"]
                .iter()
                .enumerate()
            {
                let count = self.warnings[index].swap(0, Ordering::Relaxed);
                if count != 0 {
                    diagnostics.warning(format!(
                        "WebAudio {category}: {count} continuing-playback notifications"
                    ));
                }
            }
            let failure = self.failure.borrow().clone();
            let state = if self.failed.load(Ordering::Acquire) {
                DeviceStatus::Failed("WebAudio output stream failed".into())
            } else if let Some(failure) = failure {
                DeviceStatus::Failed(failure)
            } else {
                match self.context().map(AudioContext::state) {
                    Some(AudioContextState::Running) => DeviceStatus::Running,
                    Some(AudioContextState::Closed) => {
                        DeviceStatus::Failed("WebAudio context closed".into())
                    }
                    _ => DeviceStatus::Locked,
                }
            };
            self.enabled
                .store(matches!(state, DeviceStatus::Running), Ordering::Release);
            state
        }
        pub(crate) fn unlock(&self) -> Result<(), String> {
            if self.unlocking.get() {
                return Ok(());
            }
            let context = self.context().ok_or("WebAudio context missing")?.clone();
            // This call occurs before spawn_local, in the caller's user-activation stack.
            let promise = context
                .resume()
                .map_err(|e| format!("WebAudio resume: {e:?}"))?;
            *self.failure.borrow_mut() = None;
            self.unlocking.set(true);
            let failure = Rc::downgrade(&self.failure);
            let unlocking = Rc::downgrade(&self.unlocking);
            wasm_bindgen_futures::spawn_local(async move {
                let result = JsFuture::from(promise).await;
                if let Some(unlocking) = unlocking.upgrade() {
                    unlocking.set(false);
                }
                if let Some(failure) = failure.upgrade() {
                    *failure.borrow_mut() = result
                        .err()
                        .map(|e| format!("WebAudio resume rejected: {e:?}"));
                }
            });
            Ok(())
        }
    }
    impl Drop for AudioBackend {
        fn drop(&mut self) {
            self.enabled.store(false, Ordering::Release);
            CONTEXTS.with(|contexts| {
                contexts.borrow_mut().remove(&self.context_key);
            });
            // CPAL's WebAudio Stream owns AudioContext.close() (or schedules
            // it on the main thread with atomics). Closing it here as well
            // makes Stream::drop reject a second close as an unhandled Promise.
            drop(self.stream.take());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mock_device_preserves_warning_classification_and_queue_bounds() {
        assert_eq!(warning_index(ErrorKind::Xrun), Some(0));
        assert_eq!(warning_index(ErrorKind::DeviceChanged), Some(1));
        assert_eq!(warning_index(ErrorKind::RealtimeDenied), Some(2));
        assert_eq!(warning_index(ErrorKind::DeviceNotAvailable), None);
        let mut diagnostics = DeviceDiagnostics::default();
        for _ in 0..65 {
            diagnostics.warning("x".repeat(600));
        }
        let warnings = diagnostics.take();
        assert_eq!(warnings.len(), 65);
        assert_eq!(warnings[0].len(), 512);
        assert!(warnings[64].contains("1 older"));
        assert!(diagnostics.take().is_empty());
    }
}
