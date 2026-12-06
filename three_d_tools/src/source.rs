use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

use cell_3d::{asset::LocalId, provenance::SourceObjectIdentity};
use cell_id::IdGenerator;
use db::BlobId;

use crate::types::*;

pub(crate) struct Parsed {
    pub document: gltf::Document,
    pub raw: serde_json::Value,
    pub bin: Option<Range<usize>>,
    pub json_bytes: usize,
}

pub(crate) fn parse_root(
    bytes: &[u8],
    limits: &ImportLimits,
    allow_node_animation: bool,
) -> ImportResult<Parsed> {
    let (json, bin) = if bytes.starts_with(b"glTF") {
        glb_ranges(bytes)?
    } else {
        (0..bytes.len(), None)
    };
    if json.len() as u64 > limits.max_json_bytes {
        return Err(ImportError::Budget("source JSON bytes"));
    }
    let json_bytes = json.len();
    let admission = (json_bytes as u64)
        .checked_mul(32)
        .and_then(|n| n.checked_add(bytes.len() as u64))
        .ok_or(ImportError::Budget("source JSON working bytes"))?;
    if admission > limits.max_working_bytes {
        return Err(ImportError::Budget("source JSON working bytes"));
    }
    let raw: serde_json::Value = serde_json::from_slice(&bytes[json.clone()])?;
    require(raw.is_object(), "glTF root must be an object")?;
    // Inspect the declared profile before third-party validation can discard unsupported payloads.
    for extension in raw
        .get("extensionsRequired")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let name = extension
            .as_str()
            .ok_or_else(|| invalid("invalid required extension"))?;
        if !supported_extension(name) {
            return Err(ImportError::Unsupported(format!(
                "required extension {name}"
            )));
        }
    }
    validate_extensions(&raw)?;
    // The library exposes usize counts. Reject overflowing source values before those conversions.
    check_source_sizes(&raw, limits)?;
    check_integer_fields(&raw)?;
    crate::material::validate_pbr_extensions(&raw)?;
    for image in raw
        .get("images")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
    {
        let uri = image.get("uri");
        let view = image.get("bufferView");
        require(
            uri.is_some() != view.is_some(),
            "image requires exactly one URI or buffer view",
        )?;
        if let Some(uri) = uri {
            require(
                uri.as_str().is_some_and(|uri| !uri.is_empty()),
                "image URI must be a non-empty string",
            )?;
        }
        if view.is_some() {
            require(
                matches!(
                    image.get("mimeType").and_then(|value| value.as_str()),
                    Some("image/png" | "image/jpeg")
                ),
                "buffer-view image requires PNG or JPEG MIME",
            )?;
        }
    }
    let json: gltf::json::Root = serde_json::from_slice(&bytes[json])?;
    // Keep every library structural check. Only the exact required-extension
    // Unsupported paths for our fully validated generic adapters are exempt.
    use gltf::json::validation::{Error as ValidationError, Validate};
    let delegated = json
        .extensions_required
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            matches!(
                name.as_str(),
                "KHR_materials_ior"
                    | "KHR_materials_specular"
                    | "KHR_materials_emissive_strength"
                    | "KHR_materials_transmission"
                    | "KHR_materials_volume"
                    | "KHR_materials_clearcoat"
                    | "KHR_materials_anisotropy"
                    | "KHR_materials_sheen"
            )
        })
        .map(|(index, name)| {
            gltf::json::Path::new()
                .field("extensionsRequired")
                .index(index)
                .value_str(name)
        })
        .collect::<Vec<_>>();
    let mut validation_errors = Vec::new();
    json.validate(&json, gltf::json::Path::new, &mut |path, error| {
        let path = path();
        if error != ValidationError::Unsupported || !delegated.contains(&path) {
            validation_errors.push((path, error));
        }
    });
    if !validation_errors.is_empty() {
        return Err(invalid(
            gltf::Error::Validation(validation_errors).to_string(),
        ));
    }
    let document = gltf::Document::from_json_without_validation(json);
    if !allow_node_animation
        && (document.animations().len() != 0
            || document.skins().len() != 0
            || document.nodes().any(|node| node.skin().is_some()))
    {
        return Err(ImportError::Unsupported(
            "skin or animation requires a different import profile".into(),
        ));
    }
    if document.meshes().any(|mesh| {
        mesh.weights().is_some()
            || mesh
                .primitives()
                .any(|primitive| primitive.morph_targets().len() != 0)
    }) {
        return Err(ImportError::Unsupported(
            "morph targets require a different import profile".into(),
        ));
    }
    Ok(Parsed {
        document,
        raw,
        bin,
        json_bytes,
    })
}

