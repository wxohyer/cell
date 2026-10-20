//! Formal three-domain Agent QA fixture; no author JSON is written by this helper.
//! agent_baseline <new.cell> <new-user-state-directory> [project-name]
//! agent_baseline inspect <saved.cell> <new-user-state-directory> [asset:UUID]
//! All filesystem arguments must stay under /Volumes/App/codex/Cell-editor-cli/agent.
use cell_editor::session_api::configure_product_session;
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectAssetQuery,
    ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandId, ProjectCommandStatus,
    ProjectCreateRequest, ProjectDomainQuery, ProjectEntryRef, ProjectLifecycleCommands,
    ProjectLifecycleRequest, ProjectLocator, ProjectRevision, ProjectSessionEditStatus,
    ProjectSessionPort, ProjectStoreProvider,
};
use db::{AssetId, AssetKind};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

type QaResult<T> = Result<T, Box<dyn Error>>;
const ARTIFACT_ROOT: &str = "/Volumes/App/codex/Cell-editor-cli/agent";

fn command_id() -> ProjectCommandId {
    ProjectCommandId::from_bytes(uuid::Uuid::new_v4().into_bytes())
        .expect("UUID v4 is a nonzero command identity")
}

// Check the nearest existing parent before mkdir, so a symlink cannot direct even
// directory creation outside the controlled root. Never replace existing entries.
fn controlled_path(value: &str, must_be_new: bool) -> QaResult<PathBuf> {
    let path = Path::new(value);
    let root = Path::new(ARTIFACT_ROOT);
    if !path.is_absolute()
        || path == root
        || !path.starts_with(root)
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(format!("path must be an absolute descendant of {ARTIFACT_ROOT}").into());
    }
    let canonical_root = root.canonicalize()?;
    let parent = path.parent().ok_or("path requires a parent")?;
    let existing_parent = parent
        .ancestors()
        .find(|part| part.exists())
        .ok_or("no existing output ancestor")?;
    if !existing_parent.canonicalize()?.starts_with(&canonical_root) {
        return Err("output ancestor resolves outside the controlled root".into());
    }
    std::fs::create_dir_all(parent)?;
    let canonical_parent = parent.canonicalize()?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err("output parent resolves outside the controlled root".into());
    }
    let resolved = canonical_parent.join(path.file_name().ok_or("path requires a name")?);
    match std::fs::symlink_metadata(&resolved) {
        Ok(_) if must_be_new => Err("destination already exists; overwrite is forbidden".into()),
        Ok(_) => {
            let existing = resolved.canonicalize()?;
            if !existing.starts_with(canonical_root) {
                return Err("existing input resolves outside the controlled root".into());
            }
            Ok(existing)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(resolved),
        Err(error) => Err(error.into()),
    }
}

fn definitions() -> [(&'static str, &'static str, AssetKind); 3] {
    [
        ("blueprint", "Agent Blueprint", AssetKind::Blueprint),
        ("ui", "Agent UI", AssetKind::Custom("ui".into())),
        ("scene", "Agent Scene", AssetKind::Scene),
    ]
}

fn edit(session: &dyn ProjectSessionPort, command: ProjectCommand, label: &str) -> QaResult<Value> {
    let snapshot = session.current_explorer_snapshot()?;
    let project = snapshot.project_id;
    let revision = ProjectRevision::new(snapshot.generation);
    let before = session.query_session_lifecycle(project, revision, session.edit_cursor()?)?;
    let history = session.history_state()?;
    let plan = pollster::block_on(session.prepare_session_edit(
        command_id(),
        command,
        label.into(),
        revision,
        before.cursor,
    ))?;
    let preview = plan.preview().clone();
    if session.query_session_lifecycle(project, revision, before.cursor)? != before
        || session.history_state()? != history
    {
        return Err(format!("prepare changed authority: {label}").into());
    }
    let accepted = pollster::block_on(session.apply_prepared_session_edit(plan))?;
    if accepted.status != ProjectSessionEditStatus::AcceptedInSession
        || accepted.published_revision != revision
        || accepted.from != before.cursor
        || accepted.to.session != before.cursor.session
        || accepted.to.seq != before.cursor.seq.checked_add(1).ok_or("cursor exhausted")?
        || accepted.history.undo_len != history.undo_len + 1
    {
        return Err(format!(
            "edit did not accept exactly one author transaction: {label}: {accepted:?}"
        )
        .into());
    }
    Ok(json!({"label":label,"prepare":preview,"apply":accepted}))
}

