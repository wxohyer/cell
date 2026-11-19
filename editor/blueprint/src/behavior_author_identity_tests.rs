use super::*;
use crate::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectCommandId, ProjectEditCursor};
use cell_semantics::{SemanticActionRequest, SemanticRequestId};
use std::collections::BTreeMap;

fn setup() -> (
    db::AssetId,
    SemanticActionRequest,
    ProjectDomainPrepareContext,
) {
    let mut ids = SequenceIdGenerator::new(983_470_000);
    let project = ids.generate();
    let asset: db::AssetId = ids.generate();
    let command: ProjectCommandId = ids.generate();
    let context = ProjectDomainPrepareContext::new(
        project,
        asset,
        command,
        ProjectEditCursor {
            session: ids.generate(),
            seq: 7,
        },
    );
    let request = SemanticActionRequest {
        request_id: ids.generate::<SemanticRequestId>(),
        target: behavior::behavior_owner_ref(asset.into_raw()),
        operation: "behavior.ensure".parse().unwrap(),
        arguments: BTreeMap::new(),
        expected_revision: Some(0),
        dry_run: false,
    };
    (asset, request, context)
}
fn image(
    asset: db::AssetId,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
) -> Vec<u8> {
    with_confirmed_behavior_ids(asset, 0, request, context, || {
        let result = crate::attachment_authoring::apply_attachment_request::<
            cell_project::ProjectDomainAssetReference,
            NoLocalTarget,
        >(
            asset.into_raw(),
            0,
            None,
            request,
            None,
            &StandaloneBehaviorHost,
        )?;
        Ok(serde_json::to_vec(&result.attachment).unwrap())
    })
    .unwrap()
}
#[test]
fn original_cid_and_source_replay_the_same_full_attachment() {
    let (asset, request, context) = setup();
    let first = image(asset, &request, &context);
    assert_eq!(first, image(asset, &request, &context));
    let mut ids = SequenceIdGenerator::new(993_470_000);
    let next = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        ids.generate(),
        context.source_cursor(),
    );
    assert_ne!(first, image(asset, &request, &next));
    let next = ProjectDomainPrepareContext::new(
        context.project(),
        asset,
        context.command_id(),
        ProjectEditCursor {
            session: context.source_cursor().session,
            seq: 8,
        },
    );
    assert_ne!(first, image(asset, &request, &next));
    assert!(current_context().is_none());
}
#[test]
fn function_ports_and_entry_return_pins_replay_exactly() {
    let (asset, request, context) = setup();
    let raw = image(asset, &request, &context);
    let attachment: Option<
        BehaviorAttachment<cell_project::ProjectDomainAssetReference, NoLocalTarget>,
    > = serde_json::from_slice(&raw).unwrap();
    let attachment = attachment.unwrap();
    let port = |label: &str| {
        cell_semantics::SemanticValue::Object(BTreeMap::from([
            (
                "behavior.name".parse().unwrap(),
                cell_semantics::SemanticValue::Text(label.into()),
            ),
            (
                "behavior.type".parse().unwrap(),
                cell_semantics::SemanticValue::Text("number".into()),
            ),
        ]))
    };
    let mut function = request.clone();
    function.target = behavior::definition_ref(asset.into_raw(), attachment.source.definition_id());
    function.operation = "behavior.function_create".parse().unwrap();
    function.arguments = BTreeMap::from([
        (
            "behavior.name".parse().unwrap(),
            cell_semantics::SemanticValue::Text("f".into()),
        ),
        (
            "behavior.pure".parse().unwrap(),
            cell_semantics::SemanticValue::Bool(true),
        ),
        (
            "behavior.inputs".parse().unwrap(),
            cell_semantics::SemanticValue::List(vec![port("x")]),
        ),
        (
            "behavior.outputs".parse().unwrap(),
            cell_semantics::SemanticValue::List(vec![port("y")]),
        ),
    ]);
    function.expected_revision = Some(1);
    let run = || {
        with_confirmed_behavior_ids(asset, 1, &function, &context, || {
            let result = crate::attachment_authoring::apply_attachment_request(
                asset.into_raw(),
                1,
                Some(&attachment),
                &function,
                None,
                &StandaloneBehaviorHost,
            )?;
            Ok(serde_json::to_vec(&result.attachment).unwrap())
        })
        .unwrap()
    };
    assert_eq!(run(), run());
}
#[test]
fn owner_revision_and_nested_scope_fail_before_running_a_candidate() {
    let (asset, mut request, context) = setup();
    request.expected_revision = Some(1);
    assert!(
        with_confirmed_behavior_ids(
            asset,
            0,
            &request,
            &context,
            || -> Result<(), ProjectCommandError> { panic!("must not run") }
        )
        .is_err()
    );
    request.expected_revision = Some(0);
    let mut ids = SequenceIdGenerator::new(883_470_000);
    let foreign = ids.generate();
    assert!(
        with_confirmed_behavior_ids(
            foreign,
            0,
            &request,
            &context,
            || -> Result<(), ProjectCommandError> { panic!("must not run") }
        )
        .is_err()
    );
    with_confirmed_behavior_ids(asset, 0, &request, &context, || {
        let a: NodeId = fresh("test");
        assert!(with_confirmed_behavior_ids(asset, 0, &request, &context, || Ok(())).is_err());
        let b: NodeId = fresh("test");
        assert_ne!(a, b);
        Ok(())
    })
    .unwrap();
    assert!(current_context().is_none());
}
#[test]
fn error_and_unwind_restore_pure_authoring_and_complete_request_binds_namespace() {
    let (asset, request, context) = setup();
    let first = image(asset, &request, &context);
    assert!(confirmed_fresh::<NodeId>("without-source").is_err());
    let seed = |r: &SemanticActionRequest| {
        with_confirmed_behavior_ids(asset, 0, r, &context, || {
            confirmed_fresh::<NodeId>("same-role")
        })
        .unwrap()
    };
    let mut tampered = request.clone();
    tampered.arguments.insert(
        "behavior.name".parse().unwrap(),
        cell_semantics::SemanticValue::Text("different full request, same request id".into()),
    );
    assert_ne!(seed(&request), seed(&tampered));
    let mut altered = request.clone();
    altered.request_id = SequenceIdGenerator::new(993_470_033).generate();
    assert_ne!(first, image(asset, &altered, &context));
    let _: Result<(), _> = with_confirmed_behavior_ids(asset, 0, &request, &context, || {
        Err(invalid("candidate error"))
    });
    assert!(current_context().is_none());
    let _ = std::panic::catch_unwind(|| {
        let _: Result<(), _> = with_confirmed_behavior_ids(asset, 0, &request, &context, || {
            panic!("candidate unwind")
        });
    });
    assert!(current_context().is_none());
    let a: NodeId = fresh("pure");
    let b: NodeId = fresh("pure");
    assert_ne!(a, b);
    assert_eq!(first, image(asset, &request, &context));
}
