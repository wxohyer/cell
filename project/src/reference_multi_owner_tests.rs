//! 有界普通多资源创建、选择保存和原身份恢复；复用真实 Core fixture。
use super::*;
use cell_id::SequenceIdGenerator;

async fn save_all(f: &mut Fixture) {
    let command = request(f, ProjectCommand::SaveAll).command;
    let cursor = f.session.edit_cursor();
    let result = f.session.save_all_in_session(&command, cursor).await;
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    f.session.flush_recovery().await.unwrap();
}

async fn create(f: &mut Fixture, name: String) -> AssetId {
    let destination = root(f);
    let created = accept(
        f,
        ProjectCommand::CreateAsset {
            parent: destination,
            name,
            kind: AssetKind::Binary,
        },
    )
    .await;
    super::super::super::reference_resources::reference_create_asset_id(created.command.command_id)
}

fn query(f: &Fixture, kinds: Vec<AssetKind>) -> ProjectEffectiveCapabilitiesQuery {
    ProjectEffectiveCapabilitiesQuery {
        project: f.session.state.catalog.project_id,
        expected_revision: f.session.revision(),
        expected_cursor: f.session.edit_cursor(),
        asset: None,
        create_kinds: kinds,
    }
}

#[test]
fn multi_owner_creation_capacity_copy_restore_selected_save_and_cold() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let mut born = Vec::new();
        for n in 0..5 {
            born.push(create(&mut f, format!("ordinary-{n}.bin")).await);
        }
        assert_eq!(f.session.state.catalog.assets.len(), 7);
        save_all(&mut f).await;
        cold(&f).await;
        // 选存只发布一个已存在 owner，不能把其余 owner 的作者修改一并保存。
        let edited = f.request(born[0], 10).await;
        f.accept(&edited).await;
        let command = request(
            &f,
            ProjectCommand::CommitWorkingCopy {
                asset: born[0],
                message: "one owner among seven".into(),
            },
        )
        .command;
        let cursor = f.session.edit_cursor();
        assert_eq!(
            f.session
                .save_all_in_session(&command, cursor)
                .await
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        f.session.flush_recovery().await.unwrap();
        cold(&f).await;
        let dead: Vec<_> = born[..3].iter().copied().map(asset).collect();
        accept(
            &mut f,
            ProjectCommand::DeleteEntries {
                targets: dead.clone(),
            },
        )
        .await;
        assert_eq!(f.session.state.catalog.assets.len(), 4);
        accept(&mut f, ProjectCommand::RestoreEntries { targets: dead }).await;
        assert_eq!(f.session.state.catalog.assets.len(), 7);
        for id in &born[..3] {
            assert!(f.session.state.catalog.assets.contains_key(id));
        }
        let destination = root(&f);
        accept(
            &mut f,
            ProjectCommand::DuplicateAssets {
                assets: born[..3].to_vec(),
                destination,
            },
        )
        .await;
        assert_eq!(f.session.state.catalog.assets.len(), 10);
        for n in 10..refs::MAX_ACTIVE_AUTHORS {
            create(&mut f, format!("capacity-{n}.bin")).await;
        }
        assert_eq!(
            f.session.state.catalog.assets.len(),
            refs::MAX_ACTIVE_AUTHORS
        );
        save_all(&mut f).await;
        cold(&f).await;
        let before = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let destination = root(&f);
        let overflow = request(
            &f,
            ProjectCommand::CreateAsset {
                parent: destination.clone(),
                name: "overflow.bin".into(),
                kind: AssetKind::Binary,
            },
        );
        let result = f.session.accept_in_session(&overflow).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::Rejected,
            "{result:?}"
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        let overflow = request(
            &f,
            ProjectCommand::DuplicateAssets {
                assets: vec![born[0]],
                destination,
            },
        );
        assert_eq!(
            f.session.accept_in_session(&overflow).await.status,
            ProjectSessionEditStatus::Rejected
        );
        assert_eq!(f.session.state, before);
        let capability = f
            .session
            .query_effective_capabilities(&f.principal, &query(&f, vec![AssetKind::Binary]))
            .unwrap();
        assert_eq!(
            capability.asset_creation[0].reason.as_deref(),
            Some("owner_limit")
        );
        assert!(capability.asset_creation[0].implemented);
        assert!(!capability.asset_creation[0].supported);
        f.session.flush_recovery().await.unwrap();
        cold(&f).await;
    });
}