fn view(session: &dyn ProjectSessionPort, asset: AssetId, saved: bool) -> QaResult<Value> {
    let before = session.current_explorer_snapshot()?;
    let cursor = session.edit_cursor()?;
    let mut query = ProjectDomainQuery::new(asset);
    query.query.include_descendants = true;
    query.query.limit = Some(4096);
    let result = if saved {
        pollster::block_on(session.query_saved_domain(query))?
    } else {
        pollster::block_on(session.query_domain(query))?
    };
    if result.snapshot.next_cursor.is_some() {
        return Err("fixture full-view budget was exceeded; partial data is not accepted".into());
    }
    let after = session.current_explorer_snapshot()?;
    if result.project != before.project_id
        || result.project_revision != ProjectRevision::new(before.generation)
        || result.asset != asset
        || before.project_id != after.project_id
        || before.generation != after.generation
        || session.edit_cursor()? != cursor
    {
        return Err("domain view changed source or author baseline".into());
    }
    Ok(serde_json::to_value(result)?)
}

fn nodes(view: &Value) -> QaResult<&Vec<Value>> {
    view["snapshot"]["nodes"]
        .as_array()
        .ok_or_else(|| "domain view lacks nodes".into())
}

fn unique(view: &Value, predicate: impl Fn(&Value) -> bool) -> QaResult<Value> {
    let matches: Vec<_> = nodes(view)?.iter().filter(|node| predicate(node)).collect();
    if matches.len() != 1 {
        return Err(format!("fixture selector is not unique: {} matches", matches.len()).into());
    }
    Ok(matches[0]["reference"].clone())
}

fn text(value: &str) -> Value {
    json!({"kind":"text","value":value})
}
fn property<'a>(node: &'a Value, key: &str) -> Option<&'a str> {
    node["properties"][key]["value"]["value"].as_str()
}
fn named(view: &Value, key: &str, value: &str) -> QaResult<Value> {
    unique(view, |node| property(node, key) == Some(value))
}

fn semantic_edit(
    session: &dyn ProjectSessionPort,
    asset: AssetId,
    select: impl Fn(&Value) -> QaResult<Value>,
    operation: &str,
    arguments: Value,
    label: &str,
) -> QaResult<Value> {
    // Every intent resolves again from the current complete authorized view.
    let current = view(session, asset, false)?;
    let target = select(&current)?;
    let command: ProjectCommand = serde_json::from_value(json!({
        "command":"apply_semantic_action", "asset":asset,
        "request": {
            "request_id":format!("semreq:{}",uuid::Uuid::new_v4()),
            "target":target,"operation":operation,"arguments":arguments,
            "expected_revision":current["document_revision"],"dry_run":false
        }
    }))?;
    edit(session, command, label)
}

fn inventory(session: &dyn ProjectSessionPort, saved: bool) -> QaResult<BTreeMap<String, AssetId>> {
    let snapshot = session.current_explorer_snapshot()?;
    let mut query = ProjectAssetQuery::new(snapshot.project_id);
    query.expected_revision = Some(ProjectRevision::new(snapshot.generation));
    query.limit = 4096;
    let mut result = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let expected = definitions();
    loop {
        let page = if saved {
            pollster::block_on(session.query_saved_assets(query.clone()))?
        } else {
            pollster::block_on(session.query_assets(query.clone()))?
        };
        if page.project != snapshot.project_id
            || page.project_revision != ProjectRevision::new(snapshot.generation)
        {
            return Err("inventory changed project or revision".into());
        }
        for entry in page.assets {
            if !seen.insert(entry.asset) {
                return Err("duplicate asset identity".into());
            }
            let (role, _, kind) = expected
                .iter()
                .find(|(_, name, _)| *name == entry.display_name)
                .ok_or("unexpected asset in the fixture")?;
            if &entry.kind != kind
                || (saved && entry.saved_revision.is_none())
                || result.insert((*role).into(), entry.asset).is_some()
            {
                return Err("fixture role/type/saved identity is invalid".into());
            }
        }
        match page.next_cursor {
            Some(next) => query.cursor = Some(next),
            None => break,
        }
    }
    if result.len() != expected.len() {
        return Err("fixture domain inventory is incomplete".into());
    }
    Ok(result)
}

