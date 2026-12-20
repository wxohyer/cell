//! One cancellable preparation lane for the model dock. GPU work stays in the viewport.
use asset_preview::model_lighting::{EnvResolution, ModelEnvironment, SKY_PRESET, SkySettings};
use cell_project::task_host::{ProjectTaskDispatch, ProjectTaskHost};
use eui::ExternalImageId;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) enum EnvironmentSource {
    Preset(usize, EnvResolution),
    Sky(SkySettings, EnvResolution),
    #[cfg(not(target_arch = "wasm32"))]
    File(std::path::PathBuf, EnvResolution),
    #[cfg(target_arch = "wasm32")]
    BrowserFile(EnvResolution),
}

pub(super) struct PreparedLight {
    pub index: usize,
    pub resolution: EnvResolution,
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
    presets: [Option<Arc<ModelEnvironment>>; 3],
    // The three original small panoramas remain cached. Keep only one photo at its resolution.
    photo: Option<(usize, EnvResolution, Arc<ModelEnvironment>)>,
    #[cfg(not(target_arch = "wasm32"))]
    last_file: Option<std::path::PathBuf>,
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

    pub fn cached(&self, index: usize, resolution: EnvResolution) -> Option<Arc<ModelEnvironment>> {
        match index {
            3..=5 => self.presets[index - 3].clone(),
            _ => self
                .photo
                .as_ref()
                .filter(|(i, res, _)| *i == index && *res == resolution)
                .map(|(_, _, map)| map.clone()),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn last_file(&self) -> Option<std::path::PathBuf> {
        self.last_file.clone()
    }

    pub fn has_owner(&self) -> bool {
        self.owner.is_some()
    }

    pub fn request(&mut self, owner: ExternalImageId, source: EnvironmentSource) {
        self.cancel();
        self.owner = Some(owner);
        #[cfg(not(target_arch = "wasm32"))]
        if let EnvironmentSource::File(path, _) = &source {
            self.last_file = Some(path.clone());
        }
        // Keep the active slider under pointer capture while rebuilding a sky.
        if !matches!(source, EnvironmentSource::Sky(..)) {
            self.status = "正在准备光照环境…".into();
        }
        self.queued = Some(source);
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
        if let Ok(Some(light)) = &result {
            match light.index {
                3..=5 => self.presets[light.index - 3] = Some(light.environment.clone()),
                10..=12 => {
                    self.photo = Some((light.index, light.resolution, light.environment.clone()))
                }
                _ => {}
            }
        }
        Some(result)
    }
}

async fn prepare(source: EnvironmentSource, flag: Arc<AtomicBool>) -> Reply {
    let cancelled = || flag.load(Ordering::Acquire);
    let (file, resolution) = match source {
        EnvironmentSource::Sky(settings, resolution) => {
            return Ok(Some(PreparedLight {
                index: SKY_PRESET,
                resolution,
                name: None,
                environment: ModelEnvironment::sky_with_resolution(
                    settings,
                    resolution,
                    &cancelled,
                )?,
            }));
        }
        EnvironmentSource::Preset(index @ 3..=5, resolution) => {
            return Ok(Some(PreparedLight {
                index,
                resolution,
                name: None,
                environment: ModelEnvironment::procedural(index, &cancelled)?,
            }));
        }
        EnvironmentSource::Preset(index, resolution) => {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let bytes = cell_content::ContentRegistry::global()
                    .read_environment_hdr(index)
                    .map_err(|error| format!("加载外部 HDR 环境失败: {error}"))?;
                return Ok(Some(PreparedLight {
                    index,
                    resolution,
                    name: None,
                    environment: decode(&bytes, resolution, &cancelled)?,
                }));
            }
            #[cfg(target_arch = "wasm32")]
            {
                let _ = (index, resolution);
                return Err("Web 端 HDR 环境贴图需通过外部静态资源加载".into());
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        EnvironmentSource::File(path, resolution) => (
            crate::image_file_picker::read_model_environment(path)?,
            resolution,
        ),
        #[cfg(target_arch = "wasm32")]
        EnvironmentSource::BrowserFile(resolution) => {
            match crate::image_file_picker::pick_model_environment().await? {
                None => return Ok(None),
                Some(file) => (file, resolution),
            }
        }
    };
    let environment = decode(&file.bytes, resolution, &cancelled)
        .map_err(|error| format!("读取 {} 失败：{error}", file.name))?;
    Ok(Some(PreparedLight {
        index: 6,
        resolution,
        name: Some(file.name),
        environment,
    }))
}

fn decode(
    bytes: &[u8],
    resolution: EnvResolution,
    cancelled: &dyn Fn() -> bool,
) -> Result<Arc<ModelEnvironment>, String> {
    use cell_3d_tools::{ImportControl, ImportLimits, decode_hdr_environment};
    let rgb = decode_hdr_environment(
        bytes,
        &ImportLimits::default(),
        &ImportControl::new(&cancelled),
    )
    .map_err(|error| error.to_string())?;
    let (width, height, pixels) = panorama_pixels(&rgb, 1024, cancelled)?;
    let max_backdrop = resolution.backdrop_max_width() as usize;
    if (rgb.width().max(rgb.height()) as usize) <= max_backdrop {
        ModelEnvironment::prepare_with_backdrop(
            width,
            height,
            pixels,
            (rgb.width(), rgb.height(), rgb.as_raw().as_chunks::<3>().0),
            cancelled,
        )
    } else {
        let (w, h, backdrop) = panorama_pixels(&rgb, max_backdrop, cancelled)?;
        ModelEnvironment::prepare_with_backdrop(width, height, pixels, (w, h, &backdrop), cancelled)
    }
}

/// Average linear radiance directly, including light sources brighter than display white.
fn panorama_pixels(
    rgb: &image::Rgb32FImage,
    max_edge: usize,
    cancelled: &dyn Fn() -> bool,
) -> Result<(u32, u32, Vec<[f32; 3]>), String> {
    if cancelled() {
        return Err("已取消环境准备".into());
    }
    let (width, height) = (rgb.width() as usize, rgb.height() as usize);
    let long = width.max(height);
    let source = rgb.as_raw().as_chunks::<3>().0;
    if long <= max_edge {
        return Ok((width as u32, height as u32, source.to_vec()));
    }
    let scaled = |dim: usize| ((dim * max_edge + long / 2) / long).max(1);
    let (w, h) = (scaled(width), scaled(height));
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        if cancelled() {
            return Err("已取消环境准备".into());
        }
        // Integer subpixel bounds avoid dropping fractional overlaps when
        // the source width/height isn't divisible by the preview resolution.
        // A latitude strip covers cos(top) - cos(bottom) on the unit sphere.
        let (top, bottom) = (y * height, (y + 1) * height);
        let latitude = |v: usize| (std::f64::consts::PI * v as f64 / (height * h) as f64).cos();
        let strip = latitude(top) - latitude(bottom);
        for x in 0..w {
            let (left, right) = (x * width, (x + 1) * width);
            let mut sum = [0_f64; 3];
            for row in top / h..bottom.div_ceil(h) {
                let dy = latitude(top.max(row * h)) - latitude(bottom.min((row + 1) * h));
                for col in left / w..right.div_ceil(w) {
                    let dx = right.min((col + 1) * w) - left.max(col * w);
                    let color = source[row * width + col];
                    for c in 0..3 {
                        sum[c] += f64::from(color[c]) * dx as f64 * dy;
                    }
                }
            }
            pixels.push(sum.map(|v| (v / (width as f64 * strip)) as f32));
        }
    }
    Ok((w as u32, h as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    fn loader_with_completion_signal() -> (EnvironmentLoader, impl Fn()) {
        let loader = EnvironmentLoader::default();
        let (tx, rx) = std::sync::mpsc::channel();
        loader.set_waker(Arc::new(move || tx.send(()).unwrap()));
        (loader, move || {
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .expect("environment preparation timed out")
        })
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn rapid_sky_updates_deliver_only_the_latest_settings() {
        use asset_preview::model_lighting::SkyField;

        let (mut loader, wait) = loader_with_completion_signal();
        let owner = ExternalImageId::new();
        let mut settings = SkySettings::default();
        for elevation in [10., 35., 60.] {
            assert!(settings.set(SkyField::Elevation, elevation));
            loader.request(owner, EnvironmentSource::Sky(settings, EnvResolution::K1));
            assert!(loader.status.is_empty());
        }
        wait();
        assert!(loader.poll().is_none());
        wait();
        let Some(Ok(Some(light))) = loader.poll() else {
            panic!("expected the latest sky");
        };
        assert_eq!(light.index, SKY_PRESET);
        let expected = ModelEnvironment::sky(settings, &|| false).unwrap();
        assert_eq!(light.environment, expected);
        assert!(!loader.tasks.is_pending());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn switching_models_discards_ready_and_queued_environments() {
        let (mut loader, wait) = loader_with_completion_signal();
        let owner = ExternalImageId::new();
        loader.request(owner, EnvironmentSource::Preset(3, EnvResolution::K1));
        wait();
        loader.request(
            owner,
            EnvironmentSource::Sky(SkySettings::default(), EnvResolution::K1),
        );
        loader.set_active_model(Some(ExternalImageId::new()));
        assert!(loader.poll().is_none());
        assert!(loader.cached(3, EnvResolution::K1).is_none());
        assert!(!loader.has_owner());
        assert!(!loader.tasks.is_pending());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn built_in_photos_are_distinct_linear_hdr_maps() {
        let mut digests = std::collections::HashSet::new();
        for index in 10..=12 {
            let light = pollster::block_on(prepare(
                EnvironmentSource::Preset(index, EnvResolution::K1),
                Arc::new(AtomicBool::new(false)),
            ))
            .unwrap()
            .unwrap();
            let env = light.environment;
            assert_eq!(light.index, index);
            assert_eq!((env.width(), env.height()), (1024, 512));
            assert!(env.pixels().iter().flatten().any(|v| *v > 4.));
            assert!(digests.insert(env.prepared().digest()));
        }
    }

    #[test]
    fn visible_panorama_keeps_detail_without_changing_lighting_input() {
        let mut rgb = image::Rgb32FImage::new(1536, 2);
        rgb.put_pixel(1, 0, image::Rgb([12., 6., 3.]));
        let (w, h, lighting) = panorama_pixels(&rgb, 1024, &|| false).unwrap();
        let map = ModelEnvironment::prepare_with_backdrop(
            w,
            h,
            lighting.clone(),
            (1536, 2, rgb.as_raw().as_chunks::<3>().0),
            &|| false,
        )
        .unwrap();
        assert_eq!(map.prepared().backdrop_size(), Some((1536, 2)));
        assert_eq!(map.pixels(), lighting);
        assert_eq!(
            map.prepared().packed_bytes()
                - ModelEnvironment::prepare(w, h, lighting, &|| false)
                    .unwrap()
                    .prepared()
                    .packed_bytes(),
            1536 * 2 * 8
        );
    }

    #[test]
    fn panorama_reduction_conserves_fractional_emitters_and_polar_energy() {
        let mut rgb = image::Rgb32FImage::new(1536, 1);
        rgb.put_pixel(1, 0, image::Rgb([96., 48., 12.]));
        let (_, _, pixels) = panorama_pixels(&rgb, 1024, &|| false).unwrap();
        assert_eq!(pixels[0], [32., 16., 4.]);
        assert_eq!(pixels[1], pixels[0]);

        let mut rgb = image::Rgb32FImage::new(2048, 4);
        for x in 0..2048 {
            rgb.put_pixel(x, 0, image::Rgb([100., 0., 0.]));
        }
        let (_, h, pixels) = panorama_pixels(&rgb, 1024, &|| false).unwrap();
        assert_eq!(h, 2);
        let expected = 100. * (1. - std::f32::consts::FRAC_1_SQRT_2);
        assert!((pixels[0][0] - expected).abs() < 1e-5);
        assert_eq!(pixels[1024], [0.; 3]);
    }

    #[test]
    fn panorama_reduction_preserves_bright_emitters_and_edge_texels() {
        let mut rgb = image::Rgb32FImage::new(2048, 2);
        rgb.put_pixel(2047, 1, image::Rgb([48., 16., 4.]));
        let (w, h, pixels) = panorama_pixels(&rgb, 1024, &|| false).unwrap();
        assert_eq!((w, h), (1024, 1));
        assert_eq!(pixels[1022], [0.; 3]);
        assert_eq!(pixels[1023], [12., 4., 1.]);
    }
}
