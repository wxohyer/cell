//! R1c：真实 Native/Web Port 在 History More 后归还锁与 ResourceOperation。
//! 独立 gate 不干预原 Save projection 回归；原 accept future 从始至终只创建一次。
use super::*;

struct HistoryGateState {
    turn: TurnState,
    claimed: bool,
    bypass_later: bool,
}
type HistoryGateMap = BTreeMap<db::ProjectId, Arc<Mutex<HistoryGateState>>>;
static HISTORY_GATES: OnceLock<Mutex<HistoryGateMap>> = OnceLock::new();
fn history_gates() -> &'static Mutex<HistoryGateMap> {
    HISTORY_GATES.get_or_init(Default::default)
}
struct HistoryGate {
    project: db::ProjectId,
    state: Arc<Mutex<HistoryGateState>>,
}
impl HistoryGate {
    fn arm(project: db::ProjectId) -> Self {
        let state = Arc::new(Mutex::new(HistoryGateState {
            turn: TurnState::default(),
            claimed: false,
            bypass_later: false,
        }));
        assert!(
            history_gates()
                .lock()
                .unwrap()
                .insert(project, state.clone())
                .is_none()
        );
        Self { project, state }
    }
    fn entered(&self) -> bool {
        self.state.lock().unwrap().turn.entered
    }
    fn allow_later(&self) {
        self.state.lock().unwrap().bypass_later = true;
    }
    fn release(&self) {
        let wake = {
            let mut state = self.state.lock().unwrap();
            state.turn.released = true;
            state.turn.waiter.take()
        };
        if let Some(wake) = wake {
            wake.wake();
        }
    }
}
impl Drop for HistoryGate {
    fn drop(&mut self) {
        self.release();
        history_gates().lock().unwrap().remove(&self.project);
    }
}

/// 仅在真实 History More 之后调用。首个 callback 归原 future 所有；
/// 显式开启 bypass 后，后来的真实 Port 编辑不共享这个等待点。
pub(crate) async fn history_turn_gate(project: db::ProjectId) {
    let state = history_gates().lock().unwrap().get(&project).cloned();
    let Some(state) = state else {
        return;
    };
    {
        let mut state = state.lock().unwrap();
        if state.claimed && state.bypass_later {
            return;
        }
        state.claimed = true;
    }
    std::future::poll_fn(|cx| {
        let mut state = state.lock().unwrap();
        state.turn.entered = true;
        if state.turn.released {
            Poll::Ready(())
        } else {
            state.turn.waiter = Some(cx.waker().clone());
            Poll::Pending
        }
    })
    .await
}
async fn reach_history_more<F: Future + ?Sized>(mut operation: Pin<&mut F>, gate: &HistoryGate) {
    let started = web_time::Instant::now();
    loop {
        assert!(
            operation
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending(),
            "original accept completed before a real History More"
        );
        if gate.entered() {
            return;
        }
        assert!(
            started.elapsed() <= Duration::from_secs(15),
            "actual Port never reached History More"
        );
        host_turn().await;
    }
}
fn value(document: &ProjectWorkingCopy) -> u64 {
    Body::checked(document.bytes.materialize(MAX as usize).unwrap())
        .unwrap()
        .value
}
async fn assert_b(f: &PortFixture) {
    assert_eq!(
        read_body(f.session.as_ref(), f.b)
            .await
            .bytes
            .materialize(MAX as usize)
            .unwrap(),
        f.original_b
    );
}

async fn history_more_releases_actual_port(intervening: Option<u64>) {
    let f = PortFixture::new().await;
    let port = f.session.as_ref();
    let initial = read_body(port, f.a).await;
    let project = port.manifest().project_id;
    let revision = port.current_project_revision().unwrap();
    let cursor = port.edit_cursor().unwrap();
    let history = port.history_state().unwrap();
    let catalog = port.current_catalog().unwrap();
    let head = physical_head(&f).await;
    let cid = SystemIdGenerator.generate();
    let gate = HistoryGate::arm(project);
    let mut accepting = port.accept_session_edit(
        cid,
        scalar_command(f.a, &initial, 7),
        "R1c original History candidate".into(),
        revision,
        cursor,
    );
    reach_history_more(accepting.as_mut(), &gate).await;
    let during = port
        .session_author_image(project, f.a, revision, cursor, MAX)
        .expect("same actual Port must authorize a read while History More is held");
    assert_eq!(during.cursor, cursor);
    assert_eq!(value(&during.document), 0);
    assert_eq!(port.edit_cursor().unwrap(), cursor);
    assert_eq!(port.history_state().unwrap(), history);
    assert_eq!(port.current_catalog().unwrap(), catalog);
    assert_eq!(port.current_project_revision().unwrap(), revision);
    assert_eq!(physical_head(&f).await, head);
    assert_b(&f).await;

    if let Some(next) = intervening {
        gate.allow_later();
        // 包含相同 cursor 的 no-op：CID 权威变化也必须使旧候选失效。
        let tail_cid = SystemIdGenerator.generate();
        let mut tail = port.accept_session_edit(
            tail_cid,
            scalar_command(f.a, &during.document, next),
            "R1c intervening author edit".into(),
            revision,
            cursor,
        );
        let tail = finish_bounded(tail.as_mut()).await.unwrap();
        assert_eq!(tail.command_id, tail_cid);
        assert_eq!(tail.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(tail.to.seq, cursor.seq + u64::from(next != 0));
        let tail_history = port.history_state().unwrap();
        assert!(
            accepting
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        gate.release();
        let rejected = finish_bounded(accepting.as_mut())
            .await
            .expect("conflict must be returned as a formal edit receipt");
        assert_eq!(rejected.command_id, cid);
        assert_eq!(rejected.status, ProjectSessionEditStatus::Conflict);
        assert!(
            rejected
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == ProjectErrorCode::RevisionConflict),
            "{rejected:?}"
        );
        assert_eq!(port.edit_cursor().unwrap(), tail.to);
        assert_eq!(port.history_state().unwrap(), tail_history);
        assert_eq!(value(&read_body(port, f.a).await), next);
    } else {
        gate.release();
        let accepted = finish_bounded(accepting.as_mut()).await.unwrap();
        assert_eq!(accepted.command_id, cid);
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(port.edit_cursor().unwrap(), accepted.to);
        assert_ne!(port.history_state().unwrap(), history);
        assert_eq!(value(&read_body(port, f.a).await), 7);
    }
    assert_eq!(port.current_project_revision().unwrap(), revision);
    assert_eq!(port.current_catalog().unwrap(), catalog);
    assert_eq!(physical_head(&f).await, head);
    assert_b(&f).await;
    // 有界消费真实 Port 恢复写入，并读回作者值；冷开由核心持久化回归独立覆盖。
    finish_bounded(port.flush_session_recovery().as_mut())
        .await
        .unwrap();
    assert_eq!(value(&read_body(port, f.a).await), intervening.unwrap_or(7));
    assert_b(&f).await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn history_more_releases_actual_port_then_accepts_original_cid() {
    pollster::block_on(history_more_releases_actual_port(None));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test(async)]
async fn history_more_releases_actual_port_then_accepts_original_cid() {
    history_more_releases_actual_port(None).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn history_more_rejects_original_after_actual_port_edit_or_same_cursor_noop() {
    pollster::block_on(async {
        for next in [0, 3] {
            history_more_releases_actual_port(Some(next)).await;
        }
    });
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test(async)]
async fn history_more_rejects_original_after_actual_port_edit_or_same_cursor_noop() {
    for next in [0, 3] {
        history_more_releases_actual_port(Some(next)).await;
    }
}
