from pathlib import Path
import re

# Profiling-only working-tree instrumentation. Never published to the test/main branch.
probe = r'''
use std::{cell::RefCell, collections::BTreeMap, sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering}}, time::Instant};
static ACTIVE: AtomicBool = AtomicBool::new(false);
type Totals = BTreeMap<&'static str, (u64, u64, u64)>;
static TOTALS: OnceLock<Mutex<Totals>> = OnceLock::new();
thread_local! { static STACK: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) }; }
pub struct Span(Option<(&'static str, Instant)>);
pub fn span(name: &'static str) -> Span {
    if !ACTIVE.load(Ordering::Relaxed) { return Span(None); }
    STACK.with(|s| s.borrow_mut().push(0));
    Span(Some((name, Instant::now())))
}
impl Drop for Span {
    fn drop(&mut self) {
        if let Some((name, start)) = self.0 {
            let ns = start.elapsed().as_nanos() as u64;
            let child = STACK.with(|s| {
                let mut s = s.borrow_mut();
                let child = s.pop().unwrap_or(0);
                if let Some(parent) = s.last_mut() { *parent += ns; }
                child
            });
            let mut totals = TOTALS.get_or_init(Default::default).lock().unwrap();
            let entry = totals.entry(name).or_default();
            entry.0 += 1; entry.1 += ns; entry.2 += ns.saturating_sub(child);
        }
    }
}
pub fn timed<T>(name: &'static str, f: impl FnOnce() -> T) -> T { let _s = span(name); f() }
pub fn begin() { TOTALS.get_or_init(Default::default).lock().unwrap().clear(); ACTIVE.store(true, Ordering::SeqCst); }
pub fn finish(label: &str) {
    ACTIVE.store(false, Ordering::SeqCst);
    for (name, (count, ns, exclusive)) in TOTALS.get_or_init(Default::default).lock().unwrap().iter() {
        println!("SPAN,{label},{name},{count},{:.3},{:.3}", *ns as f64 / 1000., *exclusive as f64 / 1000.);
    }
}
'''
Path('storage/src/tx_probe.rs').write_text(probe)
p = Path('storage/src/lib.rs'); p.write_text(p.read_text() + '\n#[cfg(not(target_arch = "wasm32"))]\npub mod tx_probe;\n')
p = Path('project/src/lib.rs'); p.write_text(p.read_text() + '\n#[cfg(not(target_arch = "wasm32"))]\npub use cell_storage::tx_probe;\n')

def instrument(path, functions, prefix, crate='crate', future=False):
    p = Path(path); text = p.read_text()
    for name in functions:
        found = list(re.finditer(r'\bfn\s+' + re.escape(name) + r'\s*(?:<[^{}]*?>)?\s*\(', text))
        assert found, (path, name)
        start = found[0].start()
        at = text.index('{', start) + 1
        if future:
            at = text.index('Box::pin(async move {', at) + len('Box::pin(async move {')
        text = text[:at] + '\n        let _tx_span = ' + crate + '::tx_probe::span("' + prefix + '.' + name + '");' + text[at:]
    p.write_text(text)

