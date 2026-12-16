//! 3D 静态场景分通道编码：阴影、HDR 主通道、透射、选中轮廓与解耦 Tonemap+AA 输出通道。

use super::super::auxiliary::StaticPipeline;
use super::*;
use crate::core::shared_gpu_pool::SharedGpuResource;

pub(super) struct PassContext<'a> {
    pub fluid: Option<&'a crate::fluid_scene::PreparedFluid>,
    pub width: u32,
    pub height: u32,
    pub clear: [f64; 4],
    pub content_rect: Option<[f32; 4]>,
    pub batches: &'a [Batch],
    pub opaque_batches: usize,
    pub transmission_end: usize,
    pub pipelines: &'a BTreeMap<(u8, usize), Arc<SharedGpuResource<StaticPipeline>>>,
    pub palettes: &'a BTreeMap<usize, &'a super::super::scene::SkinPalette>,
    pub rigid: &'a rigid::Prepared,
    pub shadow_upload: Option<&'a wgpu::Buffer>,
    pub shadow_plan: Option<&'a super::super::shadow::ShadowPlan>,
    pub sky_pipeline: Option<&'a Arc<SharedGpuResource<StaticPipeline>>>,
    pub grid_shadow: bool,
    pub grid_pipeline: Option<&'a Arc<SharedGpuResource<StaticPipeline>>>,
    pub studio_background: Option<&'a Arc<SharedGpuResource<StaticPipeline>>>,
    pub line_pipeline: Option<&'a Arc<SharedGpuResource<StaticPipeline>>>,
    pub line_bytes: u64,
    pub line_count: u32,
    pub upload: &'a Charged<wgpu::Buffer>,
    pub transmission_shared: Option<&'a Arc<SharedGpuResource<transmission::Shared>>>,
    pub outline_renderer:
        Option<&'a Arc<SharedGpuResource<super::super::outline::OutlineRenderer>>>,
    pub environment: Option<&'a StaticEnvironment>,
    pub gizmo_pipeline: Option<&'a Arc<SharedGpuResource<StaticPipeline>>>,
    pub gizmo_count: u32,
    pub gizmo_bytes: u64,
    pub tonemap: Option<&'a SharedGpuResource<StaticPipeline>>,
    pub display: &'a SharedGpuResource<StaticPipeline>,
}

