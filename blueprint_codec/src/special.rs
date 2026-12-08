//! Checked reconstruction of values, graphs, source contracts and library calls.
use crate::{convert::*, data::*};
use blueprint::*;
use blueprint_definition as def;
use def::function_library::ExactCallableRef;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrozenResourceData {
    project: cell_id::CellId,
    resource: cell_id::CellId,
    kind: def::ResourceKind,
    revision: cell_id::CellId,
}
impl Codec for FrozenResourceRef {
    type Data = FrozenResourceData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        let ResourceVersion::Published { revision } = self.version else {
            return Err("release program contains an unsaved Author resource source".into());
        };
        Ok(FrozenResourceData {
            project: self.project,
            resource: self.resource,
            kind: self.kind,
            revision,
        })
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        Ok(Self {
            project: data.project,
            resource: data.resource,
            kind: data.kind,
            version: ResourceVersion::Published {
                revision: data.revision,
            },
        })
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibrarySourceData {
    identity: def::function_library::LibraryIdentity,
    contract_version: String,
    contract_digest: String,
    publication: LibraryTypePublicationData,
    package_source: Option<def::LibraryPackageSource>,
}
fn compact(s: String) -> String {
    s.into_boxed_str().into_string()
}
impl Codec for Arc<LibraryTypeSource> {
    type Data = LibrarySourceData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        Ok(LibrarySourceData {
            identity: self.identity().clone(),
            contract_version: self.contract_version().into(),
            contract_digest: self.contract_digest().into(),
            publication: self.publication().encode(c)?,
            package_source: self.package_source(),
        })
    }
    fn decode(d: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        let mut identity = d.identity;
        identity.id = compact(identity.id);
        identity.version = compact(identity.version);
        let mut publication = LibraryTypePublication::decode(d.publication, c)?;
        match &mut publication {
            LibraryTypePublication::Builtin { release, targets } => {
                *release = compact(std::mem::take(release));
                *targets = std::mem::take(targets).into_boxed_slice().into_vec();
            }
            LibraryTypePublication::Wasm { package_digest } => {
                *package_digest = compact(std::mem::take(package_digest))
            }
        }
        let source = LibraryTypeSource::new(
            identity,
            compact(d.contract_version),
            compact(d.contract_digest),
            publication,
            d.package_source,
        )?;
        let valid = c.catalog.iter().any(|entry| {
            entry.library.identity() == *source.identity()
                && entry.package_source == source.package_source()
                && cell_blueprint_function::library_type_contract_digest(&entry.library)
                    .ok()
                    .as_deref()
                    == Some(source.contract_digest())
                && match (source.publication(), &entry.reference.implementation) {
                    (
                        LibraryTypePublication::Builtin { release, targets },
                        def::function_library::ImplementationRef::Builtin {
                            implementation_release,
                            targets: actual,
                        },
                    ) => {
                        release == implementation_release && {
                            let mut actual = actual.clone();
                            actual.sort();
                            &actual == targets
                        }
                    }
                    (
                        LibraryTypePublication::Wasm { package_digest },
                        def::function_library::ImplementationRef::Wasm {
                            package_digest: actual,
                            ..
                        },
                    ) => package_digest == actual,
                    _ => false,
                }
        });
        if !valid && !c.allowed_sources.iter().any(|known| **known == *source) {
            return Err("library type source has no exact verified contract".into());
        }
        Ok(source)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "data",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub(crate) enum ValueData {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Text(String),
    Color([f32; 4]),
    Name(String),
    Vector([f64; 3]),
    Object(String),
    Resource(FrozenResourceData),
    None,
    Array {
        ty: TypeKeyData,
        items: Vec<ValueData>,
    },
    Struct {
        ty: TypeKeyData,
        fields: Vec<(def::FieldId, ValueData)>,
    },
    Enum {
        ty: TypeKeyData,
        variant: def::VariantId,
    },
}
impl Codec for Value {
    type Data = ValueData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        if c.depth >= 32 {
            return Err("program value nesting budget exceeded".into());
        }
        c.depth += 1;
        let result = (|| {
            Ok(match self {
                Self::Int(x) => ValueData::Int(x.encode(c)?),
                Self::Float(x) => ValueData::Float(x.encode(c)?),
                Self::Bool(x) => ValueData::Bool(*x),
                Self::Str(x) => ValueData::Str(x.encode(c)?),
                Self::Text(x) => ValueData::Text(x.encode(c)?),
                Self::Color(x) => ValueData::Color(x.encode(c)?),
                Self::Name(x) => ValueData::Name(x.encode(c)?),
                Self::Vector(x) => ValueData::Vector(x.encode(c)?),
                Self::Object(x) => ValueData::Object(x.encode(c)?),
                Self::Resource(x) => ValueData::Resource(x.encode(c)?),
                Self::None => ValueData::None,
                Self::Array(x) => ValueData::Array {
                    ty: x.ty().encode(c)?,
                    items: x
                        .items()
                        .iter()
                        .map(|v| v.encode(c))
                        .collect::<Result<_, _>>()?,
                },
                Self::Struct(x) => ValueData::Struct {
                    ty: x.ty().encode(c)?,
                    fields: x.fields().encode(c)?,
                },
                Self::Enum(x) => ValueData::Enum {
                    ty: x.ty().encode(c)?,
                    variant: x.variant(),
                },
                Self::Handle(_) | Self::Bytes(_) => {
                    return Err(
                        "release constants cannot retain runtime handles or BytesLease".into(),
                    );
                }
            })
        })();
        c.depth -= 1;
        result
    }
    fn decode(d: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        if c.depth >= 32 {
            return Err("program value nesting budget exceeded".into());
        }
        c.depth += 1;
        let result = (|| {
            Ok(match d {
                ValueData::Int(x) => Self::Int(x),
                ValueData::Float(x) => Self::Float(f64::decode(x, c)?),
                ValueData::Bool(x) => Self::Bool(x),
                ValueData::Str(x) => Self::Str(String::decode(x, c)?),
                ValueData::Text(x) => Self::Text(String::decode(x, c)?),
                ValueData::Color(x) => Self::Color(<[f32; 4]>::decode(x, c)?),
                ValueData::Name(x) => Self::Name(String::decode(x, c)?),
                ValueData::Vector(x) => Self::Vector(<[f64; 3]>::decode(x, c)?),
                ValueData::Object(x) => Self::Object(String::decode(x, c)?),
                ValueData::Resource(x) => Self::Resource(FrozenResourceRef::decode(x, c)?),
                ValueData::None => Self::None,
                ValueData::Array { ty, items } => {
                    let ty = TypeKey::decode(ty, c)?;
                    let items = Vec::<Value>::decode(items, c)?;
                    Self::Array(TypedArrayValue::new(&c.types, ty, items)?)
                }
                ValueData::Struct { ty, fields } => {
                    let ty = TypeKey::decode(ty, c)?;
                    let fields = BTreeMap::<def::FieldId, Value>::decode(fields, c)?;
                    Self::Struct(TypedStructValue::new(&c.types, ty, fields)?)
                }
                ValueData::Enum { ty, variant } => {
                    let ty = TypeKey::decode(ty, c)?;
                    Self::Enum(TypedEnumValue::new(&c.types, ty, variant)?)
                }
            })
        })();
        c.depth -= 1;
        result
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeData {
    id: String,
    pub(crate) kind: NodeKindData,
    inputs: Vec<(String, (String, String))>,
    execution_outputs: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    execution_input_pins: Vec<(String, String)>,
}
impl Codec for Node {
    type Data = NodeData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        if matches!(self.kind,NodeKind::FormatText{arguments} if arguments>256)
            || matches!(self.kind,NodeKind::ArrayMake{count,..} if count>256)
        {
            return Err("node arity exceeds program budget".into());
        }
        c.remaining_nodes = c
            .remaining_nodes
            .checked_sub(1)
            .ok_or("program materialized node budget exceeded")?;
        let canonical = Node::new(&self.id, self.kind.clone());
        let pins = canonical
            .input_types
            .len()
            .checked_add(canonical.output_types.len())
            .ok_or("program materialized pin overflow")?;
        c.remaining_pins = c
            .remaining_pins
            .checked_sub(pins)
            .ok_or("program materialized pin budget exceeded")?;
        if self.input_types != canonical.input_types
            || self.output_types != canonical.output_types
            || self.outputs.len() != canonical.outputs.len()
            || self
                .outputs
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                != canonical.outputs.iter().collect()
        {
            return Err("node cached signature differs from executable kind".into());
        }
        Ok(NodeData {
            id: self.id.encode(c)?,
            kind: self.kind.encode(c)?,
            inputs: self.inputs.encode(c)?,
            execution_outputs: self.execution_outputs.encode(c)?,
            execution_input_pins: self.execution_input_pins.encode(c)?,
        })
    }
    fn decode(d: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        // Share these counters across every graph and recursive SubGraph.
        // Refuse cumulative expansion before constructing another node.
        c.remaining_nodes = c
            .remaining_nodes
            .checked_sub(1)
            .ok_or("program materialized node budget exceeded")?;
        let kind = NodeKind::decode(d.kind, c)?;
        if matches!(kind,NodeKind::FormatText{arguments} if arguments>256)
            || matches!(kind,NodeKind::ArrayMake{count,..} if count>256)
        {
            return Err("node arity exceeds program budget".into());
        }
        let mut node = Node::new(String::decode(d.id, c)?, kind);
        let pins = node
            .input_types
            .len()
            .checked_add(node.output_types.len())
            .ok_or("program materialized pin overflow")?;
        c.remaining_pins = c
            .remaining_pins
            .checked_sub(pins)
            .ok_or("program materialized pin budget exceeded")?;
        node.inputs = std::collections::HashMap::decode(d.inputs, c)?;
        node.execution_outputs = std::collections::HashMap::decode(d.execution_outputs, c)?;
        node.execution_input_pins = std::collections::HashMap::decode(d.execution_input_pins, c)?;
        // Labels belong to optional symbols. They do not affect execution.
        Ok(node)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GraphData {
    pub(crate) nodes: Vec<(String, NodeData)>,
}
impl Codec for Arc<Graph> {
    type Data = Box<GraphData>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        if c.depth >= 16 {
            return Err("subgraph depth exceeded".into());
        }
        // Each occurrence is stored inline, including repeated references to one Arc.
        c.remaining_graphs = c
            .remaining_graphs
            .checked_sub(1)
            .ok_or("program graph budget exceeded")?;
        c.depth += 1;
        let result = self
            .nodes
            .encode(c)
            .map(|nodes| Box::new(GraphData { nodes }));
        c.depth -= 1;
        result
    }
    fn decode(d: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        if c.depth >= 16 {
            return Err("subgraph depth exceeded".into());
        }
        c.depth += 1;
        let result = (|| {
            let nodes = std::collections::HashMap::<String, Node>::decode(d.nodes, c)?;
            for (id, node) in &nodes {
                if id != &node.id {
                    return Err("graph key differs from node identity".into());
                }
            }
            let graph = Graph { nodes };
            graph.validate()?;
            Ok(Arc::new(graph))
        })();
        c.depth -= 1;
        result
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibraryCallData {
    library: u32,
    reference: ExactCallableRef,
    package_source: Option<def::LibraryPackageSource>,
    parameters: BTreeMap<String, def::AuthorValue>,
    type_source: Option<LibrarySourceData>,
    binding: Option<def::BindingId>,
    public_import: Option<def::ImportId>,
    error_mode: def::LibraryErrorMode,
}
impl Codec for CompiledLibraryCall {
    type Data = LibraryCallData;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        let mut found = c.catalog.iter().filter(|e| {
            &e.reference == self.reference() && e.package_source == self.package_source()
        });
        let actual = found
            .next()
            .ok_or("exact library contract absent from publish catalog")?;
        if found.next().is_some() {
            return Err("duplicate exact library contract in publish catalog".into());
        }
        actual.validate()?;
        let digest = cell_blueprint_function::contract_digest(
            &actual.library,
            &actual.reference.identity.function_id,
        )
        .map_err(|e| e.to_string())?;
        if digest != actual.reference.identity.contract_digest {
            return Err("publish library digest differs from actual contract".into());
        }
        let mut parameters = BTreeMap::new();
        for (id, value) in self.parameters() {
            let parameter = self
                .spec()
                .parameters
                .iter()
                .find(|p| {
                    def::function_library::derive_parameter_id(
                        actual.library.namespace,
                        &self.spec().id,
                        &p.key,
                    )
                    .ok()
                        == Some(*id)
                })
                .ok_or("library parameter id missing")?;
            parameters.insert(parameter.key.clone(), value.clone());
        }
        let index = c
            .catalog
            .iter()
            .position(|entry| std::ptr::eq(entry, actual))
            .ok_or("library catalog index missing")?;
        if actual
            .library
            .functions
            .iter()
            .find(|spec| spec.id == self.spec().id)
            != Some(self.spec())
        {
            return Err("compiled call differs from catalog callable".into());
        }
        Ok(LibraryCallData {
            library: index as u32,
            reference: self.reference().clone(),
            package_source: self.package_source(),
            parameters,
            type_source: self.type_source().map(|s| s.encode(c)).transpose()?,
            binding: self.context_target(),
            public_import: self.public_context_import(),
            error_mode: self.error_mode(),
        })
    }
    fn decode(d: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        let entry = c
            .catalog
            .get(d.library as usize)
            .ok_or("library contract index is out of range")?
            .clone();
        if d.reference != entry.reference || d.package_source != entry.package_source {
            return Err(
                "release call differs from its exact catalog reference or provenance".into(),
            );
        }
        let library = entry.library;
        let digest =
            cell_blueprint_function::contract_digest(&library, &d.reference.identity.function_id)
                .map_err(|e| e.to_string())?;
        if digest != d.reference.identity.contract_digest {
            return Err("release library digest differs from encoded contract".into());
        }
        let source = d
            .type_source
            .map(|s| Arc::<LibraryTypeSource>::decode(s, c))
            .transpose()?;
        if let Some(source) = &source {
            let actual = cell_blueprint_function::library_type_contract_digest(&library)
                .map_err(|e| e.to_string())?;
            if actual != source.contract_digest() {
                return Err("release library type digest differs".into());
            }
        }
        let call = match (d.binding, d.public_import, source) {
            (None, None, None) => Self::new(d.reference, &library, &digest, d.parameters),
            (Some(binding), None, None) => {
                Self::new_bound(d.reference, &library, &digest, d.parameters, binding)
            }
            (None, Some(import), None) => {
                Self::new_public_property(d.reference, &library, &digest, d.parameters, import)
            }
            (None, None, Some(source)) => {
                Self::new_typed(d.reference, &library, &digest, d.parameters, source)
            }
            _ => return Err("ambiguous release library context".into()),
        }
        .map_err(|e| e.to_string())?;
        call.with_error_mode(d.error_mode)
            .and_then(|call| call.with_package_source(d.package_source))
            .map_err(|e| e.to_string())
    }
}
impl Codec for Arc<CompiledLibraryCall> {
    type Data = u32;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        c.tick()?;
        c.calls
            .iter()
            .position(|call| Arc::ptr_eq(call, self))
            .map(|i| i as u32)
            .ok_or("library node is not registered in program call table".into())
    }
    fn decode(index: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        c.calls
            .get(index as usize)
            .cloned()
            .ok_or("library call table index is out of range".into())
    }
}
