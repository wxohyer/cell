//! Background worker completion types and panic-safe thread dispatch helper.
use super::*;

pub(super) enum Finished {
    EditorUiReadback {
        header: editor_ui_engine::EditorUiPrivateReceipt,
        response: SyncSender<Reply>,
        delivery: SourceLease,
        check: Result<(), BridgeError>,
    },
    EditorUi {
        proof: FrozenEditorUiSource,
        intent: crate::automation::editor_ui_protocol::EditorUiHostIntent,
        check: Result<(), BridgeError>,
    },
    FunctionImportPrepared {
        source: SourceLease,
        result: Result<
            blueprint_editor::FunctionPackageImportCandidate,
            import_engine::ImportPreparationFailure,
        >,
    },
    FunctionExecution {
        source: SourceLease,
        result: Result<
            crate::function_package_execution::VerifiedFunctionPackageExecution,
            BridgeError,
        >,
    },
    FunctionCatalog {
        source: SourceLease,
        result: Reply,
    },
    PrivateReadback {
        header: PrivateDebugReceipt,
        response: SyncSender<Reply>,
        access: RuntimeAccess,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    ImportPrepared(
        Box<Result<scene_editor::PreparedGltfImport, import_engine::ImportPreparationFailure>>,
    ),
    ResourcePackagePrepared {
        source: SourceLease,
        result: Result<
            (cell_project::ImportRun, ProjectPreparedCommand),
            import_engine::ImportPreparationFailure,
        >,
    },
    ResourceExchange {
        source: SourceLease,
        result: Result<crate::resource_exchange_delivery::BuiltExchange, BridgeError>,
    },
    ImportCleaned {
        handle: String,
        result: Result<(), BridgeError>,
    },
    Runtime {
        source: SourceLease,
        intent: RuntimeIntent,
        access: Option<RuntimeAccess>,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    #[cfg(feature = "memory-authoring-test")]
    Reconciled {
        original_operation: String,
        source: SourceLease,
        result: Result<CompletedProjectOutcome, BridgeError>,
    },
    Publication {
        source: SourceLease,
        result: Result<publication_engine::BuiltPublication, BridgeError>,
    },
    ContextValue {
        source: SourceLease,
        result: Reply,
    },
    Value(Reply),
    Project {
        source: SourceLease,
        result: Result<CompletedProjectOutcome, BridgeError>,
    },
    View {
        intent: ViewIntent,
        asset: db::AssetId,
        expected_revision: cell_project::ProjectRevision,
        check: Result<(), BridgeError>,
    },
    Prepared {
        source: SourceLease,
        plan: Result<PreparedPlan, BridgeError>,
        apply_after: bool,
    },
}

pub(super) struct Completion {
    pub(super) id: String,
    pub(super) project: db::ProjectId,
    pub(super) generation: u64,
    pub(super) operation: String,
    pub(super) result: Finished,
}

impl Automation {
    /// Spawn a background worker that sends a `Completion` and wakes the Host, catching panics
    /// via `on_panic` so indeterminate outcomes are preserved without encouraging replay.
    pub(super) fn spawn_completion(
        &self,
        id: String,
        project: db::ProjectId,
        generation: u64,
        operation: String,
        work: impl FnOnce() -> Finished + Send + 'static,
        on_panic: impl FnOnce() -> Finished + Send + 'static,
    ) {
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
                .unwrap_or_else(|_| on_panic());
            let _ = tx.send(Completion {
                id,
                project,
                generation,
                operation,
                result,
            });
            wake();
        });
    }
}
