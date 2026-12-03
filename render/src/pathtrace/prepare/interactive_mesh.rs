//! Bounded, device-local cache of instance-independent packed meshes.
use super::*;
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{Arc, Mutex},
};

const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;

#[derive(Clone, Debug)]
pub(in crate::pathtrace) struct MeshRange {
    pub key: [u8; 32],
    pub triangles: Range<usize>,
    pub nodes: Range<usize>,
}

#[derive(Default)]
pub(super) struct MeshCache(Mutex<CacheState>);

#[derive(Default)]
struct CacheState {
    entries: BTreeMap<[u8; 32], (Arc<Mesh>, u64)>,
    bytes: usize,
    clock: u64,
}

struct Mesh {
    triangles: Vec<GpuTriangle>,
    nodes: Vec<GpuBvhNode>,
    bounds: Bounds,
    skipped: usize,
    fallback: usize,
}

impl Mesh {
    fn bytes(&self) -> usize {
        size_of::<Self>()
            + self.triangles.capacity() * size_of::<GpuTriangle>()
            + self.nodes.capacity() * size_of::<GpuBvhNode>()
    }
}

impl MeshCache {
    pub(super) fn key(
        geometry: &DecodedPrimitive,
        source: Option<[u8; 32]>,
        normal_uv: Option<usize>,
        check: &dyn Fn() -> TraceResult<()>,
    ) -> TraceResult<[u8; 32]> {
        if geometry.joints.is_some() || geometry.weights.is_some() {
            return Err("skinned geometry requires an explicit frozen-pose bake".into());
        }
        let mut digest = Sha256::new();
        digest.update(b"cell-interactive-trace-mesh-1");
        digest.update([normal_uv.map_or(0xff, |i| i as u8)]);
        if let Some(source) = source {
            digest.update(b"verified primitive");
            digest.update(source);
            return Ok(digest.finalize().into());
        }
        let mut stream = |bytes: Option<&[u8]>| -> TraceResult<()> {
            digest.update(bytes.map_or(u64::MAX, |b| b.len() as u64).to_le_bytes());
            if let Some(bytes) = bytes {
                for chunk in bytes.chunks(64 * 1024) {
                    check()?;
                    digest.update(chunk);
                }
            }
            Ok(())
        };
        stream(Some(bytemuck::cast_slice(&geometry.positions)))?;
        stream(Some(bytemuck::cast_slice(&geometry.indices)))?;
        stream(geometry.normals.as_deref().map(bytemuck::cast_slice))?;
        stream(geometry.tangents.as_deref().map(bytemuck::cast_slice))?;
        stream(geometry.colors.as_deref().map(bytemuck::cast_slice))?;
        for uv in &geometry.texcoords {
            stream(Some(bytemuck::cast_slice(uv)))?;
        }
        Ok(digest.finalize().into())
    }

    pub(super) fn append(
        &self,
        key: [u8; 32],
        out: &mut PreparedScene,
        check: &dyn Fn() -> TraceResult<()>,
    ) -> TraceResult<Option<(Bounds, usize, usize)>> {
        let mesh = {
            let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
            state.clock = state.clock.saturating_add(1);
            let clock = state.clock;
            state.entries.get_mut(&key).map(|(mesh, tick)| {
                *tick = clock;
                mesh.clone()
            })
        };
        let Some(mesh) = mesh else { return Ok(None) };
        let node_base = out.nodes.len() as u32;
        let triangle_base = out.triangles.len() as u32;
        for chunk in mesh.triangles.chunks(1024) {
            check()?;
            out.triangles.extend_from_slice(chunk);
        }
        for chunk in mesh.nodes.chunks(1024) {
            check()?;
            out.nodes.extend(
                chunk
                    .iter()
                    .map(|&node| relocate(node, node_base, triangle_base, true)),
            );
        }
        Ok(Some((mesh.bounds, mesh.skipped, mesh.fallback)))
    }

    pub(super) fn save(
        &self,
        range: &MeshRange,
        out: &PreparedScene,
        facts: (Bounds, usize, usize),
        check: &dyn Fn() -> TraceResult<()>,
    ) -> TraceResult<()> {
        let bytes = size_of::<Mesh>()
            + range.triangles.len() * size_of::<GpuTriangle>()
            + range.nodes.len() * size_of::<GpuBvhNode>();
        if bytes > MAX_BYTES {
            return Ok(());
        }
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.entries.contains_key(&range.key) {
            return Ok(());
        }
        while state.bytes + bytes > MAX_BYTES || state.entries.len() >= MAX_ENTRIES {
            let Some(victim) = state
                .entries
                .iter()
                .filter(|(_, (mesh, _))| Arc::strong_count(mesh) == 1)
                .min_by_key(|(_, (_, tick))| *tick)
                .map(|(key, _)| *key)
            else {
                return Ok(());
            };
            let retired = state.entries.remove(&victim).expect("known cache entry").0;
            state.bytes -= retired.bytes();
        }
        // Serialize reservations with insertion so concurrent workers cannot exceed the budget.
        let mut triangles = memory::reserved(range.triangles.len())?;
        for chunk in out.triangles[range.triangles.clone()].chunks(1024) {
            check()?;
            triangles.extend_from_slice(chunk);
        }
        let mut nodes = memory::reserved(range.nodes.len())?;
        for chunk in out.nodes[range.nodes.clone()].chunks(1024) {
            check()?;
            nodes.extend(chunk.iter().map(|&node| {
                relocate(
                    node,
                    range.nodes.start as u32,
                    range.triangles.start as u32,
                    false,
                )
            }));
        }
        let (bounds, skipped, fallback) = facts;
        let mesh = Arc::new(Mesh {
            triangles,
            nodes,
            bounds,
            skipped,
            fallback,
        });
        state.clock = state.clock.saturating_add(1);
        let clock = state.clock;
        let actual = mesh.bytes();
        if state.bytes + actual <= MAX_BYTES {
            state.bytes += actual;
            state.entries.insert(range.key, (mesh, clock));
        }
        Ok(())
    }
}

fn relocate(mut node: GpuBvhNode, nodes: u32, triangles: u32, append: bool) -> GpuBvhNode {
    let offset = |v: u32, base| if append { v + base } else { v - base };
    if node.links[3] != 0 {
        node.links[2] = offset(node.links[2], triangles);
    } else {
        node.links[0] = offset(node.links[0], nodes);
        node.links[1] = offset(node.links[1], nodes);
    }
    node
}
