//! Real-author/VM acceptance through the shared UI Host.
use super::*;
use cell_runtime::LibraryObjectContext;
#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::function_library::*;
    use blueprint_editor::{BindingId, PortId};
    use cell_id::IdGenerator;
    use std::time::Duration;
    use ui_editor::layout_document::{LayoutDocument, UiLayoutNode};

    struct ProbeHost {
        ui: RuntimeUiHost,
        allowed: Vec<Arc<CompiledLibraryCall>>,
        seen: usize,
        errors: Vec<LibraryCallError>,
    }
    impl HostDispatcher for ProbeHost {
        fn prepare_owner(
            &mut self,
            owner: OwnerHandle,
            kind: OwnerKind,
            parent: Option<OwnerHandle>,
        ) -> std::result::Result<(), String> {
            HostDispatcher::prepare_owner(&mut self.ui, owner, kind, parent)
        }
        fn mount_owner(&mut self, owner: OwnerHandle) -> std::result::Result<(), String> {
            HostDispatcher::mount_owner(&mut self.ui, owner)
        }
        fn debug_step_enter(&mut self, scope: &InvocationScope) -> std::result::Result<(), String> {
            HostDispatcher::debug_step_enter(&mut self.ui, scope)
        }
        fn debug_step_leave(&mut self, scope: &InvocationScope) {
            HostDispatcher::debug_step_leave(&mut self.ui, scope)
        }
        fn authorize_library_call(
            &self,
            _scope: &InvocationScope,
            binding: &CompiledLibraryCall,
        ) -> std::result::Result<(), LibraryCallError> {
            // This fixture explicitly grants only its exact frozen declarations.
            // Production capability grants are tested by the composition root.
            if self
                .allowed
                .iter()
                .any(|candidate| candidate.as_ref() == binding)
            {
                Ok(())
            } else {
                Err(LibraryCallError::new(
                    LibraryCallErrorKind::Permission,
                    "test.ui.number.exact",
                    "unknown fixture call",
                ))
            }
        }
        fn library_bound_function(
            &mut self,
            scope: &InvocationScope,
            call: &EffectCallId,
            binding: &CompiledLibraryCall,
            args: NamedValues,
            context: &LibraryObjectContext<'_>,
            _policy: cell_runtime::LibraryHostPolicy,
        ) -> std::result::Result<NamedValues, LibraryCallError> {
            self.seen += 1;
            assert_eq!(context.scope(), *scope);
            assert_eq!(context.call(), call);
            assert_eq!(context.binding(), binding);
            let result = if binding.is_write() {
                let Value::Float(value) = args.values().next().unwrap() else {
                    panic!()
                };
                self.ui
                    .library_number_set(context, *value)
                    .map(|()| NamedValues::new())
            } else {
                self.ui.library_number_get(context).map(|value| {
                    BTreeMap::from([(
                        *binding.outputs().keys().next().unwrap(),
                        Value::Float(value),
                    )])
                })
            };
            if let Err(error) = &result {
                self.errors.push(error.clone());
            }
            result
        }
    }
    struct UiFixture {
        session: RunSession,
        host: ProbeHost,
        instance: InstanceHandle,
        target: UiNodeId,
        other: UiNodeId,
        query: EntryKey,
        effect: EntryKey,
        result: PortId,
    }
    fn real_ui_fixture(target_tag: &str, sensitive: bool) -> UiFixture {
        let mut ids = SystemIdGenerator;
        let project: db::ProjectId = ids.generate();
        let asset: db::AssetId = ids.generate();
        let slot = ids.generate();
        let definition = ids.generate();
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("Bound numbers", UiLayoutNode::new("VBox"));
        let mut add = |tag: &str, password: bool| {
            let mut node = UiLayoutNode::new(tag);
            node.name = format!("Numeric control {}", document.nodes.len());
            if tag == "Slider" {
                node.attributes.insert("min".into(), "0".into());
                node.attributes.insert("max".into(), "10".into());
                node.attributes.insert("step".into(), "2".into());
            }
            if tag == "TextInput" {
                node.text = "PRIVATE_VALUE".into();
                if password {
                    node.attributes.insert("password".into(), "true".into());
                }
            }
            document
                .add_node(
                    document.root,
                    document.nodes.len() - 1,
                    node,
                    document.default_slot(document.root, &registry).unwrap(),
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap()
        };
        let target = add(target_tag, sensitive);
        let other = add("Slider", false);
        document.attachment = Some(blueprint_editor::BehaviorAttachment {
            slot_id: slot,
            source: blueprint_editor::BehaviorSource::Inline {
                definition: Box::new(blueprint_editor::BlueprintDefinition::new(definition)),
            },
            slot: Default::default(),
        });
        let bytes = ui_editor::UiProjectAdapter::new()
            .encode_layout(&document)
            .unwrap();
        let fingerprint = db::BlobId::for_bytes(&bytes);
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        let frozen_asset = FrozenRunAsset {
            key,
            path: db::AssetPath::new("Bound.eui").unwrap(),
            kind: db::AssetKind::Custom("ui".into()),
            domain: "cell.ui".into(),
            saved_revision: None,
            author_revision: Some(0),
            dirty: true,
            bytes: Arc::new(bytes),
            fingerprint,
            references: vec![],
            blobs: Default::default(),
        };
        let frozen = Arc::new(crate::run_input::FrozenRunInput {
            project,
            project_revision: cell_project::ProjectRevision::new(1),
            root: key,
            policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
            assets: BTreeMap::from([(key, frozen_asset.clone())]),
            fingerprint,
            floating: BTreeMap::from([(asset, key)]),
            payload_bytes_limit: 128 * 1024 * 1024,
            author_cursor: None,
        });
        let endpoint = frozen_reference(&frozen, asset, None).unwrap();
        let definition_source = DefinitionSourceKey {
            resource: endpoint,
            definition,
        };
        let owner_source = SourceOwner {
            project: project.into_raw(),
            resource: asset.into_raw(),
            definition,
        };
        let project = project.into_raw();
        let binding: BindingId = ids.generate();
        let field = |key: &str| CallablePortSpec {
            key: key.into(),
            name: key.into(),
            value_type: ScalarType::Number,
            default: None,
            constraints: ScalarConstraints::None,
        };
        let spec = |id: &str, effect: CallableEffect| CallableSpec {
            id: id.into(),
            version: "1.0.0".into(),
            name: "same name".into(),
            category: "test".into(),
            description: String::new(),
            effect,
            call_kind: CallableKind::Function,
            determinism: CallableDeterminism::Unspecified,
            query_epoch: if effect == CallableEffect::Query {
                QueryEpoch::HostEpoch
            } else {
                QueryEpoch::None
            },
            state_model: CallableStateModel::Invocation,
            host_context: Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::UiWidget,
            }),
            inputs: if effect == CallableEffect::Write {
                vec![field("value")]
            } else {
                vec![]
            },
            outputs: if effect == CallableEffect::Query {
                vec![field("value")]
            } else {
                vec![]
            },
            parameters: vec![],
            capabilities: vec![
                if effect == CallableEffect::Query {
                    "ui.get_value"
                } else {
                    "ui.set_value"
                }
                .into(),
            ],
            errors: vec![],
        };
        let library = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "test.bound_ui".into(),
            namespace: ids.next_raw(),
            version: "1.0.0".into(),
            name: "Bound UI".into(),
            description: String::new(),
            types: vec![],
            functions: vec![
                spec("read", CallableEffect::Query),
                spec("write", CallableEffect::Write),
            ],
        };
        let call = |id: &str| {
            let digest = cell_blueprint_function::contract_digest(&library, id).unwrap();
            let reference = ExactCallableRef {
                identity: CallableIdentity {
                    library: library.identity(),
                    function_id: id.into(),
                    contract_version: "1.0.0".into(),
                    contract_digest: digest.clone(),
                },
                implementation: ImplementationRef::Builtin {
                    implementation_release: "bound-runtime-test-1".into(),
                    targets: vec![LibraryTarget::Native, LibraryTarget::Web],
                },
            };
            Arc::new(
                CompiledLibraryCall::new_bound(
                    reference,
                    &library,
                    &digest,
                    Default::default(),
                    binding,
                )
                .unwrap(),
            )
        };
        let read = call("read");
        let write = call("write");
        let mut program =
            CompiledProgram::new_with_source(owner_source, definition_source).unwrap();
        program.required_bindings.insert(
            binding,
            CompiledBindingRequirement::Local {
                object_kind: ObjectKind::UiWidget,
            },
        );
        program.required_library_calls = vec![read.clone(), write.clone()];
        let graph_id = ids.generate();
        let result: PortId = ids.generate();
        let query = EntryKey::Task(ids.generate());
        let effect = EntryKey::Task(ids.generate());
        let mut graph = Graph::new();
        graph.add_node(Node::new("begin_read", NodeKind::BeginPlay));
        graph.add_node(Node::new(
            "read",
            NodeKind::LibraryFunction { call: read.clone() },
        ));
        graph.add_node(Node::new(
            "return_read",
            NodeKind::Return {
                outputs: BTreeMap::from([(result.to_string(), ValueType::Float)]),
            },
        ));
        graph
            .connect_execution("begin_read", "then", "return_read")
            .unwrap();
        graph
            .connect(
                "read",
                &read.outputs().keys().next().unwrap().to_string(),
                "return_read",
                &result.to_string(),
            )
            .unwrap();
        graph.add_node(Node::new("begin_write", NodeKind::BeginPlay));
        graph.add_node(Node::new(
            "write",
            NodeKind::LibraryFunction {
                call: write.clone(),
            },
        ));
        graph.add_node(Node::new(
            "input",
            NodeKind::Const {
                value: Value::Float(19.),
            },
        ));
        graph.add_node(Node::new(
            "return_write",
            NodeKind::Return {
                outputs: Default::default(),
            },
        ));
        graph
            .connect_execution("begin_write", "then", "write")
            .unwrap();
        graph
            .connect_execution("write", "then", "return_write")
            .unwrap();
        graph
            .connect(
                "input",
                "out",
                "write",
                &write.inputs().keys().next().unwrap().to_string(),
            )
            .unwrap();
        for node in ["read", "write"] {
            program.sources.nodes.insert(
                (graph_id, node.into()),
                SourceLocation {
                    owner: owner_source,
                    graph: graph_id,
                    node: Some(ids.generate()),
                    pin: None,
                    port: None,
                },
            );
        }
        program.graphs.insert(graph_id, Arc::new(graph));
        program.entries.insert(
            query,
            CompiledEntry {
                graph: graph_id,
                node: "begin_read".into(),
                inputs: vec![],
                outputs: vec![EntryPort {
                    id: result,
                    name: "result".into(),
                    ty: ValueType::Float,
                }],
            },
        );
        program.entries.insert(
            effect,
            CompiledEntry {
                graph: graph_id,
                node: "begin_write".into(),
                inputs: vec![],
                outputs: vec![],
            },
        );

        let program = Arc::new(program);
        let site = BindingOwner {
            project,
            asset: asset.into_raw(),
            slot,
        };
        let source = OwnerLocalSource {
            owner: site,
            kind: ObjectKind::UiWidget,
            object: target.into_raw(),
        };
        let plan = InstanceBindingPlan {
            binding_owner: site,
            endpoint_source: endpoint,
            definition_source,
            bindings: BTreeMap::from([(binding, ResolvedBinding::Local(source))]),
            initial_values: Default::default(),
            variable_bindings: Default::default(),
            imports: Default::default(),
        };
        let input = Arc::new(PreparedRunInput {
            compiled: cell_publish::compile::CompiledRunInput {
                frozen,
                entry: crate::run_compile::RunEntryKind::Ui,
                programs: BTreeMap::from([(key, program.clone())]),
                binding_plans: BTreeMap::from([(key, plan.clone())]),
                library_catalog: Arc::new(vec![]),
                resources: vec![endpoint],
                compiler_fingerprint: fingerprint,
            },
            function_libraries: Arc::default(),
            sync_functions: Default::default(),
            scenes: Default::default(),
            trial_graph: None,
        });
        let mut host = ProbeHost {
            ui: RuntimeUiHost::new(
                input,
                registry,
                eui::FontAtlas::default_shared(),
                eui::UiTextureAtlas::default_shared(),
                Theme::dark(),
            ),
            allowed: vec![read, write],
            seen: 0,
            errors: vec![],
        };
        host.ui
            .set_region_size("main", Vec2::new(480., 400.))
            .unwrap();
        let mut session = RunSession::new(Default::default(), Default::default()).unwrap();
        session.freeze_resources(vec![endpoint]).unwrap();
        let owner = session.create_owner(OwnerKind::Ui, None).unwrap();
        session.prepare_owner(owner, &mut host).unwrap();
        let sources = host
            .ui
            .prepare_binding_asset(owner, &frozen_asset, site)
            .unwrap();
        let objects = sources
            .into_iter()
            .map(|source| {
                (
                    source,
                    session.register_binding_object(owner, source).unwrap(),
                )
            })
            .collect::<Vec<_>>();
        host.ui.bind_binding_objects(owner, &objects).unwrap();
        let instance = session
            .register_instance_plan(owner, program, plan, &host)
            .unwrap();
        ApplicationHost::bind_instance(&mut host.ui, owner, Some(instance)).unwrap();
        session.mount_owner(owner, &mut host).unwrap();
        UiFixture {
            session,
            host,
            instance,
            target,
            other,
            query,
            effect,
            result,
        }
    }
    impl UiFixture {
        fn run(&mut self, entry: EntryKey) {
            self.session
                .start(self.instance, entry, Default::default())
                .unwrap();
            self.drain();
        }
        fn drain(&mut self) {
            for _ in 0..64 {
                self.session.tick(Duration::ZERO, &mut self.host).unwrap();
                if self.session.observe().tasks == 0 {
                    return;
                }
            }
            panic!("real numeric UI VM did not finish");
        }
        fn number(&self, node: UiNodeId) -> f64 {
            self.host
                .ui
                .driver(self.instance.owner)
                .unwrap()
                .get_number(node)
                .unwrap()
        }
    }
    #[test]
    fn real_vm_number_proof_reads_and_clamps_only_its_bound_target() {
        let mut f = real_ui_fixture("Slider", false);
        let original = f.number(f.target);
        let other = f.number(f.other);
        f.run(f.query);
        assert_eq!(
            f.session.take_completed()[0].values[&f.result],
            Value::Float(original)
        );
        f.run(f.effect);
        assert_eq!(f.number(f.target), 10.); // original driver clamps the real input 19
        assert_eq!(f.number(f.other), other);
        f.run(f.query);
        assert_eq!(
            f.session.take_completed().last().unwrap().values[&f.result],
            Value::Float(10.)
        );
        assert_eq!(f.host.seen, 3);
        assert!(f.host.errors.is_empty());
        assert!(f.session.observe().diagnostics.is_empty());
    }
    #[test]
    fn real_vm_number_proof_rejects_sensitive_and_non_number_before_owned_values() {
        for (tag, sensitive, kind, field) in [
            (
                "TextInput",
                false,
                LibraryCallErrorKind::Input,
                "runtime.type",
            ),
            (
                "TextInput",
                true,
                LibraryCallErrorKind::Permission,
                "runtime.sensitive",
            ),
            (
                "Checkbox",
                false,
                LibraryCallErrorKind::Input,
                "runtime.type",
            ),
        ] {
            let mut f = real_ui_fixture(tag, sensitive);
            if tag == "TextInput" && !sensitive {
                f.host
                    .ui
                    .driver_mut(f.instance.owner)
                    .unwrap()
                    .set_text(
                        f.target,
                        &"x".repeat(ui_editor_frontend::runtime_instance::MAX_RUNTIME_VALUE_BYTES),
                    )
                    .unwrap();
            }
            let before = f
                .host
                .ui
                .driver(f.instance.owner)
                .unwrap()
                .retained_value_bytes();
            f.run(f.query);
            let error = f.host.errors.last().unwrap();
            assert_eq!(error.kind, kind);
            assert_eq!(error.field.as_deref(), Some(field));
            assert!(!error.message.contains("PRIVATE_VALUE"));
            assert_eq!(
                f.host
                    .ui
                    .driver(f.instance.owner)
                    .unwrap()
                    .retained_value_bytes(),
                before
            );
            let mut f = real_ui_fixture(tag, sensitive);
            f.run(f.effect);
            assert_eq!(f.host.errors.last().unwrap().kind, kind);
        }
    }
    #[test]
    fn real_vm_number_proof_rejects_unmounted_closing_and_closed_driver() {
        for mode in 0..3 {
            let mut f = real_ui_fixture("Slider", false);
            match mode {
                0 => f
                    .host
                    .ui
                    .inject_runtime_fault(f.instance.owner, RuntimeUiTestFault::Unmounted)
                    .unwrap(),
                1 => f
                    .host
                    .ui
                    .inject_runtime_fault(f.instance.owner, RuntimeUiTestFault::Closing)
                    .unwrap(),
                _ => f
                    .host
                    .ui
                    .driver_mut(f.instance.owner)
                    .unwrap()
                    .close()
                    .unwrap(),
            }
            f.run(f.query);
            assert_eq!(f.host.errors.len(), 1);
            assert_eq!(
                f.host.errors[0].kind,
                if mode == 2 {
                    LibraryCallErrorKind::Permission
                } else {
                    LibraryCallErrorKind::Unavailable
                }
            );
            if mode != 2 {
                assert_eq!(f.number(f.other), 0.);
            } else {
                assert_eq!(
                    f.host
                        .ui
                        .driver(f.instance.owner)
                        .unwrap()
                        .get_number(f.other)
                        .unwrap_err()
                        .field,
                    "runtime.closed"
                );
            }
        }
    }
    #[test]
    fn real_vm_number_proof_rechecks_host_record_identity_and_object_generation() {
        for mode in 0..6 {
            let mut f = real_ui_fixture("Slider", false);
            let fault = match mode {
                0 => RuntimeUiTestFault::InstanceGeneration,
                1 => RuntimeUiTestFault::BindingSlot,
                2 => RuntimeUiTestFault::SourceResource,
                3 => RuntimeUiTestFault::ObjectGeneration(f.target),
                4 => RuntimeUiTestFault::RemoveObject(f.target),
                _ => RuntimeUiTestFault::AliasObject {
                    target: f.target,
                    other: f.other,
                },
            };
            f.host
                .ui
                .inject_runtime_fault(f.instance.owner, fault)
                .unwrap();
            f.run(f.effect);
            assert_eq!(f.host.errors.len(), 1, "mode {mode}");
            assert_eq!(
                f.host.errors[0].kind,
                LibraryCallErrorKind::Permission,
                "mode {mode}"
            );
            assert_eq!(f.number(f.target), 0.);
            assert_eq!(f.number(f.other), 0.);
        }
    }
    #[test]
    fn real_vm_number_write_preserves_aggregate_state_budget() {
        let mut f = real_ui_fixture("Slider", false);
        let bytes = f
            .host
            .ui
            .driver(f.instance.owner)
            .unwrap()
            .retained_value_bytes();
        f.host.ui.set_source_byte_budget(0);
        f.run(f.effect);
        assert_eq!(
            f.host.errors.last().unwrap().kind,
            LibraryCallErrorKind::Budget
        );
        assert_eq!(f.number(f.target), 0.);
        assert_eq!(
            f.host
                .ui
                .driver(f.instance.owner)
                .unwrap()
                .retained_value_bytes(),
            bytes
        );
    }
    #[test]
    fn real_vm_number_proof_respects_host_pause_and_real_runtime_pause() {
        let mut f = real_ui_fixture("Slider", false);
        f.host.ui.synchronize_gate(RunState::Paused).unwrap();
        f.run(f.effect); // Runtime is Running; Host's independent gate must still win.
        assert_eq!(f.host.errors.last().unwrap().code, "cell.library.ui.paused");
        assert_eq!(f.number(f.target), 0.);
        let mut closing = real_ui_fixture("Slider", false);
        closing.host.ui.synchronize_gate(RunState::Stopped).unwrap();
        closing.run(closing.effect);
        assert_eq!(
            closing.host.errors.last().unwrap().code,
            "cell.library.ui.closing"
        );
        assert_eq!(closing.number(closing.target), 0.);
        let mut f = real_ui_fixture("Slider", false);
        f.session
            .start(f.instance, f.effect, Default::default())
            .unwrap();
        f.session.pause().unwrap();
        f.host.ui.synchronize_gate(RunState::Paused).unwrap();
        f.session.tick(Duration::ZERO, &mut f.host).unwrap();
        assert_eq!(f.host.seen, 0);
        assert_eq!(f.number(f.target), 0.);
        f.session.resume().unwrap();
        f.host.ui.synchronize_gate(RunState::Running).unwrap();
        f.drain();
        assert!(f.host.errors.is_empty());
        assert_eq!(f.number(f.target), 10.);
    }
    #[test]
    fn real_vm_number_proof_allows_only_explicit_debug_scope_during_stop_world() {
        let mut f = real_ui_fixture("Slider", false);
        let task = f
            .session
            .start(f.instance, f.effect, Default::default())
            .unwrap();
        let target = f
            .session
            .debug_targets(16)
            .unwrap()
            .into_iter()
            .find(|target| target.scope.task == task)
            .unwrap();
        let mut lease = f.session.debug_pause(target.task, 0).unwrap();
        f.host.ui.synchronize_gate(RunState::Paused).unwrap();
        let mut completed = false;
        for _ in 0..64 {
            let report = if lease.core_pause_generation.is_some() {
                f.session
                    .debug_control(&lease, DebugCommand::StepInto, &mut f.host)
            } else {
                f.session.debug_advance(&lease, &mut f.host)
            }
            .unwrap();
            if matches!(report.state, cell_runtime::DebugTargetState::Completed) {
                completed = true;
                break;
            }
            lease = report.lease.expect("real nonterminal debug lease");
        }
        assert!(completed, "the real selected debug VM must complete");
        assert_eq!(f.host.seen, 1);
        assert!(f.host.errors.is_empty(), "{:?}", f.host.errors);
        assert_eq!(f.number(f.target), 10.);
        assert_eq!(f.host.ui.current_debug_scope(), None);
        assert_eq!(f.host.ui.current_input_gate(), RuntimeInputGate::Paused);
    }
}
