//! Static Host profile isolation. No engine, process or browser is required.
#[path = "support/host_faults.rs"]
mod faults;
use cell_blueprint_function_wasm::{ValidatedModule, section::*};
#[test]
fn explicit_profile_requires_its_own_step_export_and_exact_progress_contract() {
    let module = faults::module("ok");
    assert_eq!(module.section().profile, HOST_TASK_PROFILE);
    assert!(ValidatedModule::validate(faults::bytes("old_export").into()).is_err());
    let mut section = module.section().clone();
    section.library.functions[0].capabilities.clear();
    section.entries[0].contract_digest =
        cell_blueprint_function::contract_digest(&section.library, &section.entries[0].function_id)
            .unwrap();
    assert!(section.validate().is_err());
    for profile in [PROFILE, TYPED_PROFILE, BUFFER_PROFILE] {
        let mut section = module.section().clone();
        section.profile = profile.into();
        assert!(
            section.validate().is_err(),
            "old profile must reject progress capability"
        );
    }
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
        .is_ok()
    );
}

#[test]
fn exact_reply_reader_rejects_a_large_wrong_frame_before_reading_any_body() {
    use cell_blueprint_function_wasm::process_protocol as p;
    let nonce = [6; 16];
    let header = p::header(p::Kind::Module, nonce, p::MAX_MODULE).unwrap();
    let error = p::read_fixed::<48>(&header[..], p::Kind::HostReply, nonce).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    let mut frame = Vec::new();
    p::write_frame(&mut frame, p::Kind::HostReply, nonce, &[0; 48]).unwrap();
    assert_eq!(
        p::read_fixed::<48>(&frame[..], p::Kind::HostReply, nonce).unwrap(),
        [0; 48]
    );
    assert!(p::read_fixed::<48>(&frame[..], p::Kind::HostReply, [7; 16]).is_err());
}
