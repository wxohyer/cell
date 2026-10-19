use std::collections::BTreeSet;

use cell_release::*;
use cell_storage::{ByteRange, OperationContext};
use db::BlobId;

fn key() -> ResourceKey {
    ResourceKey {
        source_project: "project:00000000-0000-0000-0000-000000000001"
            .parse()
            .unwrap(),
        asset: "asset:00000000-0000-0000-0000-000000000002"
            .parse()
            .unwrap(),
        revision: "revision:00000000-0000-0000-0000-000000000003"
            .parse()
            .unwrap(),
    }
}

fn manifest() -> Manifest {
    let codec = DomainCodec {
        id: "cell.blueprint.runtime".into(),
        version: 1,
    };
    Manifest {
        schema_id: MANIFEST_SCHEMA_ID.into(),
        schema_version: MANIFEST_SCHEMA_VERSION,
        content_id: BlobId::for_bytes(b"placeholder"),
        application: Application {
            id: key().source_project,
            title: "Golden".into(),
            entry_resource: key(),
            window_defaults: None,
        },
        runtime_contract: RuntimeContract {
            program_abi: 1,
            required_domain_codecs: vec![codec.clone()],
            required_host_specs: vec![],
            exact_function_implementations: vec![],
            required_capabilities: vec![],
        },
        target_profiles: vec![TargetProfile {
            id: "portable".into(),
            required_capabilities: vec![],
            resource_formats: vec![],
        }],
        resources: vec![ResourceRecord {
            key: key(),
            kind: "blueprint".into(),
            domain_codec: codec,
            runtime_descriptor_chunk: "program".into(),
            behavior: None,
            constructor_bindings: vec![],
            dependencies: vec![],
            variants: vec![],
        }],
        dynamic_resource_sets: vec![],
        startup_set: vec![key()],
        chunks: vec![],
        optional_symbols: vec![],
        license_chunks: vec![],
    }
}

fn program(codec: ChunkCodec) -> ChunkInput {
    ChunkInput {
        id: "program".into(),
        role: ChunkRole::RuntimeDescriptor,
        codec,
        bytes: b"{\"entry\":\"tick\",\"version\":1}".to_vec(),
    }
}

