//! QA-only author Definition -> compiler -> Runtime numeric batch probe.
//! This is not a Plot production binding or a JSON Host ABI.
use blueprint as vm;
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_player::functions::builtin;
use cell_runtime::*;
use std::{collections::BTreeMap, sync::Arc, time::Duration};

pub struct Authored {
    pub program: vm::CompiledProgram,
    pub selector: vm::NumericFunctionSelector,
    pub source: vm::DefinitionSourceKey,
    pub nodes: usize,
    pub source_node: Option<NodeId>,
}
pub struct BuiltinHost;
impl HostDispatcher for BuiltinHost {
    fn library_function(
        &mut self,
        _scope: &vm::InvocationScope,
        _call: &vm::EffectCallId,
        binding: &vm::CompiledLibraryCall,
        args: vm::NamedValues,
        _policy: LibraryHostPolicy,
    ) -> Result<vm::NamedValues, vm::LibraryCallError> {
        builtin::invoke(builtin::catalog(), binding, args)
    }
}
fn connect(definition: &mut BlueprintDefinition, from: NodeId, key: &str, to: NodeId, input: &str) {
    let pin = |id, key: &str| {
        let node = definition.graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.id == id)
            .unwrap();
        let i = (0..node.pin_count())
            .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
            .unwrap_or_else(|| panic!("missing pin {key} on {:?}", node.template));
        node.pins[i]
    };
    let edge = ConnectionData {
        from_node: from,
        from_pin: pin(from, key),
        to_node: to,
        to_pin: pin(to, input),
    };
    definition.graphs[0].data.connections.push(edge);
}
pub fn authored(kind: &str) -> Result<Authored, String> {
    let mut ids = SystemIdGenerator;
    let mut definition = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let export = ids.generate();
    let x = ids.generate();
    let y = ids.generate();
    let valid = ids.generate();
    let has_valid = kind == "reciprocal";
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: format!("QA {kind}"),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![PortDeclaration {
            id: x,
            name: "x".into(),
            data_type: PinType::Number,
        }],
        outputs: std::iter::once(PortDeclaration {
            id: y,
            name: "y".into(),
            data_type: PinType::Number,
        })
        .chain(has_valid.then_some(PortDeclaration {
            id: valid,
            name: "valid".into(),
            data_type: PinType::Boolean,
        }))
        .collect(),
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(export));
    let entry_id = entry.id;
    let mut returned = NodeData::new(ids.generate(), NodeTemplate::Return);
    returned.property = NodeProperty::Export(Some(export));
    let returned_id = returned.id;
    let mut nodes = vec![entry, returned];
    let mut wiring = Vec::<(NodeId, String, NodeId, String)>::new();
    let mut locals = Vec::new();
    if kind == "piecewise" {
        let mut comparison = NodeData::new(ids.generate(), NodeTemplate::Compare);
        comparison.property = NodeProperty::Comparison(CompareMode::Less);
        let compare_id = comparison.id;
        let mut zero = NodeData::new(ids.generate(), NodeTemplate::Float);
        zero.property = NodeProperty::Float(0.);
        let zero_id = zero.id;
        let mut negative = NodeData::new(ids.generate(), NodeTemplate::Float);
        negative.property = NodeProperty::Float(-2.);
        let negative_id = negative.id;
        let mut positive = NodeData::new(ids.generate(), NodeTemplate::Float);
        positive.property = NodeProperty::Float(2.);
        let positive_id = positive.id;
        let branch = NodeData::new(ids.generate(), NodeTemplate::Branch);
        let branch_id = branch.id;
        let local = ids.generate();
        locals.push(LocalVariableDeclaration {
            id: local,
            name: "branch result".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
        let mut set_negative = NodeData::new(ids.generate(), NodeTemplate::SetLocal);
        set_negative.property = NodeProperty::Local(Some(local));
        let set_negative_id = set_negative.id;
        let mut set_positive = NodeData::new(ids.generate(), NodeTemplate::SetLocal);
        set_positive.property = NodeProperty::Local(Some(local));
        let set_positive_id = set_positive.id;
        let mut get = NodeData::new(ids.generate(), NodeTemplate::GetLocal);
        get.property = NodeProperty::Local(Some(local));
        let get_id = get.id;
        nodes.extend([
            comparison,
            zero,
            negative,
            positive,
            branch,
            set_negative,
            set_positive,
            get,
        ]);
        wiring.extend([
            (entry_id, "then".into(), branch_id, "exec".into()),
            (entry_id, x.to_string(), compare_id, "a".into()),
            (zero_id, "value".into(), compare_id, "b".into()),
            (compare_id, "result".into(), branch_id, "condition".into()),
            (branch_id, "true".into(), set_negative_id, "exec".into()),
            (branch_id, "false".into(), set_positive_id, "exec".into()),
            (negative_id, "value".into(), set_negative_id, "value".into()),
            (positive_id, "value".into(), set_positive_id, "value".into()),
            (set_negative_id, "then".into(), returned_id, "exec".into()),
            (set_positive_id, "then".into(), returned_id, "exec".into()),
            (get_id, "out".into(), returned_id, y.to_string()),
        ]);
    } else {
        let function = if has_valid { "try_divide" } else { kind };
        let catalog = builtin::catalog()
            .iter()
            .find(|e| {
                e.library.id == "org.cell.math" && e.reference.identity.function_id == function
            })
            .ok_or("missing builtin math function")?;
        let import = ids.generate();
        definition.library_imports.push(LibraryImport {
            reference_owner: None,
            id: import,
            library: (*catalog.library).clone(),
            callables: vec![catalog.reference.clone()],
            package_source: None,
        });
        let binding = vm::CompiledLibraryCall::new(
            catalog.reference.clone(),
            &catalog.library,
            &catalog.reference.identity.contract_digest,
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
        let mut call = NodeData::new(ids.generate(), NodeTemplate::LibraryCall);
        call.property = NodeProperty::LibraryCall(LibraryCallProperty {
            import: Some(import),
            function_id: function.into(),
            ..Default::default()
        });
        let call_id = call.id;
        nodes.push(call);
        let input = binding
            .inputs()
            .iter()
            .find(|(_, p)| p.key == if has_valid { "rhs" } else { "value" })
            .unwrap()
            .0;
        let result = binding
            .outputs()
            .iter()
            .find(|(_, p)| p.key == "result")
            .unwrap()
            .0;
        wiring.extend([
            (entry_id, "then".into(), returned_id, "exec".into()),
            (entry_id, x.to_string(), call_id, input.to_string()),
            (call_id, result.to_string(), returned_id, y.to_string()),
        ]);
        if has_valid {
            let p = binding
                .outputs()
                .iter()
                .find(|(_, p)| p.key == "valid")
                .unwrap()
                .0;
            wiring.push((call_id, p.to_string(), returned_id, valid.to_string()));
        }
    }
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: format!("QA {kind}"),
        locals,
        data: GraphData {
            nodes,
            connections: vec![],
            presentation: Default::default(),
        },
    });
    for i in 0..definition.graphs[0].data.nodes.len() {
        let mut n = definition.graphs[0].data.nodes[i].clone();
        if n.template.has_dynamic_signature() {
            n.dynamic_pins =
                node_signature(&definition, graph, &n, &[]).map_err(|e| e.to_string())?;
            let ns = NamespacedIdGenerator::new(*n.id.as_raw());
            n.pins = n
                .dynamic_pins
                .iter()
                .map(|p| ns.derive(format!("pin/{}", p.id)))
                .collect();
        }
        definition.graphs[0].data.nodes[i] = n;
    }
    for (from, key, to, input) in wiring {
        connect(&mut definition, from, &key, to, &input);
    }
    definition
        .validate(Default::default())
        .map_err(|e| e.to_string())?;
    let before = serde_json::to_vec(&definition).unwrap();
    let owner = vm::SourceOwner {
        project: ids.generate::<vm::OwnerId>().into_raw(),
        resource: ids.generate::<vm::OwnerId>().into_raw(),
        definition: definition.id,
    };
    let source = vm::DefinitionSourceKey {
        definition: definition.id,
        resource: vm::FrozenResourceRef {
            project: owner.project,
            resource: owner.resource,
            kind: vm::ResourceKind::BlueprintLibrary,
            version: vm::ResourceVersion::Author {
                project_revision: 1,
                document_revision: 1,
                fingerprint: [17; 32],
            },
        },
    };
    let program =
        blueprint_compiler::compile_definition(blueprint_compiler::CompileDefinitionInput {
            owner,
            source,
            definition: &definition,
            required_bindings: &BTreeMap::new(),
            host_specs: &[],
            library_catalog: builtin::catalog(),
            imports: &BTreeMap::new(),
            module: blueprint_compiler::CompileModuleKind::Utility,
        })
        .map_err(|e| e.to_string())?;
    assert_eq!(serde_json::to_vec(&definition).unwrap(), before);
    Ok(Authored {
        program,
        selector: vm::NumericFunctionSelector {
            function: export,
            x,
            y,
            valid: has_valid.then_some(valid),
        },
        source,
        nodes: definition.graphs[0].data.nodes.len(),
        source_node: definition.graphs[0]
            .data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::LibraryCall)
            .map(|n| n.id),
    })
}
pub fn session(
    kind: &str,
) -> Result<
    (
        RunSession,
        vm::InstanceHandle,
        NumericFunctionHandle,
        (usize, Option<NodeId>),
    ),
    String,
