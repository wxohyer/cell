//! Narrow contract for the actual cold-state future container: admit and charge
//! before invoking its factory; this does not duplicate any cold validator.
use super::{Budget, boxed_cold_state_future};
use std::{
    cell::Cell,
    future::Future,
    mem::size_of,
    pin::Pin,
    task::{Context, Poll, Waker},
};

struct OversizedFuture {
    pad: [u8; 32768],
    marker: u8,
}
impl Future for OversizedFuture {
    type Output = u8;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u8> {
        Poll::Ready(self.pad[0] ^ self.marker)
    }
}
struct SmallFuture(u64);
impl Future for SmallFuture {
    type Output = u64;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<u64> {
        Poll::Ready(self.0)
    }
}
#[test]
fn oversized_cold_future_rejects_before_factory_or_budget_charge() {
    let calls = Cell::new(0);
    assert!(size_of::<OversizedFuture>() > 32 * 1024);
    let mut budget = Budget::cold();
    let before = budget.remaining_allowance();
    let rejected = boxed_cold_state_future(&mut budget, |_| {
        calls.set(calls.get() + 1);
        OversizedFuture {
            pad: [0; 32768],
            marker: 1,
        }
    });
    assert!(rejected.is_err());
    let error = rejected.err().unwrap();
    assert!(
        error.message.contains("cold state future container limit"),
        "{error:?}"
    );
    assert_eq!(calls.get(), 0);
    let after = budget.remaining_allowance();
    assert_eq!(
        (
            after.visits,
            after.logical_io,
            after.work,
            after.stage,
            after.resident
        ),
        (
            before.visits,
            before.logical_io,
            before.work,
            before.stage,
            before.resident
        )
    );
}
#[test]
fn cold_future_factory_waits_for_all_three_axes_then_charges_exact_container() {
    let bytes = (size_of::<SmallFuture>() + size_of::<Pin<Box<SmallFuture>>>()) as u64;
    assert!(bytes > 0);
    for axis in 0..3 {
        let mut available = [bytes; 3];
        available[axis] -= 1;
        let mut owner = Budget::cold();
        let mut budget = owner
            .take_allowance(0, 0, available[0], available[1], available[2])
            .unwrap();
        let calls = Cell::new(0);
        let rejected = boxed_cold_state_future(&mut budget, |_| {
            calls.set(calls.get() + 1);
            SmallFuture(73)
        });
        assert!(rejected.is_err(), "axis {axis} must reject before factory");
        let error = rejected.err().unwrap();
        let expected = ["object pass work", "staging", "decoded resident"][axis];
        assert!(error.message.contains(expected), "axis {axis}: {error:?}");
        assert_eq!(calls.get(), 0);
        // Later-axis failure does not promise rollback of earlier charges.
        let remaining = budget.remaining_allowance();
        let actual = [remaining.work, remaining.stage, remaining.resident];
        for index in 0..3 {
            assert_eq!(
                actual[index],
                if index < axis { 0 } else { available[index] }
            );
        }
    }
    let mut owner = Budget::cold();
    let mut budget = owner
        .take_allowance(7, 11, bytes * 2, bytes * 2, bytes * 2)
        .unwrap();
    let calls = Cell::new(0);
    for expected_calls in 1..=2 {
        let mut accepted = boxed_cold_state_future(&mut budget, |_| {
            calls.set(calls.get() + 1);
            SmallFuture(0x4f4c_4446_5554)
        })
        .unwrap();
        assert_eq!(calls.get(), expected_calls);
        let mut context = Context::from_waker(Waker::noop());
        assert_eq!(
            accepted.as_mut().poll(&mut context),
            Poll::Ready(0x4f4c_4446_5554)
        );
        drop(accepted);
        let remaining = budget.remaining_allowance();
        let expected = bytes * (2 - expected_calls as u64);
        assert_eq!(
            (remaining.work, remaining.stage, remaining.resident),
            (expected, expected, expected)
        );
        assert_eq!((remaining.visits, remaining.logical_io), (7, 11));
    }
}

/// Bind the production function item without calling it. This measures its actual
/// monomorphized Future type while creating neither a Future nor cold-state data.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn actual_native_save_verify_future_fits_original_cold_container_limit() {
    fn actual_bytes<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a S,
            db::ProjectId,
            &'a super::ObjectRef,
            &'a super::WalFrame,
            &'a super::ValidatedState,
            &'a [std::sync::Arc<dyn crate::ProjectDomainAdapter>],
            db::HistoryLimits,
            Option<&'a mut super::ready_audit::ReadyAudit>,
            Option<&'a super::ready_audit::ReadyAudit>,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    let bytes = actual_bytes(
        super::save::verify::<
            crate::project_storage_host::ProjectStorageHost<cell_storage::DesktopFsStorage>,
        >,
    );
    println!("actual Native save::verify Future plus Pin<Box> container: {bytes} bytes");
    for (name, child_bytes) in super::save::actual_native_child_future_sizes() {
        println!("actual Native child {name} Future plus Pin<Box> container: {child_bytes} bytes");
    }
    assert!(bytes > size_of::<Pin<Box<()>>>());
    assert!(
        bytes <= 32 * 1024,
        "production Native Save verifier future container exceeds the original 32 KiB limit: {bytes}"
    );
}