fn package() -> Vec<u8> {
    encode_package(
        manifest(),
        vec![program(ChunkCodec::None)],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

fn index(bytes: &[u8]) -> ReleaseIndex {
    ReleaseReader::open(
        SliceSource(bytes),
        0,
        bytes.len() as u64,
        ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
    .index()
    .clone()
}

/// Intentionally bypass the production writer, retaining physical chunk bytes.
/// Edits get a valid physical SHA-256 but keep whatever logical id the test set.
fn rewrite(bytes: &[u8], change: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let old_header = Header::decode(&bytes[..HEADER_LENGTH], &ReaderLimits::default()).unwrap();
    let old_end = HEADER_LENGTH + old_header.manifest_length as usize;
    let mut value: serde_json::Value =
        serde_json::from_slice(&bytes[HEADER_LENGTH..old_end]).unwrap();
    change(&mut value);
    let new_manifest = serde_json::to_vec(&value).unwrap();
    let header = Header {
        manifest_length: new_manifest.len() as u64,
        manifest_sha256: BlobId::for_bytes(&new_manifest),
        ..old_header
    };
    let mut result = bytes.to_vec();
    if result.len() < HEADER_LENGTH + new_manifest.len() {
        result.resize(HEADER_LENGTH + new_manifest.len(), 0);
    }
    result[..HEADER_LENGTH].copy_from_slice(&header.encode());
    result[HEADER_LENGTH..HEADER_LENGTH + new_manifest.len()].copy_from_slice(&new_manifest);
    result
}

#[test]
fn exact_header_layout_and_independent_golden_content_id() {
    let bytes = package();
    assert_eq!(&bytes[..8], b"CELLAPP\0");
    assert_eq!(&bytes[8..16], &[1, 0, 0, 0, 80, 0, 0, 0]);
    assert_eq!(
        u64::from_le_bytes(bytes[16..24].try_into().unwrap()),
        bytes.len() as u64
    );
    assert_eq!(&bytes[24..32], &80u64.to_le_bytes());
    assert_eq!(&bytes[72..80], &[0; 8]);
    let parsed = index(&bytes);
    assert_eq!(
        parsed.manifest.content_id.hex(),
        "9eef7b3006ed95fdcff61eba33685d2ff97e484905edb906aa29a6abe249de54"
    );
    assert_eq!(
        BlobId::for_bytes(include_bytes!("fixtures/minimal-logical-projection.json")),
        parsed.manifest.content_id
    );
    assert_eq!(&bytes[40..72], parsed.header.manifest_sha256.as_bytes());
}

#[test]
fn compression_symbols_renumbering_order_and_nonzero_shell_preserve_identity() {
    let plain = package();
    let expected = index(&plain).manifest.content_id;
    let mut metadata = manifest();
    metadata.optional_symbols.push("debug".into());
    metadata.resources[0].runtime_descriptor_chunk = "renamed".into();
    let mut renamed = program(ChunkCodec::Deflate);
    renamed.id = "renamed".into();
    let packed = encode_package(
        metadata,
        vec![
            ChunkInput {
                id: "debug".into(),
                role: ChunkRole::Symbols,
                codec: ChunkCodec::None,
                bytes: b"diagnostic names".to_vec(),
            },
            renamed,
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    assert_eq!(index(&packed).manifest.content_id, expected);
    let mut shell = vec![0x55; 257];
    shell.extend_from_slice(&packed);
    shell.extend_from_slice(b"outer shell footer");
    let reader = ReleaseReader::open(
        SliceSource(&shell),
        257,
        packed.len() as u64,
        ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    reader.verify_all(&OperationContext::default()).unwrap();
    assert_eq!(reader.index().manifest.content_id, expected);
    assert_eq!(
        &*reader
            .read_chunk("renamed", &OperationContext::default())
            .unwrap(),
        b"{\"entry\":\"tick\",\"version\":1}"
    );
}

#[test]
fn runtime_and_source_and_license_changes_alter_logical_identity() {
    let original = index(&package()).manifest;
    let expected = original.compute_content_id().unwrap();
    let mut change = original.clone();
    change.application.title = "Other".into();
    assert_ne!(change.compute_content_id().unwrap(), expected);
    let mut change = original.clone();
    change.resources[0].key.revision = "revision:00000000-0000-0000-0000-000000000004"
        .parse()
        .unwrap();
    assert_ne!(change.compute_content_id().unwrap(), expected);
    let mut change = original.clone();
    change.chunks[0].decoded_sha256 = BlobId::for_bytes(b"different executable logic");
    assert_ne!(change.compute_content_id().unwrap(), expected);
    let mut change = manifest();
    change.license_chunks.push("license".into());
    let with_license = encode_package(
        change,
        vec![
            program(ChunkCodec::None),
            ChunkInput {
                id: "license".into(),
                role: ChunkRole::License,
                codec: ChunkCodec::None,
                bytes: b"required license".to_vec(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    assert_ne!(index(&with_license).manifest.content_id, expected);
}

#[test]
fn variants_and_payload_order_are_bound_to_resource_identity() {
    let mut metadata = manifest();
    metadata.resources[0].variants.push(ResourceVariant {
        id: "rgba".into(),
        target_profile: "portable".into(),
        requires: vec![],
        payload_chunks: vec!["a".into(), "b".into()],
        fallback_order: 0,
    });
    let inputs = vec![
        program(ChunkCodec::None),
        ChunkInput {
            id: "a".into(),
            role: ChunkRole::RuntimePayload,
            codec: ChunkCodec::None,
            bytes: b"first".to_vec(),
        },
        ChunkInput {
            id: "b".into(),
            role: ChunkRole::RuntimePayload,
            codec: ChunkCodec::None,
            bytes: b"second".to_vec(),
        },
    ];
    let bytes = encode_package(
        metadata,
        inputs,
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let mut changed = index(&bytes).manifest;
    let original = changed.content_id;
    changed.resources[0].variants[0].payload_chunks.reverse();
    assert_ne!(changed.compute_content_id().unwrap(), original);
    changed.resources[0].variants[0].payload_chunks.reverse();
    changed.resources[0].variants[0].target_profile = "another".into();
    assert_ne!(changed.compute_content_id().unwrap(), original);
}

#[test]
fn forged_logical_id_is_rejected_even_when_physical_hash_is_valid() {
    let forged = rewrite(&package(), |value| {
        value["content_id"] = serde_json::to_value(BlobId::for_bytes(b"forgery")).unwrap()
    });
    assert!(
        matches!(ReleaseReader::open(SliceSource(&forged), 0, forged.len() as u64, ReaderLimits::default(), &OperationContext::default()), Err(ReleaseError::Integrity(reason)) if reason == "logical content_id")
    );
}

#[test]
fn bad_hash_truncation_unknown_version_and_overflow_are_rejected() {
    let base = package();
    for length in [0, 7, 79, base.len() - 1] {
        assert!(
            ReleaseReader::open(
                SliceSource(&base[..length]),
                0,
                length as u64,
                ReaderLimits::default(),
                &OperationContext::default()
            )
            .is_err()
        );
    }
    let mut bad = base.clone();
    bad[8] = 2;
    assert!(matches!(
        Header::decode(&bad[..HEADER_LENGTH], &ReaderLimits::default()),
        Err(ReleaseError::UnsupportedFormat(_))
    ));
    let mut bad = base.clone();
    bad[40] ^= 1;
    assert!(matches!(
        ReleaseReader::open(
            SliceSource(&bad),
            0,
            bad.len() as u64,
            ReaderLimits::default(),
            &OperationContext::default()
        ),
        Err(ReleaseError::Integrity(_))
    ));
    let mut bad = base.clone();
    bad[32..40].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(Header::decode(&bad[..HEADER_LENGTH], &ReaderLimits::default()).is_err());
    assert!(
        ReleaseReader::open(
            SliceSource(&base),
            u64::MAX - 4,
            base.len() as u64,
            ReaderLimits::default(),
            &OperationContext::default()
        )
        .is_err()
    );
    let mut bad = base;
    bad[72] = 1;
    assert!(Header::decode(&bad[..HEADER_LENGTH], &ReaderLimits::default()).is_err());
}

#[test]
fn duplicate_json_unknown_fields_and_json_limits_are_enforced() {
    let bytes = package();
    let header = Header::decode(&bytes[..HEADER_LENGTH], &ReaderLimits::default()).unwrap();
    let manifest = &bytes[HEADER_LENGTH..HEADER_LENGTH + header.manifest_length as usize];
    let mut duplicate = b"{\"schema_version\":1,".to_vec();
    duplicate.extend_from_slice(&manifest[1..]);
    let header = Header {
        manifest_length: duplicate.len() as u64,
        manifest_sha256: BlobId::for_bytes(&duplicate),
        package_length: 2_000_000,
    };
    assert!(matches!(
        ReleaseIndex::decode(header, &duplicate, &ReaderLimits::default()),
        Err(ReleaseError::Json(_))
    ));
    let bad = rewrite(&bytes, |value| value["unexpected"] = true.into());
    assert!(
        ReleaseReader::open(
            SliceSource(&bad),
            0,
            bad.len() as u64,
            ReaderLimits::default(),
            &OperationContext::default()
        )
        .is_err()
    );
    let limits = ReaderLimits {
        max_json_depth: 2,
        ..ReaderLimits::default()
    };
    assert!(matches!(
        ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            limits,
            &OperationContext::default()
        ),
        Err(ReleaseError::BudgetExceeded(_))
    ));
    let limits = ReaderLimits {
        max_json_string_bytes: 4,
        ..ReaderLimits::default()
    };
    assert!(matches!(
        ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            limits,
            &OperationContext::default()
        ),
        Err(ReleaseError::BudgetExceeded(_))
    ));
    let limits = ReaderLimits {
        max_resources: 0,
        ..ReaderLimits::default()
    };
    assert!(
        ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            limits,
            &OperationContext::default()
        )
        .is_err()
    );
    let limits = ReaderLimits {
        max_package_bytes: u64::MAX,
        ..ReaderLimits::default()
    };
    assert!(Header::decode(&bytes[..HEADER_LENGTH], &limits).is_err());
}

#[test]
fn duplicate_identity_missing_reference_overlap_and_role_are_rejected() {
    let base = index(&package());
    let check = |metadata: Manifest| {
        metadata.validate(
            &ReaderLimits::default(),
            HEADER_LENGTH as u64 + base.header.manifest_length,
            base.header.package_length,
        )
    };
    let mut bad = base.manifest.clone();
    bad.resources.push(bad.resources[0].clone());
    assert!(check(bad).is_err());
    let mut bad = base.manifest.clone();
    bad.chunks.push(bad.chunks[0].clone());
    bad.chunks[1].id = "other".into();
    assert!(check(bad).is_err());
    let mut bad = base.manifest.clone();
    bad.resources[0].runtime_descriptor_chunk = "missing".into();
    assert!(check(bad).is_err());
    let mut bad = base.manifest.clone();
    bad.chunks[0].role = ChunkRole::Symbols;
    assert!(check(bad).is_err());
    let mut bad = base.manifest.clone();
    bad.chunks[0].offset = u64::MAX - 7;
    assert!(check(bad).is_err());
    let mut bad = base.manifest.clone();
    bad.startup_set.clear();
    assert!(check(bad).is_err());
}

#[test]
fn corrupted_payload_and_decompression_bomb_cannot_escape_budget() {
    let bytes = package();
    let mut corrupt = bytes.clone();
    corrupt[index(&bytes).manifest.chunks[0].offset as usize] ^= 1;
    let reader = ReleaseReader::open(
        SliceSource(&corrupt),
        0,
        corrupt.len() as u64,
        ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    assert!(matches!(
        reader.read_chunk("program", &OperationContext::default()),
        Err(ReleaseError::CorruptChunk { .. })
    ));
    assert_eq!(reader.payload_bytes_in_flight(), 0);
    let mut input = program(ChunkCodec::Deflate);
    input.bytes = vec![0; 100_000];
    let packed = encode_package(
        manifest(),
        vec![input],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let mut metadata = index(&packed).manifest;
    metadata.chunks[0].decoded_length = 10;
    metadata.content_id = metadata.compute_content_id().unwrap();
    let bomb = rewrite(&packed, |value| {
        *value = serde_json::to_value(metadata).unwrap()
    });
    let reader = ReleaseReader::open(
        SliceSource(&bomb),
        0,
        bomb.len() as u64,
        ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    assert!(matches!(
        reader.read_chunk("program", &OperationContext::default()),
        Err(ReleaseError::CorruptChunk { .. })
    ));
    assert_eq!(reader.payload_bytes_in_flight(), 0);
}

#[test]
fn retained_decoded_bytes_remain_charged_and_cancellation_releases_reservations() {
    let bytes = package();
    let length = index(&bytes).manifest.chunks[0].decoded_length;
    let limits = ReaderLimits {
        max_payload_bytes_in_flight: length,
        ..ReaderLimits::default()
    };
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        limits,
        &OperationContext::default(),
    )
    .unwrap();
    let retained = reader
        .read_chunk("program", &OperationContext::default())
        .unwrap();
    assert_eq!(reader.payload_bytes_in_flight(), length);
    assert!(matches!(
        reader.read_chunk("program", &OperationContext::default()),
        Err(ReleaseError::BudgetExceeded(_))
    ));
    drop(retained);
    assert_eq!(reader.payload_bytes_in_flight(), 0);
    let context = OperationContext::default();
    context.cancellation.cancel();
    assert!(matches!(
        reader.read_chunk("program", &context),
        Err(ReleaseError::Cancelled)
    ));
    assert_eq!(reader.payload_bytes_in_flight(), 0);
}

#[test]
fn range_adapter_length_lies_are_rejected() {
    struct ShortSource(Vec<u8>);
    impl RangeSource for ShortSource {
        fn length(&self) -> Result<u64> {
            Ok(self.0.len() as u64)
        }
        fn read_range(&self, _: ByteRange, _: &OperationContext) -> Result<Vec<u8>> {
            Ok(vec![0; 3])
        }
    }
    let bytes = package();
    let length = bytes.len() as u64;
    assert!(matches!(
        ReleaseReader::open(
            ShortSource(bytes),
            0,
            length,
            ReaderLimits::default(),
            &OperationContext::default()
        ),
        Err(ReleaseError::InvalidStructure(_))
    ));
}

#[test]
fn pathtrace_is_reserved_and_never_advertised_as_supported() {
    let mut metadata = manifest();
    metadata
        .runtime_contract
        .required_capabilities
        .push(RESERVED_PATHTRACE_CAPABILITY.into());
    assert!(matches!(
        metadata.require_profile(
            "portable",
            &BTreeSet::from([RESERVED_PATHTRACE_CAPABILITY.into()])
        ),
        Err(ReleaseError::UnsupportedCapability(_))
    ));
}

#[test]
fn truncated_or_trailing_deflate_is_rejected_after_rehashing_stored_bytes() {
    let original = encode_package(
        manifest(),
        vec![program(ChunkCodec::Deflate)],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    for trailing in [false, true] {
        let mut metadata = index(&original).manifest;
        let chunk = &mut metadata.chunks[0];
        let offset = chunk.offset as usize;
        let mut stored = original[offset..offset + chunk.stored_length as usize].to_vec();
        if trailing {
            stored.push(0x5a);
        } else {
            stored.pop();
        }
        chunk.stored_length = stored.len() as u64;
        chunk.stored_sha256 = BlobId::for_bytes(&stored);
        // Physical metadata changes do not enter logical content identity.
        assert_eq!(metadata.compute_content_id().unwrap(), metadata.content_id);
        let mut changed = rewrite(&original, |value| {
            *value = serde_json::to_value(metadata).unwrap()
        });
        let end = offset + stored.len();
        if end > changed.len() {
            changed.resize(end, 0);
            let mut header =
                Header::decode(&changed[..HEADER_LENGTH], &ReaderLimits::default()).unwrap();
            header.package_length = changed.len() as u64;
            changed[..HEADER_LENGTH].copy_from_slice(&header.encode());
        }
        changed[offset..end].copy_from_slice(&stored);
        let reader = ReleaseReader::open(
            SliceSource(&changed),
            0,
            changed.len() as u64,
            ReaderLimits::default(),
            &OperationContext::default(),
        )
        .unwrap();
        assert!(matches!(
            reader.read_chunk("program", &OperationContext::default()),
            Err(ReleaseError::CorruptChunk { .. })
        ));
        assert_eq!(reader.payload_bytes_in_flight(), 0);
    }
}

#[test]
fn capability_sets_are_order_invariant_and_duplicate_contracts_are_rejected() {
    let original = index(&package());
    let mut metadata = original.manifest.clone();
    metadata.runtime_contract.required_capabilities =
        vec!["z.capability".into(), "a.capability".into()];
    let first = metadata.compute_content_id().unwrap();
    metadata.runtime_contract.required_capabilities.reverse();
    assert_eq!(metadata.compute_content_id().unwrap(), first);
    metadata
        .runtime_contract
        .required_capabilities
        .push("a.capability".into());
    assert!(
        metadata
            .validate(
                &ReaderLimits::default(),
                HEADER_LENGTH as u64 + original.header.manifest_length,
                original.header.package_length
            )
            .is_err()
    );
}

#[test]
fn behavior_links_bind_both_program_and_instance_payloads_to_content_identity() {
    let mut metadata = manifest();
    metadata.resources[0].behavior = Some(BehaviorRecord {
        program_chunk: "program".into(),
        binding_plan_chunk: "bindings".into(),
    });
    let bytes = encode_package(
        metadata,
        vec![
            program(ChunkCodec::None),
            ChunkInput {
                id: "bindings".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::None,
                bytes: b"exact instance binding plan".to_vec(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let original = index(&bytes).manifest;
    let mut altered = original.clone();
    altered.chunks[1].decoded_sha256 = BlobId::for_bytes(b"other instance");
    assert_ne!(altered.compute_content_id().unwrap(), original.content_id);
    let mut missing = original;
    missing.resources[0]
        .behavior
        .as_mut()
        .unwrap()
        .binding_plan_chunk = "missing".into();
    assert!(missing.compute_content_id().is_err());
}

#[test]
fn constructor_parent_instance_target_and_compiled_plan_are_identity_bearing() {
    let mut metadata = manifest();
    metadata.resources[0]
        .constructor_bindings
        .push(ConstructorBindingRecord {
            instance: "00000000-0000-0000-0000-000000000005".parse().unwrap(),
            target: key(),
            binding_plan_chunk: "constructor".into(),
        });
    let bytes = encode_package(
        metadata,
        vec![
            program(ChunkCodec::None),
            ChunkInput {
                id: "constructor".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::None,
                bytes: b"compiled mount initializer".to_vec(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let original = index(&bytes);
    let mut changed = original.manifest.clone();
    changed.resources[0].constructor_bindings[0].instance =
        "00000000-0000-0000-0000-000000000006".parse().unwrap();
    assert_ne!(
        changed.compute_content_id().unwrap(),
        original.manifest.content_id
    );
    let mut duplicate = original.manifest.clone();
    let binding = duplicate.resources[0].constructor_bindings[0].clone();
    duplicate.resources[0].constructor_bindings.push(binding);
    assert!(
        duplicate
            .validate(
                &ReaderLimits::default(),
                HEADER_LENGTH as u64 + original.header.manifest_length,
                original.header.package_length
            )
            .is_err()
    );
}

#[test]
fn truncated_header_is_corruption_and_oversized_package_is_budget_error() {
    let bytes = [0u8; 26];
    assert!(
        matches!(ReleaseReader::open(SliceSource(&bytes),0,26,ReaderLimits::default(),&OperationContext::default()),
        Err(ReleaseError::InvalidStructure(reason)) if reason=="truncated package header")
    );
    assert!(matches!(
        ReleaseReader::open(
            SliceSource(&bytes),
            0,
            ReaderLimits::default().max_package_bytes + 1,
            ReaderLimits::default(),
            &OperationContext::default()
        ),
        Err(ReleaseError::BudgetExceeded(_))
    ));
}