fn glb_ranges(bytes: &[u8]) -> ImportResult<(Range<usize>, Option<Range<usize>>)> {
    require(bytes.len() >= 12, "truncated GLB header")?;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    if word(4) != 2 {
        return Err(ImportError::Unsupported("GLB version is not 2".into()));
    }
    let declared = usize::try_from(word(8)).map_err(|_| ImportError::Budget("GLB length"))?;
    require(
        declared >= 12 && declared == bytes.len(),
        "GLB declared length mismatch",
    )?;
    let mut offset = 12usize;
    let mut json = None;
    let mut bin = None;
    while offset < declared {
        let end = offset
            .checked_add(8)
            .ok_or_else(|| invalid("GLB chunk header overflow"))?;
        require(end <= declared, "truncated GLB chunk header")?;
        let len = word(offset) as usize;
        let kind = word(offset + 4);
        require(len.is_multiple_of(4), "GLB chunk is not four-byte aligned")?;
        let next = end
            .checked_add(len)
            .ok_or_else(|| invalid("GLB chunk overflow"))?;
        require(next <= declared, "GLB chunk exceeds input")?;
        match kind {
            0x4e4f_534a => {
                require(
                    offset == 12 && json.is_none() && len != 0,
                    "GLB must start with one JSON chunk",
                )?;
                json = Some(end..next);
            }
            0x004e_4942 => {
                require(
                    json.is_some() && bin.is_none(),
                    "duplicate or misplaced GLB BIN chunk",
                )?;
                bin = Some(end..next);
            }
            _ => return Err(ImportError::Unsupported("unknown GLB chunk type".into())),
        }
        offset = next;
    }
    Ok((json.ok_or_else(|| invalid("missing GLB JSON chunk"))?, bin))
}

pub(crate) fn supported_extension(name: &str) -> bool {
    matches!(
        name,
        "KHR_materials_unlit"
            | "KHR_texture_transform"
            | "KHR_lights_punctual"
            | "KHR_materials_ior"
            | "KHR_materials_specular"
            | "KHR_materials_emissive_strength"
            | "KHR_materials_transmission"
            | "KHR_materials_volume"
            | "KHR_materials_clearcoat"
            | "KHR_materials_anisotropy"
            | "KHR_materials_sheen"
    )
}

