from pathlib import Path
import re

# This branch contains audit tools only. Product instrumentation is generated in
# the disposable runner working tree and is never pushed to main/test branches.
prior = Path('.github/transaction-profile.py').read_text()
exec(compile(prior.split("example = r'''")[0], 'prior-probe-prefix', 'exec'))
instrument('ui_editor/src/project_adapter.rs', ['apply_action', 'validate_document', 'validate_identities'], 'ui.adapter', crate='cell_project')
instrument('ui_editor/src/layout_adapter.rs', ['decode_layout', 'encode_layout', 'validate_build', 'snapshot', 'apply'], 'ui.layout', crate='cell_project')
instrument('scene_editor/src/project_adapter.rs', ['apply_action', 'decode', 'encode', 'snapshot', 'edit_document', 'apply_request', 'validate_document', 'validate_identities'], 'scene.adapter', crate='cell_project')
instrument('scene_editor/src/editing.rs', ['prepare_scene_edit'], 'scene.helper', crate='cell_project')
for path in ['ui_editor/src/layout_adapter.rs', 'scene_editor/src/project_adapter.rs']:
    p=Path(path); t=p.read_text(); tag='ui' if path.startswith('ui_') else 'scene'
    for a,b,label in [('before','after','forward'),('after','before','reverse')]:
        old=f'cell_semantics::diff_complete_snapshots(&{a}, &{b})'
        assert old in t
        t=t.replace(old,f'cell_project::tx_probe::timed("{tag}.diff_{label}", || {old})')
    p.write_text(t)
p=Path('project/src/history.rs'); t=p.read_text().replace('self.state.clone()', 'crate::tx_probe::timed("state.clone", || self.state.clone())'); p.write_text(t)
p=Path('project/src/transaction.rs'); t=p.read_text().replace('state.clone()', 'crate::tx_probe::timed("domain.state_clone", || state.clone())'); p.write_text(t)

