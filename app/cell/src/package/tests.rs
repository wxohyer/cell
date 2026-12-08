use super::*;
use blueprint::*;
use cell_release::*;
fn key(byte: u8) -> ResourceKey {
    ResourceKey {
        source_project: db::ProjectId::from_bytes([1; 16]).unwrap(),
        asset: db::AssetId::from_bytes([byte; 16]).unwrap(),
        revision: db::AssetRevisionId::from_bytes([byte + 1; 16]).unwrap(),
    }
}
fn package(wrong_endpoint: bool, versions: bool) -> Vec<u8> {
    package_internal(wrong_endpoint, versions, false)
}
fn package_internal(wrong_endpoint: bool, versions: bool, foreign: bool) -> Vec<u8> {
    let a = key(2);
    let mut b = key(4);
    if versions {
        b.asset = a.asset;
    }
    if foreign {
        b.asset = a.asset;
        b.revision = a.revision;
        b.source_project = db::ProjectId::from_bytes([99; 16]).unwrap();
    }
    let library = key(6);
    let definition = blueprint_definition::DefinitionId::from_raw(
        db::AssetId::from_bytes([8; 16]).unwrap().into_raw(),
    );
    let variable = blueprint_definition::VariableId::from_raw(
        db::AssetId::from_bytes([9; 16]).unwrap().into_raw(),
    );
    let code_source = FrozenResourceRef {
        project: library.source_project.into_raw(),
        resource: library.asset.into_raw(),
        kind: ResourceKind::BlueprintLibrary,
        version: ResourceVersion::Published {
            revision: library.revision.into_raw(),
        },
    };
    let source = DefinitionSourceKey {
        resource: code_source,
        definition,
    };
    let owner = SourceOwner {
        project: source.resource.project,
        resource: source.resource.resource,
        definition,
    };
    let mut program = CompiledProgram::new_with_source(owner, source).unwrap();
    program
        .variables
        .insert(variable, (ValueType::Str, Value::Str("default".into())));
    let graph_id = blueprint_definition::GraphId::from_raw(
        db::AssetId::from_bytes([10; 16]).unwrap().into_raw(),
    );
    let handler = EntryKey::Handler(blueprint_definition::HandlerId::from_raw(
        db::AssetId::from_bytes([11; 16]).unwrap().into_raw(),
    ));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "value",
        NodeKind::GetVariable {
            variable,
            ty: ValueType::Str,
        },
    ));
    graph.add_node(Node::new("print", NodeKind::ConsoleLog { prefix: None }));
    graph.connect("value", "out", "print", "in").unwrap();
    graph.connect_execution("begin", "then", "print").unwrap();
    for (index, id) in ["begin", "value", "print"].into_iter().enumerate() {
        program.sources.nodes.insert(
            (graph_id, id.into()),
            SourceLocation {
                owner,
                graph: graph_id,
                node: Some(blueprint_definition::NodeId::from_raw(
                    db::AssetId::from_bytes([12 + index as u8; 16])
                        .unwrap()
                        .into_raw(),
                )),
                pin: None,
                port: None,
            },
        );
    }
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        handler,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    program.startup.push(handler);
    let code =
        program_codec::encode_program(&program, Default::default(), Default::default()).unwrap();
    let marker = program_codec::encode_source_metadata(&[source], Default::default()).unwrap();
    let make_plan = |endpoint: &ResourceKey, text: &str| InstanceBindingPlan {
        binding_owner: BindingOwner {
            project: endpoint.source_project.into_raw(),
            asset: endpoint.asset.into_raw(),
            slot: blueprint_definition::BehaviorSlotId::from_raw(
                db::AssetId::from_bytes([20; 16]).unwrap().into_raw(),
            ),
        },
        endpoint_source: FrozenResourceRef {
            project: endpoint.source_project.into_raw(),
            resource: endpoint.asset.into_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: endpoint.revision.into_raw(),
            },
        },
        definition_source: source,
        bindings: BTreeMap::new(),
        initial_values: BTreeMap::from([(variable, Value::Str(text.into()))]),
        variable_bindings: BTreeMap::new(),
        imports: BTreeMap::new(),
    };
    let pa = program_codec::encode_binding_plan(
        &make_plan(if wrong_endpoint { &b } else { &a }, "instance A"),
        &program,
        Default::default(),
    )
    .unwrap();
    let pb = program_codec::encode_binding_plan(
        &make_plan(&b, "instance B"),
        &program,
        Default::default(),
    )
    .unwrap();
    let record =
        |key: ResourceKey, kind: &str, codec: &str, descriptor: &str, plan: Option<&str>| {
            ResourceRecord {
                key,
                kind: kind.into(),
                domain_codec: DomainCodec {
                    id: codec.into(),
                    version: 1,
                },
                runtime_descriptor_chunk: descriptor.into(),
                behavior: plan.map(|plan| BehaviorRecord {
                    program_chunk: "code".into(),
                    binding_plan_chunk: plan.into(),
                }),
                constructor_bindings: vec![],
                dependencies: if plan.is_some() {
                    vec![library.clone()]
                } else {
                    vec![]
                },
                variants: vec![],
            }
        };
    let manifest = Manifest {
        schema_id: MANIFEST_SCHEMA_ID.into(),
        schema_version: MANIFEST_SCHEMA_VERSION,
        content_id: db::BlobId::for_bytes(b"initial"),
        application: Application {
            id: a.source_project,
            title: "Shared release fixture".into(),
            entry_resource: a.clone(),
            window_defaults: None,
        },
        runtime_contract: RuntimeContract {
            program_abi: 1,
            required_domain_codecs: vec![
                DomainCodec {
                    id: program_codec::PROGRAM_SCHEMA_ID.into(),
                    version: 1,
                },
                DomainCodec {
                    id: program_codec::BINDING_PLAN_SCHEMA_ID.into(),
                    version: 1,
                },
                DomainCodec {
                    id: program_codec::SOURCE_SCHEMA_ID.into(),
                    version: 1,
                },
            ],
            required_host_specs: vec![],
            exact_function_implementations: vec![],
            required_capabilities: vec![],
        },
        target_profiles: vec![TargetProfile {
            id: "native".into(),
            required_capabilities: vec![],
            resource_formats: vec![],
        }],
        resources: vec![
            record(
                a.clone(),
                "blueprint",
                program_codec::PROGRAM_SCHEMA_ID,
                "code",
                Some("a-plan"),
            ),
            record(
                b,
                "blueprint",
                program_codec::PROGRAM_SCHEMA_ID,
                "code",
                Some("b-plan"),
            ),
            record(
                library.clone(),
                "blueprint_library",
                program_codec::SOURCE_SCHEMA_ID,
                "marker",
                None,
            ),
        ],
        dynamic_resource_sets: vec![],
        startup_set: vec![a, library],
        chunks: vec![],
        optional_symbols: vec![],
        license_chunks: vec![],
    };
    encode_package(
        manifest,
        vec![
            ChunkInput {
                id: "code".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: code,
            },
            ChunkInput {
                id: "marker".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: marker,
            },
            ChunkInput {
                id: "a-plan".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::Deflate,
                bytes: pa,
            },
            ChunkInput {
                id: "b-plan".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::Deflate,
                bytes: pb,
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}
#[test]
fn wrong_endpoint_plan_is_rejected_even_when_program_and_container_are_valid() {
    let bytes = package(true, false);
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    assert!(
        load(reader, "native", &BTreeSet::new())
            .err()
            .unwrap()
            .contains("宿主与 Manifest")
    );
}
#[test]
fn shared_library_code_executes_real_player_with_independent_endpoint_initial_values() {
    pollster::block_on(async {
        let bytes = package(false, false);
        let reader = ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let loaded = load(reader, "native", &BTreeSet::new()).unwrap();
        loaded.verify_all().unwrap();
        let registry = eui::WidgetFactoryRegistry::new();
        for (root, expected) in [(key(2), "instance A"), (key(4), "instance B")] {
            let mut input = loaded
                .prepare_player(&registry, Default::default())
                .await
                .unwrap();
            let ka = cell_resources::RuntimeAssetKey {
                asset: key(2).asset,
                pinned: Some(key(2).revision),
            };
            let kb = cell_resources::RuntimeAssetKey {
                asset: key(4).asset,
                pinned: Some(key(4).revision),
            };
            assert!(Arc::ptr_eq(&input.programs[&ka], &input.programs[&kb]));
            let outputs = execute_input(input, &root);
            assert_eq!(
                outputs
                    .iter()
                    .map(|output| output.text.as_str())
                    .collect::<Vec<_>>(),
                [expected]
            );
            assert_eq!(outputs[0].source.owner.resource, key(6).asset.into_raw());
            assert_eq!(outputs[0].host_source.resource, root.asset.into_raw());
        }
    });
}

fn execute_input(
    mut input: Arc<cell_player::prepared::PreparedPlayerInput>,
    root: &ResourceKey,
) -> Vec<cell_player::application_runtime_host::RuntimeOutput> {
    let data = Arc::get_mut(&mut input).unwrap();
    Arc::make_mut(&mut data.frozen).root = cell_resources::RuntimeAssetKey {
        asset: root.asset,
        pinned: Some(root.revision),
    };
    let ui = cell_player::ui::host::RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::new(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host =
        cell_player::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui)
            .unwrap();
    let mut run = cell_player::ApplicationRun::start(input, &mut host).unwrap();
    let mut driver = cell_player::functions::diagnostics::LibraryAdvanceDriver::default();
    driver.begin_frame();
    let epoch = driver.work_epoch();
    run.drive_frame(
        &mut host,
        std::time::Duration::ZERO,
        Default::default(),
        epoch,
    )
    .unwrap();
    driver.end_frame();
    let outputs = host.take_outputs();
    run.stop(&mut host);
    outputs
}
#[test]
fn two_revisions_of_one_asset_require_an_exact_pin_and_keep_their_actual_values() {
    pollster::block_on(async {
        let bytes = package(false, true);
        let reader = ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let loaded = load(reader, "native", &BTreeSet::new()).unwrap();
        let old = key(2);
        let mut current = key(4);
        current.asset = old.asset;
        for (root, expected) in [(old.clone(), "instance A"), (current.clone(), "instance B")] {
            let input = loaded
                .prepare_player(&eui::WidgetFactoryRegistry::new(), Default::default())
                .await
                .unwrap();
            assert!(!input.frozen.floating.contains_key(&old.asset));
            assert!(
                cell_player::prepared::frozen_reference(&input.frozen, old.asset, None).is_err()
            );
            let fixed = cell_player::prepared::frozen_reference(
                &input.frozen,
                root.asset,
                Some(root.revision),
            )
            .unwrap();
            assert_eq!(
                fixed.version,
                ResourceVersion::Published {
                    revision: root.revision.into_raw()
                }
            );
            let outputs = execute_input(input, &root);
            assert_eq!(outputs[0].text, expected);
            assert_eq!(outputs[0].host_source.version, fixed.version);
        }
    });
}
#[test]
fn profile_selection_uses_actual_contracts_and_works_without_an_internal_label() {
    let bytes = package(false, false);
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let mut manifest = reader.index().manifest.clone();
    manifest.target_profiles.push(TargetProfile {
        id: "native.raster".into(),
        required_capabilities: vec![],
        resource_formats: vec!["rgba8_unorm".into()],
    });
    manifest.target_profiles.push(TargetProfile {
        id: "aaa.fast".into(),
        required_capabilities: vec![],
        resource_formats: vec!["unverified.private_format".into()],
    });
    assert_eq!(
        select_profile(&manifest, "", &BTreeSet::new()).unwrap(),
        "native.raster"
    );
    assert!(select_profile(&manifest, "aaa.fast", &BTreeSet::new()).is_err());
    manifest
        .target_profiles
        .iter_mut()
        .find(|p| p.id == "native.raster")
        .unwrap()
        .required_capabilities
        .push("unsupported.capability".into());
    assert_eq!(
        select_profile(&manifest, "", &BTreeSet::new()).unwrap(),
        "native"
    );
    assert!(select_profile(&manifest, "native.raster", &BTreeSet::new()).is_err());
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    assert_eq!(loaded.profile, "native");
}
#[test]
fn cancelled_load_cannot_decode_or_install_a_candidate() {
    let bytes = package(false, false);
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let context = OperationContext::default();
    context.cancellation.cancel();
    assert!(load_with_context(reader, "", &BTreeSet::new(), context).is_err());
}

#[test]
fn foreign_project_alias_is_rejected_before_any_domain_chunk_is_read() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counting<'a> {
        bytes: &'a [u8],
        reads: Arc<AtomicUsize>,
    }
    impl RangeSource for Counting<'_> {
        fn length(&self) -> cell_release::Result<u64> {
            Ok(self.bytes.len() as u64)
        }
        fn read_range(
            &self,
            range: ByteRange,
            context: &OperationContext,
        ) -> cell_release::Result<Vec<u8>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            SliceSource(self.bytes).read_range(range, context)
        }
    }
    let bytes = package_internal(false, false, true);
    let reads = Arc::new(AtomicUsize::new(0));
    // The general release container accepts this complete, correctly hashed
    // namespace. This v1 single-project runtime must explicitly reject it.
    let reader = ReleaseReader::open(
        Counting {
            bytes: &bytes,
            reads: reads.clone(),
        },
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    reads.store(0, Ordering::SeqCst);
    assert!(
        load(reader, "", &BTreeSet::new())
            .err()
            .unwrap()
            .contains("跨项目")
    );
    assert_eq!(reads.load(Ordering::SeqCst), 0);
}
#[test]
fn resident_admission_counts_unique_cached_code_and_every_plan_before_payload_reads() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Counting<'a> {
        bytes: &'a [u8],
        reads: Arc<AtomicUsize>,
    }
    impl RangeSource for Counting<'_> {
        fn length(&self) -> cell_release::Result<u64> {
            Ok(self.bytes.len() as u64)
        }
        fn read_range(
            &self,
            range: ByteRange,
            context: &OperationContext,
        ) -> cell_release::Result<Vec<u8>> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            SliceSource(self.bytes).read_range(range, context)
        }
    }
    let bytes = package(false, false);
    let reads = Arc::new(AtomicUsize::new(0));
    let reader = ReleaseReader::open(
        Counting {
            bytes: &bytes,
            reads: reads.clone(),
        },
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let index = reader.index();
    let manifest = &index.manifest;
    let full = LoadAdmission::reserve(
        manifest,
        index.header.manifest_length,
        "native",
        &BTreeSet::new(),
        Default::default(),
    )
    .unwrap()
    .credits();
    let mut fewer = manifest.clone();
    fewer.resources[1].behavior = None;
    let without_second_plan = LoadAdmission::reserve(
        &fewer,
        index.header.manifest_length,
        "native",
        &BTreeSet::new(),
        Default::default(),
    )
    .unwrap()
    .credits();
    // Same cached code remains referenced by endpoint A. Removing endpoint B's
    // plan therefore removes only that actual plan's credits, not another code.
    let plan_len = manifest
        .chunks
        .iter()
        .find(|c| c.id == "b-plan")
        .unwrap()
        .decoded_length;
    assert_eq!(full - without_second_plan, plan_len * 32 + 64 * 1024);
    let mut constructor = manifest.clone();
    constructor.resources[0]
        .constructor_bindings
        .push(ConstructorBindingRecord {
            instance: db::AssetId::from_bytes([80; 16]).unwrap().into_raw(),
            target: key(4),
            binding_plan_chunk: "b-plan".into(),
        });
    assert_eq!(
        LoadAdmission::reserve(
            &constructor,
            index.header.manifest_length,
            "native",
            &BTreeSet::new(),
            Default::default()
        )
        .unwrap()
        .credits()
            - full,
        plan_len * 32 + 64 * 1024
    );
    reads.store(0, Ordering::SeqCst);
    let error = load_with_limits(
        reader,
        "native",
        &BTreeSet::new(),
        OperationContext::default(),
        LoadLimits {
            max_resident_credits: full - 1,
        },
    )
    .err()
    .unwrap();
    assert!(error.contains("驻留预算"));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "even a compressed valid program must not be read before admission"
    );
}
#[test]
fn preparation_rechecks_namespace_when_a_loaded_metadata_candidate_is_modified() {
    pollster::block_on(async {
        let bytes = package(false, false);
        let reader = ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let mut loaded = load(reader, "", &BTreeSet::new()).unwrap();
        let original = key(4);
        let resource = loaded.resources.remove(&original).unwrap();
        let mut foreign = original;
        foreign.source_project = db::ProjectId::from_bytes([99; 16]).unwrap();
        loaded.resources.insert(foreign, resource);
        assert!(
            loaded
                .prepare_player(&eui::WidgetFactoryRegistry::new(), Default::default())
                .await
                .err()
                .unwrap()
                .contains("完整资源身份")
        );
    });
}

