//! Window-owned preview composition. Author state and resource IO stay in ProjectSession.
use cell_3d::{asset::*, projection::ResourceVersion};
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use math::Vec2;
use render::three_d::{
    OrbitCamera, SceneRenderSource, StaticEnvironment, StaticSceneLimits, StaticSceneRenderer,
    StaticSceneView, StaticViewLimits,
};
use scene_editor::{SceneResourceSnapshot, SnapshotPickGeometry};
use std::sync::Arc;

#[derive(Default)]
pub struct ScenePreview {
    gpu: Option<PreviewGpu>,
    pub orbit: OrbitCamera,
    pub fit_requested: bool,
    pub interaction: crate::scene_interaction::SceneInteraction,
    playback: Option<cell_3d::animation::PlaybackSession>,
    playback_clip: Option<ResourceVersion>,
    picker: cell_3d::picking::PickService,
}
struct PreviewGpu {
    device: Arc<wgpu::Device>,
    renderer: StaticSceneRenderer,
    view: StaticSceneView,
    version: Option<(
        db::ProjectId,
        db::AssetId,
        cell_project::ProjectRevision,
        u64,
    )>,
}
impl ScenePreview {
    pub fn pick(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        viewport: Vec2,
        point: Vec2,
    ) -> Result<cell_3d::picking::PickResult, String> {
        let camera = self
            .orbit
            .camera_with_minimum_far(viewport, 0.)
            .map_err(|error| error.to_string())?;
        let request = cell_3d::picking::PickRequest {
            viewport: [viewport.x, viewport.y],
            screen_point: [point.x, point.y],
            camera: cell_3d::picking::PickCamera {
                view_projection: camera.view_projection,
                origin: camera.origin,
            },
            backface: cell_3d::picking::PickBackfaceMode::IncludeBackFaces,
            max_hits: 64,
        };
        self.picker
            .pick(
                &snapshot.projection,
                &request,
                &SnapshotPickGeometry::new(snapshot),
            )
            .map_err(|error| error.to_string())
    }