fn validate_extensions(raw: &serde_json::Value) -> ImportResult<()> {
    let mut declared = BTreeSet::new();
    for field in ["extensionsUsed", "extensionsRequired"] {
        if let Some(value) = raw.get(field) {
            let entries = value
                .as_array()
                .ok_or_else(|| invalid("extension declarations must be arrays"))?;
            if entries.len() > 24 {
                return Err(ImportError::Budget("extension declarations"));
            }
            let mut unique = BTreeSet::new();
            for entry in entries {
                let name = entry
                    .as_str()
                    .filter(|name| check_text(name, 128))
                    .ok_or_else(|| invalid("invalid extension declaration"))?;
                require(unique.insert(name), "duplicate extension declaration")?;
                if field == "extensionsUsed" {
                    declared.insert(name);
                } else {
                    require(
                        declared.contains(name),
                        "required extension is not declared as used",
                    )?;
                }
            }
        }
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Location {
        Root,
        Materials,
        Material,
        Other,
    }
    let mut stack = vec![(raw, Location::Root)];
    while let Some((value, location)) = stack.pop() {
        match value {
            serde_json::Value::Object(object) => {
                if let Some(extensions) = object.get("extensions") {
                    let entries = extensions
                        .as_object()
                        .ok_or_else(|| invalid("extensions must be an object"))?;
                    for (name, payload) in entries {
                        require(
                            declared.contains(name.as_str()),
                            "extension payload is not declared as used",
                        )?;
                        if matches!(
                            name.as_str(),
                            "KHR_materials_ior"
                                | "KHR_materials_specular"
                                | "KHR_materials_emissive_strength"
                                | "KHR_materials_transmission"
                                | "KHR_materials_volume"
                                | "KHR_materials_clearcoat"
                                | "KHR_materials_anisotropy"
                                | "KHR_materials_sheen"
                        ) {
                            require(
                                location == Location::Material,
                                "PBR material extension must belong to a material",
                            )?;
                        }
                        // Known payloads contain textureInfo objects with their own
                        // extension declarations. Unknown payloads remain opaque source data.
                        if supported_extension(name) {
                            stack.push((payload, Location::Other));
                        }
                    }
                }
                for (key, value) in object {
                    if key == "extras" || key == "extensions" {
                        continue;
                    }
                    stack.push((
                        value,
                        if location == Location::Root && key == "materials" {
                            Location::Materials
                        } else {
                            Location::Other
                        },
                    ));
                }
            }
            serde_json::Value::Array(values) => {
                let child = if location == Location::Materials {
                    Location::Material
                } else {
                    Location::Other
                };
                stack.extend(values.iter().map(|value| (value, child)));
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_source_sizes(raw: &serde_json::Value, limits: &ImportLimits) -> ImportResult<()> {
    let mut objects = 0usize;
    for name in [
        "scenes",
        "nodes",
        "meshes",
        "materials",
        "textures",
        "images",
        "samplers",
        "accessors",
        "bufferViews",
        "buffers",
    ] {
        if let Some(value) = raw.get(name) {
            let values = value
                .as_array()
                .ok_or_else(|| invalid(format!("{name} must be an array")))?;
            objects = objects
                .checked_add(values.len())
                .ok_or(ImportError::Budget("source objects"))?;
            if objects > limits.max_objects {
                return Err(ImportError::Budget("source objects"));
            }
        }
    }
    let accessor_count = raw
        .get("accessors")
        .and_then(|value| value.as_array())
        .map_or(0, Vec::len);
    for mesh in raw
        .get("meshes")
        .and_then(|value| value.as_array())
        .into_iter()
        .flatten()
    {
        let primitives = mesh
            .get("primitives")
            .and_then(|value| value.as_array())
            .ok_or_else(|| invalid("mesh primitives must be an array"))?;
        objects = objects
            .checked_add(primitives.len())
            .ok_or(ImportError::Budget("source objects"))?;
        if objects > limits.max_objects {
            return Err(ImportError::Budget("source objects"));
        }
        for primitive in primitives {
            // gltf-json's validation hook indexes POSITION before checking its reference error.
            let position = primitive
                .get("attributes")
                .and_then(|value| value.get("POSITION"))
                .and_then(|value| value.as_u64())
                .ok_or_else(|| invalid("missing or invalid POSITION accessor"))?;
            require(
                position < accessor_count as u64,
                "POSITION accessor reference out of range",
            )?;
        }
    }
    for accessor in raw
        .get("accessors")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let count = integer(accessor, "count", None)?;
        require(
            count > 0 && count <= u32::MAX as u64,
            "accessor count out of range",
        )?;
        checked_usize(integer(accessor, "byteOffset", Some(0))?)?;
        if let Some(sparse) = accessor.get("sparse") {
            let sparse_count = integer(sparse, "count", None)?;
            require(
                sparse_count > 0 && sparse_count <= count,
                "sparse count out of range",
            )?;
            for name in ["indices", "values"] {
                let values = sparse
                    .get(name)
                    .ok_or_else(|| invalid("missing sparse values or indices"))?;
                checked_usize(integer(values, "byteOffset", Some(0))?)?;
            }
        }
    }
    for name in ["buffers", "bufferViews"] {
        for value in raw
            .get(name)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
        {
            let length = integer(value, "byteLength", None)?;
            checked_usize(length)?;
            require(length > 0, "zero-length source buffer or view")?;
            let offset = integer(value, "byteOffset", Some(0))?;
            checked_usize(
                offset
                    .checked_add(length)
                    .ok_or_else(|| invalid("source buffer range overflow"))?,
            )?;
            if let Some(stride) = value.get("byteStride") {
                let stride = stride
                    .as_u64()
                    .ok_or_else(|| invalid("invalid source stride"))?;
                require(
                    (4..=252).contains(&stride) && stride % 4 == 0,
                    "invalid source stride",
                )?;
            }
        }
    }
    Ok(())
}
pub(crate) fn integer(
    value: &serde_json::Value,
    name: &str,
    default: Option<u64>,
) -> ImportResult<u64> {
    match value.get(name) {
        Some(value) => value
            .as_u64()
            .ok_or_else(|| invalid(format!("{name} is not an unsigned integer"))),
        None => default.ok_or_else(|| invalid(format!("missing {name}"))),
    }
}
fn checked_usize(value: u64) -> ImportResult<usize> {
    usize::try_from(value).map_err(|_| ImportError::Budget("platform source range"))
}

/// gltf-json 1.4 deserializes references and several enums with `as u32`.
/// Reject untrusted wider integers before that conversion can select a different object.
fn check_integer_fields(raw: &serde_json::Value) -> ImportResult<()> {
    let mut stack = vec![raw];
    while let Some(value) = stack.pop() {
        match value {
            serde_json::Value::Object(object) => {
                for (key, value) in object {
                    if key == "extras" {
                        continue;
                    }
                    if key == "extensions" {
                        if let Some(transform) = value.get("KHR_texture_transform") {
                            stack.push(transform);
                        }
                        continue;
                    }
                    let scalar = matches!(
                        key.as_str(),
                        "scene"
                            | "mesh"
                            | "skin"
                            | "camera"
                            | "skeleton"
                            | "buffer"
                            | "bufferView"
                            | "sampler"
                            | "source"
                            | "index"
                            | "material"
                            | "componentType"
                            | "mode"
                            | "minFilter"
                            | "magFilter"
                            | "wrapS"
                            | "wrapT"
                            | "texCoord"
                    ) || (key == "indices" && !value.is_object());
                    if scalar {
                        check_u32(value)?;
                    }
                    if key == "children"
                        || key == "joints"
                        || (key == "nodes"
                            && value.as_array().is_some_and(|values| {
                                values.first().is_some_and(|value| !value.is_object())
                            }))
                    {
                        for value in value
                            .as_array()
                            .ok_or_else(|| invalid("reference list must be an array"))?
                        {
                            check_u32(value)?;
                        }
                    }
                    if key == "attributes" {
                        for value in value
                            .as_object()
                            .ok_or_else(|| invalid("attributes must be an object"))?
                            .values()
                        {
                            check_u32(value)?;
                        }
                    }
                    stack.push(value);
                }
            }
            serde_json::Value::Array(values) => stack.extend(values),
            _ => {}
        }
    }
    Ok(())
}
fn check_u32(value: &serde_json::Value) -> ImportResult<()> {
    require(
        value.as_u64().is_some_and(|value| value <= u32::MAX as u64),
        "glTF reference or enum exceeds unsigned 32-bit range",
    )
}

enum Data<'a> {
    Borrowed(&'a [u8]),
    Shared(Arc<[u8]>),
    Owned(Vec<u8>),
}
impl Data<'_> {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Borrowed(v) => v,
            Self::Shared(v) => v,
            Self::Owned(v) => v,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Location {
    data: usize,
    offset: usize,
    len: usize,
}
pub(crate) struct ImageSource {
    pub location: Location,
    pub mime: Option<String>,
}
pub(crate) struct PendingFile {
    pub path: String,
    pub kind: SourceFileKind,
    pub location: Location,
    pub digest: BlobId,
}
pub(crate) struct Inventory<'a> {
    data: Vec<Data<'a>>,
    pub buffers: Vec<Location>,
    pub images: Vec<ImageSource>,
    pub files: Vec<PendingFile>,
}
impl Inventory<'_> {
    pub fn bytes(&self, location: Location) -> &[u8] {
        &self.data[location.data].bytes()[location.offset..location.offset + location.len]
    }
    pub fn buffer(&self, index: usize) -> Option<&[u8]> {
        self.buffers
            .get(index)
            .map(|location| self.bytes(*location))
    }
    pub fn snapshot_digest(&self) -> ImportResult<BlobId> {
        Ok(cell_3d::import_record::source_snapshot_digest(
            self.files
                .iter()
                .filter(|file| {
                    matches!(file.kind, SourceFileKind::Root | SourceFileKind::Dependency)
                })
                .map(|file| (file.path.as_str(), file.digest, file.location.len as u64)),
        )?)
    }
    pub async fn retain<S: BlobSink>(
        &self,
        table: &IdentityTable,
        retain_bytes_flag: bool,
        sink: &mut S,
        meter: &mut Meter<'_>,
        control: &ImportControl<'_>,
    ) -> ImportResult<Vec<SourceFile>> {
        let mut result = Vec::new();
        for file in &self.files {
            let bytes = self.bytes(file.location);
            let chunks = if retain_bytes_flag {
                retain_bytes(bytes, sink, meter, control).await?
            } else {
                Vec::new()
            };
            result.push(SourceFile {
                source: table.source(&format!("file/{}", file.path))?,
                path: file.path.clone(),
                kind: file.kind.clone(),
                digest: file.digest,
                len: bytes.len() as u64,
                chunks,
            });
        }
        Ok(result)
    }
}

pub(crate) async fn load_sources<'a, R: SourceResolver>(
    root: &'a [u8],
    parsed: &Parsed,
    options: &ImportOptions,
    resolver: &mut R,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<Inventory<'a>> {
    validate_relative(&options.source_name)?;
    meter.input(root.len())?;
    let root_location = Location {
        data: 0,
        offset: 0,
        len: root.len(),
    };
    let mut inventory = Inventory {
        data: vec![Data::Borrowed(root)],
        buffers: Vec::new(),
        images: Vec::new(),
        files: vec![PendingFile {
            path: options.source_name.clone(),
            kind: SourceFileKind::Root,
            location: root_location,
            digest: BlobId::for_bytes(root),
        }],
    };
    let mut cache = BTreeMap::from([(options.source_name.clone(), root_location)]);
    let mut bin_used = false;
    for buffer in parsed.document.buffers() {
        control.check()?;
        let location = match buffer.source() {
            gltf::buffer::Source::Bin => {
                require(!bin_used, "multiple buffers refer to the GLB BIN chunk")?;
                bin_used = true;
                let range = parsed
                    .bin
                    .clone()
                    .ok_or_else(|| invalid("buffer requires absent GLB BIN"))?;
                require(
                    buffer.length() <= range.len() && range.len() - buffer.length() <= 3,
                    "GLB BIN and buffer length disagree",
                )?;
                require(
                    root[range.start + buffer.length()..range.end]
                        .iter()
                        .all(|v| *v == 0),
                    "non-zero GLB BIN padding",
                )?;
                Location {
                    data: 0,
                    offset: range.start,
                    len: buffer.length(),
                }
            }
            gltf::buffer::Source::Uri(uri) => {
                let location = resolve_uri(
                    uri,
                    options,
                    resolver,
                    &mut inventory,
                    &mut cache,
                    meter,
                    control,
                )
                .await?;
                require(
                    inventory.bytes(location).len() == buffer.length(),
                    "external buffer length differs from declaration",
                )?;
                location
            }
        };
        inventory.buffers.push(location);
    }
    if parsed.bin.is_some() && !bin_used {
        return Err(invalid("unreferenced GLB BIN chunk"));
    }
    // These guards precede accessor readers and image buffer-view slicing.
    for view in parsed.document.views() {
        let bytes = inventory
            .buffer(view.buffer().index())
            .ok_or_else(|| invalid("missing buffer"))?;
        let end = view
            .offset()
            .checked_add(view.length())
            .ok_or_else(|| invalid("buffer view overflow"))?;
        require(end <= bytes.len(), "buffer view exceeds supplied buffer")?;
    }
    for image in parsed.document.images() {
        control.check()?;
        let (location, mime, embedded) = match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                let base = inventory.buffers[view.buffer().index()];
                let offset = base
                    .offset
                    .checked_add(view.offset())
                    .ok_or_else(|| invalid("image range overflow"))?;
                (
                    Location {
                        data: base.data,
                        offset,
                        len: view.length(),
                    },
                    Some(mime_type.to_owned()),
                    true,
                )
            }
            gltf::image::Source::Uri { uri, mime_type } => {
                let data_uri = uri.starts_with("data:");
                let location = resolve_uri(
                    uri,
                    options,
                    resolver,
                    &mut inventory,
                    &mut cache,
                    meter,
                    control,
                )
                .await?;
                let mime = mime_type.map(str::to_owned).or_else(|| {
                    data_uri
                        .then(|| {
                            data_url::DataUrl::process(uri)
                                .ok()
                                .map(|v| v.mime_type().to_string())
                        })
                        .flatten()
                });
                (location, mime, data_uri)
            }
        };
        if embedded {
            let digest = BlobId::for_bytes(inventory.bytes(location));
            push_file(
                &mut inventory,
                PendingFile {
                    path: format!("@embedded/image/{}", image.index()),
                    kind: SourceFileKind::EmbeddedImage,
                    location,
                    digest,
                },
                meter.limits,
            )?;
        }
        inventory.images.push(ImageSource { location, mime });
    }
    Ok(inventory)
}

