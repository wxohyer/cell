use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectCommand, ProjectCommandResult, ProjectDomainAdapter, ProjectExplorerSnapshot,
    ProjectHistoryState, ProjectSavedPublicationSnapshot, ProjectSessionAdapterPort,
    ProjectSessionCommandPort, ProjectSessionExternalPort, ProjectSessionFuture,
    ProjectSessionQueryPort,
};
use std::{
    cell::RefCell,
    future::Future,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
};

// All mock reads are ready; no executor or production dependency is introduced.
fn ready<T>(future: impl Future<Output = T>) -> T {
    struct NoWake;
    impl Wake for NoWake {
        fn wake(self: Arc<Self>) {}
    }
    let waker = Waker::from(Arc::new(NoWake));
    match std::pin::pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(&waker))
    {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("test read unexpectedly yielded"),
    }
}

struct State {
    revision: ProjectRevision,
    cursor: Option<ProjectEditCursor>,
    saved: db::ResourceCatalog,
    denied: BTreeSet<AssetId>,
    permission_error: Option<Code>,
    requested: Vec<Vec<AssetId>>,
    mutate_during_read: bool,
    cancel_during_read: Option<cell_storage::CancellationToken>,
    snapshot_error: Option<Code>,
    saved_reads: usize,
}
struct Session {
    manifest: db::ProjectManifest,
    state: RefCell<State>,
}
impl ProjectSessionQueryPort for Session {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(ProjectExplorerSnapshot {
            project_id: self.manifest.project_id,
            generation: self.state.borrow().revision.value(),
            entries: vec![],
        })
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        panic!("no history read")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        panic!("no author Catalog read")
    }
    fn author_cursor(&self) -> Result<Option<ProjectEditCursor>, ProjectSessionPortError> {
        Ok(self.state.borrow().cursor)
    }
    fn authorize_saved_publication_asset_views(
        &self,
        project: ProjectId,
        assets: &[AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        let mut state = self.state.borrow_mut();
        assert_eq!(project, self.manifest.project_id);
        if revision != state.revision {
            return Err(error(Code::RevisionConflict, "mock exact project revision"));
        }
        state.requested.push(assets.to_vec());
        if let Some(code) = state.permission_error {
            return Err(error(code, "mock current authority"));
        }
        if assets.iter().any(|asset| state.denied.contains(asset)) {
            return Err(error(Code::PermissionDenied, "revoked"));
        }
        Ok(())
    }
    fn saved_publication_snapshot(
        &self,
        project: ProjectId,
        revision: ProjectRevision,
    ) -> ProjectSessionFuture<'_, ProjectSavedPublicationSnapshot> {
        Box::pin(async move {
            let mut state = self.state.borrow_mut();
            assert_eq!(
                (project, revision),
                (self.manifest.project_id, state.revision)
            );
            state.saved_reads += 1;
            if let Some(code) = state.snapshot_error {
                return Err(error(code, "mock original Head"));
            }
            let result = ProjectSavedPublicationSnapshot {
                project_revision: state.revision,
                catalog: state.saved.clone(),
                entrypoints: BTreeMap::new(),
            };
            if state.mutate_during_read {
                state.cursor.as_mut().unwrap().seq += 1;
            }
            if let Some(token) = &state.cancel_during_read {
                token.cancel();
            }
            Ok(result)
        })
    }
}
impl ProjectSessionAdapterPort for Session {
    fn register_domain_adapter(
        &self,
        _: Arc<dyn ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        panic!("no adapter mutation")
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        Ok(0)
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        Ok(vec![])
    }
}
impl ProjectSessionCommandPort for Session {
    fn execute_command<'a>(
        &'a self,
        _: ProjectCommand,
        _: String,
    ) -> ProjectSessionFuture<'a, ProjectCommandResult> {
        panic!("publication cannot execute Commands")
    }
}
impl ProjectSessionExternalPort for Session {
    fn reload_external_changes(&self) -> ProjectSessionFuture<'_, ()> {
        panic!("no reload")
    }
}

