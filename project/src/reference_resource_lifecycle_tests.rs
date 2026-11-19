//! Integrated Core lifecycle, archive and actual immutable CAS proofs; source-only until QA.
use super::*;
use crate::reference_format as refs;
struct DummyScalarFactory;
impl ProjectDomainAdapter for DummyScalarFactory {
    fn domain(&self) -> cell_semantics::SemanticName {
        DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn initial_document_size_upper_bound(&self) -> Option<usize> {
        Some(MAX as usize)
    }
    fn create_document(&self, owner: AssetId) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        Ok(Body::initial(owner).encode())
    }
    fn validate_document(&self, bytes: &[u8]) -> std::result::Result<(), ProjectCommandError> {
        Body::checked(bytes).map(|_| ())
    }
    fn duplicate_document_size_upper_bound(&self, input_len: usize) -> Option<usize> {
        // This compact scalar codec changes only the fixed-width owner UUID.
        Some(input_len)
    }
    fn duplicate_document_with_identities(
        &self,
        source: AssetId,
        destination: AssetId,
        bytes: &[u8],
        identities: &crate::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut body = Body::checked(bytes)?;
        if body.owner != source || identities.assets.get(&source) != Some(&destination) {
            return Err(bad());
        }
        body.owner = destination;
        Ok(body.encode())
    }
    fn supports_noop_action(&self, request: &SemanticActionRequest) -> bool {
        request.operation.as_str() == OP
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(body)))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> std::result::Result<ProjectDomainApplyResult, ProjectCommandError> {
        let body = Body::checked(bytes)?;
        let prepared = body
            .prepare_action(owner, revision, request)?
            .ok_or_else(bad)?;
        Ok(ProjectDomainApplyResult {
            bytes: body.transition(&prepared.delta, false)?.encode(),
            diff: prepared.diff,
            reverse_diff: prepared.reverse_diff,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: DOMAIN,
            canonical_version: 1,
            working_schema: WORKING,
            delta_version: 1,
            operations: &[OP],
            max_body_bytes: MAX,
            max_delta_bytes: MAX,
            max_paired_diff_bytes: MAX,
        })
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> std::result::Result<Vec<u8>, ProjectCommandError> {
        let b = Body::checked(bytes)?;
        if b.owner != owner {
            return Err(bad());
        }
        Ok(b.encode())
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> std::result::Result<(), ProjectCommandError> {
        if schema != WORKING {
            return Err(bad());
        }
        delta(owner, value)?;
        Ok(())
    }
}
fn request(f: &Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "integrated resource lifecycle".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(f: &mut Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    let req = request(f, command);
    let result = f.session.accept_in_session(&req).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.command_id, req.command.command_id);
    assert_eq!(result.to.seq, req.expected.seq + 1);
    req
}
fn root(f: &Fixture) -> ProjectEntryRef {
    ProjectEntryRef::Project {
        id: f.session.state.catalog.project_id,
    }
}
fn asset(id: AssetId) -> ProjectEntryRef {
    ProjectEntryRef::Asset { id }
}
fn folder(p: &str) -> ProjectEntryRef {
    ProjectEntryRef::Folder {
        path: AssetPath::new(p).unwrap(),
    }
}
async fn cold(f: &Fixture) {
    let opened = ProjectResourceSession::open_with_domains(
        FaultFs::new(&f.root),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(DummyScalarFactory)],
        None,
    )
    .await
    .unwrap();
    assert_eq!(opened.state.catalog, f.session.state.catalog);
    assert_eq!(opened.state.folders, f.session.state.folders);
    assert_eq!(opened.state.tombstones, f.session.state.tombstones);
    assert_eq!(opened.edit_cursor(), f.session.edit_cursor());
    assert_eq!(opened.history_state(), f.session.history_state());
    let facts = |r: &refs::Runtime| {
        r.result_facts
            .iter()
            .map(|(id, fact)| (*id, serde_json::to_value(fact.as_ref()).unwrap()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        facts(opened.reference.as_ref().unwrap()),
        facts(f.session.reference.as_ref().unwrap())
    );
    let entries = |h: &db::OperationHistory<ProjectChangeSet>| {
        let (u, r) = h.entries_for_backup();
        [u, r].map(|v| {
            v.into_iter()
                .map(|e| {
                    (
                        e.id,
                        e.reference_entry().unwrap().reference.clone(),
                        e.reference_entry().unwrap().request.clone(),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(entries(&opened.history), entries(&f.session.history));
    let warm = f.session.reference.as_ref().unwrap();
    let actual = opened.reference.as_ref().unwrap();
    assert_eq!(actual.archive, warm.archive);
    assert_eq!(actual.selected_archive, warm.selected_archive);
    assert_eq!(
        actual.selected_resource_catalog,
        warm.selected_resource_catalog
    );
    assert_eq!(
        serde_json::to_value(&actual.selections).unwrap(),
        serde_json::to_value(&warm.selections).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&actual.physical_selections).unwrap(),
        serde_json::to_value(&warm.physical_selections).unwrap()
    );
}
#[test]
fn integrated_frozen_birth_death_archive_joint_paths_checkpoint_preserve_cold() {
    pollster::block_on(async {
        for policy in [
            ProjectSessionSaveHistory::Checkpoint,
            ProjectSessionSaveHistory::Preserve,
        ] {
            let mut f = Fixture::new().await;
            f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
            let project = f.session.state.catalog.project_id;
            let a = f.a;
            let b = f.b;
            accept(
                &mut f,
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Container".into(),
                },
            )
            .await;
            let death = accept(
                &mut f,
                ProjectCommand::DeleteEntries {
                    targets: vec![asset(a)],
                },
            )
            .await;
            let birth = accept(
                &mut f,
                ProjectCommand::CreateAsset {
                    parent: folder("Container"),
                    name: "C.bin".into(),
                    kind: AssetKind::Binary,
                },
            )
            .await;
            let c = super::super::reference_resources::reference_create_asset_id(
                birth.command.command_id,
            );
            assert!(f.session.state.catalog.assets.contains_key(&c));
            assert!(
                !f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .selections
                    .contains_key(&c)
            );
            assert_eq!(f.session.state.catalog.assets[&c].current_revision, None);
            let n_catalog = f.session.state.catalog.clone();
            let n_archive = f.session.reference.as_ref().unwrap().archive.clone();
            let save = request(&f, ProjectCommand::SaveAll).command;
            let n = f.session.edit_cursor();
            let plan = f
                .session
                .prepare_session_save_with_history(&save, n, policy)
                .await
                .unwrap();
            let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
            let tail_death = accept(
                &mut f,
                ProjectCommand::DeleteEntries {
                    targets: vec![asset(c)],
                },
            )
            .await;
            let tail_restore = accept(
                &mut f,
                ProjectCommand::RestoreEntries {
                    targets: vec![asset(a)],
                },
            )
            .await;
            let tail_path = accept(
                &mut f,
                ProjectCommand::RenameEntry {
                    target: folder("Container"),
                    name: "TailDirectory".into(),
                },
            )
            .await;
            let m_catalog = f.session.state.catalog.clone();
            let m_archive = f.session.reference.as_ref().unwrap().archive.clone();
            let storage = f.session.storage.clone();
            let result = f
                .session
                .complete_session_save(frozen.publish(&storage).await);
            assert_eq!(
                result.command.status,
                ProjectCommandStatus::Applied,
                "{result:?}"
            );
            assert_eq!(
                f.session
                    .state
                    .catalog
                    .assets
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                m_catalog.assets.keys().copied().collect::<Vec<_>>()
            );
            assert_eq!(f.session.reference.as_ref().unwrap().archive, m_archive);
            assert_eq!(
                f.session.reference.as_ref().unwrap().physical_archive,
                n_archive
            );
            assert_eq!(
                f.session
                    .saved_publication_state()
                    .catalog
                    .assets
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                n_catalog.assets.keys().copied().collect::<Vec<_>>()
            );
            assert!(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .physical_selections
                    .contains_key(&c)
            );
            let revision = f.session.reference.as_ref().unwrap().physical_selections[&c].revision;
            assert_eq!(f.session.state.catalog.revisions[&revision].parent, None);
            for cid in [
                death.command.command_id,
                birth.command.command_id,
                tail_death.command.command_id,
                tail_restore.command.command_id,
                tail_path.command.command_id,
                save.command_id,
            ] {
                assert!(
                    f.session
                        .reference
                        .as_ref()
                        .unwrap()
                        .result_facts
                        .contains_key(&cid)
                );
            }
            f.session.flush_recovery().await.unwrap();
            cold(&f).await;
            for _ in 0..3 {
                accept(&mut f, ProjectCommand::Undo).await;
            }
            assert!(
                f.session.state.catalog.assets.contains_key(&c)
                    && f.session.state.catalog.assets.contains_key(&b)
            );
            if policy == ProjectSessionSaveHistory::Checkpoint {
                accept(&mut f, ProjectCommand::Undo).await;
                assert_eq!(f.session.state.catalog.assets[&c].current_revision, None);
                assert!(
                    f.session
                        .reference
                        .as_ref()
                        .unwrap()
                        .physical_selections
                        .contains_key(&c)
                );
                f.session.flush_recovery().await.unwrap();
                cold(&f).await;
                accept(&mut f, ProjectCommand::Redo).await;
            }
            for _ in 0..3 {
                accept(&mut f, ProjectCommand::Redo).await;
            }
            assert_eq!(f.session.reference.as_ref().unwrap().archive, m_archive);
            f.session.flush_recovery().await.unwrap();
            cold(&f).await;
            f.assert_b_unchanged().await;
        }
    });
}
#[test]
fn integrated_archive_actual_material_absence_allocation_authorization_and_cancel() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let a = f.a;
        let b = f.b;
        let exact_revision = f.session.state.catalog.assets[&a].current_revision.unwrap();
        let original_bytes = f
            .session
            .read_domain_document(&f.principal, a)
            .await
            .unwrap()
            .bytes
            .materialize(MAX as usize)
            .unwrap()
            .to_vec();
        let before = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let cancelled = request(
            &f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a)],
            },
        );
        let plan = f.session.prepare_session_edit(&cancelled).await.unwrap();
        drop(plan);
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        let prepared_request = request(
            &f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a)],
            },
        );
        let plan = f
            .session
            .prepare_session_edit(&prepared_request)
            .await
            .unwrap();
        let rule = SystemIdGenerator.generate();
        let scope = db::asset_scope(&f.session.state.catalog, a).unwrap();
        f.session
            .state
            .catalog
            .policies
            .insert(cell_permission::PolicyRule::new(
                rule,
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
        let denied = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(denied.status, ProjectSessionEditStatus::Rejected);
        assert!(
            denied
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::PermissionDenied)
        );
        f.session.state.catalog.policies.remove(rule).unwrap();
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.edit_cursor(), cursor);
        let original = accept(
            &mut f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a)],
            },
        )
        .await;
        f.session.flush_recovery().await.unwrap();
        cold(&f).await;
        for capability in ["project.view", "asset.view"] {
            let id = SystemIdGenerator.generate();
            let scope = if capability == "project.view" {
                db::project_scope(&f.session.state.catalog).unwrap()
            } else {
                db::asset_scope(&f.session.state.catalog, a).unwrap()
            };
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    id,
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            for source in [
                ProjectResourceArchiveSource::Author,
                ProjectResourceArchiveSource::SelectedSaved,
                ProjectResourceArchiveSource::Published,
            ] {
                let query = ProjectResourceArchiveSourceQuery {
                    project: f.session.state.catalog.project_id,
                    expected_revision: f.session.revision(),
                    expected_cursor: f.session.edit_cursor(),
                    source,
                };
                let result = f
                    .session
                    .query_project_resource_archive_source(&f.principal, &query)
                    .await;
                // Selected/Published currently contain no asset rows, so asset.view
                // is required only for the nonempty Author archive, project.view for all.
                if capability == "project.view" || source == ProjectResourceArchiveSource::Author {
                    assert_eq!(
                        result
                            .err()
                            .expect("complete archive source must reject current denied capability")
                            .code,
                        ProjectErrorCode::PermissionDenied
                    );
                } else {
                    assert!(result.unwrap().entries.is_empty());
                }
            }
            f.session.state.catalog.policies.remove(id).unwrap();
        }
        let runtime = f.session.reference.as_ref().unwrap();
        let archive_ref = runtime.archive.clone();
        let wire = runtime.archive_value.as_ref().clone();
        assert_eq!(wire.entries.len(), 1);
        assert_eq!(wire.entries[0].owners[0].author.owner, a);
        let mut wrong = wire.clone();
        wrong.entries[0].owners[0].author.owner = b;
        let error = super::super::reference_resource_archive::validate_archive_metadata(
            &wrong,
            &f.session.state.catalog,
            &mut refs::Budget::cold(),
        )
        .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        let envelope = refs::Envelope {
            project: f.session.state.catalog.project_id,
            role: refs::Role::ResourceArchive,
            version: refs::VERSION,
            payload: wire.clone(),
        };
        let bytes = refs::encode(
            &envelope,
            crate::PROJECT_FOLDERS_OBJECT_BYTES,
            &mut refs::Budget::cold(),
        )
        .unwrap();
        assert_eq!(BlobId::for_bytes(&bytes), archive_ref.digest);
        let hex = archive_ref.digest.hex();
        let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        for corrupt in [false, true] {
            if corrupt {
                let mut bad = bytes.clone();
                let last = bad.len() - 1;
                bad[last] ^= 1;
                std::fs::write(&path, bad).unwrap();
            } else {
                std::fs::remove_file(&path).unwrap();
            }
            let opened = ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(DummyScalarFactory)],
                None,
            )
            .await;
            std::fs::write(&path, &bytes).unwrap();
            let error = opened
                .err()
                .expect("actual owning archive material must reject");
            let ProjectResourceSessionError::Command(error) = error else {
                panic!("reference cold rejection must preserve exact Core error");
            };
            assert_eq!(
                error.code,
                if corrupt {
                    ProjectErrorCode::InvalidRequest
                } else {
                    ProjectErrorCode::OperationFailed
                }
            );
            cold(&f).await;
        }
        let save = request(&f, ProjectCommand::SaveAll).command;
        let cursor = f.session.edit_cursor();
        assert_eq!(
            f.session
                .save_all_in_session(&save, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        assert!(f.session.state.catalog.retired_assets.contains_key(&a));
        assert!(
            !f.session
                .saved_publication_state()
                .catalog
                .assets
                .contains_key(&a)
        );
        let exact = ProjectResourceBlobRequest {
            project: f.session.state.catalog.project_id,
            asset: a,
            revision: exact_revision,
            role: "content".into(),
            max_bytes: MAX,
            expected_project_revision: Some(f.session.revision()),
        };
        let content = f
            .session
            .read_resource_blob(&f.principal, &exact, &OperationContext::default())
            .await
            .unwrap();
        assert_eq!(content.asset, a);
        assert_eq!(content.revision, exact_revision);
        assert_eq!(content.bytes, original_bytes);
        let typed = f
            .session
            .read_saved_author_document(
                &f.principal,
                &ProjectSavedAuthorDocumentRequest {
                    project: f.session.state.catalog.project_id,
                    asset: a,
                    revision: exact_revision,
                    expected_project_revision: f.session.revision(),
                    max_bytes: MAX,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(typed.asset, a);
        assert_eq!(typed.revision, exact_revision);
        assert_eq!(typed.kind, AssetKind::Binary);
        assert_eq!(typed.hash, content.blob);
        assert_eq!(typed.bytes, original_bytes);

        let mut wrong_owner = exact.clone();
        wrong_owner.asset = b;
        assert_eq!(
            f.session
                .read_resource_blob(&f.principal, &wrong_owner, &OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        let deny = SystemIdGenerator.generate();
        let scope = db::asset_scope(&f.session.state.catalog, a).unwrap();
        f.session
            .state
            .catalog
            .policies
            .insert(cell_permission::PolicyRule::new(
                deny,
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                scope,
                Effect::Deny,
            ))
            .unwrap();
        assert_eq!(
            f.session
                .read_resource_blob(&f.principal, &exact, &OperationContext::default())
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        f.session.state.catalog.policies.remove(deny).unwrap();
        assert_eq!(
            f.session
                .read_resource_blob(&f.principal, &exact, &OperationContext::default())
                .await
                .unwrap()
                .bytes,
            original_bytes
        );
        let (undo, _) = f.session.history.entries_for_backup();
        let entry = undo
            .iter()
            .find(|e| {
                matches!(
                    &e.reference_entry().unwrap().effect,
                    refs::Effect::ResourceTopology { .. }
                )
            })
            .unwrap();
        let refs::Effect::ResourceTopology { source, .. } =
            &entry.reference_entry().unwrap().effect
        else {
            unreachable!()
        };
        assert_eq!(source.saved.len(), 2);
        let mut false_absence = source.clone();
        false_absence.saved.pop();
        let error = refs::verify_resource_source(
            &f.session.storage,
            &f.session.reference.as_ref().unwrap().pending,
            f.session.state.catalog.project_id,
            &false_absence,
            &mut refs::Budget::cold(),
        )
        .await
        .err()
        .expect("complete sparse source forbids false absence");
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        let req = request(
            &f,
            ProjectCommand::CreateAsset {
                parent: root(&f),
                name: "New.bin".into(),
                kind: AssetKind::Binary,
            },
        )
        .command;
        let at = chrono::Utc::now();
        let wrong_allocation = Some(refs::ResourceAllocation::Create { asset: a });
        let error = super::super::reference_resources::rebuild_reference_topology(
            &f.session.storage,
            &f.session.reference.as_ref().unwrap().pending,
            &f.session.state,
            &req,
            &[Arc::new(DummyScalarFactory)],
            at,
            &wrong_allocation,
            SystemIdGenerator.generate(),
            None,
            None,
            None,
            &[],
            &[],
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert!(error.message.contains("allocation binding"));
        let mut owner = refs::Budget::cold();
        let mut tiny = owner.take_allowance(0, 0, 0, 0, 0).unwrap();
        let budget_error = super::super::reference_resource_archive::validate_archive_metadata(
            &wire,
            &f.session.state.catalog,
            &mut tiny,
        )
        .unwrap_err();
        assert_eq!(budget_error.code, ProjectErrorCode::BudgetExceeded);
        // Exercise the real generic copier once, then corrupt its recorded map.
        // Rebuild uses the same original source/request/time, never a guessed map.
        let copy_source = f.session.state.clone();
        let destination = root(&f);
        let copy_request = accept(
            &mut f,
            ProjectCommand::DuplicateAssets {
                assets: vec![b],
                destination,
            },
        )
        .await;
        let (undo, _) = f.session.history.entries_for_backup();
        let copied = undo.last().unwrap();
        let refs::Effect::ResourceTopology {
            allocation: Some(allocation),
            at,
            source_content,
            output_content,
            before_owners,
            after_owners,
            ..
        } = &copied.reference_entry().unwrap().effect
        else {
            panic!("actual copy allocation proof")
        };
        let mut tampered = allocation.clone();
        let refs::ResourceAllocation::Copy { assets, .. } = &mut tampered else {
            panic!("real Copy mapping")
        };
        assert_eq!(assets.len(), 1);
        assets[0].1 = a;
        let error = super::super::reference_resources::rebuild_reference_topology(
            &f.session.storage,
            &f.session.reference.as_ref().unwrap().pending,
            &copy_source,
            &copy_request.command,
            &[Arc::new(DummyScalarFactory)],
            *at,
            &Some(tampered),
            copied.id,
            Some(&copy_request),
            Some(
                &before_owners
                    .iter()
                    .map(|slot| (slot.owner, slot.clone()))
                    .collect(),
            ),
            Some(
                &after_owners
                    .iter()
                    .map(|slot| (slot.owner, slot.clone()))
                    .collect(),
            ),
            source_content,
            output_content,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::InvalidRequest);
        assert!(error.message.contains("Copy complete identity map"));
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .result_facts
                .contains_key(&original.command.command_id)
        );
        f.assert_b_unchanged().await;
    });
}

/// Independent actual-CAS role graph. It reads stored envelopes and does not use
/// production ledger facts, declared credit, reducer estimates or owner headers
/// to invent body reachability. Archives explicitly own their real image lineage.
struct ActualUnion<'a> {
    root: &'a std::path::Path,
    project: db::ProjectId,
    own: BTreeMap<(refs::Role, BlobId), u64>,
    full: BTreeSet<(refs::Role, BlobId)>,
    image_refs: BTreeMap<String, refs::ObjectRef>,
    image_seen: BTreeSet<(AssetId, refs::ImageId)>,
    archive_bodies: BTreeSet<BlobId>,
}
impl ActualUnion<'_> {
    fn bytes(&self, r: &refs::ObjectRef) -> Vec<u8> {
        assert_eq!(r.project, self.project);
        assert_eq!(r.version, refs::VERSION);
        let hex = r.digest.hex();
        let bytes =
            std::fs::read(self.root.join(".cell/objects").join(&hex[..2]).join(&hex)).unwrap();
        assert_eq!(bytes.len() as u64, r.length);
        assert_eq!(BlobId::for_bytes(&bytes), r.digest);
        bytes
    }
    fn read<T: DeserializeOwned>(&self, r: &refs::ObjectRef) -> T {
        let envelope: refs::Envelope<T> = serde_json::from_slice(&self.bytes(r)).unwrap();
        assert_eq!(envelope.project, self.project);
        assert_eq!(envelope.role, r.role);
        assert_eq!(envelope.version, refs::VERSION);
        envelope.payload
    }
    fn index(&self, root: &refs::IndexRoot) -> BTreeMap<String, refs::ObjectRef> {
        let mut stack: Vec<_> = root.tree.iter().cloned().collect();
        let mut seen = BTreeSet::new();
        let mut result = BTreeMap::new();
        while let Some(r) = stack.pop() {
            assert!(seen.insert(r.digest));
            assert!(seen.len() < 4096);
            let node: refs::IndexNode = self.read(&r);
            match node {
                refs::IndexNode::Leaf { entries } => {
                    for (k, v) in entries {
                        assert!(result.insert(k, v).is_none());
                    }
                }
                refs::IndexNode::Branch { left, right, .. } => {
                    stack.push(left);
                    stack.push(right);
                }
            }
        }
        assert_eq!(result.len() as u64, root.count);
        result
    }
    fn leaf(&mut self, r: &refs::ObjectRef) {
        self.bytes(r);
        if r.role != refs::Role::RawBody {
            let _: serde_json::Value = self.read(r);
        }
        if let Some(old) = self.own.insert((r.role, r.digest), r.length) {
            assert_eq!(old, r.length);
        }
    }
    fn image(&mut self, owner: AssetId, id: refs::ImageId) {
        if !self.image_seen.insert((owner, id)) {
            return;
        }
        let r = self.image_refs[&id.to_string()].clone();
        let image: refs::Image = self.read(&r);
        assert_eq!(image.owner, owner);
        assert_eq!(image.id, id);
        self.object(&r);
    }
    fn resource_source(&mut self, source: &refs::FrozenResourceSource) {
        self.leaf(&source.source);
        for r in [
            &source.header.catalog,
            &source.header.selected_resource_catalog,
            &source.header.settings,
        ] {
            self.leaf(r);
        }
        for r in [&source.header.archive, &source.header.selected_archive] {
            self.object(r);
        }
        for r in [
            source.header.folders.as_ref(),
            source.header.selected_folders.as_ref(),
            source.header.selected_settings.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            self.leaf(r);
        }
        for member in source
            .author
            .iter()
            .chain(&source.saved)
            .chain(&source.related_images)
        {
            for r in member.path.iter().chain(std::iter::once(&member.value)) {
                self.leaf(r);
            }
        }
    }
    fn object(&mut self, r: &refs::ObjectRef) {
        self.leaf(r);
        if !self.full.insert((r.role, r.digest)) {
            return;
        }
        match r.role {
            refs::Role::HistoryRoot => {
                let h: refs::HistoryRoot = self.read(r);
                for r in [h.undo, h.redo].into_iter().flatten() {
                    self.object(&r);
                }
            }
            refs::Role::HistoryNode => match self.read::<refs::HistoryNode>(r) {
                refs::HistoryNode::Leaf { entry } => self.object(&entry),
                refs::HistoryNode::Branch { left, right, .. } => {
                    self.object(&left);
                    self.object(&right);
                }
            },
            refs::Role::HistoryEntry => {
                let e: refs::Entry = self.read(r);
                let refs::Origin::Single { request } = e.origin else {
                    panic!("original single cause required")
                };
                self.object(&request);
                self.object(&e.effect);
            }
            refs::Role::ResourceArchive => {
                let archive: refs::ResourceArchive = self.read(r);
                for entry in archive.entries {
                    for owner in entry.owners {
                        let actual: refs::Image = self.read(&owner.image);
                        assert_eq!(actual.owner, owner.author.owner);
                        assert_eq!(actual.id, owner.author.image);
                        assert_eq!(actual.author_revision, owner.author.revision);
                        assert_eq!(actual.codec, owner.codec);
                        assert_eq!(
                            self.image_refs[&owner.author.image.to_string()],
                            owner.image,
                            "complete archived Image ref matches actual index"
                        );
                        self.image(owner.author.owner, owner.author.image);
                    }
                }
            }
            refs::Role::Image => {
                let image: refs::Image = self.read(r);
                match image.representation {
                    refs::Representation::Full { body, .. } => {
                        self.archive_bodies.insert(body.digest);
                        self.object(&body);
                    }
                    refs::Representation::Delta { base, delta, .. } => {
                        self.image(image.owner, base);
                        self.object(&delta);
                    }
                }
            }
            refs::Role::Effect => match self.read::<refs::Effect>(r) {
                refs::Effect::ResourceTopology {
                    before,
                    after,
                    source,
                    images,
                    source_content,
                    output_content,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    for roots in [before, after] {
                        for r in [roots.catalog, roots.folders, roots.archive, roots.settings] {
                            self.object(&r);
                        }
                    }
                    self.resource_source(&source);
                    for image in images {
                        let wire: refs::Image = self.read(&image.reference);
                        assert_eq!(wire.owner, image.owner);
                        assert_eq!(wire.id, image.image);
                        self.object(&image.reference);
                    }
                    for content in source_content.into_iter().chain(output_content) {
                        self.object(&content.content);
                    }
                    self.object(&forward_diff);
                    self.object(&reverse_diff);
                }
                refs::Effect::Folders {
                    before_settings,
                    before_archive,
                    before_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                } => {
                    for r in [
                        before_settings,
                        before_archive,
                        before_catalog,
                        before,
                        after,
                        forward_diff,
                        reverse_diff,
                    ] {
                        self.object(&r);
                    }
                }
                refs::Effect::AssetPaths {
                    before_settings,
                    before_archive,
                    before_catalog,
                    after_catalog,
                    before_folders,
                    after_folders,
                    forward_diff,
                    reverse_diff,
                } => {
                    for r in [
                        before_settings,
                        before_archive,
                        before_catalog,
                        after_catalog,
                        before_folders,
                        after_folders,
                        forward_diff,
                        reverse_diff,
                    ] {
                        self.object(&r);
                    }
                }
                refs::Effect::Settings {
                    before_archive,
                    before_folders,
                    before_catalog,
                    after_catalog,
                    before,
                    after,
                    forward_diff,
                    reverse_diff,
                } => {
                    for r in [
                        before_archive,
                        before_folders,
                        before_catalog,
                        after_catalog,
                        before,
                        after,
                        forward_diff,
                        reverse_diff,
                    ] {
                        self.object(&r);
                    }
                }
                refs::Effect::Domain {
                    owner,
                    before,
                    after,
                    saved_image_at_creation,
                    source,
                    delta,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    if let Some(source) = source {
                        self.resource_source(&source);
                    }
                    for image in [Some(before), Some(after), saved_image_at_creation]
                        .into_iter()
                        .flatten()
                    {
                        self.image(owner, image);
                    }
                    for r in [delta, forward_diff, reverse_diff] {
                        self.object(&r);
                    }
                }
                refs::Effect::DomainFull {
                    owner,
                    before,
                    after,
                    saved_image_at_creation,
                    source,
                    forward_diff,
                    reverse_diff,
                    ..
                } => {
                    self.resource_source(&source);
                    // Full cause verifier reads only this HistoryRoot and its publication context,
                    // not an unrelated historical stack closure.
                    self.leaf(&source.header.history);
                    let history: refs::HistoryRoot = self.read(&source.header.history);
                    self.leaf(&history.publication_context);
                    for image in [Some(before), Some(after), saved_image_at_creation]
                        .into_iter()
                        .flatten()
                    {
                        self.image(owner, image);
                    }
                    for object in [forward_diff, reverse_diff] {
                        self.object(&object);
                    }
                }
                refs::Effect::SavedSelection {
                    owners,
                    witness,
                    resource_catalog,
                    archive,
                    folders,
                    settings,
                    ..
                } => {
                    for r in resource_catalog
                        .into_iter()
                        .flat_map(|e| [e.before, e.after])
                        .chain(archive.into_iter().flat_map(|e| [e.before, e.after]))
                        .chain(folders.into_iter().flat_map(|e| [e.before, e.after]))
                        .chain(settings.into_iter().flat_map(|e| [e.before, e.after]))
                    {
                        self.object(&r);
                    }
                    for r in [
                        &witness.header.catalog,
                        &witness.header.selected_resource_catalog,
                        &witness.header.settings,
                    ] {
                        self.leaf(r);
                    }
                    for r in [&witness.header.archive, &witness.header.selected_archive] {
                        self.object(r);
                    }
                    for r in [
                        witness.header.folders.as_ref(),
                        witness.header.selected_folders.as_ref(),
                        witness.header.selected_settings.as_ref(),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        self.leaf(r);
                    }
                    for edge in owners {
                        for saved in edge.before.into_iter().chain(edge.after) {
                            self.image(edge.owner, saved.image);
                        }
                    }
                    for member in witness
                        .author
                        .into_iter()
                        .chain(witness.saved)
                        .chain(witness.images)
                    {
                        for r in member.path.into_iter().chain(std::iter::once(member.value)) {
                            self.leaf(&r);
                        }
                    }
                }
            },
            refs::Role::RawBody
            | refs::Role::Request
            | refs::Role::Delta
            | refs::Role::Diff
            | refs::Role::Catalog
            | refs::Role::Folders
            | refs::Role::Settings => {}
            other => panic!("unexpected full history edge {other:?}"),
        }
    }
}
#[test]
fn integrated_actual_archive_full_closure_union_never_promotes_unrelated_active_header() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let a = f.a;
        let b = f.b;
        accept(
            &mut f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a)],
            },
        )
        .await;
        f.session.flush_recovery().await.unwrap();
        let runtime = f.session.reference.as_ref().unwrap();
        let mut oracle = ActualUnion {
            root: &f.root,
            project: runtime.project,
            own: BTreeMap::new(),
            full: BTreeSet::new(),
            image_refs: BTreeMap::new(),
            image_seen: BTreeSet::new(),
            archive_bodies: BTreeSet::new(),
        };
        let state: refs::StateRoot = oracle.read(&runtime.state_root);
        oracle.image_refs = oracle.index(&state.images);
        oracle.object(&state.history);
        assert!(
            oracle
                .full
                .contains(&(refs::Role::ResourceArchive, runtime.archive.digest)),
            "actual history Archive is full, not metadata credit"
        );
        let archived = &runtime.archive_value.entries[0].owners[0];
        assert_eq!(archived.author.owner, a);
        assert!(
            oracle
                .full
                .contains(&(refs::Role::Image, archived.image.digest))
        );
        let published: refs::PublishedCommit =
            oracle.read(&runtime.head.head.root_view.published_commit);
        let owners = oracle.index(&published.owners);
        let mut baseline = BTreeSet::new();
        let mut b_raw = None;
        let mut b_image = None;
        for r in owners.values() {
            let saved: refs::SavedOwner = oracle.read(r);
            let image: refs::Image = oracle.read(&oracle.image_refs[&saved.image.to_string()]);
            let refs::Representation::Full { body, .. } = image.representation else {
                panic!("physical pin must be exact Full")
            };
            oracle.bytes(&body);
            baseline.insert((body.role, body.digest));
            if saved.owner == b {
                b_raw = Some(body.digest);
                b_image = Some(oracle.image_refs[&saved.image.to_string()].clone());
            }
        }
        assert!(
            oracle
                .own
                .contains_key(&(refs::Role::RawBody, b_raw.unwrap())),
            "DeleteA really reads remaining B to validate inbound references; this is not header-only credit"
        );
        assert!(
            oracle
                .full
                .contains(&(refs::Role::Image, b_image.unwrap().digest)),
            "real related B Image is a strong owning proof"
        );
        let (entries, _) = f.session.history.entries_for_backup();
        assert!(entries.iter().any(|entry|matches!(&entry.reference_entry().unwrap().effect,refs::Effect::ResourceTopology {images,..} if images.iter().any(|proof|proof.owner==b))),"B's strong proof comes from the actual deletion evidence");
        let expected: u128 = oracle
            .own
            .iter()
            .filter(|(key, _)| !baseline.contains(key))
            .map(|(_, length)| *length as u128)
            .sum();
        assert_eq!(
            runtime.history_ledger.logical_bytes(),
            expected,
            "independent exact CAS byte union excluding exact physical baseline"
        );
        assert!(expected > 0);
        cold(&f).await;
        let mut empty = Fixture::new().await;
        let parent = root(&empty);
        accept(
            &mut empty,
            ProjectCommand::CreateFolder {
                parent,
                name: "HeaderOnly".into(),
            },
        )
        .await;
        accept(
            &mut empty,
            ProjectCommand::DeleteEntries {
                targets: vec![folder("HeaderOnly")],
            },
        )
        .await;
        empty.session.flush_recovery().await.unwrap();
        let runtime = empty.session.reference.as_ref().unwrap();
        let mut header = ActualUnion {
            root: &empty.root,
            project: runtime.project,
            own: BTreeMap::new(),
            full: BTreeSet::new(),
            image_refs: BTreeMap::new(),
            image_seen: BTreeSet::new(),
            archive_bodies: BTreeSet::new(),
        };
        let state: refs::StateRoot = header.read(&runtime.state_root);
        header.image_refs = header.index(&state.images);
        header.object(&state.history);
        let physical: refs::PublishedCommit =
            header.read(&runtime.head.head.root_view.published_commit);
        let mut baseline = BTreeSet::new();
        for value in header.index(&physical.owners).values() {
            let saved: refs::SavedOwner = header.read(value);
            let image_ref = &header.image_refs[&saved.image.to_string()];
            let image: refs::Image = header.read(image_ref);
            let refs::Representation::Full { body, .. } = image.representation else {
                panic!("fixture physical image is Full")
            };
            baseline.insert((body.role, body.digest));
            assert!(!header.full.contains(&(refs::Role::Image, image_ref.digest)));
            assert!(
                !header.own.contains_key(&(refs::Role::RawBody, body.digest)),
                "unread header-only A/B gains no image/body history edge"
            );
        }
        let exact: u128 = header
            .own
            .iter()
            .filter(|(key, _)| !baseline.contains(key))
            .map(|(_, length)| *length as u128)
            .sum();
        assert_eq!(
            runtime.history_ledger.logical_bytes(),
            exact,
            "fresh formal empty-folder trace exact independent union"
        );
        cold(&empty).await;
    });
}
#[test]
fn integrated_replacement_save_has_exact_four_optional_selection_edges() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let a = f.a;
        let b = f.b;
        let destination = root(&f);
        accept(
            &mut f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a), asset(b)],
            },
        )
        .await;
        let first = accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: destination.clone(),
                name: "C.bin".into(),
                kind: AssetKind::Binary,
            },
        )
        .await;
        let second = accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: destination,
                name: "D.bin".into(),
                kind: AssetKind::Binary,
            },
        )
        .await;
        let c =
            super::super::reference_resources::reference_create_asset_id(first.command.command_id);
        let d =
            super::super::reference_resources::reference_create_asset_id(second.command.command_id);
        let save = request(&f, ProjectCommand::SaveAll).command;
        let cursor = f.session.edit_cursor();
        let result = f.session.save_all_in_session(&save, cursor).await;
        assert_eq!(result.command.status, ProjectCommandStatus::Applied);
        let (undo, _) = f.session.history.entries_for_backup();
        let entry = undo.last().unwrap();
        let refs::Effect::SavedSelection { owners, .. } = &entry.reference_entry().unwrap().effect
        else {
            panic!("one actual replacement save checkpoint")
        };
        assert_eq!(owners.len(), 4);
        let changes = owners
            .iter()
            .map(|e| {
                (
                    e.owner,
                    (
                        e.before.as_ref().map(|v| v.owner),
                        e.after.as_ref().map(|v| v.owner),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            changes,
            BTreeMap::from([
                (a, (Some(a), None)),
                (b, (Some(b), None)),
                (c, (None, Some(c))),
                (d, (None, Some(d)))
            ])
        );
        for id in [c, d] {
            let revision = f.session.state.catalog.assets[&id]
                .current_revision
                .unwrap();
            assert_eq!(f.session.state.catalog.revisions[&revision].parent, None);
        }
        f.session.flush_recovery().await.unwrap();
        cold(&f).await;
    });
}