fn push_file(
    inventory: &mut Inventory<'_>,
    file: PendingFile,
    limits: &ImportLimits,
) -> ImportResult<()> {
    if inventory.files.len() + 1 >= limits.max_dependencies {
        return Err(ImportError::Budget("retained source files"));
    }
    inventory.files.push(file);
    Ok(())
}

async fn resolve_uri<R: SourceResolver>(
    uri: &str,
    options: &ImportOptions,
    resolver: &mut R,
    inventory: &mut Inventory<'_>,
    cache: &mut BTreeMap<String, Location>,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<Location> {
    control.check()?;
    if uri.starts_with("data:") {
        let data = data_url::DataUrl::process(uri).map_err(|e| invalid(e.to_string()))?;
        let mut bytes = Vec::new();
        let fragment = data
            .decode(|chunk| {
                control.check()?;
                meter.decoded(chunk.len() as u64)?;
                let required = bytes
                    .len()
                    .checked_add(chunk.len())
                    .ok_or(ImportError::Budget("data URI bytes"))?;
                if required > bytes.capacity() {
                    let available = meter
                        .limits
                        .max_working_bytes
                        .saturating_sub(meter.working_bytes);
                    let growth = required
                        .saturating_sub(bytes.capacity())
                        .max(bytes.capacity().min(1024 * 1024));
                    let growth = growth.min(usize::try_from(available).unwrap_or(usize::MAX));
                    require(
                        growth >= required - bytes.capacity(),
                        "data URI working budget",
                    )?;
                    meter.reserve(growth as u64)?;
                    let old_capacity = bytes.capacity();
                    bytes
                        .try_reserve_exact(old_capacity + growth - bytes.len())
                        .map_err(|_| ImportError::Budget("data URI allocation"))?;
                    // Account for an allocator returning more capacity than requested.
                    if bytes.capacity() > old_capacity + growth {
                        meter.reserve((bytes.capacity() - old_capacity - growth) as u64)?;
                    }
                }
                bytes.extend_from_slice(chunk);
                Ok::<_, ImportError>(())
            })
            .map_err(|e| match e {
                data_url::forgiving_base64::DecodeError::WriteError(error) => error,
                _ => invalid("invalid data URI body"),
            })?;
        require(fragment.is_none(), "data URI fragments are unsupported")?;
        require(!bytes.is_empty(), "empty data URI")?;
        let location = Location {
            data: inventory.data.len(),
            offset: 0,
            len: bytes.len(),
        };
        inventory.data.push(Data::Owned(bytes));
        return Ok(location);
    }
    let path = dependency_path(&options.source_name, uri)?;
    if let Some(location) = cache.get(&path) {
        return Ok(*location);
    }
    let maximum = meter
        .limits
        .max_input_bytes
        .saturating_sub(meter.stats.input_bytes)
        .min(
            meter
                .limits
                .max_working_bytes
                .saturating_sub(meter.working_bytes),
        );
    if maximum == 0 {
        return Err(ImportError::Budget("dependency bytes"));
    }
    let request = DependencyRequest {
        path: path.clone(),
        max_bytes: maximum,
    };
    let bytes = resolver.resolve(&request).await?;
    control.check()?;
    require(!bytes.is_empty(), "empty dependency")?;
    meter.input(bytes.len())?;
    meter.reserve(bytes.len() as u64)?;
    let digest = BlobId::for_bytes(&bytes);
    let location = Location {
        data: inventory.data.len(),
        offset: 0,
        len: bytes.len(),
    };
    inventory.data.push(Data::Shared(bytes));
    push_file(
        inventory,
        PendingFile {
            path: path.clone(),
            kind: SourceFileKind::Dependency,
            location,
            digest,
        },
        meter.limits,
    )?;
    cache.insert(path, location);
    Ok(location)
}

pub(crate) fn dependency_path(root: &str, uri: &str) -> ImportResult<String> {
    if uri.len() > 4096 {
        return Err(ImportError::Budget("dependency URI bytes"));
    }
    let mut decoded = Vec::with_capacity(uri.len());
    let mut input = uri.as_bytes().iter().copied();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let hex = |value: Option<u8>| {
                value
                    .and_then(|v| (v as char).to_digit(16))
                    .ok_or_else(|| invalid("invalid percent escape"))
            };
            decoded.push((hex(input.next())? * 16 + hex(input.next())?) as u8);
        } else {
            decoded.push(byte);
        }
    }
    let decoded =
        String::from_utf8(decoded).map_err(|_| invalid("dependency path is not UTF-8"))?;
    validate_relative(&decoded)?;
    let joined = match root.rsplit_once('/') {
        Some((base, _)) => format!("{base}/{decoded}"),
        None => decoded,
    };
    validate_relative(&joined)?;
    Ok(joined)
}
fn validate_relative(path: &str) -> ImportResult<()> {
    require(
        check_text(path, 1024)
            && !path.starts_with(['/', '@'])
            && !path.contains(['\\', ':', '?', '#', '%'])
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..")
            && path.split('/').count() <= 32,
        "dependency must be a canonical relative package path",
    )
}

