//! Presentation-only cues. Scrubs and single-frame steps never enter the GPU playback interval.
use asset_preview::effect_document::EffectDocument;
use cell_3d::effects::FireCue;

fn cues(effect: &EffectDocument) -> impl Iterator<Item = &FireCue> {
    effect
        .particle_preview_asset()
        .into_iter()
        .flat_map(move |asset| {
            asset
                .systems
                .iter()
                .enumerate()
                .filter_map(move |(index, system)| {
                    let cue = system.fire()?.cue.as_ref()?;
                    (system.enabled && effect.fire_view_state(index)?.0).then_some(cue)
                })
        })
}

pub(crate) fn tick(effect: &EffectDocument) -> Option<f64> {
    let duration = effect.particle_preview_asset()?.duration_ticks;
    Some((effect.particle_phase() * f64::from(duration) + 1e-8).floor())
}

pub(crate) fn label(effect: &EffectDocument) -> Option<&str> {
    let now = tick(effect)?;
    cues(effect)
        .find(|cue| {
            f64::from(cue.tick) <= now
                && now < f64::from(cue.tick.saturating_add(cue.duration_ticks))
        })
        .map(|cue| cue.label.as_str())
}

fn crossed(before: f64, after: f64, tick: u32) -> bool {
    let at = f64::from(tick);
    if tick == 0 {
        // Fire on the first advancing interval, including after a reset.
        before == 0. && after > 0. || after < before && after > 0.
    } else if after < before {
        at > before || at <= after
    } else {
        before < at && at <= after
    }
}

pub(crate) fn volume(effect: &EffectDocument, before: f64) -> Option<f32> {
    let after = tick(effect)?;
    if before == after {
        return None;
    }
    cues(effect)
        .filter(|cue| cue.volume > 0. && crossed(before, after, cue.tick))
        .map(|cue| cue.volume)
        .reduce(f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crossing_is_once_even_when_presentation_stalls_or_loops() {
        assert!(!crossed(457., 457., 458));
        assert!(crossed(457., 459., 458));
        assert!(!crossed(458., 458., 458));
        assert!(!crossed(458., 460., 458));
        assert!(!crossed(958., 0., 458));
        assert!(crossed(958., 0., 959));
        assert!(crossed(0., 2., 0));
        assert!(!crossed(0., 0., 0));
    }

    #[test]
    fn discharge_decodes_as_a_short_mono_clip() {
        let clip = cell_audio::decode_clip(super::super::synthesis::arc_wav().into()).unwrap();
        assert_eq!(clip.metadata.channels, 1);
        assert!((clip.metadata.duration_seconds - 0.19).abs() < 0.001);
    }
}
