//! GPU ownership for the visible model dock. Only the selected slot retains images.
use super::{Binding, ControlMaterial, MATERIAL_MAP_COUNT, ModelControlsPanel};
use crate::{material_preview::MaterialPreview, model_document::ModelDocument};
use cell_3d::{asset::TextureChannels, projection::ResourceVersion};
use eui::{ExternalImageId, UiScene};
use eui_winit::{FrameDemand, UiGpuFrame};
use scene_editor::AssetResourceSnapshot;
use std::sync::Arc;

pub(super) struct MaterialImages {
    pub sphere: ExternalImageId,
    pub maps: [ExternalImageId; MATERIAL_MAP_COUNT],
    preview: MaterialPreview,
    source: Option<(Arc<AssetResourceSnapshot>, Option<ResourceVersion>)>,
    map_sources: [Option<(ResourceVersion, TextureChannels)>; MATERIAL_MAP_COUNT],
    sphere_finished: bool,
    sphere_failed: bool,
    unavailable_maps: [bool; MATERIAL_MAP_COUNT],
    thumbnail_pending: bool,
}

impl Default for MaterialImages {
    fn default() -> Self {
        let mut preview = MaterialPreview::for_viewport();
        preview.set_ground(false);
        Self {
            sphere: ExternalImageId::new(),
            maps: std::array::from_fn(|_| ExternalImageId::new()),
            preview,
            source: None,
            map_sources: [None; MATERIAL_MAP_COUNT],
            sphere_finished: false,
            sphere_failed: false,
            unavailable_maps: [false; MATERIAL_MAP_COUNT],
            thumbnail_pending: false,
        }
    }
}

impl MaterialImages {
    fn clear(&mut self, frame: &mut UiGpuFrame<'_>) {
        frame.images.unregister(self.sphere);
        for image in self.maps {
            frame.images.unregister(image);
        }
        self.thumbnail_pending = false;
        self.sphere_finished = false;
        self.sphere_failed = false;
        self.unavailable_maps = [false; MATERIAL_MAP_COUNT];
    }

    fn hide(&mut self, frame: &mut UiGpuFrame<'_>) {
        if self.source.take().is_some() {
            self.clear(frame);
            self.preview.clear_resources();
            self.map_sources = [None; MATERIAL_MAP_COUNT];
        }
    }

    pub(super) fn frame_demand(&self) -> FrameDemand {
        FrameDemand {
            cpu_preparation_pending: self.preview.cpu_preparation_pending(),
            budget_deferred: self.preview.budget_deferred() || self.thumbnail_pending,
            ..Default::default()
        }
    }
}

impl ModelControlsPanel {
    pub fn material_frame_demand(&self) -> FrameDemand {
        self.material_images.frame_demand()
    }

    pub fn encode_material_images(
        &mut self,
        scene: &UiScene,
        frame: &mut UiGpuFrame<'_>,
        doc: Option<&ModelDocument>,
    ) -> Option<String> {
        let input = doc
            .filter(|doc| {
                self.document == Some(doc.image())
                    && doc.control_state().tab == super::ControlTab::Material
                    && doc.control_state().material_slot == self.state.material_slot
            })
            .and_then(|doc| Some((doc, doc.material_snapshot()?, self.active_material()?)));
        let Some((doc, snapshot, material)) = input else {
            self.material_images.hide(frame);
            return None;
        };
        let version = material.version;
        let show_sphere = material.asset.is_none() || version.is_some();
        let map_sources = material.maps.each_ref().map(|map| {
            let binding = map
                .binding
                .as_ref()
                .filter(|binding| binding.preview_available)?;
            Some((binding.version?, binding.channels))
        });
        let images = &mut self.material_images;
        let mut failure = None;
        if images
            .source
            .as_ref()
            .is_none_or(|(old, current)| !Arc::ptr_eq(old, snapshot) || *current != version)
            || images.map_sources != map_sources
        {
            images.clear(frame);
            images.source = Some((snapshot.clone(), version));
            images.map_sources = map_sources;
        }
        if show_sphere
            && !images.sphere_failed
            && let Some((id, _)) = self
                .bindings
                .iter()
                .find(|(_, binding)| matches!(binding, Binding::MaterialSphere))
            && let Some(bounds) = scene.with_widget(*id, |widget| widget.bounds())
            && bounds.width() > 0.
            && bounds.height() > 0.
        {
            if !images.sphere_finished || frame.images.get(images.sphere).is_none() {
                match images.preview.encode_model_binding(
                    frame,
                    images.sphere,
                    bounds,
                    snapshot,
                    version,
                ) {
                    Ok(()) => images.sphere_finished = frame.images.get(images.sphere).is_some(),
                    Err(error) => {
                        failure = Some(format!("模型材质球预览失败：{error}"));
                        images.sphere_failed = true;
                    }
                }
            }
        }
        images.thumbnail_pending = false;
        for &(id, binding) in &self.bindings {
            let Binding::MaterialMap(index) = binding else {
                continue;
            };
            let image = images.maps[index];
            if images.unavailable_maps[index]
                || frame.images.get(image).is_some()
                || scene.with_widget(id, |w| w.bounds()).is_none()
            {
                continue;
            }
            let Some((version, channels)) = map_sources[index] else {
                continue;
            };
            match crate::preview_resource_frame::reserve_draw(frame, 64 * 64 * 4) {
                Ok(false) => {
                    images.thumbnail_pending = true;
                    continue;
                }
                Err(error) => {
                    images.unavailable_maps[index] = true;
                    failure.get_or_insert_with(|| format!("材质贴图预览上传失败：{error}"));
                    break;
                }
                Ok(true) => {}
            }
            images.unavailable_maps[index] = match doc.material_map_thumbnail(version, channels) {
                Some(map) => match upload_map(frame, image, map) {
                    Ok(()) => false,
                    Err(error) => {
                        failure.get_or_insert_with(|| format!("材质贴图预览上传失败：{error}"));
                        true
                    }
                },
                None => true,
            };
        }
        failure
    }

    pub(super) fn active_material(&self) -> Option<&ControlMaterial> {
        self.details.materials.get(self.state.material_slot)
    }
}

pub(crate) fn upload_map(
    frame: &mut UiGpuFrame<'_>,
    image: ExternalImageId,
    mut map: image::RgbaImage,
) -> Result<(), String> {
    use math::color::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
    for pixel in map.pixels_mut() {
        let a = pixel.0[3];
        if a < 255 {
            let alpha = f32::from(a) / 255.;
            for channel in &mut pixel.0[..3] {
                *channel = gamma_u8_from_linear_f32(linear_f32_from_gamma_u8(*channel) * alpha);
            }
        }
    }
    let (width, height) = map.dimensions();
    let target = frame
        .images
        .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
        .map_err(|error| error.to_string())?;
    frame.context.queue().write_texture(
        target.texture().as_image_copy(),
        map.as_raw(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    Ok(())
}
