use crate::{
    source::{IdentityTable, Inventory, Parsed},
    types::*,
};
use cell_3d::asset::*;
use gltf::{
    accessor::{DataType, Dimensions},
    mesh::{Mode, Semantic},
};
use std::collections::{BTreeMap, BTreeSet};

/// Validate complete byte ranges before gltf-rs readers perform unchecked usize arithmetic.
pub(crate) fn preflight(
    parsed: &Parsed,
    inventory: &Inventory<'_>,
    limits: &ImportLimits,
    control: &ImportControl<'_>,
) -> ImportResult<()> {
    let mut sparse_indices = 0u64;
    let mut validation_bytes = 0u64;
    for accessor in parsed.document.accessors() {
        control.check()?;
        if matches!(
            accessor.dimensions(),
            Dimensions::Mat2 | Dimensions::Mat3 | Dimensions::Mat4
        ) {
            return Err(ImportError::Unsupported(
                "matrix accessor outside static geometry profile".into(),
            ));
        }
        let component = accessor.data_type().size();
        let size = accessor.size();
        require(
            accessor.count() > 0 && accessor.count() <= u32::MAX as usize,
            "accessor count",
        )?;
        if let Some(view) = accessor.view() {
            span(&view, accessor.offset(), accessor.count(), size, component)?;
        } else {
            require(
                accessor.offset() == 0 && accessor.sparse().is_some(),
                "accessor has no base or sparse data",
            )?;
        }
        if let Some(sparse) = accessor.sparse() {
            require(
                sparse.count() > 0 && sparse.count() <= accessor.count(),
                "sparse count",
            )?;
            let indices = sparse.indices();
            let index_view = indices.view();
            let index_size = indices.index_type().size();
            sparse_indices = add(
                sparse_indices,
                sparse.count() as u64,
                limits.max_indices,
                "sparse validation indices",
            )?;
            validation_bytes = add(
                validation_bytes,
                (sparse.count() as u64)
                    .checked_mul(index_size as u64)
                    .ok_or(ImportError::Budget("sparse validation bytes"))?,
                limits.max_decoded_bytes,
                "sparse validation bytes",
            )?;
            require(
                index_view.stride().is_none() && sparse.values().view().stride().is_none(),
                "sparse buffer views cannot be interleaved",
            )?;
            span(
                &index_view,
                indices.offset(),
                sparse.count(),
                index_size,
                index_size,
            )?;
            span(
                &sparse.values().view(),
                sparse.values().offset(),
                sparse.count(),
                size,
                component,
            )?;
            let bytes = inventory
                .buffer(index_view.buffer().index())
                .ok_or_else(|| invalid("missing sparse buffer"))?;
            let start = index_view.offset() + indices.offset();
            let end = start + sparse.count() * index_size;
            let mut previous = None;
            for (ordinal, value) in bytes[start..end].chunks_exact(index_size).enumerate() {
                if ordinal % 4096 == 0 {
                    control.check()?;
                }
                let index = match index_size {
                    1 => value[0] as u32,
                    2 => u16::from_le_bytes(value.try_into().unwrap()) as u32,
                    4 => u32::from_le_bytes(value.try_into().unwrap()),
                    _ => unreachable!(),
                };
                require(
                    (index as usize) < accessor.count()
                        && previous.is_none_or(|before| index > before),
                    "sparse indices must be increasing and in range",
                )?;
                previous = Some(index);
            }
        }
    }
    for mesh in parsed.document.meshes() {
        for primitive in mesh.primitives() {
            require(
                primitive.mode() == Mode::Triangles,
                "only triangle-list topology is supported",
            )?;
            let positions = primitive
                .get(&Semantic::Positions)
                .ok_or_else(|| invalid("primitive has no positions"))?;
            for (semantic, attribute) in primitive.attributes() {
                require(
                    attribute.count() == positions.count(),
                    "vertex attribute counts disagree",
                )?;
                let floats = attribute.data_type() == DataType::F32 && !attribute.normalized();
                let normalized = matches!(attribute.data_type(), DataType::U8 | DataType::U16)
                    && attribute.normalized();
                let supported = match semantic {
                    Semantic::Positions | Semantic::Normals => {
                        floats && attribute.dimensions() == Dimensions::Vec3
                    }
                    Semantic::Tangents => floats && attribute.dimensions() == Dimensions::Vec4,
                    Semantic::TexCoords(set) => {
                        set < 4
                            && (floats || normalized)
                            && attribute.dimensions() == Dimensions::Vec2
                    }
                    Semantic::Colors(0) => {
                        (floats || normalized)
                            && matches!(attribute.dimensions(), Dimensions::Vec3 | Dimensions::Vec4)
                    }
                    Semantic::Joints(0) => {
                        !attribute.normalized()
                            && matches!(attribute.data_type(), DataType::U8 | DataType::U16)
                            && attribute.dimensions() == Dimensions::Vec4
                    }
                    Semantic::Weights(0) => {
                        (floats || normalized) && attribute.dimensions() == Dimensions::Vec4
                    }
                    _ => false,
                };
                if !supported {
                    return Err(ImportError::Unsupported(format!(
                        "attribute {semantic:?} format outside static profile"
                    )));
                }
            }
            let uv_sets: BTreeSet<_> = primitive
                .attributes()
                .filter_map(|(semantic, _)| match semantic {
                    Semantic::TexCoords(set) => Some(set),
                    _ => None,
                })
                .collect();
            require(
                uv_sets.iter().copied().eq(0..uv_sets.len() as u32),
                "UV sets must be consecutive from zero",
            )?;
            require(
                primitive.get(&Semantic::Tangents).is_none()
                    || primitive.get(&Semantic::Normals).is_some(),
                "tangents require normals",
            )?;
            if let Some(indices) = primitive.indices() {
                require(
                    indices.dimensions() == Dimensions::Scalar
                        && !indices.normalized()
                        && matches!(
                            indices.data_type(),
                            DataType::U8 | DataType::U16 | DataType::U32
                        )
                        && indices.count() % 3 == 0,
                    "triangle index format or count",
                )?;
            } else {
                require(
                    positions.count() % 3 == 0,
                    "non-indexed triangle vertex count",
                )?;
            }
        }
    }
    Ok(())
}
fn span(
    view: &gltf::buffer::View<'_>,
    offset: usize,
    count: usize,
    size: usize,
    alignment: usize,
) -> ImportResult<()> {
    let stride = view.stride().unwrap_or(size);
    require(
        stride >= size
            && stride.is_multiple_of(alignment)
            && offset.is_multiple_of(alignment)
            && view.offset().is_multiple_of(alignment),
        "accessor stride or alignment",
    )?;
    let end = count
        .checked_sub(1)
        .and_then(|n| n.checked_mul(stride))
        .and_then(|n| n.checked_add(size))
        .and_then(|n| n.checked_add(offset))
        .ok_or_else(|| invalid("accessor range overflow"))?;
    require(end <= view.length(), "accessor exceeds buffer view")
}

