use super::*;
use crate::{ProjectAuthorDocumentRequest, ProjectResourceBlobRequest};
use db::BlobReference;

#[test]
fn preview_source_keeps_identity_and_bytes_and_rejects_non_preview_inputs() {
    let asset = SystemIdGenerator.generate();
    let revision = SystemIdGenerator.generate();
    let destination = crate::ProjectEntryRef::Folder {
        path: db::AssetPath::new("Sources").unwrap(),
    };
    let file = |name: &str| crate::ProjectImportFile {
        name: name.into(),
        bytes: vec![0, 255, 32],
    };
    let prepare = |name| {
        ProjectDocumentResourceImport::raw_preview_source(file(name), &destination, asset, revision)
    };
    for name in [
        "cloud.ply",
        "cloud.splat",
        "cloud.ksplat",
        "image.png",
        "Cycle.WAV",
    ] {
        let source = prepare(name).unwrap();
        let kind = if name == "Cycle.WAV" {
            AssetKind::Audio
        } else if name == "image.png" {
            AssetKind::Image
        } else {
            AssetKind::Custom("gaussian-splat".into())
        };
        assert_eq!(source.asset.kind, kind);
        assert_eq!(source.asset.id, asset);
        assert_eq!(source.revision, revision);
        assert_eq!(
            source.asset.path,
            db::AssetPath::new(format!("Sources/{name}")).unwrap()
        );
        assert_eq!(source.asset.bytes, file(name).bytes);
        assert!(source.blobs.is_empty());
    }
    for name in [
        "../cloud.ply",
        "other/cloud.ply",
        "model.glb",
        "source.bp",
        "unknown",
    ] {
        assert!(prepare(name).is_err(), "{name}");
    }
    assert!(
        ProjectDocumentResourceImport::raw_image(file("cloud.ply"), &destination, asset, revision,)
            .is_err()
    );
}

