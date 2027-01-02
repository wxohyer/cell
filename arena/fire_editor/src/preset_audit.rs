//! 桌面预设验收：截取原生视口，并单独统计预热后的前台呈现间隔。

use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use eui::ExternalImageId;
use eui_winit::UiGpuFrame;

use crate::preset_catalog::{PRESETS, find};

const CAPTURE_AFTER: Duration = Duration::from_millis(1700);
const MEASURE_AFTER: Duration = Duration::from_secs(3);
const MEASURE_FOR: Duration = Duration::from_secs(6);
const MAX_STEP_GAP: Duration = Duration::from_millis(250);

struct Measurement {
    start: Instant,
    first_step: u64,
    last_present: Instant,
    last_step_at: Instant,
    last_step: u64,
    longest_gap: Duration,
    step_regressed: bool,
}

impl Measurement {
    fn new(now: Instant, tick: u64) -> Self {
        Self {
            start: now,
            first_step: tick,
            last_present: now,
            last_step_at: now,
            last_step: tick,
            longest_gap: Duration::ZERO,
            step_regressed: false,
        }
    }

    fn presented(&mut self, now: Instant, tick: u64) -> Duration {
        let interval = now - self.last_present;
        self.last_present = now;
        self.longest_gap = self.longest_gap.max(now - self.last_step_at);
        self.step_regressed |= tick < self.last_step;
        if tick != self.last_step {
            self.last_step = tick;
            self.last_step_at = now;
        }
        interval
    }

    fn status(&self) -> &'static str {
        if self.step_regressed {
            "采样期间模拟步数回退"
        } else if self.last_step == self.first_step {
            "模拟步数未增加"
        } else if self.longest_gap > MAX_STEP_GAP {
            "模拟步数长时间未增加"
        } else {
            "成功"
        }
    }
}

pub(crate) struct PresetAudit {
    directory: PathBuf,
    log: File,
    next: usize,
    presets: Vec<&'static str>,
    capture_after: Duration,
    current: Option<&'static str>,
    started: Option<Instant>,
    measured: Option<Measurement>,
    intervals: Vec<f64>,
    capture: Option<Capture>,
    captured: bool,
    finished: bool,
}

impl PresetAudit {
    pub(crate) fn from_env() -> Result<Option<Self>> {
        let Some(directory) = std::env::var_os("CELL_FIRE_EDITOR_AUDIT") else {
            return Ok(None);
        };
        let directory = PathBuf::from(directory);
        ensure!(directory.is_absolute(), "预设验收目录须为绝对路径");
        let presets = match std::env::var("CELL_FIRE_EDITOR_AUDIT_PRESETS") {
            Ok(value) => value
                .split(',')
                .map(|key| {
                    find(key.trim())
                        .map(|preset| preset.key)
                        .with_context(|| format!("未知的验收预设：{key}"))
                })
                .collect::<Result<Vec<_>>>()?,
            Err(std::env::VarError::NotPresent) => {
                PRESETS.iter().map(|preset| preset.key).collect()
            }
            Err(error) => return Err(error).context("读取验收预设"),
        };
        let capture_after = match std::env::var("CELL_FIRE_EDITOR_AUDIT_CAPTURE_MS") {
            Ok(value) => Duration::from_millis(
                value
                    .trim()
                    .parse::<u64>()
                    .with_context(|| format!("无效的验收截屏延迟：{value}"))?,
            ),
            Err(std::env::VarError::NotPresent) => CAPTURE_AFTER,
            Err(error) => return Err(error).context("读取验收截屏延迟"),
        };
        fs::create_dir_all(&directory)?;
        let log = File::create(directory.join("foreground.tsv"))?;
        let mut audit = Self {
            directory,
            log,
            next: 0,
            presets,
            capture_after,
            current: None,
            started: None,
            measured: None,
            intervals: Vec::new(),
            capture: None,
            captured: false,
            finished: false,
        };
        writeln!(
            audit.log,
            "预设\t采样秒数\t呈现帧率\t模拟步频\tP95 毫秒\t截图\t状态\t起始步\t结束步\t最长步间隔毫秒"
        )?;
        Ok(Some(audit))
    }