pub(crate) struct Selection {
    pub scene: usize,
    pub nodes: Vec<(usize, Option<usize>)>,
    pub meshes: BTreeSet<usize>,
    pub materials: BTreeSet<usize>,
}
pub(crate) fn select(
    parsed: &Parsed,
    options: &ImportOptions,
    control: &ImportControl<'_>,
) -> ImportResult<Selection> {
    let scene = if let Some(index) = options.selected_scene {
        parsed.document.scenes().nth(index as usize)
    } else {
        parsed.document.default_scene().or_else(|| {
            (parsed.document.scenes().len() == 1)
                .then(|| parsed.document.scenes().next())
                .flatten()
        })
    }
    .ok_or_else(|| invalid("select one existing scene; no unambiguous default scene"))?;
    let mut selection = Selection {
        scene: scene.index(),
        nodes: Vec::new(),
        meshes: BTreeSet::new(),
        materials: BTreeSet::new(),
    };
    let mut visited = BTreeSet::new();
    let mut stack: Vec<_> = scene.nodes().map(|node| (node, None)).collect();
    stack.reverse();
    while let Some((node, parent)) = stack.pop() {
        control.check()?;
        require(
            visited.insert(node.index()),
            "selected hierarchy contains a cycle or multiple parents",
        )?;
        if selection.nodes.len() >= options.limits.max_objects {
            return Err(ImportError::Budget("selected nodes"));
        }
        selection.nodes.push((node.index(), parent));
        if let Some(mesh) = node.mesh() {
            selection.meshes.insert(mesh.index());
        }
        let mut children: Vec<_> = node
            .children()
            .map(|child| (child, Some(node.index())))
            .collect();
        children.reverse();
        stack.extend(children);
    }
    require(!selection.nodes.is_empty(), "selected scene has no nodes")?;
    for mesh in parsed
        .document
        .meshes()
        .filter(|mesh| selection.meshes.contains(&mesh.index()))
    {
        for primitive in mesh.primitives() {
            if let Some(index) = primitive.material().index() {
                selection.materials.insert(index);
            }
        }
    }
    Ok(selection)
}