    pub fn set_animation_clip(&mut self, clip: Option<ResourceVersion>) {
        self.playback_clip = clip;
        self.playback = clip.map(|_| Default::default());
    }
    pub fn play_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            playback.play();
        }
    }
    pub fn pause_animation(&mut self) {
        if let Some(playback) = &mut self.playback {
            playback.pause();
        }
    }
    pub fn ensure_first_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
    ) -> Result<(), String> {
        if self.playback_clip.is_none() {
            let clip = snapshot
                .animations
                .keys()
                .next()
                .copied()
                .ok_or("当前 Scene 没有 Animation 资源")?;
            self.set_animation_clip(Some(clip));
        }
        Ok(())
    }
    #[allow(dead_code)]
    pub fn seek_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        time: f64,
    ) -> Result<(), String> {
        let Some((clip_version, playback)) = self.playback_clip.zip(self.playback.as_mut()) else {
            return Ok(());
        };
        let clip = snapshot
            .animations
            .get(&clip_version)
            .ok_or("animation clip is not in the snapshot")?;
        playback
            .seek(&clip.clip, time)
            .map_err(|error| error.to_string())
    }
    pub fn update_animation(
        &mut self,
        snapshot: &SceneResourceSnapshot,
        dt: f64,
    ) -> Result<(), String> {
        let Some((clip_version, playback)) = self.playback_clip.zip(self.playback.as_mut()) else {
            return Ok(());
        };
        let clip = snapshot
            .animations
            .get(&clip_version)
            .ok_or("animation clip is not in the snapshot")?;
        playback
            .update(&clip.clip, dt)
            .map_err(|error| error.to_string())
    }
    pub fn step_animation(&mut self, snapshot: &SceneResourceSnapshot) -> Result<(), String> {
        let Some((clip_version, playback)) = self.playback_clip.zip(self.playback.as_mut()) else {
            return Ok(());
        };
        let clip = snapshot
            .animations
            .get(&clip_version)
            .ok_or("animation clip is not in the snapshot")?;
        playback
            .step(&clip.clip, 1. / 60.)
            .map_err(|error| error.to_string())
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        image: ExternalImageId,
        bounds: Rect,
        snapshot: Option<&Arc<SceneResourceSnapshot>>,
    ) -> Result<(), String> {
        let size = bounds.size();
        if size.x <= 0. || size.y <= 0. {
            return Ok(());
        }
        let device = frame.context.shared_device();
        if self
            .gpu
            .as_ref()
            .is_none_or(|gpu| !Arc::ptr_eq(&gpu.device, &device))
        {
            let renderer = StaticSceneRenderer::new(frame.context, StaticSceneLimits::default());
            let view = StaticSceneView::new(&renderer, StaticViewLimits::default());
            self.gpu = Some(PreviewGpu {
                device,
                renderer,
                view,
                version: None,
            });
            self.fit_requested = true;
        }
        let gpu = self.gpu.as_mut().unwrap();
        let version = snapshot.map(|s| {
            (
                s.project,
                s.scene_asset,
                s.project_revision,
                s.author_revision,
            )
        });
        if gpu.version != version || self.playback.is_some() {
            if let Some(snapshot) = snapshot {
                let projection = if let (Some(clip_version), Some(playback)) =
                    (self.playback_clip, &self.playback)
                {
                    let clip = snapshot
                        .animations
                        .get(&clip_version)
                        .ok_or("animation clip is not in the snapshot")?;
                    let model = snapshot
                        .projection
                        .draws
                        .iter()
                        .find_map(|draw| snapshot.resources.models.get(&draw.geometry.model.asset))
                        .ok_or("animation has no model draw")?;
                    cell_3d::projection::apply_node_animation(
                        &snapshot.projection,
                        model,
                        &clip.clip,
                        playback.time,
                    )
                    .map_err(|error| error.to_string())?
                } else {
                    snapshot.projection.clone()
                };
                gpu.renderer
                    .update(&projection, &SnapshotSource(snapshot))
                    .map_err(|e| e.to_string())?;
            } else {
                gpu.renderer
                    .update(&Default::default(), &EmptySource)
                    .map_err(|e| e.to_string())?;
            }
            if gpu.version.map(|v| (v.0, v.1)) != version.map(|v| (v.0, v.1)) {
                self.fit_requested = true;
            }
            gpu.version = version;
        }
        if self.fit_requested {
            self.orbit
                .fit(snapshot.and_then(|s| s.projection.bounds), size)
                .map_err(|e| e.to_string())?;
            self.fit_requested = false;
        }
        let mut environment = StaticEnvironment::editor(size, self.orbit.distance());
        use render::three_d::{GridPlane, StandardView};
        environment.plane = match self.orbit.standard_view() {
            Some(StandardView::Front | StandardView::Back) => GridPlane::Xy,
            Some(StandardView::Left | StandardView::Right) => GridPlane::Yz,
            _ => GridPlane::Xz,
        };
        let camera = self
            .orbit
            .camera_with_minimum_far(size, (environment.fade_distance * 1.2).min(1e12))
            .map_err(|e| e.to_string())?;
        let width = (size.x * frame.scale_factor).ceil().clamp(1., 4096.) as u32;
        let height = (size.y * frame.scale_factor).ceil().clamp(1., 4096.) as u32;
        let target = match frame.images.get(image) {
            Some(target) if target.size() == (width, height) => target.clone(),
            _ => frame
                .images
                .create_target(image, width, height, wgpu::TextureFormat::Rgba8UnormSrgb)
                .map_err(|e| e.to_string())?,
        };
        self.interaction
            .prepare(snapshot, camera, bounds, frame.scale_factor)?;
        let overlay = render::three_d::StaticEditorOverlay {
            transforms: &self.interaction.transforms,
            gizmo: Some(&self.interaction.mesh),
        };
        gpu.renderer
            .encode_with_editor_overlay(
                &mut gpu.view,
                frame.encoder,
                &target,
                camera,
                [0.018, 0.021, 0.028, 1.],
                &environment,
                &overlay,
            )
            .map_err(|e| e.to_string())
    }
}

struct SnapshotSource<'a>(&'a SceneResourceSnapshot);
impl SceneRenderSource for SnapshotSource<'_> {
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        reference
            .revision
            .map(|revision| ResourceVersion {
                asset: reference.asset,
                revision,
            })
            .or_else(|| self.0.current_versions.get(&reference.asset).copied())
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        self.0
            .resources
            .models
            .get(&version.asset)
            .filter(|model| model.version == version)
            .map(|model| &model.document)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.0.materials.get(&version).map(AsRef::as_ref)
    }
    fn texture(&self, version: ResourceVersion) -> Option<&TextureAsset> {
        self.0.textures.get(&version).map(AsRef::as_ref)
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        self.0.blocks.get(&block.blob).map(AsRef::as_ref)
    }
}
struct EmptySource;
impl SceneRenderSource for EmptySource {
    fn resolve(&self, _: &AssetRef) -> Option<ResourceVersion> {
        None
    }
    fn model(&self, _: ResourceVersion) -> Option<&ModelAsset> {
        None
    }
    fn material(&self, _: ResourceVersion) -> Option<&MaterialAsset> {
        None
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, _: &DataBlock) -> Option<&[u8]> {
        None
    }
}
