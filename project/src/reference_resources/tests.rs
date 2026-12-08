//! 参考资源元数据投影、记录子集预算与端点移动单元测试。

use super::*;

#[cfg(test)]
mod metadata_projection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn raw_candidate_record_subset_matches_old_bytes_and_keeps_revision_and_identity_fallbacks() {
        fn old(
            source: &ResourceCatalog,
            candidate: &ProjectResourceState,
            b: &mut refs::Budget,
        ) -> Result<Arc<ResourceCatalog>, ProjectCommandError> {
            super::super::super::reference_settings::reserve_catalog_copy(source, 1, b)?;
            super::super::super::reference_settings::reserve_decoded_catalog_native(
                &candidate.catalog,
                b,
            )?;
            let mut known = source.clone();
            for (&id, record) in candidate
                .catalog
                .assets
                .iter()
                .chain(candidate.catalog.retired_assets.iter())
            {
                if let Some(before) = known
                    .assets
                    .get(&id)
                    .or_else(|| known.retired_assets.get(&id))
                {
                    refs::require(
                        before.id == record.id
                            && before.kind == record.kind
                            && before.created_at == record.created_at,
                        "frozen resource identity changed",
                    )?;
                } else {
                    let mut record = record.clone();
                    record.current_revision = None;
                    known.retired_assets.insert(id, record);
                }
            }
            for (&id, record) in &candidate.catalog.revisions {
                if known
                    .revisions
                    .get(&id)
                    .is_some_and(|before| before != record)
                {
                    return Err(refs::invalid("immutable resource library record changed"));
                }
                known.revisions.entry(id).or_insert_with(|| record.clone());
            }
            known.updated_at = known.updated_at.max(candidate.catalog.updated_at);
            project_owned_resource_metadata(known, &candidate.catalog, b)
        }
        let mut ids = SequenceIdGenerator::new(0x716de000);
        let mut source = ResourceCatalog::new(ids.generate(), "raw merge actual copies");
        let owner = ids.generate();
        let record = db::AssetRecord {
            id: owner,
            kind: db::AssetKind::Custom("自定义".repeat(14)),
            path: db::AssetPath::new("source.bin").unwrap(),
            display_name: "source".into(),
            tags: Default::default(),
            current_revision: None,
            created_at: source.created_at,
            updated_at: source.updated_at,
        };
        source.assets.insert(owner, record.clone());
        for n in 0..100 {
            let id = ids.generate();
            source.revisions.insert(
                id,
                db::AssetRevision {
                    id,
                    asset_id: owner,
                    parent: None,
                    author: ids.generate(),
                    created_at: source.created_at,
                    message: format!("version-{n}-{}", "immutable".repeat(64)),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: db::BlobId::for_bytes(b"exact"),
                        len: 5,
                    }],
                },
            );
        }
        let original = source.clone();
        let mut normal = ProjectResourceState::new(source.clone(), Default::default()).unwrap();
        let new_id = ids.generate();
        let mut new_record = record.clone();
        new_record.id = new_id;
        new_record.path = db::AssetPath::new(format!("{}.bin", "x".repeat(1000))).unwrap();
        new_record.display_name = "长名称\"\n".repeat(64);
        new_record.tags = (0..64)
            .map(|i| format!("tag-{i}-{}", "长标签".repeat(64)))
            .collect();
        normal.catalog.assets.insert(new_id, new_record);
        let mut old_budget = refs::Budget::cold();
        let expected = old(&source, &normal, &mut old_budget).unwrap();
        let mut new_budget = refs::Budget::cold();
        let result = raw_resource_candidate(&source, &normal, &mut new_budget).unwrap();
        assert_eq!(
            serde_json::to_vec(expected.as_ref()).unwrap(),
            serde_json::to_vec(result.as_ref()).unwrap()
        );
        assert!(
            new_budget.remaining_allowance().resident > old_budget.remaining_allowance().resident
        );
        // 新版本仍走原完整保守费用，不能把Copy的16384精确版本闭包误缩到16。
        let mut with_revision = normal.clone();
        let revision = ids.generate();
        with_revision.catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: new_id,
                parent: None,
                author: ids.generate(),
                created_at: source.created_at,
                message: "new exact revision".repeat(128),
                blobs: vec![db::BlobReference {
                    role: "content".repeat(64),
                    blob: db::BlobId::for_bytes(b"new"),
                    len: 3,
                }],
            },
        );
        // WAL历史端点可带超过16个新增known退役身份；同样保原fallback而非新拒绝。
        let mut many_known = normal.clone();
        for n in 0..17 {
            let id = ids.generate();
            let mut retired = record.clone();
            retired.id = id;
            retired.path = db::AssetPath::new(format!("retired-{n}.bin")).unwrap();
            many_known.catalog.retired_assets.insert(id, retired);
        }
        for candidate in [with_revision, many_known] {
            let mut old_budget = refs::Budget::cold();
            let expected = old(&source, &candidate, &mut old_budget).unwrap();
            let mut new_budget = refs::Budget::cold();
            let result = raw_resource_candidate(&source, &candidate, &mut new_budget).unwrap();
            assert_eq!(
                serde_json::to_vec(expected.as_ref()).unwrap(),
                serde_json::to_vec(result.as_ref()).unwrap()
            );
            assert_eq!(
                old_budget.remaining_allowance(),
                new_budget.remaining_allowance()
            );
        }
        let mut forged_identity = normal.clone();
        forged_identity.catalog.assets.get_mut(&owner).unwrap().kind = db::AssetKind::Binary;
        let mut forged_revision = normal.clone();
        forged_revision
            .catalog
            .revisions
            .values_mut()
            .next()
            .unwrap()
            .message
            .push_str(" forged");
        let mut forged_duplicate = normal.clone();
        let mut duplicate = forged_duplicate.catalog.assets[&new_id].clone();
        duplicate.kind = db::AssetKind::Binary;
        forged_duplicate
            .catalog
            .retired_assets
            .insert(new_id, duplicate);
        for candidate in [forged_identity, forged_revision, forged_duplicate] {
            let old_error = old(&source, &candidate, &mut refs::Budget::cold()).unwrap_err();
            let new_error =
                raw_resource_candidate(&source, &candidate, &mut refs::Budget::cold()).unwrap_err();
            assert_eq!(old_error.code, new_error.code);
            assert_eq!(old_error.message, new_error.message);
        }
        let mut total = refs::Budget::cold();
        let mut exhausted = total.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(raw_resource_candidate(&source, &normal, &mut exhausted).is_err());
        assert_eq!(source, original);
    }

    #[test]
    fn resource_projection_token_borrows_exact_rows_and_keeps_full_input_budget() {
        let mut ids = SequenceIdGenerator::new(0x716dd000);
        let mut source = ResourceCatalog::new(ids.generate(), "borrowed token");
        for n in 0..refs::MAX_ACTIVE_AUTHORS {
            let id = ids.generate();
            source.assets.insert(
                id,
                db::AssetRecord {
                    id,
                    kind: db::AssetKind::Custom("扩展".repeat(21)),
                    path: db::AssetPath::new(format!("{}-{n}.bin", "p".repeat(990))).unwrap(),
                    display_name: "带引号\"与换行\n的名称".repeat(64),
                    tags: (0..64)
                        .map(|i| format!("tag-{i}-{}", "长字段".repeat(16)))
                        .collect(),
                    current_revision: None,
                    created_at: source.created_at,
                    updated_at: source.updated_at,
                },
            );
        }
        let before = source.clone();
        let values: Vec<_> = source
            .assets
            .values()
            .map(|a| {
                (
                    &a.id,
                    &a.kind,
                    &a.path,
                    &a.display_name,
                    &a.tags,
                    &a.created_at,
                )
            })
            .collect();
        let exact_bytes = serde_json::to_vec(&values).unwrap();
        let expected = db::BlobId::for_bytes(&exact_bytes);
        let mut base_budget = refs::Budget::cold();
        assert_eq!(
            resource_projection_token(&source, &mut base_budget).unwrap(),
            expected
        );
        let owner = *source.assets.keys().next().unwrap();
        let mut with_library = source.clone();
        for n in 0..100 {
            let id = ids.generate();
            with_library.revisions.insert(
                id,
                db::AssetRevision {
                    id,
                    asset_id: owner,
                    parent: None,
                    author: ids.generate(),
                    created_at: source.created_at,
                    message: format!("immutable-{n}-{}", "不参与业务投影".repeat(64)),
                    blobs: vec![db::BlobReference {
                        role: "content".into(),
                        blob: db::BlobId::for_bytes(b"exact"),
                        len: 5,
                    }],
                },
            );
        }
        let mut library_budget = refs::Budget::cold();
        assert_eq!(
            resource_projection_token(&with_library, &mut library_budget).unwrap(),
            expected
        );
        // 版本库只影响保留的完整输入编码，不影响固定16槽借用Vec的驻留占用。
        assert_eq!(
            base_budget.remaining_allowance().resident,
            library_budget.remaining_allowance().resident
        );
        assert!(
            library_budget.remaining_allowance().stage < base_budget.remaining_allowance().stage
        );
        assert!(library_budget.remaining_allowance().work < base_budget.remaining_allowance().work);
        assert_eq!(source, before);
        let mut total = refs::Budget::cold();
        let limits = total.remaining_allowance();
        let mut no_resident = total
            .take_allowance(
                limits.visits,
                limits.logical_io,
                limits.work,
                limits.stage,
                0,
            )
            .unwrap();
        assert!(resource_projection_token(&source, &mut no_resident).is_err());
        assert_eq!(source, before);
        // 即使投影只借用active，也不能跳过完整输入审计的工作额度。
        let mut total = refs::Budget::cold();
        let limits = total.remaining_allowance();
        let mut no_input_work = total
            .take_allowance(
                limits.visits,
                limits.logical_io,
                0,
                limits.stage,
                limits.resident,
            )
            .unwrap();
        assert!(resource_projection_token(&with_library, &mut no_input_work).is_err());
        let id = ids.generate();
        let mut extra = source.assets[&owner].clone();
        extra.id = id;
        extra.path = db::AssetPath::new("seventeenth.bin").unwrap();
        with_library.assets.insert(id, extra);
        let original = with_library.clone();
        let mut rejected_budget = refs::Budget::cold();
        let before_budget = rejected_budget.remaining_allowance();
        assert!(resource_projection_token(&with_library, &mut rejected_budget).is_err());
        assert_eq!(rejected_budget.remaining_allowance(), before_budget);
        assert_eq!(with_library, original);
    }

    #[test]
    fn owned_resource_projection_preserves_exact_business_and_static_library_contract() {
        let mut ids = SequenceIdGenerator::new(0x716bb000);
        let project = ids.generate();
        let mut source = ResourceCatalog::new(project, "owned metadata");
        let [a, b, c] = [ids.generate(), ids.generate(), ids.generate()];
        for (n, id) in [a, b, c].into_iter().enumerate() {
            let record = db::AssetRecord {
                id,
                kind: db::AssetKind::Binary,
                path: db::AssetPath::new(format!("asset-{n}.bin")).unwrap(),
                display_name: format!("name-{id}"),
                tags: ["original".into()].into(),
                current_revision: None,
                created_at: source.created_at,
                updated_at: source.updated_at,
            };
            if id == b {
                source.retired_assets.insert(id, record);
            } else {
                source.assets.insert(id, record);
            }
        }
        let revision = ids.generate();
        source.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: a,
                parent: None,
                author: ids.generate(),
                created_at: source.created_at,
                message: "immutable source version".into(),
                blobs: vec![db::BlobReference {
                    role: "document".into(),
                    blob: db::BlobId::for_bytes(b"source"),
                    len: 6,
                }],
            },
        );
        source.assets.get_mut(&a).unwrap().current_revision = Some(revision);
        let before = source.clone();
        let mut selected = source.clone();
        selected.assets.remove(&c);
        selected.assets.insert(b, source.retired_assets[&b].clone());
        selected.retired_assets.clear();
        selected.assets.get_mut(&a).unwrap().path = db::AssetPath::new("Renamed/A.bin").unwrap();
        selected.assets.get_mut(&a).unwrap().display_name = "renamed".into();
        selected.assets.get_mut(&a).unwrap().tags = ["selected".into()].into();
        selected.assets.get_mut(&a).unwrap().updated_at += chrono::Duration::days(1);
        selected.assets.get_mut(&a).unwrap().current_revision = None;
        let mut expected = source.clone();
        expected.assets = selected.assets.clone();
        expected.assets.get_mut(&a).unwrap().updated_at = source.assets[&a].updated_at;
        expected.assets.get_mut(&a).unwrap().current_revision = Some(revision);
        expected.retired_assets = BTreeMap::from([(c, source.assets[&c].clone())]);
        let mut borrowed_budget = refs::Budget::cold();
        let borrowed = project_resource_metadata(&source, &selected, &mut borrowed_budget).unwrap();
        let mut owned_budget = refs::Budget::cold();
        let owned =
            project_owned_resource_metadata(source.clone(), &selected, &mut owned_budget).unwrap();
        assert_eq!(source, before);
        assert_eq!(
            serde_json::to_vec(owned.as_ref()).unwrap(),
            serde_json::to_vec(&expected).unwrap()
        );
        assert_eq!(
            serde_json::to_vec(owned.as_ref()).unwrap(),
            serde_json::to_vec(borrowed.as_ref()).unwrap()
        );
        assert!(
            owned_budget.remaining_allowance().resident
                > borrowed_budget.remaining_allowance().resident
        );
        let mut large_selected = selected.clone();
        for n in 0..100 {
            let id = ids.generate();
            let mut record = source.revisions[&revision].clone();
            record.id = id;
            record.parent = Some(revision);
            record.message = format!("unselected version {n}");
            large_selected.revisions.insert(id, record);
        }
        db::validate_catalog(&large_selected).unwrap();
        let mut large_budget = refs::Budget::cold();
        let actual =
            project_owned_resource_metadata(source.clone(), &large_selected, &mut large_budget)
                .unwrap();
        assert_eq!(actual.as_ref(), owned.as_ref());
        assert_eq!(
            large_budget.remaining_allowance(),
            owned_budget.remaining_allowance(),
            "uncloned selected version library must not be billed as an actual catalog clone"
        );
        let mut forged = selected.clone();
        forged.assets.get_mut(&a).unwrap().kind = db::AssetKind::Scene;
        assert!(
            project_owned_resource_metadata(source.clone(), &forged, &mut refs::Budget::cold())
                .is_err()
        );
        forged = selected.clone();
        forged.assets.get_mut(&a).unwrap().created_at += chrono::Duration::seconds(1);
        assert!(
            project_owned_resource_metadata(source.clone(), &forged, &mut refs::Budget::cold())
                .is_err()
        );
        forged = selected.clone();
        forged.project_id = ids.generate();
        assert!(
            project_owned_resource_metadata(source, &forged, &mut refs::Budget::cold()).is_err()
        );
    }
}

