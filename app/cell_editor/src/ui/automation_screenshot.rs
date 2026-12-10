//! Host-side state for one-shot GPU framebuffer screenshot capture via MCP/automation.
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use crate::automation::{BridgeError, Reply, ScreenshotRequest, screenshot_protocol};

struct PendingScreenshot {
    sequence: u64,
    request: ScreenshotRequest,
    submitted_to_gpu: bool,
    tx: Option<Sender<Result<eui_winit::HostScreenshotPixels, String>>>,
    rx: Receiver<Result<eui_winit::HostScreenshotPixels, String>>,
    started_at: Instant,
}

#[derive(Default)]
pub(super) struct AutomationScreenshotState {
    next_sequence: u64,
    pending: Option<PendingScreenshot>,
}

impl AutomationScreenshotState {
    pub(super) fn start(&mut self, request: ScreenshotRequest) -> Reply {
        if let Some(existing) = &self.pending {
            if existing.started_at.elapsed() < Duration::from_secs(10) {
                return Err(BridgeError::new(
                    "busy",
                    "another screenshot capture is already in progress",
                ));
            }
            self.pending = None;
        }
        self.next_sequence = self.next_sequence.saturating_add(1).max(1);
        let sequence = self.next_sequence;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(PendingScreenshot {
            sequence,
            request,
            submitted_to_gpu: false,
            tx: Some(tx),
            rx,
            started_at: Instant::now(),
        });
        Ok(serde_json::json!({
            "screenshot_pending": true,
            "sequence": sequence,
        }))
    }

    pub(super) fn needs_frame(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| !p.submitted_to_gpu)
    }

    pub(super) fn take_host_request(
        &mut self,
        wake: Option<eui_winit::HostWaker>,
    ) -> Option<eui_winit::HostScreenshotRequest> {
        let pending = self.pending.as_mut()?;
        let tx = pending.tx.take()?;
        pending.submitted_to_gpu = true;
        Some(eui_winit::HostScreenshotRequest {
            on_complete: Box::new(move |result| {
                let _ = tx.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            }),
        })
    }

    pub(super) fn poll(&mut self, sequence: u64) -> Reply {
        let Some(pending) = &self.pending else {
            return Err(BridgeError::new(
                "unknown",
                "screenshot sequence not found or already completed",
            ));
        };
        if pending.sequence != sequence {
            return Err(BridgeError::new(
                "unknown",
                "screenshot sequence does not match active capture",
            ));
        }
        match pending.rx.try_recv() {
            Ok(Ok(pixels)) => {
                let pending = self.pending.take().unwrap();
                let encoded = screenshot_protocol::encode_screenshot_png(
                    pixels.rgba8,
                    pixels.width,
                    pixels.height,
                    pixels.scale_factor,
                    &pending.request,
                )?;
                Ok(encoded.into_json())
            }
            Ok(Err(error)) => {
                self.pending = None;
                Err(BridgeError::new("screenshot_failed", error))
            }
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                Err(BridgeError::new(
                    "screenshot_failed",
                    "GPU screenshot capture was dropped before completion",
                ))
            }
            Err(TryRecvError::Empty) => {
                if pending.started_at.elapsed() > Duration::from_secs(10) {
                    self.pending = None;
                    Err(BridgeError::new(
                        "timeout",
                        "GPU screenshot capture timed out waiting for render frame",
                    ))
                } else {
                    Ok(serde_json::json!({
                        "screenshot_pending": true,
                        "sequence": sequence,
                    }))
                }
            }
        }
    }
}
