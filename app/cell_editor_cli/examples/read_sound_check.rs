use cell_project::{DesktopProjectStoreProvider,ProjectAccessMode,ProjectAuthorDocumentRequest,ProjectLocator,ProjectStoreProvider};
fn main(){pollster::block_on(async{
 let a:Vec<_>=std::env::args().collect();let p=DesktopProjectStoreProvider::new();cell_editor_host::session_api::configure_product_provider(&p).unwrap();
 let s=p.open_document_project(ProjectLocator::DesktopPath(a[1].clone().into()),ProjectAccessMode::ReadOnly).await.unwrap();
 let r=s.read_execution_document(ProjectAuthorDocumentRequest{project:s.manifest().project_id,asset:a[2].parse().unwrap(),expected_project_revision:s.current_revision().unwrap(),max_bytes:16<<20},a.get(3).map(|v|v.parse().unwrap()),Default::default()).await.unwrap();
 eprintln!("rev {:?} doc {:?} saved {:?}",r.project_revision,r.document.revision,r.saved_revision);use std::io::Write;std::io::stdout().write_all(&r.document.bytes).unwrap();
})}