#[cfg(test)]
mod record_subset_budget_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn affected_record_subset_pays_long_paths_custom_names_and_tags_before_clone() {
        let mut ids = SequenceIdGenerator::new(0x716cb000);
        let now = chrono::Utc::now();
        let record = db::AssetRecord {
            id: ids.generate(),
            kind: db::AssetKind::Custom("x".repeat(128)),
            path: db::AssetPath::new(format!("{}.bin", "p".repeat(1000))).unwrap(),
            display_name: "n".repeat(255),
            tags: (0..64)
                .map(|n| format!("tag-{n}-{}", "中".repeat(100)))
                .collect(),
            current_revision: None,
            created_at: now,
            updated_at: now,
        };
        let mut b = refs::Budget::hot();
        let before = b.remaining_allowance();
        reserve_asset_record_payload_copies(std::iter::once(&record), 4, &mut b).unwrap();
        let strings = record.path.as_str().len()
            + record.display_name.len()
            + 128
            + record
                .tags
                .iter()
                .map(|s| s.len() + std::mem::size_of::<String>())
                .sum::<usize>();
        let floor = 4 * (std::mem::size_of::<db::AssetRecord>() + strings) as u64;
        assert!(before.resident - b.remaining_allowance().resident >= floor);
        let mut original = refs::Budget::hot();
        let mut tiny = original
            .take_allowance(0, 0, 1 << 22, 1 << 22, 128)
            .unwrap();
        let error = reserve_asset_record_payload_copies(std::iter::once(&record), 4, &mut tiny)
            .unwrap_err();
        assert_eq!(error.code, ProjectErrorCode::BudgetExceeded);
        let detail = error
            .message
            .strip_prefix("decoded resident; requested=")
            .expect("payload prepayment must retain its original resident error prefix");
        let (requested, detail) = detail.split_once("; remaining=").unwrap();
        let (remaining, caller) = detail.split_once("; caller=").unwrap();
        let requested = requested.parse::<u64>().unwrap();
        let remaining = remaining.parse::<u64>().unwrap();
        assert!(requested >= floor && requested > remaining);
        let slots = (refs::MAX_ACTIVE_AUTHORS * std::mem::size_of::<&db::AssetRecord>()) as u64;
        assert_eq!(remaining, 128 - slots);
        assert_eq!(remaining, tiny.remaining_allowance().resident);
        let (file_and_line, column) = caller.rsplit_once(':').unwrap();
        let (file, line) = file_and_line.rsplit_once(':').unwrap();
        assert!(!file.is_empty());
        assert!(line.parse::<u32>().unwrap() > 0);
        assert!(column.parse::<u32>().unwrap() > 0);
        assert!(
            reserve_asset_record_payload_copies(
                std::iter::repeat_n(&record, 17),
                4,
                &mut refs::Budget::hot()
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod endpoint_move_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    #[test]
    fn owned_rebuilt_candidate_matches_recomputed_finalizer_and_preserves_before() {
        use db::ReversibleOperation;
        let mut ids = SequenceIdGenerator::new(0x716dc000);
        let mut source = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "owned cold candidate"),
            Default::default(),
        )
        .unwrap();
        let owner = ids.generate();
        source.catalog.assets.insert(
            owner,
            db::AssetRecord {
                id: owner,
                kind: db::AssetKind::Custom("custom \" 资源".repeat(8)),
                path: db::AssetPath::new("Before/item.bin").unwrap(),
                display_name: "原名".repeat(64),
                tags: ["标签".repeat(64)].into(),
                current_revision: None,
                created_at: source.catalog.created_at,
                updated_at: source.catalog.updated_at,
            },
        );
        source.folders.insert(db::AssetPath::new("Before").unwrap());
        source.working_copies.insert(
            owner,
            crate::ProjectWorkingCopy {
                domain: "qa.owned-candidate".into(),
                revision: 1,
                bytes: b"source body".to_vec().into(),
                dirty: true,
            },
        );
        let before = source.clone();
        let mut candidate = source.clone();
        candidate
            .folders
            .insert(db::AssetPath::new("After").unwrap());
        let record = candidate.catalog.assets.get_mut(&owner).unwrap();
        record.path = db::AssetPath::new("After/item.bin").unwrap();
        record.display_name = "新名".repeat(64);
        record.tags.insert("new-tag".into());
        let copy = candidate.working_copies.get_mut(&owner).unwrap();
        copy.revision = 2;
        copy.bytes = b"canonical target body".to_vec().into();
        let proposal = ProjectChangeSet::from_states(
            ids.generate(),
            "owned candidate equality",
            None,
            &source,
            &candidate,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        );
        let before_owners = BTreeMap::from([(
            owner,
            refs::AuthorOwner {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                owner,
                image: ids.generate(),
                revision: 1,
            },
        )]);
        let after_owners = BTreeMap::from([(
            owner,
            refs::AuthorOwner {
                pinned_content: Vec::new(),
                auxiliary: Vec::new(),
                owner,
                image: ids.generate(),
                revision: 2,
            },
        )]);
        let saved = BTreeMap::new();
        let mut old_budget = refs::Budget::cold();
        let mut old = finalize_reference_resource_change(
            &source,
            proposal.clone(),
            &before_owners,
            &after_owners,
            &saved,
            &mut old_budget,
        )
        .unwrap();
        let mut new_budget = refs::Budget::cold();
        let mut moved = rebuild_and_finalize_owned_candidate(
            &source,
            proposal.clone(),
            candidate.clone(),
            &before_owners,
            &after_owners,
            &saved,
            &mut new_budget,
        )
        .unwrap();
        // 固定 encode/scan 仍发生一次，只比较 copies3/2 与2/1的实际预留差，
        // 不能把一整个 reserve(copy1) 调用（包含固定扫描费）误当作被省掉的费用。
        let mut two_copy_shape = refs::Budget::cold();
        super::super::super::reference_folders::reserve_state(&source, 3, &mut two_copy_shape).unwrap();
        super::super::super::reference_settings::reserve_catalog_copy(
            &source.catalog,
            2,
            &mut two_copy_shape,
        )
        .unwrap();
        let mut one_copy_shape = refs::Budget::cold();
        super::super::super::reference_folders::reserve_state(&source, 2, &mut one_copy_shape).unwrap();
        super::super::super::reference_settings::reserve_catalog_copy(
            &source.catalog,
            1,
            &mut one_copy_shape,
        )
        .unwrap();
        let two = two_copy_shape.remaining_allowance();
        let one = one_copy_shape.remaining_allowance();
        let old_left = old_budget.remaining_allowance();
        let new_left = new_budget.remaining_allowance();
        assert_eq!(new_left.visits, old_left.visits + one.visits - two.visits);
        assert_eq!(
            new_left.logical_io,
            old_left.logical_io + one.logical_io - two.logical_io
        );
        assert_eq!(new_left.work, old_left.work + one.work - two.work);
        assert_eq!(new_left.stage, old_left.stage + one.stage - two.stage);
        assert_eq!(
            new_left.resident,
            old_left.resident + one.resident - two.resident
        );
        assert_eq!(old.operations(), moved.operations());
        assert_eq!(old.forward_changes(), moved.forward_changes());
        assert_eq!(old.reverse_changes(), moved.reverse_changes());
        assert_eq!(
            old.authorization_requirements(false),
            moved.authorization_requirements(false)
        );
        assert_eq!(
            old.authorization_requirements(true),
            moved.authorization_requirements(true)
        );
        assert_eq!(old.estimated_bytes(), moved.estimated_bytes());
        assert_eq!(
            serde_json::to_vec(old.operations()).unwrap(),
            serde_json::to_vec(moved.operations()).unwrap()
        );
        let mut old_state = source.clone();
        old.apply(&mut old_state).unwrap();
        let mut moved_state = source.clone();
        moved.apply(&mut moved_state).unwrap();
        assert_eq!(old_state, candidate);
        assert_eq!(moved_state, candidate);
        assert_eq!(source, before);
        let mut original = refs::Budget::cold();
        let mut exhausted = original.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(
            rebuild_and_finalize_owned_candidate(
                &source,
                proposal,
                candidate,
                &before_owners,
                &after_owners,
                &saved,
                &mut exhausted,
            )
            .is_err()
        );
        assert_eq!(source, before);
    }

