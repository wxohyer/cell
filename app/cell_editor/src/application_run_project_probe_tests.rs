//! Opt-in read-only saved-project probe through the actual application runtime hosts.
//! No editor instance, automation grant, window, device input or author command is used.
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_scene_input::prepare_scene,
    run_compile::{RunEntryKind, prepare_run},
    run_input::{RunInputLimits, RunReadPolicy, resolve_main},
    runtime_ui_host::RuntimeUiHost,
};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectDomainAdapter, ProjectLocator,
    ProjectRevision, ProjectSessionPort,
};
use cell_storage::OperationContext;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const FRAME_LIMIT: usize = 3_600;
struct Evidence(File);
impl Evidence {
    fn record(&mut self, value: Value) -> Result<()> {
        let line = serde_json::to_string(&value)?;
        writeln!(self.0, "{line}")?;
        self.0.flush()?;
        eprintln!("{line}");
        Ok(())
    }
}

fn register(session: &dyn ProjectSessionPort) -> Result<()> {
    session.register_entrypoint_policy(cell_project::ProjectEntrypointPolicy {
        role: "main".into(),
        allowed_kinds: vec![
            db::AssetKind::Blueprint,
            db::AssetKind::Scene,
            db::AssetKind::Custom("ui".into()),
        ],
    })?;
    let known = session.registered_domain_names()?;
    let adapters: Vec<Arc<dyn ProjectDomainAdapter>> = vec![
        Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
        Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
        Arc::new(ui_editor::UiProjectAdapter::new()),
        Arc::new(scene_editor::SceneProjectAdapter::new()),
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ThreeDResourceAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
        Arc::new(scene_editor::RenderRecipeProjectAdapter::new()),
        Arc::new(scene_editor::EffectAdapter::new()),
    ];
    for adapter in adapters {
        if known.iter().any(|name| name == adapter.domain().as_str()) {
            session.configure_domain_adapter(adapter)?;
        } else {
            session.register_domain_adapter(adapter)?;
        }
    }
    Ok(())
}
fn revision(session: &dyn ProjectSessionPort) -> Result<ProjectRevision> {
    Ok(ProjectRevision::new(
        session.current_explorer_snapshot()?.generation,
    ))
}
fn author_hashes(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut pending = Vec::new();
    for dir in [
        root.join("Content"),
        root.join(".cell/document-storage/segments"),
    ] {
        if dir.is_dir() {
            pending.push(dir);
        }
    }
    let mut files = vec![root.join("project.json"), root.join(".cell/HEAD.json")];
    let catalog = root.join(".cell/catalog.json");
    if catalog.is_file() {
        files.push(catalog);
    }
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                return Err("project probe refuses symlinks in author files".into());
            }
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            }
            if pending.len() + files.len() > 65_536 {
                return Err("project author file count budget".into());
            }
        }
    }
    let mut bytes = 0u64;
    let mut result = BTreeMap::new();
    for file in files {
        bytes = bytes
            .checked_add(file.metadata()?.len())
            .ok_or("author byte count overflow")?;
        if bytes > 256 * 1024 * 1024 {
            return Err("project author bytes exceed probe budget".into());
        }
        result.insert(
            file.strip_prefix(root)?.to_string_lossy().into_owned(),
            format!("{:x}", Sha256::digest(fs::read(file)?)),
        );
    }
    Ok(result)
}

#[test]
#[ignore = "opt-in: CELL_RUN_PROJECT_PATH and CELL_RUN_OUTPUT_DIR; opens the chosen project read-only"]
fn saved_project_actual_runtime_pipeline() {
    let project = PathBuf::from(
        std::env::var_os("CELL_RUN_PROJECT_PATH").expect("CELL_RUN_PROJECT_PATH is required"),
    );
    let output = PathBuf::from(
        std::env::var_os("CELL_RUN_OUTPUT_DIR").expect("CELL_RUN_OUTPUT_DIR is required"),
    );
    assert!(
        project.is_absolute() && output.is_absolute(),
        "probe paths must be absolute"
    );
    let project = project.canonicalize().expect("project path");
    fs::create_dir_all(&output).expect("probe evidence directory");
    let output = output.canonicalize().expect("output path");
    assert!(
        !output.starts_with(&project),
        "probe artifacts must be outside the read-only project"
    );
    let mut evidence =
        Evidence(File::create(output.join("actual-runtime.jsonl")).expect("probe log"));
    let result = pollster::block_on(probe(&project, &output, &mut evidence));
    if let Err(error) = &result {
        evidence
            .record(json!({"boundary":"probe.failure","message":error.to_string()}))
            .expect("write failure evidence");
    }
    assert!(
        result.is_ok(),
        "actual runtime probe failed: {}",
        result.unwrap_err()
    );
}

