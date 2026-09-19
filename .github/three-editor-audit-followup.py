from pathlib import Path
import re
# Only invoked in the disposable, instrumented CI checkout.
def instrument(path, names, prefix):
    p=Path(path);t=p.read_text()
    for name in names:
        found=list(re.finditer(r'\bfn\s+'+re.escape(name)+r'\s*(?:<[^{}]*?>)?\s*\(',t));assert found,(path,name)
        at=t.index('{',found[0].start())+1
        t=t[:at]+f'\n let _audit_span=cell_storage::tx_probe::span("{prefix}.{name}");'+t[at:]
    p.write_text(t)
instrument('project/src/relation_validation.rs',['complete_domain_relations','validate_candidate_relations'],'relations')
instrument('project/src/domain_relations.rs',['validate_candidate','validate_document','verify_stored_objects','validate_root'],'relations.resolver')
instrument('scene_editor/src/project_adapter.rs',['validate_relations','minimum_document_epoch'],'scene.relations')
for crate in ['editor','ui_editor','scene_editor']:
    p=Path(crate)/'examples/transaction_audit.rs';t=p.read_text()
    t=t.replace('session.execute_command(', 'ProjectSessionCommandPort::execute_command(&session,')
    t=t.replace('s.execute_command(', 'ProjectSessionCommandPort::execute_command(s,')
    t=t.replace('decode(&author.document.bytes);let t4=Instant::now();','let display=decode(&author.document.bytes);let t4=Instant::now();')
    t=t.replace('display_build(&author.document.bytes);let t5=Instant::now();','display_build(&display);let t5=Instant::now();')
    t=t.replace('let bytes=fixture(asset,count);', 'let bytes=fixture(asset,count);\n std::fs::create_dir_all(root.join("Content")).unwrap();\n std::fs::write(root.join("Content").join(FILENAME),&bytes).unwrap();')
    original='let session=pollster::block_on(DesktopProjectSession::open(&root,ProjectAccessMode::Writable)).unwrap();'
    setup='''let initialization=pollster::block_on(DesktopProjectSession::open(&root,ProjectAccessMode::Writable)).unwrap();
        println!("INIT,{DOMAIN},{count},content_unchanged={},first_open_external={:?}",std::fs::read(root.join("Content").join(FILENAME)).unwrap()==bytes,initialization.poll_external_changes().unwrap());
        drop(initialization);
        // Reopen after durable local-policy bootstrap. Do not accept external
        // edits or disable the guard. This is the steady-state session under test.
        let session=pollster::block_on(DesktopProjectSession::open(&root,ProjectAccessMode::Writable)).unwrap();
        assert_eq!(session.poll_external_changes().unwrap(),cell_project::ProjectExternalChangeState::Unchanged);
        println!("INIT,{DOMAIN},{count},reopened_external=Unchanged");'''
    assert original in t;t=t.replace(original,setup)
    if crate=='editor':
        # Scalar-only graphs are editable but intentionally not saveable by the
        # compiler without an execution entry. Add one fixed BeginPlay node;
        # the reported business count still denotes Float nodes (actual N+1).
        old='i as f32*200.,0.));}adapter().encode(&d).unwrap()'
        new='i as f32*200.,0.));}d.add_node(editor::NodeTemplate::BeginPlay,math::Vec2::new(-200.,0.));d.compile_runtime_graph().unwrap();adapter().encode(&d).unwrap()'
        assert old in t;t=t.replace(old,new)
        t=t.replace('let id=d.nodes[0].id;', 'let id=d.nodes.iter().find(|n| n.template==editor::NodeTemplate::Float).unwrap().id;')
        t=t.replace('adapter().decode(b).unwrap().nodes[0].property', 'adapter().decode(b).unwrap().nodes.iter().find(|n| n.template==editor::NodeTemplate::Float).unwrap().property')
    if crate=='ui_editor':
        t=t.replace('fn decode(b:&[u8]){std::hint::black_box(adapter().decode_layout(b).unwrap());}', 'fn decode(b:&[u8])->LayoutDocument {adapter().decode_layout(b).unwrap()}')
        t=t.replace('fn display_build(b:&[u8]){let registry=eui::WidgetFactoryRegistry::default();let d=LayoutDocument::decode(b,&registry,LayoutBudget::default()).unwrap();', 'fn display_build(d:&LayoutDocument){let registry=eui::WidgetFactoryRegistry::default();')
    else:
        t=t.replace('fn display_build(_:&[u8]){}','fn display_build(_:&()){}')
    p.write_text(t)
p=Path('scene_editor/examples/transaction_audit.rs'); t=p.read_text()
t=t.replace('fn main(){','fn audit(background:usize){\n let domain=if background==0 {DOMAIN.to_owned()} else {format!("scene-bg{background}")};')
t=t.replace('{DOMAIN}', '{domain}')
t=t.replace('for count in [1usize,100,1000] {','for count in if background==0 {vec![1usize,100,1000]} else {vec![1usize]} {')
old='"audit initial document",&OperationContext::default())).unwrap();drop(repo);'
new='''"audit initial document",&OperationContext::default())).unwrap();
        if background>0 {
            let other=pollster::block_on(repo.create_asset(AssetKind::Scene,AssetPath::new("Unrelated.scene").unwrap(),"Unrelated")).unwrap();
            let bytes=fixture(other,background);
            std::fs::write(root.join("Content/Unrelated.scene"),&bytes).unwrap();
            pollster::block_on(repo.commit_revision(other,&bytes,cell_id::SystemIdGenerator.generate(),"unrelated scene baseline",&OperationContext::default())).unwrap();
        }
        drop(repo);'''
assert old in t;t=t.replace(old,new)
t=t.replace('ProjectCommand::MigrateDomains{assets:vec![a]}','ProjectCommand::MigrateDomains{assets:s.current_catalog().assets.keys().copied().collect()}')
t+='\nfn main(){audit(0);audit(1000);}\n'
p.write_text(t)
print('Saveable steady-state author fixtures, initialization observations and unrelated scene comparison installed')