pub(crate) async fn convert<S: BlobSink>(
    parsed: &Parsed,
    inventory: &Inventory<'_>,
    selected: &Selection,
    table: &IdentityTable,
    sink: &mut S,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<(ModelAsset, BTreeMap<String, String>)> {
    let mut model = ModelAsset {
        lighting: None,
        skinning: None,
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: Vec::new(),
        nodes: Vec::new(),
        meshes: Vec::new(),
        material_slots: Vec::new(),
        thumbnail_view: Default::default(),
    };
    for (index, parent) in &selected.nodes {
        let node = parsed.document.nodes().nth(*index).unwrap();
        model.nodes.push(ModelNode {
            id: table.local(&format!("node/{index}"))?,
            name: crate::transform::name(node.name(), &format!("Node {}", index + 1)),
            parent: parent
                .map(|index| table.local(&format!("node/{index}")))
                .transpose()?,
            transform: crate::transform::node_transform(&parsed.raw["nodes"][*index])?,
            mesh: node
                .mesh()
                .map(|mesh| table.local(&format!("mesh/{}", mesh.index())))
                .transpose()?,
        });
    }
    let mut packer = BlockPacker::new(meter.limits.block_bytes);
    for mesh in parsed
        .document
        .meshes()
        .filter(|mesh| selected.meshes.contains(&mesh.index()))
    {
        let mut converted = ModelMesh {
            id: table.local(&format!("mesh/{}", mesh.index()))?,
            primitives: Vec::new(),
        };
        for primitive in mesh.primitives() {
            control.check()?;
            let reader = primitive.reader(|buffer| inventory.buffer(buffer.index()));
            let count = primitive.get(&Semantic::Positions).unwrap().count() as u64;
            meter.vertices = add(meter.vertices, count, meter.limits.max_vertices, "vertices")?;
            let mut bounds = Bounds {
                min: [f64::INFINITY; 3],
                max: [f64::NEG_INFINITY; 3],
            };
            let positions = write_stream(
                reader
                    .read_positions()
                    .ok_or_else(|| invalid("unreadable positions"))?,
                StreamDescriptor {
                    count,
                    format: ElementFormat::F32x3,
                },
                |value, bytes| {
                    finite(&value)?;
                    for (i, &component) in value.iter().enumerate() {
                        bounds.min[i] = bounds.min[i].min(component as f64);
                        bounds.max[i] = bounds.max[i].max(component as f64);
                    }
                    pack(value, bytes);
                    Ok(())
                },
                &mut packer,
                sink,
                meter,
                control,
            )
            .await?;
            let normals = if let Some(values) = reader.read_normals() {
                Some(
                    write_stream(
                        values,
                        StreamDescriptor {
                            count,
                            format: ElementFormat::F32x3,
                        },
                        |value, bytes| {
                            direction(&value)?;
                            pack(value, bytes);
                            Ok(())
                        },
                        &mut packer,
                        sink,
                        meter,
                        control,
                    )
                    .await?,
                )
            } else {
                None
            };
            let tangents = if let Some(values) = reader.read_tangents() {
                Some(
                    write_stream(
                        values,
                        StreamDescriptor {
                            count,
                            format: ElementFormat::F32x4,
                        },
                        |value, bytes| {
                            direction(&value[..3])?;
                            require(value[3].abs() == 1., "tangent handedness")?;
                            pack(value, bytes);
                            Ok(())
                        },
                        &mut packer,
                        sink,
                        meter,
                        control,
                    )
                    .await?,
                )
            } else {
                None
            };
            let mut texcoords = Vec::new();
            for set in 0..4 {
                if let Some(values) = reader.read_tex_coords(set) {
                    texcoords.push(
                        write_stream(
                            values.into_f32(),
                            StreamDescriptor {
                                count,
                                format: ElementFormat::F32x2,
                            },
                            |value, bytes| {
                                finite(&value)?;
                                pack(value, bytes);
                                Ok(())
                            },
                            &mut packer,
                            sink,
                            meter,
                            control,
                        )
                        .await?,
                    );
                }
            }
            let colors = if let Some(values) = reader.read_colors(0) {
                Some(
                    write_stream(
                        values.into_rgba_f32(),
                        StreamDescriptor {
                            count,
                            format: ElementFormat::F32x4,
                        },
                        |value, bytes| {
                            finite(&value)?;
                            require(
                                value.iter().all(|v| (0. ..=1.).contains(v)),
                                "vertex color range",
                            )?;
                            pack(value, bytes);
                            Ok(())
                        },
                        &mut packer,
                        sink,
                        meter,
                        control,
                    )
                    .await?,
                )
            } else {
                None
            };
            let joints = if let Some(values) = reader.read_joints(0) {
                Some(
                    write_stream(
                        values.into_u16(),
                        StreamDescriptor {
                            count,
                            format: ElementFormat::U16x4,
                        },
                        |value, bytes| {
                            bytes.extend(value.into_iter().flat_map(u16::to_le_bytes));
                            Ok(())
                        },
                        &mut packer,
                        sink,
                        meter,
                        control,
                    )
                    .await?,
                )
            } else {
                None
            };
            let weights = if let Some(values) = reader.read_weights(0) {
                Some(
                    write_stream(
                        values.into_f32(),
                        StreamDescriptor {
                            count,
                            format: ElementFormat::F32x4,
                        },
                        |value, bytes| {
                            finite(&value)?;
                            require(
                                value.iter().all(|weight| *weight >= 0.),
                                "negative skin weight",
                            )?;
                            require(
                                (value.iter().map(|weight| *weight as f64).sum::<f64>() - 1.).abs()
                                    <= 1e-3,
                                "skin weights must sum to one",
                            )?;
                            pack(value, bytes);
                            Ok(())
                        },
                        &mut packer,
                        sink,
                        meter,
                        control,
                    )
                    .await?,
                )
            } else {
                None
            };
            require(
                joints.is_some() == weights.is_some(),
                "JOINTS_0 and WEIGHTS_0 must be paired",
            )?;
            let index_count = primitive
                .indices()
                .map(|v| v.count() as u64)
                .unwrap_or(count);
            meter.indices = add(
                meter.indices,
                index_count,
                meter.limits.max_indices,
                "indices",
            )?;
            let indices: Box<dyn Iterator<Item = u32> + '_> =
                if let Some(values) = reader.read_indices() {
                    Box::new(values.into_u32())
                } else {
                    Box::new(0..count as u32)
                };
            let indices = write_stream(
                indices,
                StreamDescriptor {
                    count: index_count,
                    format: ElementFormat::U32,
                },
                |value, bytes| {
                    require((value as u64) < count, "index out of range")?;
                    bytes.extend_from_slice(&value.to_le_bytes());
                    Ok(())
                },
                &mut packer,
                sink,
                meter,
                control,
            )
            .await?;
            converted.primitives.push(MeshPrimitive {
                id: table.local(&format!("primitive/{}/{}", mesh.index(), primitive.index()))?,
                positions,
                normals,
                tangents,
                texcoords,
                colors,
                joints,
                weights,
                indices,
                material_slot: primitive
                    .material()
                    .index()
                    .map(|index| table.local(&format!("slot/material/{index}")))
                    .transpose()?,
                bounds,
            });
        }
        model.meshes.push(converted);
    }
    model.blocks = packer.finish(sink, meter, control).await?;
    let mut bindings = BTreeMap::new();
    for index in &selected.materials {
        let id = table.local(&format!("slot/material/{index}"))?;
        bindings.insert(
            id.as_str().to_owned(),
            table.key(&format!("material/{index}"))?,
        );
        model
            .material_slots
            .push(MaterialSlot { id, material: None });
    }
    model.validate()?;
    Ok((model, bindings))
}
fn finite(value: &[f32]) -> ImportResult<()> {
    require(
        value.iter().all(|v| v.is_finite()),
        "non-finite vertex value",
    )
}
fn direction(value: &[f32]) -> ImportResult<()> {
    finite(value)?;
    require(
        (value.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() - 1.).abs() <= 1e-3,
        "non-unit normal or tangent",
    )
}
fn pack<const N: usize>(value: [f32; N], bytes: &mut Vec<u8>) {
    for v in value {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
}
struct StreamDescriptor {
    count: u64,
    format: ElementFormat,
}

struct BlockPacker {
    buffer: Vec<u8>,
    blocks: Vec<DataBlock>,
    limit: usize,
    reserved: u64,
}
impl BlockPacker {
    fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            blocks: Vec::new(),
            limit: (limit / 4) * 4,
            reserved: 0,
        }
    }
    fn current_role(&self) -> String {
        format!("geometry/{}", self.blocks.len())
    }
    fn ensure_space(&mut self, additional: usize, meter: &mut Meter<'_>) -> ImportResult<()> {
        let needed = self.buffer.len() + additional;
        if needed > self.buffer.capacity() {
            let target = needed
                .max(self.buffer.capacity().saturating_mul(2))
                .max(4096)
                .min(self.limit);
            let old_cap = self.buffer.capacity();
            let ask = target - old_cap;
            meter.reserve(ask as u64)?;
            self.reserved += ask as u64;
            if self
                .buffer
                .try_reserve_exact(target - self.buffer.len())
                .is_err()
            {
                return Err(ImportError::Budget("geometry stream allocation"));
            }
            if self.buffer.capacity() > target {
                let extra = (self.buffer.capacity() - target) as u64;
                meter.reserve(extra)?;
                self.reserved += extra;
            }
        }
        Ok(())
    }
    async fn flush<S: BlobSink>(
        &mut self,
        sink: &mut S,
        meter: &mut Meter<'_>,
        control: &ImportControl<'_>,
    ) -> ImportResult<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let blob = meter.emit(sink, &self.buffer, control).await?;
        let role = self.current_role();
        let len = self.buffer.len() as u64;
        self.blocks.push(DataBlock { role, blob, len });
        self.buffer.clear();
        Ok(())
    }
    async fn finish<S: BlobSink>(
        mut self,
        sink: &mut S,
        meter: &mut Meter<'_>,
        control: &ImportControl<'_>,
    ) -> ImportResult<Vec<DataBlock>> {
        self.flush(sink, meter, control).await?;
        meter.release(self.reserved);
        Ok(self.blocks)
    }
}