#[test]
fn resolved_resources_publish_multiple_segments_without_saving_unrelated_author_state() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temporary.path().join("Resources.cell"));
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let main = SystemIdGenerator.generate();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    locator: Some(locator.clone()),
                    name: "Resources".into(),
                },
                ProjectDocumentInitialState {
                    main: Some(main),
                    assets: vec![asset(main, AssetKind::Document, "Main.test", b"before")],
                },
            )
            .await
            .unwrap();
        let project = session.manifest().project_id;
        let before = session.open_document(main).await.unwrap();
        let original_saved = session.state().unwrap().saved_through;
        let original_asset_revision = session
            .read_project_document_metadata(ProjectDocumentSource::Saved, main)
            .await
            .unwrap()
            .current_revision
            .unwrap();
        session
            .execute_document_command(
                before.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: main,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: target(main),
                        operation: "test.edit".parse().unwrap(),
                        arguments: Default::default(),
                        expected_revision: Some(before.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();

        let resource = SystemIdGenerator.generate();
        let resource_revision = SystemIdGenerator.generate();
        let paged = SystemIdGenerator.generate();
        let paged_revision = SystemIdGenerator.generate();
        // Both the recorded manifest and the role data exceed one physical page.
        // The largest role also crosses the segment limit.
        let blobs = (0..460)
            .map(|i| {
                let role = format!("{i:03}-{}", "r".repeat(121));
                let bytes = if i == 100 {
                    vec![0xa6; 9 << 20]
                } else {
                    vec![i as u8]
                };
                ProjectDocumentBlobImport {
                    reference: BlobReference {
                        role,
                        blob: db::BlobId::for_bytes(&bytes),
                        len: bytes.len() as u64,
                    },
                    bytes,
                }
            })
            .collect::<Vec<_>>();
        let large = blobs[100].reference.clone();
        let command = ProjectCommand::ImportDocumentResources {
            resources: vec![
                ProjectDocumentResourceImport {
                    asset: asset(resource, AssetKind::Binary, "Media/Resource", b"descriptor"),
                    revision: resource_revision,
                    blobs,
                },
                ProjectDocumentResourceImport {
                    asset: asset(paged, AssetKind::Document, "New.test", b"new paged body"),
                    revision: paged_revision,
                    blobs: Vec::new(),
                },
            ],
        };
        let at = session.current_revision().unwrap();
        let id = SystemIdGenerator.generate();
        let ticket = session
            .project_command_result_ticket(at, id, &command)
            .unwrap();
        let result = session
            .execute_project_command(at, id, command)
            .await
            .unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.revision.value(), at.value() + 1);
        assert_eq!(session.state().unwrap().saved_through, original_saved);
        assert!(session.state().unwrap().dirty);
        assert!(session.current_open_document(main).unwrap().dirty);
        assert_eq!(
            session
                .open_saved_document(main)
                .await
                .unwrap()
                .working
                .encode(),
            b"before"
        );
        assert_eq!(
            session
                .current_open_document(main)
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert_eq!(
            session.open_document(paged).await.unwrap().working.encode(),
            b"new paged body"
        );
        assert_eq!(
            session.open_document(resource).await.err().unwrap().code(),
            ProjectSessionErrorCode::Unsupported
        );

        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(matches!(
            reopened.query_command_result(ticket).await.unwrap(),
            ProjectDocumentCommandOutcome::Synced { .. }
        ));
        reopened
            .acknowledge_observed_command_result(result.clone())
            .await
            .unwrap();
        assert_eq!(reopened.state().unwrap().saved_through, original_saved);
        assert!(reopened.state().unwrap().dirty);
        let reads = |asset| ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: result.revision,
            max_bytes: 64,
        };
        let ctx = OperationContext::default();
        let own = reopened
            .read_execution_document(reads(resource), Some(resource_revision), ctx.clone())
            .await
            .unwrap();
        assert_eq!(own.document.domain, "cell.opaque");
        assert_eq!(&*own.document.bytes, b"descriptor");
        assert_eq!(own.saved_revision, Some(resource_revision));
        assert_eq!(
            &*reopened
                .read_execution_document(reads(main), Some(original_asset_revision), ctx.clone())
                .await
                .unwrap()
                .document
                .bytes,
            b"before"
        );
        assert_eq!(
            &*reopened
                .read_execution_document(reads(main), None, ctx.clone())
                .await
                .unwrap()
                .document
                .bytes,
            b"after"
        );
        let full = reopened
            .raw_document_blob_manifest(
                project,
                resource,
                resource_revision,
                result.revision,
                ctx.clone(),
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            full[0],
            BlobReference {
                role: "content".into(),
                blob: db::BlobId::for_bytes(b"descriptor"),
                len: 10,
            }
        );
        assert!(
            reopened
                .raw_document_blob_manifest(
                    project,
                    paged,
                    paged_revision,
                    result.revision,
                    ctx.clone()
                )
                .await
                .unwrap()
                .is_none()
        );
        let manifest = reopened
            .document_blob_manifest(
                project,
                resource,
                resource_revision,
                result.revision,
                ctx.clone(),
            )
            .await
            .unwrap();
        assert_eq!(manifest.len(), 460);
        assert_eq!(full[1..], manifest);
        assert_eq!(manifest[100], large);
        assert!(
            reopened
                .document_blob_manifest(
                    project,
                    paged,
                    paged_revision,
                    result.revision,
                    ctx.clone()
                )
                .await
                .unwrap()
                .is_empty()
        );
        let read = ProjectResourceBlobRequest {
            project,
            asset: resource,
            revision: resource_revision,
            role: large.role,
            max_bytes: large.len,
            expected_project_revision: Some(result.revision),
        };
        let short = ProjectResourceBlobRequest {
            role: manifest[0].role.clone(),
            max_bytes: 1,
            ..read.clone()
        };
        assert_eq!(
            reopened
                .read_document_blob(short.clone(), ctx.clone().with_budget(1))
                .await
                .unwrap()
                .bytes,
            [0]
        );
        assert_eq!(
            reopened
                .read_document_blob(short, ctx.clone().with_budget(0))
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        let readback = reopened
            .read_document_blob(read.clone(), ctx.clone())
            .await
            .unwrap();
        assert_eq!(readback.blob, large.blob);
        assert_eq!(readback.bytes.len() as u64, large.len);
        assert!(readback.bytes.iter().all(|&byte| byte == 0xa6));
        let error = reopened
            .read_document_blob(
                ProjectResourceBlobRequest {
                    max_bytes: large.len - 1,
                    ..read.clone()
                },
                ctx.clone(),
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::BudgetExceeded);
        let error = reopened
            .read_document_blob(
                ProjectResourceBlobRequest {
                    revision: paged_revision,
                    ..read
                },
                ctx,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code(), ProjectSessionErrorCode::NotFound);

        let clean = reopened
            .execute_project_command(
                result.revision,
                SystemIdGenerator.generate(),
                ProjectCommand::SaveAll,
            )
            .await
            .unwrap();
        assert_eq!(
            reopened.state().unwrap().saved_through,
            clean.revision.value()
        );
        assert!(!reopened.state().unwrap().dirty);
        assert_eq!(
            reopened
                .open_saved_document(main)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
        assert_eq!(
            reopened
                .document_blob_manifest(
                    project,
                    resource,
                    resource_revision,
                    clean.revision,
                    OperationContext::default()
                )
                .await
                .unwrap()
                .len(),
            460
        );
    });
}