async fn probe(project: &Path, output: &Path, log: &mut Evidence) -> Result<()> {
    let before = author_hashes(project)?;
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(output.join("read-only-host-state"));
    let session_handle = crate::project_controller::document_project::open_v3_session(
        &provider,
        ProjectLocator::DesktopPath(project.to_owned()),
        ProjectAccessMode::ReadOnly,
    )
    .await?;
    let session = session_handle.as_ref();
    register(session)?;
    let revision_before = revision(session)?;
    let history_before = serde_json::to_value(session.history_state()?)?;
    log.record(json!({"boundary":"project.open","project":project,"mode":"read_only","revision":revision_before.value(),"history":history_before,"author_hashes":before}))?;
    let execution: Result<()> = async {
        let frozen = resolve_main(session, revision_before, RunReadPolicy::ConfirmedAuthor, RunInputLimits::default(), OperationContext::default()).await?;
        log.record(json!({"boundary":"resolve_main.ok","root":frozen.root.asset,"assets":frozen.assets.len(),"author_cursor":format!("{:?}",frozen.author_cursor)}))?;
        let mut input = prepare_run(Arc::new(frozen), &blueprint::builtin_operation_specs())?;
        log.record(json!({"boundary":"prepare_run.ok","entry":format!("{:?}",input.entry),"programs":input.programs.len()}))?;
        if matches!(input.entry, RunEntryKind::Scene | RunEntryKind::Prefab) {
            let key = input.frozen.root;
            let source = prepare_scene(&input.frozen,session,key,OperationContext::default()).await?;
            input.scenes.insert(key,Arc::new(source));
        }
        let input = Arc::new(input);
        let ui = RuntimeUiHost::new(input.clone(),eui::WidgetFactoryRegistry::default(),eui::FontAtlas::default_shared(),eui::UiTextureAtlas::default_shared(),eui::Theme::dark());
        let mut host = ApplicationRuntimeHost::new(input.clone(),ui)?;
        let mut run = ApplicationRun::start(input.clone(),&mut host)?;
        log.record(json!({"boundary":"application.start.ok","run":run.observe().run}))?;
        let started = Instant::now();
        let mut failure = None;
        let mut last_signature = String::new();
        let (completed_sender, completed_receiver) = std::sync::mpsc::channel();
        let mut workers = Vec::new();
        let mut pending_preparations = 0usize;
        let mut busy_reads = BTreeMap::<String,usize>::new();
        let authorized_assets = input.frozen.assets.keys().map(|key| key.asset).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        for frame in 0..FRAME_LIMIT {
            if started.elapsed() > Duration::from_secs(120) { failure=Some("actual runtime probe wall-clock budget exceeded".to_owned());break; }
            for request in host.scene_host.take_preparation_requests() {
                log.record(json!({"boundary":"scene.prepare.begin","frame":frame,"sequence":request.sequence,"asset":request.key.asset}))?;
                let input=input.clone();
                let session=session_handle.clone();
                let sender=completed_sender.clone();
                pending_preparations+=1;
                workers.push(std::thread::spawn(move || {
                    let prepared=pollster::block_on(prepare_scene(&input.frozen,session.as_ref(),request.key,request.context));
                    let _=sender.send((request.sequence,prepared));
                }));
            }
            for (sequence,prepared) in completed_receiver.try_iter() {
                pending_preparations-=1;
                log.record(match &prepared {
                    Ok(source)=>json!({"boundary":"scene.prepare.ok","frame":frame,"sequence":sequence,"draws":source.source.projection.draws.len(),"effects":source.source.effects.len(),"textures":source.source.textures.len(),"resource_bytes":source.source.stats.resource_bytes_read}),
                    Err(error)=>json!({"boundary":"scene.prepare.error","frame":frame,"sequence":sequence,"message":error}),
                })?;
                let delivered = host.deliver_scene_preparation(sequence,prepared).map_err(|error| error.to_string())?;
                log.record(json!({"boundary":"scene.prepare.delivered","frame":frame,"sequence":sequence,"accepted":delivered}))?;
            }
            // Match the application's per-frame read-only authorization while the actual
            // scene worker uses the same Session. Busy is observed, never turned into a
            // fabricated author revision change or silently bypassed authorization.
            let authorization = session.current_explorer_snapshot().and_then(|current| {
                session.author_cursor()?;
                session.authorize_asset_views(input.frozen.project,&authorized_assets,ProjectRevision::new(current.generation))
            });
            if let Err(error)=authorization {
                if error.code()==cell_project::ProjectSessionErrorCode::Busy {
                    let count=busy_reads.entry(error.to_string()).or_default();*count+=1;
                    if *count==1 {log.record(json!({"boundary":"frame.authorization.busy","frame":frame,"message":error.to_string()}))?;}
                    std::thread::sleep(Duration::from_secs_f64(1./60.));
                    continue;
                }
                failure=Some(format!("frame authorization: {error}"));break;
            }
            if let Err(error)=host.pump(run.session_mut()) { failure=Some(format!("pre-tick install: {error}"));break; }
            if let Err(error)=host.scene_host.advance(run.session(),1./60.) { failure=Some(format!("scene advance: {error}"));break; }
            if let Err(error)=run.tick(Duration::from_secs_f64(1./60.),&mut host) { failure=Some(format!("runtime tick: {error}"));break; }
            if let Err(error)=host.pump(run.session_mut()) { failure=Some(format!("post-tick install: {error}"));break; }
            let observation=run.observe();
            let owners=run.session().observe_owners();
            let signature=format!("{:?}/{}/{}/{}/{}/{}",observation.state,owners.len(),observation.tasks,observation.waiting,observation.service_waits,observation.diagnostics_total);
            if signature!=last_signature || frame==FRAME_LIMIT-1 {
                log.record(json!({"boundary":"runtime.observe","frame":frame,"state":format!("{:?}",observation.state),"active_seconds":observation.active_time.as_secs_f64(),"source_stale":observation.source_stale,"tasks":observation.tasks,"waiting":observation.waiting,"service_waits":observation.service_waits,"faulted_instances":observation.faulted_instances,
                    "owners":owners.iter().map(|owner|json!({"kind":format!("{:?}",owner.kind),"state":format!("{:?}",owner.state),"handle":format!("{:?}",owner.handle)})).collect::<Vec<_>>(),
                    "diagnostics":observation.diagnostics.iter().map(|e|json!({"kind":format!("{:?}",e.kind),"message":e.message,"source":format!("{:?}",e.source),"scope":format!("{:?}",e.scope)})).collect::<Vec<_>>() }))?;
                last_signature=signature;
            }
            if let Some(error)=observation.diagnostics.first() {failure=Some(format!("{:?}: {}",error.kind,error.message));break;}
            if observation.faulted_instances>0 {failure=Some("runtime instance faulted".into());break;}
            std::thread::sleep(Duration::from_secs_f64(1./60.));
        }
        run.stop(&mut host);
        for worker in workers {if worker.join().is_err(){failure=Some("scene preparation worker panicked".into());}}
        for (sequence,result) in completed_receiver.try_iter() {
            log.record(json!({"boundary":"scene.prepare.after_stop","sequence":sequence,"outcome":result.as_ref().map(|_|"prepared").map_err(String::as_str)}))?;
        }
        if failure.is_none() && pending_preparations!=0 {failure=Some("scene preparation did not finish within the probe frame budget".into());}
        log.record(json!({"boundary":"application.stopped","failure":failure,"busy_reads":busy_reads,"pending_preparations":pending_preparations}))?;
        if let Some(error)=failure {return Err(error.into());}
        Ok(())
    }.await;
    let revision_after = revision(session)?;
    let history_after = serde_json::to_value(session.history_state()?)?;
    let after = author_hashes(project)?;
    let unchanged =
        before == after && history_before == history_after && revision_before == revision_after;
    log.record(json!({"boundary":"project.integrity","unchanged":unchanged,"author_file_count":before.len(),"revision_before":revision_before.value(),"revision_after":revision_after.value(),"history_after":history_after}))?;
    if !unchanged {
        return Err(
            "read-only runtime probe observed changed author bytes/history/revision".into(),
        );
    }
    execution
}