fn populate(
    session: &dyn ProjectSessionPort,
    assets: &BTreeMap<String, AssetId>,
) -> QaResult<Vec<Value>> {
    let mut receipts = Vec::new();
    let ui = assets["ui"];
    receipts.push(semantic_edit(
        session,
        ui,
        |v| named(v, "ui.name", "root"),
        "ui.widget_create",
        json!({"ui.widget_kind":text("VBox"),"ui.name":text("AgentPanel")}),
        "Agent fixture create UI panel",
    )?);
    // A realistic nonempty query sample; report actual semantic node counts rather
    // than claiming that the number of widgets equals the complete semantic size.
    for index in 0..20 {
        let name = if index == 0 {
            "AgentLabel".into()
        } else {
            format!("AgentWidget{index:02}")
        };
        let tag = if index >= 18 { "Button" } else { "Label" };
        receipts.push(semantic_edit(
            session,
            ui,
            |v| named(v, "ui.name", "AgentPanel"),
            "ui.widget_create",
            json!({"ui.widget_kind":text(tag),"ui.name":text(&name)}),
            &format!("Agent fixture create {name}"),
        )?);
        receipts.push(semantic_edit(session, ui,
            |v| named(v,"ui.name",&name), "ui.property_set",
            json!({"ui.property_name":text("text"),"ui.property_value":text(&format!("Agent baseline {index:02}"))}),
            &format!("Agent fixture text {name}"))?);
    }
    let blueprint = assets["blueprint"];
    receipts.push(semantic_edit(
        session,
        blueprint,
        |v| unique(v, |n| n["reference"]["kind"] == "blueprint.graph"),
        "blueprint.node_create",
        json!({
            "blueprint.node_kind":text("blueprint.output.print_string"),
            "blueprint.position_x":{"kind":"number","value":300.0},
            "blueprint.position_y":{"kind":"number","value":0.0}
        }),
        "Agent fixture create Print String",
    )?);
    receipts.push(semantic_edit(
        session,
        blueprint,
        |v| unique(v, |n| n["kind"] == "blueprint.output.print_string"),
        "blueprint.property_set",
        json!({
            "blueprint.property_name":text("blueprint.text"),
            "blueprint.property_value":text("AGENT_BASELINE_READY")
        }),
        "Agent fixture Print String text",
    )?);
    let current = view(session, blueprint, false)?;
    let begin = unique(&current, |n| n["kind"] == "blueprint.event.begin_play")?;
    let print = unique(&current, |n| n["kind"] == "blueprint.output.print_string")?;
    let contained = |node: &Value, parent: &Value| {
        node["relations"].as_array().is_some_and(|relations| {
            relations
                .iter()
                .any(|r| r["kind"] == "semantic.contained_by" && &r["target"] == parent)
        })
    };
    let input = unique(&current, |n| {
        contained(n, &print)
            && property(n, "blueprint.port_key") == Some("exec")
            && property(n, "blueprint.port_direction") == Some("input")
    })?;
    receipts.push(semantic_edit(
        session,
        blueprint,
        |v| {
            unique(v, |n| {
                contained(n, &begin)
                    && property(n, "blueprint.port_key") == Some("then")
                    && property(n, "blueprint.port_direction") == Some("output")
            })
        },
        "blueprint.pin_connect",
        json!({"blueprint.target_pin":{"kind":"reference","value":input}}),
        "Agent fixture ready to Print String",
    )?);
    let scene = assets["scene"];
    for name in ["Parent", "Child"] {
        receipts.push(semantic_edit(
            session,
            scene,
            |v| unique(v, |n| n["reference"]["kind"] == "scene.document"),
            "scene.entity_create",
            json!({"scene.name":text(name)}),
            &format!("Agent fixture create Scene {name}"),
        )?);
    }
    let parent = named(&view(session, scene, false)?, "scene.name", "Parent")?;
    receipts.push(semantic_edit(
        session,
        scene,
        |v| named(v, "scene.name", "Child"),
        "scene.entity_reparent",
        json!({
            "scene.parent":{"kind":"reference","value":parent},
            "scene.index":{"kind":"integer","value":0}
        }),
        "Agent fixture parent Child",
    )?);
    Ok(receipts)
}

