//! UI 资源编辑面板的真实编辑器命令流与端到端交互集成测试。

use super::super::blueprint_tests::{create_asset, fixture, open, settle};
use super::*;
use crate::project_controller::ProjectAssetTemplate;
use eui::{SemanticsAction, SemanticsActionRequest};
use eui_winit::{PlatformCapabilities, PlatformKind};
const SIZE: Vec2 = Vec2::new(1440., 1000.);
fn author_snapshot_mark(
    app: &CellEditor,
) -> Option<(
    cell_project::ProjectRevision,
    u64,
    bool,
    Option<cell_project::ProjectEditCursor>,
)> {
    app.project_controller.ui_snapshot().map(|snapshot| {
        #[cfg(feature = "memory-authoring-test")]
        let cursor = snapshot.edit_cursor;
        #[cfg(not(feature = "memory-authoring-test"))]
        let cursor = None;
        (
            snapshot.project_revision,
            snapshot.document_revision,
            snapshot.dirty,
            cursor,
        )
    })
}
fn pump(app: &mut CellEditor) {
    let frame = app.update(&Default::default(), SIZE);
    app.process_frame(frame, SIZE);
}
fn wait(app: &mut CellEditor) {
    let ready = |app: &CellEditor| {
        !app.ui_resource_author.needs_frame()
            && !app.project_controller.has_pending_operation()
            && !app.project_controller.has_pending_author_operation()
            && !app.project_controller.has_pending_publication()
            && app.ui_resource_author.context.is_some_and(|context| {
                app.ui_resource_author.verified == Some(context)
                    && app.project_controller.ui_resource_author_context_result()
                        == Ok(Some(context))
            })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if app.project_controller.has_pending_operation()
            || app.project_controller.has_pending_publication()
        {
            settle(app, None);
        }
        pump(app);
        if ready(app) {
            // The final full frame can schedule another form read or consume
            // an independently dispatched publication. Recheck that same
            // complete source instead of returning a previously ready frame.
            pump(app);
            if ready(app) {
                return;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}; expected={:?}; current={:?}; publication={}; read={}; submitted={}",
            app.ui_resource_author.status,
            app.ui_resource_author.context,
            app.project_controller.ui_resource_author_context_result(),
            app.project_controller.has_pending_publication(),
            app.ui_resource_author.read.is_some(),
            app.ui_resource_author.submitted.is_some()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

fn semantic(app: &mut CellEditor, id: WidgetId, action: SemanticsAction) {
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest { target: id, action });
    pump(app);
}
fn activate_checked(app: &mut CellEditor, id: WidgetId) {
    let semantics = app
        .declarative
        .runtime()
        .scene()
        .semantics_tree()
        .and_then(|tree| tree.find(id).cloned());
    let window_focused = app.declarative.runtime().scene().is_window_focused();
    let button = app.declarative.runtime().scene().with_widget(id, |widget| {
        let button = widget.as_any().downcast_ref::<Button>().unwrap();
        (button.is_enabled(), widget.bounds())
    });
    assert!(
        button.is_some_and(|(enabled, _)| enabled),
        "button={button:?}, status={}; expected={:?}; current={:?}; snapshot={:?}; pending={}; publication={}; background_reads={}; dirty={}; draft={}; read={}; submitted={}; verified={:?}; can_modify={}; author_pending={}; indices=({:?},{:?},{:?},{:?},{:?}); target={id:?}",
        app.ui_resource_author.status,
        app.ui_resource_author.context,
        app.project_controller.ui_resource_author_context_result(),
        author_snapshot_mark(app),
        app.project_controller.has_pending_operation(),
        app.project_controller.has_pending_publication(),
        app.project_controller.background_read_in_flight_for_test(),
        app.ui_resource_author.dirty,
        app.ui_resource_author
            .has_unconfirmed_draft(app.declarative.runtime().scene()),
        app.ui_resource_author.read.is_some(),
        app.ui_resource_author.submitted.is_some(),
        app.ui_resource_author.verified,
        app.project_controller.can_modify_project(),
        app.project_controller.has_pending_author_operation(),
        app.ui_resource_author.resource,
        app.ui_resource_author.parent,
        app.ui_resource_author.content,
        app.ui_resource_author.child_slot,
        app.ui_resource_author.local_slot
    );
    app.declarative
        .runtime_mut()
        .perform_semantics_action(SemanticsActionRequest {
            target: id,
            action: SemanticsAction::Activate,
        });
    let frame = app.update(&Default::default(), SIZE);
    assert!(
        frame
            .actions
            .iter()
            .any(|action| action.source == id && action.kind == UiActionKind::Activated),
        "no Activated action for {id:?}; actions={:?}; button={button:?}; semantics={semantics:?}; window_focused={window_focused}; focused={:?}; status={}",
        frame.actions,
        app.declarative.runtime().scene().focused_widget(),
        app.ui_resource_author.status
    );
    app.process_frame(frame, SIZE);
    eprintln!(
        "resource GUI action {id:?}: {}",
        app.ui_resource_author.status
    );
}
fn show(app: &mut CellEditor) {
    pump(app);
    let (already_visible, bounds) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.ids.activity_bar, |widget| {
            let activity = widget.as_any().downcast_ref::<ActivityBar>().unwrap();
            (
                activity.active_key() == Some("ui-resource-author")
                    && activity.sidebar_visible(),
                activity
                    .item_bounds_for_key("ui-resource-author")
                    .expect("formal UI resource activity item"),
            )
        })
        .unwrap();
    if !already_visible {
        let mut input = input::UiInputCollector::default();
        input.pointer_moved((bounds.min + bounds.max) * 0.5);
        input.primary_pressed();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.primary_released();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
    wait(app);
    assert!(
        app.ui_resource_author.verified.is_some(),
        "{}",
        app.ui_resource_author.status
    );
}
fn author(app: &CellEditor, asset: db::AssetId) -> cell_project::ProjectAuthorDocument {
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: revision,
            max_bytes: 32 * 1024 * 1024,
        },
        Default::default(),
    ))
    .unwrap()
}
fn author_command(
    app: &mut CellEditor,
    asset: db::AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    let document = author(app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let command = cell_project::ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: key(operation),
            arguments,
            expected_revision: Some(document.document.revision),
            dry_run: false,
        },
    };
    #[cfg(feature = "memory-authoring-test")]
    {
        let generation = app.project_controller.automation_generation();
        let cursor = session.edit_cursor().unwrap();
        let prepared = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            "正式 Session Command 构造资源 GUI 验证夹具".into(),
            document.project_revision,
            cursor,
        ))
        .unwrap();
        let accepted =
            pollster::block_on(session.apply_prepared_session_edit(prepared)).unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        let outcome = app.project_controller.consume_automation_session_result(
            session.manifest().project_id,
            generation,
            session.clone(),
            accepted,
        );
        settle(app, Some(outcome));
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    {
        let prepared = pollster::block_on(session.prepare_command(
            command,
            "正式 Command 构造资源 GUI 验证夹具".into(),
            document.project_revision,
        ))
        .unwrap();
        let result = pollster::block_on(session.apply_prepared(prepared)).unwrap();
        assert_eq!(
            result.status,
            cell_project::ProjectCommandStatus::Applied,
            "{result:?}"
        );
    }
    let outcome = app.project_controller.ui_refresh();
    settle(app, Some(outcome));
}
fn property_field(app: &mut CellEditor, name: &str) -> WidgetId {
    app.ui_resource_author
        .properties
        .as_mut()
        .expect("public constructor inspector")
        .output_mut()
        .id(name)
        .expect("formal inspector field")
}
fn select(app: &mut CellEditor, id: WidgetId, index: usize) {
    wait(app);
    semantic(app, id, SemanticsAction::ScrollIntoView);
    let bounds = app
        .declarative
        .runtime()
        .scene()
        .semantics_tree()
        .and_then(|tree| tree.find(id).map(|node| node.bounds))
        .expect("selected resource control exposed in the active UI page");
    let mut input = input::UiInputCollector::default();
    input.pointer_moved((bounds.min + bounds.max) * 0.5);
    input.primary_pressed();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    input.primary_released();
    let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
    app.process_frame(frame, SIZE);
    assert!(
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .is_open())
            .unwrap()
    );
    for key in std::iter::once(input::UiInputKey::Home)
        .chain(std::iter::repeat_n(input::UiInputKey::ArrowDown, index))
        .chain(std::iter::once(input::UiInputKey::Enter))
    {
        input.key_input(key.clone(), true, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.key_input(key, false, false);
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
    }
}
#[test]
fn real_resource_form_stages_slot_name_and_inserts_one_instance_through_project_command() {
    let (temp, mut app, _) = fixture();
    let child = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, child);
    let child_panel = {
        let doc = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap();
        doc.root
    };
    let outcome = app.project_controller.ui_select_node(child_panel);
    app.apply_project_outcome(outcome);
    show(&mut app);
    let session = app.project_controller.automation_session().unwrap();
    let before = author(&app, child);
    let history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let cursor_before_declare = session.edit_cursor().unwrap();
    let published_before_declare = before.project_revision;
    let name = app.ui_resource_author.id("resource-slot-name").unwrap();
    semantic(
        &mut app,
        name,
        SemanticsAction::SetValue("CancelledSlot".into()),
    );
    let cancel = app.ui_resource_author.id("resource-cancel").unwrap();
    activate_checked(&mut app, cancel);
    wait(&mut app);
    assert_eq!(author(&app, child), before);
    assert_eq!(session.history_state().unwrap(), history);
    let name = app.ui_resource_author.id("resource-slot-name").unwrap();
    semantic(
        &mut app,
        name,
        SemanticsAction::SetValue("CallerContent".into()),
    );
    assert_eq!(author(&app, child), before);
    assert!(
        app.ui_resource_author
            .has_unconfirmed_draft(app.declarative.runtime().scene())
    );
    let declare = app.ui_resource_author.id("resource-slot-declare").unwrap();
    activate_checked(&mut app, declare);
    wait(&mut app);
    let declared = author(&app, child);
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_eq!(declared.project_revision, published_before_declare);
        assert_eq!(declared.document.revision, before.document.revision + 1);
        let cursor = session.edit_cursor().unwrap();
        assert_eq!(cursor.session, cursor_before_declare.session);
        assert_eq!(cursor.seq, cursor_before_declare.seq + 1);
    }
    let doc = UiProjectAdapter::new()
        .decode_layout(&declared.document.bytes)
        .unwrap();
    assert!(
        doc.public_slots
            .values()
            .any(|s| s.name == "CallerContent" && s.target == child_panel),
        "status={} / slots={:?}",
        app.ui_resource_author.status,
        doc.public_slots
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    semantic(&mut app, declare, SemanticsAction::Activate);
    assert_eq!(author(&app, child), declared);
    // Setup public author declarations through the same exposed command
    // port; later constructor edits are made only through real EUI intents.
    author_command(
        &mut app,
        child,
        blueprint_editor::behavior::behavior_owner_ref(child.into_raw()),
        "behavior.ensure",
        BTreeMap::new(),
    );
    let child_doc = UiProjectAdapter::new()
        .decode_layout(&author(&app, child).document.bytes)
        .unwrap();
    let definition = child_doc
        .attachment
        .as_ref()
        .unwrap()
        .source
        .definition_id();
    author_command(
        &mut app,
        child,
        blueprint_editor::behavior::definition_ref(child.into_raw(), definition),
        "behavior.variable_create",
        BTreeMap::from([
            (key("behavior.name"), SemanticValue::Text("Count".into())),
            (key("behavior.type"), SemanticValue::Text("number".into())),
        ]),
    );
    let child_doc = UiProjectAdapter::new()
        .decode_layout(&author(&app, child).document.bytes)
        .unwrap();
    let variable = child_doc
        .attachment
        .as_ref()
        .unwrap()
        .source
        .inline_definition()
        .unwrap()
        .variables[0]
        .id;
    author_command(
        &mut app,
        child,
        blueprint_editor::behavior::definition_ref(child.into_raw(), definition),
        "behavior.interface_create",
        BTreeMap::from([
            (key("behavior.name"), SemanticValue::Text("Count".into())),
            (key("behavior.kind"), SemanticValue::Text("property".into())),
            (
                key("behavior.mode"),
                SemanticValue::Text("read_write".into()),
            ),
            (
                key("behavior.variable"),
                SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                    child.into_raw(),
                    definition,
                    "variables",
                    variable,
                ))),
            ),
        ]),
    );
    let declared = author(&app, child);
    let owner = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, owner);
    let parent = {
        let doc = app
            .project_controller
            .ui_snapshot()
            .unwrap()
            .document
            .as_ref()
            .unwrap();
        doc.root
    };
    let outcome = app.project_controller.ui_select_node(parent);
    app.apply_project_outcome(outcome);
    show(&mut app);
    let original = author(&app, owner);
    let history = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let cursor_before_create = session.edit_cursor().unwrap();
    let index = app
        .ui_resource_author
        .resources
        .iter()
        .position(|r| r.asset == child)
        .unwrap();
    let choice = app.ui_resource_author.id("resource-choice").unwrap();
    select(&mut app, choice, index);
    assert_eq!(author(&app, owner), original);
    let create = app.ui_resource_author.id("resource-create").unwrap();
    activate_checked(&mut app, create);
    wait(&mut app);
    let after = author(&app, owner);
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_eq!(after.project_revision, original.project_revision);
        assert_eq!(after.document.revision, original.document.revision + 1);
        let cursor = session.edit_cursor().unwrap();
        assert_eq!(cursor.session, cursor_before_create.session);
        assert_eq!(cursor.seq, cursor_before_create.seq + 1);
    }
    let doc = UiProjectAdapter::new()
        .decode_layout(&after.document.bytes)
        .unwrap();
    let instance_node = doc
        .nodes
        .values()
        .find(|n| n.resource_instance.is_some())
        .unwrap()
        .id;
    let instances = doc
        .nodes
        .values()
        .filter_map(|n| n.resource_instance.as_ref())
        .collect::<Vec<_>>();
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].resource.asset, child);
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    assert!(app.execute_command_id(crate::command::CellEditorCommand::Undo.id()));
    settle(&mut app, None);
    assert_eq!(author(&app, owner).document.bytes, original.document.bytes);
    assert!(app.execute_command_id(crate::command::CellEditorCommand::Redo.id()));
    settle(&mut app, None);
    assert_eq!(author(&app, owner).document.bytes, after.document.bytes);
    let outcome = app.project_controller.ui_select_node(instance_node);
    app.apply_project_outcome(outcome);
    show(&mut app);
    assert_eq!(app.ui_resource_author.exports.len(), 1);
    let field = property_field(&mut app, "slot-value");
    semantic(&mut app, field, SemanticsAction::SetValue("9".into()));
    let constructor_before = author(&app, owner);
    // A simultaneous main-resource draft cannot be silently discarded by
    // confirming a constructor field.
    let resource_name = app.ui_resource_author.id("resource-name").unwrap();
    semantic(
        &mut app,
        resource_name,
        SemanticsAction::SetValue("Unconfirmed name".into()),
    );
    let apply = property_field(&mut app, "slot-apply");
    activate_checked(&mut app, apply);
    assert_eq!(author(&app, owner), constructor_before);
    assert!(
        app.ui_resource_author
            .has_resource_draft(app.declarative.runtime().scene())
    );
    let cancel = app.ui_resource_author.id("resource-cancel").unwrap();
    activate_checked(&mut app, cancel);
    wait(&mut app);
    let field = property_field(&mut app, "slot-value");
    semantic(&mut app, field, SemanticsAction::SetValue("9".into()));
    let apply = property_field(&mut app, "slot-apply");
    activate_checked(&mut app, apply);
    wait(&mut app);
    let property_doc = UiProjectAdapter::new()
        .decode_layout(&author(&app, owner).document.bytes)
        .unwrap();
    assert_eq!(
        property_doc.nodes[&instance_node]
            .resource_instance
            .as_ref()
            .unwrap()
            .properties
            .values()
            .next()
            .unwrap()
            .value,
        blueprint_editor::AuthorValue::Number(9.)
    );
    let reset = property_field(&mut app, "slot-reset");
    activate_checked(&mut app, reset);
    wait(&mut app);
    let property_doc = UiProjectAdapter::new()
        .decode_layout(&author(&app, owner).document.bytes)
        .unwrap();
    assert!(
        property_doc.nodes[&instance_node]
            .resource_instance
            .as_ref()
            .unwrap()
            .properties
            .is_empty()
    );
    let outcome = app
        .project_controller
        .ui_create_widget("Label", Some(parent));
    settle(&mut app, Some(outcome));
    let local = UiProjectAdapter::new()
        .decode_layout(&author(&app, owner).document.bytes)
        .unwrap()
        .nodes
        .values()
        .find(|node| node.tag == "Label")
        .unwrap()
        .id;
    let outcome = app.project_controller.ui_select_node(instance_node);
    app.apply_project_outcome(outcome);
    show(&mut app);
    let index = app
        .ui_resource_author
        .contents
        .iter()
        .position(|entry| entry.0 == local)
        .unwrap();
    let content = app.ui_resource_author.id("resource-content").unwrap();
    select(&mut app, content, index);
    let choice = app.ui_resource_author.id("resource-child-slot").unwrap();
    select(&mut app, choice, 0);
    let attach = app
        .ui_resource_author
        .id("resource-content-attach")
        .unwrap();
    activate_checked(&mut app, attach);
    wait(&mut app);
    let content_doc = UiProjectAdapter::new()
        .decode_layout(&author(&app, owner).document.bytes)
        .unwrap();
    assert_eq!(content_doc.parent_of(local), Some(instance_node));
    assert!(
        content_doc.nodes[&instance_node]
            .children
            .iter()
            .any(|edge| edge.child == local && edge.public_slot.is_some())
    );
    let index = app
        .ui_resource_author
        .contents
        .iter()
        .position(|entry| entry.0 == local)
        .unwrap();
    let content = app.ui_resource_author.id("resource-content").unwrap();
    select(&mut app, content, index);
    let index = app
        .ui_resource_author
        .parents
        .iter()
        .position(|entry| entry.0 == parent)
        .unwrap();
    let target = app.ui_resource_author.id("resource-parent").unwrap();
    select(&mut app, target, index);
    let detach = app
        .ui_resource_author
        .id("resource-content-detach")
        .unwrap();
    activate_checked(&mut app, detach);
    wait(&mut app);
    let after = author(&app, owner);
    let content_doc = UiProjectAdapter::new()
        .decode_layout(&after.document.bytes)
        .unwrap();
    assert_eq!(content_doc.parent_of(local), Some(parent));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    drop(session);
    drop(app);
    let mut reopened = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        PlatformKind::Windows,
    ));
    reopened
        .project_controller
        .set_user_state_root_for_test(temp.path().join("user-state"));
    let outcome =
        reopened
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temp.path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, owner);
    assert_eq!(
        author(&reopened, owner).document.bytes,
        after.document.bytes
    );
    open(&mut reopened, child);
    assert_eq!(
        author(&reopened, child).document.bytes,
        declared.document.bytes
    );
}
/// Faults are denials at the real authority transport. Every successful query,
/// adapter and command delegates to the original Core/Principal, and this one
/// wrapper identity is installed before creating or reading the UI resource.
mod busy_qualification_tests {
    use super::*;
    use cell_project::*;
    use cell_storage::OperationContext;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };
    struct ResourceGate {
        inner: ProjectSessionHandle,
        foreground: std::thread::ThreadId,
        busy: AtomicBool,
        injected: AtomicUsize,
        commands: AtomicUsize,
        after_reply: AtomicBool,
        reply_release: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        reply_ready: AtomicBool,
        phase: Mutex<&'static str>,
    }
    impl ResourceGate {
        fn note_call(&self, name: &str) {
            if matches!(
                name,
                "execute_command_at_revision"
                    | "accept_session_edit"
                    | "prepare_session_edit"
                    | "apply_prepared_session_edit"
                    | "prepare_command"
                    | "apply_prepared"
                    | "execute_command"
                    | "save_all_session_edits"
                    | "save_all_session_edits_with_history"
                    | "save_document_session_edits"
            ) {
                self.commands.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn arm(&self, phase: &'static str) {
            *self.phase.lock().unwrap() = phase;
            self.busy.store(true, Ordering::Release);
        }
    }
    macro_rules! forward {
    ($(
        $(#[$attribute:meta])*
        fn $name:ident $(<$generic:lifetime>)? (
            &$($borrow:lifetime)? self $(, $argument:ident: $type:ty)* $(,)?
        ) -> $result:ty;
    )*) => {
        $(
            $(#[$attribute])*
            fn $name $(<$generic>)? (
                &$($borrow)? self $(, $argument: $type)*
            ) -> $result {
                self.note_call(stringify!($name));
                self.inner.$name($($argument),*)
            }
        )*
    };
}

    impl ProjectSessionQueryPort for ResourceGate {
        forward! {
            fn supports_local_paths(&self) -> bool;
            fn query_local_project_root(&self,project:db::ProjectId,revision:ProjectRevision)->ProjectSessionFuture<'_,std::path::PathBuf>;
            fn prepared_command_outcome<'a>(&'a self,ticket:&'a ProjectPreparedOutcomeTicket)->ProjectSessionFuture<'a,ProjectPreparedCommandOutcome>;
            fn has_unsaved_author_changes(&self)->Result<bool,ProjectSessionPortError>;
            fn read_asset_metadata_batch(&self,project:db::ProjectId,assets:Vec<db::AssetId>,revision:ProjectRevision)->ProjectSessionFuture<'_,Vec<AuthorizedAssetEntry>>;
            fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn edit_cursor(&self) -> Result<ProjectEditCursor, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn session_is_fully_published(&self, project: db::ProjectId, cursor: ProjectEditCursor) -> Result<bool, ProjectSessionPortError>;
            #[cfg(feature = "memory-authoring-test")]
            fn recovery_candidates(&self) -> ProjectSessionFuture<'_, Vec<cell_project::session_recovery::RecoveryCandidate>>;
            #[cfg(feature = "memory-authoring-test")]
            fn reconcile_session_recovery(&self, request: cell_project::session_recovery::RecoveryReconciliationRequest) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
            fn resource_package_companions(&self, assets: &[db::AssetId], revision: ProjectRevision) -> Result<Vec<db::AssetId>, ProjectSessionPortError>;
            fn read_saved_author_document(&self, request: ProjectSavedAuthorDocumentRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectSavedAuthorDocument>;
            fn saved_publication_snapshot(&self, project: db::ProjectId, expected: ProjectRevision) -> ProjectSessionFuture<'_, cell_project::ProjectSavedPublicationSnapshot>;
            fn read_saved_publication_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
            fn read_resource_blob(&self, request: ProjectResourceBlobRequest, context: OperationContext) -> ProjectSessionFuture<'_, ProjectResourceBlob>;
            fn read_asset_metadata(&self, project: db::ProjectId, asset: db::AssetId, revision: ProjectRevision) -> ProjectSessionFuture<'_, AuthorizedAssetEntry>;
            fn query_assets(&self, request: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage>;
            fn query_entrypoint(&self, query: ProjectEntrypointQuery) -> ProjectSessionFuture<'_, ProjectEntrypointView>;
            fn manifest(&self) -> &db::ProjectManifest;
            fn query_project_settings(&self, query: ProjectSettingsQuery) -> ProjectSessionFuture<'_, ProjectSettingsView>;
            fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError>;
            fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
            fn current_browser_snapshot(&self, location: Option<&ProjectEntryRef>) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError>;
            fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError>;
            fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError>;
        }

        fn authorize_asset_views(
            &self,
            project: db::ProjectId,
            assets: &[db::AssetId],
            revision: ProjectRevision,
        ) -> Result<(), ProjectSessionPortError> {
            if std::thread::current().id() == self.foreground
                && self.busy.swap(false, Ordering::AcqRel)
            {
                self.injected.fetch_add(1, Ordering::SeqCst);
                eprintln!(
                    "UI_RESOURCE_BUSY_INJECT operation=authorize_asset_views phase={} project={project} assets={assets:?} revision={revision:?}",
                    *self.phase.lock().unwrap()
                );
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "controlled resource qualification",
                    "one real-authority transport query is temporarily unavailable",
                ));
            }
            self.inner.authorize_asset_views(project, assets, revision)
        }
        fn query_domain(
            &self,
            request: ProjectDomainQuery,
        ) -> ProjectSessionFuture<'_, ProjectDomainView> {
            let future = self.inner.query_domain(request);
            Box::pin(async move {
                let reply = future.await;
                if reply.is_ok() && self.after_reply.swap(false, Ordering::AcqRel) {
                    self.arm("contract reply");
                    let release = self.reply_release.lock().unwrap().take();
                    self.reply_ready.store(true, Ordering::Release);
                    if let Some(release) = release {
                        if release
                            .recv_timeout(std::time::Duration::from_secs(30))
                            .is_err()
                        {
                            return Err(ProjectSessionPortError::new(
                                ProjectSessionErrorCode::Cancelled,
                                "controlled contract delivery",
                                "diagnostic gate was not released",
                            ));
                        }
                    }
                }
                reply
            })
        }
        #[cfg(feature = "memory-authoring-test")]
        fn session_author_image(
            &self,
            project: db::ProjectId,
            asset: db::AssetId,
            revision: ProjectRevision,
            cursor: ProjectEditCursor,
            max_bytes: u64,
        ) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
            self.inner
                .session_author_image(project, asset, revision, cursor, max_bytes)
        }
        fn read_author_document(
            &self,
            request: ProjectAuthorDocumentRequest,
            context: OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
            self.inner.read_author_document(request, context)
        }
    }

    impl ProjectSessionAdapterPort for ResourceGate {
        forward! {
            fn configure_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
            fn register_entrypoint_policy(&self, policy: ProjectEntrypointPolicy) -> Result<(), ProjectSessionPortError>;
            fn register_domain_adapter(&self, adapter: Arc<dyn ProjectDomainAdapter>) -> Result<(), ProjectSessionPortError>;
            fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError>;
            fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError>;
        }
    }

    impl ProjectSessionCommandPort for ResourceGate {
        #[cfg(feature = "memory-authoring-test")]
        fn save_document_session_edits(
            &self,
            id: ProjectCommandId,
            asset: db::AssetId,
            label: String,
            revision: ProjectRevision,
            cursor: ProjectEditCursor,
        ) -> ProjectSessionFuture<'_, ProjectSessionSaveResult> {
            self.note_call("save_document_session_edits");
            self.inner
                .save_document_session_edits(id, asset, label, revision, cursor)
        }
        forward! {
            #[cfg(feature="memory-authoring-test")]
            fn prepare_session_edit(&self,id:ProjectCommandId,command:ProjectCommand,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionEdit>;
            #[cfg(feature="memory-authoring-test")]
            fn apply_prepared_session_edit(&self,plan:ProjectPreparedSessionEdit)->ProjectSessionFuture<'_,ProjectSessionEditResult>;
            #[cfg(feature="memory-authoring-test")]
            fn prepare_session_save(&self,id:ProjectCommandId,asset:Option<db::AssetId>,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
            #[cfg(feature="memory-authoring-test")]
            fn prepare_session_save_scoped(&self,id:ProjectCommandId,scope:ProjectSessionSaveScope,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectPreparedSessionSave>;
            #[cfg(feature="memory-authoring-test")]
            fn save_settings_session_edits(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
            #[cfg(feature="memory-authoring-test")]
            fn apply_prepared_session_save(&self,plan:ProjectPreparedSessionSave)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
            #[cfg(feature="memory-authoring-test")]
            fn save_all_session_edits_with_history(&self,id:ProjectCommandId,label:String,revision:ProjectRevision,cursor:ProjectEditCursor,history:ProjectSessionSaveHistory)->ProjectSessionFuture<'_,ProjectSessionSaveResult>;
            fn retire_import_if_not_published<'a>(&'a self,run:&'a ImportRun,context:OperationContext)->ProjectSessionFuture<'a,bool>;
            fn execute_command_at_revision(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn accept_session_edit(&self, id: ProjectCommandId, command: ProjectCommand, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn accept_prepared_session_edit(&self, plan: ProjectPreparedCommand, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionEditResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn save_all_session_edits(&self, id: ProjectCommandId, label: String, revision: ProjectRevision, cursor: ProjectEditCursor) -> ProjectSessionFuture<'_, ProjectSessionSaveResult>;
            #[cfg(feature = "memory-authoring-test")]
            fn flush_session_recovery(&self) -> ProjectSessionFuture<'_, u64>;
            #[cfg(feature = "memory-authoring-test")]
            fn restore_session_recovery(&self, paths: Vec<cell_storage::VirtualPath>) -> ProjectSessionFuture<'_, cell_project::session_recovery::RecoveryRestoreReport>;
            fn begin_import(&self, budget: ImportBudget, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ImportRun>;
            fn stage_import_blob<'a>(&'a self, run: &'a ImportRun, bytes: &'a [u8], context: OperationContext) -> ProjectSessionFuture<'a, StagedBlob>;
            fn seal_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, SealedImport>;
            fn cancel_import<'a>(&'a self, run: &'a ImportRun, context: OperationContext) -> ProjectSessionFuture<'a, ()>;
            fn prepare_import_graph(&self, seal: SealedImport, graph: ImportCandidateGraph, destination: ProjectEntryRef, label: String, revision: ProjectRevision, context: OperationContext) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
            fn prepare_command(&self, command: ProjectCommand, label: String, revision: ProjectRevision) -> ProjectSessionFuture<'_, ProjectPreparedCommand>;
            fn apply_prepared(&self, plan: ProjectPreparedCommand) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            fn execute_command<'a>(&'a self, command: ProjectCommand, label: String) -> ProjectSessionFuture<'a, ProjectCommandResult>;
        }
    }

    impl ProjectSessionExternalPort for ResourceGate {
        forward! {
            fn poll_external_changes(&self) -> Result<ProjectSessionExternalState, ProjectSessionPortError>;
            fn prepare_external_changes(&self) -> ProjectSessionFuture<'_, ExternalChangePlan>;
            fn apply_external_changes(&self, plan: ExternalChangePlan, resolutions: BTreeMap<String, ExternalChangeResolution>) -> ProjectSessionFuture<'_, ProjectCommandResult>;
            fn recover_failed_publication_and_reset_history(&self,revision:ProjectRevision)->ProjectSessionFuture<'_,()>;
            fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()>;
        }
    }
    struct GateProvider {
        inner: DesktopProjectStoreProvider,
        foreground: std::thread::ThreadId,
        sessions: Mutex<Vec<Arc<ResourceGate>>>,
    }
    impl GateProvider {
        fn wrap(&self, inner: ProjectSessionHandle) -> ProjectSessionHandle {
            let mut sessions = self.sessions.lock().unwrap();
            if let Some(existing) = sessions
                .iter()
                .find(|gate| ProjectSessionHandle::ptr_eq(&gate.inner, &inner))
            {
                return existing.clone();
            }
            let gate = Arc::new(ResourceGate {
                inner,
                foreground: self.foreground,
                busy: AtomicBool::new(false),
                injected: AtomicUsize::new(0),
                commands: AtomicUsize::new(0),
                after_reply: AtomicBool::new(false),
                reply_release: Mutex::new(None),
                reply_ready: AtomicBool::new(false),
                phase: Mutex::new("disarmed"),
            });
            sessions.push(gate.clone());
            gate
        }
    }
    impl ProjectStoreProvider for GateProvider {
        fn capabilities(&self) -> ProjectStoreCapabilities {
            self.inner.capabilities()
        }
        fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            self.inner.list_projects()
        }
        fn list_recent_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            self.inner.list_recent_projects()
        }
        fn remember_recent_project(
            &self,
            record: ProjectStoreRecord,
        ) -> ProjectStoreFuture<'_, ()> {
            self.inner.remember_recent_project(record)
        }
        fn create_project(
            &self,
            request: ProjectCreateRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                self.inner
                    .create_project(request)
                    .await
                    .map(|session| self.wrap(session))
            })
        }
        fn import_project(
            &self,
            request: ProjectImportRequest,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                self.inner
                    .import_project(request)
                    .await
                    .map(|session| self.wrap(session))
            })
        }
        fn open_project(
            &self,
            locator: ProjectLocator,
            mode: ProjectAccessMode,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                self.inner
                    .open_project(locator, mode)
                    .await
                    .map(|session| self.wrap(session))
            })
        }
        fn open_project_with_read_admission(
            &self,
            locator: ProjectLocator,
            mode: ProjectAccessMode,
            admission: Option<ProjectReadAdmissionHandle>,
        ) -> Result<ProjectStoreFuture<'_, ProjectSessionHandle>, ProjectStoreError>
        {
            let future = self
                .inner
                .open_project_with_read_admission(locator, mode, admission)?;
            Ok(Box::pin(async move {
                future.await.map(|session| self.wrap(session))
            }))
        }
        fn open_project_readonly_recovery(
            &self,
            locator: ProjectLocator,
            project: db::ProjectId,
        ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
            Box::pin(async move {
                self.inner
                    .open_project_readonly_recovery(locator, project)
                    .await
                    .map(|session| self.wrap(session))
            })
        }
        fn delete_project(&self, locator: ProjectLocator) -> ProjectStoreFuture<'_, ()> {
            self.inner.delete_project(locator)
        }
        fn read_user_state(
            &self,
            project: db::ProjectId,
            key: &str,
        ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
            self.inner.read_user_state(project, key)
        }
        fn write_user_state(
            &self,
            project: db::ProjectId,
            key: &str,
            bytes: Vec<u8>,
        ) -> ProjectStoreFuture<'_, ()> {
            self.inner.write_user_state(project, key, bytes)
        }
    }
    fn fixture_with_gate() -> (
        tempfile::TempDir,
        CellEditor,
        db::AssetId,
        Arc<ResourceGate>,
    ) {
        let temporary = tempfile::tempdir().unwrap();
        let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
            PlatformKind::Windows,
        ));
        let provider = Arc::new(GateProvider {
            inner: DesktopProjectStoreProvider::with_user_state_root(
                temporary.path().join("user-state"),
            ),
            foreground: std::thread::current().id(),
            sessions: Mutex::new(Vec::new()),
        });
        crate::project_controller::tests::install_store_provider_for_ui_test(
            &mut app.project_controller,
            provider.clone(),
        );
        let created = app.project_controller.create_project(
            crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("resource-gate.cell")
                    .to_string_lossy()
                    .into_owned(),
            ),
        );
        settle(&mut app, Some(created));
        let gate = {
            let sessions = provider.sessions.lock().unwrap();
            assert_eq!(
                sessions.len(),
                1,
                "the store returns one stable wrapper for the real Core"
            );
            sessions[0].clone()
        };
        let asset = create_asset(&mut app, ProjectAssetTemplate::Ui);
        open(&mut app, asset);
        show(&mut app);
        let saved = app.project_controller.save_project();
        settle(&mut app, Some(saved));
        wait(&mut app);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app
            .project_controller
            .background_poll_observation_for_test()
            .blocks_author_boundary()
        {
            pump(&mut app);
            // The real App gates its idle cache lane on a GPU host. This
            // source-only fixture services the existing metadata/cache lookup
            // entry explicitly; it does not generate a thumbnail or skip IO.
            app.project_controller
                .request_asset_thumbnail_cache_lookup();
            assert!(
                std::time::Instant::now() < deadline,
                "fixture setup must drain real source work: {}",
                app.project_controller.source_busy_observation_for_test()
            );
            std::thread::yield_now();
        }
        wait(&mut app);
        (temporary, app, asset, gate)
    }
    fn enabled(app: &CellEditor, key: &str) -> bool {
        let id = app.ui_resource_author.id(key).unwrap();
        app.declarative
            .runtime()
            .scene()
            .with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<Button>()
                    .unwrap()
                    .is_enabled()
            })
            .unwrap()
    }
    fn capture_real_dock_selection(
        app: &mut CellEditor,
    ) -> (UiAction, input::UiInputCollector) {
        let id = app.ui_resource_author.id("resource-dock").unwrap();
        semantic(app, id, SemanticsAction::ScrollIntoView);
        let bounds = app
            .declarative
            .runtime()
            .scene()
            .semantics_tree()
            .and_then(|tree| tree.find(id).map(|node| node.bounds))
            .expect("the visible resource Select has canonical screen bounds");
        let mut input = input::UiInputCollector::default();
        input.pointer_moved((bounds.min + bounds.max) * 0.5);
        input.primary_pressed();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        input.primary_released();
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        assert!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Select>()
                    .unwrap()
                    .is_open())
                .unwrap(),
            "actual pointer must open the resource Select"
        );
        for key in [input::UiInputKey::Home, input::UiInputKey::Enter] {
            for pressed in [true, false] {
                input.key_input(key.clone(), pressed, false);
                let mut frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
                if let Some(action) = frame
                    .actions
                    .iter()
                    .find(|action| {
                        action.source == id && action.kind == UiActionKind::SelectionChanged
                    })
                    .cloned()
                {
                    // Keep normal frame work; consume this actual EUI semantic
                    // action once below, under one precise transport denial.
                    frame.actions.retain(|action| {
                        !(action.source == id && action.kind == UiActionKind::SelectionChanged)
                    });
                    app.process_frame(frame, SIZE);
                    if pressed {
                        input.key_input(key.clone(), false, false);
                    }
                    return (action, input);
                }
                app.process_frame(frame, SIZE);
            }
        }
        panic!("real Select did not produce its SelectionChanged action");
    }
    #[test]
    fn one_busy_ready_query_disables_then_recovers_without_retiring_author_source() {
        let (_temporary, mut app, asset, gate) = fixture_with_gate();
        let context = app.ui_resource_author.context.unwrap();
        let before = author(&app, asset);
        let history = gate.inner.history_state().unwrap();
        let cursor = gate.inner.author_cursor().unwrap();
        let commands = gate.commands.load(Ordering::SeqCst);
        assert!(enabled(&app, "resource-slot-declare"));
        gate.arm("ready editable");
        app.sync_ui_resource_form();
        assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
        assert!(!enabled(&app, "resource-slot-declare"));
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert_eq!(app.ui_resource_author.verified, Some(context));
        wait(&mut app);
        assert!(enabled(&app, "resource-slot-declare"));
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert_eq!(author(&app, asset), before);
        assert_eq!(gate.inner.history_state().unwrap(), history);
        assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
        assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
        eprintln!(
            "UI_RESOURCE_BUSY_PHASE ready recovered=true context={context:?} status={}",
            app.ui_resource_author.status
        );
    }
    #[test]
    fn one_busy_selection_guard_records_actual_choice_and_recovers_same_authority() {
        let (_temporary, mut app, asset, gate) = fixture_with_gate();
        let context = app.ui_resource_author.context.unwrap();
        let before = author(&app, asset);
        let history = gate.inner.history_state().unwrap();
        let cursor = gate.inner.author_cursor().unwrap();
        let commands = gate.commands.load(Ordering::SeqCst);
        let original = app.ui_resource_author.dock;
        let (action, mut input) = capture_real_dock_selection(&mut app);
        gate.arm("SelectionChanged");
        assert!(app.handle_ui_resource_author_action(&action));
        assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
        let after = app.ui_resource_author.dock;
        let status = app.ui_resource_author.status.clone();
        assert_eq!(
            after, original,
            "a rejected selection must not silently stage or replay the offered value"
        );
        assert_eq!(status, "来源暂时忙，请稍后重试本次选择");
        let frame = app.update(&input.next_frame_with_delta(None, 0.), SIZE);
        app.process_frame(frame, SIZE);
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert_eq!(app.ui_resource_author.verified, Some(context));
        wait(&mut app);
        assert!(enabled(&app, "resource-slot-declare"));
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert_eq!(author(&app, asset), before);
        assert_eq!(gate.inner.history_state().unwrap(), history);
        assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
        assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
        eprintln!(
            "UI_RESOURCE_BUSY_PHASE selection before={original} offered={:?} after={after} recovered=true rejected_status={status:?} current_status={:?} context={context:?}",
            action.value, app.ui_resource_author.status
        );
    }
    #[test]
    fn one_busy_contract_reply_qualification_preserves_read_and_completes_same_source() {
        let (_temporary, mut app, asset, gate) = fixture_with_gate();
        let before = author(&app, asset);
        let history = gate.inner.history_state().unwrap();
        let cursor = gate.inner.author_cursor().unwrap();
        let commands = gate.commands.load(Ordering::SeqCst);
        let (release, released) = std::sync::mpsc::channel();
        *gate.reply_release.lock().unwrap() = Some(released);
        gate.after_reply.store(true, Ordering::Release);
        app.refresh_ui_resource_author().unwrap();
        let context = app.ui_resource_author.context.unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !gate.reply_ready.load(Ordering::Acquire) {
            app.poll_ui_resource_author();
            assert!(
                std::time::Instant::now() < deadline,
                "real contract reply not delivered"
            );
            std::thread::yield_now();
        }
        app.poll_ui_resource_author();
        assert_eq!(gate.injected.load(Ordering::SeqCst), 1);
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert!(app.ui_resource_author.read.is_some());
        release.send(()).unwrap();
        wait(&mut app);
        assert_eq!(app.ui_resource_author.context, Some(context));
        assert_eq!(app.ui_resource_author.verified, Some(context));
        assert!(enabled(&app, "resource-slot-declare"));
        assert_eq!(author(&app, asset), before);
        assert_eq!(gate.inner.history_state().unwrap(), history);
        assert_eq!(gate.inner.author_cursor().unwrap(), cursor);
        assert_eq!(gate.commands.load(Ordering::SeqCst), commands);
        eprintln!(
            "UI_RESOURCE_BUSY_PHASE contract recovered=true context={context:?} status={}",
            app.ui_resource_author.status
        );
    }
}