    #[test]
    fn owned_after_endpoint_keeps_all_metadata_and_does_not_mutate_before() {
        let mut ids = SequenceIdGenerator::new(0x716db000);
        let mut state = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "endpoint move"),
            Default::default(),
        )
        .unwrap();
        let owner = ids.generate();
        let copy = crate::ProjectWorkingCopy {
            domain: "qa.endpoint".into(),
            revision: 7,
            bytes: b"preserved body".to_vec().into(),
            dirty: true,
        };
        state
            .folders
            .insert(db::AssetPath::new("Extra/Child").unwrap());
        state.entrypoints.insert("qa-role".into(), owner);
        state.working_copies.insert(owner, copy.clone());
        state.tombstones.push(crate::ProjectResourceTombstone {
            target: crate::ProjectEntryRef::Folder {
                path: db::AssetPath::new("Trash").unwrap(),
            },
            folders: vec![db::AssetPath::new("Trash").unwrap()],
            assets: vec![owner],
            dependencies: Vec::new(),
            entrypoints: BTreeMap::from([("retained-role".into(), owner)]),
            working_copies: BTreeMap::from([(owner, copy)]),
        });
        let before = state.clone();
        let borrowed = crate::ProjectResourceTopologyState {
            catalog: state.catalog.clone(),
            folders: state.folders.clone(),
            tombstones: state.tombstones.clone(),
            entrypoints: state.entrypoints.clone(),
        };
        let owned = into_resource_topology_endpoint(state.clone());
        assert_eq!(
            serde_json::to_vec(&owned).unwrap(),
            serde_json::to_vec(&borrowed).unwrap()
        );
        assert_eq!(state, before);
        let empty = ProjectResourceState::new(
            ResourceCatalog::new(ids.generate(), "budget before clone"),
            Default::default(),
        )
        .unwrap();
        let original = empty.clone();
        let proposal = ProjectChangeSet::from_states(
            ids.generate(),
            "empty metadata candidate",
            None,
            &empty,
            &empty,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        );
        let mut original_budget = refs::Budget::hot();
        let mut exhausted = original_budget.take_allowance(0, 0, 0, 0, 0).unwrap();
        assert!(
            finalize_reference_resource_change(
                &empty,
                proposal,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut exhausted
            )
            .is_err()
        );
        assert_eq!(empty, original);
        let endpoint = crate::ProjectResourceTopologyState {
            catalog: empty.catalog.clone(),
            folders: empty.folders.clone(),
            tombstones: empty.tombstones.clone(),
            entrypoints: empty.entrypoints.clone(),
        };
        let nested = ProjectChangeSet::from_states(
            ids.generate(),
            "nested candidate",
            None,
            &empty,
            &empty,
            Vec::new(),
            Vec::new(),
            "project.resource.create",
            Default::default(),
        )
        .with_resource_topology_operation(
            &empty.catalog,
            crate::ProjectResourceOperation::ApplyResourceTopology {
                before: Box::new(endpoint.clone()),
                after: Box::new(endpoint),
                bodies: Vec::new(),
            },
        )
        .unwrap();
        assert!(
            finalize_reference_resource_change(
                &empty,
                nested,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &mut refs::Budget::cold()
            )
            .is_err(),
            "closed partial proposal accounting must not accept nested whole topology payload"
        );
        assert_eq!(empty, original);
        state.folders.clear(); // prove moved endpoint is independent of the original mutable fixture.
        assert_eq!(owned.folders, before.folders);
    }
}
