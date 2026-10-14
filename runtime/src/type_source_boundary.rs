//! Every installed payload must match the trusted frozen library closure.
//! Core type metadata alone cannot authorize a Run source.
use crate::*;
use blueprint::*;
use blueprint_definition::GraphId;
struct Scan<'a> {
    manifest: &'a crate::library_types::LibraryTypeManifest,
    remaining: usize,
    graphs: [usize; 64],
    graph_count: usize,
}
impl Scan<'_> {
    fn charge(&mut self, n: usize) -> RuntimeResult<()> {
        self.remaining = self.remaining.checked_sub(n).ok_or_else(|| {
            RuntimeError::new(
                RuntimeErrorKind::Budget,
                "Runtime type source scan exceeds validation scratch budget",
            )
        })?;
        Ok(())
    }
    fn key(&mut self, key: &TypeKey) -> RuntimeResult<()> {
        self.charge(std::mem::size_of::<TypeKey>())?;
        self.manifest.validate_key(key).map_err(|mut error| {
            error.kind = RuntimeErrorKind::Protocol;
            error
        })
    }
    fn source(&mut self, source: &std::sync::Arc<LibraryTypeSource>) -> RuntimeResult<()> {
        self.charge(std::mem::size_of::<std::sync::Arc<LibraryTypeSource>>())?;
        self.manifest.validate_source(source)
    }
    fn ty(&mut self, ty: &ValueType) -> RuntimeResult<()> {
        self.charge(std::mem::size_of::<ValueType>())?;
        if let ValueType::Typed(key) = ty {
            self.key(key)?;
        }
        Ok(())
    }
    fn value(&mut self, value: &Value) -> RuntimeResult<()> {
        if !matches!(value, Value::Array(_) | Value::Struct(_) | Value::Enum(_)) {
            return self.charge(std::mem::size_of::<Value>());
        }
        let _cost = visit_value(value, Default::default(), |value| {
            let key = match value {
                Value::Array(v) => Some(v.ty()),
                Value::Struct(v) => Some(v.ty()),
                Value::Enum(v) => Some(v.ty()),
                _ => None,
            };
            if let Some(key) = key {
                self.manifest
                    .validate_value_source(key)
                    .map_err(|error| error.to_string())?;
            }
            Ok(())
        })
        .map_err(|message| RuntimeError::new(RuntimeErrorKind::Protocol, message))?;
        // Traversal has Core's per-value nodes/depth/bytes bounds. It borrows
        // shared backing; only the reference slot belongs to this scan, not a
        // new cumulative retained-value charge for every immutable alias.
        self.charge(std::mem::size_of::<Value>())
    }
    fn graph(&mut self, graph: &Graph) -> RuntimeResult<()> {
        let pointer = graph as *const Graph as usize;
        if self.graphs[..self.graph_count].contains(&pointer) {
            return Ok(());
        }
        if self.graph_count >= self.graphs.len()
            || self.graph_count >= blueprint_definition::DefinitionLimits::default().graphs
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "Runtime type source scan exceeds graph budget",
            ));
        }
        self.graphs[self.graph_count] = pointer;
        self.graph_count += 1;
        self.charge(std::mem::size_of::<Graph>())?;
        for node in graph.nodes.values() {
            self.charge(std::mem::size_of::<Node>())?;
            for ty in node.input_types.values().chain(node.output_types.values()) {
                self.ty(ty)?;
            }
            // Public CompiledProgram data may contain redundant node kinds/maps;
            // inspect the authoritative kind as well as the projected Pin maps.
            match &node.kind {
                NodeKind::ArrayMake { ty, element, .. }
                | NodeKind::ArrayGet { ty, element }
                | NodeKind::ArraySet { ty, element } => {
                    self.key(ty)?;
                    self.ty(element)?;
                }
                NodeKind::StructMake { ty, fields } => {
                    self.key(ty)?;
                    for field in fields.values() {
                        self.ty(field)?;
                    }
                }
                NodeKind::StructGet { ty, field_type, .. }
                | NodeKind::StructSet { ty, field_type, .. } => {
                    self.key(ty)?;
                    self.ty(field_type)?;
                }
                NodeKind::EnumConst { ty, .. }
                | NodeKind::EnumIs { ty, .. }
                | NodeKind::ForEach { ty, .. } => self.key(ty)?,
                NodeKind::GetLocal { ty, .. }
                | NodeKind::SetLocal { ty, .. }
                | NodeKind::Input { ty, .. }
                | NodeKind::GetVariable { ty, .. }
                | NodeKind::SetVariable { ty, .. }
                | NodeKind::GetBinding { ty, .. }
                | NodeKind::Cast { ty }
                | NodeKind::GetPublicProperty { ty, .. }
                | NodeKind::Event { ty, .. }
                | NodeKind::AsyncWait { ty, .. } => self.ty(ty)?,
                NodeKind::Const { value } => self.value(value)?,
                NodeKind::SubGraph {
                    graph, output_ty, ..
                } => {
                    self.ty(output_ty)?;
                    self.graph(graph)?;
                }
                NodeKind::Output { expected, .. } => self.ty(expected)?,
                NodeKind::Return { outputs } => {
                    for ty in outputs.values() {
                        self.ty(ty)?;
                    }
                }
                NodeKind::HostQuery {
                    inputs, outputs, ..
                }
                | NodeKind::HostCommand {
                    inputs, outputs, ..
                }
                | NodeKind::HostTask {
                    inputs, outputs, ..
                }
                | NodeKind::CallFunction {
                    inputs, outputs, ..
                }
                | NodeKind::CallTask {
                    inputs, outputs, ..
                }
                | NodeKind::PublicCall {
                    inputs, outputs, ..
                } => {
                    for ty in inputs.values().chain(outputs.values()) {
                        self.ty(ty)?;
                    }
                }
                NodeKind::EmitEvent { inputs, .. } => {
                    for ty in inputs.values() {
                        self.ty(ty)?;
                    }
                }
                NodeKind::WaitEvent { outputs, .. } => {
                    for ty in outputs.values() {
                        self.ty(ty)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
pub(crate) fn validate_program_type_sources(
    program: &CompiledProgram,
    manifest: &crate::library_types::LibraryTypeManifest,
) -> RuntimeResult<()> {
    // A small pointer set (at most the existing 64 unique graphs) prevents alias
    // DAGs from multiplying work. Validation scratch has the same finite Core
    // ceiling; no source String backing is cloned or charged per alias here.
    let mut scan = Scan {
        manifest,
        remaining: MAX_PREPARED_SCRATCH_BYTES,
        graphs: [0; 64],
        graph_count: 0,
    };
    for source in program.library_type_sources.values() {
        scan.source(source)?;
    }
    for call in &program.required_library_calls {
        if let Some(source) = call.type_source() {
            scan.source(source)?;
        }
        for id in call.parameters().keys() {
            scan.ty(call.parameter_value_type(id).expect("frozen parameter"))?;
        }
    }
    for (key, declaration) in &program.types {
        scan.key(key)?;
        manifest.validate_layout(key, declaration)?;
        match declaration {
            CompiledTypeDeclaration::Array { element, .. } => scan.ty(element)?,
            CompiledTypeDeclaration::Struct { fields } => {
                for field in fields.values() {
                    scan.ty(&field.data_type)?;
                }
            }
            CompiledTypeDeclaration::Enum { .. } => {}
        }
    }
    for (ty, value) in program.variables.values() {
        scan.ty(ty)?;
        scan.value(value)?;
    }
    for locals in program.locals.values() {
        for local in locals.values() {
            scan.ty(&local.data_type)?;
            scan.value(&local.default)?;
        }
    }
    for entry in program.entries.values() {
        for port in entry.inputs.iter().chain(&entry.outputs) {
            scan.ty(&port.ty)?;
        }
    }
    for event in program.event_schemas.values() {
        for port in event {
            scan.ty(&port.ty)?;
        }
    }
    for spec in &program.required_specs {
        for port in spec.inputs.iter().chain(&spec.outputs) {
            scan.ty(&port.ty)?;
        }
    }
    for signature in program
        .public_signatures
        .values()
        .chain(program.import_signatures.values())
    {
        for source in signature.library_type_sources.values() {
            scan.source(source)?;
        }
        for port in signature.inputs.iter().chain(&signature.outputs) {
            scan.ty(&port.ty)?;
        }
    }
    for graph in program.graphs.values() {
        scan.charge(std::mem::size_of::<GraphId>())?;
        scan.graph(graph)?;
    }
    Ok(())
}