#[test]
fn invalid_resolved_resource_batch_does_not_install_any_asset() {
    pollster::block_on(async {
        let temporary = tempfile::tempdir().unwrap();
        let provider =
            DesktopProjectStoreProvider::with_user_state_root(temporary.path().join("state"));
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(ProjectLocator::DesktopPath(
                    temporary.path().join("Invalid.cell"),
                )),
                name: "Invalid".into(),
            })
            .await
            .unwrap();
        let first = SystemIdGenerator.generate();
        let second = SystemIdGenerator.generate();
        let first_resource = || ProjectDocumentResourceImport {
            asset: asset(first, AssetKind::Binary, "Media", b"valid"),
            revision: SystemIdGenerator.generate(),
            blobs: Vec::new(),
        };
        let before = session.current_revision().unwrap();
        let malformed = ProjectDocumentResourceImport {
            asset: asset(second, AssetKind::Binary, "Other", b"also valid"),
            revision: SystemIdGenerator.generate(),
            blobs: vec![ProjectDocumentBlobImport {
                bytes: b"invalid digest".to_vec(),
                reference: BlobReference {
                    role: "test".into(),
                    len: 14,
                    blob: db::BlobId::for_bytes(b"something else"),
                },
            }],
        };
        let failure = session
            .execute_project_command(
                before,
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources {
                    resources: vec![first_resource(), malformed],
                },
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code(), ProjectSessionErrorCode::InvalidRequest);

        let nested = ProjectDocumentResourceImport {
            asset: asset(second, AssetKind::Binary, "Media/ Path", b"nested"),
            revision: SystemIdGenerator.generate(),
            blobs: Vec::new(),
        };
        let failure = session
            .execute_project_command(
                before,
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources {
                    resources: vec![first_resource(), nested],
                },
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code(), ProjectSessionErrorCode::ExternalConflict);
        assert_eq!(session.current_revision().unwrap(), before);
        for source in [ProjectDocumentSource::Author, ProjectDocumentSource::Saved] {
            assert!(
                session
                    .list_project_documents(source, None, 10)
                    .await
                    .unwrap()
                    .assets
                    .is_empty()
            );
        }
    });
}

