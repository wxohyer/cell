//! One cancellable preparation lane for the model dock. GPU work stays in the viewport.
use asset_preview::model_lighting::ModelEnvironment;
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use eui::ExternalImageId;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) enum EnvironmentSource {
    Procedural(usize),
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf),
    #[cfg(target_arch = "wasm32")]
    BrowserFile,
}

pub(super) struct PreparedLight {
    pub index: usize,
    pub name: Option<String>,
    pub environment: Arc<ModelEnvironment>,
}

type Reply = Result<Option<PreparedLight>, String>;

#[derive(Default)]
pub(super) struct EnvironmentLoader {
    tasks: ProjectTaskHost<Reply>,
    owner: Option<ExternalImageId>,
    queued: Option<EnvironmentSource>,
    cancellation: Option<Arc<AtomicBool>>,
    pub presets: [Option<Arc<ModelEnvironment>>; 3],
    pub status: String,
}

impl EnvironmentLoader {
    pub fn set_waker(&self, wake: eui_winit::HostWaker) {
        self.tasks.set_completion_waker(Some(wake));
    }
    pub fn cancel(&mut self) {
        if let Some(flag) = &self.cancellation {
            flag.store(true, Ordering::Release);
        }
        self.queued = None;
        self.owner = None;
        self.status.clear();
    }

    pub fn set_active_model(&mut self, image: Option<ExternalImageId>) {
        if self.owner.is_some() && self.owner != image {
            self.cancel();
        }
    }

    pub fn request(&mut self, owner: ExternalImageId, source: EnvironmentSource) {
        self.cancel();
        self.owner = Some(owner);
        self.queued = Some(source);
        self.status = "正在准备光照环境…".into();
        self.start_queued();
    }

    fn start_queued(&mut self) {
        if self.tasks.is_pending() {
            return;
        }
        let Some(source) = self.queued.take() else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancellation = Some(cancel.clone());
        match self.tasks.dispatch(move || prepare(source, cancel)) {
            Ok(ProjectTaskDispatch::Pending) => {}
            _ => {
                self.cancellation = None;
                self.status = "无法启动光照环境准备任务".into();
            }
        }
    }

    pub fn poll(&mut self) -> Option<Reply> {
        let result = self.tasks.poll()?;
        let cancelled = self
            .cancellation
            .take()
            .is_none_or(|flag| flag.load(Ordering::Acquire));
        if cancelled {
            self.start_queued();
            return None;
        }
        let result = result
            .map_err(|error| error.to_string())
            .and_then(|value| value);
        self.status = match &result {
            Err(_) => "环境加载失败，已保留当前光照".into(),
            Ok(_) => String::new(),
        };
        if let Ok(Some(light)) = &result
            && (3..=5).contains(&light.index)
        {
            self.presets[light.index - 3] = Some(light.environment.clone());
        }
        Some(result)
    }
}

async fn prepare(source: EnvironmentSource, flag: Arc<AtomicBool>) -> Reply {
    let cancelled = || flag.load(Ordering::Acquire);
    let file = match source {
        EnvironmentSource::Procedural(index) => {
            return Ok(Some(PreparedLight {
                index,
                name: None,
                environment: ModelEnvironment::procedural(index, &cancelled)?,
            }));
        }
        #[cfg(not(target_arch = "wasm32"))]
        EnvironmentSource::File(path) => crate::image_file_picker::read_model_environment(path)?,
        #[cfg(target_arch = "wasm32")]
        EnvironmentSource::BrowserFile => {
            match crate::image_file_picker::pick_model_environment().await? {
                None => return Ok(None),
                Some(file) => file,
            }
        }
    };
    use cell_3d_tools::{ImportControl, ImportLimits, decode_hdr_environment};
    let rgb = decode_hdr_environment(
        &file.bytes,
        &ImportLimits::default(),
        &ImportControl::new(&cancelled),
    )
    .map_err(|error| format!("读取 {} 失败：{error}", file.name))?;
    drop(file.bytes);
    let (width, height, pixels) = preview_pixels(rgb, &cancelled)?;
    let environment = ModelEnvironment::prepare(width, height, pixels, &cancelled)?;
    Ok(Some(PreparedLight {
        index: 6,
        name: Some(file.name),
        environment,
    }))
}

/// Average linear radiance directly, including light sources brighter than display white.
fn preview_pixels(
    rgb: image::Rgb32FImage,
    cancelled: &dyn Fn() -> bool,
) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    const MAX_EDGE: usize = 1024;
    let (width, height) = (rgb.width() as usize, rgb.height() as usize);
    let long = width.max(height);
    let source = rgb.as_raw().as_chunks::<3>().0;
    if long <= MAX_EDGE {
        return Ok((width as u32, height as u32, source.to_vec()));
    }
    let scaled = |dim: usize| ((dim * MAX_EDGE + long / 2) / long).max(1);
    let (w, h) = (scaled(width), scaled(height));
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        if cancelled() {
            return Err("已取消环境准备".into());
        }
        let (top, bottom) = (y * height / h, (y + 1) * height / h);
        for x in 0..w {
            let (left, right) = (x * width / w, (x + 1) * width / w);
            let mut sum = [0_f64; 3];
            for row in top..bottom {
                for color in &source[row * width + left..row * width + right] {
                    for c in 0..3 {
                        sum[c] += f64::from(color[c]);
                    }
                }
            }
            let count = ((bottom - top) * (right - left)) as f64;
            pixels.push(sum.map(|v| (v / count) as f32));
        }
    }
    Ok((w as u32, h as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panorama_reduction_preserves_bright_emitters_and_edge_texels() {
        let mut rgb = image::Rgb32FImage::new(2048, 2);
        rgb.put_pixel(2047, 1, image::Rgb([48., 16., 4.]));
        let (w, h, pixels) = preview_pixels(rgb, &|| false).unwrap();
        assert_eq!((w, h), (1024, 1));
        assert_eq!(pixels[1022], [0.; 3]);
        assert_eq!(pixels[1023], [12., 4., 1.]);
    }
}