fn create(args: &[String]) -> QaResult<Value> {
    if !(2..=3).contains(&args.len()) {
        return Err(
            "usage: agent_baseline <new.cell> <new-user-state-directory> [project-name]".into(),
        );
    }
    let path = controlled_path(&args[0], true)?;
    let state = controlled_path(&args[1], true)?;
    if path == state || path.starts_with(&state) || state.starts_with(&path) {
        return Err("project and user state must be separate sibling paths".into());
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
    let request = ProjectLifecycleRequest::create(ProjectCreateRequest {
        name: args
            .get(2)
            .cloned()
            .unwrap_or_else(|| "Agent three-domain baseline".into()),
        locator: Some(ProjectLocator::DesktopPath(path.clone())),
    });
    let create_command = request.command_id;
    // Unknown lifecycle outcomes are returned once; there is no Create retry.
    let session = pollster::block_on(async {
        ProjectLifecycleCommands::trusted_local(&provider)
            .execute(request)
            .await
            .into_session()
    })?;
    configure_product_session(session.as_ref())?;
    let initial = session.current_explorer_snapshot()?;
    let initial_revision = ProjectRevision::new(initial.generation);
    let mut receipts = Vec::new();
    for (role, name, kind) in definitions() {
        receipts.push(edit(
            session.as_ref(),
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: initial.project_id,
                },
                name: name.into(),
                kind,
            },
            &format!("Agent fixture create {role} asset"),
        )?);
    }
    let assets = inventory(session.as_ref(), false)?;
    receipts.extend(populate(session.as_ref(), &assets)?);
    let cursor = session.edit_cursor()?;
    let plan = pollster::block_on(session.prepare_session_save(
        command_id(),
        None,
        "Agent fixture establish saved baseline".into(),
        initial_revision,
        cursor,
    ))?;
    let save = pollster::block_on(session.apply_prepared_session_save(plan))?;
    let lifecycle =
        session.query_session_lifecycle(initial.project_id, save.command.revision, cursor)?;
    if save.command.status != ProjectCommandStatus::Applied
        || save.saved_through != cursor
        || !lifecycle.fully_published
        || lifecycle.unpublished
        || !session.session_is_fully_published(initial.project_id, cursor)?
    {
        return Err("fixture save did not establish complete publication".into());
    }
    let mut views = BTreeMap::new();
    for (role, asset) in &assets {
        views.insert(role.clone(), view(session.as_ref(), *asset, true)?);
    }
    let report = json!({
        "mode":"create-formal-agent-baseline","project_path":path,"user_state_path":state,
        "project":initial.project_id,"create_project_command":create_command,
        "initial_revision":initial_revision,"published_revision":save.command.revision,
        "assets":assets,"receipts":receipts,"save":save,"lifecycle":lifecycle,
        "saved_domain_views":views,"writer_released":true
    });
    drop(session);
    drop(provider);
    Ok(report)
}

