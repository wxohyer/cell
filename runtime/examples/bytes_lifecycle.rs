//! Run the real Runtime ownership boundary without an Editor or guest backend.
use cell_runtime::{NullHost, OwnerKind, RunSession};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut run = RunSession::new(Default::default(), Default::default())?;
    let mut host = NullHost;
    let owner = run.create_owner(OwnerKind::Ui, None)?;
    let other = run.create_owner(OwnerKind::Ui, None)?;
    run.mount_owner(owner, &mut host)?;
    run.mount_owner(other, &mut host)?;
    let source = vec![0x5a; 8 * 1024 * 1024];
    let lease = run.bytes_input(owner, &source)?;
    drop(source);
    let alias = lease.clone();
    let pin = run.pin_bytes(owner, &lease)?;
    assert!(run.pin_bytes(other, &lease).is_err());
    let shared = run.bytes_observation();
    assert_eq!(shared.resident_bytes, 8 * 1024 * 1024);
    assert_eq!(shared.objects, 1);
    run.close_owner(owner, &mut host)?;
    assert!(run.pin_bytes(owner, &lease).is_err());
    drop(lease);
    drop(alias);
    let retained = run.bytes_observation();
    assert_eq!(retained.resident_bytes, 8 * 1024 * 1024);
    assert_eq!(retained.leases, 0);
    assert_eq!(retained.pins, 1);
    assert!(pin.as_slice().iter().all(|byte| *byte == 0x5a));
    drop(pin);
    let released = run.bytes_observation();
    assert_eq!(released.resident_bytes, 0);
    assert_eq!(released.objects, 0);
    assert_eq!(released.staging_bytes, 0);
    assert_eq!(released.copy_bytes, 0);
    run.stop(&mut host);
    println!(
        "{{\"passed\":true,\"input_bytes\":8388608,\"shared_entities\":{},\"retired_pinned_bytes\":{},\"resident_after_exit\":{},\"cross_owner_refused\":true,\"retired_new_read_refused\":true}}",
        shared.objects, retained.resident_bytes, released.resident_bytes
    );
    Ok(())
}