instrument('project/src/open.rs', ['prepare_command', 'apply_prepared'], 'port', future=True)
instrument('project/src/open.rs', ['ensure_discovery_write_ready'], 'port')
instrument('project/src/external.rs', ['poll', 'scan'], 'external')
instrument('project/src/history.rs', ['prepare_command', 'apply_prepared', 'prepare_change_set', 'commit_change_set', 'persist_candidate_objects', 'ensure_change_epoch', 'complete_domain_dependencies'], 'core')
instrument('project/src/transaction.rs', ['prepare_domain_change_set', 'validate_domain_references'], 'domain')
instrument('project/src/change_set.rs', ['from_states'], 'changeset')
instrument('project/src/staging.rs', ['commit_resource_state'], 'staging')
instrument('project/src/managed.rs', ['session_bytes', 'session_matches'], 'session')
instrument('project/src/session_refs.rs', ['persist', 'persist_for_epoch', 'matches'], 'drafts')
instrument('project/src/author_read.rs', ['read_author_document'], 'author')
instrument('project/src/domain_query.rs', ['read_document_with_context'], 'author')
instrument('project/src/publication.rs', ['load_state', 'prepare_checked_at_epoch', 'publish', 'finish', 'ensure_settled', 'store_object', 'object', 'verify_targets', 'verify_installed_objects', 'verify_state_objects', 'write_journal', 'archive'], 'publication')
instrument('storage/src/desktop.rs', ['read', 'write_atomic', 'metadata', 'list', 'flush'], 'storage')
instrument('editor/blueprint/src/project_adapter.rs', ['apply_action', 'decode', 'encode', 'snapshot', 'validate_document', 'validate_identities', 'apply_semantic_request'], 'adapter', crate='cell_project')
# The file operation timers are nested under write_atomic (inclusive/exclusive are both output).
p = Path('storage/src/desktop.rs'); t = p.read_text();
t = t.replace('file.sync_all()', 'crate::tx_probe::timed("storage.fsync_file", || file.sync_all())')
t = t.replace('sync_directory(parent)', 'crate::tx_probe::timed("storage.fsync_parent", || sync_directory(parent))')
p.write_text(t)
p = Path('project/src/history.rs'); t = p.read_text();
t = t.replace('serde_json::to_vec(&self.state)', 'crate::tx_probe::timed("state.serialize", || serde_json::to_vec(&self.state))')
t = t.replace('self.history.clone()', 'crate::tx_probe::timed("history.clone", || self.history.clone())')
p.write_text(t)
p = Path('editor/blueprint/src/project_adapter.rs'); t = p.read_text();
t = t.replace('cell_semantics::diff_complete_snapshots(&before, &after)', 'cell_project::tx_probe::timed("adapter.diff_forward", || cell_semantics::diff_complete_snapshots(&before, &after))')
t = t.replace('cell_semantics::diff_complete_snapshots(&after, &before)', 'cell_project::tx_probe::timed("adapter.diff_reverse", || cell_semantics::diff_complete_snapshots(&after, &before))')
p.write_text(t)

