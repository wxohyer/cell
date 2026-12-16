//! Ignition text is independent of the effect soundtrack.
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

fn tick(effect: &EffectDocument) -> Option<f64> {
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
