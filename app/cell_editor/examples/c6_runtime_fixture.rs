//! Candidate Editor example, prepared outside the frozen source tree.
//! c6_runtime_fixture <NEW /Volumes/App/codex/Cell-editor-cli/c6-prep/qa/DIR> [INPUT.cellfn]
//! Creates four closed saved projects; never starts a Run or grants execution.
#[cfg(not(all(not(target_arch = "wasm32"), feature = "memory-first-authoring")))]
fn main() {
    eprintln!("requires Native memory-first-authoring");
    std::process::exit(5);
}
#[cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    fixture::run()
}

#[cfg(all(not(target_arch = "wasm32"), feature = "memory-first-authoring"))]
mod fixture {
    use blueprint_editor::{
        BlueprintDefinition, BlueprintNodeRegistry, GraphTarget, NodeId, NodeTemplate as T,
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::*;
    use cell_semantics::{
        SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue as V,
    };
    use cell_storage::OperationContext;
    use db::{AssetId, AssetKind, BlobId};
    use serde_json::{Value, json};
    use std::{
        collections::{BTreeMap, BTreeSet},
        error::Error,
        fs::OpenOptions,
        io::{Read, Write},
        path::{Component, Path, PathBuf},
    };
    use ui_editor::{
        UiProjectAdapter,
        author_commands::{UiAuthorCommandPlan, UiPropertyEdit},
    };
    const ROOT: &str = "/Volumes/App/codex/Cell-editor-cli/c6-prep/qa";
    const DEFAULT_PACKAGE: &str = "/Volumes/App/codex/Cell-editor-cli/c5b/inputs/probe.cellfn";
    const DOCUMENT_LIMIT: u64 = 32 * 1024 * 1024;
    type Result<T> = std::result::Result<T, Box<dyn Error>>;
    fn n(value: &str) -> SemanticName {
        value.parse().expect("reviewed static semantic name")
    }
    fn request_id() -> cell_semantics::SemanticRequestId {
        SystemIdGenerator.generate()
    }
    fn command_id() -> ProjectCommandId {
        SystemIdGenerator.generate()
    }
    fn revision(session: &ProjectSessionHandle) -> Result<ProjectRevision> {
        Ok(ProjectRevision::new(
            session.current_explorer_snapshot()?.generation,
        ))
    }
    async fn accept(session: &ProjectSessionHandle, command: ProjectCommand) -> Result<()> {
        let cursor = session.edit_cursor()?;
        let revision = revision(session)?;
        let history = session.history_state()?;
        let plan = session
            .prepare_session_edit(
                command_id(),
                command,
                "C6 formal QA fixture".into(),
                revision,
                cursor,
            )
            .await?;
        if session.edit_cursor()? != cursor
            || ProjectRevision::new(session.current_explorer_snapshot()?.generation) != revision
            || session.history_state()? != history
        {
            return Err("reviewed preparation changed author authority before acceptance".into());
        }
        let receipt = session.apply_prepared_session_edit(plan).await?;
        if receipt.status != ProjectSessionEditStatus::AcceptedInSession
            || receipt.from != cursor
            || receipt.published_revision != revision
            || receipt.to.session != cursor.session
            || Some(receipt.to.seq) != cursor.seq.checked_add(1)
        {
            return Err(format!(
                "formal edit did not accept the original author prefix once: {receipt:?}"
            )
            .into());
        }
        Ok(())
    }
    async fn author(
        session: &ProjectSessionHandle,
        asset: AssetId,
    ) -> Result<ProjectAuthorDocument> {
        Ok(session
            .read_author_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset,
                    expected_project_revision: revision(session)?,
                    max_bytes: DOCUMENT_LIMIT,
                },
                OperationContext::default(),
            )
            .await?)
    }
    async fn action(
        session: &ProjectSessionHandle,
        asset: AssetId,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, V>,
    ) -> Result<()> {
        let source = author(session, asset).await?;
        accept(
            session,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: request_id(),
                    target,
                    operation: n(operation),
                    arguments,
                    expected_revision: Some(source.document.revision),
                    dry_run: false,
                },
            },
        )
        .await
    }
    async fn create_asset(
        session: &ProjectSessionHandle,
        name: &str,
        kind: AssetKind,
    ) -> Result<AssetId> {
        let project = session.manifest().project_id;
        accept(
            session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: name.into(),
                kind,
            },
        )
        .await?;
        let mut query = ProjectAssetQuery::new(project);
        query.expected_revision = Some(revision(session)?);
        query.limit = 4096;
        let mut matches = Vec::new();
        loop {
            let page = session.query_assets(query.clone()).await?;
            matches.extend(
                page.assets
                    .into_iter()
                    .filter(|asset| asset.display_name == name)
                    .map(|asset| asset.asset),
            );
            match page.next_cursor {
                Some(next) => query.cursor = Some(next),
                None => break,
            }
        }
        if matches.len() != 1 {
            return Err("created asset was not uniquely returned by the formal query".into());
        }
        Ok(matches[0])
    }
    #[derive(Clone, Copy)]
    enum DocumentKind {
        Blueprint,
        Ui,
        Scene,
    }
    async fn definition(
        session: &ProjectSessionHandle,
        asset: AssetId,
        kind: DocumentKind,
    ) -> Result<BlueprintDefinition> {
        let source = author(session, asset).await?;
        match kind {
            DocumentKind::Ui => {
                let layout = UiProjectAdapter::new().decode_layout(&source.document.bytes)?;
                Ok(layout
                    .attachment
                    .as_ref()
                    .and_then(|attachment| attachment.inline_definition())
                    .ok_or("UI has no inline definition")?
                    .clone())
            }
            DocumentKind::Scene => {
                let scene =
                    scene_editor::SceneProjectAdapter::new().decode(&source.document.bytes)?;
                Ok(scene
                    .attachment
                    .as_ref()
                    .and_then(|attachment| attachment.inline_definition())
                    .ok_or("Scene has no inline definition")?
                    .clone())
            }
            DocumentKind::Blueprint => {
                let document = blueprint_editor::decode_program(&source.document.bytes)?;
                Ok(document
                    .attachment
                    .inline_definition()
                    .ok_or("Blueprint has no inline definition")?
                    .clone())
            }
        }
    }
    fn target(definition: &BlueprintDefinition, graph: blueprint_editor::GraphId) -> GraphTarget {
        GraphTarget::Definition {
            definition: definition.id,
            graph,
        }
    }
    async fn node(
        session: &ProjectSessionHandle,
        asset: AssetId,
        kind: DocumentKind,
        target: GraphTarget,
        template: T,
    ) -> Result<NodeId> {
        let GraphTarget::Definition { graph, .. } = target;
        let before = definition(session, asset, kind).await?;
        let old: BTreeSet<_> = before
            .graph(graph)
            .ok_or("graph absent")?
            .nodes
            .iter()
            .map(|node| node.id)
            .collect();
        let node_kind = BlueprintNodeRegistry::new()
            .definition(template)
            .kind
            .to_string();
        action(
            session,
            asset,
            blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
            "blueprint.node_create",
            BTreeMap::from([
                (n("blueprint.node_kind"), V::Text(node_kind)),
                (n("blueprint.position_x"), V::Number(240.)),
                (n("blueprint.position_y"), V::Number(120.)),
            ]),
        )
        .await?;
        let after = definition(session, asset, kind).await?;
        let added: Vec<_> = after
            .graph(graph)
            .ok_or("graph absent")?
            .nodes
            .iter()
            .filter(|node| !old.contains(&node.id))
            .map(|node| node.id)
            .collect();
        if added.len() != 1 {
            return Err("node creation was not exactly one formal node".into());
        }
        Ok(added[0])
    }
    async fn property(
        session: &ProjectSessionHandle,
        asset: AssetId,
        target: GraphTarget,
        node: NodeId,
        key: &str,
        value: V,
    ) -> Result<()> {
        action(
            session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
            "blueprint.property_set",
            BTreeMap::from([
                (n("blueprint.property_name"), V::Text(key.into())),
                (n("blueprint.property_value"), value),
            ]),
        )
        .await
    }
    async fn connect(
        session: &ProjectSessionHandle,
        asset: AssetId,
        kind: DocumentKind,
        target: GraphTarget,
        from: (NodeId, &str),
        to: (NodeId, &str),
    ) -> Result<()> {
        let GraphTarget::Definition { graph, .. } = target;
        let definition = definition(session, asset, kind).await?;
        let graph = definition.graph(graph).ok_or("graph absent")?;
        let pin = |node, key: &str| -> Result<blueprint_editor::BlueprintPinId> {
            let node = graph
                .nodes
                .iter()
                .find(|entry| entry.id == node)
                .ok_or("node absent")?;
            let index = (0..node.pin_count())
                .find(|index| node.pin(*index).is_some_and(|pin| pin.id.as_ref() == key))
                .ok_or_else(|| format!("original pin {key} absent"))?;
            Ok(node.pins[index])
        };
        let from_pin = pin(from.0, from.1)?;
        let to_pin = pin(to.0, to.1)?;
        action(
            session,
            asset,
            blueprint_editor::pin_semantic_ref(asset.into_raw(), target, from.0, from_pin),
            "blueprint.pin_connect",
            BTreeMap::from([(
                n("blueprint.target_pin"),
                V::Reference(Box::new(blueprint_editor::pin_semantic_ref(
                    asset.into_raw(),
                    target,
                    to.0,
                    to_pin,
                ))),
            )]),
        )
        .await
    }
    async fn save(session: &ProjectSessionHandle) -> Result<Value> {
        let cursor = session.edit_cursor()?;
        let plan = session
            .prepare_session_save(
                command_id(),
                None,
                "C6 publish QA fixture".into(),
                revision(session)?,
                cursor,
            )
            .await?;
        let saved = session.apply_prepared_session_save(plan).await?;
        if saved.command.status != ProjectCommandStatus::Applied || saved.saved_through != cursor {
            return Err(format!("save did not publish the exact prefix: {saved:?}").into());
        }
        let lifecycle = session.query_session_lifecycle(
            session.manifest().project_id,
            saved.command.revision,
            cursor,
        )?;
        if !lifecycle.fully_published
            || lifecycle.unpublished
            || !session.session_is_fully_published(session.manifest().project_id, cursor)?
        {
            return Err("full publication proof missing".into());
        }
        Ok(
            json!({"published_revision":saved.command.revision,"cursor":cursor,"save":saved,"lifecycle":lifecycle}),
        )
    }
    async fn begin(
        provider: &DesktopProjectStoreProvider,
        path: PathBuf,
    ) -> Result<ProjectSessionHandle> {
        let session = ProjectLifecycleCommands::trusted_local(provider)
            .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "C6 CLI runtime fixture".into(),
                locator: Some(ProjectLocator::DesktopPath(path)),
            }))
            .await
            .into_session()?;
        cell_editor::session_api::configure_product_session(session.as_ref())?;
        Ok(session)
    }
    async fn finish(
        session: ProjectSessionHandle,
        path: &Path,
        asset: AssetId,
        details: Value,
    ) -> Result<Value> {
        accept(
            &session,
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
        )
        .await?;
        let proof = save(&session).await?;
        let document = author(&session, asset).await?;
        let descriptor = json!({"project_path":path,"project":session.manifest().project_id,"main_asset":asset,
            "main_body_hash":BlobId::for_bytes(&document.document.bytes),"main_author_revision":document.document.revision,
            "publication":proof,"details":details,"writer_released":true,"execution_granted":false,"runtime_started":false});
        drop(document);
        drop(session);
        Ok(descriptor)
    }
    async fn logic(provider: &DesktopProjectStoreProvider, base: &Path) -> Result<Value> {
        let path = base.join("Logic.cell");
        let session = begin(provider, path.clone()).await?;
        let asset = create_asset(&session, "Main.bp", AssetKind::Blueprint).await?;
        let def = definition(&session, asset, DocumentKind::Blueprint).await?;
        let handler = def
            .handlers
            .iter()
            .find(|entry| entry.host_event == "blueprint.ready")
            .ok_or("original ready handler absent")?
            .clone();
        let target = target(&def, handler.graph);
        let print = node(
            &session,
            asset,
            DocumentKind::Blueprint,
            target,
            T::PrintString,
        )
        .await?;
        property(
            &session,
            asset,
            target,
            print,
            "blueprint.text",
            V::Text("C6_LOGIC_STARTED".into()),
        )
        .await?;
        connect(
            &session,
            asset,
            DocumentKind::Blueprint,
            target,
            (handler.entry, "then"),
            (print, "exec"),
        )
        .await?;
        finish(session,&path,asset,json!({"expected_output":"C6_LOGIC_STARTED","definition":def.id,"graph":handler.graph,"selected":null,"entry":handler.entry,"print":print})).await
    }
    fn widget(asset: AssetId, node: ui_editor::NodeId) -> SemanticRef {
        SemanticRef::document_path(
            n("ui.widget"),
            asset.into_raw(),
            SemanticPath::new(format!("ui/widget/{node}")).expect("typed widget path"),
        )
    }
    async fn ui(provider: &DesktopProjectStoreProvider, base: &Path) -> Result<Value> {
        let path = base.join("Ui.cell");
        let session = begin(provider, path.clone()).await?;
        let asset = create_asset(&session, "Controls.eui", AssetKind::Custom("ui".into())).await?;
        let root = UiProjectAdapter::initial_root(asset);
        for kind in ["button", "label"] {
            action(
                &session,
                asset,
                widget(asset, root),
                "ui.widget_create",
                BTreeMap::from([(n("ui.widget_kind"), V::Text(kind.into()))]),
            )
            .await?;
        }
        let source = author(&session, asset).await?;
        let layout = UiProjectAdapter::new().decode_layout(&source.document.bytes)?;
        let children = &layout.nodes[&root].children;
        if children.len() != 2 {
            return Err("UI child count differs".into());
        }
        let button = children[0].child;
        let label = children[1].child;
        let plan = UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![
                UiPropertyEdit {
                    node: button,
                    property: "text".into(),
                    value: V::Text("C6 Activate".into()),
                },
                UiPropertyEdit {
                    node: label,
                    property: "text".into(),
                    value: V::Text("C6 Ready".into()),
                },
            ],
        )
        .map_err(|error| format!("UI properties plan: {error:?}"))?;
        action(
            &session,
            asset,
            widget(asset, plan.target),
            plan.operation,
            plan.arguments,
        )
        .await?;
        action(
            &session,
            asset,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.event_handler_ensure",
            BTreeMap::from([
                (n("behavior.host_event"), V::Text("ui.activate".into())),
                (
                    n("behavior.target"),
                    V::Reference(Box::new(widget(asset, button))),
                ),
            ]),
        )
        .await?;
        let def = definition(&session, asset, DocumentKind::Ui).await?;
        let handler = def
            .handlers
            .iter()
            .find(|handler| handler.host_event == "ui.activate")
            .ok_or("UI activate handler absent")?
            .clone();
        let target = target(&def, handler.graph);
        let print = node(&session, asset, DocumentKind::Ui, target, T::PrintString).await?;
        property(
            &session,
            asset,
            target,
            print,
            "blueprint.text",
            V::Text("C6_UI_ACTIVATED".into()),
        )
        .await?;
        connect(
            &session,
            asset,
            DocumentKind::Ui,
            target,
            (handler.entry, "then"),
            (print, "exec"),
        )
        .await?;
        finish(session,&path,asset,json!({"button_author_id":button,"button_text":"C6 Activate","label_author_id":label,"label_text":"C6 Ready","expected_output_after_activate":"C6_UI_ACTIVATED","definition":def.id,"graph":handler.graph,"entry":handler.entry,"print":print,"perform_requires_observed_runtime_owner_object_and_generation":true})).await
    }
    async fn scene(provider: &DesktopProjectStoreProvider, base: &Path) -> Result<Value> {
        let path = base.join("Scene.cell");
        let session = begin(provider, path.clone()).await?;
        let asset = create_asset(&session, "Main.scene", AssetKind::Scene).await?;
        action(
            &session,
            asset,
            scene_editor::scene_root_ref(asset),
            "scene.entity_create",
            BTreeMap::from([(n("scene.name"), V::Text("C6 Observed Entity".into()))]),
        )
        .await?;
        let source = author(&session, asset).await?;
        let doc = scene_editor::SceneProjectAdapter::new().decode(&source.document.bytes)?;
        let entity = doc
            .entities
            .values()
            .find(|entity| entity.name == "C6 Observed Entity")
            .ok_or("Scene entity absent")?
            .id;
        action(
            &session,
            asset,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.event_handler_ensure",
            BTreeMap::from([(n("behavior.host_event"), V::Text("scene.ready".into()))]),
        )
        .await?;
        let def = definition(&session, asset, DocumentKind::Scene).await?;
        let handler = def
            .handlers
            .iter()
            .find(|handler| handler.host_event == "scene.ready")
            .ok_or("Scene ready handler absent")?
            .clone();
        let target = target(&def, handler.graph);
        let print = node(&session, asset, DocumentKind::Scene, target, T::PrintString).await?;
        property(
            &session,
            asset,
            target,
            print,
            "blueprint.text",
            V::Text("C6_SCENE_STARTED".into()),
        )
        .await?;
        connect(
            &session,
            asset,
            DocumentKind::Scene,
            target,
            (handler.entry, "then"),
            (print, "exec"),
        )
        .await?;
        finish(session,&path,asset,json!({"entity":entity,"entity_name":"C6 Observed Entity","definition":def.id,"graph":handler.graph,"expected_output":"C6_SCENE_STARTED","gpu_presentation_expected":false,"runtime_entity_enumeration_available":false})).await
    }
    async fn guest(
        provider: &DesktopProjectStoreProvider,
        base: &Path,
        package_path: &Path,
    ) -> Result<Value> {
        let path = base.join("Guest.cell");
        let session = begin(provider, path.clone()).await?;
        let mut bytes = Vec::new();
        std::fs::File::open(package_path)?
            .take((16 * 1024 * 1024 + 1) as u64)
            .read_to_end(&mut bytes)?;
        let descriptor = blueprint_editor::FunctionPackageDocument::from_archive(&bytes)?;
        let cursor = session.edit_cursor()?;
        let candidate = blueprint_editor::prepare_function_package_import_retained(
            session.as_ref(),
            &bytes,
            ProjectEntryRef::Project {
                id: session.manifest().project_id,
            },
            db::AssetPath::new("Probe.cellfunclib")?,
            "C6 Scalar Probe".into(),
            revision(&session)?,
            OperationContext::default(),
        )
        .await
        .map_err(|failure| {
            format!(
                "original import preparation failed: {:?}; retained staging={:?}",
                failure.error,
                failure.run.as_ref().map(|_| "yes")
            )
        })?;
        let imported: Vec<_> = candidate
            .prepared
            .preview()
            .imported_assets
            .values()
            .copied()
            .collect();
        if imported.len() != 1 {
            return Err("package import did not describe one exact asset".into());
        }
        let accepted = session
            .accept_prepared_session_edit(candidate.prepared, cursor)
            .await?;
        if accepted.status != ProjectSessionEditStatus::AcceptedInSession {
            return Err(format!("package not accepted: {accepted:?}").into());
        }
        // Establish the original immutable package source before authoring a caller.
        save(&session).await?;
        let package = author(&session, imported[0].asset).await?;
        let package_revision = package
            .saved_revision
            .ok_or("imported package has no saved revision")?;
        let package_source = blueprint_editor::LibraryPackageSource {
            project: session.manifest().project_id.into_raw(),
            asset: imported[0].asset.into_raw(),
            revision: package_revision.into_raw(),
        };
        let entry = descriptor
            .catalog_entries(package_source.clone())?
            .into_iter()
            .find(|entry| entry.reference.identity.function_id == "concat")
            .ok_or("scalar concat callable absent")?;
        if !matches!(&entry.reference.implementation,blueprint_editor::function_library_contract::ImplementationRef::Wasm{profile,..} if profile=="cell.scalar.v1")
        {
            return Err("concat is not the reviewed scalar profile".into());
        }
        let library = entry.library.clone();
        let input_key = |key: &str| -> Result<String> {
            Ok(blueprint_editor::function_library_contract::derive_port_id(
                library.namespace,
                "concat",
                blueprint_editor::function_library_contract::CallablePortRole::Input,
                key,
            )
            .map_err(|error| error.to_string())?
            .to_string())
        };
        let output_key = blueprint_editor::function_library_contract::derive_port_id(
            library.namespace,
            "concat",
            blueprint_editor::function_library_contract::CallablePortRole::Output,
            "result",
        )
        .map_err(|error| error.to_string())?
        .to_string();
        let asset = create_asset(&session, "GuestCaller.bp", AssetKind::Blueprint).await?;
        let def = definition(&session, asset, DocumentKind::Blueprint).await?;
        let handler = def
            .handlers
            .iter()
            .find(|entry| entry.host_event == "blueprint.ready")
            .ok_or("ready handler absent")?
            .clone();
        let target = target(&def, handler.graph);
        let old: BTreeSet<_> = def
            .graph(handler.graph)
            .ok_or("graph absent")?
            .nodes
            .iter()
            .map(|node| node.id)
            .collect();
        action(
            &session,
            asset,
            blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
            "blueprint.library_call_create",
            BTreeMap::from([
                (
                    n("blueprint.library_spec"),
                    V::Text(serde_json::to_string(entry.library.as_ref())?),
                ),
                (
                    n("blueprint.callable_ref"),
                    V::Text(serde_json::to_string(&entry.reference)?),
                ),
                (
                    n("blueprint.package_source"),
                    V::Text(serde_json::to_string(&entry.package_source)?),
                ),
                (n("blueprint.position_x"), V::Number(240.)),
                (n("blueprint.position_y"), V::Number(120.)),
            ]),
        )
        .await?;
        let after = definition(&session, asset, DocumentKind::Blueprint).await?;
        let call = after
            .graph(handler.graph)
            .ok_or("graph absent")?
            .nodes
            .iter()
            .find(|node| !old.contains(&node.id) && node.template == T::LibraryCall)
            .ok_or("library call absent")?
            .id;
        let left = node(&session, asset, DocumentKind::Blueprint, target, T::String).await?;
        let right = node(&session, asset, DocumentKind::Blueprint, target, T::String).await?;
        let print = node(
            &session,
            asset,
            DocumentKind::Blueprint,
            target,
            T::PrintString,
        )
        .await?;
        property(
            &session,
            asset,
            target,
            left,
            "blueprint.value",
            V::Text("C6_".into()),
        )
        .await?;
        property(
            &session,
            asset,
            target,
            right,
            "blueprint.value",
            V::Text("GUEST_OK".into()),
        )
        .await?;
        let left_key = input_key("left")?;
        let right_key = input_key("right")?;
        for (from, to) in [
            ((handler.entry, "then"), (call, "exec")),
            ((call, "completed"), (print, "exec")),
            ((left, "value"), (call, left_key.as_str())),
            ((right, "value"), (call, right_key.as_str())),
            ((call, output_key.as_str()), (print, "value")),
        ] {
            connect(&session, asset, DocumentKind::Blueprint, target, from, to).await?;
        }
        finish(session,&path,asset,json!({"expected_output_after_explicit_grant":"C6_GUEST_OK","package_input_path":package_path,"archive_hash":BlobId::for_bytes(&bytes),"package_digest":descriptor.package_digest,"package_source":package_source,"package_asset":imported[0].asset,"profile":"cell.scalar.v1","function":"concat","call":call,"definition":def.id,"graph":handler.graph,"entry":handler.entry,"grant_requires_original_live_session_generation":true,"helper_granted_execution":false,"cancellable_guest_fixture":false})).await
    }
    fn new_base(path: &Path) -> Result<PathBuf> {
        if path.to_str().is_none()
            || !path.is_absolute()
            || !path.starts_with(ROOT)
            || path
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(
                format!("new fixture root must be a UTF-8 absolute path below {ROOT}").into(),
            );
        }
        let parent = path.parent().ok_or("base needs parent")?;
        std::fs::create_dir_all(parent)?;
        let parent = parent.canonicalize()?;
        let root = Path::new(ROOT).canonicalize()?;
        if !parent.starts_with(root) {
            return Err("fixture parent escapes QA root".into());
        }
        let path = parent.join(path.file_name().ok_or("base needs name")?);
        std::fs::create_dir(&path)?;
        Ok(path)
    }
    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if !(1..=2).contains(&args.len()) {
            return Err("usage: c6_runtime_fixture <NEW QA DIR> [INPUT.cellfn]".into());
        }
        let base = new_base(Path::new(&args[0]))?;
        let input = args
            .get(1)
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(DEFAULT_PACKAGE));
        if input.to_str().is_none()
            || !input.is_absolute()
            || input
                .extension()
                .is_none_or(|extension| extension != "cellfn")
        {
            return Err(
                "external package input must be an explicit UTF-8 absolute .cellfn path".into(),
            );
        }
        let provider = DesktopProjectStoreProvider::with_user_state_root(base.join("user-state"));
        let report = pollster::block_on(async {
            let logic = logic(&provider, &base).await?;
            let ui = ui(&provider, &base).await?;
            let scene = scene(&provider, &base).await?;
            let guest = guest(&provider, &base, &input).await?;
            Ok::<_, Box<dyn Error>>(
                json!({"qa_root":base,"projects":{"logic":logic,"ui":ui,"scene":scene,"guest":guest},"writer_released":true,"execution_granted":false,"runtime_started":false,"cancellable_guest_gap":"reviewed probe package contains finite scalar task callables; no separately sealed long-running guest .cellfn is claimed"}),
            )
        })?;
        drop(provider);
        let mut descriptor = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(base.join("descriptor.json"))?;
        serde_json::to_writer_pretty(&mut descriptor, &report)?;
        descriptor.write_all(b"\n")?;
        descriptor.sync_all()?;
        Ok(())
    }
}
