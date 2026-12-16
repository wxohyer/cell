//! Executable feature template consumed by StaticSceneView; no camera/time in graph structure.
use super::super::shadow::{SMOKE_EDGE, ShadowMaps};
use crate::graph::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    ShadowDepth,
    PointShadowDepth,
    SmokeDensity,
    Clear,
    Background,
    Opaque,
    Fluid,
    DepthSnapshot,
    DepthOverlay,
    HeatProject,
    HeatSnapshot,
    HeatRefract,
    BloomDownsample,
    BloomUpsample,
    Grid,
    OpaqueSnapshot,
    FluidBaseSnapshot,
    TransmissionBackface(usize),
    Transmission(usize),
    Transparent,
    LinearOverlay,
    SelectionMask,
    SelectionFilter,
    Tonemap,
    Display,
    SelectionComposite,
    Gizmo,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Features {
    pub size: (u32, u32),
    pub shadows: ShadowMaps,
    pub background: bool,
    pub opaque: bool,
    pub grid: bool,
    pub fluid_snapshot: bool,
    pub fluid_mips: bool,
    pub transmission_count: usize,
    pub transparent: bool,
    pub linear: bool,
    pub depth_overlay: bool,
    pub selection: bool,
    pub gizmo: bool,
    pub split_aa: bool,
    pub heat: bool,
    pub bloom: bool,
}
pub(super) struct ViewGraph {
    pub features: Features,
    pub compiled: CompiledGraph,
    stages: Vec<Stage>,
    aa_resource: Option<usize>,
    shadow_resources: Vec<usize>,
    transmission_resources: Vec<usize>,
    overlay_depth_resource: Option<usize>,
}
impl ViewGraph {
    pub fn stages(&self) -> impl Iterator<Item = Stage> + '_ {
        self.compiled
            .passes
            .iter()
            .map(|p| self.stages[p.id.index()])
    }
    /// Exact allocation groups consumed by the view target adapter. Only compiled slots count.
    pub fn target_bytes(&self) -> [u64; 6] {
        let mut bytes = [0; 6];
        for slot in &self.compiled.transient_slots {
            if self
                .shadow_resources
                .iter()
                .any(|r| slot.resources.contains(r))
            {
                continue;
            }
            let ResourceDescriptor::Texture(d) = &slot.descriptor else {
                unreachable!("view targets are textures")
            };
            let (mut group, pixel_bytes) = match d.format {
                TextureFormat::Rgba16Float => (0, 8),
                TextureFormat::Depth32Float => (1, 4),
                TextureFormat::Rgba8Unorm => (2, 4),
                _ => unreachable!("unsupported view target"),
            };
            if slot
                .resources
                .iter()
                .any(|r| self.transmission_resources.contains(r))
            {
                group = 3;
            }
            if self
                .overlay_depth_resource
                .is_some_and(|r| slot.resources.contains(&r))
            {
                group = 4;
            }
            if self
                .aa_resource
                .is_some_and(|r| slot.resources.contains(&r))
            {
                group = 5;
            }
            for mip in 0..d.mip_levels {
                bytes[group] += u64::from((d.extent.width >> mip).max(1))
                    * u64::from((d.extent.height >> mip).max(1))
                    * pixel_bytes;
            }
        }
        bytes
    }
    pub fn compile(features: Features) -> Result<Self, GraphError> {
        let mut graph = GraphBuilder::default();
        let mut stages = vec![];
        fn pass(
            g: &mut GraphBuilder,
            s: &mut Vec<Stage>,
            stage: Stage,
        ) -> Result<PassId, GraphError> {
            let p = g.pass(format!("{stage:?}"), false)?;
            assert_eq!(p.index(), s.len());
            s.push(stage);
            Ok(p)
        }
        let descriptor = |format, usages: &[TextureUsage]| TextureDescriptor {
            format,
            extent: Extent {
                width: features.size.0,
                height: features.size.1,
                layers: 1,
            },
            samples: 1,
            mip_levels: 1,
            usages: usages.iter().copied().collect(),
        };
        let hdr_desc = descriptor(
            TextureFormat::Rgba16Float,
            &[
                TextureUsage::ColorAttachment,
                TextureUsage::Sampled,
                TextureUsage::CopySource,
            ],
        );
        let depth_desc = descriptor(
            TextureFormat::Depth32Float,
            &[TextureUsage::DepthAttachment, TextureUsage::CopySource],
        );
        let out_desc = descriptor(
            TextureFormat::Rgba8UnormSrgb,
            &[TextureUsage::ColorAttachment, TextureUsage::Present],
        );
        let mut hdr = graph.texture(hdr_desc.clone(), ResourceLifetime::Transient, false)?;
        let mut depth = graph.texture(depth_desc.clone(), ResourceLifetime::Transient, false)?;
        let mut output = graph.texture(out_desc.clone(), ResourceLifetime::External, false)?;
        let mut shadows = Vec::new();
        let maps = features.shadows;
        for (stage, resolution, layers) in [
            (Stage::ShadowDepth, maps.directional, 1),
            (Stage::PointShadowDepth, maps.point_size, maps.layers()),
        ] {
            if resolution == 0 {
                continue;
            }
            let mut d = depth_desc.clone();
            d.extent.width = resolution;
            d.extent.height = resolution;
            d.extent.layers = layers;
            d.usages.insert(TextureUsage::Sampled);
            let h = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let p = pass(&mut graph, &mut stages, stage)?;
            shadows.push((
                graph.write_texture(
                    p,
                    h,
                    d.binding(TextureUsage::DepthAttachment),
                    WriteMode::Discard,
                )?,
                d,
            ));
        }
        if maps.smoke > 0 {
            let mut d = descriptor(
                TextureFormat::R16Float,
                &[TextureUsage::Storage, TextureUsage::Sampled],
            );
            d.extent = Extent {
                width: SMOKE_EDGE,
                height: SMOKE_EDGE,
                layers: SMOKE_EDGE * maps.smoke,
            };
            let h = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let p = pass(&mut graph, &mut stages, Stage::SmokeDensity)?;
            shadows.push((
                graph.write_texture(p, h, d.binding(TextureUsage::Storage), WriteMode::Discard)?,
                d,
            ));
        }
        let clear = pass(&mut graph, &mut stages, Stage::Clear)?;
        hdr = graph.write_texture(
            clear,
            hdr,
            hdr_desc.binding(TextureUsage::ColorAttachment),
            WriteMode::Discard,
        )?;
        depth = graph.write_texture(
            clear,
            depth,
            depth_desc.binding(TextureUsage::DepthAttachment),
            WriteMode::Discard,
        )?;
        let mut transmission_resources = vec![];
        let mut overlay_depth = None;
        // Water and any later glass share one physical HDR/depth pair. Glass
        // captures it again after the water has written its own color and depth.
        let mut frozen = None;
        for (enabled, stage, writes_depth) in [
            (features.background, Stage::Background, false),
            (features.opaque, Stage::Opaque, true),
            (features.fluid_snapshot, Stage::Fluid, true),
            (features.depth_overlay, Stage::DepthSnapshot, false),
            (features.grid, Stage::Grid, false),
            (
                features.transmission_count > 0,
                Stage::Transmission(0),
                true,
            ),
            (features.transparent, Stage::Transparent, false),
            (features.linear, Stage::LinearOverlay, false),
            (features.depth_overlay, Stage::DepthOverlay, false),
        ] {
            if !enabled {
                continue;
            }
            if stage == Stage::DepthSnapshot {
                let d = descriptor(
                    TextureFormat::Depth32Float,
                    &[
                        TextureUsage::CopyDestination,
                        TextureUsage::Sampled,
                        TextureUsage::DepthAttachment,
                    ],
                );
                let h = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
                let p = pass(&mut graph, &mut stages, stage)?;
                graph.read_texture(p, depth, depth_desc.binding(TextureUsage::CopySource))?;
                let h = graph.write_texture(
                    p,
                    h,
                    d.binding(TextureUsage::CopyDestination),
                    WriteMode::Discard,
                )?;
                overlay_depth = Some((h, d));
                continue;
            }
            if stage == Stage::DepthOverlay {
                let (h, d) = overlay_depth
                    .as_ref()
                    .expect("depth snapshot precedes overlay");
                if features.heat {
                    // Persistent optical targets have independent, optional view leases.
                    let projected = descriptor(
                        TextureFormat::R16Float,
                        &[TextureUsage::ColorAttachment, TextureUsage::Sampled],
                    );
                    let field =
                        graph.texture(projected.clone(), ResourceLifetime::Persistent, false)?;
                    let project = pass(&mut graph, &mut stages, Stage::HeatProject)?;
                    graph.read_texture(project, *h, d.binding(TextureUsage::Sampled))?;
                    let field = graph.write_texture(
                        project,
                        field,
                        projected.binding(TextureUsage::ColorAttachment),
                        WriteMode::Discard,
                    )?;
                    let background = descriptor(
                        TextureFormat::Rgba16Float,
                        &[TextureUsage::CopyDestination, TextureUsage::Sampled],
                    );
                    let frozen =
                        graph.texture(background.clone(), ResourceLifetime::Persistent, false)?;
                    let snapshot = pass(&mut graph, &mut stages, Stage::HeatSnapshot)?;
                    graph.read_texture(
                        snapshot,
                        hdr,
                        hdr_desc.binding(TextureUsage::CopySource),
                    )?;
                    let frozen = graph.write_texture(
                        snapshot,
                        frozen,
                        background.binding(TextureUsage::CopyDestination),
                        WriteMode::Discard,
                    )?;
                    let warp = pass(&mut graph, &mut stages, Stage::HeatRefract)?;
                    graph.read_texture(warp, *h, d.binding(TextureUsage::Sampled))?;
                    graph.read_texture(warp, field, projected.binding(TextureUsage::Sampled))?;
                    graph.read_texture(warp, frozen, background.binding(TextureUsage::Sampled))?;
                    hdr = graph.write_texture(
                        warp,
                        hdr,
                        hdr_desc.binding(TextureUsage::ColorAttachment),
                        WriteMode::Preserve,
                    )?;
                }
                let p = pass(&mut graph, &mut stages, stage)?;
                graph.read_texture(p, *h, d.binding(TextureUsage::Sampled))?;
                // Smoke lighting is encoded inside the overlay, after the depth passes.
                for (map, desc) in &shadows {
                    graph.read_texture(p, *map, desc.binding(TextureUsage::Sampled))?;
                }
                hdr = graph.write_texture(
                    p,
                    hdr,
                    hdr_desc.binding(TextureUsage::ColorAttachment),
                    WriteMode::Preserve,
                )?;
                continue;
            }
            if matches!(stage, Stage::Transmission(_) | Stage::Fluid) {
                let mut color_desc = hdr_desc.clone();
                if features.transmission_count > 0 || features.fluid_mips {
                    color_desc.mip_levels =
                        32 - features.size.0.max(features.size.1).leading_zeros();
                }
                color_desc.usages.insert(TextureUsage::CopyDestination);
                let mut copied_depth_desc = depth_desc.clone();
                copied_depth_desc
                    .usages
                    .insert(TextureUsage::CopyDestination);
                copied_depth_desc.usages.insert(TextureUsage::Sampled);
                let (color, copied_depth) = if let Some(pair) = frozen.take() {
                    pair
                } else {
                    let color =
                        graph.texture(color_desc.clone(), ResourceLifetime::Transient, false)?;
                    let z = graph.texture(
                        copied_depth_desc.clone(),
                        ResourceLifetime::Transient,
                        false,
                    )?;
                    transmission_resources.extend([color.resource_index(), z.resource_index()]);
                    (color, z)
                };
                let snapshot = if stage == Stage::Fluid && !features.fluid_mips {
                    Stage::FluidBaseSnapshot
                } else {
                    Stage::OpaqueSnapshot
                };
                let copy = pass(&mut graph, &mut stages, snapshot)?;
                graph.read_texture(copy, hdr, hdr_desc.binding(TextureUsage::CopySource))?;
                graph.read_texture(copy, depth, depth_desc.binding(TextureUsage::CopySource))?;
                let color = graph.write_texture(
                    copy,
                    color,
                    color_desc.binding(TextureUsage::CopyDestination),
                    WriteMode::Discard,
                )?;
                let copied_depth = graph.write_texture(
                    copy,
                    copied_depth,
                    copied_depth_desc.binding(TextureUsage::CopyDestination),
                    WriteMode::Discard,
                )?;
                if stage == Stage::Fluid {
                    frozen = Some((color, copied_depth));
                    let p = pass(&mut graph, &mut stages, stage)?;
                    graph.read_texture(p, color, color_desc.binding(TextureUsage::Sampled))?;
                    graph.read_texture(
                        p,
                        copied_depth,
                        copied_depth_desc.binding(TextureUsage::Sampled),
                    )?;
                    hdr = graph.write_texture(
                        p,
                        hdr,
                        hdr_desc.binding(TextureUsage::ColorAttachment),
                        WriteMode::Preserve,
                    )?;
                    depth = graph.write_texture(
                        p,
                        depth,
                        depth_desc.binding(TextureUsage::DepthAttachment),
                        WriteMode::Preserve,
                    )?;
                    continue;
                }
                let mut back_depth = graph.texture(
                    copied_depth_desc.clone(),
                    ResourceLifetime::Transient,
                    false,
                )?;
                transmission_resources.push(back_depth.resource_index());
                for index in 0..features.transmission_count {
                    let p = pass(&mut graph, &mut stages, Stage::TransmissionBackface(index))?;
                    back_depth = graph.write_texture(
                        p,
                        back_depth,
                        copied_depth_desc.binding(TextureUsage::DepthAttachment),
                        WriteMode::Discard,
                    )?;
                    let p = pass(&mut graph, &mut stages, Stage::Transmission(index))?;
                    graph.read_texture(p, color, color_desc.binding(TextureUsage::Sampled))?;
                    graph.read_texture(
                        p,
                        copied_depth,
                        copied_depth_desc.binding(TextureUsage::Sampled),
                    )?;
                    graph.read_texture(
                        p,
                        back_depth,
                        copied_depth_desc.binding(TextureUsage::Sampled),
                    )?;
                    hdr = graph.write_texture(
                        p,
                        hdr,
                        hdr_desc.binding(TextureUsage::ColorAttachment),
                        WriteMode::Preserve,
                    )?;
                    depth = graph.write_texture(
                        p,
                        depth,
                        depth_desc.binding(TextureUsage::DepthAttachment),
                        WriteMode::Preserve,
                    )?;
                }
                continue;
            }
            let p = pass(&mut graph, &mut stages, stage)?;
            if matches!(stage, Stage::Opaque | Stage::Transparent | Stage::Grid) {
                for (h, d) in &shadows {
                    graph.read_texture(p, *h, d.binding(TextureUsage::Sampled))?;
                }
            }
            hdr = graph.write_texture(
                p,
                hdr,
                hdr_desc.binding(TextureUsage::ColorAttachment),
                WriteMode::Preserve,
            )?;
            if writes_depth {
                depth = graph.write_texture(
                    p,
                    depth,
                    depth_desc.binding(TextureUsage::DepthAttachment),
                    WriteMode::Preserve,
                )?;
            } else {
                graph.read_texture(p, depth, depth_desc.binding(TextureUsage::DepthAttachment))?;
            }
        }
        if features.bloom {
            let mut d = descriptor(
                TextureFormat::Rgba16Float,
                &[TextureUsage::ColorAttachment, TextureUsage::Sampled],
            );
            d.extent.width = d.extent.width.div_ceil(2);
            d.extent.height = d.extent.height.div_ceil(2);
            let half = graph.texture(d.clone(), ResourceLifetime::Persistent, false)?;
            let down = pass(&mut graph, &mut stages, Stage::BloomDownsample)?;
            graph.read_texture(down, hdr, hdr_desc.binding(TextureUsage::Sampled))?;
            let half = graph.write_texture(
                down,
                half,
                d.binding(TextureUsage::ColorAttachment),
                WriteMode::Discard,
            )?;
            let up = pass(&mut graph, &mut stages, Stage::BloomUpsample)?;
            graph.read_texture(up, half, d.binding(TextureUsage::Sampled))?;
            hdr = graph.write_texture(
                up,
                hdr,
                hdr_desc.binding(TextureUsage::ColorAttachment),
                WriteMode::Preserve,
            )?;
        }
        let mut selection = None;
        if features.selection {
            let d = descriptor(
                TextureFormat::Rgba8Unorm,
                &[TextureUsage::ColorAttachment, TextureUsage::Sampled],
            );
            let mask = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let horizontal = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let p = pass(&mut graph, &mut stages, Stage::SelectionMask)?;
            graph.read_texture(p, depth, depth_desc.binding(TextureUsage::DepthAttachment))?;
            let mask = graph.write_texture(
                p,
                mask,
                d.binding(TextureUsage::ColorAttachment),
                WriteMode::Discard,
            )?;
            let p = pass(&mut graph, &mut stages, Stage::SelectionFilter)?;
            graph.read_texture(p, mask, d.binding(TextureUsage::Sampled))?;
            let horizontal = graph.write_texture(
                p,
                horizontal,
                d.binding(TextureUsage::ColorAttachment),
                WriteMode::Discard,
            )?;
            selection = Some((mask, horizontal, d));
        }
        let aa = if features.split_aa {
            let d = descriptor(
                TextureFormat::Rgba16Float,
                &[TextureUsage::ColorAttachment, TextureUsage::Sampled],
            );
            let image = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let p = pass(&mut graph, &mut stages, Stage::Tonemap)?;
            graph.read_texture(p, hdr, hdr_desc.binding(TextureUsage::Sampled))?;
            let image = graph.write_texture(
                p,
                image,
                d.binding(TextureUsage::ColorAttachment),
                WriteMode::Discard,
            )?;
            Some((image, d))
        } else {
            None
        };
        let p = pass(&mut graph, &mut stages, Stage::Display)?;
        if let Some((image, d)) = &aa {
            graph.read_texture(p, *image, d.binding(TextureUsage::Sampled))?;
        } else {
            graph.read_texture(p, hdr, hdr_desc.binding(TextureUsage::Sampled))?;
        }
        output = graph.write_texture(
            p,
            output,
            out_desc.binding(TextureUsage::ColorAttachment),
            WriteMode::Discard,
        )?;
        if let Some((mask, horizontal, d)) = selection {
            let p = pass(&mut graph, &mut stages, Stage::SelectionComposite)?;
            graph.read_texture(p, mask, d.binding(TextureUsage::Sampled))?;
            graph.read_texture(p, horizontal, d.binding(TextureUsage::Sampled))?;
            output = graph.write_texture(
                p,
                output,
                out_desc.binding(TextureUsage::ColorAttachment),
                WriteMode::Preserve,
            )?;
        }
        if features.gizmo {
            let p = pass(&mut graph, &mut stages, Stage::Gizmo)?;
            output = graph.write_texture(
                p,
                output,
                out_desc.binding(TextureUsage::ColorAttachment),
                WriteMode::Preserve,
            )?;
        }
        graph.present(output)?;
        Ok(Self {
            features,
            compiled: graph.compile()?,
            stages,
            aa_resource: aa.map(|(h, _)| h.resource_index()),
            shadow_resources: shadows.iter().map(|(h, _)| h.resource_index()).collect(),
            transmission_resources,
            overlay_depth_resource: overlay_depth.map(|(h, _)| h.resource_index()),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn features() -> Features {
        Features {
            size: (64, 64),
            shadows: Default::default(),
            background: false,
            opaque: false,
            grid: false,
            fluid_snapshot: false,
            fluid_mips: false,
            transmission_count: 0,
            transparent: false,
            linear: false,
            depth_overlay: false,
            selection: false,
            gizmo: false,
            split_aa: false,
            heat: false,
            bloom: false,
        }
    }
    #[test]
    fn disabled_features_have_no_pass_or_target() {
        let g = ViewGraph::compile(features()).unwrap();
        assert_eq!(
            g.stages().collect::<Vec<_>>(),
            [Stage::Clear, Stage::Display]
        );
        assert_eq!(g.compiled.transient_slots.len(), 2);
    }
    #[test]
    fn split_display_preserves_hdr_until_tonemap_and_charges_both_images() {
        let g = ViewGraph::compile(Features {
            split_aa: true,
            ..features()
        })
        .unwrap();
        assert_eq!(
            g.stages().collect::<Vec<_>>(),
            [Stage::Clear, Stage::Tonemap, Stage::Display]
        );
        assert_eq!(g.target_bytes(), [32768, 16384, 0, 0, 0, 32768]);
    }
    #[test]
    fn full_graph_orders_actual_stages_and_retains_mask() {
        let g = ViewGraph::compile(Features {
            background: true,
            opaque: true,
            grid: true,
            transparent: true,
            linear: true,
            selection: true,
            gizmo: true,
            ..features()
        })
        .unwrap();
        assert_eq!(
            g.stages().collect::<Vec<_>>(),
            [
                Stage::Clear,
                Stage::Background,
                Stage::Opaque,
                Stage::Grid,
                Stage::Transparent,
                Stage::LinearOverlay,
                Stage::SelectionMask,
                Stage::SelectionFilter,
                Stage::Display,
                Stage::SelectionComposite,
                Stage::Gizmo
            ]
        );
        assert_eq!(g.compiled.transient_slots.len(), 4);
    }
    #[test]
    fn transmission_captures_opaque_layer_and_accounts_every_mip() {
        let g = ViewGraph::compile(Features {
            size: (5, 3),
            opaque: true,
            transmission_count: 1,
            transparent: true,
            ..features()
        })
        .unwrap();
        assert_eq!(
            g.stages().collect::<Vec<_>>(),
            [
                Stage::Clear,
                Stage::Opaque,
                Stage::OpaqueSnapshot,
                Stage::TransmissionBackface(0),
                Stage::Transmission(0),
                Stage::Transparent,
                Stage::Display
            ]
        );
        // 5x3 + 2x1 + 1x1 half-float color, plus two full-size f32 depth targets.
        assert_eq!(
            g.target_bytes(),
            [
                5 * 3 * 8,
                5 * 3 * 4,
                0,
                (5 * 3 + 2 + 1) * 8 + 5 * 3 * 4 * 2,
                0,
                0
            ]
        );
        assert_eq!(g.transmission_resources.len(), 3);
    }
    #[test]
    fn water_reuses_the_snapshot_pair_before_the_overlay_and_glass() {
        let mut f = Features {
            fluid_snapshot: true,
            depth_overlay: true,
            opaque: true,
            ..features()
        };
        let g = ViewGraph::compile(f).unwrap();
        assert_eq!(g.target_bytes()[3], 64 * 64 * 12);
        assert_eq!(
            g.stages().collect::<Vec<_>>(),
            [
                Stage::Clear,
                Stage::Opaque,
                Stage::FluidBaseSnapshot,
                Stage::Fluid,
                Stage::DepthSnapshot,
                Stage::DepthOverlay,
                Stage::Display
            ]
        );
        f.transmission_count = 1;
        let combined = ViewGraph::compile(f).unwrap();
        assert_eq!(
            combined.stages().collect::<Vec<_>>(),
            [
                Stage::Clear,
                Stage::Opaque,
                Stage::FluidBaseSnapshot,
                Stage::Fluid,
                Stage::DepthSnapshot,
                Stage::OpaqueSnapshot,
                Stage::TransmissionBackface(0),
                Stage::Transmission(0),
                Stage::DepthOverlay,
                Stage::Display
            ]
        );
        f.fluid_snapshot = false;
        assert_eq!(
            combined.target_bytes(),
            ViewGraph::compile(f).unwrap().target_bytes()
        );
    }
    #[test]
    fn sampled_depth_is_frozen_before_transmission_and_never_attached_by_overlay() {
        let g = ViewGraph::compile(Features {
            opaque: true,
            depth_overlay: true,
            transmission_count: 1,
            transparent: true,
            ..features()
        })
        .unwrap();
        let stages = g.stages().collect::<Vec<_>>();
        let index = |stage| stages.iter().position(|s| *s == stage).unwrap();
        assert!(index(Stage::Opaque) < index(Stage::DepthSnapshot));
        assert!(index(Stage::DepthSnapshot) < index(Stage::Transmission(0)));
        assert!(index(Stage::Transparent) < index(Stage::DepthOverlay));
        assert!(index(Stage::DepthOverlay) < index(Stage::Display));
        assert_eq!(g.target_bytes()[4], 64 * 64 * 4);
        assert_eq!(ViewGraph::compile(features()).unwrap().target_bytes()[4], 0);
    }
    #[test]
    fn fire_optics_freeze_before_volumes_and_bloom_before_tonemap() {
        let graph = ViewGraph::compile(Features {
            size: (127, 65),
            opaque: true,
            depth_overlay: true,
            heat: true,
            bloom: true,
            split_aa: true,
            selection: true,
            gizmo: true,
            ..features()
        })
        .unwrap();
        let stages: Vec<_> = graph.stages().collect();
        let index = |s| stages.iter().position(|stage| *stage == s).unwrap();
        for pair in [
            Stage::DepthSnapshot,
            Stage::HeatProject,
            Stage::HeatRefract,
            Stage::DepthOverlay,
            Stage::BloomDownsample,
            Stage::BloomUpsample,
            Stage::Tonemap,
            Stage::Display,
            Stage::SelectionComposite,
            Stage::Gizmo,
        ]
        .windows(2)
        {
            assert!(index(pair[0]) < index(pair[1]), "{stages:?}");
        }
        assert!(index(Stage::HeatSnapshot) < index(Stage::HeatRefract));
        assert!(
            graph
                .compiled
                .resources
                .iter()
                .any(|r| matches!(&r.descriptor,
            ResourceDescriptor::Texture(t) if t.extent.width == 64 && t.extent.height == 33
                && r.lifetime == ResourceLifetime::Persistent))
        );
    }

    #[test]
    fn time_and_camera_are_not_graph_inputs() {
        let a = ViewGraph::compile(features()).unwrap();
        let b = ViewGraph::compile(features()).unwrap();
        assert_eq!(a.compiled.signature, b.compiled.signature);
        assert_ne!(
            a.compiled.signature,
            ViewGraph::compile(Features {
                grid: true,
                ..features()
            })
            .unwrap()
            .compiled
            .signature
        );
    }
    #[test]
    fn shadow_target_is_only_kept_when_a_lit_draw_consumes_it() {
        let off = ViewGraph::compile(features()).unwrap();
        let on = ViewGraph::compile(Features {
            opaque: true,
            shadows: ShadowMaps {
                directional: 512,
                ..Default::default()
            },
            ..features()
        })
        .unwrap();
        assert_eq!(on.stages().next(), Some(Stage::ShadowDepth));
        assert_eq!(
            on.compiled.transient_slots.len(),
            off.compiled.transient_slots.len() + 1
        );
        assert_eq!(on.target_bytes(), off.target_bytes());
    }
    #[test]
    fn smoke_without_geometry_needs_no_depth_pass() {
        let graph = ViewGraph::compile(Features {
            opaque: true,
            shadows: ShadowMaps {
                points: 1,
                smoke: 2,
                ..Default::default()
            },
            ..features()
        })
        .unwrap();
        assert_eq!(graph.stages().next(), Some(Stage::SmokeDensity));
        assert!(
            !graph
                .stages()
                .any(|s| matches!(s, Stage::ShadowDepth | Stage::PointShadowDepth))
        );
        assert!(graph.compiled.transient_slots.iter().any(|slot| matches!(
            &slot.descriptor,
            ResourceDescriptor::Texture(t) if t.format==TextureFormat::R16Float
                && t.extent.layers == 2*SMOKE_EDGE && t.extent.width == SMOKE_EDGE
                && t.usages.contains(&TextureUsage::Storage) && t.usages.contains(&TextureUsage::Sampled)
        )));
        assert_eq!(graph.features.shadows.bytes(), 1024 * 1024 + 4);
    }

    #[test]
    fn point_shadow_layers_are_independent_of_the_main_light() {
        let base = ViewGraph::compile(features()).unwrap();
        for directional in [0, 2048] {
            let graph = ViewGraph::compile(Features {
                opaque: true,
                shadows: ShadowMaps {
                    directional,
                    points: 2,
                    point_size: 256,
                    smoke: 2,
                },
                ..features()
            })
            .unwrap();
            let stages = graph.stages().collect::<Vec<_>>();
            assert_eq!(stages.contains(&Stage::ShadowDepth), directional != 0);
            assert_eq!(
                stages[usize::from(directional != 0)],
                Stage::PointShadowDepth
            );
            assert!(stages.contains(&Stage::SmokeDensity));
            assert_eq!(graph.target_bytes(), base.target_bytes());
            assert!(graph.compiled.transient_slots.iter().any(|slot| matches!(
                &slot.descriptor,
                ResourceDescriptor::Texture(t) if t.extent.layers == 12 && t.extent.width == 256
            )));
        }
    }
}