fn fixture() -> (Session, FrozenRunInput, AssetId) {
    let mut ids = SequenceIdGenerator::new(731_000);
    let project = ids.generate();
    let mut catalog = db::ResourceCatalog::new(project, "source evidence");
    let author = ids.generate();
    let cursor = Some(ProjectEditCursor {
        session: ids.generate(),
        seq: 5,
    });
    let revision = ProjectRevision::new(9);
    let mut assets = BTreeMap::new();
    let mut root = None;
    for index in 0..3 {
        let asset = ids.generate();
        let path = AssetPath::new(format!("{index}.scene")).unwrap();
        let now = catalog.created_at;
        let mut current_revision = None;
        // Two exact pins of the same actual asset remain two resources, but one
        // current permission requirement. Third Catalog asset is unrelated.
        for version in 0..if index == 0 { 2 } else { 1 } {
            let pinned = ids.generate();
            current_revision = Some(pinned);
            let bytes = if index == 0 && version == 0 {
                scene_editor::SceneProjectAdapter::new()
                    .create_document(asset)
                    .unwrap()
            } else {
                format!("metadata-only-fixture-{index}-{version}").into_bytes()
            };
            let hash = BlobId::for_bytes(&bytes);
            catalog.revisions.insert(
                pinned,
                db::AssetRevision {
                    id: pinned,
                    asset_id: asset,
                    parent: None,
                    author,
                    created_at: now,
                    message: "exact source".into(),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: hash,
                        len: bytes.len() as u64,
                    }],
                },
            );
            if index < 2 {
                let key = FrozenAssetKey {
                    asset,
                    pinned: Some(pinned),
                };
                root.get_or_insert(key);
                assets.insert(
                    key,
                    crate::input::FrozenRunAsset {
                        key,
                        path: path.clone(),
                        kind: AssetKind::Scene,
                        domain: "cell.scene".into(),
                        saved_revision: Some(pinned),
                        author_revision: None,
                        dirty: false,
                        bytes: Arc::new(bytes),
                        fingerprint: hash,
                        references: vec![],
                        blobs: BTreeMap::from([(
                            "content".into(),
                            FrozenBlob {
                                hash,
                                bytes: catalog.revisions[&pinned].blobs[0].len,
                            },
                        )]),
                    },
                );
            }
        }
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: AssetKind::Scene,
                path,
                display_name: format!("scene {index}"),
                tags: Default::default(),
                current_revision,
                created_at: now,
                updated_at: now,
            },
        );
    }
    let unrelated = *catalog
        .assets
        .keys()
        .find(|id| !assets.keys().any(|key| key.asset == **id))
        .unwrap();
    let input = FrozenRunInput {
        project,
        project_revision: revision,
        root: root.unwrap(),
        policy: RunReadPolicy::SavedPublished,
        assets,
        fingerprint: BlobId::for_bytes(b"original merged closure"),
        floating: BTreeMap::new(),
        payload_bytes_limit: 1024 * 1024,
        author_cursor: cursor,
    };
    (
        Session {
            manifest: db::ProjectManifest::new(project, "source evidence"),
            state: RefCell::new(State {
                revision,
                cursor,
                saved: catalog,
                denied: BTreeSet::new(),
                permission_error: None,
                requested: vec![],
                mutate_during_read: false,
                cancel_during_read: None,
                snapshot_error: None,
                saved_reads: 0,
            }),
        },
        input,
        unrelated,
    )
}

#[test]
fn source_evidence_preserves_actual_closure_pins_and_authorizes_no_unrelated_catalog_asset() {
    let (session, input, unrelated) = fixture();
    let evidence = PublicationSourceEvidence::from_frozen(&input).unwrap();
    assert_eq!(
        evidence.exact_keys().collect::<Vec<_>>(),
        input.assets.keys().copied().collect::<Vec<_>>()
    );
    assert_eq!(evidence.assets().len(), 2);
    assert_eq!(evidence.frozen_fingerprint(), input.fingerprint);
    assert_eq!(evidence.author_cursor(), input.author_cursor);
    session.state.borrow_mut().denied.insert(unrelated);
    ready(evidence.verify_saved_head(&session, &OperationContext::default())).unwrap();
    let state = session.state.borrow();
    assert_eq!(state.saved_reads, 1);
    assert!(state.requested.iter().all(|ids| ids == evidence.assets()));
    assert!(!evidence.assets().contains(&unrelated));
}

#[test]
fn source_evidence_current_revocation_and_busy_keep_typed_errors_without_cursor_changes() {
    let (session, input, _) = fixture();
    let evidence = PublicationSourceEvidence::from_frozen(&input).unwrap();
    evidence.verify_current(&session).unwrap(); // captured cursor may already be dirty
    session
        .state
        .borrow_mut()
        .denied
        .insert(evidence.assets()[0]);
    assert_eq!(
        evidence.verify_current(&session).unwrap_err().code(),
        Code::PermissionDenied
    );
    for code in [Code::Busy, Code::RecoveryRequired, Code::Unsupported] {
        session.state.borrow_mut().permission_error = Some(code);
        assert_eq!(evidence.verify_current(&session).unwrap_err().code(), code);
    }
    assert_eq!(session.state.borrow().cursor, input.author_cursor);
    assert_eq!(session.state.borrow().saved_reads, 0);
}

