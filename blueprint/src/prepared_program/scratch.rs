//! Allocation-free borrowed preflight for all validation scratch.
//! This runs before any semantic validator or Kahn/port/type container is built.
use super::*;
use blueprint_definition::{PublicInterfaceSignature, TypeDeclaration, TypeDeclarationKind};
const MAX_SCAN_ROWS: usize = 262_144;
fn error() -> String {
    "prepared validation scratch budget exhausted".into()
}
struct Scan {
    bytes: usize,
    limit: usize,
    work: usize,
    graphs: usize,
    nodes: usize,
    pins: usize,
    connections: usize,
    text: usize,
    longest_text: usize,
    value_nodes: usize,
}
impl Scan {
    fn rows<T>(&mut self, count: usize) -> Result<(), String> {
        self.work = self.work.checked_add(count).ok_or_else(error)?;
        if self.work > MAX_SCAN_ROWS {
            return Err(error());
        }
        let bytes = std::mem::size_of::<T>()
            .checked_add(64)
            .and_then(|width| width.checked_mul(count))
            .and_then(|bytes| bytes.checked_mul(4))
            .ok_or_else(error)?;
        self.bytes = self.bytes.checked_add(bytes).ok_or_else(error)?;
        if self.bytes > self.limit {
            return Err(error());
        }
        Ok(())
    }
    fn text(&mut self, text: &str) -> Result<(), String> {
        self.text = self.text.checked_add(text.len()).ok_or_else(error)?;
        if self.text > blueprint_definition::DefinitionLimits::default().text_bytes {
            return Err(error());
        }
        self.longest_text = self.longest_text.max(text.len());
        Ok(())
    }
    fn ports(&mut self, ports: &[EntryPort]) -> Result<(), String> {
        if ports.len() > 256 {
            return Err(error());
        }
        self.rows::<(PortId, &str)>(ports.len())?;
        for port in ports {
            self.text(&port.name)?;
        }
        Ok(())
    }
    fn value(&mut self, value: &Value) -> Result<(), String> {
        let cost = match value {
            Value::Array(value) => value.cost(),
            Value::Struct(value) => value.cost(),
            Value::Enum(value) => value.cost(),
            Value::Str(value) | Value::Text(value) | Value::Name(value) | Value::Object(value) => {
                self.text(value)?;
                crate::ValueVisitCost {
                    logical_bytes: 0,
                    nodes: 1,
                    bytes: value.len(),
                    depth: 1,
                }
            }
            _ => crate::ValueVisitCost {
                logical_bytes: 0,
                nodes: 1,
                bytes: 0,
                depth: 1,
            },
        };
        let limits = crate::ValueVisitLimits::default();
        if cost.nodes > limits.nodes || cost.bytes > limits.bytes || cost.depth > limits.depth {
            return Err(error());
        }
        self.value_nodes = self.value_nodes.max(cost.nodes);
        Ok(())
    }
    fn raw_types(&mut self, types: &[TypeDeclaration]) -> Result<(), String> {
        if types.len() > 64 {
            return Err(error());
        }
        self.rows::<(blueprint_definition::TypeId, &TypeDeclaration)>(types.len())?;
        for declaration in types {
            self.text(&declaration.name)?;
            match &declaration.body {
                TypeDeclarationKind::Array { .. } => {
                    self.rows::<(blueprint_definition::PinType, bool)>(1)?
                }
                TypeDeclarationKind::Struct { fields } => {
                    if fields.len() > 256 {
                        return Err(error());
                    }
                    self.rows::<(blueprint_definition::PinType, bool, &str)>(fields.len())?;
                    for field in fields {
                        self.text(&field.name)?;
                    }
                }
                TypeDeclarationKind::Enum { variants } => {
                    if variants.len() > 256 {
                        return Err(error());
                    }
                    self.rows::<(blueprint_definition::VariantId, &str)>(variants.len())?;
                    for variant in variants {
                        self.text(&variant.name)?;
                    }
                }
            }
        }
        Ok(())
    }
    fn signature(&mut self, signature: &PublicInterfaceSignature) -> Result<(), String> {
        if signature.inputs.len() > 256
            || signature.outputs.len() > 256
            || signature.required_import_types.len() > 64
        {
            return Err(error());
        }
        let mut declarations = signature.required_types.len();
        self.raw_types(&signature.required_types)?;
        self.rows::<(blueprint_definition::ImportId, crate::DefinitionSourceKey)>(
            signature.required_import_types.len(),
        )?;
        for contract in &signature.required_import_types {
            declarations = declarations
                .checked_add(contract.types.len())
                .ok_or_else(error)?;
            if declarations > 64 {
                return Err(error());
            }
            self.raw_types(&contract.types)?;
        }
        if signature.required_library_types.len() > 64 {
            return Err(error());
        }
        self.rows::<blueprint_definition::LibraryImport>(signature.required_library_types.len())?;
        for import in &signature.required_library_types {
            declarations = declarations
                .checked_add(import.library.types.len())
                .ok_or_else(error)?;
            if declarations > 64 {
                return Err(error());
            }
            self.raw_types(&import.library.types)?;
        }
        let raw = crate::public_signature_retained_bytes(signature)?;
        self.bytes = self.bytes.checked_add(raw).ok_or_else(error)?;
        if self.bytes > self.limit {
            return Err(error());
        }
        let ports = signature
            .inputs
            .len()
            .checked_add(signature.outputs.len())
            .ok_or_else(error)?;
        self.rows::<(PortId, &str)>(ports)?;
        for port in signature.inputs.iter().chain(&signature.outputs) {
            self.text(&port.name)?;
        }
        Ok(())
    }
    fn graph(&mut self, graph: &Graph, depth: usize) -> Result<(), String> {
        let limits = blueprint_definition::DefinitionLimits::default();
        if depth > 64 {
            return Err(error());
        }
        // Expanded borrowed traversal is bounded, even for repeated shared
        // legacy subgraphs; it never builds an unbudgeted dedup or pending set.
        self.graphs = self.graphs.checked_add(1).ok_or_else(error)?;
        self.nodes = self
            .nodes
            .checked_add(graph.nodes.len())
            .ok_or_else(error)?;
        if self.graphs > limits.graphs || self.nodes > limits.nodes {
            return Err(error());
        }
        self.rows::<(&str, usize, Vec<&str>)>(graph.nodes.len())?;
        for (id, node) in &graph.nodes {
            self.text(id)?;
            self.text(&node.id)?;
            if let Some(label) = &node.label {
                self.text(label)?;
            }
            let pins = node
                .input_types
                .len()
                .checked_add(node.output_types.len())
                .ok_or_else(error)?;
            self.pins = self.pins.checked_add(pins).ok_or_else(error)?;
            let connections = node
                .inputs
                .len()
                .checked_add(node.execution_outputs.len())
                .ok_or_else(error)?;
            self.connections = self
                .connections
                .checked_add(connections)
                .ok_or_else(error)?;
            if self.pins > limits.ports || self.connections > limits.connections {
                return Err(error());
            }
            self.rows::<(&str, &str)>(connections)?;
            for name in node
                .input_types
                .keys()
                .chain(node.output_types.keys())
                .chain(node.execution_outputs.keys())
            {
                self.text(name)?;
            }
            for (pin, (source, output)) in &node.inputs {
                self.text(pin)?;
                self.text(source)?;
                self.text(output)?;
            }
            // Empty names still incur traversal work and scratch reservation.
            self.rows::<&str>(node.outputs.len())?;
            for output in &node.outputs {
                self.text(output)?;
            }
            for target in node.execution_outputs.values() {
                self.text(target)?;
            }
            self.rows::<(&str, &str)>(node.execution_input_pins.len())?;
            for (source, target) in &node.execution_input_pins {
                self.text(source)?;
                self.text(target)?;
            }
            match &node.kind {
                NodeKind::FlowControl(crate::FlowControl::SwitchOnString { cases, .. }) => {
                    self.rows::<(&str, &str)>(cases.len())?;
                    for (role, label) in cases {
                        self.text(role)?;
                        self.text(label)?;
                    }
                }
                NodeKind::FlowControl(crate::FlowControl::SwitchOnInt { cases, .. }
                    | crate::FlowControl::Sequence { outputs: cases }
                    | crate::FlowControl::MultiGate { outputs: cases }) => {
                    self.rows::<&str>(cases.len())?;
                    for role in cases { self.text(role)?; }
                }
                NodeKind::Const { value } => self.value(value)?,
                NodeKind::Input { name, .. }
                | NodeKind::Output { name, .. }
                | NodeKind::Event { name, .. } => self.text(name)?,
                NodeKind::AsyncWait { key, .. } => self.text(key)?,
                NodeKind::SubGraph {
                    graph,
                    entry,
                    output_pin,
                    input_map,
                    ..
                } => {
                    self.text(entry)?;
                    self.text(output_pin)?;
                    self.rows::<(&str, &str)>(input_map.len())?;
                    if input_map.len() > 256 {
                        return Err(error());
                    }
                    for (local, remote) in input_map {
                        self.text(local)?;
                        self.text(remote)?;
                    }
                    self.graph(graph, depth + 1)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}
pub(super) fn preflight(program: &CompiledProgram, limit: usize) -> Result<usize, String> {
    let limits = blueprint_definition::DefinitionLimits::default();
    if program.graphs.len() > limits.graphs
        || program.entries.len() > limits.declarations
        || program.variables.len() > limits.declarations
        || program.types.len() > 64
        || program.handlers.len() > limits.declarations
        || program.required_specs.len() > limits.declarations
        || program.event_schemas.len() > limits.declarations
        || program.locals.len() > limits.graphs
    {
        return Err(error());
    }
    let mut scan = Scan {
        bytes: 0,
        limit,
        work: 0,
        graphs: 0,
        nodes: 0,
        pins: 0,
        connections: 0,
        text: 0,
        longest_text: 0,
        value_nodes: 0,
    };
    scan.rows::<SourceLocation>(1)?;
    if program.library_type_sources.len() > 64 {
        return Err(error());
    }
    scan.rows::<(
        blueprint_definition::LibraryImportId,
        Arc<crate::LibraryTypeSource>,
    )>(program.library_type_sources.len())?;
    // Type validators build depth/active tables and bounded children/DFS vectors.
    scan.rows::<(crate::TypeKey, usize, bool)>(program.types.len())?;
    for declaration in program.types.values() {
        match declaration {
            crate::CompiledTypeDeclaration::Array { .. } => {
                scan.rows::<(crate::TypeKey, bool)>(1)?
            }
            crate::CompiledTypeDeclaration::Struct { fields } => {
                if fields.len() > 256 {
                    return Err(error());
                }
                scan.rows::<(ValueType, crate::TypeKey, bool)>(fields.len())?;
                for field in fields.values() {
                    scan.text(&field.name)?;
                }
            }
            crate::CompiledTypeDeclaration::Enum { variants } => {
                if variants.len() > 256 {
                    return Err(error());
                }
                scan.rows::<(blueprint_definition::VariantId, &str)>(variants.len())?;
                for name in variants.values() {
                    scan.text(name)?;
                }
            }
        }
    }
    for graph in program.graphs.values() {
        scan.graph(graph, 1)?;
    }
    for entry in program.entries.values() {
        scan.text(&entry.node)?;
        scan.ports(&entry.inputs)?;
        scan.ports(&entry.outputs)?;
    }
    // Charge outer rows before traversal, including empty schemas/local maps.
    scan.rows::<(blueprint_definition::EventId, &[EntryPort])>(program.event_schemas.len())?;
    for ports in program.event_schemas.values() {
        scan.ports(ports)?;
    }
    scan.rows::<(GraphId, usize)>(program.locals.len())?;
    for locals in program.locals.values() {
        if locals.len() > 256 {
            return Err(error());
        }
        scan.rows::<(blueprint_definition::LocalVariableId, &str)>(locals.len())?;
        for local in locals.values() {
            scan.text(&local.name)?;
            scan.value(&local.default)?;
        }
    }
    for (_, value) in program.variables.values() {
        scan.value(value)?;
    }
    for spec in &program.required_specs {
        if spec.inputs.len() > 256 || spec.outputs.len() > 256 {
            return Err(error());
        }
        scan.rows::<(HostOperation, &str)>(1)?;
        scan.rows::<(&str, ValueType)>(
            spec.inputs
                .len()
                .checked_add(spec.outputs.len())
                .ok_or_else(error)?,
        )?;
        for port in spec.inputs.iter().chain(&spec.outputs) {
            scan.text(&port.name)?;
        }
    }
    for interface in program.public_interfaces.values() {
        scan.signature(&interface.signature)?;
    }
    for import in program.imports.values() {
        scan.signature(&import.signature)?;
    }
    for template in program.import_templates.values() {
        scan.signature(&template.signature)?;
    }
    for signature in program
        .public_signatures
        .values()
        .chain(program.import_signatures.values())
    {
        if signature.type_sources.len() > 64 || signature.library_type_sources.len() > 64 {
            return Err(error());
        }
        scan.rows::<(
            blueprint_definition::LibraryImportId,
            Arc<crate::LibraryTypeSource>,
        )>(signature.library_type_sources.len())?;
        scan.signature(&signature.declaration)?;
        scan.ports(&signature.inputs)?;
        scan.ports(&signature.outputs)?;
        scan.rows::<(blueprint_definition::ImportId, crate::DefinitionSourceKey)>(
            signature.type_sources.len(),
        )?;
    }
    scan.rows::<SourceLocation>(
        program
            .sources
            .nodes
            .len()
            .checked_add(program.sources.pins.len())
            .and_then(|count| count.checked_add(program.sources.debug_sources.len()))
            .and_then(|count| count.checked_add(program.sources.public_ports.len()))
            .ok_or_else(error)?,
    )?;
    for (_, node) in program
        .sources
        .nodes
        .keys()
        .chain(program.sources.debug_sources.keys())
    {
        scan.text(node)?;
    }
    for (_, node, pin) in program
        .sources
        .pins
        .keys()
        .chain(program.sources.public_ports.keys())
    {
        scan.text(node)?;
        scan.text(pin)?;
    }
    // Typed-value and error-message temporary storage is bounded before calls
    // which may clone keys, extend vectors, or materialize detailed diagnostics.
    scan.rows::<(ValueType, &Value, usize)>(scan.value_nodes)?;
    let diagnostics = scan
        .longest_text
        .checked_mul(4)
        .and_then(|bytes| bytes.checked_add(4096))
        .ok_or_else(error)?;
    scan.bytes = scan.bytes.checked_add(diagnostics).ok_or_else(error)?;
    if scan.bytes > scan.limit {
        return Err(error());
    }
    Ok(scan.bytes)
}