example = r'''
use std::{collections::{BTreeMap, BTreeSet}, sync::Arc, time::Instant};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus, ProjectSessionCommandPort, ProjectSessionQueryPort, ProjectRevision};
use cell_storage::{DesktopFsStorage, StorageScheme, OperationContext};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
use editor::{BlueprintEditor, BlueprintProjectAdapter, NodeId, NodeTemplate, PinDirection};
fn name(v: &str) -> SemanticName { SemanticName::new(v).unwrap() }
fn request(asset: AssetId, kind: &str, path: String, op: &str, args: Vec<(&str, SemanticValue)>, revision: u64) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction { asset, request: SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: SemanticRef::document_path(name(kind), asset.into_raw(), SemanticPath::new(path).unwrap()),
        operation: name(op), arguments: args.into_iter().map(|(k,v)| (name(k),v)).collect(),
        expected_revision: Some(revision), dry_run: false,
    }}
}
fn author(s: &DesktopProjectSession, asset: AssetId, rev: ProjectRevision) -> cell_project::ProjectAuthorDocument {
    pollster::block_on(s.read_author_document(ProjectAuthorDocumentRequest {
        project: s.manifest().project_id, asset, expected_project_revision: rev, max_bytes: 8*1024*1024,
    }, OperationContext::default())).unwrap()
}
fn execute(s: &DesktopProjectSession, cmd: ProjectCommand, rev: ProjectRevision) -> cell_project::ProjectCommandResult {
    let p = pollster::block_on(s.prepare_command(cmd, "profile fixture".into(), rev)).unwrap();
    let r = pollster::block_on(s.apply_prepared(p)).unwrap();
    assert_eq!(r.status, ProjectCommandStatus::Applied, "{:?}", r.diagnostics); r
}
fn main() {
    println!("META,mode={},debug_assertions={}", std::env::var("PROFILE_MODE").unwrap_or_default(), cfg!(debug_assertions));
    for (count, chained, file_count) in [(1usize,false,0usize),(100,false,0),(1000,false,0),(100,true,0),(100,false,2000)] {
        let label = format!("n{count}-edges{}-files{file_count}", if chained {count-1} else {0});
        let root = std::env::temp_dir().join(format!("cell-tx-profile-{}-{label}", std::process::id()));
        assert!(!root.exists());
        let mut ids = SequenceIdGenerator::default(); let project = ids.generate();
        let ws = ProjectWorkspace::create(&root, ProjectManifest::new(project, "profile")).unwrap();
        let storage = DesktopFsStorage::builder().mount(StorageScheme::Project, ws.layout().resource_storage_root()).build().unwrap();
        let mut repo = pollster::block_on(ResourceRepository::create(storage, SequenceIdGenerator::default(), "profile")).unwrap();
        pollster::block_on(repo.create_asset(AssetKind::Blueprint, AssetPath::new("Main.blueprint").unwrap(), "Main")).unwrap();
        let asset = *repo.catalog().assets.keys().next().unwrap(); drop(repo);
        if file_count > 0 { let d = root.join("Content/Unrelated"); std::fs::create_dir_all(&d).unwrap(); for i in 0..file_count { std::fs::write(d.join(format!("file-{i}.txt")), b"unchanged file").unwrap(); } }
        let session = pollster::block_on(DesktopProjectSession::open(&root, ProjectAccessMode::Writable)).unwrap();
        session.register_domain_adapter(Arc::new(BlueprintProjectAdapter::new())).unwrap();
        let mut graph = BlueprintEditor::new(); let mut nodes = Vec::new();
        for i in 0..count {
            let template = if i == 0 || !chained && i+1 != count { NodeTemplate::Float } else { NodeTemplate::Add };
            nodes.push(graph.add_node(template, math::Vec2::new((i%20) as f32*200., (i/20) as f32*160.)));
            if chained && i > 0 {
                let a=nodes[i-1]; let b=nodes[i];
                let output=graph.node(a).unwrap().pins.iter().position(|p|p.direction==PinDirection::Output).unwrap();
                graph.connect(a,output,b,0).unwrap();
            }
        }
        let payload = editor::copy_blueprint_fragment(&graph, &nodes).unwrap();
        let mut rev = session.current_explorer_snapshot().generation;
        let initial = author(&session, asset, ProjectRevision::new(rev));
        let r=execute(&session,request(asset,"blueprint.graph","graph/main".into(),"blueprint.fragment_paste",vec![("blueprint.payload",SemanticValue::Text(payload)),("blueprint.offset_x",SemanticValue::Number(0.)),("blueprint.offset_y",SemanticValue::Number(0.))],initial.document.revision),ProjectRevision::new(rev));
        rev=r.revision.value(); let mut a=author(&session,asset,r.revision);
        let adapter=BlueprintProjectAdapter::new(); let g=adapter.decode(&a.document.bytes).unwrap();
        let node=g.nodes.iter().find(|n|n.template==NodeTemplate::Float).unwrap().id;
        println!("FIXTURE,{label},nodes={},edges={},author_bytes={},head={}",g.nodes.len(),g.connections.len(),a.document.bytes.len(),rev);
        for i in 0..24 {
            let profiling=i>=21;
            let sample=format!("{label}-property-{i}");
            if profiling {cell_project::tx_probe::begin();}
            let cmd=request(asset,"blueprint.node",format!("graph/main/node/{node}"),"blueprint.property_set",vec![("blueprint.property_name",SemanticValue::Text("blueprint.value".into())),("blueprint.property_value",SemanticValue::Number((i+25) as f64))],a.document.revision);
            let start=Instant::now();
            let p=pollster::block_on(session.prepare_command(cmd,"set value".into(),ProjectRevision::new(rev))).unwrap(); let t1=Instant::now();
            let r=pollster::block_on(session.apply_prepared(p)).unwrap(); let t2=Instant::now();
            assert_eq!(r.status,ProjectCommandStatus::Applied,"{:?}",r.diagnostics);rev=r.revision.value();
            a=author(&session,asset,r.revision);let t3=Instant::now();
            let d=adapter.decode(&a.document.bytes).unwrap();let t4=Instant::now();
            std::hint::black_box(session.current_explorer_snapshot());std::hint::black_box(session.history_state());let t5=Instant::now();
            assert_eq!(d.node(node).unwrap().property,editor::NodeProperty::Float((i+25) as f64));
            if i>=3 {println!("TRIAL,{label},property,{i},{profiling},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}",t1.duration_since(start).as_secs_f64()*1e6,t2.duration_since(t1).as_secs_f64()*1e6,t3.duration_since(t2).as_secs_f64()*1e6,t4.duration_since(t3).as_secs_f64()*1e6,t5.duration_since(t4).as_secs_f64()*1e6,t5.duration_since(start).as_secs_f64()*1e6);}
            if profiling {cell_project::tx_probe::finish(&sample);}
        }
        // Connection and disconnection use exactly the same public Session transaction path.
        if count==100 && !chained && file_count==0 {
            let d=adapter.decode(&a.document.bytes).unwrap(); let target=d.nodes.iter().find(|n|n.template==NodeTemplate::Add).unwrap();
            let source=d.node(node).unwrap();let from_pin=source.pin_id(0).unwrap();let to_pin=target.pin_id(0).unwrap();let target_id=target.id;
            for i in 0..20 {
                for connect in [true,false] {
                    let op=if connect {"connect"} else {"disconnect"};let profiling=i>=18;
                    if profiling {cell_project::tx_probe::begin();}
                    let cmd=if connect {request(asset,"blueprint.pin",format!("graph/main/node/{node}/pin/{from_pin}"),"blueprint.pin_connect",vec![("blueprint.target_pin",SemanticValue::Reference(Box::new(SemanticRef::document_path(name("blueprint.pin"),asset.into_raw(),SemanticPath::new(format!("graph/main/node/{target_id}/pin/{to_pin}")).unwrap()))))],a.document.revision)} else {request(asset,"blueprint.pin",format!("graph/main/node/{target_id}/pin/{to_pin}"),"blueprint.pin_disconnect",vec![],a.document.revision)};
                    let t0=Instant::now();let p=pollster::block_on(session.prepare_command(cmd,op.into(),ProjectRevision::new(rev))).unwrap();let t1=Instant::now();
                    let r=pollster::block_on(session.apply_prepared(p)).unwrap();let t2=Instant::now();assert_eq!(r.status,ProjectCommandStatus::Applied,"{:?}",r.diagnostics);rev=r.revision.value();
                    a=author(&session,asset,r.revision);let t3=Instant::now();let d=adapter.decode(&a.document.bytes).unwrap();let t4=Instant::now();
                    std::hint::black_box(session.current_explorer_snapshot());std::hint::black_box(session.history_state());let t5=Instant::now();assert_eq!(d.connections.len(),usize::from(connect));
                    if i>=3 {println!("TRIAL,{label},{op},{i},{profiling},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}",t1.duration_since(t0).as_secs_f64()*1e6,t2.duration_since(t1).as_secs_f64()*1e6,t3.duration_since(t2).as_secs_f64()*1e6,t4.duration_since(t3).as_secs_f64()*1e6,t5.duration_since(t4).as_secs_f64()*1e6,t5.duration_since(t0).as_secs_f64()*1e6);}
                    if profiling {cell_project::tx_probe::finish(&format!("{label}-{op}-{i}"));}
                }
            }
        }
        drop(session);std::fs::remove_dir_all(root).unwrap();
    }
}
'''
p=Path('editor/blueprint/examples/transaction_profile.rs');p.parent.mkdir(exist_ok=True);p.write_text(example)