impl StaticSceneRenderer {
    pub(super) fn encode_shadow_pass(
        &self,
        view: &StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        timing: &mut Option<timing::Sample>,
        stats: &mut StaticViewStats,
        stage: Stage,
    ) -> Result<(), StaticRenderError> {
        let shadow = view
            .shadow
            .as_ref()
            .ok_or(StaticRenderError::Missing("shadow target"))?;
        let instances = view
            .instances
            .as_ref()
            .ok_or(StaticRenderError::Missing("instance buffer"))?;
        let draw = |encoder: &mut wgpu::CommandEncoder,
                    depth: &wgpu::TextureView,
                    label: &'static str,
                    timestamps: Option<wgpu::RenderPassTimestampWrites<'_>>,
                    stats: &mut StaticViewStats| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: timestamps,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_vertex_buffer(1, instances.slice(..));
            let mut next = 0;
            for (i, batch) in ctx.batches[..ctx.opaque_batches].iter().enumerate() {
                if i < next || !batch.key.cast_shadow {
                    continue;
                }
                let geometry = &self.geometries[&batch.key.geometry];
                pass.set_pipeline(&ctx.pipelines[&(12, batch.key.pipeline)].0);
                pass.set_bind_group(0, &shadow.camera_binding, &[]);
                pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                if let Some(&slot) = ctx.rigid.pages.get(&i) {
                    // Fully opaque depth is independent of material and order.
                    let page = &view.rigid_pages[slot];
                    page.bind(&mut pass);
                    pass.draw_indexed(0..page.index_count, 0, 0..1);
                    next = i + page.len();
                    stats.shadow_draw_calls += 1;
                    continue;
                }
                pass.set_bind_group(2, &ctx.palettes[&batch.key.skin].bind_group, &[]);
                pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(
                    0..geometry.index_count,
                    0,
                    batch.start..batch.start + batch.count,
                );
                stats.shadow_draw_calls += 1;
            }
        };
        if stage == Stage::ShadowDepth {
            draw(
                encoder,
                &shadow.view,
                "graph.directional-shadow",
                timing.as_mut().and_then(|t| t.pass("shadow")),
                stats,
            );
        } else {
            let plan = ctx
                .shadow_plan
                .ok_or(StaticRenderError::Missing("point shadow plan"))?;
            // Every pass uses the same shadow camera. Encoder copies (not
            // queue writes) order each GPU-generated matrix before its pass.
            use super::super::shadow::MATRIX_BYTES;
            for (index, light) in plan.points.iter().enumerate() {
                for face in 0..6 {
                    encoder.copy_buffer_to_buffer(
                        light
                            .buffer
                            .as_ref()
                            .or(ctx.shadow_upload)
                            .ok_or(StaticRenderError::Missing("lamp faces"))?,
                        light.faces_offset + face as u64 * MATRIX_BYTES,
                        &shadow.camera,
                        0,
                        MATRIX_BYTES,
                    );
                    draw(
                        encoder,
                        &shadow.faces[index * 6 + face],
                        "graph.fire-point-shadow",
                        None,
                        stats,
                    );
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_hdr_run(
        &self,
        view: &mut StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        run: &[Stage],
        linear_overlay: &mut Option<impl FnOnce(&mut wgpu::RenderPass<'_>)>,
        timing: &mut Option<timing::Sample>,
        stats: &mut StaticViewStats,
    ) -> Result<(), StaticRenderError> {
        let clear_stage = run[0] == Stage::Clear;
        let writes_depth = run
            .iter()
            .any(|s| matches!(s, Stage::Clear | Stage::Opaque | Stage::Fluid));
        let hdr_view = &view
            .hdr
            .as_ref()
            .ok_or(StaticRenderError::Missing("hdr target"))?
            .1;
        let depth_view = &view
            .depth
            .as_ref()
            .ok_or(StaticRenderError::Missing("depth target"))?
            .1;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if run.len() > 1 {
                "graph.hdr-coalesced"
            } else {
                match run[0] {
                    Stage::Clear => "graph.clear",
                    Stage::Background => "graph.background",
                    Stage::Opaque => "graph.opaque",
                    Stage::Fluid => "graph.water",
                    Stage::Grid => "graph.grid",
                    Stage::Transparent => "graph.transparent",
                    _ => "graph.linear-overlay",
                }
            }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: hdr_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear_stage {
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: ctx.clear[0] * ctx.clear[3],
                            g: ctx.clear[1] * ctx.clear[3],
                            b: ctx.clear[2] * ctx.clear[3],
                            a: ctx.clear[3],
                        })
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: writes_depth.then_some(wgpu::Operations {
                    load: if clear_stage {
                        wgpu::LoadOp::Clear(1.)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: timing.as_mut().and_then(|t| t.pass("linear")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for &sub_stage in run {
            match sub_stage {
                Stage::Background => {
                    if let Some([x, y, width, height]) = ctx.content_rect {
                        pass.set_viewport(x, y, width, height, 0., 1.);
                    }
                    if let Some(pipeline) = ctx.studio_background {
                        pass.set_pipeline(&pipeline.0);
                        pass.set_bind_group(0, &view.bind_group, &[]);
                    } else {
                        let sky = ctx
                            .sky_pipeline
                            .ok_or(StaticRenderError::Missing("sky pipeline"))?;
                        pass.set_pipeline(&sky.0);
                        pass.set_bind_group(0, &view.environment_binding, &[]);
                    }
                    pass.draw(0..3, 0..1);
                    stats.environment_draw_calls += 1;
                }
                Stage::Grid => {
                    if ctx.content_rect.is_some() {
                        pass.set_viewport(0., 0., ctx.width as f32, ctx.height as f32, 0., 1.);
                    }
                    let grid = ctx
                        .grid_pipeline
                        .ok_or(StaticRenderError::Missing("grid pipeline"))?;
                    pass.set_pipeline(&grid.0);
                    pass.set_bind_group(0, &view.environment_binding, &[]);
                    if ctx.grid_shadow {
                        let shadow = view
                            .shadow
                            .as_ref()
                            .ok_or(StaticRenderError::Missing("studio shadow target"))?;
                        pass.set_bind_group(1, &shadow.binding, &[]);
                    }
                    pass.draw(0..3, 0..1);
                    stats.environment_draw_calls += 1;
                }
                Stage::Opaque | Stage::Transparent => {
                    if let Some([x, y, width, height]) = ctx.content_rect {
                        pass.set_viewport(x, y, width, height, 0., 1.);
                    }
                    // Executing a bundle clears all render-pass bindings.
                    let scene_shadow = view
                        .shadow
                        .as_ref()
                        .filter(|_| ctx.shadow_plan.is_some_and(|p| p.shades_scene()));
                    let mut instances_bound = false;
                    let range = if sub_stage == Stage::Opaque {
                        0..ctx.opaque_batches
                    } else {
                        ctx.transmission_end..ctx.batches.len()
                    };
                    let mut next = 0;
                    for i in range {
                        if i < next {
                            continue;
                        }
                        let batch = &ctx.batches[i];
                        let pipeline = &ctx.pipelines[&(
                            2,
                            batch.key.pipeline | if scene_shadow.is_some() { 8 } else { 0 },
                        )]
                            .0;
                        if let Some(&slot) = ctx.rigid.pages.get(&i) {
                            let instances = view
                                .instances
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("instance buffer"))?;
                            let page = &mut view.rigid_pages[slot];
                            if page.draw_color(
                                self,
                                &mut pass,
                                &ctx.batches[i..],
                                pipeline,
                                &view.bind_group,
                                scene_shadow.map(|s| &s.binding),
                                instances,
                            ) {
                                stats.rigid_bundle_hits += 1;
                            } else {
                                stats.rigid_bundle_builds += 1;
                            }
                            instances_bound = false;
                            next = i + page.len();
                            stats.draw_calls -= page.len() - page.color.len();
                            stats.triangles += u64::from(page.index_count / 3);
                            continue;
                        }
                        if !instances_bound {
                            let instances = view
                                .instances
                                .as_ref()
                                .ok_or(StaticRenderError::Missing("instance buffer"))?;
                            pass.set_vertex_buffer(1, instances.slice(..));
                            instances_bound = true;
                        }
                        let geometry = &self.geometries[&batch.key.geometry];
                        pass.set_pipeline(pipeline);
                        if let Some(shadow) = scene_shadow {
                            pass.set_bind_group(3, &shadow.binding, &[]);
                        }
                        pass.set_bind_group(0, &view.bind_group, &[]);
                        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
                        pass.set_bind_group(2, &ctx.palettes[&batch.key.skin].bind_group, &[]);
                        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
                        let (indices, count) = if batch.key.pipeline & WIREFRAME_PIPELINE_BIT != 0 {
                            (
                                geometry
                                    .wire_indices
                                    .as_ref()
                                    .ok_or(StaticRenderError::Missing("wireframe index buffer"))?,
                                geometry.index_count * 2,
                            )
                        } else {
                            stats.triangles +=
                                u64::from(geometry.index_count / 3) * u64::from(batch.count);
                            (&geometry.indices, geometry.index_count)
                        };
                        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
                        pass.draw_indexed(0..count, 0, batch.start..batch.start + batch.count);
                    }
                    if sub_stage == Stage::Opaque
                        && let Some(fluid) = ctx.fluid
                    {
                        fluid.draw_opaque(
                            &mut pass,
                            stats,
                            &self.resources,
                            (&self.view_layout, &view.bind_group),
                            view.fluid_quality(),
                        );
                    }
                }
                Stage::Fluid => {
                    let fluid = ctx.fluid.ok_or(StaticRenderError::Missing("water"))?;
                    let shared = ctx
                        .transmission_shared
                        .ok_or(StaticRenderError::Missing("water snapshot layout"))?;
                    let target = view
                        .transmission
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("water snapshot"))?;
                    let binding =
                        if view.fluid_quality() == cell_3d::display::QualityProfile::Balanced {
                            target.base_binding.as_ref().unwrap_or(&target.binding)
                        } else {
                            &target.binding
                        };
                    fluid.draw_water(
                        &mut pass,
                        stats,
                        &self.resources,
                        (&self.view_layout, &view.bind_group),
                        (&shared.layout, binding),
                    );
                }
                Stage::LinearOverlay => {
                    if ctx.content_rect.is_some() {
                        pass.set_viewport(0., 0., ctx.width as f32, ctx.height as f32, 0., 1.);
                    }
                    if let Some(pipeline) = ctx.line_pipeline {
                        pass.set_pipeline(&pipeline.0);
                        pass.set_vertex_buffer(
                            0,
                            ctx.upload
                                .value
                                .slice(CAMERA_BYTES..CAMERA_BYTES + ctx.line_bytes),
                        );
                        pass.draw(0..ctx.line_count, 0..1);
                        stats.draw_calls += 1;
                    }
                    if let Some(overlay) = linear_overlay.take() {
                        overlay(&mut pass);
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn encode_transmission_stage(
        &self,
        view: &StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        stage: Stage,
        index: usize,
        timing: &mut Option<timing::Sample>,
        stats: &mut StaticViewStats,
    ) -> Result<(), StaticRenderError> {
        let target = view
            .transmission
            .as_ref()
            .ok_or(StaticRenderError::Missing("transmission target"))?;
        let hdr = view
            .hdr
            .as_ref()
            .ok_or(StaticRenderError::Missing("hdr target"))?;
        let depth = view
            .depth
            .as_ref()
            .ok_or(StaticRenderError::Missing("depth target"))?;
        let instances = view
            .instances
            .as_ref()
            .ok_or(StaticRenderError::Missing("instance buffer"))?;
        let batch = &ctx.batches[ctx.opaque_batches + index];
        let geometry = &self.geometries[&batch.key.geometry];
        // One exit map per draw: neighboring/nested objects can never supply its thickness.
        let backface = matches!(stage, Stage::TransmissionBackface(_));
        let colors = [Some(wgpu::RenderPassColorAttachment {
            view: &hdr.1,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })];
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if backface {
                "static.transmission.exit-depth"
            } else {
                "static.transmission.front"
            }),
            color_attachments: if backface { &[] } else { &colors },
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: if backface {
                    target
                        .back_view
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("transmission exit depth"))?
                } else {
                    &depth.1
                },
                depth_ops: Some(wgpu::Operations {
                    load: if backface {
                        wgpu::LoadOp::Clear(1.)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: timing.as_mut().and_then(|t| t.pass("transmission")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([x, y, width, height]) = ctx.content_rect {
            pass.set_viewport(x, y, width, height, 0., 1.);
        }
        pass.set_pipeline(
            &ctx.pipelines[&(
                2,
                if backface {
                    batch.key.pipeline | 32
                } else {
                    batch.key.pipeline | 16
                },
            )]
                .0,
        );
        pass.set_bind_group(0, &view.bind_group, &[]);
        pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
        pass.set_bind_group(2, &ctx.palettes[&batch.key.skin].bind_group, &[]);
        if !backface {
            pass.set_bind_group(3, &target.binding, &[]);
        }
        pass.set_vertex_buffer(0, geometry.vertices.slice(..));
        pass.set_vertex_buffer(1, instances.slice(..));
        pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
        pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(
            0..geometry.index_count,
            0,
            batch.start..batch.start + batch.count,
        );
        stats.transmission_draw_calls += 1;
        if !backface {
            stats.triangles += u64::from(geometry.index_count / 3) * u64::from(batch.count);
        }
        Ok(())
    }

    pub(super) fn encode_selection_mask(
        &self,
        view: &StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        timing: &mut Option<timing::Sample>,
        stats: &mut StaticViewStats,
    ) -> Result<(), StaticRenderError> {
        let outline = view
            .outline
            .as_ref()
            .ok_or(StaticRenderError::Missing("outline target"))?;
        let depth = view
            .depth
            .as_ref()
            .ok_or(StaticRenderError::Missing("depth target"))?;
        let instances = view
            .instances
            .as_ref()
            .ok_or(StaticRenderError::Missing("instance buffer"))?;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("graph.selection-mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &outline.mask,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.1,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: timing.as_mut().and_then(|t| t.pass("mask")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_vertex_buffer(1, instances.slice(..));
        for batch in ctx.batches {
            let Some(highlight) = batch.key.highlight else {
                continue;
            };
            let family = match highlight {
                SceneHighlight::Selected => 3,
                SceneHighlight::Hovered => 4,
            };
            let geometry = &self.geometries[&batch.key.geometry];
            pass.set_pipeline(&ctx.pipelines[&(family, batch.key.pipeline)].0);
            pass.set_bind_group(0, &view.bind_group, &[]);
            pass.set_bind_group(1, self.material_bind_group_for_batch(&batch.key), &[]);
            pass.set_bind_group(2, &ctx.palettes[&batch.key.skin].bind_group, &[]);
            pass.set_vertex_buffer(0, geometry.vertices.slice(..));
            pass.set_vertex_buffer(2, geometry.skin_vertices.slice(..));
            pass.set_index_buffer(geometry.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(
                0..geometry.index_count,
                0,
                batch.start..batch.start + batch.count,
            );
            stats.highlight_draw_calls += 1;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn encode_tonemap(
        &self,
        view: &StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        timing: &mut Option<timing::Sample>,
    ) -> Result<(), StaticRenderError> {
        let pipeline = ctx
            .tonemap
            .ok_or(StaticRenderError::Missing("tonemap pipeline"))?;
        let aa_target = view
            .aa_target
            .as_ref()
            .ok_or(StaticRenderError::Missing("AA target"))?;
        let hdr = view
            .hdr
            .as_ref()
            .ok_or(StaticRenderError::Missing("hdr target"))?;
        let mut tonemap_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("graph.tonemap"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &aa_target.1,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timing.as_mut().and_then(|t| t.pass("tonemap")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        tonemap_pass.set_pipeline(&pipeline.0);
        tonemap_pass.set_bind_group(0, &view.bind_group, &[]);
        tonemap_pass.set_bind_group(1, &hdr.2, &[]);
        tonemap_pass.draw(0..3, 0..1);
        Ok(())
    }

    pub(super) fn encode_output_run(
        &self,
        view: &StaticSceneView,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &PassContext<'_>,
        target: &crate::ui::external_image::ExternalImageTarget,
        run: &[Stage],
        timing: &mut Option<timing::Sample>,
        stats: &mut StaticViewStats,
    ) -> Result<(), StaticRenderError> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if run.len() > 1 {
                "graph.output-coalesced"
            } else {
                match run[0] {
                    Stage::Display => "graph.display",
                    Stage::SelectionComposite => "graph.selection-composite",
                    _ => "graph.gizmo",
                }
            }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if run[0] == Stage::Display {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timing.as_mut().and_then(|t| t.pass("output")),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for &sub_stage in run {
            match sub_stage {
                Stage::Display => {
                    let source = view
                        .aa_target
                        .as_ref()
                        .or(view.hdr.as_ref())
                        .ok_or(StaticRenderError::Missing("display source"))?;
                    pass.set_pipeline(&ctx.display.0);
                    pass.set_bind_group(0, &view.bind_group, &[]);
                    pass.set_bind_group(1, &source.2, &[]);
                    pass.draw(0..3, 0..1);
                    stats.display_draw_calls += 1;
                }
                Stage::SelectionComposite => {
                    let renderer = ctx
                        .outline_renderer
                        .ok_or(StaticRenderError::Missing("outline renderer"))?;
                    let outline = view
                        .outline
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("outline target"))?;
                    renderer.composite(outline, &mut pass);
                    stats.highlight_draw_calls += 1;
                }
                Stage::Gizmo => {
                    let gizmo_pipeline = ctx
                        .gizmo_pipeline
                        .ok_or(StaticRenderError::Missing("gizmo pipeline"))?;
                    let gizmo_vertices = view
                        .gizmo_vertices
                        .as_ref()
                        .ok_or(StaticRenderError::Missing("gizmo vertices"))?;
                    pass.set_pipeline(&gizmo_pipeline.0);
                    pass.set_vertex_buffer(0, gizmo_vertices.slice(..ctx.gizmo_bytes));
                    pass.draw(0..ctx.gizmo_count, 0..1);
                    stats.gizmo_draw_calls = 1;
                    stats.gizmo_triangles = u64::from(ctx.gizmo_count) / 3;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
