//! StaticSceneRenderer 环境设置、动态上传预算估算与公开编码入口。

use super::*;

impl StaticSceneRenderer {
    pub(super) fn material_bind_group_for_batch(&self, key: &BatchKey) -> &wgpu::BindGroup {
        key.dynamic_material
            .and_then(|idx| self.dynamic_ui_materials.get(idx))
            .map_or(&self.materials[&key.material].gpu.bind_group, |m| {
                &m.bind_group
            })
    }

    /// Explicitly opt a view into the built-in HDR studio. Validation precedes mutation; images
    /// are generated/uploaded once per device and shared by all its views. None restores the
    /// original ambient term and does not affect the separate editor grid/sky settings.
    pub fn set_studio_environment(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
    ) -> Result<(), StaticRenderError> {
        self.set_studio_environment_inner(view, settings, None)
            .map(|_| ())
    }
    /// False defers the entire setting change without touching the view or creating GPU objects.
    pub fn set_studio_environment_with_budget(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<bool, StaticRenderError> {
        self.set_studio_environment_inner(view, settings, Some(budget))
    }
    pub(in super::super) fn set_studio_environment_inner(
        &self,
        view: &mut StaticSceneView,
        settings: Option<StudioEnvironment>,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<bool, StaticRenderError> {
        view.validate_renderer(self)?;
        if let Some(settings) = settings {
            settings.validate()?;
        }
        super::super::auxiliary::initialization_fits(budget.as_deref(), 0)?;
        if view.studio == settings && view.environment_image.is_none() {
            return Ok(true);
        }
        if view.studio.is_some() != settings.is_some() || view.environment_image.is_some() {
            view.bind_group = if settings.is_some() {
                let Some(textures) = self.studio_textures(budget)? else {
                    return Ok(false);
                };
                textures.binding(&self.device, &self.view_layout, &view.uniform)
            } else {
                self.builtins
                    .black_studio
                    .binding(&self.device, &self.view_layout, &view.uniform)
            };
        }
        view.retire_environment_image();
        view.studio = settings;
        Ok(true)
    }
    /// Logical resident studio texels; excludes the always-bound 96-byte black fallback,
    /// driver allocation overhead and upload staging. CPU packed texels share one process cache.
    pub fn studio_environment_bytes(&self) -> u64 {
        if self
            .auxiliary
            .studio
            .peek(super::super::auxiliary::key(10, 0))
            .is_some()
        {
            super::super::studio_environment::IMAGE_BYTES
        } else {
            0
        }
    }
    /// Pure upper bound for this view's per-encode staging. Reserve it on the host's shared
    /// FrameResourceBudget BEFORE encode. External FX/Gaussian callbacks reserve their own data.
    /// Legacy encode entrypoints enforce device/consumer residency, not the host frame allowance.
    pub fn estimated_dynamic_upload_bytes(
        &self,
        view: &StaticSceneView,
        environment: Option<&StaticEnvironment>,
        overlay: Option<&StaticEditorOverlay<'_>>,
    ) -> Result<u64, StaticRenderError> {
        view.validate_renderer(self)?;
        let mut total = CAMERA_BYTES;
        let count = self.draws.len() as u64;
        let gizmo = overlay
            .and_then(|o| o.gizmo)
            .map_or(0, |g| g.vertices.len());
        if gizmo > MAX_GIZMO_VERTICES {
            return Err(StaticRenderError::Budget("gizmo vertices"));
        }
        for bytes in [
            count
                .checked_mul(std::mem::size_of::<Instance>() as u64)
                .ok_or(StaticRenderError::Budget("view upload estimate"))?,
            (gizmo as u64) * std::mem::size_of::<GizmoVertex>() as u64,
            self.lines
                .iter()
                .map(|line| line.segment_count() as u64)
                .sum::<u64>()
                * 6
                * std::mem::size_of::<super::super::lines::LineVertex>() as u64,
            environment.map_or(0, |_| super::super::environment::UNIFORM_BYTES),
            if overlay
                .and_then(|o| o.highlights)
                .is_some_and(|h| !h.is_empty())
            {
                super::super::outline::UNIFORM_BYTES
            } else {
                0
            },
            if (view.shadow_settings.is_some() || view.environment_visibility().is_some())
                && matches!(
                    view.shading.mode,
                    ShadingMode::Scene | ShadingMode::MaterialPreview
                )
            {
                CAMERA_BYTES
                    + super::super::shadow::SHADOW_UNIFORM_BYTES
                    + 24 * super::super::shadow::MATRIX_BYTES
            } else if count != 0
                && environment.is_some_and(|e| e.studio_shadows && e.plane == GridPlane::Xz)
            {
                CAMERA_BYTES + super::super::shadow::SHADOW_UNIFORM_BYTES
            } else {
                0
            },
        ] {
            total = total
                .checked_add(bytes)
                .ok_or(StaticRenderError::Budget("view upload estimate"))?;
        }
        Ok(total)
    }
    /// Encodes preview production before UI composition. Each encoded call copies its camera and
    /// instances in encoder order, so two views (or two calls on one view) cannot overwrite an
    /// earlier pass through queue writes. The caller submits this encoder on the context queue.
    pub fn encode(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            StaticSceneFrame {
                target,
                camera,
                clear,
            },
            None,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// As for encode, with optional, budgeted packing of adjacent rigid model primitives.
    /// The source must be the same authorized snapshot as the committed model update.
    /// Pins the renderer and view for this encode before admitting optional pages.
    pub fn encode_batched_model(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        source: &dyn SceneRenderSource,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
        pins: &mut FramePins,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            Some(rigid::Packing {
                source,
                budget,
                pins,
            }),
            view,
            encoder,
            frame,
            None,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Editor sky and guide grid. Sky precedes opaque/masked models; reference lines then
    /// depth-test without writing depth, followed by the existing sorted transparent draws.
    /// The grid does not hide underground objects. Intersecting blended objects retain the
    /// static preview's approximate transparency ordering; this is not an OIT renderer.
    pub fn encode_with_environment(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        target: &crate::ui::external_image::ExternalImageTarget,
        camera: StaticCamera,
        clear: [f64; 4],
        environment: &StaticEnvironment,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            StaticSceneFrame {
                target,
                camera,
                clear,
            },
            Some(environment),
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Appends one host-owned linear-color pass after scene geometry and before display mapping.
    ///
    /// The callback receives a pass that loads the existing single-sample `Rgba16Float` color
    /// and reads, but cannot write, the existing `Depth32Float` depth. Its pipelines must match
    /// those formats and disable depth writes. Output is linear premultiplied color; transparent
    /// producers normally use premultiplied alpha blending and `LessEqual` depth comparison.
    /// Use the same camera and target size for producer preparation as this scene encoding.
    ///
    /// Finish fallible producer validation/preparation before calling this method. The callback
    /// runs exactly once after scene validation succeeds and must only encode prepared resources;
    /// it has no rollback contract. Existing blended meshes have already been drawn, so this
    /// supports opaque/masked mesh occlusion, not globally sorted intersecting transparency.
    /// Producer draws/resources are not included in `StaticViewStats` and remain host-owned.
    pub fn encode_with_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            frame,
            environment,
            None,
            Some(overlay),
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Editor interaction feedback and a prepared linear effect overlay in the same scene frame.
    /// The effect pass shares opaque/masked depth and precedes display mapping; the existing
    /// editor outline/gizmo stages retain their normal order. Preparation must finish first.
    pub fn encode_with_editor_and_linear_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        editor: &StaticEditorOverlay<'_>,
        overlay: impl FnOnce(&mut wgpu::RenderPass<'_>),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            frame,
            Some(environment),
            Some(editor),
            Some(overlay),
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// One-frame author-independent transform overrides and always-visible screen gizmos.
    /// Overrides affect model matrices, mirror winding and transparent sorting together.
    /// No resource snapshot/cache is changed; the next encode without overrides restores it.
    pub fn encode_with_editor_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        overlay: &StaticEditorOverlay<'_>,
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            frame,
            Some(environment),
            Some(overlay),
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            None::<fn(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView)>,
        )
    }

    /// Appends prepared linear HDR effects with a separately allocated opaque-depth snapshot.
    /// The callback runs with no open pass, after geometry and before display mapping. It may
    /// create bounded producer bindings and encode on the same encoder, but must not submit.
    /// The depth is single-sample Depth32Float, captured before transmission/Blend, and supports
    /// sampling or read-only depth attachment in separate passes. A pass must never do both.
    /// View allocation admission and frame pins include the snapshot and resize overlap.
    pub fn encode_with_linear_depth_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: Option<&StaticEnvironment>,
        overlay: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            frame,
            environment,
            None,
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            Some(overlay),
        )
    }

    /// Editor feedback plus the same sampled-depth producer contract.
    pub fn encode_with_editor_and_linear_depth_overlay(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        frame: StaticSceneFrame<'_>,
        environment: &StaticEnvironment,
        editor: &StaticEditorOverlay<'_>,
        overlay: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::TextureView, &wgpu::TextureView),
    ) -> Result<(), StaticRenderError> {
        self.encode_internal(
            None,
            view,
            encoder,
            frame,
            Some(environment),
            Some(editor),
            None::<fn(&mut wgpu::RenderPass<'_>)>,
            Some(overlay),
        )
    }
}
