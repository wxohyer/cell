use crate::*;
use blueprint::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
use cell_runtime::{HostDispatcher, OwnerKind, RunState};
use std::{collections::BTreeMap, sync::Arc, time::Duration};

#[derive(Default)]
struct Host {
    prepared: Vec<OwnerHandle>,
    retired: Vec<OwnerHandle>,
    fail_bind: bool,
}
impl HostDispatcher for Host {
    fn prepare_owner(
        &mut self,
        owner: OwnerHandle,
        _: OwnerKind,
        _: Option<OwnerHandle>,
    ) -> Result<(), String> {
        self.prepared.push(owner);
        Ok(())
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.retired.push(owner);
    }
}
impl ApplicationHost<RuntimeAsset> for Host {
    fn prepare_asset(
        &mut self,
        _: OwnerHandle,
        _: &RuntimeAsset,
    ) -> Result<Vec<LocalSource>, String> {
        Ok(vec![])
    }
    fn bind_objects(
        &mut self,
        _: OwnerHandle,
        _: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        if self.fail_bind {
            Err("injected bind failure".into())
        } else {
            Ok(())
        }
    }
}

pub(crate) fn fixture() -> (RuntimeDescriptor, blueprint_definition::VariableId) {
    let mut ids = SequenceIdGenerator::new(97_000_000);
    let project = ids.next_raw();
    let asset = ids.next_raw();
    let revision = ids.next_raw();
    let source = FrozenResourceRef {
        project,
        resource: asset,
        kind: ResourceKind::Blueprint,
        version: ResourceVersion::Published { revision },
    };
    let key = RuntimeAssetKey {
        asset,
        pinned: Some(revision),
    };
    let owner = SourceOwner {
        project,
        resource: asset,
        definition: ids.generate(),
    };
    let code_source = DefinitionSourceKey {
        resource: source,
        definition: owner.definition,
    };
    let mut program = CompiledProgram::new_with_source(owner, code_source).unwrap();
    let variable = ids.generate();
    program
        .variables
        .insert(variable, (ValueType::Int, Value::Int(0)));
    let mut graph = Graph::new();
    graph.add_node(Node::new("begin", NodeKind::BeginPlay));
    graph.add_node(Node::new(
        "value",
        NodeKind::Const {
            value: Value::Int(42),
        },
    ));
    graph.add_node(Node::new(
        "set",
        NodeKind::SetVariable {
            variable,
            ty: ValueType::Int,
        },
    ));
    graph.connect("value", "out", "set", "value").unwrap();
    graph.connect_execution("begin", "then", "set").unwrap();
    let graph_id = ids.generate();
    let entry = EntryKey::Task(ids.generate());
    program.graphs.insert(graph_id, Arc::new(graph));
    program.entries.insert(
        entry,
        CompiledEntry {
            graph: graph_id,
            node: "begin".into(),
            inputs: vec![],
            outputs: vec![],
        },
    );
    program.startup.push(entry);
    let plan = InstanceBindingPlan {
        binding_owner: BindingOwner {
            project,
            asset,
            slot: ids.generate(),
        },
        endpoint_source: source,
        definition_source: code_source,
        bindings: BTreeMap::new(),
        initial_values: BTreeMap::new(),
        variable_bindings: BTreeMap::new(),
        imports: BTreeMap::new(),
    };
    (
        RuntimeDescriptor {
            project,
            entry: RunEntryKind::Blueprint,
            root: key,
            assets: BTreeMap::from([(
                key,
                RuntimeAsset {
                    source,
                    payload: Arc::from([]),
                },
            )]),
            programs: BTreeMap::from([(key, Arc::new(program))]),
            binding_plans: BTreeMap::from([(key, plan)]),
            resources: vec![source],
            library_types: vec![],
        },
        variable,
    )
}

#[test]
fn independent_descriptor_executes_without_an_editor_and_retires_on_stop() {
    let (input, variable) = fixture();
    let mut host = Host::default();
    let mut run = ApplicationRun::start(Arc::new(input), &mut host).unwrap();
    let instance = run.root_instance().unwrap();
    assert_eq!(
        run.session().variable(instance, variable).unwrap(),
        Value::Int(0)
    );
    run.pause().unwrap();
    assert_eq!(run.observe().state, RunState::Paused);
    run.resume().unwrap();
    for _ in 0..32 {
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        if run.observe().tasks == 0 {
            break;
        }
    }
    assert_eq!(
        run.session().variable(instance, variable).unwrap(),
        Value::Int(42)
    );
    run.stop(&mut host);
    run.stop(&mut host);
    assert_eq!(run.observe().state, RunState::Stopped);
    assert_eq!(host.retired, host.prepared);
}

#[test]
fn mismatched_fixed_revision_rejects_and_retires_candidate() {
    let (mut input, _) = fixture();
    input.assets.get_mut(&input.root).unwrap().source.version = ResourceVersion::Published {
        revision: SequenceIdGenerator::new(98_000_000).next_raw(),
    };
    let mut host = Host::default();
    let error = ApplicationRun::start(Arc::new(input), &mut host)
        .err()
        .unwrap();
    assert!(error.contains("固定版本"));
    assert_eq!(host.retired, host.prepared);
}

#[test]
fn domain_prepare_failure_rolls_back_application_and_child() {
    let (mut input, _) = fixture();
    input.entry = RunEntryKind::Ui;
    input.programs.clear();
    input.binding_plans.clear();
    input.assets.get_mut(&input.root).unwrap().source.kind = ResourceKind::Ui;
    input.resources = vec![input.assets[&input.root].source];
    let mut host = Host {
        fail_bind: true,
        ..Default::default()
    };
    let error = ApplicationRun::start(Arc::new(input), &mut host)
        .err()
        .unwrap();
    assert_eq!(error, "injected bind failure");
    assert_eq!(host.prepared.len(), 2);
    assert_eq!(host.retired.len(), 2);
    for owner in host.prepared {
        assert_eq!(host.retired.iter().filter(|x| **x == owner).count(), 1);
    }
}

#[test]
fn pathtrace_is_an_explicit_unsupported_capability() {
    assert!(require_pathtrace().unwrap_err().starts_with("Unsupported:"));
}