fn many_inline_programs(count: usize) -> Vec<u8> {
    inline_program_package(count, |_| {})
}

fn inline_program_package(count: usize, change: impl Fn(&mut CompiledProgram)) -> Vec<u8> {
    let original = package(false, false);
    let reader = ReleaseReader::open(
        SliceSource(&original),
        0,
        original.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let template = loaded.resources[&key(2)].behavior.as_ref().unwrap();
    let mut manifest = loaded.manifest.clone();
    manifest.resources.clear();
    manifest.chunks.clear();
    manifest
        .runtime_contract
        .required_domain_codecs
        .retain(|c| c.id != program_codec::SOURCE_SCHEMA_ID);
    let mut chunks = Vec::new();
    let keys = (0..count).map(|i| key(2 + i as u8 * 2)).collect::<Vec<_>>();
    for (i, endpoint) in keys.iter().enumerate() {
        let source = FrozenResourceRef {
            project: endpoint.source_project.into_raw(),
            resource: endpoint.asset.into_raw(),
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: endpoint.revision.into_raw(),
            },
        };
        let mut program = (*template.program).clone();
        program.owner.resource = source.resource;
        program.owner.project = source.project;
        program.definition_source = Some(DefinitionSourceKey {
            resource: source,
            definition: program.owner.definition,
        });
        for location in program.sources.nodes.values_mut() {
            location.owner = program.owner;
        }
        change(&mut program);
        let mut plan = template.plan.clone();
        plan.endpoint_source = source;
        plan.binding_owner.asset = source.resource;
        plan.binding_owner.project = source.project;
        plan.definition_source = program.definition_source.unwrap();
        for value in plan.initial_values.values_mut() {
            *value = Value::Str(format!("inline {i}"));
        }
        let code_id = format!("program-{i}");
        let plan_id = format!("plan-{i}");
        chunks.push(ChunkInput {
            id: code_id.clone(),
            role: ChunkRole::RuntimeDescriptor,
            codec: ChunkCodec::Deflate,
            bytes: program_codec::encode_program(&program, Default::default(), Default::default())
                .unwrap(),
        });
        chunks.push(ChunkInput {
            id: plan_id.clone(),
            role: ChunkRole::RuntimePayload,
            codec: ChunkCodec::Deflate,
            bytes: program_codec::encode_binding_plan(&plan, &program, Default::default()).unwrap(),
        });
        manifest.resources.push(ResourceRecord {
            key: endpoint.clone(),
            kind: "blueprint".into(),
            domain_codec: DomainCodec {
                id: program_codec::PROGRAM_SCHEMA_ID.into(),
                version: 1,
            },
            runtime_descriptor_chunk: code_id.clone(),
            behavior: Some(BehaviorRecord {
                program_chunk: code_id,
                binding_plan_chunk: plan_id,
            }),
            constructor_bindings: vec![],
            dependencies: if i == 0 { keys[1..].to_vec() } else { vec![] },
            variants: vec![],
        });
    }
    manifest.application.entry_resource = keys[0].clone();
    manifest.startup_set = keys;
    encode_package(
        manifest,
        chunks,
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}
#[test]
fn thirty_and_fifty_distinct_small_inline_programs_load_and_execute_the_actual_entry() {
    pollster::block_on(async {
        for count in [30, 50] {
            let bytes = many_inline_programs(count);
            let reader = ReleaseReader::open(
                SliceSource(&bytes),
                0,
                bytes.len() as u64,
                Default::default(),
                &OperationContext::default(),
            )
            .unwrap();
            let loaded = load(reader, "", &BTreeSet::new()).unwrap();
            assert!(
                loaded.admission.credits() < 256 * 1024 * 1024,
                "tiny graphs should not each retain a maximum-program reservation"
            );
            let input = loaded
                .prepare_player(&eui::WidgetFactoryRegistry::new(), Default::default())
                .await
                .unwrap();
            assert_eq!(input.programs.len(), count);
            assert_eq!(
                input
                    .programs
                    .values()
                    .map(|p| Arc::as_ptr(p) as usize)
                    .collect::<BTreeSet<_>>()
                    .len(),
                count
            );
            let output = execute_input(input, &key(2));
            assert_eq!(output.len(), 1);
            assert_eq!(output[0].text, "inline 0");
            assert_eq!(output[0].source.owner.resource, key(2).asset.into_raw());
        }
    });
}
#[test]
fn typed_candidate_derived_cost_is_added_once_and_rejected_before_program_materialization() {
    let bytes = package(false, false);
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let base = LoadAdmission::reserve(
        &reader.index().manifest,
        reader.index().header.manifest_length,
        "native",
        &BTreeSet::new(),
        Default::default(),
    )
    .unwrap()
    .credits();
    let code = reader
        .read_chunk("code", &OperationContext::default())
        .unwrap();
    let cost = program_codec::decode_program_candidate(&code, Default::default())
        .unwrap()
        .cost()
        .derived_credits;
    drop(code);
    let error = load_with_limits(
        reader,
        "",
        &BTreeSet::new(),
        OperationContext::default(),
        LoadLimits {
            max_resident_credits: base + cost - 1,
        },
    )
    .err()
    .unwrap();
    assert!(error.contains("尚未物化"));
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    assert_eq!(
        loaded.admission.credits(),
        base + cost,
        "two endpoints share one real program cache allocation"
    );
}

/// Real formal container used by the Native presentation/CLI adapter tests.
/// The faulty variant reaches division-by-zero through normal VM value demand.
pub(crate) fn native_runtime_fixture(fault: bool) -> Vec<u8> {
    let bytes = many_inline_programs(1);
    if !fault {
        return bytes;
    }
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let behavior = loaded.resources[&key(2)].behavior.as_ref().unwrap();
    let mut program = (*behavior.program).clone();
    let owner = program.owner;
    let (graph_id, graph) = program.graphs.iter_mut().next().unwrap();
    let graph = Arc::make_mut(graph);
    graph.add_node(Node::new(
        "one",
        NodeKind::Const {
            value: Value::Int(1),
        },
    ));
    graph.add_node(Node::new(
        "zero",
        NodeKind::Const {
            value: Value::Int(0),
        },
    ));
    graph.add_node(Node::new("divide", NodeKind::Divide));
    graph.connect("one", "out", "divide", "lhs").unwrap();
    graph.connect("zero", "out", "divide", "rhs").unwrap();
    graph.connect("divide", "out", "print", "in").unwrap();
    for (index, id) in ["one", "zero", "divide"].into_iter().enumerate() {
        program.sources.nodes.insert(
            (*graph_id, id.into()),
            SourceLocation {
                owner,
                graph: *graph_id,
                node: Some(blueprint_definition::NodeId::from_raw(
                    db::AssetId::from_bytes([180 + index as u8; 16])
                        .unwrap()
                        .into_raw(),
                )),
                pin: None,
                port: None,
            },
        );
    }
    let mut manifest = loaded.manifest.clone();
    manifest.chunks.clear();
    encode_package(
        manifest,
        vec![
            ChunkInput {
                id: "program-0".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: program_codec::encode_program(
                    &program,
                    Default::default(),
                    Default::default(),
                )
                .unwrap(),
            },
            ChunkInput {
                id: "plan-0".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::Deflate,
                bytes: program_codec::encode_binding_plan(
                    &behavior.plan,
                    &program,
                    Default::default(),
                )
                .unwrap(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

pub(crate) fn native_blueprint_input_fixture() -> Vec<u8> {
    use blueprint_definition::{
        BlueprintInput, BlueprintInputEvent, BlueprintInputModifiers, BlueprintInputPhase,
        BlueprintKey, BlueprintMouseButton,
    };
    inline_program_package(1, |program| {
        let entry = program.startup.pop().unwrap();
        let key = BlueprintInput::Keyboard(BlueprintKey::K);
        let middle = BlueprintInput::Mouse(BlueprintMouseButton::Middle);
        let right = BlueprintInput::Mouse(BlueprintMouseButton::Secondary);
        let bare = BlueprintInputModifiers::default();
        let command_shift = BlueprintInputModifiers {
            command: true,
            shift: true,
            ..bare
        };
        let control_alt = BlueprintInputModifiers {
            control: true,
            alt: true,
            ..bare
        };
        for (order, (input, phase, modifiers)) in [
            (key, BlueprintInputPhase::Pressed, bare),
            (key, BlueprintInputPhase::Released, bare),
            (key, BlueprintInputPhase::Pressed, command_shift),
            (key, BlueprintInputPhase::Released, command_shift),
            (middle, BlueprintInputPhase::Released, bare),
            (middle, BlueprintInputPhase::Released, control_alt),
            (right, BlueprintInputPhase::Pressed, bare),
            (right, BlueprintInputPhase::Released, bare),
        ]
        .into_iter()
        .enumerate()
        {
            let event = blueprint_definition::EventId::from_raw(
                db::AssetId::from_bytes([175 + order as u8; 16])
                    .unwrap()
                    .into_raw(),
            );
            program.event_schemas.insert(event, Vec::new());
            program.handlers.push(CompiledHandler {
                event,
                entry,
                order: order as u32,
                host_event: BlueprintInputEvent {
                    input,
                    phase,
                    modifiers,
                }
                .host_event(),
                target: None,
            });
        }
    })
}

pub(crate) fn native_builtin_service_fixture(rounds: i64) -> Vec<u8> {
    use cell_blueprint_function::{CallablePortRole, derive_port_id};
    let bytes = many_inline_programs(1);
    let reader = ReleaseReader::open(
        SliceSource(&bytes),
        0,
        bytes.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let behavior = loaded.resources[&key(2)].behavior.as_ref().unwrap();
    let mut program = (*behavior.program).clone();
    let entry = cell_player::functions::builtin::catalog()
        .iter()
        .find(|e| {
            e.library.id == "org.cell.diagnostic"
                && e.reference.identity.function_id == "sha256_chain"
        })
        .unwrap()
        .clone();
    let call = Arc::new(
        CompiledLibraryCall::new(
            entry.reference.clone(),
            &entry.library,
            &entry.reference.identity.contract_digest,
            BTreeMap::new(),
        )
        .unwrap(),
    );
    let owner = program.owner;
    let (graph_id, graph) = program.graphs.iter_mut().next().unwrap();
    let graph_id = *graph_id;
    let graph = Arc::make_mut(graph);
    graph.add_node(Node::new(
        "fold",
        NodeKind::LibraryTask { call: call.clone() },
    ));
    graph.add_node(Node::new(
        "seed",
        NodeKind::Const {
            value: Value::Str("Native service turn".into()),
        },
    ));
    graph.add_node(Node::new(
        "rounds",
        NodeKind::Const {
            value: Value::Int(rounds),
        },
    ));
    let pin = |role, key| {
        derive_port_id(entry.library.namespace, "sha256_chain", role, key)
            .unwrap()
            .to_string()
    };
    graph
        .connect("seed", "out", "fold", &pin(CallablePortRole::Input, "seed"))
        .unwrap();
    graph
        .connect(
            "rounds",
            "out",
            "fold",
            &pin(CallablePortRole::Input, "rounds"),
        )
        .unwrap();
    graph
        .connect(
            "fold",
            &pin(CallablePortRole::Output, "digest"),
            "print",
            "in",
        )
        .unwrap();
    graph.connect_execution("begin", "then", "fold").unwrap();
    graph
        .connect_execution("fold", "completed", "print")
        .unwrap();
    program.required_library_calls.push(call);
    for (index, id) in ["fold", "seed", "rounds"].into_iter().enumerate() {
        program.sources.nodes.insert(
            (graph_id, id.into()),
            SourceLocation {
                owner,
                graph: graph_id,
                node: Some(blueprint_definition::NodeId::from_raw(
                    db::AssetId::from_bytes([185 + index as u8; 16])
                        .unwrap()
                        .into_raw(),
                )),
                pin: None,
                port: None,
            },
        );
    }
    let mut manifest = loaded.manifest.clone();
    manifest.chunks.clear();
    manifest.runtime_contract.exact_function_implementations = vec![ExactFunctionImplementation {
        library: format!("{}/{}", entry.library.namespace, entry.library.id),
        function_id: entry.reference.identity.function_id.clone(),
        version: entry.library.version.clone(),
        contract_sha256: format!(
            "blob:{}",
            entry
                .reference
                .identity
                .contract_digest
                .strip_prefix("sha256:")
                .unwrap()
        )
        .parse()
        .unwrap(),
        implementation_sha256: db::BlobId::for_bytes(
            &program_codec::encode_function_implementation(
                &entry.reference.implementation,
                Default::default(),
            )
            .unwrap(),
        ),
        profile: "builtin".into(),
    }];
    manifest.runtime_contract.required_capabilities = entry
        .library
        .functions
        .iter()
        .find(|f| f.id == "sha256_chain")
        .unwrap()
        .capabilities
        .clone();
    encode_package(
        manifest,
        vec![
            ChunkInput {
                id: "program-0".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: program_codec::encode_program(
                    &program,
                    program_codec::ProgramEncodeContext {
                        library_catalog: &[entry],
                    },
                    Default::default(),
                )
                .unwrap(),
            },
            ChunkInput {
                id: "plan-0".into(),
                role: ChunkRole::RuntimePayload,
                codec: ChunkCodec::Deflate,
                bytes: program_codec::encode_binding_plan(
                    &behavior.plan,
                    &program,
                    Default::default(),
                )
                .unwrap(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

/// A real released Scene with an authored camera and enabled controller, no UI.
pub(crate) fn native_camera_fixture() -> Vec<u8> {
    use cell_3d::document::*;
    let original = native_text_input_fixture();
    let reader = ReleaseReader::open(
        SliceSource(&original),
        0,
        original.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let mut manifest = loaded.manifest.clone();
    let entity = SceneEntityId::from_bytes([71; 16]).unwrap();
    let transform = SceneComponentId::from_bytes([72; 16]).unwrap();
    let camera = SceneComponentId::from_bytes([73; 16]).unwrap();
    let controller = SceneComponentId::from_bytes([74; 16]).unwrap();
    let mut scene = SceneDocument::new("Native camera input");
    scene.roots = vec![entity];
    scene.main_camera = Some(camera);
    scene.entities.insert(
        entity,
        SceneEntity {
            id: entity,
            name: "Camera".into(),
            active: true,
            parent: None,
            children: vec![],
            components: vec![transform, camera, controller],
            prefab_source: None,
            section_plane: None,
        },
    );
    for (id, kind) in [
        (
            transform,
            SceneComponentKind::Transform(SceneTransform {
                translation: [0., 0., 10.],
                ..Default::default()
            }),
        ),
        (camera, SceneCamera::perspective_default().into_component()),
        (
            controller,
            SceneComponentKind::OrbitCameraController(
                cell_3d::camera_controller::OrbitCameraController {
                    inertia_enabled: false,
                    ..Default::default()
                },
            ),
        ),
    ] {
        scene
            .components
            .insert(id, SceneComponent { id, entity, kind });
    }
    let data = cell_3d::runtime::scene_data::SceneRuntimeData::from_scene(&scene, &BTreeMap::new())
        .unwrap();
    let codec = DomainCodec {
        id: cell_3d::runtime::scene_data::SCENE_RUNTIME_SCHEMA.into(),
        version: 1,
    };
    manifest.chunks.clear();
    manifest.runtime_contract.required_domain_codecs = vec![codec.clone()];
    manifest.resources = vec![ResourceRecord {
        key: key(2),
        kind: "scene".into(),
        domain_codec: codec,
        runtime_descriptor_chunk: "scene".into(),
        behavior: None,
        constructor_bindings: vec![],
        dependencies: vec![],
        variants: vec![],
    }];
    encode_package(
        manifest,
        vec![ChunkInput {
            id: "scene".into(),
            role: ChunkRole::RuntimeDescriptor,
            codec: ChunkCodec::Deflate,
            bytes: data.encode(Default::default()).unwrap(),
        }],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

pub(crate) fn native_camera_with_ui_fixture() -> Vec<u8> {
    let original = native_camera_fixture();
    let reader = ReleaseReader::open(
        SliceSource(&original),
        0,
        original.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let mut manifest = loaded.manifest.clone();
    let mut panel: cell_ui::UiLayoutNode<ResourceKey> = cell_ui::UiLayoutNode::new("OverlayPanel");
    let mut input: cell_ui::UiLayoutNode<ResourceKey> = cell_ui::UiLayoutNode::new("TextInput");
    input.text = "initial".into();
    panel.children.push(cell_ui::ChildLink {
        public_slot: None,
        child: input.id,
        slot: cell_ui::StoredSlot::Overlay {
            item: cell_ui::StoredItemLayout {
                width: cell_ui::StoredLength::Pixels(200.),
                height: cell_ui::StoredLength::Pixels(40.),
                ..Default::default()
            },
            horizontal: cell_ui::StoredAlign::Start,
            vertical: cell_ui::StoredAlign::Start,
        },
    });
    let data = cell_ui::runtime::UiRuntimeData {
        root: panel.id,
        nodes: BTreeMap::from([(panel.id, panel), (input.id, input)]),
        stylesheet: String::new(),
        public_slots: BTreeMap::new(),
        plot_curves: Vec::new(),
    };
    let codec = DomainCodec {
        id: cell_ui::runtime_codec::UI_RUNTIME_SCHEMA_ID.into(),
        version: 1,
    };
    manifest.chunks.clear();
    manifest
        .runtime_contract
        .required_domain_codecs
        .push(codec.clone());
    manifest.resources.push(ResourceRecord {
        key: key(4),
        kind: "ui".into(),
        domain_codec: codec,
        runtime_descriptor_chunk: "hud".into(),
        behavior: None,
        constructor_bindings: vec![],
        dependencies: vec![],
        variants: vec![],
    });
    manifest.startup_set.push(key(4));
    encode_package(
        manifest,
        vec![
            ChunkInput {
                id: "scene".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: loaded.resources[&key(2)].descriptor.to_vec(),
            },
            ChunkInput {
                id: "hud".into(),
                role: ChunkRole::RuntimeDescriptor,
                codec: ChunkCodec::Deflate,
                bytes: cell_ui::runtime_codec::encode_runtime(&data, Default::default()).unwrap(),
            },
        ],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

pub(crate) fn native_text_input_fixture() -> Vec<u8> {
    let original = many_inline_programs(1);
    let reader = ReleaseReader::open(
        SliceSource(&original),
        0,
        original.len() as u64,
        Default::default(),
        &OperationContext::default(),
    )
    .unwrap();
    let loaded = load(reader, "", &BTreeSet::new()).unwrap();
    let mut manifest = loaded.manifest.clone();
    let mut input: cell_ui::UiLayoutNode<ResourceKey> = cell_ui::UiLayoutNode::new("TextInput");
    input.text = "initial".into();
    let data = cell_ui::runtime::UiRuntimeData {
        root: input.id,
        nodes: BTreeMap::from([(input.id, input)]),
        stylesheet: String::new(),
        public_slots: BTreeMap::new(),
        plot_curves: Vec::new(),
    };
    manifest.chunks.clear();
    manifest.runtime_contract.required_domain_codecs = vec![DomainCodec {
        id: cell_ui::runtime_codec::UI_RUNTIME_SCHEMA_ID.into(),
        version: 1,
    }];
    manifest.resources = vec![ResourceRecord {
        key: key(2),
        kind: "ui".into(),
        domain_codec: DomainCodec {
            id: cell_ui::runtime_codec::UI_RUNTIME_SCHEMA_ID.into(),
            version: 1,
        },
        runtime_descriptor_chunk: "ui".into(),
        behavior: None,
        constructor_bindings: vec![],
        dependencies: vec![],
        variants: vec![],
    }];
    encode_package(
        manifest,
        vec![ChunkInput {
            id: "ui".into(),
            role: ChunkRole::RuntimeDescriptor,
            codec: ChunkCodec::Deflate,
            bytes: cell_ui::runtime_codec::encode_runtime(&data, Default::default()).unwrap(),
        }],
        &ReaderLimits::default(),
        &OperationContext::default(),
    )
    .unwrap()
}

/// 核对 Release 对比使用当前容器与领域 codec；显式指定输出目录时才导出 QA 样例。
/// 两个发行变体必须共用同一份导出字节，不修改或兼容解码旧课件。
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn release_comparison_fixtures_use_current_codecs_and_export_on_request() {
    let output = std::env::var_os("CELL_RELEASE_COMPARE_FIXTURE_DIR").map(std::path::PathBuf::from);
    if let Some(directory) = &output {
        std::fs::create_dir_all(directory).unwrap();
    }
    for (name, bytes) in [
        ("fixture.cellapp", native_camera_with_ui_fixture()),
        ("text-input.cellapp", native_text_input_fixture()),
    ] {
        let reader = ReleaseReader::open(
            SliceSource(&bytes),
            0,
            bytes.len() as u64,
            Default::default(),
            &OperationContext::default(),
        )
        .unwrap();
        let package = load(reader, "", &BTreeSet::new()).unwrap();
        package.verify_all().unwrap();
        if let Some(directory) = &output {
            use std::io::Write;
            let path = directory.join(name);
            // 只新建，防止重复配方悄悄替换已经冻结的测量输入。
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            file.write_all(&bytes).unwrap();
            file.sync_all().unwrap();
            println!(
                "CELL_RELEASE_FIXTURE file={} content={} resources={} bytes={}",
                path.display(),
                package.manifest.content_id,
                package.resources.len(),
                bytes.len()
            );
        }
    }
}