#[test]
fn source_evidence_saved_read_rejects_mutation_after_freeze_and_preserves_original_head_errors() {
    let (session, input, _) = fixture();
    let evidence = PublicationSourceEvidence::from_frozen(&input).unwrap();
    session.state.borrow_mut().mutate_during_read = true;
    assert_eq!(
        ready(evidence.verify_saved_head(&session, &OperationContext::default()))
            .unwrap_err()
            .code(),
        Code::RevisionConflict
    );
    session.state.borrow_mut().cursor = input.author_cursor;
    session.state.borrow_mut().mutate_during_read = false;
    session.state.borrow_mut().snapshot_error = Some(Code::ExternalConflict);
    assert_eq!(
        ready(evidence.verify_saved_head(&session, &OperationContext::default()))
            .unwrap_err()
            .code(),
        Code::ExternalConflict
    );
    session.state.borrow_mut().snapshot_error = None;
    session.state.borrow_mut().revision = ProjectRevision::new(10);
    assert_eq!(
        evidence.verify_current(&session).unwrap_err().code(),
        Code::RevisionConflict
    );
}

#[test]
fn source_evidence_cancellation_before_and_during_saved_head_read_is_not_erased() {
    let (session, input, _) = fixture();
    let evidence = PublicationSourceEvidence::from_frozen(&input).unwrap();
    let context = OperationContext::default();
    context.cancellation.cancel();
    assert_eq!(
        ready(evidence.verify_saved_head(&session, &context))
            .unwrap_err()
            .code(),
        Code::Cancelled
    );
    assert_eq!(session.state.borrow().saved_reads, 0);
    let context = OperationContext::default();
    session.state.borrow_mut().cancel_during_read = Some(context.cancellation.clone());
    assert_eq!(
        ready(evidence.verify_saved_head(&session, &context))
            .unwrap_err()
            .code(),
        Code::Cancelled
    );
    assert_eq!(session.state.borrow().saved_reads, 1);
}

#[test]
fn source_evidence_saved_inventory_cannot_substitute_latest_or_changed_blob() {
    for mutation in 0..3 {
        let (session, input, _) = fixture();
        let evidence = PublicationSourceEvidence::from_frozen(&input).unwrap();
        let key = input.root;
        let mut state = session.state.borrow_mut();
        match mutation {
            0 => {
                state.saved.assets.remove(&key.asset);
            }
            1 => {
                state.saved.revisions.remove(&key.pinned.unwrap());
            }
            _ => {
                state
                    .saved
                    .revisions
                    .get_mut(&key.pinned.unwrap())
                    .unwrap()
                    .blobs[0]
                    .blob = BlobId::for_bytes(b"substituted");
            }
        }
        drop(state);
        assert_eq!(
            ready(evidence.verify_saved_head(&session, &OperationContext::default()))
                .unwrap_err()
                .code(),
            Code::RevisionConflict
        );
    }
}

fn publish(
    compiled: &crate::compile::CompiledRunInput,
    session: &Session,
) -> Result<super::super::RuntimePublication, String> {
    ready(super::super::build_from_compiled(
        compiled,
        session,
        super::super::PublishOptions {
            title: "original input".into(),
            target_profile: "test".into(),
            target: cell_blueprint_function::LibraryTarget::Native,
            host_specs: &[],
            contracts: crate::PublishContracts {
                builtin_catalog: &[],
                supports_function_profile: |_, _| false,
                authorize_builtin: |_, _| Ok(()),
            },
            validate_ui: &|_| Ok(()),
            limits: cell_release::ReaderLimits::default(),
        },
        OperationContext::default(),
    ))
}