#[test]
fn multi_owner_full_replacement_32_selection_edges_remain_single_leaf_in_both_directions() {
    pollster::block_on(async {
        for reverse_keys in [false, true] {
            let mut f = Fixture::new().await;
            f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
            let original = vec![asset(f.a), asset(f.b)];
            accept(&mut f, ProjectCommand::DeleteEntries { targets: original }).await;
            // 固定 CID 的 hash 排序，确保所有新增 key 都先于所有删除 key；旧的混合顺序
            // 在 Undo/Redo 中会短暂形成第 17 项并留下分支，不能靠随机 UUID 碰巧避开。
            let mut ids = SequenceIdGenerator::new(0x716a0000);
            let mut candidates = (0..128)
                .map(|_| {
                    let cid = ids.generate();
                    let owner =
                        super::super::super::reference_resources::reference_create_asset_id(cid);
                    (owner, cid)
                })
                .collect::<Vec<_>>();
            candidates.sort_by_key(|(owner, _)| *owner);
            let low = candidates[..refs::MAX_ACTIVE_AUTHORS].to_vec();
            let high = candidates[candidates.len() - refs::MAX_ACTIVE_AUTHORS..].to_vec();
            assert!(low.last().unwrap().0 < high[0].0);
            let (new, old) = if reverse_keys {
                (high, low)
            } else {
                (low, high)
            };
            async fn fixed_create(
                f: &mut Fixture,
                values: &[(AssetId, ProjectCommandId)],
                prefix: &str,
            ) {
                for (n, &(owner, cid)) in values.iter().enumerate() {
                    let mut action = request(
                        f,
                        ProjectCommand::CreateAsset {
                            parent: root(f),
                            name: format!("{prefix}-{n}.bin"),
                            kind: AssetKind::Binary,
                        },
                    );
                    action.command.command_id = cid;
                    f.accept(&action).await;
                    assert!(f.session.state.catalog.assets.contains_key(&owner));
                }
            }
            fixed_create(&mut f, &old, "old").await;
            save_all(&mut f).await;
            let old_saved = f
                .session
                .reference
                .as_ref()
                .unwrap()
                .selections
                .keys()
                .copied()
                .collect::<Vec<_>>();
            accept(
                &mut f,
                ProjectCommand::DeleteEntries {
                    targets: old.iter().map(|(id, _)| asset(*id)).collect(),
                },
            )
            .await;
            fixed_create(&mut f, &new, "new").await;
            save_all(&mut f).await;
            let new_saved = f
                .session
                .reference
                .as_ref()
                .unwrap()
                .selections
                .keys()
                .copied()
                .collect::<Vec<_>>();
            assert_ne!(new_saved, old_saved);
            let (entries, _) = f.session.history.entries_for_backup();
            let refs::Effect::SavedSelection { owners, .. } =
                &entries.last().unwrap().reference_entry().unwrap().effect
            else {
                panic!("real sparse selection checkpoint required");
            };
            assert_eq!(owners.len(), refs::MAX_OWNER_SET_DIFFERENCES);
            cold(&f).await;
            accept(&mut f, ProjectCommand::Undo).await;
            assert_eq!(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .selections
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                old_saved
            );
            f.session.flush_recovery().await.unwrap();
            cold(&f).await;
            accept(&mut f, ProjectCommand::Redo).await;
            assert_eq!(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .selections
                    .keys()
                    .copied()
                    .collect::<Vec<_>>(),
                new_saved
            );
            // 强制下一次真正 Save 读取完整 owner witness，而不只验证无变化快路。
            let edit = f.request(new[0].0, 12).await;
            f.accept(&edit).await;
            save_all(&mut f).await;
            cold(&f).await;
        }
    });
}

