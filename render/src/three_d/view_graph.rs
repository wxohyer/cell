//! Executable feature template consumed by StaticSceneView; no camera/time in graph structure.
use crate::graph::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    ShadowDepth,
    Clear,
    Background,
    Opaque,
    Grid,
    Transparent,
    LinearOverlay,
    SelectionMask,
    SelectionFilter,
    Display,
    SelectionComposite,
    Gizmo,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Features {
    pub size: (u32, u32),
    pub shadow_resolution: Option<u32>,
    pub background: bool,
    pub opaque: bool,
    pub grid: bool,
    pub transparent: bool,
    pub linear: bool,
    pub selection: bool,
    pub gizmo: bool,
}
pub(super) struct ViewGraph {
    pub features: Features,
    pub compiled: CompiledGraph,
    stages: Vec<Stage>,
    shadow_resource: Option<usize>,
}
impl ViewGraph {
    pub fn stages(&self) -> impl Iterator<Item = Stage> + '_ {
        self.compiled
            .passes
            .iter()
            .map(|p| self.stages[p.id.index()])
    }
    /// Exact allocation groups consumed by the view target adapter. Only compiled slots count.
    pub fn target_bytes(&self) -> [u64; 3] {
        let mut bytes = [0; 3];
        for slot in &self.compiled.transient_slots {
            if self
                .shadow_resource
                .is_some_and(|r| slot.resources.contains(&r))
            {
                continue;
            }
            let ResourceDescriptor::Texture(d) = &slot.descriptor else {
                unreachable!("view targets are textures")
            };
            let (group, pixel_bytes) = match d.format {
                TextureFormat::Rgba16Float => (0, 8),
                TextureFormat::Depth32Float => (1, 4),
                TextureFormat::Rgba8Unorm => (2, 4),
                _ => unreachable!("unsupported view target"),
            };
            bytes[group] += u64::from(d.extent.width) * u64::from(d.extent.height) * pixel_bytes;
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
            &[TextureUsage::DepthAttachment],
        );
        let out_desc = descriptor(
            TextureFormat::Rgba8UnormSrgb,
            &[TextureUsage::ColorAttachment, TextureUsage::Present],
        );
        let mut hdr = graph.texture(hdr_desc.clone(), ResourceLifetime::Transient, false)?;
        let mut depth = graph.texture(depth_desc.clone(), ResourceLifetime::Transient, false)?;
        let mut output = graph.texture(out_desc.clone(), ResourceLifetime::External, false)?;
        let shadow = if let Some(resolution) = features.shadow_resolution {
            let mut d = depth_desc.clone();
            d.extent.width = resolution;
            d.extent.height = resolution;
            d.usages.insert(TextureUsage::Sampled);
            let h = graph.texture(d.clone(), ResourceLifetime::Transient, false)?;
            let p = pass(&mut graph, &mut stages, Stage::ShadowDepth)?;
            Some((
                graph.write_texture(
                    p,
                    h,
                    d.binding(TextureUsage::DepthAttachment),
                    WriteMode::Discard,
                )?,
                d,
            ))
        } else {
            None
        };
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
        for (enabled, stage, writes_depth) in [
            (features.background, Stage::Background, false),
            (features.opaque, Stage::Opaque, true),
            (features.grid, Stage::Grid, false),
            (features.transparent, Stage::Transparent, false),
            (features.linear, Stage::LinearOverlay, false),
        ] {
            if !enabled {
                continue;
            }
            let p = pass(&mut graph, &mut stages, stage)?;
            if matches!(stage, Stage::Opaque | Stage::Transparent) {
                if let Some((h, d)) = &shadow {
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
        let p = pass(&mut graph, &mut stages, Stage::Display)?;
        graph.read_texture(p, hdr, hdr_desc.binding(TextureUsage::Sampled))?;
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
            shadow_resource: shadow.map(|(h, _)| h.resource_index()),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn features() -> Features {
        Features {
            size: (64, 64),
            shadow_resolution: None,
            background: false,
            opaque: false,
            grid: false,
            transparent: false,
            linear: false,
            selection: false,
            gizmo: false,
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
            shadow_resolution: Some(512),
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
}