#[test]
fn effect_audio_publication_freezes_the_author_edge_and_rejects_altered_compiled_inputs() {
    use cell_3d::asset::{AssetData, AssetDocument, AssetRef};
    let (session, mut input, _) = fixture();
    input.assets.retain(|key, _| *key == input.root);
    let mut ids = SequenceIdGenerator::new(851_000);
    let mut add = |kind, path: &str, bytes: Vec<u8>, references| {
        let key = FrozenAssetKey {
            asset: ids.generate(),
            pinned: Some(ids.generate()),
        };
        let hash = BlobId::for_bytes(&bytes);
        let content = FrozenBlob {
            hash,
            bytes: bytes.len() as u64,
        };
        input.assets.insert(
            key,
            crate::input::FrozenRunAsset {
                key,
                kind,
                path: AssetPath::new(path).unwrap(),
                domain: if path.ends_with(".fx") {
                    "cell.effect"
                } else {
                    "cell.opaque"
                }
                .into(),
                saved_revision: key.pinned,
                author_revision: None,
                dirty: false,
                bytes: Arc::new(bytes),
                fingerprint: hash,
                references,
                blobs: BTreeMap::from([("content".into(), content)]),
            },
        );
        input.floating.insert(key.asset, key);
        key
    };
    let audio = add(
        AssetKind::Audio,
        "sound.wav",
        b"encoded sound".to_vec(),
        vec![],
    );
    let second = add(AssetKind::Audio, "voice.wav", b"voice".to_vec(), vec![]);
    let mut definition = cell_3d::effects::ops::ParticlePreset::Fountain.build("Sound");
    definition.preview_audio = Some(AssetRef {
        asset: audio.asset,
        revision: None,
    });
    definition.sounds.push(cell_3d::effects::EffectSound {
        id: cell_3d::asset::LocalId::new("voice").unwrap(),
        name: "讲解".into(),
        clip: AssetRef {
            asset: second.asset,
            revision: None,
        },
        volume: 0.25,
        looping: true,
    });
    let bytes = AssetDocument::new(AssetData::Effect(definition))
        .encode()
        .unwrap();
    let references = scene_editor::EffectAdapter::new()
        .referenced_assets(&bytes)
        .unwrap();
    let fx = add(
        scene_editor::effect_asset_kind(),
        "sound.fx",
        bytes,
        references,
    );
    let mut compiled = crate::compile::prepare_run(Arc::new(input), &[], &[]).unwrap();
    let publication = publish(&compiled, &session).unwrap();
    let context = OperationContext::default();
    let reader = cell_release::ReleaseReader::open(
        cell_release::SliceSource(&publication.cellapp),
        0,
        publication.cellapp.len() as u64,
        Default::default(),
        &context,
    )
    .unwrap();
    let record = reader
        .index()
        .manifest
        .resources
        .iter()
        .find(|r| r.key.asset == fx.asset)
        .unwrap();
    let mut expected =
        [audio, second].map(|key| super::super::exact_key(&compiled.frozen, key).unwrap());
    expected.sort();
    assert_eq!(record.dependencies, expected);
    let descriptor = reader
        .read_chunk(&record.runtime_descriptor_chunk, &context)
        .unwrap();
    assert_eq!(
        AssetDocument::decode(&descriptor).unwrap().references(),
        [audio, second].map(|key| (
            AssetRef {
                asset: key.asset,
                revision: key.pinned
            },
            AssetKind::Audio
        ))
    );
    Arc::make_mut(&mut compiled.frozen)
        .floating
        .insert(audio.asset, fx);
    assert!(
        publish(&compiled, &session)
            .err()
            .unwrap()
            .contains("different asset")
    );
    let input = Arc::make_mut(&mut compiled.frozen);
    input.floating.insert(audio.asset, audio);
    input
        .assets
        .get_mut(&fx)
        .unwrap()
        .references
        .retain(|edge| edge.asset != second.asset);
    assert!(
        publish(&compiled, &session)
            .err()
            .unwrap()
            .contains("Audio dependency")
    );
}

#[test]
fn source_evidence_builder_retains_original_input_without_requiring_delivery_port_support() {
    let (session, mut input, _) = fixture();
    input.assets.retain(|key, _| *key == input.root);
    input.floating.insert(input.root.asset, input.root);
    session.state.borrow_mut().permission_error = Some(Code::Unsupported);
    let compiled = crate::compile::prepare_run(Arc::new(input), &[], &[]).unwrap();
    let publication = publish(&compiled, &session).unwrap();
    assert_eq!(
        publication.source.frozen_fingerprint(),
        compiled.frozen.fingerprint
    );
    assert_eq!(
        publication.source.exact_keys().collect::<Vec<_>>(),
        vec![compiled.frozen.root]
    );
    assert!(session.state.borrow().requested.is_empty());
    assert_eq!(
        publication
            .source
            .verify_current(&session)
            .unwrap_err()
            .code(),
        Code::Unsupported
    );
}