common = r'''
use std::{collections::BTreeMap, sync::Arc, time::Instant};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{DesktopProjectSession, ProjectAccessMode, ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus, ProjectDomainAdapter, ProjectSessionCommandPort, ProjectSessionQueryPort, ProjectRevision};
use cell_storage::{DesktopFsStorage, StorageScheme, OperationContext};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue};
use db::{AssetId, AssetKind, AssetPath, ProjectManifest, ProjectWorkspace, ResourceRepository};
fn name(v:&str)->SemanticName { SemanticName::new(v).unwrap() }
fn req(asset:AssetId, target:SemanticRef, op:&str, args:Vec<(&str,SemanticValue)>, rev:u64)->SemanticActionRequest {
    SemanticActionRequest { request_id:cell_id::SystemIdGenerator.generate(), target, operation:name(op), arguments:args.into_iter().map(|(k,v)|(name(k),v)).collect(), expected_revision:Some(rev), dry_run:false }
}
fn rf(asset:AssetId,kind:&str,path:String)->SemanticRef {SemanticRef::document_path(name(kind),asset.into_raw(),SemanticPath::new(path).unwrap())}
fn read(s:&DesktopProjectSession,a:AssetId,rev:ProjectRevision)->cell_project::ProjectAuthorDocument {
    pollster::block_on(s.read_author_document(ProjectAuthorDocumentRequest{project:s.manifest().project_id,asset:a,expected_project_revision:rev,max_bytes:16*1024*1024},OperationContext::default())).unwrap()
}
fn execute(s:&DesktopProjectSession,cmd:ProjectCommand)->cell_project::ProjectCommandResult {
    let p=pollster::block_on(s.prepare_command(cmd,"audit setup".into(),s.revision())).unwrap();
    let r=pollster::block_on(s.apply_prepared(p)).unwrap(); assert_eq!(r.status,ProjectCommandStatus::Applied,"{:?}",r.diagnostics); r
}
fn us(a:Instant,b:Instant)->f64 {b.duration_since(a).as_secs_f64()*1e6}
fn main(){
    let mode=std::env::var("PROFILE_MODE").unwrap_or_default();
    println!("META,{DOMAIN},{mode},debug_assertions={}",cfg!(debug_assertions));
    for count in [1usize,100,1000] {
        let root=std::env::temp_dir().join(format!("cell-three-audit-{}-{DOMAIN}-{count}.cell",std::process::id()));
        assert!(!root.exists());
        let mut ids=SequenceIdGenerator::default();let project=ids.generate();
        let ws=ProjectWorkspace::create(&root,ProjectManifest::new(project,"Transaction audit")).unwrap();
        let storage=DesktopFsStorage::builder().mount(StorageScheme::Project,ws.layout().resource_storage_root()).build().unwrap();
        let mut repo=pollster::block_on(ResourceRepository::create(storage,SequenceIdGenerator::default(),"Transaction audit")).unwrap();
        let asset=pollster::block_on(repo.create_asset(kind(),AssetPath::new(FILENAME).unwrap(),"Main")).unwrap();
        // Setup uses the existing unmanaged repository bootstrap API only, before
        // acquiring the managed Session. All measured mutations use prepare/apply.
        let bytes=fixture(asset,count);
        pollster::block_on(repo.commit_revision(asset,&bytes,cell_id::SystemIdGenerator.generate(),"audit initial document",&OperationContext::default())).unwrap();drop(repo);
        let session=pollster::block_on(DesktopProjectSession::open(&root,ProjectAccessMode::Writable)).unwrap();
        session.register_domain_adapter(Arc::new(adapter())).unwrap();
        after_open(&session,asset);
        let mut author=read(&session,asset,session.revision());
        println!("FIXTURE,{DOMAIN},{count},author_bytes={},schema={},project_revision={}",author.document.bytes.len(),schema(&author.document.bytes),session.revision().value());
        for operation in operations() {
            for i in 0..16 {
                let detailed=i>=14; let value=100.+i as f64;
                let action=action(asset,&author.document.bytes,author.document.revision,operation,value);
                if detailed {cell_project::tx_probe::begin();}
                let t0=Instant::now();
                let prepared=prepare(&session,asset,&action,operation,value);
                let t1=Instant::now();let result=pollster::block_on(session.apply_prepared(prepared)).unwrap();let t2=Instant::now();
                assert_eq!(result.status,ProjectCommandStatus::Applied,"{DOMAIN} {operation}: {:?}",result.diagnostics);
                author=read(&session,asset,result.revision);let t3=Instant::now();
                decode(&author.document.bytes);let t4=Instant::now();
                display_build(&author.document.bytes);let t5=Instant::now();
                std::hint::black_box(session.current_explorer_snapshot());std::hint::black_box(session.history_state());let t6=Instant::now();
                if detailed {cell_project::tx_probe::finish(&format!("{mode}-{DOMAIN}-{count}-{operation}-{i}"));}
                verify(&author.document.bytes,operation,value);
                if i>=2 {println!("TRIAL,{mode},{DOMAIN},{count},{operation},{i},{detailed},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3}",us(t0,t1),us(t1,t2),us(t2,t3),us(t3,t4),us(t4,t5),us(t5,t6),us(t0,t6));}
            }
            // Same final document, adapter only (no IO or Session history), so
            // this isolates full-domain CPU work rather than claiming pure assignment.
            for i in 0..12 {
                let request=action(asset,&author.document.bytes,author.document.revision,operation,200.+i as f64);
                let start=Instant::now();let r=adapter().apply_action(asset,&author.document.bytes,author.document.revision,&request).unwrap();let elapsed=start.elapsed();
                verify(&r.bytes,operation,200.+i as f64);
                if i>=2 {println!("PURE,{mode},{DOMAIN},{count},{operation},{i},{:.3},{}",elapsed.as_secs_f64()*1e6,r.diff.changes.len());}
            }
        }
        // Existing Session history and persistence, not a GUI-local substitute.
        let final_bytes=author.document.bytes.clone();
        let undo=pollster::block_on(session.execute_command(ProjectCommand::Undo,"audit undo".into())).unwrap();assert_eq!(undo.status,ProjectCommandStatus::Applied);
        let redo=pollster::block_on(session.execute_command(ProjectCommand::Redo,"audit redo".into())).unwrap();assert_eq!(redo.status,ProjectCommandStatus::Applied);
        assert_eq!(read(&session,asset,session.revision()).document.bytes,final_bytes);
        execute(&session,ProjectCommand::CommitWorkingCopy{asset,message:"audit save".into()});
        drop(session);
        let reopened=pollster::block_on(DesktopProjectSession::open(&root,ProjectAccessMode::ReadOnly)).unwrap();reopened.register_domain_adapter(Arc::new(adapter())).unwrap();
        assert_eq!(read(&reopened,asset,reopened.revision()).document.bytes,final_bytes);
        drop(reopened);std::fs::remove_dir_all(&root).unwrap();println!("CHECK,{DOMAIN},{count},undo-redo-save-reopen,ok");
    }
}
'''
blueprint = r'''
const DOMAIN:&str="blueprint";const FILENAME:&str="Main.blueprint";
fn kind()->AssetKind{AssetKind::Blueprint}
fn adapter()->editor::BlueprintProjectAdapter{editor::BlueprintProjectAdapter::new()}
fn after_open(_: &DesktopProjectSession,_:AssetId){}
fn fixture(_:AssetId,n:usize)->Vec<u8>{let mut d=editor::BlueprintEditor::new();for i in 0..n {d.add_node(editor::NodeTemplate::Float,math::Vec2::new(i as f32*200.,0.));}adapter().encode(&d).unwrap()}
fn operations()->Vec<&'static str>{vec!["value"]}
fn schema(b:&[u8])->String{serde_json::from_slice::<serde_json::Value>(b).unwrap()["schema_version"].to_string()}
fn action(a:AssetId,b:&[u8],r:u64,_:&str,v:f64)->SemanticActionRequest{let d=adapter().decode(b).unwrap();let id=d.nodes[0].id;req(a,rf(a,"blueprint.node",format!("graph/main/node/{id}")),"blueprint.property_set",vec![("blueprint.property_name",SemanticValue::Text("blueprint.value".into())),("blueprint.property_value",SemanticValue::Number(v))],r)}
fn prepare(s:&DesktopProjectSession,a:AssetId,r:&SemanticActionRequest,_:&str,_:f64)->cell_project::ProjectPreparedCommand{pollster::block_on(s.prepare_command(ProjectCommand::ApplySemanticAction{asset:a,request:r.clone()},"audit value".into(),s.revision())).unwrap()}
fn decode(b:&[u8]){std::hint::black_box(adapter().decode(b).unwrap());}
fn display_build(_:&[u8]){}
fn verify(b:&[u8],_:&str,v:f64){assert_eq!(adapter().decode(b).unwrap().nodes[0].property,editor::NodeProperty::Float(v));}
'''
ui = r'''
use ui_editor::layout_document::{LayoutDocument,UiLayoutNode,ChildLink,LayoutBudget,StoredSlot,StoredLength};
const DOMAIN:&str="ui";const FILENAME:&str="Main.eui";
fn kind()->AssetKind{AssetKind::Custom("ui".into())}
fn adapter()->ui_editor::UiProjectAdapter{ui_editor::UiProjectAdapter::layout_authoring()}
fn after_open(_: &DesktopProjectSession,_:AssetId){}
fn fixture(a:AssetId,n:usize)->Vec<u8>{let mut root=UiLayoutNode::new("OverlayPanel");root.id=ui_editor::UiProjectAdapter::initial_root(a);root.name="root".into();let mut d=LayoutDocument::new("Audit",root);let registry=eui::WidgetFactoryRegistry::default();let slot=d.default_slot(d.root,&registry).unwrap();for i in 0..n {let mut c=UiLayoutNode::new("Label");c.name=format!("label_{i}");c.text="Audit".into();let id=c.id;d.nodes.insert(id,c);d.nodes.get_mut(&d.root).unwrap().children.push(ChildLink{child:id,slot});}adapter().encode_layout(&d).unwrap()}
fn operations()->Vec<&'static str>{vec!["font_size","slot_width"]}
fn schema(_: &[u8])->String{"3".into()}
fn action(a:AssetId,b:&[u8],r:u64,op:&str,v:f64)->SemanticActionRequest{let d=adapter().decode_layout(b).unwrap();let id=d.nodes[&d.root].children[0].child;let target=rf(a,"ui.widget",format!("ui/widget/{id}"));if op=="slot_width"{let mut slot=*d.layout(id).unwrap();if let StoredSlot::Overlay{ref mut item,..}=slot{item.width=StoredLength::Pixels(v as f32);}else{panic!("expected overlay");}req(a,target,"ui.layout_set",vec![("ui.slot",ui_editor::UiProjectAdapter::slot_value(&slot).unwrap())],r)}else{req(a,target,"ui.property_set",vec![("ui.property_name",SemanticValue::Text("attribute.font-size".into())),("ui.property_value",SemanticValue::Text(v.to_string()))],r)}}
fn prepare(s:&DesktopProjectSession,a:AssetId,r:&SemanticActionRequest,_:&str,_:f64)->cell_project::ProjectPreparedCommand{pollster::block_on(s.prepare_command(ProjectCommand::ApplySemanticAction{asset:a,request:r.clone()},"audit UI".into(),s.revision())).unwrap()}
fn decode(b:&[u8]){std::hint::black_box(adapter().decode_layout(b).unwrap());}
fn display_build(b:&[u8]){let registry=eui::WidgetFactoryRegistry::default();let d=LayoutDocument::decode(b,&registry,LayoutBudget::default()).unwrap();let ir=d.to_ir(&registry,LayoutBudget::default()).unwrap();let css=eui::StyleSheet::parse(&d.stylesheet).unwrap();std::hint::black_box(ir.document.build(&css,&registry).unwrap());}
fn verify(b:&[u8],op:&str,v:f64){let d=adapter().decode_layout(b).unwrap();let id=d.nodes[&d.root].children[0].child;if op=="slot_width"{let StoredSlot::Overlay{item,..}=d.layout(id).unwrap() else{panic!()};assert_eq!(item.width,StoredLength::Pixels(v as f32));}else{assert_eq!(d.nodes[&id].attributes["font-size"],v.to_string());}}
'''
scene = r'''
use cell_3d::document::{SceneDocument,SceneTransform};
const DOMAIN:&str="scene";const FILENAME:&str="Main.scene";
fn kind()->AssetKind{AssetKind::Scene}
fn adapter()->scene_editor::SceneProjectAdapter{scene_editor::SceneProjectAdapter::new_gaussian()}
fn after_open(s:&DesktopProjectSession,a:AssetId){let r=pollster::block_on(s.execute_command(ProjectCommand::MigrateDomains{assets:vec![a]},"audit explicit current scene migration".into())).unwrap();assert_eq!(r.status,ProjectCommandStatus::Applied,"{:?}",r.diagnostics);}
fn fixture(_:AssetId,n:usize)->Vec<u8>{let mut d=SceneDocument::new("Audit");let mut ids=SequenceIdGenerator::new(1000000);for i in 0..n{d.create_entity(&mut ids,None,format!("entity_{i}")).unwrap();}adapter().encode(&d).unwrap()}
fn operations()->Vec<&'static str>{vec!["transform_direct","transform_editor_helper"]}
fn schema(b:&[u8])->String{adapter().decode(b).unwrap().schema_version.to_string()}
fn action(a:AssetId,b:&[u8],r:u64,_:&str,v:f64)->SemanticActionRequest{let d=adapter().decode(b).unwrap();let id=d.roots[0];req(a,scene_editor::entity_ref(a,id),"scene.transform_set",vec![("scene.translation_x",SemanticValue::Number(v)),("scene.translation_y",SemanticValue::Number(0.)),("scene.translation_z",SemanticValue::Number(0.)),("scene.rotation_x",SemanticValue::Number(0.)),("scene.rotation_y",SemanticValue::Number(0.)),("scene.rotation_z",SemanticValue::Number(0.)),("scene.rotation_w",SemanticValue::Number(1.)),("scene.scale_x",SemanticValue::Number(1.)),("scene.scale_y",SemanticValue::Number(1.)),("scene.scale_z",SemanticValue::Number(1.))],r)}
fn prepare(s:&DesktopProjectSession,a:AssetId,r:&SemanticActionRequest,op:&str,v:f64)->cell_project::ProjectPreparedCommand{if op=="transform_editor_helper"{let raw=read(s,a,s.revision());let d=adapter().decode(&raw.document.bytes).unwrap();let mut ids=cell_id::SystemIdGenerator;pollster::block_on(scene_editor::prepare_scene_edit(s,scene_editor::SceneEditTarget{project:s.manifest().project_id,scene:a,expected_project_revision:s.revision()},scene_editor::SceneEditRequest::SetTransform{entity:d.roots[0],transform:SceneTransform{translation:[v,0.,0.],..Default::default()}},"audit scene helper",&mut ids,OperationContext::default())).unwrap().unwrap()}else{pollster::block_on(s.prepare_command(ProjectCommand::ApplySemanticAction{asset:a,request:r.clone()},"audit scene direct".into(),s.revision())).unwrap()}}
fn decode(b:&[u8]){std::hint::black_box(adapter().decode(b).unwrap());}
fn display_build(_:&[u8]){}
fn verify(b:&[u8],_:&str,v:f64){let d=adapter().decode(b).unwrap();assert_eq!(d.transform(d.roots[0]).unwrap().translation[0],v);}
'''
# The Scene helper already performs its own author read. Extract its target from
# the original stable semantic reference, not an extra fixture-only read.
old='let raw=read(s,a,s.revision());let d=adapter().decode(&raw.document.bytes).unwrap();'
scene=scene.replace(old,'let id=match &r.target.identity {cell_semantics::SemanticIdentity::DocumentPath{path,..} => path.as_str().rsplit(\'/\').next().unwrap().parse::<cell_3d::document::SceneEntityId>().unwrap(), _=>panic!("entity reference")};')
scene=scene.replace('entity:d.roots[0],transform:','entity:id,transform:')
for crate,body in [('editor',blueprint),('ui_editor',ui),('scene_editor',scene)]:
    out=Path(crate)/'examples'/'transaction_audit.rs';out.parent.mkdir(exist_ok=True);out.write_text(common+body)
print('AUDIT fixtures and nested probes generated; no product branch is changed')
