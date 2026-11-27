//! Comprehensive v3 storage size, open-to-editable ("秒开"), authoring roundtrip,
//! scale-invariance (+2,000 assets / +131 MiB), and Web staging parity benchmark.
//!
//! Usage:
//!   cargo run --release --locked -p cell_editor --example benchmark_v3_courseware -- <v3_project.cell> <scratch_dir>

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    pollster::block_on(run());
}

#[cfg(not(target_arch = "wasm32"))]
async fn run() {
    use std::{
        collections::BTreeMap,
        os::unix::fs::MetadataExt as _,
        path::{Path, PathBuf},
        sync::Arc,
        time::Instant,
    };

    use cell_3d::display::ResourceDemand;
    use cell_editor::{
        frozen_resource_input::FrozenResourceReader,
        run_input::{RunReadPolicy, resolve_asset},
        session_api::{configure_product_provider, mount_selected_document_session_port},
    };
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandStatus,
        ProjectDocumentBlobImport, ProjectDocumentBytes, ProjectDocumentResourceImport,
        ProjectDocumentSource, ProjectImportFileEntry, ProjectImportRequest, ProjectLocator,
        ProjectStoreProvider, project_import_includes_path,
    };
    use cell_semantics::{
        SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticValue,
    };
    use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
    use db::{AssetImport, AssetKind, AssetPath, BlobId, BlobReference};
    use scene_editor::{
        SceneLoadPlan, SceneLoadStepBudget, SceneResourceReadiness, SceneSnapshotLimits,
        SceneSnapshotRequest, resource_cache::ResourceCache,
    };
    use serde_json::{Value, json};

    fn walk_stats(root: &Path) -> std::io::Result<(u64, u64, usize, usize, usize)> {
        let mut logical = 0u64;
        let mut allocated = 0u64;
        let mut files = 0usize;
        let mut dirs = 0usize;
        let mut segments = 0usize;
        fn visit(
            dir: &Path,
            logical: &mut u64,
            allocated: &mut u64,
            files: &mut usize,
            dirs: &mut usize,
            segments: &mut usize,
        ) -> std::io::Result<()> {
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                let meta = entry.metadata()?;
                if meta.is_dir() {
                    *dirs += 1;
                    visit(&entry.path(), logical, allocated, files, dirs, segments)?;
                } else if meta.is_file() {
                    *files += 1;
                    *logical += meta.len();
                    *allocated += meta.blocks() * 512;
                    if entry.path().extension().and_then(|s| s.to_str()) == Some("dat") {
                        *segments += 1;
                    }
                }
            }
            Ok(())
        }
        visit(
            root,
            &mut logical,
            &mut allocated,
            &mut files,
            &mut dirs,
            &mut segments,
        )?;
        Ok((logical, allocated, files, dirs, segments))
    }

    fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            let dst_path = dst.join(entry.file_name());
            if ty.is_dir() {
                copy_dir_all(&entry.path(), &dst_path)?;
            } else if ty.is_file() {
                std::fs::copy(entry.path(), dst_path)?;
            }
        }
        Ok(())
    }

    fn round_ms(d: std::time::Duration) -> f64 {
        (d.as_secs_f64() * 1000.0 * 1000.0).round() / 1000.0
    }

    fn stats_summary(samples: &[f64]) -> Value {
        let mut sorted = samples.to_vec();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let first = samples.first().copied().unwrap_or(0.0);
        let min = sorted.first().copied().unwrap_or(0.0);
        let max = sorted.last().copied().unwrap_or(0.0);
        let median = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
        json!({
            "first_cold_ms": first,
            "median_ms": median,
            "min_ms": min,
            "max_ms": max,
            "samples_ms": samples,
        })
    }

    let mut args = std::env::args_os().skip(1);
    let src = PathBuf::from(args.next().expect("missing <v3_project.cell>"));
    let scratch = PathBuf::from(args.next().expect("missing <scratch_dir>"));
    if scratch.exists() {
        std::fs::remove_dir_all(&scratch).expect("clean scratch dir");
    }
    std::fs::create_dir_all(&scratch).expect("create scratch dir");

    let (logical, allocated, files, dirs, segments) =
        walk_stats(&src).expect("walk upgraded v3 project");
    let bootstrap: Value =
        serde_json::from_slice(&std::fs::read(src.join("project.json")).unwrap()).unwrap();
    let head: Value =
        serde_json::from_slice(&std::fs::read(src.join(".cell/HEAD.json")).unwrap()).unwrap();

    let make_provider = |state_dir: PathBuf| {
        let provider = DesktopProjectStoreProvider::with_user_state_root(state_dir);
        configure_product_provider(&provider).expect("configure product provider");
        provider
    };

    // Discover assets once in ReadOnly mode without mutating src.
    let inspect_provider = make_provider(scratch.join("inspect-state"));
    let ro_session = inspect_provider
        .open_document_project(
            ProjectLocator::DesktopPath(src.clone()),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .expect("open v3 project ReadOnly");
    let author_manifest = ro_session
        .project_manifest(ProjectDocumentSource::Author)
        .expect("author manifest");
    let main_entry = author_manifest.entrypoints.get("main").copied();
    let mut all_assets = Vec::new();
    let mut cursor = None;
    loop {
        let page = ro_session
            .list_project_documents(ProjectDocumentSource::Author, cursor, 128)
            .await
            .expect("list documents");
        if page.assets.is_empty() {
            break;
        }
        all_assets.extend(page.assets);
        match page.next_after {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    let mut kind_counts: BTreeMap<String, usize> = BTreeMap::new();
    for a in &all_assets {
        let label = match &a.kind {
            AssetKind::Custom(c) => format!("custom:{c}"),
            other => format!("{other:?}").to_lowercase(),
        };
        *kind_counts.entry(label).or_default() += 1;
    }
    let ui_asset = main_entry
        .and_then(|id| {
            all_assets
                .iter()
                .find(|a| a.id == id && a.kind == AssetKind::Custom("ui".into()))
        })
        .or_else(|| {
            all_assets
                .iter()
                .find(|a| a.kind == AssetKind::Custom("ui".into()))
        })
        .map(|a| a.id);
    let scene_asset = all_assets
        .iter()
        .find(|a| a.kind == AssetKind::Scene)
        .map(|a| a.id);
    drop(ro_session);

    // Helper closure to benchmark 5 cold opens on a given .cell directory.
    let run_open_benchmark = |target_cell: &Path, tag: &str| {
        let ui_asset = ui_asset;
        let scene_asset = scene_asset;
        let scratch = scratch.clone();
        let target_cell = target_cell.to_path_buf();
        let tag = tag.to_string();
        async move {
            let mut session_samples = Vec::new();
            let mut ui_editable_samples = Vec::new();
            let mut scene_editable_samples = Vec::new();
            let mut scene_stream_samples = Vec::new();
            let mut ui_node_count = 0usize;
            let mut scene_entity_count = 0usize;
            let mut scene_initial_pending = 0usize;
            let mut scene_stream_batches = 0usize;

            for iter in 0..5 {
                let run_dir = scratch.join(format!("{tag}-open-{iter}"));
                let copy_path = run_dir.join("Project.cell");
                copy_dir_all(&target_cell, &copy_path).expect("copy project for cold open");
                let provider = make_provider(run_dir.join("user-state"));

                let t0 = Instant::now();
                let session = provider
                    .open_document_project(
                        ProjectLocator::DesktopPath(copy_path.clone()),
                        ProjectAccessMode::Writable,
                    )
                    .await
                    .expect("open_document_project Writable");
                let session_ms = round_ms(t0.elapsed());
                session_samples.push(session_ms);

                if let Some(ui_id) = ui_asset {
                    let t_ui = Instant::now();
                    let snap = session
                        .open_document(ui_id)
                        .await
                        .expect("open UI document");
                    let body = ProjectDocumentBytes::from_working_state(snap.working.clone());
                    let layout = ui_editor::owning_working::project_working_layout(&body)
                        .expect("project UI working layout")
                        .layout_projection();
                    ui_node_count = layout.nodes.len();
                    ui_editable_samples.push(round_ms(t_ui.elapsed()) + session_ms);
                }

                if let Some(scene_id) = scene_asset {
                    let t_scene = Instant::now();
                    let snap = session
                        .open_document(scene_id)
                        .await
                        .expect("open Scene document");
                    let port = mount_selected_document_session_port(
                        session.clone(),
                        Some(&snap),
                        Some(copy_path.clone()),
                    )
                    .expect("mount selected document session port");
                    let rev = port.current_project_revision().unwrap();
                    let context = OperationContext::default();
                    let frozen = Arc::new(
                        resolve_asset(
                            port.as_ref(),
                            scene_id,
                            rev,
                            RunReadPolicy::ConfirmedAuthor,
                            Default::default(),
                            context.clone(),
                        )
                        .await
                        .expect("resolve frozen scene input"),
                    );
                    let reader = FrozenResourceReader::new(&frozen, port.as_ref(), frozen.root)
                        .expect("FrozenResourceReader");
                    let cache = Arc::new(ResourceCache::default());
                    let mut plan = SceneLoadPlan::describe_with_reader(
                        &reader,
                        frozen.root.asset,
                        SceneSnapshotRequest {
                            project: frozen.project,
                            revision: frozen.project_revision,
                            limits: SceneSnapshotLimits {
                                max_resource_bytes: 768 * 1024 * 1024,
                                ..Default::default()
                            },
                            context: context.clone(),
                        },
                        ResourceDemand::FULL,
                        Some(cache),
                    )
                    .await
                    .expect("SceneLoadPlan::describe_with_reader");
                    let initial_snap = plan.snapshot();
                    scene_entity_count = initial_snap.scene.entities.len();
                    scene_initial_pending = initial_snap
                        .readiness
                        .values()
                        .filter(|v| matches!(v, SceneResourceReadiness::Pending))
                        .count();
                    scene_editable_samples.push(round_ms(t_scene.elapsed()) + session_ms);

                    let t_stream = Instant::now();
                    let mut batches = 0usize;
                    while !plan.is_complete() {
                        batches += 1;
                        plan.step_with_reader(
                            &reader,
                            SceneLoadStepBudget {
                                max_payload_bytes: 16 * 1024 * 1024,
                                max_objects: 64,
                            },
                            None,
                        )
                        .await
                        .expect("step background scene resources");
                    }
                    scene_stream_batches = batches;
                    scene_stream_samples.push(round_ms(t_stream.elapsed()));
                }
                drop(session);
            }

            json!({
                "open_session_ms": stats_summary(&session_samples),
                "ui_total_open_to_editable_ms": if ui_editable_samples.is_empty() { Value::Null } else { stats_summary(&ui_editable_samples) },
                "ui_node_count": ui_node_count,
                "scene_total_open_to_editable_ms": if scene_editable_samples.is_empty() { Value::Null } else { stats_summary(&scene_editable_samples) },
                "scene_entity_count": scene_entity_count,
                "scene_initial_pending_resources": scene_initial_pending,
                "scene_background_full_residency_ms": if scene_stream_samples.is_empty() { Value::Null } else { stats_summary(&scene_stream_samples) },
                "scene_background_batches": scene_stream_batches,
            })
        }
    };

    let baseline_open = run_open_benchmark(&src, "v3").await;

    // Real Authoring Roundtrip: Edit -> Undo -> Redo -> Save -> Cold Reopen!
    let edit_dir = scratch.join("authoring-roundtrip");
    let edit_copy = edit_dir.join("Edit.cell");
    copy_dir_all(&src, &edit_copy).expect("copy for authoring roundtrip");
    let edit_provider = make_provider(edit_dir.join("state"));
    let edit_session = edit_provider
        .open_document_project(
            ProjectLocator::DesktopPath(edit_copy.clone()),
            ProjectAccessMode::Writable,
        )
        .await
        .expect("open for edit");

    let mut authoring_verification = serde_json::Map::new();
    if let Some(ui_id) = ui_asset {
        let snap = edit_session.open_document(ui_id).await.unwrap();
        let body_before = snap.working.encode();
        let layout_before = ui_editor::owning_working::project_working_layout(
            &ProjectDocumentBytes::from_working_state(snap.working.clone()),
        )
        .unwrap()
        .layout_projection();
        let root_node = layout_before.root;
        let target = SemanticRef::document_path(
            "ui.widget".parse::<SemanticName>().unwrap(),
            ui_id.into_raw(),
            SemanticPath::new(format!("ui/widget/{root_node}")).unwrap(),
        );
        let cmd = ProjectCommand::ApplySemanticAction {
            asset: ui_id,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: "ui.widget_create".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "ui.widget_kind".parse().unwrap(),
                    SemanticValue::Text("label".into()),
                )]),
                expected_revision: Some(snap.baseline.document_revision()),
                dry_run: false,
            },
        };
        let t_edit = Instant::now();
        let edited = edit_session
            .execute_document_command(snap.baseline, cmd)
            .await
            .expect("UI widget_create accepted");
        let edit_ms = round_ms(t_edit.elapsed());
        assert_eq!(
            edited.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        edit_session.flush_document_recovery().await.unwrap();
        let after_snap = edit_session.current_open_document(ui_id).unwrap();
        let body_after = after_snap.working.encode();
        assert_ne!(body_before, body_after);

        let undone = edit_session
            .execute_document_command(edited.baseline, ProjectCommand::Undo)
            .await
            .expect("UI Undo");
        edit_session.flush_document_recovery().await.unwrap();
        assert_eq!(
            edit_session
                .current_open_document(ui_id)
                .unwrap()
                .working
                .encode(),
            body_before
        );

        let redone = edit_session
            .execute_document_command(undone.baseline, ProjectCommand::Redo)
            .await
            .expect("UI Redo");
        edit_session.flush_document_recovery().await.unwrap();
        assert_eq!(
            edit_session
                .current_open_document(ui_id)
                .unwrap()
                .working
                .encode(),
            body_after
        );

        let t_save = Instant::now();
        let saved = edit_session
            .save_document_project(redone.baseline, SystemIdGenerator.generate())
            .await
            .expect("UI Save");
        let save_ms = round_ms(t_save.elapsed());
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);

        authoring_verification.insert(
            "ui_edit_undo_redo_save".into(),
            json!({
                "verified": true,
                "first_edit_accepted_ms": edit_ms,
                "save_project_ms": save_ms,
            }),
        );
    }

    if let Some(scene_id) = scene_asset {
        let snap = edit_session.open_document(scene_id).await.unwrap();
        let body_before = snap.working.encode();
        let cmd = ProjectCommand::ApplySemanticAction {
            asset: scene_id,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: scene_editor::scene_root_ref(scene_id),
                operation: "scene.entity_create".parse().unwrap(),
                arguments: BTreeMap::from([(
                    "scene.name".parse().unwrap(),
                    SemanticValue::Text("V3BenchmarkProbe".into()),
                )]),
                expected_revision: Some(snap.baseline.document_revision()),
                dry_run: false,
            },
        };
        let t_edit = Instant::now();
        let edited = edit_session
            .execute_document_command(snap.baseline, cmd)
            .await
            .expect("Scene entity_create accepted");
        let edit_ms = round_ms(t_edit.elapsed());
        assert_eq!(
            edited.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        edit_session.flush_document_recovery().await.unwrap();
        let body_after = edit_session
            .current_open_document(scene_id)
            .unwrap()
            .working
            .encode();
        assert_ne!(body_before, body_after);

        let undone = edit_session
            .execute_document_command(edited.baseline, ProjectCommand::Undo)
            .await
            .expect("Scene Undo");
        edit_session.flush_document_recovery().await.unwrap();
        assert_eq!(
            edit_session
                .current_open_document(scene_id)
                .unwrap()
                .working
                .encode(),
            body_before
        );

        let redone = edit_session
            .execute_document_command(undone.baseline, ProjectCommand::Redo)
            .await
            .expect("Scene Redo");
        edit_session.flush_document_recovery().await.unwrap();
        let t_save = Instant::now();
        let saved = edit_session
            .save_document_project(redone.baseline, SystemIdGenerator.generate())
            .await
            .expect("Scene Save");
        let save_ms = round_ms(t_save.elapsed());
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);

        authoring_verification.insert(
            "scene_edit_undo_redo_save".into(),
            json!({
                "verified": true,
                "first_edit_accepted_ms": edit_ms,
                "save_project_ms": save_ms,
            }),
        );
    }
    drop(edit_session);

    // Cold reopen verification after Save!
    let cold_ro = edit_provider
        .open_document_project(
            ProjectLocator::DesktopPath(edit_copy),
            ProjectAccessMode::ReadOnly,
        )
        .await
        .expect("cold reopen after Save");
    if let Some(scene_id) = scene_asset {
        let saved_snap = cold_ro.open_saved_document(scene_id).await.unwrap();
        let text = String::from_utf8(saved_snap.working.encode()).unwrap();
        assert!(text.contains("V3BenchmarkProbe"));
    }
    authoring_verification.insert("cold_reopen_verified".into(), json!(true));
    drop(cold_ro);

    // Scale-Invariance Test: inject +2,000 background assets (+131 MiB incompressible data)!
    let scale_dir = scratch.join("scaled-2000");
    let scale_copy = scale_dir.join("Scaled.cell");
    copy_dir_all(&src, &scale_copy).expect("copy for scale test");
    let scale_provider = make_provider(scale_dir.join("state"));
    let scale_session = scale_provider
        .open_document_project(
            ProjectLocator::DesktopPath(scale_copy.clone()),
            ProjectAccessMode::Writable,
        )
        .await
        .expect("open for scale injection");
    for batch in 0..10u64 {
        let mut resources = Vec::with_capacity(200);
        for item in 0..200u64 {
            let idx = batch * 200 + item;
            let mut payload = vec![0u8; 65_536];
            let mut x = 0x9e37_79b9_7f4a_7c15u64 ^ idx.wrapping_mul(0xbf58_476d_1ce4_e5b9);
            for chunk in payload.chunks_exact_mut(8) {
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                let v = x.wrapping_mul(0x2545_f491_4f6c_dd1d);
                chunk.copy_from_slice(&v.to_le_bytes());
            }
            let blob_id = BlobId::for_bytes(&payload);
            resources.push(ProjectDocumentResourceImport {
                asset: AssetImport {
                    id: SystemIdGenerator.generate(),
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!(
                        "SyntheticScale/Batch{batch:02}/Item{idx:04}.bin"
                    ))
                    .unwrap(),
                    display_name: format!("ScaleItem{idx:04}"),
                    tags: Default::default(),
                    message: "Scale invariance benchmark".into(),
                    bytes: format!("{{\"idx\":{idx},\"blob\":\"{blob_id}\"}}").into_bytes(),
                },
                revision: SystemIdGenerator.generate(),
                blobs: vec![ProjectDocumentBlobImport {
                    reference: BlobReference {
                        role: "payload/0".into(),
                        blob: blob_id,
                        len: payload.len() as u64,
                    },
                    bytes: payload,
                }],
            });
        }
        let rev = scale_session.current_revision().unwrap();
        let res = scale_session
            .execute_project_command(
                rev,
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources { resources },
            )
            .await
            .expect("inject 200 synthetic assets");
        assert_eq!(res.status, ProjectCommandStatus::Applied);
    }
    let rev = scale_session.current_revision().unwrap();
    let saved_scale = scale_session
        .execute_project_command(rev, SystemIdGenerator.generate(), ProjectCommand::SaveAll)
        .await
        .expect("SaveAll scaled project");
    assert!(matches!(
        saved_scale.status,
        ProjectCommandStatus::Applied | ProjectCommandStatus::Validated
    ));
    drop(scale_session);

    let (scaled_logical, scaled_allocated, scaled_files, _, scaled_segments) =
        walk_stats(&scale_copy).expect("walk scaled project");
    let scaled_open = run_open_benchmark(&scale_copy, "scaled").await;

    // Web Staging & Portable File Parity Check
    let mut web_files = Vec::new();
    fn collect_web_files(
        base: &Path,
        dir: &Path,
        out: &mut Vec<ProjectImportFileEntry>,
    ) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            let path = entry.path();
            if meta.is_dir() {
                collect_web_files(base, &path, out)?;
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if project_import_includes_path(&rel) {
                    out.push(ProjectImportFileEntry {
                        relative_path: rel,
                        bytes: std::fs::read(&path)?,
                    });
                }
            }
        }
        Ok(())
    }
    collect_web_files(&src, &src, &mut web_files).expect("collect web portable files");
    let web_request = ProjectImportRequest { files: web_files };
    let t_web_stage = Instant::now();
    let mem = MemoryStorage::default();
    let mut staged_bytes = 0u64;
    for f in &web_request.files {
        staged_bytes += f.bytes.len() as u64;
        mem.insert_read_only(
            VirtualPath::new(StorageScheme::Project, &f.relative_path).unwrap(),
            f.bytes.clone(),
        )
        .unwrap();
    }
    let web_stage_ms = round_ms(t_web_stage.elapsed());
    let head_read = mem
        .read(
            &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
            &OperationContext::default(),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&head_read).unwrap()["version"],
        3
    );

    let report = json!({
        "project_path": src,
        "format_version": bootstrap["version"],
        "project_id": bootstrap["project"],
        "sequence": head["sequence"],
        "saved_through": head["saved_through"],
        "active_asset_count": all_assets.len(),
        "assets_by_kind": kind_counts,
        "storage_v3": {
            "logical_bytes": logical,
            "allocated_bytes": allocated,
            "files": files,
            "dirs": dirs,
            "segments": segments,
        },
        "open_to_editable_v3": baseline_open,
        "authoring_roundtrip": authoring_verification,
        "scale_invariance_plus_2000_assets": {
            "total_assets": all_assets.len() + 2000,
            "logical_bytes": scaled_logical,
            "allocated_bytes": scaled_allocated,
            "files": scaled_files,
            "segments": scaled_segments,
            "open_to_editable": scaled_open,
        },
        "web_portable_staging": {
            "portable_files": web_request.files.len(),
            "portable_bytes": staged_bytes,
            "memory_stage_ms": web_stage_ms,
        }
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