fn asset(id: AssetId, kind: AssetKind, path: &str, bytes: &[u8]) -> AssetImport {
    AssetImport {
        id,
        kind,
        path: AssetPath::new(path).unwrap(),
        display_name: path.into(),
        tags: Default::default(),
        message: "resolved fixture".into(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn content_only_import_becomes_paged_on_first_edit_and_reopens_with_history_replayed() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Imported.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                locator: Some(locator.clone()),
                name: "Imported".into(),
            })
            .await
            .unwrap();
        let id = SystemIdGenerator.generate();
        let saved = SystemIdGenerator.generate();
        session
            .execute_project_command(
                session.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                ProjectCommand::ImportDocumentResources {
                    resources: vec![ProjectDocumentResourceImport {
                        asset: asset(id, AssetKind::Document, "Domain.doc", b"initial"),
                        revision: saved,
                        blobs: Vec::new(),
                    }],
                },
            )
            .await
            .unwrap();
        drop(session);
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let session = provider
            .open_document_project(locator.clone(), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let before = session.state().unwrap();
        let opened = session.open_document(id).await.unwrap();
        assert_eq!(opened.working.encode(), b"initial");
        assert_eq!(session.state().unwrap(), before);
        let mut baseline = opened.baseline;
        for (command, expected) in [
            (edit(baseline), b"after".as_slice()),
            (ProjectCommand::Undo, b"initial"),
            (ProjectCommand::Redo, b"after"),
        ] {
            let receipt = session
                .execute_document_command(baseline, command)
                .await
                .unwrap();
            session.flush_document_recovery().await.unwrap();
            baseline = receipt.baseline;
            assert_eq!(
                session.current_open_document(id).unwrap().working.encode(),
                expected
            );
        }
        let saved_source = session
            .read_execution_document(
                ProjectAuthorDocumentRequest {
                    project: session.manifest().project_id,
                    asset: id,
                    expected_project_revision: session.current_revision().unwrap(),
                    max_bytes: 256,
                },
                Some(saved),
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(&*saved_source.document.bytes, b"initial");
        session
            .save_document_project(baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        assert_eq!(
            reopened
                .open_saved_document(id)
                .await
                .unwrap()
                .working
                .encode(),
            b"after"
        );
    });
}

#[test]
fn trash_keeps_an_empty_parent_and_two_large_binary_roles_across_cold_open() {
    // Two incompressible 33 MiB roles exercise a real aggregate physical read
    // above the browser directory's 64 MiB limit, not just a declared length.
    use crate::ProjectEntryRef;
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("LargeTrash.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(Adapter)])
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    locator: Some(locator.clone()),
                    name: "LargeTrash".into(),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![],
                },
            )
            .await
            .unwrap();
        let project = session.manifest().project_id;
        let mut seed = 0x98765432u32;
        let mut expected = vec![];
        let resources = ["Parts/A.bin", "Parts/B.bin"]
            .into_iter()
            .map(|path| {
                let id = SystemIdGenerator.generate();
                let revision = SystemIdGenerator.generate();
                let mut bytes = vec![0u8; 33 << 20];
                for word in bytes.chunks_exact_mut(4) {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    word.copy_from_slice(&seed.to_le_bytes());
                }
                let reference = BlobReference {
                    role: "private".into(),
                    blob: db::BlobId::for_bytes(&bytes),
                    len: bytes.len() as u64,
                };
                expected.push((id, revision, reference.clone()));
                ProjectDocumentResourceImport {
                    asset: asset(id, AssetKind::Binary, path, b"descriptor"),
                    revision,
                    blobs: vec![ProjectDocumentBlobImport { reference, bytes }],
                }
            })
            .collect();
        let execute = |command| {
            session.execute_project_command(
                session.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                command,
            )
        };
        execute(ProjectCommand::ImportDocumentResources { resources })
            .await
            .unwrap();
        execute(ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Folder {
                path: AssetPath::new("Parts").unwrap(),
            },
            name: "Empty".into(),
        })
        .await
        .unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        execute(ProjectCommand::DeleteEntries {
            targets: expected
                .iter()
                .map(|(id, _, _)| ProjectEntryRef::Asset { id: *id })
                .collect(),
        })
        .await
        .unwrap();
        session.flush_document_recovery().await.unwrap();
        execute(ProjectCommand::SaveAll).await.unwrap();
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let folders = reopened
            .project_manifest(ProjectDocumentSource::Author)
            .unwrap()
            .document_folder_paths()
            .unwrap();
        for path in ["Parts", "Parts/Empty"] {
            assert!(folders.contains(&AssetPath::new(path).unwrap()));
        }
        let batch = reopened.project_trash().unwrap()[0].id;
        let execute = |command| {
            reopened.execute_project_command(
                reopened.current_revision().unwrap(),
                SystemIdGenerator.generate(),
                command,
            )
        };
        execute(ProjectCommand::RestoreResourceBatch {
            batch,
            destination: None,
        })
        .await
        .unwrap();
        let save = execute(ProjectCommand::SaveAll).await.unwrap();
        for (id, revision, reference) in expected {
            let roles = reopened
                .raw_document_blob_manifest(
                    project,
                    id,
                    revision,
                    save.revision,
                    OperationContext::default(),
                )
                .await
                .unwrap()
                .unwrap();
            assert_eq!(roles[1], reference);
        }
    });
}