#[test]
fn multi_owner_per_kind_capabilities_are_bounded_readonly_and_source_checked() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let before = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let input = query(
            &f,
            vec![
                AssetKind::Binary,
                AssetKind::Custom("qa.missing".into()),
                AssetKind::Binary,
            ],
        );
        let capabilities = f
            .session
            .query_effective_capabilities(&f.principal, &input)
            .unwrap();
        assert_eq!(capabilities.asset_creation.len(), 2);
        assert!(capabilities.asset_creation[0].supported);
        assert!(!capabilities.asset_creation[1].implemented);
        assert_eq!(
            capabilities.asset_creation[1].reason.as_deref(),
            Some("no_domain")
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        f.session.access_mode = ProjectAccessMode::ReadOnly;
        let readonly = f
            .session
            .query_effective_capabilities(&f.principal, &input)
            .unwrap();
        assert!(readonly.asset_creation[0].implemented);
        assert!(!readonly.asset_creation[0].supported);
        assert_eq!(
            readonly.asset_creation[0].reason.as_deref(),
            Some("read_only")
        );
        f.session.access_mode = ProjectAccessMode::Writable;
        let mut stale = input.clone();
        stale.expected_cursor.seq += 1;
        assert_eq!(
            f.session
                .query_effective_capabilities(&f.principal, &stale)
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        for kind in [
            AssetKind::Custom(String::new()),
            AssetKind::Custom("x".repeat(129)),
            AssetKind::Custom("x\0y".into()),
        ] {
            assert_eq!(
                f.session
                    .query_effective_capabilities(&f.principal, &query(&f, vec![kind]))
                    .unwrap_err()
                    .code,
                ProjectErrorCode::InvalidRequest
            );
        }
        assert_eq!(
            f.session
                .query_effective_capabilities(&f.principal, &query(&f, vec![AssetKind::Binary; 17]))
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
        let deny = SystemIdGenerator.generate();
        let project_scope = db::project_scope(&f.session.state.catalog).unwrap();
        f.session
            .state
            .catalog
            .policies
            .insert(cell_permission::PolicyRule::new(
                deny,
                SubjectSelector::Principal(f.principal.principal()),
                "project.resource.create".parse().unwrap(),
                project_scope,
                Effect::Deny,
            ))
            .unwrap();
        let denied = f
            .session
            .query_effective_capabilities(&f.principal, &input)
            .unwrap();
        assert!(denied.asset_creation[0].implemented);
        assert!(!denied.asset_creation[0].authorized);
        assert_eq!(
            denied.asset_creation[0].reason.as_deref(),
            Some("permission_denied")
        );
        f.session.state.catalog.policies.remove(deny).unwrap();
        f.session.domain_adapters = vec![Arc::new(Adapter)];
        let no_factory_contract = f
            .session
            .query_effective_capabilities(&f.principal, &input)
            .unwrap();
        assert_eq!(
            no_factory_contract.asset_creation[0].reason.as_deref(),
            Some("no_creation_factory")
        );
        assert!(!no_factory_contract.asset_creation[0].implemented);
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        f.session.domain_adapters.push(Arc::new(DummyScalarFactory));
        let ambiguous = f
            .session
            .query_effective_capabilities(&f.principal, &query(&f, vec![AssetKind::Binary]))
            .unwrap();
        assert_eq!(
            ambiguous.asset_creation[0].reason.as_deref(),
            Some("ambiguous_domain")
        );
        assert!(!ambiguous.asset_creation[0].implemented);
        let legacy = query(&f, vec![]);
        assert!(
            serde_json::to_value(&legacy)
                .unwrap()
                .get("create_kinds")
                .is_none()
        );
        f.session.domain_adapters.pop();
        create(&mut f, "third-for-original-job.bin".into()).await;
        let command = request(
            &f,
            ProjectCommand::CreateAsset {
                parent: root(&f),
                name: "review-twice.bin".into(),
                kind: AssetKind::Binary,
            },
        );
        let cursor = f.session.edit_cursor();
        let first = f.session.capture_reference_resource_task(&command).unwrap();
        let allowance = first.preparation_allowance_for_test();
        let second = f.session.capture_reference_resource_task(&command).unwrap();
        assert_eq!(first.preparation_allowance_for_test(), allowance);
        assert_eq!(second.preparation_allowance_for_test(), allowance);
        assert!(allowance.0.visits <= 4352);
        assert_eq!(f.session.edit_cursor(), cursor);
    });
}

