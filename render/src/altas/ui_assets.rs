use std::path::{Component, Path, PathBuf};

use anyhow::{Context, anyhow};
use image::RgbaImage;

use super::atlas::{RectAllocator, TextureAtlas};
use super::gradient::{self, GradientImage};
use super::sdf::{self, SdfImage};

const OUTPUT_DIR: &str = "assets/ui";
const ATLAS_FILENAME: &str = "ui_atlas.png";
const PAGE_SIZE: (u32, u32) = (1024, 1024);

#[allow(dead_code)]
pub struct UiAtlasResult {
    pub atlas_path: PathBuf,
    pub asset_count: usize,
    pub used_gpu: bool,
}

struct UiAsset {
    name: String,
    image: RgbaImage,
}

impl UiAsset {
    fn from_gradient(gradient: GradientImage) -> Self {
        Self {
            name: gradient.name,
            image: gradient.image,
        }
    }

    fn from_sdf(image: SdfImage) -> Self {
        Self {
            name: image.name,
            image: image.image,
        }
    }
}

pub async fn generate_ui_assets() -> anyhow::Result<UiAtlasResult> {
    let output_dir = resolve_output_dir(OUTPUT_DIR)?;
    generate_ui_assets_into(&output_dir).await
}

pub async fn generate_ui_assets_into(output_dir: &Path) -> anyhow::Result<UiAtlasResult> {
    std::fs::create_dir_all(output_dir).context("failed to create ui assets directory")?;

    let mut assets: Vec<UiAsset> = Vec::new();
    assets.extend(
        gradient::generate_ui_gradient_images()
            .into_iter()
            .map(UiAsset::from_gradient),
    );
    assets.extend(
        sdf::generate_ui_sdf_images()
            .into_iter()
            .map(UiAsset::from_sdf),
    );

    for asset in &assets {
        let path = output_dir.join(format!("{}.png", asset.name));
        asset
            .image
            .save(&path)
            .with_context(|| format!("failed to save {}", path.display()))?;
    }

    let atlas_path = output_dir.join(ATLAS_FILENAME);

    match request_device().await? {
        Some((device, queue)) => {
            let mut atlas = TextureAtlas::new(
                &device,
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC,
                PAGE_SIZE,
                1,
            )?;

            for asset in &assets {
                atlas.insert_rgba8(
                    &device,
                    &queue,
                    &asset.name,
                    asset.image.width(),
                    asset.image.height(),
                    asset.image.as_raw(),
                )?;
            }

            atlas.save_page_png(&device, &queue, 0, &atlas_path)?;
            Ok(UiAtlasResult {
                atlas_path,
                asset_count: assets.len(),
                used_gpu: true,
            })
        }
        None => {
            build_cpu_atlas(&assets, &atlas_path)?;
            Ok(UiAtlasResult {
                atlas_path,
                asset_count: assets.len(),
                used_gpu: false,
            })
        }
    }
}

async fn request_device() -> anyhow::Result<Option<(wgpu::Device, wgpu::Queue)>> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });

    let request_variants = [
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
        wgpu::RequestAdapterOptions {
            apply_limit_buckets: false,
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: None,
        },
    ];

    let mut last_error: Option<wgpu::RequestDeviceError> = None;

    for options in request_variants {
        if let Ok(adapter) = instance.request_adapter(&options).await {
            match adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("ui-atlas-device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults(),
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    trace: wgpu::Trace::Off,
                })
                .await
            {
                Ok((device, queue)) => return Ok(Some((device, queue))),
                Err(err) => last_error = Some(err),
            }
        }
    }

    if let Some(err) = last_error {
        log::warn!("request_device failed: {err:?}; falling back to CPU atlas");
    }

    Ok(None)
}

fn build_cpu_atlas(assets: &[UiAsset], atlas_path: &Path) -> anyhow::Result<()> {
    let mut allocator = RectAllocator::new(PAGE_SIZE.0, PAGE_SIZE.1)?;
    let mut atlas_image =
        RgbaImage::from_pixel(PAGE_SIZE.0, PAGE_SIZE.1, image::Rgba([0, 0, 0, 0]));

    for asset in assets {
        let rect = allocator
            .allocate(asset.image.width(), asset.image.height())
            .ok_or_else(|| anyhow!("atlas page too small for {}", asset.name))?;
        let (ox, oy) = rect.origin();
        for (x, y, pixel) in asset.image.enumerate_pixels() {
            atlas_image.put_pixel(ox + x, oy + y, *pixel);
        }
    }

    atlas_image
        .save(atlas_path)
        .with_context(|| format!("failed to save atlas to {}", atlas_path.display()))?;

    Ok(())
}

fn resolve_output_dir(raw: &str) -> anyhow::Result<PathBuf> {
    let base_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target_path = Path::new(raw);
    if target_path.is_absolute() {
        let mut normalized = PathBuf::new();
        for component in target_path.components() {
            match component {
                Component::RootDir | Component::Prefix(_) => continue,
                Component::CurDir | Component::ParentDir => continue,
                Component::Normal(seg) => normalized.push(seg),
            }
        }
        return Ok(base_dir.join(normalized));
    }

    Ok(base_dir.join(target_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_atlas_builder_places_assets() {
        let gradient = GradientImage {
            name: "test_grad".into(),
            image: image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 0, 0, 255])),
        };
        let sdf = SdfImage {
            name: "test_sdf".into(),
            image: image::RgbaImage::from_pixel(32, 8, image::Rgba([0, 255, 0, 255])),
        };
        let assets = vec![UiAsset::from_gradient(gradient), UiAsset::from_sdf(sdf)];
        let tmp_dir = std::env::temp_dir().join("ui_atlas_test");
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let atlas_path = tmp_dir.join("atlas.png");
        build_cpu_atlas(&assets, &atlas_path).unwrap();
        assert!(atlas_path.exists());
        std::fs::remove_dir_all(&tmp_dir).ok();
    }
}