> {
    let f = authored(kind)?;
    let mut run =
        RunSession::new(Default::default(), Default::default()).map_err(|e| e.to_string())?;
    run.freeze_resources(vec![f.source.resource])
        .map_err(|e| e.to_string())?;
    let owner = run
        .create_owner(OwnerKind::Application, None)
        .map_err(|e| e.to_string())?;
    let instance = run
        .register_instance(owner, Arc::new(f.program), Default::default(), &BuiltinHost)
        .map_err(|e| e.to_string())?;
    run.mount_owner(owner, &mut BuiltinHost)
        .map_err(|e| e.to_string())?;
    let plan = run
        .numeric_function(instance, f.selector)
        .map_err(|e| e.to_string())?;
    Ok((run, instance, plan, (f.nodes, f.source_node)))
}
pub fn evaluate(
    kind: &str,
    xs: Vec<f64>,
    limits: NumericBatchLimits,
) -> Result<NumericBatchResult, String> {
    let (mut run, i, plan, _) = session(kind)?;
    let job = run
        .begin_numeric_batch(i, plan, Default::default(), xs, limits)
        .map_err(|e| e.to_string())?;
    for _ in 0..10000 {
        if let Some(r) = run
            .take_numeric_batch_result(job)
            .map_err(|e| e.to_string())?
        {
            return Ok(r);
        }
        run.tick(Duration::ZERO, &mut BuiltinHost)
            .map_err(|e| e.to_string())?;
    }
    Err("numeric QA batch did not finish".into())
}
pub fn summary() -> Result<serde_json::Value, String> {
    let mut curves = Vec::new();
    for kind in ["sin", "exp", "reciprocal", "piecewise"] {
        let result = evaluate(kind, vec![-2., -1., 0., 1., 2.], Default::default())
            .map_err(|e| format!("{kind}: {e}"))?;
        if !result
            .samples
            .iter()
            .all(|s| s.x.is_finite() && s.y.is_finite())
        {
            return Err("nonfinite numeric QA result".into());
        }
        curves.push(serde_json::json!({"function":kind,"samples":result.samples.iter().map(|s|serde_json::json!({"x":s.x,"y":s.y,"valid":s.valid})).collect::<Vec<_>>(),"vm_steps":result.steps,"logical_retained_bytes":result.retained_bytes}));
    }
    let (mut budget_run, bi, bp, _) = session("sin")?;
    let bj = budget_run
        .begin_numeric_batch(
            bi,
            bp,
            Default::default(),
            vec![1., 2.],
            NumericBatchLimits {
                steps: 1,
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
    let mut budget = false;
    for _ in 0..1000 {
        match budget_run.take_numeric_batch_result(bj) {
            Err(error) => {
                budget = error.kind == RuntimeErrorKind::Budget;
                break;
            }
            Ok(Some(_)) => break,
            Ok(None) => {
                budget_run
                    .tick(Duration::ZERO, &mut BuiltinHost)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    let (mut run, i, plan, _) = session("sin")?;
    let job = run
        .begin_numeric_batch(
            i,
            plan,
            Default::default(),
            vec![1.; 64],
            Default::default(),
        )
        .map_err(|e| e.to_string())?;
    run.cancel_numeric_batch(job, &mut BuiltinHost)
        .map_err(|e| e.to_string())?;
    let cancelled = run.take_numeric_batch_result(job).is_err();
    if !budget || !cancelled {
        return Err("budget/cancel QA failed".into());
    }
    Ok(
        serde_json::json!({"qa_only":true,"pipeline":"BlueprintDefinition -> compiler -> Runtime numeric batch -> builtin math","curves":curves,"budget_rejected":budget,"cancelled":cancelled}),
    )
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    match summary() {
        Ok(value) => println!("{}", serde_json::to_string_pretty(&value).unwrap()),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {}
#[cfg(target_arch = "wasm32")]
static OUTPUT: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn probe_run() -> u32 {
    let (code, text) = match summary() {
        Ok(v) => (0, v.to_string()),
        Err(e) => (1, serde_json::json!({"error":e}).to_string()),
    };
    *OUTPUT.lock().unwrap() = text.into_bytes();
    code
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn probe_result_ptr() -> usize {
    OUTPUT.lock().unwrap().as_ptr() as usize
}
#[cfg(target_arch = "wasm32")]
#[unsafe(no_mangle)]
pub extern "C" fn probe_result_len() -> usize {
    OUTPUT.lock().unwrap().len()
}