#[test]
fn multi_owner_qualified_prepared_noop_observation_is_local_evidence_not_empty_diff() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        let copy = f.author(f.a).await;
        let value = Body::checked(copy.bytes.materialize(MAX as usize).unwrap())
            .unwrap()
            .value;
        let request = f.request(f.a, value).await;
        let plan = f.session.prepare_session_edit(&request).await.unwrap();
        assert!(plan.preview().changes.is_empty());
        assert!(plan.is_verified_domain_noop());
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let result = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(result.from, result.to);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        let request = f.request(f.a, value + 1).await;
        let plan = f.session.prepare_session_edit(&request).await.unwrap();
        assert!(!plan.is_verified_domain_noop());
        assert!(!plan.preview().changes.is_empty());
        assert_eq!(f.session.edit_cursor(), cursor);
    });
}

#[test]
fn multi_owner_complete_witness_rejects_path_value_false_absence_and_owner_forgery() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session.domain_adapters = vec![Arc::new(DummyScalarFactory)];
        create(&mut f, "witness-third.bin".into()).await;
        f.session.flush_recovery().await.unwrap();
        let (entries, _) = f.session.history.entries_for_backup();
        let refs::Effect::ResourceTopology { source, .. } =
            &entries.last().unwrap().reference_entry().unwrap().effect
        else {
            panic!("actual resource source");
        };
        let source = source.clone();
        let runtime = f.session.reference.as_ref().unwrap();
        let project = runtime.project;
        for mode in 0..6 {
            let mut bad = source.clone();
            match mode {
                0 => {
                    bad.author[0].path.clear();
                }
                1 => {
                    let root = bad.author[0].path[0].clone();
                    bad.author[0].path.push(root);
                }
                2 => {
                    bad.author[0].value = bad.author[1].value.clone();
                }
                3 => {
                    bad.author.pop();
                }
                4 => {
                    bad.author.swap(0, 1);
                }
                _ => {
                    bad.author[0].path[0].length += 1;
                }
            }
            assert!(
                refs::verify_resource_source(
                    &f.session.storage,
                    &runtime.pending,
                    project,
                    &bad,
                    &mut refs::Budget::cold()
                )
                .await
                .is_err(),
                "mode={mode}"
            );
        }
        let mut objects = runtime.pending.clone();
        let mut budget = refs::Budget::cold();
        let mut wrong = runtime.owners[&f.a].clone();
        wrong.owner = f.b;
        let wrong_ref = objects
            .put(project, refs::Role::AuthorOwner, &wrong, &mut budget)
            .unwrap();
        let mut node: refs::IndexNode = refs::read_mixed(
            &f.session.storage,
            &objects,
            source.header.author.tree.as_ref().unwrap(),
            project,
            refs::Role::IndexNode,
            &mut budget,
        )
        .await
        .unwrap();
        let refs::IndexNode::Leaf { entries } = &mut node else {
            panic!("bounded owner leaf");
        };
        let key = f.a.to_string();
        entries.iter_mut().find(|(name, _)| name == &key).unwrap().1 = wrong_ref.clone();
        let root = objects
            .put(project, refs::Role::IndexNode, &node, &mut budget)
            .unwrap();
        let mut forged = source.clone();
        forged.header.author.tree = Some(root.clone());
        forged.source = objects
            .put(project, refs::Role::StateRoot, &forged.header, &mut budget)
            .unwrap();
        for proof in &mut forged.author {
            proof.path = vec![root.clone()];
            if proof.key == key {
                proof.value = wrong_ref.clone();
            }
        }
        assert!(
            refs::verify_resource_source(
                &f.session.storage,
                &objects,
                project,
                &forged,
                &mut budget
            )
            .await
            .is_err(),
            "actual leaf bindings still require actual owning identity"
        );
    });
}
