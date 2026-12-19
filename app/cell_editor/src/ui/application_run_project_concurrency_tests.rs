//! Opt-in real CellEditor/ProjectController concurrency on a private writable copy.
//! The chosen source is read-only; no UI device event or author command is synthesized.
use super::*;
use cell_project::{ProjectAccessMode, ProjectSessionHandle};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SIZE: Vec2 = Vec2::new(1440., 1000.);
struct Log(fs::File);
impl Log {
    fn write(&mut self, value: Value) -> Result<()> {
        let text = serde_json::to_string(&value)?;
        writeln!(self.0, "{text}")?;
        self.0.flush()?;
        eprintln!("{text}");
        Ok(())
    }
}
fn hashes(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut queue = Vec::new();
    for dir in [
        root.join("Content"),
        root.join(".cell/document-storage/segments"),
    ] {
        if dir.is_dir() {
            queue.push(dir);
        }
    }
    let mut files = vec![root.join("project.json"), root.join(".cell/HEAD.json")];
    let catalog = root.join(".cell/catalog.json");
    if catalog.is_file() {
        files.push(catalog);
    }
    while let Some(path) = queue.pop() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                return Err("author symlink not supported by probe".into());
            }
            if kind.is_dir() {
                queue.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
            if files.len() + queue.len() > 65_536 {
                return Err("probe author file count budget".into());
            }
        }
    }
    let mut bytes = 0u64;
    let mut result = BTreeMap::new();
    for file in files {
        bytes = bytes
            .checked_add(file.metadata()?.len())
            .ok_or("probe byte overflow")?;
        if bytes > 256 * 1024 * 1024 {
            return Err("probe author byte budget".into());
        }
        result.insert(
            file.strip_prefix(root)?.to_string_lossy().into_owned(),
            format!("{:x}", Sha256::digest(fs::read(file)?)),
        );
    }
    Ok(result)
}
pub(super) fn copy_project(source: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        return Err("probe clone already exists; choose a fresh CELL_RUN_CLONE_PATH".into());
    }
    fs::create_dir_all(destination)?;
    let mut queue = vec![source.to_owned()];
    let mut count = 0usize;
    let mut bytes = 0u64;
    while let Some(directory) = queue.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let relative = path.strip_prefix(source)?;
            if relative == Path::new(".cell/session.lock")
                || relative.starts_with(".cell/journal/lease-heartbeats")
            {
                continue;
            }
            count += 1;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                return Err("source symlink not supported by probe".into());
            }
            if count > 65_536 {
                return Err("probe clone file count budget".into());
            }
            let target = destination.join(relative);
            if kind.is_dir() {
                fs::create_dir_all(target)?;
                queue.push(path);
            } else if kind.is_file() {
                bytes = bytes
                    .checked_add(entry.metadata()?.len())
                    .ok_or("clone byte overflow")?;
                if bytes > 2 * 1024 * 1024 * 1024 {
                    return Err("probe clone byte budget".into());
                }
                fs::copy(path, target)?;
            }
        }
    }
    Ok(())
}
fn frame(app: &mut CellEditor) {
    let input = input::UiInputCollector::default().next_frame_with_delta(None, 1. / 60.);
    let frame = app.update(&input, SIZE);
    app.process_frame(frame, SIZE);
}
fn drain_output(app: &CellEditor, seen: &mut u64, log: &mut Log) -> Result<()> {
    for item in app
        .run_output
        .entries()
        .iter()
        .filter(|item| item.sequence > *seen)
        .cloned()
        .collect::<Vec<_>>()
    {
        log.write(json!({"boundary":"workbench.output","sequence":item.sequence,"kind":format!("{:?}",item.kind),"level":format!("{:?}",item.level),"text":item.text,"source":format!("{:?}",item.source)}))?;
        *seen = item.sequence;
    }
    Ok(())
}
fn source_port(app: &CellEditor) -> Result<ProjectSessionHandle> {
    Ok(app.project_controller.application_run_source()?.0)
}

