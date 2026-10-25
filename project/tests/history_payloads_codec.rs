//! Pure new-family codecs and cold structure only. No project open/writer or
//! legacy conversion, storage, author body, permission or ledger authority.
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::history_objects::{self as old, AuthorCursor, HistoryBranchId, ObjectRole};
use cell_project::history_payloads::*;
use cell_project::{ProjectCommandId, ProjectEditSessionId};
use db::{AssetId, BlobId, ChangeSetId, ProjectId};
use serde_json::{Value, json};
use std::collections::HashMap;

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

fn id<T: cell_id::TypedCellId>(seed: u128) -> T {
    SequenceIdGenerator::new(seed).generate()
}
fn project() -> ProjectId {
    id(7_400_000)
}
fn context() -> old::PublicationContextRef {
    old::PublicationContextRef::new(old::ObjectRef {
        role: ObjectRole::PublicationContext,
        schema_version: 1,
        project: project(),
        blob: BlobId::for_bytes(b"context"),
        logical_length: 7,
    })
    .unwrap()
}
fn entry(index: u128) -> EntryWithOriginV1 {
    EntryWithOriginV1 {
        header: PayloadHeaderV1::new(project(), PayloadRoleV1::EntryWithOrigin),
        change_set_id: id::<ChangeSetId>(7_500_000 + index),
        origin: CommandOriginV1::KnownCommand {
            command_id: id::<ProjectCommandId>(7_600_000 + index),
        },
        effect: old::EffectRef::new(old::ObjectRef {
            role: ObjectRole::Effect,
            schema_version: 1,
            project: project(),
            blob: BlobId::for_bytes(b"effect"),
            logical_length: 6,
        })
        .unwrap(),
        publication_context: context(),
        affected_owners: vec![old::OwnerIdentity {
            project: project(),
            asset: id::<AssetId>(7_700_000 + index),
        }],
    }
}
fn legacy_entry() -> EntryWithOriginV1 {
    let mut value = entry(0);
    value.origin = CommandOriginV1::LegacyUnproven {
        evidence: LegacyEntryEvidenceV1 {
            project: project(),
            container_kind: LegacyContainerKindV1::RecoverySegmentV1,
            container_blob: BlobId::for_bytes(b"original legacy segment"),
            container_logical_length: 1024,
            location: LegacyEntryLocationV1::RecoverySeed {
                frame_sequence: 3,
                stack: LegacyStackV1::Undo,
                index: 0,
            },
        },
    };
    value
}
fn auth() -> AuthorizationRequirementsPayloadV1 {
    AuthorizationRequirementsPayloadV1 {
        header: PayloadHeaderV1::new(project(), PayloadRoleV1::AuthorizationRequirements),
        forward: vec![
            RequirementV1 {
                capability: "asset.view".parse().unwrap(),
                scope: "a/z".parse().unwrap(),
            },
            RequirementV1 {
                capability: "asset.view".parse().unwrap(),
                scope: "a-".parse().unwrap(),
            },
        ],
        reverse: vec![],
    }
}
#[derive(Default)]
struct MemorySource {
    objects: HashMap<PayloadObjectRefV1, Vec<u8>>,
    reads: u64,
}
impl ExactPayloadSourceV1 for MemorySource {
    fn read_exact(
        &mut self,
        reference: &PayloadObjectRefV1,
        bound: u64,
    ) -> Result<Vec<u8>, PayloadError> {
        self.reads += 1;
        let bytes = self
            .objects
            .get(reference)
            .ok_or(PayloadError::Source("missing test object"))?;
        if bytes.len() as u64 > bound {
            return Err(PayloadError::Source(
                "test source refuses oversized allocation",
            ));
        }
        Ok(bytes.clone())
    }
}
fn store<T: PayloadObjectV1>(source: &mut MemorySource, value: &T) -> PayloadObjectRefV1 {
    let encoded = encode_payload(value, PayloadCodecLimitsV1::default()).unwrap();
    source
        .objects
        .insert(encoded.reference.clone(), encoded.bytes);
    encoded.reference
}
fn leaf(source: &mut MemorySource, value: EntryWithOriginV1) -> HistorySequenceNodeRefV1 {
    let entry = EntryWithOriginRefV1::new(store(source, &value)).unwrap();
    HistorySequenceNodeRefV1::new(store(
        source,
        &HistorySequenceNodeV1 {
            header: PayloadHeaderV1::new(project(), PayloadRoleV1::HistorySequenceNode),
            node: SequenceNodeBodyV1::Leaf { entry },
            declared_count: 1,
            declared_height: 1,
        },
    ))
    .unwrap()
}
fn branch(
    source: &mut MemorySource,
    left: HistorySequenceNodeRefV1,
    right: HistorySequenceNodeRefV1,
    count: u64,
    height: u16,
) -> HistorySequenceNodeRefV1 {
    HistorySequenceNodeRefV1::new(store(
        source,
        &HistorySequenceNodeV1 {
            header: PayloadHeaderV1::new(project(), PayloadRoleV1::HistorySequenceNode),
            node: SequenceNodeBodyV1::Branch { left, right },
            declared_count: count,
            declared_height: height,
        },
    ))
    .unwrap()
}
fn tree(
    source: &mut MemorySource,
    first: usize,
    count: usize,
) -> (Option<HistorySequenceNodeRefV1>, u16) {
    match count {
        0 => (None, 0),
        1 => (Some(leaf(source, entry(first as u128))), 1),
        _ => {
            let middle = count / 2;
            let (left, lh) = tree(source, first, middle);
            let (right, rh) = tree(source, first + middle, count - middle);
            let height = lh.max(rh) + 1;
            (
                Some(branch(
                    source,
                    left.unwrap(),
                    right.unwrap(),
                    count as u64,
                    height,
                )),
                height,
            )
        }
    }
}
fn root(undo: SequenceHeadV1, redo: SequenceHeadV1) -> HistorySequenceRootV1 {
    HistorySequenceRootV1 {
        header: PayloadHeaderV1::new(project(), PayloadRoleV1::HistorySequenceRoot),
        undo,
        redo,
        branch: id::<HistoryBranchId>(7_800_000),
        position: AuthorCursor {
            session: id::<ProjectEditSessionId>(7_900_000),
            seq: 42,
        },
        publication_context: context(),
        declared_accounting: DeclaredHistoryAccountingV1 {
            policy_version: 1,
            entries: 0,
            unique_objects: 0,
            closure_logical_bytes: 0,
            shared_live_baseline_bytes: 0,
            charged_logical_bytes: 0,
        },
    }
}
fn root_store(
    source: &mut MemorySource,
    mut value: HistorySequenceRootV1,
) -> (HistorySequenceRootRefV1, ExpectedSequenceHeadsV1) {
    value.declared_accounting.entries = value.undo.declared_count + value.redo.declared_count;
    let heads = ExpectedSequenceHeadsV1 {
        undo: value.undo.clone(),
        redo: value.redo.clone(),
    };
    (
        HistorySequenceRootRefV1::new(store(source, &value)).unwrap(),
        heads,
    )
}
fn forest(
    undo: usize,
    redo: usize,
) -> (
    MemorySource,
    HistorySequenceRootRefV1,
    ExpectedSequenceHeadsV1,
) {
    let mut source = MemorySource::default();
    let (u, _) = tree(&mut source, 0, undo);
    let (r, _) = tree(&mut source, undo, redo);
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: u,
                declared_count: undo as u64,
            },
            SequenceHeadV1 {
                node: r,
                declared_count: redo as u64,
            },
        ),
    );
    (source, reference, heads)
}
fn roundtrip<T: PayloadObjectV1 + PartialEq + std::fmt::Debug>(value: &T) {
    let a = encode_payload(value, PayloadCodecLimitsV1::default()).unwrap();
    assert_eq!(
        a,
        encode_payload(value, PayloadCodecLimitsV1::default()).unwrap()
    );
    assert_eq!(
        decode_payload::<T>(&a.bytes, &a.reference, PayloadCodecLimitsV1::default()).unwrap(),
        *value
    );
}
fn raw<T: PayloadObjectV1>(bytes: &[u8]) -> Result<T, PayloadError> {
    let expected = PayloadObjectRefV1 {
        role: T::ROLE,
        schema_version: 1,
        project: project(),
        blob: BlobId::for_bytes(bytes),
        logical_length: bytes.len() as u64,
    };
    decode_payload(bytes, &expected, PayloadCodecLimitsV1::default())
}
fn rejects<T: PayloadObjectV1>(value: &T, mutate: impl FnOnce(&mut Value)) {
    let mut value = serde_json::to_value(value).unwrap();
    mutate(&mut value);
    assert!(raw::<T>(&serde_json::to_vec(&value).unwrap()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn deterministic_four_family_roundtrips_and_origins() {
    roundtrip(&entry(0));
    roundtrip(&legacy_entry());
    roundtrip(&auth());
    let mut retained = legacy_entry();
    if let CommandOriginV1::LegacyUnproven { evidence } = &mut retained.origin {
        evidence.container_kind = LegacyContainerKindV1::RetainedAuthorV1;
        evidence.location = LegacyEntryLocationV1::RetainedStack {
            stack: LegacyStackV1::Redo,
            index: 1,
        };
    }
    roundtrip(&retained);
    let (source, reference, _) = forest(2, 0);
    let root: HistorySequenceRootV1 = decode_payload(
        &source.objects[reference.object()],
        reference.object(),
        PayloadCodecLimitsV1::default(),
    )
    .unwrap();
    roundtrip(&root);
    for (object, bytes) in &source.objects {
        if object.role == PayloadRoleV1::HistorySequenceNode {
            roundtrip(
                &decode_payload::<HistorySequenceNodeV1>(
                    bytes,
                    object,
                    PayloadCodecLimitsV1::default(),
                )
                .unwrap(),
            );
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn closed_fields_duplicates_object_shapes_and_required_nullables() {
    let value = entry(0);
    let json = serde_json::to_value(&value).unwrap();
    for key in json.as_object().unwrap().keys() {
        rejects(&value, |v| {
            v.as_object_mut().unwrap().remove(key);
        });
        let mut duplicate = serde_json::to_string(&value).unwrap();
        duplicate.pop();
        duplicate.push_str(&format!(",\"{key}\":{}}}", json[key]));
        assert!(raw::<EntryWithOriginV1>(duplicate.as_bytes()).is_err());
    }
    rejects(&value, |v| v["unknown"] = json!(0));
    rejects(&value, |v| v["header"]["unknown"] = json!(0));
    rejects(&value, |v| {
        v["header"] = json!(["entry_with_origin", 1, project()])
    });
    rejects(&value, |v| {
        v["affected_owners"][0] = json!([project(), id::<AssetId>(7_700_000)])
    });
    rejects(&value, |v| v["origin"]["kind"] = json!("guessed_command"));
    let (source, reference, _) = forest(0, 0);
    let root: HistorySequenceRootV1 = decode_payload(
        &source.objects[reference.object()],
        reference.object(),
        PayloadCodecLimitsV1::default(),
    )
    .unwrap();
    roundtrip(&root);
    rejects(&root, |v| {
        v["undo"].as_object_mut().unwrap().remove("node");
    });
    let encoded = serde_json::to_string(&root)
        .unwrap()
        .replace("\"node\":null", "\"node\":null,\"node\":null");
    assert!(raw::<HistorySequenceRootV1>(encoded.as_bytes()).is_err());
    rejects(&auth(), |v| v["forward"][0]["scope"] = json!(["a", "z"]));
    assert!(raw::<EntryWithOriginV1>(b"[]").is_err());
    assert!(raw::<EntryWithOriginV1>(b"{\"header\":").is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn exact_original_identity_role_schema_owner_and_old_ref_isolation() {
    let encoded = encode_payload(&entry(0), PayloadCodecLimitsV1::default()).unwrap();
    let entry_id = EntryWithOriginRefV1::new(encoded.reference.clone())
        .unwrap()
        .id();
    assert_eq!(entry_id.blob(), BlobId::for_bytes(&encoded.bytes));
    let mut changed = encoded.bytes.clone();
    let index = changed.iter().position(|b| *b == b'h').unwrap();
    changed[index] = b'H';
    assert!(matches!(
        decode_payload::<EntryWithOriginV1>(
            &changed,
            &encoded.reference,
            PayloadCodecLimitsV1::default()
        ),
        Err(PayloadError::Identity)
    ));
    let pretty = serde_json::to_vec_pretty(&entry(0)).unwrap();
    assert!(
        decode_payload::<EntryWithOriginV1>(
            &pretty,
            &encoded.reference,
            PayloadCodecLimitsV1::default()
        )
        .is_err()
    );
    assert_eq!(raw::<EntryWithOriginV1>(&pretty).unwrap(), entry(0));
    rejects(&entry(0), |v| v["header"]["schema_version"] = json!(2));
    rejects(&entry(0), |v| {
        v["header"]["role"] = json!("history_sequence_node")
    });
    rejects(&entry(0), |v| {
        v["effect"]["project"] = json!(id::<ProjectId>(7_400_001))
    });
    rejects(&entry(0), |v| {
        v["affected_owners"][0]["project"] = json!(id::<ProjectId>(7_400_001))
    });
    let mut wrong = encoded.reference.clone();
    wrong.logical_length += 1;
    assert!(
        decode_payload::<EntryWithOriginV1>(
            &encoded.bytes,
            &wrong,
            PayloadCodecLimitsV1::default()
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<old::ObjectRef>(serde_json::to_value(&encoded.reference).unwrap())
            .is_err()
    );
    assert!(old::EntryRef::new(auth_ref_old()).is_err());
    assert!(old::StackNodeRef::new(auth_ref_old()).is_err());
    let auth = AuthorizationRequirementsRefV1::new(
        encode_payload(&auth(), PayloadCodecLimitsV1::default())
            .unwrap()
            .reference,
    )
    .unwrap();
    let declaration = auth.as_existing_declaration().unwrap();
    assert_eq!(declaration.role, ObjectRole::AuthorizationRequirements);
    declaration
        .validate(project(), ObjectRole::AuthorizationRequirements)
        .unwrap();
}
fn auth_ref_old() -> old::ObjectRef {
    AuthorizationRequirementsRefV1::new(
        encode_payload(&auth(), PayloadCodecLimitsV1::default())
            .unwrap()
            .reference,
    )
    .unwrap()
    .as_existing_declaration()
    .unwrap()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn legacy_evidence_is_closed_weak_and_not_an_original_command() {
    let value = legacy_entry();
    rejects(&value, |v| {
        v["origin"]["command_id"] = json!(id::<ProjectCommandId>(1))
    });
    rejects(&value, |v| {
        v["origin"]["evidence"]["project"] = json!(id::<ProjectId>(7_400_001))
    });
    rejects(&value, |v| {
        v["origin"]["evidence"]["container_kind"] = json!("retained_author_v1")
    });
    rejects(&value, |v| {
        v["origin"]["evidence"]["container_logical_length"] = json!(0)
    });
    rejects(&value, |v| {
        v["origin"]["evidence"]["container_logical_length"] = json!(u64::MAX)
    });
    rejects(&value, |v| {
        v["origin"]["evidence"]["location"]["index"] = json!(1000)
    });
    let known = entry(0);
    if let CommandOriginV1::KnownCommand { command_id } = known.origin {
        assert_ne!(command_id.as_raw(), known.change_set_id.as_raw());
    }
    let mut source = MemorySource::default();
    let leaf = leaf(&mut source, value);
    let (root, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(leaf),
                declared_count: 1,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    let proof = verify_sequence_structure(
        project(),
        &root,
        &heads,
        &mut source,
        StructureResolveBudgetV1::default(),
    )
    .unwrap();
    assert_eq!(source.reads, 3); // root+leaf+entry; legacy container is not loaded
    assert_eq!(proof.unresolved().effects.len(), 1);
    assert_eq!(proof.unresolved().publication_contexts.len(), 1);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn typed_authorization_order_is_segment_vector_not_display_bytes() {
    let value = auth();
    assert!(value.forward[0] < value.forward[1]);
    assert!(value.forward[0].scope.to_string() > value.forward[1].scope.to_string());
    roundtrip(&value);
    rejects(&value, |v| v["forward"].as_array_mut().unwrap().reverse());
    rejects(&value, |v| {
        let row = v["forward"][0].clone();
        v["forward"].as_array_mut().unwrap().push(row);
    });
    rejects(&value, |v| v["forward"][0]["scope"] = json!("a//z"));
    rejects(&value, |v| {
        v["forward"][0]["capability"] = json!("invalid capability")
    });
    rejects(&value, |v| {
        v.as_object_mut().unwrap().remove("reverse");
    });
    let mut root_first = auth();
    root_first.forward.insert(
        0,
        RequirementV1 {
            capability: "asset.view".parse().unwrap(),
            scope: "/".parse().unwrap(),
        },
    );
    root_first.reverse = root_first.forward.clone();
    roundtrip(&root_first);
    rejects(&root_first, |v| {
        v["reverse"].as_array_mut().unwrap().reverse()
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn byte_depth_items_work_strings_fanout_and_profile_limits_reject() {
    let encoded = encode_payload(&entry(0), PayloadCodecLimitsV1::default()).unwrap();
    for limits in [
        PayloadCodecLimitsV1 {
            bytes: 1,
            ..PayloadCodecLimitsV1::default()
        },
        PayloadCodecLimitsV1 {
            depth: 1,
            ..PayloadCodecLimitsV1::default()
        },
        PayloadCodecLimitsV1 {
            items: 1,
            ..PayloadCodecLimitsV1::default()
        },
        PayloadCodecLimitsV1 {
            work: 1,
            ..PayloadCodecLimitsV1::default()
        },
        PayloadCodecLimitsV1 {
            string_bytes: 1,
            ..PayloadCodecLimitsV1::default()
        },
    ] {
        assert!(
            decode_payload::<EntryWithOriginV1>(&encoded.bytes, &encoded.reference, limits)
                .is_err()
        );
    }
    let mut oversized = encoded.bytes.clone();
    oversized.resize(MAX_PAYLOAD_BYTES as usize + 1, b' ');
    assert!(matches!(
        decode_payload::<EntryWithOriginV1>(
            &oversized,
            &encoded.reference,
            PayloadCodecLimitsV1::default()
        ),
        Err(PayloadError::Budget("bytes"))
    ));
    let mut value = entry(0);
    value.affected_owners.push(old::OwnerIdentity {
        project: project(),
        asset: id(7_700_001),
    });
    assert!(
        encode_payload(
            &value,
            PayloadCodecLimitsV1 {
                references: 1,
                ..PayloadCodecLimitsV1::default()
            }
        )
        .is_err()
    );
    assert!(
        encode_payload(
            &entry(0),
            PayloadCodecLimitsV1 {
                bytes: u64::MAX,
                ..PayloadCodecLimitsV1::default()
            }
        )
        .is_err()
    );
    assert!(
        encode_payload(
            &entry(0),
            PayloadCodecLimitsV1 {
                depth: u16::MAX,
                ..PayloadCodecLimitsV1::default()
            }
        )
        .is_err()
    );
    assert!(raw::<EntryWithOriginV1>(&[b'['; 33]).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn empty_structure_still_binds_expected_project_root_and_both_heads() {
    let (mut source, reference, heads) = forest(0, 0);
    let proof = verify_sequence_structure(
        project(),
        &reference,
        &heads,
        &mut source,
        StructureResolveBudgetV1 {
            max_cache_objects: 0,
            ..StructureResolveBudgetV1::default()
        },
    )
    .unwrap();
    assert_eq!(proof.expected_project(), project());
    assert_eq!(proof.root(), &reference);
    assert_eq!(proof.heads(), &heads);
    assert_eq!(proof.usage().unique_objects, 1);
    assert_eq!(proof.usage().node_occurrences, 0);
    assert!(
        verify_sequence_structure(
            id(7_400_001),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    let mut wrong = reference.object().clone();
    wrong.blob = BlobId::for_bytes(b"another root");
    assert!(
        verify_sequence_structure(
            project(),
            &HistorySequenceRootRefV1::new(wrong).unwrap(),
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    let (mut other, nonempty, other_heads) = forest(1, 0);
    assert!(
        verify_sequence_structure(
            project(),
            &nonempty,
            &heads,
            &mut other,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &other_heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn one_two_and_thousand_entries_preserve_order_and_full_binary_bounds() {
    for (undo, redo) in [(1, 0), (1, 1), (500, 500), (1000, 0)] {
        let (mut source, reference, heads) = forest(undo, redo);
        let proof = verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default(),
        )
        .unwrap();
        let n = (undo + redo) as u64;
        let s = u64::from(undo > 0) + u64::from(redo > 0);
        assert_eq!(proof.usage().entry_occurrences, n);
        assert_eq!(proof.usage().node_occurrences, 2 * n - s);
        assert_eq!(proof.usage().unique_objects, 3 * n - s + 1);
        assert_eq!(source.reads, 3 * n - s + 1);
        assert_eq!(
            proof
                .undo_entries()
                .iter()
                .map(|fact| fact.change_set_id)
                .collect::<Vec<_>>(),
            (0..undo)
                .map(|i| entry(i as u128).change_set_id)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            proof
                .redo_entries()
                .iter()
                .map(|fact| fact.change_set_id)
                .collect::<Vec<_>>(),
            (undo..undo + redo)
                .map(|i| entry(i as u128).change_set_id)
                .collect::<Vec<_>>()
        );
        assert!(proof.usage().logical_bytes > 0);
        assert_eq!(proof.unresolved().effects.len(), 1);
        assert_eq!(proof.unresolved().publication_contexts.len(), 1);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn missing_corrupt_wrong_owner_stats_and_imbalance_fail_closed() {
    let (mut source, reference, heads) = forest(2, 0);
    let missing = heads.undo.node.as_ref().unwrap().object().clone();
    let bytes = source.objects.remove(&missing).unwrap();
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    source.objects.insert(missing.clone(), bytes.clone());
    let mut corrupt = bytes;
    let at = corrupt.iter().position(|b| *b == b'h').unwrap();
    corrupt[at] = b'H';
    source.objects.insert(missing, corrupt);
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    let mut source = MemorySource::default();
    let a = leaf(&mut source, entry(0));
    let b = leaf(&mut source, entry(1));
    let bad = branch(&mut source, a, b, 3, 2);
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(bad),
                declared_count: 3,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    let mut source = MemorySource::default();
    let (left, lh) = tree(&mut source, 0, 4);
    let right = leaf(&mut source, entry(4));
    let bad = branch(&mut source, left.unwrap(), right, 5, lh + 1);
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(bad),
                declared_count: 5,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn duplicate_child_and_cross_stack_entries_are_not_free_cache_hits() {
    let mut source = MemorySource::default();
    let one = leaf(&mut source, entry(0));
    let duplicate = branch(&mut source, one.clone(), one.clone(), 2, 2);
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(duplicate),
                declared_count: 2,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    assert!(matches!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        ),
        Err(PayloadError::Invalid("duplicate immutable active entry"))
    ));
    assert_eq!(source.reads, 4); // root, branch, one leaf, one entry; repeated node was cached but still traversed
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(one.clone()),
                declared_count: 1,
            },
            SequenceHeadV1 {
                node: Some(one.clone()),
                declared_count: 1,
            },
        ),
    );
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(one),
                declared_count: 1,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    // Separate retained-root checks can share immutable bytes; each run charges its own root+node+entry.
    for _ in 0..2 {
        let proof = verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default(),
        )
        .unwrap();
        assert_eq!(proof.usage().unique_objects, 3);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn aggregate_reservations_and_actual_traversal_overrun_ignore_forged_declared_credit() {
    for budget in [
        StructureResolveBudgetV1 {
            max_objects: 1,
            ..StructureResolveBudgetV1::default()
        },
        StructureResolveBudgetV1 {
            max_cache_objects: 0,
            ..StructureResolveBudgetV1::default()
        },
        StructureResolveBudgetV1 {
            max_logical_bytes: 1,
            ..StructureResolveBudgetV1::default()
        },
        StructureResolveBudgetV1 {
            max_work: 1,
            ..StructureResolveBudgetV1::default()
        },
        StructureResolveBudgetV1 {
            max_depth: 1,
            ..StructureResolveBudgetV1::default()
        },
    ] {
        let (mut source, reference, heads) = forest(2, 0);
        assert!(
            verify_sequence_structure(project(), &reference, &heads, &mut source, budget).is_err()
        );
    }
    let mut source = MemorySource::default();
    let (left, lh) = tree(&mut source, 0, 600);
    let (right, rh) = tree(&mut source, 600, 600);
    let concealed = branch(
        &mut source,
        left.unwrap(),
        right.unwrap(),
        1000,
        lh.max(rh) + 1,
    );
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(concealed),
                declared_count: 1000,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    assert!(
        verify_sequence_structure(
            project(),
            &reference,
            &heads,
            &mut source,
            StructureResolveBudgetV1::default()
        )
        .is_err()
    );
    assert!(source.reads <= 3000);
    let (mut source, reference, heads) = forest(1, 0);
    let budget = StructureResolveBudgetV1 {
        max_logical_bytes: reference.object().logical_length - 1,
        ..StructureResolveBudgetV1::default()
    };
    assert!(verify_sequence_structure(project(), &reference, &heads, &mut source, budget).is_err());
    assert_eq!(
        source.reads, 0,
        "reserve source extent before read/allocation"
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn local_declarations_cannot_be_promoted_to_complete_ledger_or_lineage() {
    let mut source = MemorySource::default();
    let a = entry(0);
    let mut b = entry(1);
    b.change_set_id = a.change_set_id;
    let left = leaf(&mut source, a);
    let right = leaf(&mut source, b);
    let node = branch(&mut source, left, right, 2, 2);
    let (reference, heads) = root_store(
        &mut source,
        root(
            SequenceHeadV1 {
                node: Some(node),
                declared_count: 2,
            },
            SequenceHeadV1 {
                node: None,
                declared_count: 0,
            },
        ),
    );
    let proof = verify_sequence_structure(
        project(),
        &reference,
        &heads,
        &mut source,
        StructureResolveBudgetV1::default(),
    )
    .unwrap();
    assert_ne!(
        proof.undo_entries()[0].reference.id(),
        proof.undo_entries()[1].reference.id()
    );
    assert_eq!(
        proof.undo_entries()[0].change_set_id,
        proof.undo_entries()[1].change_set_id
    );
    assert!(proof.usage().logical_bytes > 0); // root declared zero ledger bytes; this proves STRUCTURE only.
    assert_eq!(proof.unresolved().effects.len(), 1);
    let (source, reference, _) = forest(0, 0);
    let value: HistorySequenceRootV1 = decode_payload(
        &source.objects[reference.object()],
        reference.object(),
        PayloadCodecLimitsV1::default(),
    )
    .unwrap();
    rejects(&value, |v| {
        v["declared_accounting"]["shared_live_baseline_bytes"] = json!(u64::MAX)
    });
    rejects(&value, |v| v["undo"]["declared_count"] = json!(u64::MAX));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn local_node_root_headers_and_declared_stats_remain_strict() {
    let (source, reference, _) = forest(2, 0);
    let value: HistorySequenceRootV1 = decode_payload(
        &source.objects[reference.object()],
        reference.object(),
        PayloadCodecLimitsV1::default(),
    )
    .unwrap();
    rejects(&value, |v| v["header"]["role"] = json!("entry_with_origin"));
    rejects(&value, |v| v["redo"]["declared_count"] = json!(1));
    rejects(&value, |v| v["declared_accounting"]["entries"] = json!(0));
    rejects(&value, |v| {
        v["declared_accounting"]["policy_version"] = json!(2)
    });
    let node_ref = value.undo.node.as_ref().unwrap();
    let node: HistorySequenceNodeV1 = decode_payload(
        &source.objects[node_ref.object()],
        node_ref.object(),
        PayloadCodecLimitsV1::default(),
    )
    .unwrap();
    rejects(&node, |v| v["declared_height"] = json!(u16::MAX));
    rejects(&node, |v| v["declared_count"] = json!(0));
    rejects(&node, |v| v["node"]["kind"] = json!("linked_stack_v1"));
    rejects(&node, |v| {
        v["node"].as_object_mut().unwrap().remove("right");
    });
    rejects(&node, |v| {
        v["node"]["left"]["project"] = json!(id::<ProjectId>(7_400_001))
    });
    assert!(
        serde_json::from_value::<old::HistoryRootRef>(
            serde_json::to_value(reference.object()).unwrap()
        )
        .is_err()
    );
    let a = encode_payload(&entry(0), PayloadCodecLimitsV1::default()).unwrap();
    let mut rebased = entry(0);
    rebased.publication_context = old::PublicationContextRef::new(old::ObjectRef {
        blob: BlobId::for_bytes(b"new context"),
        logical_length: 11,
        ..context().object().clone()
    })
    .unwrap();
    let b = encode_payload(&rebased, PayloadCodecLimitsV1::default()).unwrap();
    assert_eq!(entry(0).change_set_id, rebased.change_set_id);
    assert_ne!(a.reference.blob, b.reference.blob);
    assert!(
        decode_payload::<EntryWithOriginV1>(
            &b.bytes,
            &a.reference,
            PayloadCodecLimitsV1::default()
        )
        .is_err()
    );
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn aggregate_near_byte_limit_stops_lexical_scan_before_later_error() {
    let (mut source, reference, heads) = forest(0, 0);
    let full = verify_sequence_structure(
        project(),
        &reference,
        &heads,
        &mut source,
        StructureResolveBudgetV1::default(),
    )
    .unwrap();
    let exact_work = full.usage().work;
    let bytes = reference.object().logical_length;
    assert!(exact_work > bytes + 1);

    let mut near = source.objects.clone();
    let mut source = MemorySource {
        objects: near.clone(),
        reads: 0,
    };
    let low = StructureResolveBudgetV1 {
        max_work: bytes + 1,
        ..StructureResolveBudgetV1::default()
    };
    // The extent was affordable and was read once. Distinguish the scanner's
    // existing "work" error from the old full-scan-then-"aggregate work" error.
    assert!(matches!(
        verify_sequence_structure(project(), &reference, &heads, &mut source, low),
        Err(PayloadError::Budget("work"))
    ));
    assert_eq!(source.reads, 1);

    let mut source = MemorySource {
        objects: near.clone(),
        reads: 0,
    };
    let one_short = StructureResolveBudgetV1 {
        max_work: exact_work - 1,
        ..StructureResolveBudgetV1::default()
    };
    assert!(matches!(
        verify_sequence_structure(project(), &reference, &heads, &mut source, one_short),
        Err(PayloadError::Budget("work"))
    ));
    let mut source = MemorySource {
        objects: near.clone(),
        reads: 0,
    };
    let enough = StructureResolveBudgetV1 {
        max_work: exact_work,
        ..StructureResolveBudgetV1::default()
    };
    let accepted =
        verify_sequence_structure(project(), &reference, &heads, &mut source, enough).unwrap();
    assert_eq!(accepted.usage().work, exact_work);

    // A later malformed string is a defined witness for early termination:
    // the old full per-object scan reaches "unterminated string" first, whereas
    // the aggregate-capped scanner must stop on the second lexical token.
    let mut malformed = near.remove(reference.object()).unwrap();
    assert_eq!(malformed.pop(), Some(b'}'));
    malformed.extend_from_slice(b",\"late\":\"unterminated");
    let bad = PayloadObjectRefV1 {
        blob: BlobId::for_bytes(&malformed),
        logical_length: malformed.len() as u64,
        ..reference.object().clone()
    };
    let bad = HistorySequenceRootRefV1::new(bad).unwrap();
    let mut source = MemorySource::default();
    source.objects.insert(bad.object().clone(), malformed);
    let low = StructureResolveBudgetV1 {
        max_work: bad.object().logical_length + 1,
        ..StructureResolveBudgetV1::default()
    };
    assert!(matches!(
        verify_sequence_structure(project(), &bad, &heads, &mut source, low),
        Err(PayloadError::Budget("work"))
    ));
    assert_eq!(source.reads, 1);
}
