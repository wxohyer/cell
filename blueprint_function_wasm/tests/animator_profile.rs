#[path = "support/animator_faults.rs"]
mod faults;
use cell_blueprint_function_wasm::{ValidatedModule, section::*};
#[test]
fn animator_profile_is_explicit_and_cannot_use_progress_or_old_codecs() {
    let module = faults::module("read");
    assert_eq!(module.section().profile, ANIMATOR_TASK_PROFILE);
    assert!(ValidatedModule::validate(faults::bytes("old_export").into()).is_err());
    let spec = &module.section().library.functions[0];
    assert!(
        cell_blueprint_function::wire::encode_request(
            spec,
            &Default::default(),
            Default::default()
        )
        .is_err()
    );
    assert!(
        cell_blueprint_function::host_task::encode_request(
            spec,
            &Default::default(),
            Default::default()
        )
        .is_err()
    );
    for profile in [
        PROFILE,
        TYPED_PROFILE,
        BUFFER_PROFILE,
        HOST_TASK_PROFILE,
        PUBLIC_NUMBER_TASK_PROFILE,
    ] {
        let mut section = module.section().clone();
        section.profile = profile.into();
        assert!(section.validate().is_err());
    }
}
