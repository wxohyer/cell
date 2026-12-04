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
use eui_winit::{HostFrameStats, UiGpuFrame};

use crate::preset_catalog::{PRESETS, find};

const CAPTURE_AFTER: Duration = Duration::from_millis(1700);
const MEASURE_AFTER: Duration = Duration::from_secs(3);
const MEASURE_FOR: Duration = Duration::from_secs(6);

pub(crate) struct PresetAudit {
    directory: PathBuf,
    log: File,
    next: usize,
    presets: Vec<&'static str>,
    current: Option<&'static str>,
    started: Option<Instant>,
    measured: Option<(Instant, u64)>,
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
        fs::create_dir_all(&directory)?;
        let log = File::create(directory.join("foreground.tsv"))?;
        let mut audit = Self {
            directory,
            log,
            next: 0,
            presets,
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
            "预设\t采样秒数\t呈现帧率\t模拟步频\tP95 毫秒\t截图\t状态"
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
                .is_none_or(|start| start.elapsed() < CAPTURE_AFTER)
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

    pub(crate) fn observe(
        &mut self,
        focused: bool,
        tick: u64,
        stats: HostFrameStats,
        error: Option<&str>,
    ) {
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
        let now = Instant::now();
        let start = *self.started.get_or_insert(now);
        if now - start < MEASURE_AFTER || !self.captured {
            return;
        }
        if let Some((from, first_step)) = self.measured {
            self.intervals.push(stats.frame_interval_ms);
            let span = now - from;
            if span < MEASURE_FOR {
                return;
            }
            self.intervals.sort_unstable_by(f64::total_cmp);
            let seconds = span.as_secs_f64();
            let frames = self.intervals.len();
            let p95 = self.intervals[(frames * 95).div_ceil(100) - 1];
            if let Err(error) = writeln!(
                self.log,
                "{key}\t{seconds:.3}\t{:.3}\t{:.3}\t{p95:.3}\t{key}.png\t成功",
                frames as f64 / seconds,
                tick.saturating_sub(first_step) as f64 / seconds,
            ) {
                eprintln!("写入预设验收记录失败：{error}");
            }
            self.current = None;
        } else {
            self.measured = Some((now, tick));
        }
    }

    pub(crate) fn fail(&mut self, error: &str) {
        if let Some(key) = self.current.take() {
            let error = error.replace(['\t', '\n'], " ");
            let _ = writeln!(self.log, "{key}\t\t\t\t\t\t{error}");
        }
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
