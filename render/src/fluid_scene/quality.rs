//! View policy applies only to the frozen draw. Never rewrite the author document.
use super::simulation::Request;
use cell_3d::{
    display::QualityProfile,
    effects::{FluidDraw, MAX_FLUID_TRACERS},
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limits {
    resolution: u32,
    tracers: u32,
    notice: Option<&'static str>,
}

impl Limits {
    pub(super) fn for_view(profile: QualityProfile, web: bool) -> Self {
        match profile {
            QualityProfile::Low => Self {
                resolution: 64,
                tracers: 128,
                notice: Some("浅水低档 · 最高 64² / 128 个示踪粒子 · 关闭折射"),
            },
            _ if web => Self {
                resolution: 128,
                tracers: 384,
                notice: Some("Web 浅水上限 · 128² / 384 个示踪粒子"),
            },
            QualityProfile::Balanced => Self {
                resolution: 128,
                tracers: 512,
                notice: Some("浅水平衡档 · 最高 128² / 512 个示踪粒子"),
            },
            QualityProfile::High => Self {
                resolution: 256,
                tracers: MAX_FLUID_TRACERS,
                notice: None,
            },
        }
    }

    /// Fast path keeps all authored Arcs and requires no additional allocation.
    pub(super) fn apply<'a>(
        self,
        requests: &mut [Request<'a>],
        replacements: &'a mut [Option<FluidDraw>; super::MAX_SCENE_FLUID_SYSTEMS],
    ) -> Option<&'static str> {
        let mut notice = None;
        for ((_, draw), slot) in requests.iter_mut().zip(replacements) {
            let def = &draw.definition;
            if def.resolution > self.resolution || def.tracer_count > self.tracers {
                let reduced = slot.insert((*draw).clone());
                let def = Arc::make_mut(&mut reduced.definition);
                def.resolution = def.resolution.min(self.resolution);
                def.tracer_count = def.tracer_count.min(self.tracers);
                *draw = reduced;
                notice = self.notice;
            }
        }
        notice
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::{
        asset::LocalId,
        effects::{EffectTransform, FluidPreset},
    };

    #[test]
    fn lowering_quality_is_view_local_and_keeps_identity_and_requested_time() {
        let mut definition = FluidPreset::Baffle.build();
        definition.resolution = 256;
        definition.tracer_count = 1024;
        let full = FluidDraw {
            system: LocalId::new("current").unwrap(),
            definition: Arc::new(definition),
            local_to_world: EffectTransform::default().matrix(),
            local_wind: Default::default(),
            seed: 17,
            tint: [1.; 4],
            phase_ticks: 253.,
            cycle: 4,
        };
        let mut small = full.clone();
        Arc::make_mut(&mut small.definition).resolution = 64;
        Arc::make_mut(&mut small.definition).tracer_count = 0;
        for (profile, web, n, tracers) in [
            (QualityProfile::High, false, 256, 1024),
            (QualityProfile::Balanced, false, 128, 512),
            (QualityProfile::Low, false, 64, 128),
            (QualityProfile::High, true, 128, 384),
            (QualityProfile::Balanced, true, 128, 384),
            (QualityProfile::Low, true, 64, 128),
        ] {
            let mut scratch = Default::default();
            let mut inputs = [(10, &full), (20, &small), (30, &full)];
            let warning = Limits::for_view(profile, web).apply(&mut inputs, &mut scratch);
            assert_eq!(warning.is_some(), n < 256);
            assert!(std::ptr::eq(inputs[1].1, &small));
            for (instance, draw) in [inputs[0], inputs[2]] {
                assert!(instance == 10 || instance == 30);
                assert_eq!(
                    (draw.definition.resolution, draw.definition.tracer_count),
                    (n, tracers)
                );
                assert_eq!((draw.cycle, draw.phase_ticks, draw.seed), (4, 253., 17));
            }
        }
        assert_eq!(
            (full.definition.resolution, full.definition.tracer_count),
            (256, 1024)
        );
    }
}