    pub(crate) fn next_preset(&mut self) -> Option<&'static str> {
        if self.current.is_some() || self.finished {
            return None;
        }
        let Some(&preset) = self.presets.get(self.next) else {
            self.finished = true;
            let _ = fs::write(self.directory.join("complete"), "");
            return None;
        };
        self.next += 1;
        self.current = Some(preset);
        self.started = None;
        self.measured = None;
        self.intervals.clear();
        self.capture = None;
        self.captured = false;
        cell_fire::gpu_timing::report(&format!("PRESET {preset}"));
        self.current
    }

    pub(crate) fn lose_focus(&mut self) {
        self.started = None;
        self.measured = None;
        self.intervals.clear();
    }

    pub(crate) fn encode(&mut self, frame: &mut UiGpuFrame<'_>, id: ExternalImageId) {
        if self.current.is_none()
            || self.capture.is_some()
            || self.captured
            || self
                .started
                .is_none_or(|start| start.elapsed() < self.capture_after)
        {
            return;
        }
        let Some(target) = frame.images.get(id) else {
            return;
        };
        let texture = target.texture();
        let size = texture.size();
        let stride = (size.width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = frame
            .context
            .device()
            .create_buffer(&wgpu::BufferDescriptor {
                label: Some("预设验收像素回读"),
                size: u64::from(stride) * u64::from(size.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
        frame.encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: Some(size.height),
                },
            },
            size,
        );
        self.capture = Some(Capture {
            buffer,
            width: size.width,
            height: size.height,
            stride,
            complete: None,
        });
    }

    pub(crate) fn observe(&mut self, focused: bool, tick: u64, playing: bool, error: Option<&str>) {
        let Some(key) = self.current else {
            return;
        };
        if let Some(error) = error {
            self.fail(error);
            return;
        }
        if let Some(capture) = &mut self.capture {
            if let Some(result) = capture.finish(&self.directory.join(format!("{key}.png"))) {
                self.capture = None;
                match result {
                    Ok(()) => self.captured = true,
                    Err(error) => {
                        self.fail(&error.to_string());
                        return;
                    }
                }
            }
        }
        if !focused {
            return;
        }
        if !playing {
            self.fail("验收期间播放暂停");
            return;
        }
        let now = Instant::now();
        let start = *self.started.get_or_insert(now);
        if now - start < MEASURE_AFTER || !self.captured {
            return;
        }
        if let Some(sample) = &mut self.measured {
            // 宿主可能在呈现之间处理额外的输入批次。用呈现回执间隔计算 P95。
            self.intervals
                .push(sample.presented(now, tick).as_secs_f64() * 1_000.0);
            let span = now - sample.start;
            if span < MEASURE_FOR {
                return;
            }
            self.intervals.sort_unstable_by(f64::total_cmp);
            let seconds = span.as_secs_f64();
            let frames = self.intervals.len();
            let p95 = self.intervals[(frames * 95).div_ceil(100) - 1];
            let status = sample.status();
            if let Err(error) = writeln!(
                self.log,
                "{key}\t{seconds:.3}\t{:.3}\t{:.3}\t{p95:.3}\t{key}.png\t{status}\t{}\t{tick}\t{:.3}",
                frames as f64 / seconds,
                tick.saturating_sub(sample.first_step) as f64 / seconds,
                sample.first_step,
                sample.longest_gap.as_secs_f64() * 1_000.0,
            ) {
                eprintln!("写入预设验收记录失败：{error}");
            }
            let _ = self.log.flush();
            self.current = None;
        } else {
            self.measured = Some(Measurement::new(now, tick));
        }
    }

    pub(crate) fn fail(&mut self, error: &str) {
        if let Some(key) = self.current.take() {
            let error = error.replace(['\t', '\n'], " ");
            let _ = writeln!(self.log, "{key}\t\t\t\t\t\t{error}");
            let _ = self.log.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_presentation_does_not_hide_stalled_simulation() {
        let start = Instant::now();
        let frame = Duration::from_millis(16);
        let mut sample = Measurement::new(start, 180);
        for index in 1..=20 {
            assert_eq!(sample.presented(start + frame * index, 180), frame);
        }
        assert_eq!(sample.status(), "模拟步数未增加");
        sample.presented(start + frame * 21, 181);
        assert_eq!(sample.status(), "模拟步数长时间未增加");
        sample.presented(start + frame * 22, 1);
        assert_eq!(sample.status(), "采样期间模拟步数回退");
    }
}

struct Capture {
    buffer: wgpu::Buffer,
    width: u32,
    height: u32,
    stride: u32,
    complete: Option<Receiver<bool>>,
}

impl Capture {
    /// 编码提交后再映射缓冲区，停止等待时仍允许窗口持续呈现。
    fn finish(&mut self, path: &std::path::Path) -> Option<Result<()>> {
        let Some(complete) = &self.complete else {
            let (send, receive) = mpsc::channel();
            self.buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = send.send(result.is_ok());
                });
            self.complete = Some(receive);
            return None;
        };
        match complete.try_recv() {
            Ok(true) => {
                let bytes = match self.buffer.slice(..).get_mapped_range() {
                    Ok(bytes) => bytes,
                    Err(error) => return Some(Err(error.into())),
                };
                let pixels: Vec<u8> = bytes
                    .chunks_exact(self.stride as usize)
                    .flat_map(|row| row[..self.width as usize * 4].iter().copied())
                    .collect();
                drop(bytes);
                self.buffer.unmap();
                Some(
                    image::save_buffer(
                        path,
                        &pixels,
                        self.width,
                        self.height,
                        image::ColorType::Rgba8,
                    )
                    .context("保存原生视口截图"),
                )
            }
            Ok(false) | Err(mpsc::TryRecvError::Disconnected) => {
                Some(Err(anyhow::anyhow!("原生视口回读失败")))
            }
            Err(mpsc::TryRecvError::Empty) => None,
        }
    }
}