#[test]
fn integrated_physical_only_save_rechecks_owner_and_settings_permissions_atomically() {
    pollster::block_on(async {
        async fn denied_prepare(
            f: &mut Fixture,
            capability: &str,
            scope: cell_permission::ScopePath,
        ) {
            f.session.flush_recovery().await.unwrap();
            let rule = SystemIdGenerator.generate();
            f.session
                .state
                .catalog
                .policies
                .insert(cell_permission::PolicyRule::new(
                    rule,
                    SubjectSelector::Principal(f.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    Effect::Deny,
                ))
                .unwrap();
            f.session.authorize(&f.principal, "project.view").unwrap();
            let state = f.session.state.clone();
            let revision = f.session.revision();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let runtime = f.session.reference.as_ref().unwrap();
            let root = runtime.state_root.clone();
            let pending = runtime.pending.refs.clone();
            let facts = runtime
                .result_facts
                .iter()
                .map(|(id, value)| (*id, serde_json::to_value(value.as_ref()).unwrap()))
                .collect::<BTreeMap<_, _>>();
            let save = request(f, ProjectCommand::SaveAll).command;
            let error = f
                .session
                .prepare_session_save(&save, cursor)
                .await
                .err()
                .expect("physical-only mutation still needs its actual current write capability");
            assert_eq!(
                error.code,
                ProjectErrorCode::PermissionDenied,
                "missing {capability}: {error:?}"
            );
            assert_eq!(f.session.state, state);
            assert_eq!(f.session.revision(), revision);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            let runtime = f.session.reference.as_ref().unwrap();
            assert_eq!(runtime.state_root, root);
            assert_eq!(runtime.pending.refs, pending);
            assert_eq!(
                runtime
                    .result_facts
                    .iter()
                    .map(|(id, value)| (*id, serde_json::to_value(value.as_ref()).unwrap()))
                    .collect::<BTreeMap<_, _>>(),
                facts
            );
            f.session.state.catalog.policies.remove(rule).unwrap();
        }
        async fn physical_save(f: &mut Fixture) {
            let before_revision = f.session.revision();
            let before_cursor = f.session.edit_cursor();
            let before_history = f.session.history_state();
            let versions = f.session.state.catalog.revisions.clone();
            let command = request(f, ProjectCommand::SaveAll).command;
            let result = f.session.save_all_in_session(&command, before_cursor).await;
            assert_eq!(
                result.command.status,
                ProjectCommandStatus::Applied,
                "{result:?}"
            );
            assert_ne!(f.session.revision(), before_revision);
            assert_eq!(
                f.session.edit_cursor(),
                before_cursor,
                "physical-only publication is not an author edit"
            );
            assert_eq!(
                f.session.history_state(),
                before_history,
                "physical-only publication must not insert an empty checkpoint"
            );
            assert_eq!(f.session.state.catalog.revisions, versions);
        }
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let a = f.a;
        let b = f.b;
        // Establish a real empty selected/publication inventory, retaining the
        // actual archived pair. The later born owner is the physical-only target.
        accept(
            &mut f,
            ProjectCommand::DeleteEntries {
                targets: vec![asset(a), asset(b)],
            },
        )
        .await;
        let command = request(&f, ProjectCommand::SaveAll).command;
        let cursor = f.session.edit_cursor();
        assert_eq!(
            f.session
                .save_all_in_session(&command, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        let destination = root(&f);
        let birth = accept(
            &mut f,
            ProjectCommand::CreateAsset {
                parent: destination,
                name: "PhysicalOnly.bin".into(),
                kind: AssetKind::Binary,
            },
        )
        .await;
        let born =
            super::super::reference_resources::reference_create_asset_id(birth.command.command_id);
        let command = request(&f, ProjectCommand::SaveAll).command;
        let cursor = f.session.edit_cursor();
        assert_eq!(
            f.session
                .save_all_in_session(&command, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        let immutable_revision = f.session.state.catalog.assets[&born]
            .current_revision
            .unwrap();
        accept(&mut f, ProjectCommand::Undo).await; // Save: logical Saved becomes absent.
        accept(&mut f, ProjectCommand::Undo).await; // Birth: orphan identity, no user trash.
        assert!(f.session.state.catalog.assets.is_empty());
        assert!(f.session.reference.as_ref().unwrap().selections.is_empty());
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .selected_resource_catalog_value
                .assets
                .is_empty()
        );
        assert!(
            f.session
                .saved_publication_state()
                .catalog
                .assets
                .contains_key(&born)
        );
        assert!(f.session.state.catalog.retired_assets.contains_key(&born));
        assert!(
            f.session
                .state
                .catalog
                .revisions
                .contains_key(&immutable_revision)
        );
        assert!(
            !f.session
                .reference
                .as_ref()
                .unwrap()
                .archive_value
                .entries
                .iter()
                .any(|entry| entry.assets.iter().any(|record| record.id == born)),
            "an undone birth is not a public Restore tombstone"
        );
        let owner_scope = db::asset_scope(&f.session.state.catalog, born).unwrap();
        denied_prepare(&mut f, "project.domain.commit", owner_scope.clone()).await;
        denied_prepare(&mut f, "asset.view", owner_scope).await;
        physical_save(&mut f).await;
        assert!(
            f.session
                .saved_publication_state()
                .catalog
                .assets
                .is_empty()
        );
        assert!(
            f.session
                .state
                .catalog
                .revisions
                .contains_key(&immutable_revision)
        );
        // A==Selected settings, Published B: physical metadata is still a write.
        let source = f
            .session
            .query_project_settings_source(
                &f.principal,
                &ProjectSettingsSourceQuery {
                    project: f.session.state.catalog.project_id,
                    expected_revision: f.session.revision(),
                    expected_cursor: f.session.edit_cursor(),
                    source: ProjectSettingsSource::Author,
                },
            )
            .await
            .unwrap();
        let settings_a = source.settings.clone();
        let mut settings_b = settings_a.clone();
        settings_b.description = "physical-only different Published settings".into();
        accept(
            &mut f,
            ProjectCommand::UpdateProjectSettings {
                settings: settings_b.clone(),
                expected_manifest: source.source_token,
            },
        )
        .await;
        let command = request(&f, ProjectCommand::SaveAll).command;
        let cursor = f.session.edit_cursor();
        assert_eq!(
            f.session
                .save_all_in_session(&command, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        accept(&mut f, ProjectCommand::Undo).await;
        accept(&mut f, ProjectCommand::Undo).await;
        let runtime = f.session.reference.as_ref().unwrap();
        assert_eq!(runtime.settings, runtime.selected_settings);
        assert_eq!(runtime.settings_value.as_ref(), &settings_a);
        assert_eq!(runtime.selected_settings_value.as_ref(), &settings_a);
        assert_eq!(
            f.session
                .saved_publication_state()
                .catalog
                .project_metadata
                .as_ref()
                .unwrap()
                .description,
            settings_b.description
        );
        let project_scope = db::project_scope(&f.session.state.catalog).unwrap();
        denied_prepare(&mut f, "project.settings.edit", project_scope).await;
        physical_save(&mut f).await;
        assert_eq!(
            f.session
                .saved_publication_state()
                .catalog
                .project_metadata
                .as_ref()
                .unwrap()
                .description,
            settings_a.description
        );
        f.session.flush_recovery().await.unwrap();
        cold(&f).await;
    });
}

#[path = "reference_multi_owner_tests.rs"]
mod multi_owner_tests;

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "saved_open_preview_tests.rs"]
mod saved_open_preview_tests;
