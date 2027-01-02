//! 试炼的低频 GPU 时间戳。仅在显式指定性能日志时采样。

use std::cell::Cell;

pub fn requested() -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    return std::env::var_os("CELL_FIRE_LAB_PROFILE").is_some();
    #[cfg(target_arch = "wasm32")]
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub fn report(message: &str) {
    enqueue("CELL_FIRE_LAB_PROFILE", message.to_owned());
}

#[cfg(not(target_arch = "wasm32"))]
pub fn frames(message: impl FnOnce() -> String) {
    if std::env::var_os("CELL_FIRE_LAB_METRICS").is_some() {
        enqueue("CELL_FIRE_LAB_METRICS", message());
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn enqueue(target: &'static str, line: String) {
    use std::{
        collections::HashMap,
        fs::{File, OpenOptions},
        io::Write,
        sync::{OnceLock, mpsc},
    };

    type Message = (&'static str, String);
    static WRITER: OnceLock<Option<mpsc::SyncSender<Message>>> = OnceLock::new();
    // 磁盘写入在后台完成，即使系统询问文件权限也不会阻塞呈现线程。
    if let Some(sender) = WRITER.get_or_init(|| {
        let (sender, receiver) = mpsc::sync_channel::<Message>(256);
        std::thread::Builder::new()
            .name("火焰试炼日志".into())
            .spawn(move || {
                let mut files = HashMap::<&str, File>::new();
                for (target, line) in receiver {
                    if !files.contains_key(target)
                        && let Some(path) = std::env::var_os(target)
                    {
                        if path == "1" {
                            eprintln!("{line}");
                            continue;
                        }
                        if let Ok(file) = OpenOptions::new().create(true).append(true).open(path) {
                            files.insert(target, file);
                        }
                    }
                    if let Some(file) = files.get_mut(target) {
                        let _ = writeln!(file, "{line}");
                    }
                }
            })
            .ok()
            .map(|_| sender)
    }) {
        let _ = sender.try_send((target, line));
    }
}

pub fn interval() -> u64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static EVERY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
        *EVERY.get_or_init(|| {
            std::env::var("CELL_FIRE_LAB_PROFILE_EVERY")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
                .filter(|&n| n >= 1)
                .unwrap_or(60)
        })
    }
    #[cfg(target_arch = "wasm32")]
    60
}

pub struct GpuTiming {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    pending: Option<(std::sync::mpsc::Receiver<bool>, u64, u32)>,
    frame: u64,
    sample: bool,
    written: Cell<u32>,
    labels: &'static [&'static str],
    ns_per_tick: f64,
}

impl GpuTiming {
    pub const FEATURES: wgpu::Features = wgpu::Features::TIMESTAMP_QUERY;

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        labels: &'static [&'static str],
    ) -> Option<Self> {
        if !requested()
            || !device.features().contains(Self::FEATURES)
            || !(1..32).contains(&labels.len())
        {
            return None;
        }
        let count = labels.len() as u32 * 2;
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("火焰试炼 GPU 时间戳"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: 8 * u64::from(count),
                usage,
                mapped_at_creation: false,
            })
        };
        let u = wgpu::BufferUsages::COPY_SRC;
        let resolve = buffer("火焰试炼时间戳解析", u | wgpu::BufferUsages::QUERY_RESOLVE);
        let readback = buffer(
            "火焰试炼时间戳回读",
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        Some(Self {
            queries,
            resolve,
            readback,
            pending: None,
            frame: 0,
            sample: false,
            written: Cell::new(0),
            labels,
            ns_per_tick: f64::from(queue.get_timestamp_period()),
        })
    }

    pub fn begin(&mut self) {
        self.frame += 1;
        self.collect();
        self.sample = self.frame.is_multiple_of(interval()) && self.pending.is_none();
        self.written.set(0);
    }

    fn indices(&self, index: u32) -> Option<(u32, u32)> {
        (self.sample && (index as usize) < self.labels.len()).then(|| {
            self.written.set(self.written.get() | (1 << index));
            (index * 2, index * 2 + 1)
        })
    }

    pub fn compute(&self, index: u32) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let (start, end) = self.indices(index)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(start),
            end_of_pass_write_index: Some(end),
        })
    }

    pub fn render(&self, index: u32) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let (start, end) = self.indices(index)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(start),
            end_of_pass_write_index: Some(end),
        })
    }

    pub fn finish(&mut self, encoder: &mut wgpu::CommandEncoder) {
        self.sample &= self.written.get() != 0;
        if self.sample {
            let end = self.labels.len() as u32 * 2;
            encoder.resolve_query_set(&self.queries, 0..end, &self.resolve, 0);
            encoder.copy_buffer_to_buffer(
                &self.resolve,
                0,
                &self.readback,
                0,
                self.readback.size(),
            );
        }
    }

    pub fn submitted(&mut self) {
        if self.sample {
            let (sender, receiver) = std::sync::mpsc::channel();
            self.readback
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = sender.send(result.is_ok());
                });
            self.pending = Some((receiver, self.frame, self.written.get()));
            self.sample = false;
        }
    }

    fn collect(&mut self) {
        let Some((receiver, sample_frame, written_mask)) = &self.pending else {
            return;
        };
        let (sample_frame, written_mask) = (*sample_frame, *written_mask);
        let ready = match receiver.try_recv() {
            Ok(ready) => ready,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => false,
        };
        self.pending = None;
        if ready {
            if let Ok(bytes) = self.readback.slice(..).get_mapped_range() {
                #[cfg(not(target_arch = "wasm32"))]
                {
                    use std::fmt::Write;
                    let mut row = format!("GPU {sample_frame}");
                    for (index, (pair, label)) in bytemuck::cast_slice::<u8, u64>(&bytes)
                        .chunks_exact(2)
                        .zip(self.labels)
                        .enumerate()
                    {
                        if (written_mask & (1 << index)) != 0 {
                            let ms =
                                pair[1].saturating_sub(pair[0]) as f64 * self.ns_per_tick / 1e6;
                            let _ = write!(row, " · {label} {ms:.3} ms");
                        } else {
                            let _ = write!(row, " · {label} skip");
                        }
                    }
                    report(&row);
                }
                #[cfg(target_arch = "wasm32")]
                let _ = (&bytes, self.ns_per_tick, sample_frame, written_mask);
            }
            self.readback.unmap();
        }
    }
}
