//! CPU 视图生命周期回归，不安装伪造的 GPU 完成结果或管线。
use super::*;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

#[derive(Default)]
/// 测试异步管线的实际完成/错误及句柄释放记录，不伪造 GPU 管线。
struct Completion {
    settled: AtomicBool,
    error: Mutex<Option<String>>,
    dropped_handles: AtomicUsize,
}
/// 测试管线准备 owner，记录取消与句柄释放，模拟真实生命周期边界。
struct Owner {
    completion: Arc<Completion>,
    cancelled: bool,
}
impl Drop for Owner {
    fn drop(&mut self) {
        self.completion
            .dropped_handles
            .fetch_add(1, Ordering::SeqCst);
    }
}
impl PipelinePreparationOwner for Owner {
    fn poll(&mut self) -> Result<bool, String> {
        if let Some(error) = self.completion.error.lock().unwrap().clone() {
            Err(error)
        } else {
            Ok(self.is_settled())
        }
    }
    fn cancel(&mut self) {
        self.cancelled = true;
    }
    fn is_settled(&self) -> bool {
        self.completion.settled.load(Ordering::SeqCst)
    }
    fn is_cancelled(&self) -> bool {
        self.cancelled
    }
}
fn data() -> Arc<TraceRecipePreviewData> {
    Arc::new(TraceRecipePreviewData::new_from_host(super::tests::fixture(), Arc::new(())).unwrap())
}
fn entry(
    data: Arc<TraceRecipePreviewData>,
    generation: u64,
    domain_identity: usize,
    completion: &Arc<Completion>,
) -> PipelinePreparationEntry<Owner> {
    PipelinePreparationEntry {
        owner: Owner {
            completion: completion.clone(),
            cancelled: false,
        },
        data,
        generation,
        _domain_keepalive: None,
        domain_identity,
        wanted: true,
        ready: false,
    }
}
#[test]
fn pipeline_cancel_keeps_input_and_handle_until_real_settlement() {
    let completion = Arc::new(Completion::default());
    let input = data();
    let weak = Arc::downgrade(&input);
    let mut slots = PipelinePreparations::default();
    slots.current = Some(entry(input.clone(), 1, 1, &completion));
    assert!(slots.pending(1, Some(&input)));
    slots.unwant_current();
    drop(input);
    assert!(weak.upgrade().is_some());
    assert_eq!(slots.slots(), 1);
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 0);
    // 已取消 owner 可能在 Promise 完成前报告过期失败。
    *completion.error.lock().unwrap() = Some("old device failure".into());
    assert!(!slots.poll(2, None).unwrap());
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 0);
    completion.settled.store(true, Ordering::SeqCst);
    assert!(slots.poll(2, None).unwrap());
    assert_eq!(slots.slots(), 0);
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 1);
    assert!(weak.upgrade().is_none());
}
#[test]
fn stale_generation_never_consumes_ready_for_replacement_view() {
    let completion = Arc::new(Completion::default());
    completion.settled.store(true, Ordering::SeqCst);
    let input = data();
    let mut slots = PipelinePreparations::default();
    slots.current = Some(entry(input.clone(), 1, 1, &completion));
    assert!(slots.poll(1, Some(&input)).unwrap());
    assert!(slots.ready(1, Some(&input)));
    assert!(slots.take_ready(2, 1, &input).is_none());
    assert!(!slots.ready(2, Some(&input)));
    // 按新代际轮询会退役旧句柄，不会把它重新绑定到新视图。
    slots.poll(2, Some(&input)).unwrap();
    assert!(slots.current.is_none());
    assert!(slots.retiring.as_ref().unwrap().owner.is_cancelled());
    assert!(slots.poll(2, Some(&input)).unwrap());
    assert_eq!(slots.slots(), 0);
}
#[test]
fn exact_input_and_domain_both_gate_ready_consumption() {
    let completion = Arc::new(Completion::default());
    completion.settled.store(true, Ordering::SeqCst);
    let input = data();
    let replacement = Arc::new(
        TraceRecipePreviewData::new_from_host(super::tests::changed(&input, |_| {}), Arc::new(()))
            .unwrap(),
    );
    assert!(Arc::ptr_eq(input.prepared(), replacement.prepared()));
    let mut slots = PipelinePreparations::default();
    slots.current = Some(entry(input.clone(), 1, 7, &completion));
    slots.poll(1, Some(&input)).unwrap();
    assert!(slots.take_ready(1, 8, &input).is_none());
    assert!(slots.take_ready(1, 7, &replacement).is_none());
    let ready = slots.take_ready(1, 7, &input).unwrap();
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 0);
    // NewJob 构造期间保留这个精确 Ready owner，直至命中原缓存。
    assert!(ready.owner.is_settled());
    drop(ready);
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 1);
}
#[test]
fn current_and_unwanted_preparation_share_the_two_job_slots() {
    let first = Arc::new(Completion::default());
    let second = Arc::new(Completion::default());
    let input = data();
    let mut slots = PipelinePreparations::default();
    assert!(slots.can_start(1));
    slots.current = Some(entry(input.clone(), 1, 1, &first));
    slots.unwant_current();
    assert!(slots.can_start(0));
    assert!(!slots.can_start(1));
    slots.current = Some(entry(input.clone(), 2, 1, &second));
    // 第三个视图不能通过丢弃未完成 owner 来提前腾出槽位。
    slots.unwant_current();
    assert_eq!(slots.slots(), 2);
    assert!(!slots.can_start(0));
    assert_eq!(first.dropped_handles.load(Ordering::SeqCst), 0);
    assert_eq!(second.dropped_handles.load(Ordering::SeqCst), 0);
    first.settled.store(true, Ordering::SeqCst);
    assert!(slots.poll(3, Some(&input)).unwrap());
    assert_eq!(slots.slots(), 1);
    assert!(slots.can_start(0)); // 仍有一个退休 owner，仅余一个新槽位
    second.settled.store(true, Ordering::SeqCst);
    assert!(slots.poll(3, Some(&input)).unwrap());
    assert_eq!(slots.slots(), 0);
    assert!(slots.can_start(1));
}
#[test]
fn wanted_failure_is_visible_but_unsettled_owner_still_drains() {
    let completion = Arc::new(Completion::default());
    *completion.error.lock().unwrap() = Some("compile rejected".into());
    let input = data();
    let mut slots = PipelinePreparations::default();
    slots.current = Some(entry(input.clone(), 1, 1, &completion));
    assert_eq!(slots.poll(1, Some(&input)).unwrap_err(), "compile rejected");
    assert_eq!(slots.slots(), 1);
    assert_eq!(completion.dropped_handles.load(Ordering::SeqCst), 0);
    assert!(!slots.poll(1, Some(&input)).unwrap());
    completion.settled.store(true, Ordering::SeqCst);
    assert!(slots.poll(1, Some(&input)).unwrap());
    assert_eq!(slots.slots(), 0);
}
#[test]
fn pending_stays_unready_and_completion_advances_once() {
    let completion = Arc::new(Completion::default());
    let input = data();
    let mut slots = PipelinePreparations::default();
    slots.current = Some(entry(input.clone(), 1, 1, &completion));
    for _ in 0..4 {
        assert!(!slots.poll(1, Some(&input)).unwrap());
        assert!(slots.pending(1, Some(&input)));
        assert!(!slots.ready(1, Some(&input)));
    }
    completion.settled.store(true, Ordering::SeqCst);
    assert!(slots.poll(1, Some(&input)).unwrap());
    assert!(!slots.pending(1, Some(&input)));
    assert!(slots.ready(1, Some(&input)));
    assert!(!slots.poll(1, Some(&input)).unwrap());
}
