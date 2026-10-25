use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use db::{
    AssetKind, AssetPath, AssetRecord, AssetRevision, BlobReference, HistoryLimits, ResourceCatalog,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

struct Fixture {
    t: Target,
    h: OperationHistory<Entry>,
    ids: SequenceIdGenerator,
    a: AssetId,
    b: AssetId,
    principal: PrincipalContext,
    factory: Arc<scalar::Factory>,
    tick: i64,
}
impl Fixture {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(93_000_000);
        let project = ids.generate();
        let a = ids.generate();
        let b = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let factory = Arc::new(scalar::Factory::default());
        let seeds = [factory.seed(a, 0), factory.seed(b, 10)];
        let mut catalog = ResourceCatalog::new(project, "normalized resident memory");
        for cap in ["project.domain.edit", "project.domain.commit", "asset.view"] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    cap.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let at = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        catalog.created_at = at;
        catalog.updated_at = at;
        let mut working = BTreeMap::new();
        for (index, seed) in seeds.iter().enumerate() {
            let revision = ids.generate();
            let raw = seed.body().materialize(24).unwrap();
            catalog.revisions.insert(
                revision,
                AssetRevision {
                    id: revision,
                    asset_id: seed.owner(),
                    parent: None,
                    author: principal.principal(),
                    created_at: at,
                    message: "baseline".into(),
                    blobs: vec![BlobReference {
                        role: "content".into(),
                        blob: BlobId::for_bytes(raw),
                        len: raw.len() as u64,
                    }],
                },
            );
            catalog.assets.insert(
                seed.owner(),
                AssetRecord {
                    id: seed.owner(),
                    kind: AssetKind::Document,
                    path: AssetPath::new(format!("Assets/{index}.test")).unwrap(),
                    display_name: format!("{index}"),
                    tags: BTreeSet::new(),
                    current_revision: Some(revision),
                    created_at: at,
                    updated_at: at,
                },
            );
            working.insert(
                seed.owner(),
                crate::ProjectWorkingCopy {
                    domain: scalar::SCHEMA.into(),
                    revision: 0,
                    bytes: seed.body().clone(),
                    dirty: false,
                },
            );
        }
        catalog.dependencies.push(db::DependencyEdge {
            source: a,
            target: b,
            pinned_revision: catalog.assets[&b].current_revision,
            role: "peer".into(),
        });
        let mut author = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        author.working_copies = working;
        let coords = Coordinates {
            revision: ProjectRevision::new(0),
            cursor: ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
            epoch: 0,
            generation: 1,
        };
        let t = Target::bootstrap(author, coords, &seeds).unwrap();
        Self {
            t,
            h: OperationHistory::default(),
            ids,
            a,
            b,
            principal,
            factory,
            tick: 1_700_000_000,
        }
    }
    fn now(&mut self) -> DateTime<Utc> {
        self.tick += 1;
        DateTime::from_timestamp(self.tick, 0).unwrap()
    }
    fn command(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.t.coordinates.revision,
            principal: self.principal.clone(),
            label: "memory scalar".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    fn binding(&mut self, command: ProjectCommand) -> Arc<EditBinding> {
        let command = self.command(command);
        let at = self.now();
        EditBinding::capture(
            &self.t,
            ProjectSessionEditRequest {
                command,
                expected: self.t.coordinates.cursor,
            },
            at,
        )
        .unwrap()
    }
    fn scalar_binding(&mut self, owner: AssetId, value: i64) -> Arc<EditBinding> {
        let request = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: scalar::semantic_ref(owner),
            operation: "scalar.set".parse().unwrap(),
            arguments: BTreeMap::from([(
                scalar::VALUE.parse().unwrap(),
                SemanticValue::Integer(value),
            )]),
            expected_revision: Some(self.t.author.working_copies[&owner].revision),
            dry_run: false,
        };
        self.binding(ProjectCommand::ApplySemanticAction {
            asset: owner,
            request,
        })
    }
    fn edit(&mut self, owner: AssetId, value: i64) -> Accepted {
        let binding = self.scalar_binding(owner, value);
        let p = prepare_execute(&self.t, &self.h, binding, self.ids.generate())
            .unwrap()
            .unwrap();
        install(&mut self.t, &mut self.h, p).unwrap()
    }
    fn movement(&mut self, undo: bool) -> Accepted {
        let b = self.binding(if undo {
            ProjectCommand::Undo
        } else {
            ProjectCommand::Redo
        });
        let p = prepare_move(&self.t, &self.h, b).unwrap();
        install(&mut self.t, &mut self.h, p).unwrap()
    }
    fn freeze(&mut self, owner: AssetId, policy: ProjectSessionSaveHistory) -> save::Frozen {
        let command = self.command(ProjectCommand::CommitWorkingCopy {
            asset: owner,
            message: "memory scalar".into(),
        });
        let at = self.now();
        let binding = save::SaveBinding::capture(&self.t, command, policy, at).unwrap();
        save::freeze(&self.t, &self.h, binding).unwrap()
    }
    fn proposal(&mut self, frozen: &save::Frozen) -> save::Candidate {
        let mut records = vec![];
        let mut selected = vec![];
        for (owner, image, before) in &frozen.selected {
            let id = self.ids.generate();
            let bytes = image.0.body.materialize(24).unwrap();
            records.push(AssetRevision {
                id,
                asset_id: *owner,
                parent: Some(before.revision),
                author: self.principal.principal(),
                created_at: frozen.binding.at,
                message: "memory scalar".into(),
                blobs: vec![BlobReference {
                    role: "content".into(),
                    blob: BlobId::for_bytes(bytes),
                    len: bytes.len() as u64,
                }],
            });
            selected.push((*owner, id, before.asset_updated_at));
        }
        save::Candidate {
            generation: frozen.source.target.interpretation.physical.generation + 1,
            records,
            selected,
            manifest: self.t.author.catalog.project_manifest_hash,
        }
    }
    fn finish(&mut self, frozen: &save::Frozen, tail: &[Accepted]) -> Accepted {
        self.factory.trap.store(false, Ordering::SeqCst);
        let proposal = self.proposal(frozen);
        self.factory.trap.store(true, Ordering::SeqCst);
        let p = save::complete(
            &self.t,
            &self.h,
            frozen,
            tail,
            proposal,
            self.ids.generate(),
        )
        .unwrap();
        install(&mut self.t, &mut self.h, p).unwrap()
    }
    fn save(&mut self, owner: AssetId, policy: ProjectSessionSaveHistory) {
        let frozen = self.freeze(owner, policy);
        self.finish(&frozen, &[]);
    }
    fn pin(&mut self, new: Option<AssetRevisionId>) -> Accepted {
        let request = SemanticActionRequest {
            request_id: self.ids.generate(),
            target: scalar::semantic_ref(self.a),
            operation: "scalar.pin".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    scalar::TARGET.parse().unwrap(),
                    SemanticValue::Text(self.b.to_string()),
                ),
                (
                    scalar::ROLE.parse().unwrap(),
                    SemanticValue::Text("peer".into()),
                ),
                (
                    scalar::REVISION.parse().unwrap(),
                    new.map_or(SemanticValue::Null, |r| SemanticValue::Text(r.to_string())),
                ),
            ]),
            expected_revision: Some(self.t.author.working_copies[&self.a].revision),
            dry_run: false,
        };
        let b = self.binding(ProjectCommand::ApplySemanticAction {
            asset: self.a,
            request,
        });
        let p = prepare_literal_pin(&self.t, &self.h, b, self.ids.generate()).unwrap();
        install(&mut self.t, &mut self.h, p).unwrap()
    }
    fn value(&mut self, owner: AssetId) -> i64 {
        self.factory.trap.store(false, Ordering::SeqCst);
        std::str::from_utf8(
            self.t.author.working_copies[&owner]
                .bytes
                .materialize(24)
                .unwrap(),
        )
        .unwrap()
        .parse()
        .unwrap()
    }
}
fn same_source(before: &Snapshot, f: &Fixture) {
    assert!(before.matches(&f.t, &f.h));
}
fn changes(t: &Target, owner: AssetId) -> (usize, usize) {
    (t.changes.iter().filter(|c|matches!(c,ProjectChange::Semantic{asset,..} if *asset==owner)).count(),t.changes.iter().filter(|c|matches!(c,ProjectChange::WorkingCopyChanged{asset,dirty} if *asset==owner && *dirty==t.author.working_copies[&owner].dirty)).count())
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n1_preserve_reuses_h_entries_and_scopes_k() {
    let mut f = Fixture::new();
    f.edit(f.b, 11);
    for i in 1..1000 {
        f.edit(f.a, i);
    }
    let history = f.h.clone();
    let entries: Vec<_> = f.h.entries_for_backup().0.iter().cloned().collect();
    let b = f.t.slot(f.b).unwrap().clone();
    // In this two-owner fixture A is the map root and B its off-path child.
    // Do not generalize this pointer assertion to an unselected ancestor.
    let old_map = f.t.interpretation.owners.clone();
    let frozen = f.freeze(f.a, ProjectSessionSaveHistory::Preserve);
    f.finish(&frozen, &[]);
    assert!(f.h.shares_root_with(&history));
    assert!(std::ptr::eq(
        old_map.get(f.b).unwrap(),
        f.t.interpretation.owners.get(f.b).unwrap()
    ));
    assert_eq!(f.h.undo_len(), 1000);
    for (a, b) in f.h.entries_for_backup().0.iter().zip(entries.iter()) {
        assert!(a.same(b));
    }
    assert!(f.t.slot(f.b).unwrap().image.same(&b.image));
    assert_eq!(
        f.t.slot(f.b).unwrap().selection.revision,
        b.selection.revision
    );
    assert!(f.t.author.working_copies[&f.b].dirty);
    assert!(!f.t.author.working_copies[&f.a].dirty);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n2_undo_save_autosave_save_b_redo_manual_pin() {
    let mut f = Fixture::new();
    f.edit(f.b, 11);
    f.edit(f.a, 1);
    f.save(f.a, ProjectSessionSaveHistory::Checkpoint);
    let manual = f.t.slot(f.a).unwrap().selection.revision;
    let checkpoint = f.h.next_undo().unwrap().clone();
    f.movement(true);
    f.save(f.a, ProjectSessionSaveHistory::Preserve);
    assert_ne!(f.t.slot(f.a).unwrap().selection.revision, manual);
    f.save(f.b, ProjectSessionSaveHistory::Preserve);
    let b = f.t.slot(f.b).unwrap().clone();
    let br = f.t.author.catalog.assets[&f.b].clone();
    let physical = f.t.interpretation.physical.clone();
    let records = f.t.author.catalog.revisions.clone();
    let global = f.t.author.catalog.updated_at;
    assert!(f.h.next_redo().unwrap().same(&checkpoint));
    f.movement(false);
    assert_eq!(f.t.slot(f.a).unwrap().selection.revision, manual);
    assert!(f.t.slot(f.b).unwrap().image.same(&b.image));
    assert_eq!(f.t.author.catalog.assets[&f.b], br);
    assert_eq!(f.t.author.catalog.revisions, records);
    assert!(Arc::ptr_eq(&f.t.interpretation.physical, &physical));
    assert!(f.t.author.catalog.updated_at >= global);
    assert!(!f.t.author.working_copies[&f.a].dirty);
    assert_eq!(f.value(f.a), 1);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n3_inverse_endpoint_branch_u64_and_verified_noop() {
    let mut f = Fixture::new();
    let initial = f.t.slot(f.a).unwrap().image.clone();
    let initial_root = f.t.slot(f.a).unwrap().root;
    f.factory.trap.store(true, Ordering::SeqCst);
    let start = f.factory.encodes.load(Ordering::SeqCst);
    f.edit(f.a, 1);
    let branch = f.t.slot(f.a).unwrap().image.clone();
    f.movement(true);
    assert!(f.t.slot(f.a).unwrap().image.same(&initial));
    assert_ne!(f.t.slot(f.a).unwrap().root, initial_root);
    assert!(!f.t.author.working_copies[&f.a].dirty);
    f.edit(f.a, 2);
    assert_eq!(f.t.slot(f.a).unwrap().image.0.revision, branch.0.revision);
    assert!(!f.t.slot(f.a).unwrap().image.same(&branch));
    assert!(f.t.author.working_copies[&f.a].dirty);
    let changes = f.scalar_binding(f.a, 3);
    let ProjectCommand::ApplySemanticAction { asset, request } = &changes.request.command.command
    else {
        unreachable!()
    };
    let slot = f.t.slot(*asset).unwrap();
    let mut unproven = slot
        .reducer
        .prepare_action(*asset, slot.image.0.revision, request)
        .unwrap()
        .unwrap();
    unproven.diff = cell_semantics::SemanticDiff::default();
    unproven.reverse_diff = cell_semantics::SemanticDiff::default();
    assert!(
        !crate::domain::verified_noop_action(
            slot.reducer.as_ref(),
            *asset,
            slot.image.0.revision,
            request,
            &unproven
        )
        .unwrap()
    );
    let b = f.scalar_binding(f.a, 2);
    let h = f.h.clone();
    let endpoint = f.t.slot(f.a).unwrap().image.clone();
    assert!(
        prepare_execute(&f.t, &f.h, b, f.ids.generate())
            .unwrap()
            .is_none()
    );
    assert!(f.h.shares_root_with(&h));
    assert!(f.t.slot(f.a).unwrap().image.same(&endpoint));
    assert_eq!(f.factory.encodes.load(Ordering::SeqCst), start);
    f.t.coordinates.cursor.seq = u64::MAX;
    let b = f.scalar_binding(f.a, 2);
    assert!(
        prepare_execute(&f.t, &f.h, b, f.ids.generate())
            .unwrap()
            .is_none()
    );
    let before = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    let b = f.scalar_binding(f.a, 4);
    assert!(prepare_execute(&f.t, &f.h, b, f.ids.generate()).is_err());
    same_source(&before, &f);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n4_original_command_and_source_reject_before_install() {
    let mut f = Fixture::new();
    let b = f.scalar_binding(f.a, 1);
    let mut different = (*b).clone();
    different.request.command.command_id = f.ids.generate();
    assert_ne!(
        b.request.command.command_id,
        different.request.command.command_id
    );
    assert_eq!(b.request.command.command, different.request.command.command);
    let p = prepare_execute(&f.t, &f.h, b.clone(), f.ids.generate())
        .unwrap()
        .unwrap();
    let source = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    f.h.clear();
    assert!(!source.matches(&f.t, &f.h));
    assert!(install(&mut f.t, &mut f.h, p).is_err());
    assert_eq!(f.t.coordinates, source.target.coordinates);
    let mut f = Fixture::new();
    f.edit(f.a, 1);
    let b = f.binding(ProjectCommand::Undo);
    let p = prepare_move(&f.t, &f.h, b).unwrap();
    f.save(f.a, ProjectSessionSaveHistory::Preserve);
    let before = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    assert!(install(&mut f.t, &mut f.h, p).is_err());
    same_source(&before, &f);
    let mut bad = (*f.scalar_binding(f.a, 2)).clone();
    bad.request.expected.seq += 1;
    assert!(prepare_execute(&f.t, &f.h, Arc::new(bad), f.ids.generate()).is_err());
    same_source(&before, &f);
    for mutation in 0..5 {
        let mut q = Fixture::new();
        let binding = q.scalar_binding(q.a, 1);
        let plan = prepare_execute(&q.t, &q.h, binding, q.ids.generate())
            .unwrap()
            .unwrap();
        match mutation {
            0 => q.t.author.tombstones.push(crate::ProjectResourceTombstone {
                target: crate::ProjectEntryRef::Asset { id: q.a },
                folders: vec![],
                assets: vec![],
                dependencies: vec![],
                entrypoints: BTreeMap::new(),
                working_copies: BTreeMap::new(),
            }),
            1 => {
                let extra = q.ids.generate();
                let copy = q.t.author.working_copies[&q.a].clone();
                q.t.author.working_copies.insert(extra, copy);
            }
            2 => q.t.owners = vec![q.a].into(),
            3 => {
                q.t.author.catalog.assets.remove(&q.a);
            }
            _ => q.t.owners = vec![q.a, q.a].into(),
        }
        assert!(q.t.validate().is_err());
        let catalog = q.t.author.catalog.clone();
        let owners = q.t.owners.clone();
        let roots: Vec<_> =
            q.t.author
                .working_copies
                .iter()
                .map(|(k, v)| (*k, v.bytes.root_identity()))
                .collect();
        let tombstones = q.t.author.tombstones.len();
        let coordinates = q.t.coordinates;
        let h = q.h.clone();
        let interpretation = q.t.interpretation.clone();
        assert!(install(&mut q.t, &mut q.h, plan).is_err());
        assert_eq!(q.t.author.catalog, catalog);
        assert_eq!(q.t.owners.as_ref(), owners.as_ref());
        assert_eq!(
            q.t.author
                .working_copies
                .iter()
                .map(|(k, v)| (*k, v.bytes.root_identity()))
                .collect::<Vec<_>>(),
            roots
        );
        assert_eq!(q.t.author.tombstones.len(), tombstones);
        assert_eq!(q.t.coordinates, coordinates);
        assert!(q.h.shares_root_with(&h));
        assert!(Arc::ptr_eq(&q.t.interpretation, &interpretation));
    }
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n5_checked_accepted_tail_and_checkpoint_crossing() {
    fn entries(h: &OperationHistory<Entry>) -> (Vec<Entry>, Vec<Entry>) {
        let (u, r) = h.entries_for_backup();
        (u.iter().cloned().collect(), r.iter().cloned().collect())
    }
    fn same_order(actual: &[Entry], expected: &[Entry]) {
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected) {
            assert!(a.same(b));
        }
    }
    for kind in 0..3 {
        let mut f = Fixture::new();
        f.edit(f.b, 11);
        f.edit(f.a, 1);
        if kind == 2 {
            f.movement(true);
            f.edit(f.a, 1);
            f.movement(true);
        }
        let owner = if kind == 2 { f.b } else { f.a };
        let frozen = f.freeze(owner, ProjectSessionSaveHistory::Checkpoint);
        let (prefix, old_redo) = entries(&f.h);
        let tail = match kind {
            0 => f.edit(f.a, 2),
            1 => f.movement(true),
            _ => f.movement(false),
        };
        let original = match &tail.step {
            Step::Execute(e) | Step::Undo(e) | Step::Redo(e) => e.clone(),
            _ => unreachable!(),
        };
        let cid = tail.command_id;
        let seq = f.t.coordinates.cursor;
        let accepted_image = f.t.slot(f.a).unwrap().image.clone();
        let save_receipt = f.finish(&frozen, &[tail.clone()]);
        assert_eq!(save_receipt.command_id, frozen.binding.command_id());
        assert_eq!(tail.command_id, cid);
        let Original::Edit(binding) = &tail.original else {
            unreachable!()
        };
        assert_eq!(binding.request.command.command_id, cid);
        assert_eq!(f.t.coordinates.cursor, seq);
        assert_eq!(
            f.t.interpretation.physical.saved_through,
            frozen.source.target.coordinates.cursor
        );
        assert!(f.t.slot(f.a).unwrap().image.same(&accepted_image));
        let (undo, redo) = entries(&f.h);
        match kind {
            0 => {
                assert_eq!(undo.len(), prefix.len() + 2);
                same_order(&undo[..prefix.len()], &prefix);
                assert!(matches!(undo[prefix.len()].0.kind, Kind::Checkpoint { .. }));
                assert!(undo.last().unwrap().same(&original));
                assert!(redo.is_empty());
            }
            1 => {
                assert!(prefix.last().unwrap().same(&original));
                same_order(&undo, &prefix[..prefix.len() - 1]);
                assert_eq!(redo.len(), 2);
                assert!(matches!(redo[0].0.kind, Kind::Checkpoint { .. }));
                assert!(redo[1].same(&original));
            }
            _ => {
                assert!(old_redo.last().unwrap().same(&original));
                assert_eq!(undo.len(), prefix.len() + 2);
                same_order(&undo[..prefix.len()], &prefix);
                assert!(matches!(undo[prefix.len()].0.kind, Kind::Checkpoint { .. }));
                assert!(undo.last().unwrap().same(&original));
                assert!(redo.is_empty());
            }
        }
    }
    // Save A while three genuine accepted B transitions happen. Completion must
    // preserve the exact already accepted wrapper/reducer, not just its value.
    let mut f = Fixture::new();
    f.edit(f.a, 1);
    let frozen = f.freeze(f.a, ProjectSessionSaveHistory::Preserve);
    let first = f.edit(f.b, 11);
    let second = f.edit(f.b, 12);
    let inverse = f.movement(true);
    let current = f.t.author.working_copies[&f.b].clone();
    let slot = f.t.slot(f.b).unwrap().clone();
    let asset = f.t.author.catalog.assets[&f.b].clone();
    let dependencies = f.t.author.catalog.dependencies.clone();
    let global = f.t.author.catalog.updated_at;
    let (undo, redo) = entries(&f.h);
    let cids = [first.command_id, second.command_id, inverse.command_id];
    let tail = [first, second, inverse];
    f.finish(&frozen, &tail);
    assert_eq!(tail.iter().map(|s| s.command_id).collect::<Vec<_>>(), cids);
    assert_eq!(
        f.t.author.working_copies[&f.b].bytes.root_identity(),
        current.bytes.root_identity()
    );
    assert!(Arc::ptr_eq(
        f.t.author.working_copies[&f.b]
            .bytes
            .working_state()
            .unwrap(),
        current.bytes.working_state().unwrap()
    ));
    assert!(Arc::ptr_eq(&f.t.slot(f.b).unwrap().reducer, &slot.reducer));
    assert!(f.t.slot(f.b).unwrap().image.same(&slot.image));
    assert_eq!(f.t.slot(f.b).unwrap().root, slot.root);
    assert_eq!(
        f.t.slot(f.b).unwrap().selection.revision,
        slot.selection.revision
    );
    assert!(
        f.t.slot(f.b)
            .unwrap()
            .selection
            .image
            .same(&slot.selection.image)
    );
    assert_eq!(
        f.t.slot(f.b).unwrap().selection.asset_updated_at,
        slot.selection.asset_updated_at
    );
    assert_eq!(f.t.author.working_copies[&f.b], current);
    assert_eq!(f.t.author.catalog.assets[&f.b], asset);
    assert_eq!(f.t.author.catalog.dependencies, dependencies);
    assert_eq!(f.t.author.catalog.updated_at, global);
    let (actual_undo, actual_redo) = entries(&f.h);
    same_order(&actual_undo, &undo);
    same_order(&actual_redo, &redo);
    assert!(f.t.changes.iter().all(|c|!matches!(c,ProjectChange::Semantic{asset,..}|ProjectChange::WorkingCopyChanged{asset,..}|ProjectChange::AssetRevisionChanged{asset,..} if *asset==f.b)));
    let mut f = Fixture::new();
    f.edit(f.a, 1);
    let frozen = f.freeze(f.a, ProjectSessionSaveHistory::Preserve);
    let _tail = f.edit(f.a, 2);
    let proposal = f.proposal(&frozen);
    let before = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    assert!(save::complete(&f.t, &f.h, &frozen, &[], proposal, f.ids.generate()).is_err());
    same_source(&before, &f);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n6_explicit_resident_initial_never_latest_saved() {
    let mut f = Fixture::new();
    let initial = f.t.slot(f.a).unwrap().image.clone();
    f.edit(f.a, 7);
    f.save(f.a, ProjectSessionSaveHistory::Checkpoint);
    f.movement(true);
    f.factory.trap.store(true, Ordering::SeqCst);
    f.movement(true);
    assert!(f.t.slot(f.a).unwrap().image.same(&initial));
    assert!(!f.t.author.working_copies[&f.a].dirty);
    f.movement(false);
    f.movement(false);
    assert!(!f.t.author.working_copies[&f.a].dirty);
    assert_eq!(f.value(f.a), 7);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n7_actual_diff_metadata_and_literal_pin() {
    let mut f = Fixture::new();
    f.edit(f.a, 3);
    assert_eq!(changes(&f.t, f.a), (1, 1));
    let before = f.t.author.clone();
    let frozen = f.freeze(f.a, ProjectSessionSaveHistory::Preserve);
    let proposal = f.proposal(&frozen);
    let record = proposal.records[0].clone();
    let save_time = frozen.binding.at;
    let mut expected = before.clone();
    expected.catalog.revisions.insert(record.id, record.clone());
    expected
        .catalog
        .assets
        .get_mut(&f.a)
        .unwrap()
        .current_revision = Some(record.id);
    expected.catalog.updated_at = expected.catalog.updated_at.max(save_time);
    expected.working_copies.get_mut(&f.a).unwrap().dirty = false;
    f.factory.trap.store(true, Ordering::SeqCst);
    let p = save::complete(&f.t, &f.h, &frozen, &[], proposal, f.ids.generate()).unwrap();
    install(&mut f.t, &mut f.h, p).unwrap();
    for owner in f.t.owners.iter() {
        assert_eq!(
            f.t.author.working_copies[owner].bytes.root_identity(),
            before.working_copies[owner].bytes.root_identity()
        );
    }
    // Explicit test projection boundary: the independent full typed-state oracle
    // covers fields absent from ProjectChange; it is not a public patch protocol.
    f.factory.trap.store(false, Ordering::SeqCst);
    assert_eq!(f.t.author, expected);
    assert_eq!(f.value(f.a), 3);
    assert_eq!(f.value(f.b), 10);
    assert_eq!(
        f.t.changes,
        vec![
            ProjectChange::AssetRevisionChanged {
                asset: f.a,
                before: before.catalog.assets[&f.a].current_revision,
                after: Some(record.id)
            },
            ProjectChange::WorkingCopyChanged {
                asset: f.a,
                dirty: false
            },
        ]
    );
    let original = f.t.author.catalog.dependencies.clone();
    let mut expected_pin = f.t.author.clone();
    expected_pin.catalog.dependencies[0].pinned_revision = None;
    f.factory.trap.store(true, Ordering::SeqCst);
    f.pin(None);
    expected_pin.catalog.updated_at = expected_pin
        .catalog
        .updated_at
        .max(DateTime::from_timestamp(f.tick, 0).unwrap());
    f.factory.trap.store(false, Ordering::SeqCst);
    assert_eq!(f.t.author, expected_pin);
    assert_eq!(
        f.t.changes,
        vec![ProjectChange::AssetDependenciesChanged {
            asset: f.a,
            before: original.clone(),
            after: expected_pin.catalog.dependencies.clone()
        }]
    );
    f.factory.trap.store(true, Ordering::SeqCst);
    f.movement(true);
    assert_eq!(f.t.author.catalog.dependencies, original);
    // Literal pin guard is exact, unlike contextual Save selection.
    let entry = f.h.next_redo().unwrap().clone();
    let mut scratch = f.t.clone();
    scratch.author.catalog.dependencies[0].pinned_revision = None;
    let unchanged = scratch.author.catalog.clone();
    assert!(entry.replay(&mut scratch, false).is_err());
    assert_eq!(scratch.author.catalog, unchanged);
}
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn n8_proof_budget_reducer_failures_keep_original_roots() {
    let mut f = Fixture::new();
    f.edit(f.a, 1);
    let frozen = f.freeze(f.a, ProjectSessionSaveHistory::Preserve);
    let mut proposal = f.proposal(&frozen);
    proposal.records[0].asset_id = f.b;
    let before = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    assert!(save::complete(&f.t, &f.h, &frozen, &[], proposal, f.ids.generate()).is_err());
    same_source(&before, &f);
    let mut proposal = f.proposal(&frozen);
    proposal.records[0].blobs[0].len += 1;
    assert!(save::complete(&f.t, &f.h, &frozen, &[], proposal, f.ids.generate()).is_err());
    same_source(&before, &f);
    let b = f.scalar_binding(f.a, 2);
    let mut bad = (*b).clone();
    bad.request.command.principal = PrincipalContext::new(f.ids.generate());
    assert!(prepare_execute(&f.t, &f.h, Arc::new(bad), f.ids.generate()).is_err());
    same_source(&before, &f);
    let original = f.h.next_undo().unwrap();
    if let Kind::Scalar {
        owner,
        before: from,
        after,
        delta,
        forward,
        reverse,
    } = &original.0.kind
    {
        let mut wrong = delta.clone();
        wrong["owner"] = serde_json::json!(f.b);
        let bad = Entry(Arc::new(EntryData {
            id: original.0.id,
            label: original.0.label.clone(),
            kind: Kind::Scalar {
                owner: *owner,
                before: from.clone(),
                after: after.clone(),
                delta: wrong,
                forward: forward.clone(),
                reverse: reverse.clone(),
            },
        }));
        let mut scratch = f.t.clone();
        assert!(bad.replay(&mut scratch, true).is_err());
        assert!(before.matches(&scratch, &f.h));
    }
    let mut tiny = OperationHistory::new(HistoryLimits::new(1000, 1).unwrap());
    let p = prepare_execute(&f.t, &tiny, b, f.ids.generate());
    assert!(p.is_err());
    assert_eq!(tiny.undo_len(), 0);
    tiny.clear();
    same_source(&before, &f);
    let mut corrupt = f.t.clone();
    corrupt.author.working_copies.get_mut(&f.a).unwrap().bytes =
        ProjectDocumentBytes::from_working_state(Arc::new(Lookalike));
    assert!(corrupt.validate().is_err());
    let seeds = [f.factory.seed(f.a, 0), f.factory.seed(f.b, 10)];
    let mut wrong_bootstrap = f.t.author.clone();
    for seed in &seeds {
        let c = wrong_bootstrap
            .working_copies
            .get_mut(&seed.owner())
            .unwrap();
        c.bytes = seed.body().clone();
        c.revision = 0;
        c.dirty = false;
    }
    wrong_bootstrap.working_copies.get_mut(&f.a).unwrap().bytes =
        ProjectDocumentBytes::from_working_state(Arc::new(Lookalike));
    let encodes = f.factory.encodes.load(Ordering::SeqCst);
    assert!(Target::bootstrap(wrong_bootstrap, f.t.coordinates, &seeds).is_err());
    assert_eq!(f.factory.encodes.load(Ordering::SeqCst), encodes);
    let b = f.scalar_binding(f.a, 2);
    let p = prepare_execute(&f.t, &f.h, b, f.ids.generate())
        .unwrap()
        .unwrap();
    f.t.author.catalog.policies = PolicySet::new();
    let rejected = Snapshot {
        target: f.t.clone(),
        history: f.h.clone(),
    };
    assert!(install(&mut f.t, &mut f.h, p).is_err());
    same_source(&rejected, &f);
    f.t.author.catalog.policies = before.target.author.catalog.policies.clone();
    let candidate = f.t.clone();
    assert!(Arc::ptr_eq(&candidate.interpretation, &f.t.interpretation));
    same_source(&before, &f);
}
struct Lookalike;
impl crate::ProjectDomainWorkingState for Lookalike {
    fn schema(&self) -> &str {
        scalar::SCHEMA
    }
    fn encoded_size_upper_bound(&self) -> usize {
        1
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<crate::ProjectDomainDeltaResult>> {
        Err(error("lookalike"))
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn crate::ProjectDomainWorkingState>> {
        Err(error("lookalike"))
    }
    fn encode(&self) -> Vec<u8> {
        panic!("lookalike must not encode")
    }
    fn referenced_assets(&self) -> &[crate::ProjectDomainAssetReference] {
        &[]
    }
}
