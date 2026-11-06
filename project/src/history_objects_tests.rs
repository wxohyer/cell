use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use serde_json::{Value, json};

fn project(seed: u64) -> ProjectId {
    SequenceIdGenerator::new(u128::from(seed)).generate()
}
fn cursor(seq: u64) -> AuthorCursor {
    AuthorCursor {
        session: SequenceIdGenerator::new(200).generate(),
        seq,
    }
}
fn reference(role: ObjectRole, label: &[u8]) -> ObjectRef {
    ObjectRef {
        role,
        schema_version: role.schema_version(),
        project: project(100),
        blob: BlobId::for_bytes(label),
        logical_length: label.len() as u64,
    }
}
fn context() -> PublicationContextRef {
    PublicationContextRef::new(reference(ObjectRole::PublicationContext, b"context")).unwrap()
}
fn history(label: &[u8]) -> HistoryRootRef {
    HistoryRootRef::new(reference(ObjectRole::HistoryRoot, label)).unwrap()
}
fn entry() -> EntryRecord {
    EntryRecord {
        header: ObjectHeader::new(project(100), ObjectRole::Entry),
        command_id: SequenceIdGenerator::new(300).generate(),
        change_set_id: SequenceIdGenerator::new(400).generate(),
        effect: EffectRef::new(reference(ObjectRole::Effect, b"effect")).unwrap(),
        publication_context: context(),
        affected_owners: vec![OwnerIdentity {
            project: project(100),
            asset: SequenceIdGenerator::new(500).generate(),
        }],
    }
}
fn entry_ref() -> EntryRef {
    EntryRef::new(encode(&entry(), CodecLimits::default()).unwrap().reference).unwrap()
}
fn node_ref(label: &[u8]) -> StackNodeRef {
    StackNodeRef::new(reference(ObjectRole::StackNode, label)).unwrap()
}
fn baseline() -> PublishedBaseline {
    PublishedBaseline {
        project: project(100),
        head_schema_version: 1,
        head_blob: BlobId::for_bytes(b"exact legacy Head"),
        head_logical_length: 17,
        generation: 7,
    }
}
fn body() -> BodyRef {
    BodyRef::LegacyBlob {
        schema_version: 1,
        owner: entry().affected_owners[0],
        domain: DomainSchema {
            codec: "cell.ui.author".into(),
            schema_version: 1,
        },
        blob: BlobId::for_bytes(b"complete body"),
        logical_length: 13,
        declared_source: DeclaredBodySource {
            position: BodySourcePosition::Author {
                baseline: baseline(),
                cursor: cursor(5),
            },
            dependencies: vec![],
        },
    }
}
fn effect() -> EffectRecord {
    EffectRecord {
        header: ObjectHeader::new(project(100), ObjectRole::Effect),
        forward_effect: reference(ObjectRole::ForwardEffect, b"forward"),
        reverse_effect: reference(ObjectRole::ReverseEffect, b"reverse"),
        forward_diff: reference(ObjectRole::SemanticDiff, b"forward diff"),
        reverse_diff: reference(ObjectRole::SemanticDiff, b"reverse diff"),
        authorization_requirements: reference(
            ObjectRole::AuthorizationRequirements,
            b"requirements",
        ),
        bodies: vec![body()],
        required_objects: vec![reference(ObjectRole::ForwardEffect, b"required")],
    }
}
fn root() -> HistoryRoot {
    HistoryRoot {
        header: ObjectHeader::new(project(100), ObjectRole::HistoryRoot),
        undo: StackHead {
            node: Some(node_ref(b"undo")),
            count: 1,
        },
        redo: StackHead {
            node: None,
            count: 0,
        },
        branch: SequenceIdGenerator::new(600).generate(),
        position: cursor(5),
        publication_context: context(),
        accounting: ClosureAccounting {
            policy_version: 1,
            entries: 1,
            unique_objects: 8,
            closure_logical_bytes: 1200,
            shared_live_baseline_bytes: 200,
            charged_logical_bytes: 1000,
        },
    }
}
fn author_roots() -> AuthorRootSet {
    AuthorRootSet {
        header: ObjectHeader::new(project(100), ObjectRole::AuthorRootSet),
        catalog: reference(
            ObjectRole::CatalogState,
            b"catalog includes folders and tombstones",
        ),
        session_metadata: reference(ObjectRole::SessionState, b"session"),
        project_settings: reference(ObjectRole::SettingsState, b"settings"),
        owners: vec![body()],
    }
}
fn descriptor() -> RootDescriptor {
    RootDescriptor {
        header: ObjectHeader::new(project(100), ObjectRole::RootDescriptor),
        published: baseline(),
        author_roots: AuthorRootSetRef::new(reference(ObjectRole::AuthorRootSet, b"all authors"))
            .unwrap(),
        cursor: cursor(5),
        saved_through: cursor(3),
        history: history(b"history5"),
        publication_context: context(),
        recovery_epoch: SequenceIdGenerator::new(700).generate(),
        covered_sequence: 8,
        result_index: reference(ObjectRole::ResultIndex, b"dedup index"),
        provenance: ValidationProvenance {
            schema_set: BlobId::for_bytes(b"schemas"),
            validator: "project-validator".into(),
            validator_version: 1,
            policy_version: 1,
            dependency_set: BlobId::for_bytes(b"dependencies"),
            dependencies: vec![],
        },
    }
}
fn wal(sequence: u64) -> WalFrameV2 {
    WalFrameV2 {
        header: ObjectHeader::new(project(100), ObjectRole::WalFrame),
        epoch: descriptor().recovery_epoch,
        sequence,
        baseline: baseline(),
        request: RequestBinding {
            project: project(100),
            principal: SequenceIdGenerator::new(800).generate(),
            scope: SequenceIdGenerator::new(900).generate(),
            command_id: entry().command_id,
            operation_schema: DomainSchema {
                codec: "project.execute".into(),
                schema_version: 1,
            },
            original_baseline_and_parameters: BlobId::for_bytes(b"request baseline and parameters"),
        },
        before: cursor(5),
        after: cursor(6),
        history_before: history(b"history5"),
        history_after: history(b"history6"),
        action: WalAction::Execute { entry: entry_ref() },
        new_objects: vec![entry_ref().object().clone()],
        declared_new_logical_bytes: 4000,
    }
}
fn roundtrip<T: HistoryObject + std::fmt::Debug + PartialEq>(value: T) {
    let limits = CodecLimits::default();
    let first = encode(&value, limits).unwrap();
    assert_eq!(first, encode(&value, limits).unwrap());
    assert_eq!(first.reference.blob, BlobId::for_bytes(&first.bytes));
    assert_eq!(
        decode::<T>(&first.bytes, &first.reference, limits).unwrap(),
        value
    );
}
fn decode_raw<T: HistoryObject>(bytes: &[u8]) -> Result<T, CodecError> {
    let expected = ObjectRef {
        role: T::ROLE,
        schema_version: T::ROLE.schema_version(),
        project: project(100),
        blob: BlobId::for_bytes(bytes),
        logical_length: bytes.len() as u64,
    };
    decode(bytes, &expected, CodecLimits::default())
}
fn rejects_mutation<T: HistoryObject>(value: &T, mutate: impl FnOnce(&mut Value)) {
    let mut json = serde_json::to_value(value).unwrap();
    mutate(&mut json);
    assert!(decode_raw::<T>(&serde_json::to_vec(&json).unwrap()).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn deterministic_roundtrip_all_contract_families_and_actions() {
    roundtrip(entry());
    roundtrip(effect());
    roundtrip(StackNode {
        header: ObjectHeader::new(project(100), ObjectRole::StackNode),
        entry: entry_ref(),
        previous: None,
    });
    roundtrip(root());
    roundtrip(author_roots());
    roundtrip(PublicationContext {
        header: ObjectHeader::new(project(100), ObjectRole::PublicationContext),
        published: baseline(),
        saved_through: cursor(3),
    });
    roundtrip(descriptor());
    roundtrip(wal(9));
    for action in [
        WalAction::Undo {
            entry: entry_ref(),
            expected_stack_head: node_ref(b"undo"),
        },
        WalAction::Redo {
            entry: entry_ref(),
            expected_stack_head: node_ref(b"redo"),
        },
    ] {
        let mut frame = wal(9);
        frame.action = action;
        roundtrip(frame);
    }
    let mut checkpoint = wal(9);
    checkpoint.action = WalAction::Checkpoint {
        descriptor: RootDescriptorRef::new(
            encode(&descriptor(), CodecLimits::default())
                .unwrap()
                .reference,
        )
        .unwrap(),
        covered_sequence: 8,
    };
    checkpoint.after = checkpoint.before;
    checkpoint.history_after = checkpoint.history_before.clone();
    roundtrip(checkpoint);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn strict_unknown_missing_duplicate_and_nullable_fields() {
    let value = serde_json::to_value(entry()).unwrap();
    for key in value.as_object().unwrap().keys() {
        rejects_mutation(&entry(), |v| {
            v.as_object_mut().unwrap().remove(key);
        });
        let mut raw = serde_json::to_string(&entry()).unwrap();
        raw.pop();
        raw.push_str(&format!(",\"{key}\":{}}}", value[key]));
        assert!(
            decode_raw::<EntryRecord>(raw.as_bytes()).is_err(),
            "duplicate {key}"
        );
    }
    rejects_mutation(&entry(), |v| v["unexpected"] = json!(1));
    rejects_mutation(&entry(), |v| v["header"]["unknown"] = json!(false));
    rejects_mutation(&entry(), |v| {
        v["header"]
            .as_object_mut()
            .unwrap()
            .remove("schema_version");
    });
    rejects_mutation(&entry(), |v| v["header"]["schema_version"] = json!(2));
    rejects_mutation(&entry(), |v| v["header"]["role"] = json!("effect"));
    rejects_mutation(&entry(), |v| {
        v["header"]["role"] = json!("unknown_future_role")
    });
    let node = StackNode {
        header: ObjectHeader::new(project(100), ObjectRole::StackNode),
        entry: entry_ref(),
        previous: None,
    };
    roundtrip(node.clone()); // explicit null is accepted
    rejects_mutation(&node, |v| {
        v.as_object_mut().unwrap().remove("previous");
    });
    let mut duplicate_null = serde_json::to_string(&node).unwrap();
    duplicate_null.pop();
    duplicate_null.push_str(",\"previous\":null}");
    assert!(decode_raw::<StackNode>(duplicate_null.as_bytes()).is_err());
    rejects_mutation(&root(), |v| {
        v["redo"].as_object_mut().unwrap().remove("node");
    });
    rejects_mutation(&effect(), |v| {
        v["bodies"][0]["kind"] = json!("chunked_document_root")
    });
    rejects_mutation(&effect(), |v| v["bodies"][0]["extra"] = json!(true));
    rejects_mutation(&wal(9), |v| v["action"]["kind"] = json!("history_seed"));
    rejects_mutation(&wal(9), |v| v["history_seed"] = json!([]));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn immutable_entry_identity_hashes_original_bytes_and_rebase_creates_new_id() {
    let original = encode(&entry(), CodecLimits::default()).unwrap();
    let original_ref = EntryRef::new(original.reference.clone()).unwrap();
    assert_eq!(original_ref.id().blob(), original.reference.blob);
    let mut rebased = entry();
    rebased.publication_context = PublicationContextRef::new(reference(
        ObjectRole::PublicationContext,
        b"rebased context",
    ))
    .unwrap();
    let changed = encode(&rebased, CodecLimits::default()).unwrap();
    assert_eq!(rebased.command_id, entry().command_id);
    assert_eq!(rebased.change_set_id, entry().change_set_id);
    assert_eq!(rebased.effect, entry().effect);
    assert_ne!(
        EntryRef::new(changed.reference.clone()).unwrap().id(),
        original_ref.id()
    );
    assert!(matches!(
        decode::<EntryRecord>(&changed.bytes, &original.reference, CodecLimits::default()),
        Err(CodecError::Identity)
    ));
    let pretty = serde_json::to_vec_pretty(&entry()).unwrap();
    assert_ne!(BlobId::for_bytes(&pretty), original.reference.blob);
    assert!(decode::<EntryRecord>(&pretty, &original.reference, CodecLimits::default()).is_err());
    assert_eq!(decode_raw::<EntryRecord>(&pretty).unwrap(), entry());
    let mut owner_changed = entry();
    owner_changed.header.project = project(101);
    let mut changed_effect = owner_changed.effect.object().clone();
    changed_effect.project = project(101);
    owner_changed.effect = EffectRef::new(changed_effect).unwrap();
    let mut changed_context = owner_changed.publication_context.object().clone();
    changed_context.project = project(101);
    owner_changed.publication_context = PublicationContextRef::new(changed_context).unwrap();
    owner_changed.affected_owners[0].project = project(101);
    assert_ne!(
        encode(&owner_changed, CodecLimits::default())
            .unwrap()
            .reference
            .blob,
        original.reference.blob
    );
    let json = String::from_utf8(original.bytes).unwrap();
    assert!(!json.contains("entry_id"));
    assert!(!json.contains("previous"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn refs_reject_wrong_owner_role_schema_digest_and_logical_length() {
    rejects_mutation(&entry(), |v| v["effect"]["project"] = json!(project(101)));
    rejects_mutation(&entry(), |v| v["effect"]["role"] = json!("history_root"));
    rejects_mutation(&entry(), |v| v["effect"]["schema_version"] = json!(2));
    rejects_mutation(&entry(), |v| v["effect"]["logical_length"] = json!(0));
    rejects_mutation(&entry(), |v| {
        v["effect"]["logical_length"] = json!(u64::MAX)
    });
    rejects_mutation(&entry(), |v| {
        v["affected_owners"][0]["project"] = json!(project(101))
    });
    rejects_mutation(&entry(), |v| {
        let duplicate = v["affected_owners"][0].clone();
        v["affected_owners"].as_array_mut().unwrap().push(duplicate);
    });
    rejects_mutation(&effect(), |v| {
        v["bodies"][0]["owner"]["project"] = json!(project(101))
    });
    rejects_mutation(&effect(), |v| v["bodies"][0]["schema_version"] = json!(2));
    rejects_mutation(&effect(), |v| {
        v["bodies"][0]["domain"]["schema_version"] = json!(0)
    });
    rejects_mutation(&effect(), |v| {
        v["bodies"][0]["declared_source"]["position"]["baseline"]["project"] = json!(project(101))
    });
    rejects_mutation(&effect(), |v| {
        v["bodies"][0]["declared_source"]["position"]["baseline"]["head_schema_version"] = json!(3)
    });
    rejects_mutation(&effect(), |v| {
        v["forward_effect"]["role"] = json!("reverse_effect")
    });
    let original = encode(&entry(), CodecLimits::default()).unwrap();
    let mut wrong = original.reference.clone();
    wrong.blob = BlobId::for_bytes(b"wrong");
    assert!(matches!(
        decode::<EntryRecord>(&original.bytes, &wrong, CodecLimits::default()),
        Err(CodecError::Identity)
    ));
    wrong = original.reference.clone();
    wrong.logical_length += 1;
    assert!(matches!(
        decode::<EntryRecord>(&original.bytes, &wrong, CodecLimits::default()),
        Err(CodecError::Identity)
    ));
    wrong = original.reference.clone();
    wrong.project = project(101);
    assert!(decode::<EntryRecord>(&original.bytes, &wrong, CodecLimits::default()).is_err());
    assert!(EntryRef::new(reference(ObjectRole::Effect, b"not an entry")).is_err());
    assert!(body().verify_legacy_bytes(b"complete body", 1024).is_ok());
    assert!(matches!(
        body().verify_legacy_bytes(b"complete body", 1),
        Err(CodecError::Budget("logical bytes"))
    ));
    assert!(matches!(
        body().verify_legacy_bytes(b"different body", 1024),
        Err(CodecError::Identity)
    ));
    let mut wrong_body = body();
    let BodyRef::LegacyBlob { logical_length, .. } = &mut wrong_body;
    *logical_length = 1;
    assert!(matches!(
        wrong_body.verify_legacy_bytes(b"complete body", 1024),
        Err(CodecError::Identity)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn decoding_budgets_precede_json_allocation_and_digest_work() {
    let encoded = encode(&entry(), CodecLimits::default()).unwrap();
    for limits in [
        CodecLimits {
            bytes: 16,
            ..CodecLimits::default()
        },
        CodecLimits {
            depth: 1,
            ..CodecLimits::default()
        },
        CodecLimits {
            items: 1,
            ..CodecLimits::default()
        },
        CodecLimits {
            work: 1,
            ..CodecLimits::default()
        },
        CodecLimits {
            string_bytes: 1,
            ..CodecLimits::default()
        },
    ] {
        assert!(matches!(
            decode::<EntryRecord>(&encoded.bytes, &encoded.reference, limits),
            Err(CodecError::Budget(_))
        ));
    }
    let mut oversized = encoded.bytes.clone();
    oversized.resize(MAX_CODEC_BYTES as usize + 1, b' ');
    assert!(matches!(
        decode::<EntryRecord>(&oversized, &encoded.reference, CodecLimits::default()),
        Err(CodecError::Budget("bytes"))
    ));
    let mut many = effect();
    many.required_objects
        .push(reference(ObjectRole::ReverseEffect, b"another"));
    let encoded = encode(&many, CodecLimits::default()).unwrap();
    assert!(matches!(
        decode::<EffectRecord>(
            &encoded.bytes,
            &encoded.reference,
            CodecLimits {
                references: 1,
                ..CodecLimits::default()
            }
        ),
        Err(CodecError::Budget("references"))
    ));
    let mut writer_limits = CodecLimits::default();
    writer_limits.bytes = 100;
    assert!(matches!(
        encode(&entry(), writer_limits),
        Err(CodecError::Budget("encoded bytes"))
    ));
    assert!(
        encode(
            &entry(),
            CodecLimits {
                bytes: u64::MAX,
                ..CodecLimits::default()
            }
        )
        .is_err()
    );
    assert!(
        encode(
            &entry(),
            CodecLimits {
                depth: u32::MAX,
                ..CodecLimits::default()
            }
        )
        .is_err()
    );
    assert!(decode_raw::<EntryRecord>(br#"{"x":"unterminated}"#).is_err());
    assert!(decode_raw::<EntryRecord>(&[b'['; 65]).is_err());
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn stack_root_counts_accounting_and_savedthrough_local_invariants() {
    rejects_mutation(&root(), |v| v["undo"]["count"] = json!(0));
    rejects_mutation(&root(), |v| v["redo"]["count"] = json!(1));
    rejects_mutation(&root(), |v| v["undo"]["count"] = json!(1001));
    let mut combined = root();
    combined.redo = StackHead {
        node: Some(node_ref(b"redo")),
        count: 1000,
    };
    combined.accounting.entries = 1001;
    assert!(combined.validate_shape(CodecLimits::default()).is_err());
    let mut same = root();
    same.redo = same.undo.clone();
    same.accounting.entries = 2;
    assert!(same.validate_shape(CodecLimits::default()).is_err());
    rejects_mutation(&root(), |v| v["accounting"]["policy_version"] = json!(2));
    rejects_mutation(&root(), |v| v["accounting"]["entries"] = json!(2));
    rejects_mutation(&root(), |v| {
        v["accounting"]["shared_live_baseline_bytes"] = json!(1201)
    });
    rejects_mutation(&root(), |v| {
        v["accounting"]["charged_logical_bytes"] = json!(999)
    });
    let mut huge = root();
    huge.accounting.closure_logical_bytes = HISTORY_MAX_LOGICAL_BYTES + 1;
    huge.accounting.shared_live_baseline_bytes = 0;
    huge.accounting.charged_logical_bytes = huge.accounting.closure_logical_bytes;
    assert!(huge.validate_shape(CodecLimits::default()).is_err());
    rejects_mutation(&descriptor(), |v| v["saved_through"]["seq"] = json!(6));
    rejects_mutation(&descriptor(), |v| {
        v["saved_through"]["session"] =
            json!(SequenceIdGenerator::new(201).generate::<ProjectEditSessionId>())
    });
    rejects_mutation(&descriptor(), |v| {
        v["author_roots"]["project"] = json!(project(101))
    });
    rejects_mutation(&author_roots(), |v| {
        v.as_object_mut().unwrap().remove("catalog");
    });
    rejects_mutation(&author_roots(), |v| {
        v.as_object_mut().unwrap().remove("project_settings");
    });
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn wal_wire_layout_integrity_every_truncation_and_no_seed() {
    let limits = CodecLimits::default();
    let frame = wal(9);
    let bytes = encode_wal_frame(&frame, limits).unwrap();
    assert_eq!(&bytes[..8], b"CELLWAL1");
    assert_eq!(
        u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize,
        bytes.len() - 20
    );
    let mut crc = crc32fast::Hasher::new();
    crc.update(&bytes[..16]);
    crc.update(&bytes[20..]);
    assert_eq!(
        u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
        crc.finalize()
    );
    assert_eq!(
        decode_wal_frame(&bytes, project(100), limits).unwrap(),
        frame
    );
    assert_eq!(bytes, encode_wal_frame(&frame, limits).unwrap());
    for len in 0..bytes.len() {
        assert!(
            decode_wal_frame(&bytes[..len], project(100), limits).is_err(),
            "truncation {len}"
        );
    }
    for position in [0, 7, 8, 15, 16, 19, 20, bytes.len() - 1] {
        let mut corrupt = bytes.clone();
        corrupt[position] ^= 1;
        assert!(
            decode_wal_frame(&corrupt, project(100), limits).is_err(),
            "corruption {position}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(decode_wal_frame(&trailing, project(100), limits).is_err());
    let mut old_magic = bytes.clone();
    old_magic[..8].copy_from_slice(b"CELLRCB1");
    assert!(decode_wal_frame(&old_magic, project(100), limits).is_err());
    let mut overflow = bytes.clone();
    overflow[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(decode_wal_frame(&overflow, project(100), limits).is_err());
    assert!(decode_wal_frame(&bytes, project(101), limits).is_err());
    let body = std::str::from_utf8(&bytes[20..]).unwrap();
    for absent in [
        "history_seed",
        "operations",
        "working_copy",
        "complete body",
    ] {
        assert!(!body.contains(absent));
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn wal_sequence_epoch_baseline_cursor_and_checkpoint_coordinates() {
    let limits = CodecLimits::default();
    let first = wal(9);
    assert!(validate_checkpoint_successor(&descriptor(), &first, limits).is_ok());
    let mut next = wal(10);
    next.before = first.after;
    next.after = cursor(7);
    next.history_before = first.history_after.clone();
    next.history_after = history(b"history7");
    assert!(validate_wal_successor(&first, &next, limits).is_ok());
    let mut bad = next.clone();
    bad.sequence = 11;
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.sequence = first.sequence;
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.epoch = SequenceIdGenerator::new(701).generate();
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.baseline.head_blob = BlobId::for_bytes(b"other head");
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.history_before = history(b"wrong root");
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.before = cursor(8);
    bad.after = cursor(9);
    assert!(validate_wal_successor(&first, &bad, limits).is_err());
    bad = next.clone();
    bad.before.seq = u64::MAX;
    assert!(matches!(
        bad.validate_shape(limits),
        Err(CodecError::Overflow)
    ));
    let mut max_checkpoint = descriptor();
    max_checkpoint.covered_sequence = u64::MAX;
    assert!(matches!(
        validate_checkpoint_successor(&max_checkpoint, &first, limits),
        Err(CodecError::Overflow)
    ));
    let mut max_previous = first.clone();
    max_previous.sequence = u64::MAX;
    assert!(matches!(
        validate_wal_successor(&max_previous, &next, limits),
        Err(CodecError::Overflow)
    ));
    rejects_mutation(&first, |v| v["header"]["schema_version"] = json!(2));
    rejects_mutation(&first, |v| v["sequence"] = json!(0));
    rejects_mutation(&first, |v| v["request"]["project"] = json!(project(101)));
    rejects_mutation(&first, |v| {
        v["declared_new_logical_bytes"] = json!(WAL_MAX_UNCOVERED_LOGICAL_BYTES + 1)
    });
    let mut checkpoint = first;
    checkpoint.action = WalAction::Checkpoint {
        descriptor: RootDescriptorRef::new(reference(ObjectRole::RootDescriptor, b"checkpoint"))
            .unwrap(),
        covered_sequence: 8,
    };
    assert!(checkpoint.validate_shape(limits).is_err()); // advances cursor
    checkpoint.after = checkpoint.before;
    assert!(checkpoint.validate_shape(limits).is_err()); // changes history
    checkpoint.history_after = checkpoint.history_before.clone();
    assert!(checkpoint.validate_shape(limits).is_ok());
    checkpoint.action = WalAction::Checkpoint {
        descriptor: RootDescriptorRef::new(reference(ObjectRole::RootDescriptor, b"checkpoint"))
            .unwrap(),
        covered_sequence: u64::MAX,
    };
    assert!(matches!(
        checkpoint.validate_shape(limits),
        Err(CodecError::Overflow)
    ));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn shape_checks_explicitly_do_not_prove_closure_or_authorization() {
    // This intentionally absent entry and impossible count can pass local shape.
    // A resolver MUST reject absence/cycles/counts/double live entries/forged
    // accounting/provenance/unauthorized dependencies before installing a root.
    let mut declaration = root();
    declaration.undo.count = 999;
    declaration.accounting.entries = 999;
    declaration.accounting.closure_logical_bytes = 0;
    declaration.accounting.shared_live_baseline_bytes = 0;
    declaration.accounting.charged_logical_bytes = 0;
    assert!(declaration.validate_shape(CodecLimits::default()).is_ok());
    let encoded = encode(&declaration, CodecLimits::default()).unwrap();
    assert!(
        decode::<HistoryRoot>(&encoded.bytes, &encoded.reference, CodecLimits::default()).is_ok()
    );
    let mut same_logical_id = entry();
    same_logical_id.effect =
        EffectRef::new(reference(ObjectRole::Effect, b"different effect")).unwrap();
    let original = encode(&entry(), CodecLimits::default()).unwrap();
    let changed = encode(&same_logical_id, CodecLimits::default()).unwrap();
    assert_ne!(original.reference.blob, changed.reference.blob);
    // Scope/Principal binding and Pending/Unknown retention are resolver/kernel
    // contracts; there is no TTL or safe-to-reexecute inference in this codec.
    assert_eq!(TERMINAL_DETAIL_MAX_AGE_SECONDS, 604_800);
    assert_eq!(HISTORY_MAX_ENTRIES, 1000);
    let mut large_declaration = body();
    let BodyRef::LegacyBlob { logical_length, .. } = &mut large_declaration;
    *logical_length = 100 * 1024 * 1024;
    // Shape admits the declaration only; current author capacity is unchanged,
    // no body was read, no domain validation or closure budget was proved.
    assert!(
        large_declaration
            .validate(project(100), CodecLimits::default())
            .is_ok()
    );
    assert!(
        large_declaration
            .verify_legacy_bytes(b"complete body", 1024)
            .is_err()
    );
}