# Existing production Controller test fixture, no synthetic GUI shortcuts. Foreground vs delivery.
p=Path('app/cell_editor/src/project_controller/blueprint_latency_tests.rs')
p.write_text(p.read_text()+r'''
#[test]
#[ignore = "manual transaction profiler"]
fn transaction_stage_profile_ui() {
    let (_tmp, mut c, _) = fixture();
    let node = create(&mut c, editor::NodeTemplate::Float);
    for i in 0..24 {
        let profiling = i >= 21;
        if profiling { cell_project::tx_probe::begin(); }
        let start = Instant::now();
        let r = c.apply_blueprint_edit(BlueprintEditAction { context: c.blueprint_edit_context().unwrap(), kind: BlueprintEditKind::SetProperty { node, name: "blueprint.value".into(), value: SemanticValue::Number((i+100) as f64) } });
        let foreground = start.elapsed(); assert!(r.error_code.is_none(), "{r:?}");
        settle(&mut c); let total = start.elapsed();
        if i >= 3 { println!("UI_TRIAL,{i},{profiling},{:.3},{:.3}", foreground.as_secs_f64()*1e6, total.as_secs_f64()*1e6); }
        if profiling { cell_project::tx_probe::finish(&format!("ui-{i}")); }
    }
}
''')
print('Applied profiling-only instrumentation and reproducible fixtures')