async fn write_stream<I, F, S>(
    values: I,
    descriptor: StreamDescriptor,
    mut encode: F,
    packer: &mut BlockPacker,
    sink: &mut S,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<TypedStream>
where
    I: Iterator,
    F: FnMut(I::Item, &mut Vec<u8>) -> ImportResult<()>,
    S: BlobSink,
{
    let StreamDescriptor { count, format } = descriptor;
    let size = format.size() as usize;
    meter.decoded(
        count
            .checked_mul(size as u64)
            .ok_or(ImportError::Budget("stream size"))?,
    )?;
    if packer.buffer.len() + size > packer.limit {
        packer.flush(sink, meter, control).await?;
    }
    let mut chunks = Vec::new();
    let mut span_start = packer.buffer.len() as u64;
    let mut actual = 0u64;
    for value in values {
        if actual.is_multiple_of(4096) {
            control.check()?;
        }
        require(actual < count, "accessor iterator longer than declared")?;
        if packer.buffer.len() + size > packer.limit {
            let span_len = packer.buffer.len() as u64 - span_start;
            if span_len > 0 {
                chunks.push(BlobSpan {
                    role: packer.current_role(),
                    offset: span_start,
                    len: span_len,
                });
            }
            packer.flush(sink, meter, control).await?;
            span_start = 0;
        }
        packer.ensure_space(size, meter)?;
        encode(value, &mut packer.buffer)?;
        actual += 1;
    }
    require(actual == count, "accessor iterator shorter than declared")?;
    let tail_len = packer.buffer.len() as u64 - span_start;
    if tail_len > 0 {
        chunks.push(BlobSpan {
            role: packer.current_role(),
            offset: span_start,
            len: tail_len,
        });
    }
    Ok(TypedStream {
        format,
        count,
        stride: size as u32,
        chunks,
    })
}