#[test]
#[ignore = "opt-in real CellEditor on a fresh writable copy; CELL_RUN_PROJECT_PATH, CELL_RUN_CLONE_PATH and CELL_RUN_OUTPUT_DIR required"]
fn saved_project_writable_editor_concurrency() {
    assert!(
        std::env::var_os("CELL_PROJECT_PATH").is_none(),
        "do not autoload an unrelated startup project during probe"
    );
    let path =
        |name| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} required")));
    let source = path("CELL_RUN_PROJECT_PATH").canonicalize().unwrap();
    let clone = path("CELL_RUN_CLONE_PATH");
    let output = path("CELL_RUN_OUTPUT_DIR");
    assert!(source.is_absolute() && clone.is_absolute() && output.is_absolute());
    assert!(
        !clone.starts_with(&source) && !output.starts_with(&source) && !output.starts_with(&clone)
    );
    fs::create_dir_all(&output).unwrap();
    let mut log = Log(fs::File::create(output.join("writable-editor.jsonl")).unwrap());
    let result = probe(&source, &clone, &output, &mut log);
    if let Err(error) = &result {
        log.write(json!({"boundary":"probe.failure","message":error.to_string()}))
            .unwrap();
    }
    assert!(
        result.is_ok(),
        "writable editor probe failed: {}",
        result.unwrap_err()
    );
}
fn probe(source: &Path, clone: &Path, output: &Path, log: &mut Log) -> Result<()> {
    let source_before = hashes(source)?;
    copy_project(source, clone)?;
    let clone_before = hashes(clone)?;
    log.write(json!({"boundary":"clone.created","source":source,"clone":clone,"source_hashes":source_before,"clone_matches":source_before==clone_before}))?;
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::MacOs,
    ));
    app.project_controller
        .set_user_state_root_for_test(output.join("host-user-state"));
    let outcome = app.project_controller.open_project_path_with_access(
        clone,
        "Open opt-in runtime probe",
        ProjectAccessMode::Writable,
    );
    if let Some(error) = &outcome.error_code {
        return Err(format!("project open dispatch: {error:?}").into());
    }
    app.apply_project_outcome(outcome);
    let mut seen_output = 0;
    let deadline = Instant::now() + Duration::from_secs(120);
    while !app.project_controller.has_open_project()
        || app.project_controller.has_pending_operation()
    {
        frame(&mut app);
        drain_output(&app, &mut seen_output, log)?;
        if Instant::now() >= deadline {
            return Err("project open did not settle within probe budget".into());
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let port = source_port(&app)?;
    let revision_before = port.current_explorer_snapshot()?.generation;
    let history_before = serde_json::to_value(port.history_state()?)?;
    log.write(json!({"boundary":"editor.project.open","revision":revision_before,"history":history_before,"mode":"Writable","pending_reads":app.project_controller.background_read_in_flight_for_test()}))?;
    if let Some(path) = std::env::var_os("CELL_RUN_PREVIEW_ASSET_PATH") {
        let path = db::AssetPath::new(path.to_string_lossy().into_owned())?;
        let asset = port
            .current_catalog()?
            .asset_by_path(&path)
            .ok_or("requested preview asset missing")?
            .id;
        let outcome = app
            .project_controller
            .open_document(port.manifest().project_id, asset);
        if let Some(error) = &outcome.error_code {
            return Err(format!("preview open: {error:?}").into());
        }
        app.apply_project_outcome(outcome);
        log.write(json!({"boundary":"editor.preview.open","asset":asset,"path":path.as_str()}))?;
    }
    let execution: Result<()> = (|| {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            frame(&mut app);
            drain_output(&app, &mut seen_output, log)?;
            if matches!(
                app.author_start_gate(),
                crate::application_run_control::AuthorStartGate::Ready
            ) && !app.project_controller.has_pending_operation()
            {
                match app.start_application_run() {
                    Ok(()) => break,
                    Err(error) if error.contains("Busy") => {
                        log.write(json!({"boundary":"run.start.busy","message":error}))?;
                    }
                    Err(error) => return Err(format!("run start: {error}").into()),
                }
            }
            if Instant::now() >= deadline {
                return Err("run start did not become eligible within probe budget".into());
            }
            std::thread::sleep(Duration::from_millis(16));
        }
        log.write(json!({"boundary":"run.start.dispatched","pending_reads":app.project_controller.background_read_in_flight_for_test(),"publication_pending":app.project_controller.has_pending_publication()}))?;
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut previous = String::new();
        let mut ready_since = None;
        loop {
            frame(&mut app);
            drain_output(&app, &mut seen_output, log)?;
            let mut success = false;
            if let Some(live) = app.application_run_ui.shared.borrow().as_ref() {
                let observation = live.run.observe();
                let owners = live.run.session().observe_owners();
                let scene_ready = owners.iter().any(|owner| {
                    owner.kind == cell_runtime::OwnerKind::Scene
                        && owner.state == cell_runtime::OwnerState::Ready
                });
                let signature = format!(
                    "{:?}/{}/{}/{}/{}/{}",
                    observation.state,
                    owners.len(),
                    observation.tasks,
                    observation.waiting,
                    observation.diagnostics_total,
                    scene_ready
                );
                if signature != previous {
                    log.write(json!({"boundary":"runtime.observe","state":format!("{:?}",observation.state),"active_seconds":observation.active_time.as_secs_f64(),"scene_ready":scene_ready,"source_stale":observation.source_stale,"authorized":live.authorized,"tasks":observation.tasks,"waiting":observation.waiting,"service_waits":observation.service_waits,"scene_read_active":app.application_run_ui.scene_read_active.map(|(_,sequence)|sequence),"controller_background_reads":app.project_controller.background_read_in_flight_for_test(),"publication_pending":app.project_controller.has_pending_publication(),"owners":owners.iter().map(|owner|format!("{:?}/{:?}",owner.kind,owner.state)).collect::<Vec<_>>(),"diagnostics":observation.diagnostics.iter().map(|e|json!({"kind":format!("{:?}",e.kind),"message":e.message,"source":format!("{:?}",e.source)})).collect::<Vec<_>>() }))?;
                    previous = signature;
                }
                if let Some(error) = observation.diagnostics.first() {
                    return Err(format!("{:?}: {}", error.kind, error.message).into());
                }
                if scene_ready {
                    let since = ready_since.get_or_insert(observation.active_time);
                    success =
                        observation.active_time.saturating_sub(*since) >= Duration::from_secs(6);
                }
            } else if app.application_run_ui.preparing.is_none()
                && !app.application_run_ui.tasks.is_pending()
            {
                return Err(format!(
                    "run ended before installation: {}",
                    app.application_run_ui.status
                )
                .into());
            }
            if success {
                log.write(json!({"boundary":"runtime.sustained_ready","seconds_at_least":6}))?;
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "runtime/Scene not sustained ready within probe budget: {}",
                    app.application_run_ui.status
                )
                .into());
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    })();
    app.stop_application_run();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.has_pending_operation()
        || app.project_controller.has_pending_publication()
        || app.project_controller.background_read_in_flight_for_test()
        || app.application_run_ui.scene_tasks.is_pending()
    {
        frame(&mut app);
        drain_output(&app, &mut seen_output, log)?;
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    let revision_after = port.current_explorer_snapshot()?.generation;
    let history_after = serde_json::to_value(port.history_state()?)?;
    let source_unchanged = source_before == hashes(source)?;
    let clone_unchanged = clone_before == hashes(clone)?;
    log.write(json!({"boundary":"integrity","source_unchanged":source_unchanged,"clone_authors_unchanged":clone_unchanged,"revision_before":revision_before,"revision_after":revision_after,"history_unchanged":history_before==history_after}))?;
    let outcome = app.project_controller.close_project();
    app.apply_project_outcome(outcome);
    if !source_unchanged
        || !clone_unchanged
        || revision_before != revision_after
        || history_before != history_after
    {
        return Err("probe changed author data/history or source changed concurrently".into());
    }
    execution
}