fn inspect(args: &[String]) -> QaResult<Value> {
    if !(2..=3).contains(&args.len()) {
        return Err(
            "usage: agent_baseline inspect <saved.cell> <new-user-state-directory> [asset:UUID]"
                .into(),
        );
    }
    let path = controlled_path(&args[0], false)?;
    let state = controlled_path(&args[1], true)?;
    if !path.is_dir() {
        return Err("saved project does not exist".into());
    }
    if path == state || path.starts_with(&state) || state.starts_with(&path) {
        return Err("project and user state must be separate paths".into());
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(&state);
    let session = pollster::block_on(provider.open_project(
        ProjectLocator::DesktopPath(path.clone()),
        ProjectAccessMode::ReadOnly,
    ))?;
    configure_product_session(session.as_ref())?;
    if session.access_mode()? != ProjectAccessMode::ReadOnly {
        return Err("inspection is not read-only".into());
    }
    let snapshot = session.current_explorer_snapshot()?;
    let revision = ProjectRevision::new(snapshot.generation);
    let cursor = session.edit_cursor()?;
    let lifecycle = session.query_session_lifecycle(snapshot.project_id, revision, cursor)?;
    let history = session.history_state()?;
    if !lifecycle.fully_published || lifecycle.unpublished {
        return Err(
            "inspection requires a fully published saved project after writer close".into(),
        );
    }
    let assets = if let Some(asset) = args.get(2) {
        BTreeMap::from([("selected".to_owned(), asset.parse::<AssetId>()?)])
    } else {
        inventory(session.as_ref(), true)?
    };
    let mut documents = Vec::new();
    for (role, asset) in &assets {
        let full_view = view(session.as_ref(), *asset, true)?;
        let author = pollster::block_on(session.read_author_document(
            ProjectAuthorDocumentRequest {
                project: snapshot.project_id,
                asset: *asset,
                expected_project_revision: revision,
                max_bytes: 64 * 1024 * 1024,
            },
            Default::default(),
        ))?;
        if author.project != snapshot.project_id
            || author.project_revision != revision
            || author.asset != *asset
            || author.document.dirty
            || author.saved_revision.is_none()
        {
            return Err("saved full view/body identity or revision mismatch".into());
        }
        // Saved projection intentionally removes working copies, so its local
        // document revision can be zero while the clean author copy keeps its
        // accepted revision. Compare the exact saved content identity and bytes.
        let saved = pollster::block_on(session.read_saved_author_document(
            cell_project::ProjectSavedAuthorDocumentRequest {
                project: snapshot.project_id,
                asset: *asset,
                revision: author.saved_revision.expect("checked saved identity"),
                expected_project_revision: revision,
                max_bytes: 64 * 1024 * 1024,
            },
            Default::default(),
        ))?;
        if saved.project != author.project
            || saved.project_revision != author.project_revision
            || saved.asset != author.asset
            || Some(saved.revision) != author.saved_revision
            || saved.bytes != *author.document.bytes.as_ref()
            || saved.hash != db::BlobId::for_bytes(&saved.bytes)
        {
            return Err("saved exact content identity/body mismatch".into());
        }
        let bytes = author.document.bytes.as_slice();
        let view_bytes = serde_json::to_vec(&full_view)?;
        documents.push(json!({
            "role":role,"asset":asset,"saved_revision":author.saved_revision,
            "domain":author.document.domain,"document_revision":author.document.revision,
            "saved_view_document_revision":full_view["document_revision"],"saved_body_equal":true,
            "references":author.references,"body_bytes":bytes.len(),
            "body_blob":db::BlobId::for_bytes(bytes),"body_utf8":std::str::from_utf8(bytes)?,
            "saved_domain_view":full_view,"saved_domain_view_bytes":view_bytes.len(),
            "saved_domain_view_blob":db::BlobId::for_bytes(&view_bytes)
        }));
    }
    if session.query_session_lifecycle(snapshot.project_id, revision, cursor)? != lifecycle
        || session.history_state()? != history
    {
        return Err("inspection changed original authority".into());
    }
    let report = json!({
        "mode":"inspect-saved-read-only","project_path":path,"user_state_path":state,
        "project":snapshot.project_id,"published_revision":revision,"assets":assets,
        "lifecycle":lifecycle,"history":history,"documents":documents,
        "inspection_session_released":true
    });
    drop(session);
    drop(provider);
    Ok(report)
}

fn main() -> QaResult<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let report = if args.first().is_some_and(|arg| arg == "inspect") {
        inspect(&args[1..])?
    } else {
        create(&args)?
    };
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, &report)?;
    writeln!(stdout)?;
    stdout.flush()?;
    Ok(())
}