pub(crate) async fn retain_bytes<S: BlobSink>(
    bytes: &[u8],
    sink: &mut S,
    meter: &mut Meter<'_>,
    control: &ImportControl<'_>,
) -> ImportResult<Vec<SourceChunk>> {
    let mut chunks = Vec::new();
    for chunk in bytes.chunks(meter.limits.block_bytes) {
        let blob = meter.emit(sink, chunk, control).await?;
        chunks.push(SourceChunk {
            blob,
            len: chunk.len() as u64,
        });
    }
    Ok(chunks)
}

pub(crate) struct IdentityTable {
    pub sidecar: SourceSidecar,
}
impl IdentityTable {
    pub fn new<G: IdGenerator>(
        parsed: &Parsed,
        inventory: &Inventory<'_>,
        options: &ImportOptions,
        ids: &mut G,
    ) -> ImportResult<Self> {
        require(
            check_text(&options.namespace, 1024),
            "invalid source namespace",
        )?;
        let snapshot = inventory.snapshot_digest()?;
        let mut locators = BTreeSet::new();
        for scene in parsed.document.scenes() {
            locators.insert(format!("scene/{}", scene.index()));
        }
        for node in parsed.document.nodes() {
            locators.insert(format!("node/{}", node.index()));
        }
        for mesh in parsed.document.meshes() {
            locators.insert(format!("mesh/{}", mesh.index()));
            for primitive in mesh.primitives() {
                locators.insert(format!("primitive/{}/{}", mesh.index(), primitive.index()));
            }
        }
        for material in parsed.document.materials() {
            let index = material.index().unwrap();
            locators.insert(format!("material/{index}"));
            locators.insert(format!("slot/material/{index}"));
            for usage in [
                "base_color",
                "metallic_roughness",
                "normal",
                "occlusion",
                "emissive",
            ] {
                locators.insert(format!("binding/{index}/{usage}"));
            }
            for (usage, info, ..) in
                crate::material::extension_texture_infos(&parsed.raw["materials"][index])
            {
                if info.is_some() {
                    locators.insert(format!("binding/{index}/{usage}"));
                }
            }
        }
        for image in parsed.document.images() {
            locators.insert(format!("image/{}", image.index()));
        }
        for animation in parsed.document.animations() {
            locators.insert(format!("animation/{}", animation.index()));
        }
        for skin in parsed.document.skins() {
            locators.insert(format!("skin/{}/skeleton", skin.index()));
        }
        for file in &inventory.files {
            locators.insert(format!("file/{}", file.path));
        }
        locators.insert("generated/sidecar".into());
        for scene in parsed.document.scenes() {
            locators.insert(format!("generated/prefab/scene/{}", scene.index()));
        }
        for light in parsed.document.lights().into_iter().flatten() {
            locators.insert(format!("light/{}", light.index()));
        }
        if locators.len() > options.limits.max_objects {
            return Err(ImportError::Budget("source identity objects"));
        }
        let mut sidecar = if let Some(previous) = &options.sidecar {
            require(
                previous.schema_id == "cell.gltf_sidecar"
                    && previous.schema_version == cell_3d::CURRENT_SCHEMA_VERSION,
                "unsupported identity sidecar",
            )?;
            if previous.snapshot_digest != snapshot
                || previous.project_namespace != options.namespace
            {
                return Err(ImportError::Conflict(
                    "source snapshot or namespace changed; index-based rematching is forbidden"
                        .into(),
                ));
            }
            if !previous.entries.keys().eq(locators.iter()) {
                return Err(ImportError::Conflict(
                    "sidecar object locators disagree with the exact source snapshot".into(),
                ));
            }
            previous.clone()
        } else {
            SourceSidecar {
                schema_id: "cell.gltf_sidecar".into(),
                schema_version: cell_3d::CURRENT_SCHEMA_VERSION,
                snapshot_digest: snapshot,
                project_namespace: options.namespace.clone(),
                entries: BTreeMap::new(),
            }
        };
        // Validate all retained identities before allocating any new identity.
        let mut unique = BTreeSet::new();
        for identity in sidecar.entries.values() {
            let SourceObjectIdentity::Sidecar { id } = identity else {
                return Err(ImportError::Unsupported(
                    "this profile requires explicit opaque sidecar identities".into(),
                ));
            };
            require(
                check_text(id, 96) && unique.insert(id.clone()),
                "duplicate or invalid sidecar identity",
            )?;
        }
        for locator in &locators {
            if !sidecar.entries.contains_key(locator) {
                let id = ids.next_raw().to_string();
                if !unique.insert(id.clone()) {
                    return Err(ImportError::Conflict(
                        "generated sidecar identity collides with an existing identity".into(),
                    ));
                }
                sidecar
                    .entries
                    .insert(locator.clone(), SourceObjectIdentity::Sidecar { id });
            }
        }
        if serde_json::to_vec(&sidecar)?.len() > cell_3d::provenance::MAX_PROVENANCE_BYTES {
            return Err(ImportError::Budget("identity sidecar bytes"));
        }
        Ok(Self { sidecar })
    }
    pub fn source(&self, locator: &str) -> ImportResult<cell_3d::provenance::SourceIdentity> {
        Ok(cell_3d::provenance::SourceIdentity {
            project_namespace: self.sidecar.project_namespace.clone(),
            object: self
                .sidecar
                .entries
                .get(locator)
                .cloned()
                .ok_or_else(|| invalid(format!("unknown source identity {locator}")))?,
        })
    }
    pub fn key(&self, locator: &str) -> ImportResult<String> {
        let source = self.source(locator)?;
        Ok(match source.object {
            SourceObjectIdentity::Sidecar { id } | SourceObjectIdentity::Persistent { id } => id,
        })
    }
    pub fn local(&self, locator: &str) -> ImportResult<LocalId> {
        Ok(LocalId::new(self.key(locator)?)?)
    }
}
