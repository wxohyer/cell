//! Typed and legacy Host seek share the same actual Animator and atomic sampler.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};

fn driver() -> (RuntimeSceneState, ProjectedComponentId) {
    let fixture = crate::scene_effects::tests::fixture(true, true);
    let state = RuntimeSceneState::new(Arc::new(fixture.snapshot)).unwrap();
    let id = *state.animators.keys().next().unwrap();
    (state, id)
}

#[test]
fn typed_seek_and_original_seek_match_real_phase_and_preserve_playback_metadata() {
    let (mut typed, id) = driver();
    typed.advance(8.25).unwrap();
    let mut legacy = typed.clone();
    let original = typed.animator(id).unwrap().clone();
    for value in [0., 0.5, 8.] {
        assert!(typed.animator_seek_checked(id, value).unwrap());
        assert!(legacy.animator_seek(id, value).unwrap());
        assert_eq!(typed.animator(id), legacy.animator(id));
        let actual = typed.animator(id).unwrap();
        assert_eq!(actual.sample().seconds, value);
        assert_eq!(actual.sample().cycles, original.sample().cycles);
        assert_eq!(actual.state(), original.state());
        assert_eq!(actual.speed(), original.speed());
        assert_eq!(actual.looping(), original.looping());
        assert_eq!(typed.sample_epoch(), legacy.sample_epoch());
        assert_eq!(typed.projection(), legacy.projection());
    }
    typed.advance(0.25).unwrap();
    assert_eq!(typed.animator(id).unwrap().sample().seconds, 0.25);
    assert_eq!(
        typed.animator(id).unwrap().sample().cycles,
        original.sample().cycles + 1
    );
}

#[test]
fn typed_seek_rejects_range_nonfinite_missing_and_epoch_budget_without_partial_state() {
    let (mut state, id) = driver();
    state.advance(0.25).unwrap();
    for value in [-1., 8.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let before = state.animator(id).unwrap().sample();
        let projection = state.projection().clone();
        let epoch = state.sample_epoch();
        assert!(matches!(
            state.animator_seek_checked(id, value),
            Err(RuntimeAnimatorSeekError::Asset(
                cell_3d::asset::AssetError::Invalid(_)
            ))
        ));
        assert_eq!(state.animator(id).unwrap().sample(), before);
        assert_eq!(state.projection(), &projection);
        assert_eq!(state.sample_epoch(), epoch);
    }
    let before = state.animator(id).unwrap().sample();
    let missing = ProjectedComponentId::Author(SystemIdGenerator.generate());
    assert!(matches!(
        state.animator_seek_checked(missing, 0.5),
        Err(RuntimeAnimatorSeekError::Unavailable)
    ));
    state.sample_epoch = u64::MAX;
    assert!(matches!(
        state.animator_seek_checked(id, 0.5),
        Err(RuntimeAnimatorSeekError::SampleEpoch)
    ));
    assert_eq!(state.animator(id).unwrap().sample(), before);
    assert_eq!(state.sample_epoch(), u64::MAX);
}