/// 只绑定生产函数项的真实单态 Future 类型，不创建 Future、Session 或存储 IO。
/// 原 None checkpoint+40 WAL 在本机实测每条 entry 容器为 24,104 B，
/// 即使未执行 Full 分支也累计消耗约 205 MB resident；这个回归防止重新内嵌。
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn actual_native_entry_future_separates_domain_full_state() {
    type Native = crate::project_storage_host::ProjectStorageHost<cell_storage::DesktopFsStorage>;
    fn entry<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(&'a mut super::Images<'a, S>, &'a super::ObjectRef, &'a mut Budget) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn full<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a mut super::Images<'a, S>,
            &'a super::ObjectRef,
            &'a super::Entry,
            &'a super::Effect,
            &'a crate::ProjectSessionEditRequest,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn saved<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a mut super::Images<'a, S>,
            &'a super::ObjectRef,
            super::Entry,
            super::Effect,
            super::RequestData,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn archive<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a mut super::Images<'a, S>,
            &'a super::ObjectRef,
            &'a db::ResourceCatalog,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn exact<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a mut super::Images<'a, S>,
            &'a super::ObjectRef,
            super::ImageId,
            db::AssetId,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn source<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a S,
            &'a super::ObjectBatch,
            db::ProjectId,
            &'a super::FrozenResourceSource,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    fn folders<'a, S: cell_storage::AsyncStorage + 'a, F: Future>(
        _: impl FnOnce(
            &'a S,
            db::ProjectId,
            Option<&'a super::ObjectRef>,
            &'a db::ResourceCatalog,
            &'a mut Budget,
        ) -> F,
    ) -> usize {
        size_of::<F>() + size_of::<Pin<Box<F>>>()
    }
    // 525260d measured ordinary = 14,072 B after isolating SavedSelection.
    // Observe the next actual layout without inventing a lower admission cap.
    let ordinary = entry(super::Images::<Native>::entry);
    let retained = entry(super::Images::<Native>::try_reuse_entry);
    let domain_full = full(super::Images::<Native>::domain_full_entry);
    let saved_selection = saved(super::Images::<Native>::saved_entry);
    let archive = archive(super::Images::<Native>::hydrate_archive);
    let exact = exact(super::Images::<Native>::get_exact);
    let source = source(super::save_witness::verify_resource_source::<Native>);
    let folders = folders(super::read_folders::<Native>);
    println!("actual Native ordinary Images::entry Future plus Pin<Box>: {ordinary} bytes");
    println!(
        "actual Native retained Images::try_reuse_entry Future plus Pin<Box>: {retained} bytes"
    );
    println!("actual Native DomainFull child Future plus Pin<Box>: {domain_full} bytes");
    println!("actual Native SavedSelection child Future plus Pin<Box>: {saved_selection} bytes");
    println!("actual Native hydrate_archive child Future plus Pin<Box>: {archive} bytes");
    println!("actual Native get_exact child Future plus Pin<Box>: {exact} bytes");
    println!("actual Native verify_resource_source child Future plus Pin<Box>: {source} bytes");
    println!("actual Native read_folders child Future plus Pin<Box>: {folders} bytes");
    for (name, bytes) in [
        ("Image", size_of::<super::Image>()),
        ("ResolvedImage", size_of::<super::ResolvedImage>()),
        ("Effect", size_of::<super::Effect>()),
        ("Entry", size_of::<super::Entry>()),
        ("RequestData", size_of::<super::RequestData>()),
        ("StoredEntry", size_of::<super::StoredEntry>()),
        ("ObjectRef", size_of::<super::ObjectRef>()),
        (
            "ProjectSessionEditRequest",
            size_of::<crate::ProjectSessionEditRequest>(),
        ),
    ] {
        println!("actual Native {name} value: {bytes} bytes");
    }
    assert!(ordinary > size_of::<Pin<Box<()>>>());
    assert!(retained > size_of::<Pin<Box<()>>>());
    assert!(domain_full > size_of::<Pin<Box<()>>>());
    assert!(saved_selection > size_of::<Pin<Box<()>>>());
    assert!(archive > size_of::<Pin<Box<()>>>());
    assert!(source > size_of::<Pin<Box<()>>>());
    assert!(
        ordinary < 24_104,
        "ordinary entry must not retain the measured Full-sized state: {ordinary}"
    );
    assert!(
        ordinary <= 32 * 1024
            && retained <= 32 * 1024
            && domain_full <= 32 * 1024
            && saved_selection <= 32 * 1024
            && archive <= 32 * 1024
            && source <= 32 * 1024,
        "all actual production future containers retain the original 32 KiB gate"
    );
}
