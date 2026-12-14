//! Validated, GPU-independent render graph. The compiled order is the execution contract.
//!
//! Resource versions denote in-place writes, not new physical textures. Readers of a
//! version finish before its successor writes. Imported resources are never transient.
use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_GRAPH: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureFormat {
    Rgba8Unorm,
    Rgba8UnormSrgb,
    Bgra8Unorm,
    Bgra8UnormSrgb,
    Rgba16Float,
    R32Float,
    R16Float,
    R8Unorm,
    Depth32Float,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
    pub layers: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TextureUsage {
    Sampled,
    ColorAttachment,
    DepthAttachment,
    Storage,
    CopySource,
    CopyDestination,
    Present,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BufferUsage {
    Uniform,
    Storage,
    Vertex,
    Index,
    Indirect,
    CopySource,
    CopyDestination,
    Readback,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextureDescriptor {
    pub format: TextureFormat,
    pub extent: Extent,
    pub samples: u32,
    pub mip_levels: u32,
    pub usages: BTreeSet<TextureUsage>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferDescriptor {
    pub bytes: u64,
    pub usages: BTreeSet<BufferUsage>,
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceDescriptor {
    Texture(TextureDescriptor),
    Buffer(BufferDescriptor),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceLifetime {
    Transient,
    External,
    Persistent,
    History,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PassId {
    graph: u64,
    index: usize,
}
impl PassId {
    pub fn index(self) -> usize {
        self.index
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TextureHandle {
    graph: u64,
    resource: usize,
    version: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferHandle {
    graph: u64,
    resource: usize,
    version: usize,
}
macro_rules! handle_impl {
    ($name:ident) => {
        impl $name {
            pub fn resource_index(self) -> usize {
                self.resource
            }
            pub fn version(self) -> usize {
                self.version
            }
            fn raw(self) -> Handle {
                Handle {
                    graph: self.graph,
                    resource: self.resource,
                    version: self.version,
                }
            }
        }
    };
}
handle_impl!(TextureHandle);
handle_impl!(BufferHandle);
#[derive(Clone, Copy, Debug)]
struct Handle {
    graph: u64,
    resource: usize,
    version: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteMode {
    Discard,
    Preserve,
}
/// Expected shader/attachment contract. Exact extents deliberately reject accidental resize mismatches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureBinding {
    pub format: TextureFormat,
    pub extent: Extent,
    pub samples: u32,
    pub usage: TextureUsage,
}
impl TextureDescriptor {
    pub fn binding(&self, usage: TextureUsage) -> TextureBinding {
        TextureBinding {
            format: self.format,
            extent: self.extent,
            samples: self.samples,
            usage,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferBinding {
    pub offset: u64,
    pub bytes: u64,
    pub usage: BufferUsage,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError {
    LimitExceeded,
    ForeignHandle,
    UnknownHandle,
    InvalidDescriptor { resource: usize },
    BindingMismatch { resource: usize },
    InvalidAccess { resource: usize },
    ConflictingWrite { resource: usize, version: usize },
    UninitializedRead { resource: usize, version: usize },
    SamePassHazard { pass: usize, resource: usize },
    Cycle { passes: Vec<usize> },
    InvalidOutput { resource: usize },
    NoRoots,
}
impl std::fmt::Display for GraphError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "render graph: {self:?}")
    }
}
impl std::error::Error for GraphError {}
#[derive(Clone, Copy, Debug)]
pub struct GraphLimits {
    pub resources: usize,
    pub passes: usize,
    pub accesses: usize,
}
impl Default for GraphLimits {
    fn default() -> Self {
        Self {
            resources: 4096,
            passes: 4096,
            accesses: 65536,
        }
    }
}
#[derive(Clone, Debug)]
struct Version {
    producer: Option<usize>,
    readers: BTreeSet<usize>,
    successor: Option<usize>,
    initialized: bool,
}
#[derive(Clone, Debug)]
struct Resource {
    descriptor: ResourceDescriptor,
    lifetime: ResourceLifetime,
    versions: Vec<Version>,
}
#[derive(Clone, Debug)]
struct Pass {
    name: String,
    dependencies: BTreeSet<usize>,
    data_dependencies: BTreeSet<usize>,
    bindings: Vec<String>,
    resources: BTreeSet<usize>,
    side_effect: bool,
    attachment_shape: Option<(Extent, u32)>,
}

pub struct GraphBuilder {
    id: u64,
    limits: GraphLimits,
    accesses: usize,
    resources: Vec<Resource>,
    passes: Vec<Pass>,
    outputs: Vec<Handle>,
}
impl Default for GraphBuilder {
    fn default() -> Self {
        Self::new(GraphLimits::default())
    }
}
impl GraphBuilder {
    pub fn new(limits: GraphLimits) -> Self {
        Self {
            id: NEXT_GRAPH.fetch_add(1, Ordering::Relaxed),
            limits,
            accesses: 0,
            resources: vec![],
            passes: vec![],
            outputs: vec![],
        }
    }
    fn resource(
        &mut self,
        descriptor: ResourceDescriptor,
        lifetime: ResourceLifetime,
        initialized: bool,
    ) -> Result<Handle, GraphError> {
        if self.resources.len() >= self.limits.resources {
            return Err(GraphError::LimitExceeded);
        }
        let index = self.resources.len();
        if !valid_descriptor(&descriptor)
            || (lifetime == ResourceLifetime::Transient && initialized)
        {
            return Err(GraphError::InvalidDescriptor { resource: index });
        }
        self.resources.push(Resource {
            descriptor,
            lifetime,
            versions: vec![Version {
                producer: None,
                readers: BTreeSet::new(),
                successor: None,
                initialized,
            }],
        });
        Ok(Handle {
            graph: self.id,
            resource: index,
            version: 0,
        })
    }
    pub fn texture(
        &mut self,
        descriptor: TextureDescriptor,
        lifetime: ResourceLifetime,
        initialized: bool,
    ) -> Result<TextureHandle, GraphError> {
        let h = self.resource(
            ResourceDescriptor::Texture(descriptor),
            lifetime,
            initialized,
        )?;
        Ok(TextureHandle {
            graph: h.graph,
            resource: h.resource,
            version: 0,
        })
    }
    pub fn buffer(
        &mut self,
        descriptor: BufferDescriptor,
        lifetime: ResourceLifetime,
        initialized: bool,
    ) -> Result<BufferHandle, GraphError> {
        let h = self.resource(
            ResourceDescriptor::Buffer(descriptor),
            lifetime,
            initialized,
        )?;
        Ok(BufferHandle {
            graph: h.graph,
            resource: h.resource,
            version: 0,
        })
    }
    pub fn pass(
        &mut self,
        name: impl Into<String>,
        side_effect: bool,
    ) -> Result<PassId, GraphError> {
        if self.passes.len() >= self.limits.passes {
            return Err(GraphError::LimitExceeded);
        }
        let id = PassId {
            graph: self.id,
            index: self.passes.len(),
        };
        self.passes.push(Pass {
            name: name.into(),
            dependencies: BTreeSet::new(),
            data_dependencies: BTreeSet::new(),
            bindings: vec![],
            resources: BTreeSet::new(),
            side_effect,
            attachment_shape: None,
        });
        Ok(id)
    }
    fn pass_index(&self, pass: PassId) -> Result<usize, GraphError> {
        if pass.graph != self.id {
            return Err(GraphError::ForeignHandle);
        }
        if pass.index >= self.passes.len() {
            return Err(GraphError::UnknownHandle);
        }
        Ok(pass.index)
    }
    /// Explicit control dependency for effects not expressible through a resource.
    pub fn depends_on(&mut self, pass: PassId, predecessor: PassId) -> Result<(), GraphError> {
        let p = self.pass_index(pass)?;
        let before = self.pass_index(predecessor)?;
        if self.accesses >= self.limits.accesses {
            return Err(GraphError::LimitExceeded);
        }
        self.passes[p].dependencies.insert(before);
        self.passes[p].data_dependencies.insert(before);
        self.accesses += 1;
        Ok(())
    }
    fn check(&self, h: Handle) -> Result<&Resource, GraphError> {
        if h.graph != self.id {
            return Err(GraphError::ForeignHandle);
        }
        let r = self
            .resources
            .get(h.resource)
            .ok_or(GraphError::UnknownHandle)?;
        if h.version >= r.versions.len() {
            return Err(GraphError::UnknownHandle);
        }
        Ok(r)
    }
    fn texture_binding(&self, h: Handle, b: TextureBinding, write: bool) -> Result<(), GraphError> {
        let ResourceDescriptor::Texture(d) = &self.check(h)?.descriptor else {
            return Err(GraphError::BindingMismatch {
                resource: h.resource,
            });
        };
        if d.format != b.format
            || d.extent != b.extent
            || d.samples != b.samples
            || !d.usages.contains(&b.usage)
        {
            return Err(GraphError::BindingMismatch {
                resource: h.resource,
            });
        }
        if (write
            && !matches!(
                b.usage,
                TextureUsage::ColorAttachment
                    | TextureUsage::DepthAttachment
                    | TextureUsage::Storage
                    | TextureUsage::CopyDestination
            ))
            || (!write && matches!(b.usage, TextureUsage::CopyDestination))
        {
            return Err(GraphError::InvalidAccess {
                resource: h.resource,
            });
        }
        Ok(())
    }
    fn buffer_binding(&self, h: Handle, b: BufferBinding, write: bool) -> Result<(), GraphError> {
        let ResourceDescriptor::Buffer(d) = &self.check(h)?.descriptor else {
            return Err(GraphError::BindingMismatch {
                resource: h.resource,
            });
        };
        if b.bytes == 0
            || b.offset
                .checked_add(b.bytes)
                .is_none_or(|end| end > d.bytes)
            || !d.usages.contains(&b.usage)
        {
            return Err(GraphError::BindingMismatch {
                resource: h.resource,
            });
        }
        if (write && !matches!(b.usage, BufferUsage::Storage | BufferUsage::CopyDestination))
            || (!write && b.usage == BufferUsage::CopyDestination)
        {
            return Err(GraphError::InvalidAccess {
                resource: h.resource,
            });
        }
        Ok(())
    }
    fn check_attachment(
        &self,
        pass: PassId,
        h: TextureHandle,
        binding: TextureBinding,
    ) -> Result<(), GraphError> {
        let p = self.pass_index(pass)?;
        if matches!(
            binding.usage,
            TextureUsage::ColorAttachment | TextureUsage::DepthAttachment
        ) && self.passes[p]
            .attachment_shape
            .is_some_and(|shape| shape != (binding.extent, binding.samples))
        {
            return Err(GraphError::BindingMismatch {
                resource: h.resource,
            });
        }
        Ok(())
    }
    fn record_attachment(&mut self, pass: PassId, binding: TextureBinding) {
        if matches!(
            binding.usage,
            TextureUsage::ColorAttachment | TextureUsage::DepthAttachment
        ) {
            self.passes[pass.index].attachment_shape = Some((binding.extent, binding.samples));
        }
    }
    pub fn read_texture(
        &mut self,
        pass: PassId,
        handle: TextureHandle,
        binding: TextureBinding,
    ) -> Result<(), GraphError> {
        self.texture_binding(handle.raw(), binding, false)?;
        self.check_attachment(pass, handle, binding)?;
        self.read(pass, handle.raw())?;
        self.record_attachment(pass, binding);
        self.passes[pass.index].bindings.push(format!(
            "read:{:?}:{binding:?}",
            (handle.resource, handle.version)
        ));
        Ok(())
    }
    pub fn write_texture(
        &mut self,
        pass: PassId,
        handle: TextureHandle,
        binding: TextureBinding,
        mode: WriteMode,
    ) -> Result<TextureHandle, GraphError> {
        self.texture_binding(handle.raw(), binding, true)?;
        self.check_attachment(pass, handle, binding)?;
        let h = self.write(pass, handle.raw(), mode)?;
        self.record_attachment(pass, binding);
        self.passes[pass.index].bindings.push(format!(
            "write:{:?}:{binding:?}:{mode:?}",
            (handle.resource, handle.version)
        ));
        Ok(TextureHandle {
            graph: h.graph,
            resource: h.resource,
            version: h.version,
        })
    }
    pub fn read_buffer(
        &mut self,
        pass: PassId,
        handle: BufferHandle,
        binding: BufferBinding,
    ) -> Result<(), GraphError> {
        self.buffer_binding(handle.raw(), binding, false)?;
        self.read(pass, handle.raw())?;
        self.passes[pass.index].bindings.push(format!(
            "read:{:?}:{binding:?}",
            (handle.resource, handle.version)
        ));
        Ok(())
    }
    pub fn write_buffer(
        &mut self,
        pass: PassId,
        handle: BufferHandle,
        binding: BufferBinding,
        mode: WriteMode,
    ) -> Result<BufferHandle, GraphError> {
        self.buffer_binding(handle.raw(), binding, true)?;
        if mode == WriteMode::Discard {
            let ResourceDescriptor::Buffer(d) = &self.check(handle.raw())?.descriptor else {
                unreachable!()
            };
            if binding.offset != 0 || binding.bytes != d.bytes {
                return Err(GraphError::InvalidAccess {
                    resource: handle.resource,
                });
            }
        }
        let h = self.write(pass, handle.raw(), mode)?;
        self.passes[pass.index].bindings.push(format!(
            "write:{:?}:{binding:?}:{mode:?}",
            (handle.resource, handle.version)
        ));
        Ok(BufferHandle {
            graph: h.graph,
            resource: h.resource,
            version: h.version,
        })
    }
    fn read(&mut self, pass: PassId, h: Handle) -> Result<(), GraphError> {
        let p = self.pass_index(pass)?;
        let r = self.check(h)?;
        let v = &r.versions[h.version];
        if self.accesses >= self.limits.accesses {
            return Err(GraphError::LimitExceeded);
        }
        if !v.initialized {
            return Err(GraphError::UninitializedRead {
                resource: h.resource,
                version: h.version,
            });
        }
        if v.producer == Some(p) || v.successor == Some(p) {
            return Err(GraphError::SamePassHazard {
                pass: p,
                resource: h.resource,
            });
        }
        let producer = v.producer;
        let successor = v.successor;
        if let Some(before) = producer {
            self.passes[p].dependencies.insert(before);
            self.passes[p].data_dependencies.insert(before);
        }
        if let Some(after) = successor {
            self.passes[after].dependencies.insert(p);
        }
        self.resources[h.resource].versions[h.version]
            .readers
            .insert(p);
        self.passes[p].resources.insert(h.resource);
        self.accesses += 1;
        Ok(())
    }
    fn write(&mut self, pass: PassId, h: Handle, mode: WriteMode) -> Result<Handle, GraphError> {
        let p = self.pass_index(pass)?;
        let r = self.check(h)?;
        let v = &r.versions[h.version];
        if self.accesses >= self.limits.accesses {
            return Err(GraphError::LimitExceeded);
        }
        if v.successor.is_some() {
            return Err(GraphError::ConflictingWrite {
                resource: h.resource,
                version: h.version,
            });
        }
        if mode == WriteMode::Preserve && !v.initialized {
            return Err(GraphError::UninitializedRead {
                resource: h.resource,
                version: h.version,
            });
        }
        if v.producer == Some(p) || v.readers.contains(&p) {
            return Err(GraphError::SamePassHazard {
                pass: p,
                resource: h.resource,
            });
        }
        let mut dependencies = v.readers.clone();
        let previous_producer = v.producer;
        if let Some(before) = previous_producer {
            dependencies.insert(before);
        }
        if mode == WriteMode::Preserve
            && let Some(before) = previous_producer
        {
            self.passes[p].data_dependencies.insert(before);
        }
        self.passes[p].dependencies.extend(dependencies);
        self.passes[p].resources.insert(h.resource);
        let r = &mut self.resources[h.resource];
        r.versions[h.version].successor = Some(p);
        let version = r.versions.len();
        r.versions.push(Version {
            producer: Some(p),
            readers: BTreeSet::new(),
            successor: None,
            initialized: true,
        });
        self.accesses += 1;
        Ok(Handle { version, ..h })
    }
    /// Presentation is an explicit root, rather than a magic pass name.
    pub fn present(&mut self, handle: TextureHandle) -> Result<(), GraphError> {
        let h = handle.raw();
        let r = self.check(h)?;
        let ResourceDescriptor::Texture(d) = &r.descriptor else {
            unreachable!()
        };
        if !d.usages.contains(&TextureUsage::Present)
            || r.lifetime == ResourceLifetime::Transient
            || h.version + 1 != r.versions.len()
        {
            return Err(GraphError::InvalidOutput {
                resource: h.resource,
            });
        }
        self.output(h)
    }
    /// Readback/export is a root and keeps its resource alive through graph completion.
    pub fn export_texture(&mut self, h: TextureHandle) -> Result<(), GraphError> {
        self.output(h.raw())
    }
    pub fn export_buffer(&mut self, h: BufferHandle) -> Result<(), GraphError> {
        self.output(h.raw())
    }
    fn output(&mut self, h: Handle) -> Result<(), GraphError> {
        let r = self.check(h)?;
        if h.version + 1 != r.versions.len() {
            return Err(GraphError::InvalidOutput {
                resource: h.resource,
            });
        }
        if !r.versions[h.version].initialized {
            return Err(GraphError::UninitializedRead {
                resource: h.resource,
                version: h.version,
            });
        }
        if self.accesses >= self.limits.accesses {
            return Err(GraphError::LimitExceeded);
        }
        self.outputs.push(h);
        self.accesses += 1;
        Ok(())
    }
    pub fn compile(&self) -> Result<CompiledGraph, GraphError> {
        compile(self)
    }
}

fn valid_descriptor(d: &ResourceDescriptor) -> bool {
    match d {
        ResourceDescriptor::Buffer(d) => d.bytes > 0 && !d.usages.is_empty(),
        ResourceDescriptor::Texture(d) => {
            let depth = d.format == TextureFormat::Depth32Float;
            d.extent.width > 0
                && d.extent.height > 0
                && d.extent.layers > 0
                && matches!(d.samples, 1 | 2 | 4 | 8 | 16)
                && d.mip_levels > 0
                && d.mip_levels <= 32 - d.extent.width.max(d.extent.height).leading_zeros()
                && (d.samples == 1 || (d.mip_levels == 1 && d.extent.layers == 1))
                && !d.usages.is_empty()
                && !(depth
                    && (d.usages.contains(&TextureUsage::ColorAttachment)
                        || d.usages.contains(&TextureUsage::Storage)
                        || d.usages.contains(&TextureUsage::Present)))
                && !(!depth && d.usages.contains(&TextureUsage::DepthAttachment))
                && !(d.samples > 1
                    && (d.usages.contains(&TextureUsage::Storage)
                        || d.usages.contains(&TextureUsage::Present)))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledPass {
    pub id: PassId,
    pub name: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceInterval {
    pub resource: usize,
    pub descriptor: ResourceDescriptor,
    pub lifetime: ResourceLifetime,
    /// Inclusive positions in `CompiledGraph::passes`; exported resources end at passes.len().
    pub first: usize,
    pub last: usize,
    pub transient_slot: Option<usize>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransientSlot {
    pub descriptor: ResourceDescriptor,
    pub resources: Vec<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GraphSignature(pub [u64; 2]);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompiledGraph {
    pub passes: Vec<CompiledPass>,
    pub culled: Vec<PassId>,
    pub resources: Vec<ResourceInterval>,
    pub transient_slots: Vec<TransientSlot>,
    pub signature: GraphSignature,
}
fn compile(g: &GraphBuilder) -> Result<CompiledGraph, GraphError> {
    // Validate all declared topology, even dead branches. Deterministic index tie-breaking.
    let n = g.passes.len();
    let mut indegree = vec![0; n];
    let mut outgoing = vec![vec![]; n];
    for (p, pass) in g.passes.iter().enumerate() {
        indegree[p] = pass.dependencies.len();
        for &before in &pass.dependencies {
            outgoing[before].push(p);
        }
    }
    let mut ready: BTreeSet<usize> = (0..n).filter(|&p| indegree[p] == 0).collect();
    let mut order = vec![];
    while let Some(p) = ready.pop_first() {
        order.push(p);
        for &after in &outgoing[p] {
            indegree[after] -= 1;
            if indegree[after] == 0 {
                ready.insert(after);
            }
        }
    }
    if order.len() != n {
        return Err(GraphError::Cycle {
            passes: (0..n).filter(|&p| indegree[p] > 0).collect(),
        });
    }
    let mut live = vec![false; n];
    let mut queue: VecDeque<usize> = g
        .passes
        .iter()
        .enumerate()
        .filter_map(|(p, pass)| pass.side_effect.then_some(p))
        .collect();
    for h in &g.outputs {
        let r = g.check(*h)?;
        // An output declared before a later write must not silently export overwritten data.
        if h.version + 1 != r.versions.len() {
            return Err(GraphError::InvalidOutput {
                resource: h.resource,
            });
        }
        if let Some(p) = r.versions[h.version].producer {
            queue.push_back(p);
        }
    }
    if queue.is_empty() && g.outputs.is_empty() {
        return Err(GraphError::NoRoots);
    }
    while let Some(p) = queue.pop_front() {
        if live[p] {
            continue;
        }
        live[p] = true;
        queue.extend(g.passes[p].data_dependencies.iter().copied());
    }
    let order: Vec<_> = order.into_iter().filter(|&p| live[p]).collect();
    let mut intervals = vec![None::<(usize, usize)>; g.resources.len()];
    for (position, &p) in order.iter().enumerate() {
        for &r in &g.passes[p].resources {
            intervals[r] = Some(match intervals[r] {
                Some((first, _)) => (first, position),
                None => (position, position),
            });
        }
    }
    for h in &g.outputs {
        let first = intervals[h.resource].map_or(0, |i| i.0);
        intervals[h.resource] = Some((first, order.len()));
    }
    let mut resources: Vec<_> = intervals
        .into_iter()
        .enumerate()
        .filter_map(|(r, range)| {
            range.map(|(first, last)| ResourceInterval {
                resource: r,
                descriptor: g.resources[r].descriptor.clone(),
                lifetime: g.resources[r].lifetime,
                first,
                last,
                transient_slot: None,
            })
        })
        .collect();
    let mut allocation_order: Vec<_> = (0..resources.len()).collect();
    allocation_order.sort_by_key(|&r| (resources[r].first, resources[r].resource));
    let mut slots: Vec<TransientSlot> = vec![];
    let mut slot_ends = vec![];
    for r in allocation_order {
        if resources[r].lifetime != ResourceLifetime::Transient {
            continue;
        }
        let slot = slots
            .iter()
            .enumerate()
            .position(|(s, desc)| {
                desc.descriptor == resources[r].descriptor && slot_ends[s] < resources[r].first
            })
            .unwrap_or_else(|| {
                let slot = slots.len();
                slots.push(TransientSlot {
                    descriptor: resources[r].descriptor.clone(),
                    resources: vec![],
                });
                slot_ends.push(0);
                slot
            });
        slots[slot].resources.push(resources[r].resource);
        slot_ends[slot] = resources[r].last;
        resources[r].transient_slot = Some(slot);
    }
    let mut compiled = CompiledGraph {
        passes: order
            .iter()
            .map(|&p| CompiledPass {
                id: PassId {
                    graph: g.id,
                    index: p,
                },
                name: g.passes[p].name.clone(),
            })
            .collect(),
        culled: (0..n)
            .filter(|&p| !live[p])
            .map(|index| PassId { graph: g.id, index })
            .collect(),
        resources,
        transient_slots: slots,
        signature: GraphSignature([0; 2]),
    };
    compiled.signature = signature(g, &compiled);
    Ok(compiled)
}
// Explicit byte encoding avoids DefaultHasher's unspecified cross-version algorithm.
fn signature(g: &GraphBuilder, c: &CompiledGraph) -> GraphSignature {
    let mut state = [0xcbf29ce484222325u64, 0x84222325cbf29ce4u64];
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            state[0] = (state[0] ^ u64::from(*b)).wrapping_mul(0x100000001b3);
            state[1] = (state[1] ^ u64::from(*b))
                .rotate_left(7)
                .wrapping_mul(0x9e3779b185ebca87);
        }
    };
    feed(b"cell.render-graph.v1\0");
    // Debug encodings here contain only this module's ordered, closed enums and fields.
    // No graph identities, time, camera, pointer addresses or platform-sized byte casts.
    for p in &c.passes {
        let source = &g.passes[p.id.index];
        feed(
            format!(
                "P{}:{:?}:{:?}:{:?}:{};",
                p.id.index,
                p.name,
                source.dependencies,
                (&source.resources, &source.bindings),
                source.side_effect
            )
            .as_bytes(),
        );
    }
    for r in &c.resources {
        feed(
            format!(
                "R{}:{:?}:{:?}:{}:{}:{:?};",
                r.resource, r.descriptor, r.lifetime, r.first, r.last, r.transient_slot
            )
            .as_bytes(),
        );
        for v in &g.resources[r.resource].versions {
            feed(
                format!(
                    "V{:?}:{:?}:{:?}:{};",
                    v.producer, v.readers, v.successor, v.initialized
                )
                .as_bytes(),
            );
        }
    }
    for h in &g.outputs {
        feed(format!("O{}:{};", h.resource, h.version).as_bytes());
    }
    GraphSignature(state)
}

#[cfg(test)]
#[path = "graph/tests.rs"]
mod tests;
