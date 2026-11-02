//! The exact SDK declaration from PinShape unit tests through the formal
//! Reference provider/Project Command, including both real transition gates.
#![cfg(feature = "memory-first-authoring")]
use blueprint_editor::{function_library::*, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};
#[path = "support/pin_shape_sdk.rs"]
mod sdk_source;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
const PROFILE: &str = "qa.pinshape.sdk-command.v1";
const LIMIT: usize = 32 << 20;
#[derive(Default)]
struct Oracle {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for Oracle {
    fn reserve(&mut self, w: u64, s: u64, r: u64) -> Result<(), ProjectCommandError> {
        self.work = self.work.checked_add(w).ok_or_else(|| {
            ProjectCommandError::new(ProjectErrorCode::BudgetExceeded, "SDK oracle work overflow")
        })?;
        self.stage = self.stage.checked_add(s).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK oracle stage overflow",
            )
        })?;
        self.resident = self.resident.checked_add(r).ok_or_else(|| {
            ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK oracle resident overflow",
            )
        })?;
        if self.work > 256 << 20 || self.stage > 64 << 20 || self.resident > 64 << 20 {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK fixture oracle cap",
            ));
        }
        Ok(())
    }
}
struct Seed;
impl ProjectCreationTemplate for Seed {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Main.bp").unwrap(),
            display_name: "SDK capture caller".into(),
        }]
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        assert_eq!(index, 0);
        let adapter = BlueprintProjectAdapter::new();
        adapter.prepare_environment(&mut Oracle::default())?;
        let mut doc = decode_program(&adapter.create_document(asset)?)?;
        let graph = doc.main_graph;
        let lib = sdk_source::registered();
        let entry = LibraryCatalogEntry {
            library: Arc::new(lib.spec().clone()),
            reference: lib.exact_ref("bounded").unwrap(),
            package_source: None,
        };
        create_call(
            doc.attachment.inline_definition_mut().unwrap(),
            graph,
            entry,
            [200., 40.],
        )?;
        encode_program(&doc)
    }
}
async fn author(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn bytes(a: &ProjectAuthorDocument) -> Vec<u8> {
    a.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
fn call(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
async fn command(s: &ProjectSessionHandle, c: ProjectCommand) -> ProjectSessionEditResult {
    let r = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            c,
            "SDK PinShape formal Command".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    r
}
async fn case() {
    #[cfg(not(target_arch = "wasm32"))]
    let (directory, p, locator) = {
        let directory=std::path::PathBuf::from("/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-pinshape-20261102/qa/sdk-command")
            .join(SystemIdGenerator.generate::<db::ProjectId>().to_string());
        std::fs::create_dir_all(&directory).unwrap();
        let p: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
        );
        let locator = Some(ProjectLocator::DesktopPath(directory.join("sdk.cell")));
        (directory, p, locator)
    };
    #[cfg(target_arch = "wasm32")]
    let (p, locator) = {
        let p: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        (p, None)
    };
    p.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    p.register_creation_template(Arc::new(Seed)).unwrap();
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: format!(
                    "PinShape SDK {}",
                    SystemIdGenerator.generate::<db::ProjectId>()
                ),
                locator,
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let initial = author(&s, asset).await;
    let before = bytes(&initial);
    let doc = decode_program(&before).unwrap();
    let old = call(&doc).pins.clone();
    assert!(
        serde_json::to_value(&call(&doc).property).unwrap()["value"]
            .get("error_mode")
            .is_none()
    );
    let target = GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    };
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target, call(&doc).id),
        operation: "blueprint.library_error_mode".parse().unwrap(),
        arguments: BTreeMap::from([(
            "blueprint.error_mode".parse().unwrap(),
            SemanticValue::Text("capture_business".into()),
        )]),
        expected_revision: Some(initial.document.revision),
        dry_run: false,
    };
    let accepted = command(&s, ProjectCommand::ApplySemanticAction { asset, request }).await;
    assert_eq!(accepted.to.seq, accepted.from.seq + 1);
    let captured = bytes(&author(&s, asset).await);
    let next = decode_program(&captured).unwrap();
    let next = call(&next);
    assert_eq!(
        match &next.property {
            NodeProperty::LibraryCall(p) => p.error_mode,
            _ => panic!("SDK node kind"),
        },
        LibraryErrorMode::CaptureBusiness
    );
    assert!(next.pins.len() > old.len());
    assert!(old.iter().all(|pin| next.pins.contains(pin)));
    command(&s, ProjectCommand::Undo).await;
    assert_eq!(bytes(&author(&s, asset).await), before);
    command(&s, ProjectCommand::Redo).await;
    assert_eq!(bytes(&author(&s, asset).await), captured);
    s.flush_session_recovery().await.unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    println!(
        "PIN_SHAPE_FORMAL_SDK root={} old_pins={} new_pins={} cursor={}",
        directory.display(),
        old.len(),
        next.pins.len(),
        s.edit_cursor().unwrap().seq
    );
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn real_sdk_default_mode_crosses_formal_transition_budget_and_command() {
    pollster::block_on(case());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn real_sdk_default_mode_crosses_formal_transition_budget_and_command() {
    case().await;
}
