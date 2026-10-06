//! Read-only views of camera bindings in an exact imported source snapshot.
//! Scene selection, identity and TRS belong to the canonical importer. These
//! values are derived preview metadata, never independently authored cameras.
use crate::input::TraceResult;
use cell_3d::asset::{LocalId, ModelAsset};
use cell_3d_tools::ImportDraft;
use db::BlobId;
use math::core::Affine3d;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

const MAX_CAMERAS: usize = 64;
const MAX_SOURCE_OBJECTS: usize = 4096;
const MAX_JSON: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct SourceSceneChoice {
    pub index: u32,
    pub name: String,
}
/// UI aliases either a pending label message or the applied metadata owner.
/// Applied choices never deep-copy the metadata's label vector.
#[derive(Clone, Default)]
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum SceneChoices {
    #[default]
    Empty,
    Pending(Arc<Vec<SourceSceneChoice>>),
    Applied(Arc<SourceViewMetadata>),
}
#[cfg(not(target_arch = "wasm32"))]
impl std::ops::Deref for SceneChoices {
    type Target = [SourceSceneChoice];
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Empty => &[],
            Self::Pending(v) => v,
            Self::Applied(v) => &v.scenes,
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
impl SceneChoices {
    pub(crate) fn clear(&mut self) {
        *self = Self::Empty;
    }
}
#[derive(Clone, Debug)]
pub struct SourceViewMetadata {
    pub prepared_digest: BlobId,
    pub import_snapshot_digest: BlobId,
    pub selected_scene: u32,
    pub scenes: Vec<SourceSceneChoice>,
    pub cameras: Vec<SourceCamera>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum SourceProjection {
    Perspective {
        yfov_radians: f64,
        aspect_ratio: Option<f64>,
        znear: f64,
        zfar: Option<f64>,
    },
    Orthographic {
        xmag: f64,
        ymag: f64,
        znear: f64,
        zfar: f64,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SourceCameraPose {
    pub position: [f64; 3],
    pub forward: [f64; 3],
    pub up: [f64; 3],
}
#[derive(Clone, Debug)]
pub struct SourceCamera {
    /// Snapshot-qualified locator. Not a persistent Cell author identity.
    pub key: String,
    pub name: String,
    pub node: LocalId,
    pub source_node: u32,
    pub projection: SourceProjection,
    pub world: Affine3d,
    pub pose: Option<SourceCameraPose>,
    pub unavailable_reason: Option<String>,
}

/// Lists labels only, without selecting a scene. Useful even when the canonical
/// importer requires the user to disambiguate a GLB with no default scene.
pub fn scene_choices(
    bytes: &[u8],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Vec<SourceSceneChoice>> {
    check_cancel(cancelled)?;
    let raw = read_json(bytes)?;
    choices(&raw, cancelled)
}
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn scene_choices_with_budget(
    bytes: &[u8],
    budget: &crate::cpu_budget::CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<Arc<Vec<SourceSceneChoice>>> {
    use crate::cpu_resources::{ARC_HEADER, add, multiply};
    let mut phase = budget
        .reserve(choices_output_upper()?)
        .map_err(|e| e.to_string())?;
    let raw = crate::cpu_json::parse(json_bytes(bytes)?, budget, cancelled)?;
    let output = Arc::new(choices(&raw, cancelled)?);
    let mut retained = add(
        std::mem::size_of::<Vec<SourceSceneChoice>>() + ARC_HEADER,
        multiply(output.capacity(), std::mem::size_of::<SourceSceneChoice>())?,
    )?;
    for choice in output.iter() {
        retained = add(retained, choice.name.capacity())?;
    }
    phase
        .bind_arc(&output, retained)
        .map_err(|e| e.to_string())?;
    Ok(output)
}
#[cfg(not(target_arch = "wasm32"))]
fn choices_output_upper() -> TraceResult<usize> {
    use crate::cpu_resources::{ARC_HEADER, add, multiply};
    add(
        std::mem::size_of::<Vec<SourceSceneChoice>>() + ARC_HEADER,
        multiply(
            MAX_SOURCE_OBJECTS,
            std::mem::size_of::<SourceSceneChoice>() + 1024,
        )?,
    )
}
fn choices(raw: &Value, cancelled: &dyn Fn() -> bool) -> TraceResult<Vec<SourceSceneChoice>> {
    let scenes = raw["scenes"].as_array().ok_or("source scenes missing")?;
    if scenes.len() > MAX_SOURCE_OBJECTS {
        return Err("source scene count exceeds 4096".into());
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(scenes.len())
        .map_err(|_| "source scene labels allocation failed")?;
    for (index, scene) in scenes.iter().enumerate() {
        check_cancel(cancelled)?;
        result.push(SourceSceneChoice {
            index: index as u32,
            name: label(scene["name"].as_str(), &format!("Scene {}", index + 1))?,
        });
    }
    Ok(result)
}

pub(crate) fn from_import(
    bytes: &[u8],
    draft: &ImportDraft,
    model: &ModelAsset,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<SourceViewMetadata> {
    from_import_impl(bytes, draft, model, cancelled, None)
}
pub(crate) fn from_import_with_budget(
    bytes: &[u8],
    draft: &ImportDraft,
    model: &ModelAsset,
    cancelled: &dyn Fn() -> bool,
    budget: &crate::cpu_budget::CpuBudget,
) -> TraceResult<SourceViewMetadata> {
    from_import_impl(bytes, draft, model, cancelled, Some(budget))
}
fn from_import_impl(
    bytes: &[u8],
    draft: &ImportDraft,
    model: &ModelAsset,
    cancelled: &dyn Fn() -> bool,
    budget: Option<&crate::cpu_budget::CpuBudget>,
) -> TraceResult<SourceViewMetadata> {
    check_cancel(cancelled)?;
    // Keep the owned parse guard through choices, mappings and camera extraction.
    let owned = budget
        .map(|b| crate::cpu_json::parse(json_bytes(bytes)?, b, cancelled))
        .transpose()?;
    let plain = if owned.is_none() {
        Some(read_json(bytes)?)
    } else {
        None
    };
    let raw = owned.as_deref().or(plain.as_ref()).expect("one JSON owner");
    let scenes = choices(&raw, cancelled)?;
    if !scenes.iter().any(|s| s.index == draft.selected_scene) {
        return Err("imported source scene is missing".into());
    }
    let nodes = raw["nodes"].as_array().ok_or("source nodes missing")?;
    if nodes.len() > MAX_SOURCE_OBJECTS {
        return Err("source node count exceeds 4096".into());
    }
    let model_nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (&n.id, n)).collect();
    let mappings: BTreeMap<_, _> = draft
        .mappings
        .iter()
        .filter(|m| m.target.key == draft.prefab.model_key)
        .map(|m| (&m.source, &m.target))
        .collect();
    let digest = BlobId::for_bytes(bytes);
    let mut cameras = Vec::new();
    cameras
        .try_reserve_exact(MAX_CAMERAS)
        .map_err(|_| "source camera allocation failed")?;
    for (index, node) in nodes.iter().enumerate() {
        check_cancel(cancelled)?;
        let Some(camera_index) = node.get("camera") else {
            continue;
        };
        let identity = draft
            .sidecar
            .entries
            .get(&format!("node/{index}"))
            .ok_or("source node identity missing")?;
        let source = cell_3d::provenance::SourceIdentity {
            project_namespace: draft.sidecar.project_namespace.clone(),
            object: identity.clone(),
        };
        // Sidecar entries include unselected scenes. Only the selected Model's
        // actual source mapping is evidence that this camera instance is in it.
        let Some(target) = mappings.get(&source) else {
            continue;
        };
        let id = LocalId::new(
            target
                .local_id
                .as_ref()
                .ok_or("camera node mapping has no local identity")?
                .clone(),
        )
        .map_err(|e| e.to_string())?;
        let canonical = model_nodes
            .get(&id)
            .ok_or("mapped camera node not in canonical model")?;
        if cameras.len() >= MAX_CAMERAS {
            return Err("source camera instances exceed 64".into());
        }
        let camera_index = camera_index
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("invalid source camera index")?;
        let definition = raw["cameras"]
            .as_array()
            .and_then(|a| a.get(camera_index))
            .ok_or("source camera index out of bounds")?;
        let projection = read_projection(definition)?;
        cameras.push(SourceCamera {
            key: format!(
                "{}:scene/{}/node/{index}",
                digest.hex(),
                draft.selected_scene
            ),
            name: label(definition["name"].as_str(), &canonical.name)?,
            node: id,
            source_node: index as u32,
            projection,
            world: Affine3d::IDENTITY,
            pose: None,
            unavailable_reason: None,
        });
    }
    let targets: Vec<_> = cameras.iter().map(|camera| camera.node.clone()).collect();
    let worlds = canonical_worlds(model, &targets, cancelled)?;
    for camera in &mut cameras {
        check_cancel(cancelled)?;
        camera.world = worlds[&camera.node];
        match camera_pose(camera.world).and_then(|pose| {
            validate_projection(&camera.projection)?;
            Ok(pose)
        }) {
            Ok(pose) => camera.pose = Some(pose),
            Err(reason) => camera.unavailable_reason = Some(reason),
        }
    }
    Ok(SourceViewMetadata {
        prepared_digest: digest,
        import_snapshot_digest: draft.snapshot_digest,
        selected_scene: draft.selected_scene,
        scenes,
        cameras,
    })
}

/// Shared with the model-light adapter: one canonical TRS hierarchy policy.
pub(crate) fn canonical_worlds(
    model: &ModelAsset,
    targets: &[LocalId],
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<BTreeMap<LocalId, Affine3d>> {
    let limits = cell_3d::projection::ProjectionLimits::default();
    if model.nodes.len() > limits.max_model_nodes {
        return Err("canonical model node projection budget exceeded".into());
    }
    if targets.is_empty() {
        return Ok(BTreeMap::new());
    }
    let nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (n.id.clone(), n)).collect();
    let mut worlds: BTreeMap<LocalId, (Affine3d, usize)> = BTreeMap::new();
    for target in targets {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut cursor = Some(target.clone());
        while let Some(id) = cursor.as_ref() {
            check_cancel(cancelled)?;
            if worlds.contains_key(id) {
                break;
            }
            if !seen.insert(id.clone()) {
                return Err("canonical source hierarchy cycle".into());
            }
            let node = nodes.get(id).ok_or("canonical source parent missing")?;
            chain.push(*node);
            if chain.len() > limits.max_depth + 1 {
                return Err("canonical source hierarchy exceeds projection depth budget".into());
            }
            cursor = node.parent.clone();
        }
        let (mut parent, mut depth) = cursor
            .as_ref()
            .map(|id| (worlds[id].0, Some(worlds[id].1)))
            .unwrap_or((Affine3d::IDENTITY, None));
        for node in chain.into_iter().rev() {
            check_cancel(cancelled)?;
            let current_depth = depth.map_or(0, |n| n + 1);
            if current_depth > limits.max_depth {
                return Err("canonical source hierarchy exceeds projection depth budget".into());
            }
            depth = Some(current_depth);
            parent = parent
                * Affine3d::from_scale_rotation_translation(
                    node.transform.scale,
                    node.transform.rotation,
                    node.transform.translation,
                );
            if parent.columns().iter().flatten().any(|x| !x.is_finite()) {
                return Err("canonical source world transform overflow".into());
            }
            worlds.insert(node.id.clone(), (parent, current_depth));
        }
    }
    Ok(worlds
        .into_iter()
        .map(|(id, (world, _))| (id, world))
        .collect())
}
fn camera_pose(world: Affine3d) -> TraceResult<SourceCameraPose> {
    let c = world.columns();
    let unit = |v: [f64; 3]| -> TraceResult<[f64; 3]> {
        let length = v[0].hypot(v[1]).hypot(v[2]);
        if !length.is_finite() || length <= 1e-15 {
            return Err("camera has a degenerate world basis".into());
        }
        Ok(v.map(|x| x / length))
    };
    let [x, y, z] = [unit(c[0])?, unit(c[1])?, unit(c[2])?];
    let dot = |a: [f64; 3], b: [f64; 3]| a.into_iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    if dot(x, y).abs() > 1e-8 || dot(x, z).abs() > 1e-8 || dot(y, z).abs() > 1e-8 {
        return Err("camera world basis contains shear; exact activation is unsupported".into());
    }
    let cross = [
        x[1] * y[2] - x[2] * y[1],
        x[2] * y[0] - x[0] * y[2],
        x[0] * y[1] - x[1] * y[0],
    ];
    if dot(cross, z) <= 0. {
        return Err("camera world basis is reflected; exact activation is unsupported".into());
    }
    Ok(SourceCameraPose {
        position: c[3],
        forward: z.map(|v| -v),
        up: y,
    })
}
fn read_projection(camera: &Value) -> TraceResult<SourceProjection> {
    let number = |value: &Value, key: &str| {
        value[key]
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("camera {key} must be finite"))
    };
    let optional = |value: &Value, key: &str| {
        if value.get(key).is_some() {
            number(value, key).map(Some)
        } else {
            Ok(None)
        }
    };
    match camera["type"].as_str() {
        Some("perspective") => {
            let p = &camera["perspective"];
            Ok(SourceProjection::Perspective {
                yfov_radians: number(p, "yfov")?,
                aspect_ratio: optional(p, "aspectRatio")?,
                znear: number(p, "znear")?,
                zfar: optional(p, "zfar")?,
            })
        }
        Some("orthographic") => {
            let p = &camera["orthographic"];
            Ok(SourceProjection::Orthographic {
                xmag: number(p, "xmag")?,
                ymag: number(p, "ymag")?,
                znear: number(p, "znear")?,
                zfar: number(p, "zfar")?,
            })
        }
        _ => Err("unsupported camera projection type".into()),
    }
}
fn validate_projection(projection: &SourceProjection) -> TraceResult<()> {
    let valid = match *projection {
        SourceProjection::Perspective {
            yfov_radians,
            aspect_ratio,
            znear,
            zfar,
        } => {
            yfov_radians > 0.
                && yfov_radians < std::f64::consts::PI
                && aspect_ratio.is_none_or(|a| a > 0.)
                && znear > 0.
                && zfar.is_none_or(|f| f > znear)
        }
        SourceProjection::Orthographic {
            xmag,
            ymag,
            znear,
            zfar,
        } => xmag > 0. && ymag > 0. && znear >= 0. && zfar > znear,
    };
    if valid {
        Ok(())
    } else {
        Err("camera projection is invalid or uses unsupported mirrored magnification".into())
    }
}
fn label(raw: Option<&str>, fallback: &str) -> TraceResult<String> {
    let raw = raw.filter(|s| !s.trim().is_empty()).unwrap_or(fallback);
    let chars = || raw.chars().filter(|c| !c.is_control()).take(256);
    let mut label = String::new();
    label
        .try_reserve_exact(chars().map(char::len_utf8).sum())
        .map_err(|_| "source label allocation failed")?;
    label.extend(chars());
    Ok(label)
}
/// Output only; raw JSON, source mappings and world traversal are separate scratch.
pub(crate) fn metadata_output_upper() -> TraceResult<usize> {
    use crate::cpu_resources::{ARC_HEADER, add, multiply};
    add(
        std::mem::size_of::<SourceViewMetadata>() + ARC_HEADER,
        add(
            multiply(
                MAX_SOURCE_OBJECTS,
                std::mem::size_of::<SourceSceneChoice>() + 1024,
            )?,
            multiply(
                MAX_CAMERAS,
                std::mem::size_of::<SourceCamera>() + 1024 + 512 + 128 + 512,
            )?,
        )?,
    )
}
pub(crate) fn metadata_layout(m: &SourceViewMetadata) -> TraceResult<usize> {
    use crate::cpu_resources::{ARC_HEADER, add, multiply};
    let mut n = std::mem::size_of::<SourceViewMetadata>() + ARC_HEADER;
    n = add(
        n,
        multiply(
            m.scenes.capacity(),
            std::mem::size_of::<SourceSceneChoice>(),
        )?,
    )?;
    n = add(
        n,
        multiply(m.cameras.capacity(), std::mem::size_of::<SourceCamera>())?,
    )?;
    for scene in &m.scenes {
        n = add(n, scene.name.capacity())?;
    }
    for c in &m.cameras {
        n = add(
            add(add(n, c.key.capacity())?, c.name.capacity())?,
            c.node.heap_capacity_bytes(),
        )?;
        if let Some(reason) = &c.unavailable_reason {
            n = add(n, reason.capacity())?;
        }
    }
    Ok(n)
}
fn check_cancel(cancelled: &dyn Fn() -> bool) -> TraceResult<()> {
    if cancelled() {
        Err("source camera extraction cancelled".into())
    } else {
        Ok(())
    }
}
pub(crate) fn json_bytes(bytes: &[u8]) -> TraceResult<&[u8]> {
    if bytes.len() < 20 || bytes.len() > 64 * 1024 * 1024 || &bytes[..4] != b"glTF" {
        return Err("invalid bounded camera GLB".into());
    }
    let word = |i| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let length = word(12) as usize;
    if word(4) != 2
        || word(8) as usize != bytes.len()
        || word(16) != 0x4e4f534a
        || length > MAX_JSON
        || length > bytes.len() - 20
    {
        return Err("invalid or oversized camera JSON chunk".into());
    }
    Ok(&bytes[20..20 + length])
}
fn read_json(bytes: &[u8]) -> TraceResult<Value> {
    serde_json::from_slice(json_bytes(bytes)?).map_err(|e| e.to_string())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn scene_choice_messages_and_applied_metadata_aliases_keep_their_owner() {
        use crate::{cpu_budget::CpuBudget, cpu_resources::ARC_HEADER};
        let bytes = glb(&base());
        let upper = choices_output_upper().unwrap()
            + crate::cpu_json::peak_upper(json_bytes(&bytes).unwrap(), &|| false).unwrap();
        let budget = CpuBudget::new(upper);
        let choices = scene_choices_with_budget(&bytes, &budget, &|| false).unwrap();
        let charged = std::mem::size_of::<Vec<SourceSceneChoice>>()
            + ARC_HEADER
            + choices.capacity() * std::mem::size_of::<SourceSceneChoice>()
            + choices.iter().map(|c| c.name.capacity()).sum::<usize>();
        assert_eq!(budget.stats().unwrap().used, charged);
        let list = SceneChoices::Pending(choices.clone());
        let (send, recv) = std::sync::mpsc::channel();
        send.send(choices).unwrap();
        assert!(scene_choices_with_budget(&bytes, &budget, &|| false).is_err());
        assert_eq!(budget.stats().unwrap().used, charged);
        drop(list);
        assert_eq!(budget.stats().unwrap().used, charged);
        let received = recv.recv().unwrap();
        assert_eq!(received[0].name, "First");
        drop(received);
        assert_eq!(budget.stats().unwrap().used, 0);
        assert!(scene_choices_with_budget(&bytes, &budget, &|| true).is_err());
        assert_eq!(budget.stats().unwrap().used, 0);

        let source = preview(&base(), None).unwrap().source;
        let list = SceneChoices::Applied(source.clone());
        assert_eq!(list.as_ptr(), source.scenes.as_ptr());
        let alias = list.clone();
        drop((source, list));
        assert_eq!(alias[0].name, "First");
    }
    #[test]
    fn preview_entry_rejects_reserved_json_before_any_import_output() {
        let mut raw = base();
        raw["extras"] = serde_json::json!({"$serde_json::private::RawValue":"[{\"hidden\":0}]"});
        let budget = crate::cpu_budget::CpuBudget::new(64 * 1024 * 1024);
        let result = pollster::block_on(crate::adapters::import_preview_with_budget(
            &glb(&raw),
            None,
            &|| false,
            &budget,
        ));
        assert!(matches!(result, Err(e) if e.contains("reserved serde_json")));
        assert_eq!(budget.stats().unwrap().peak, 0);
        assert_eq!(budget.stats().unwrap().tracked_allocations, 0);
    }
    #[test]
    fn source_metadata_output_bound_covers_maximum_utf8_labels_and_camera_slots() {
        let text = format!("\t{}\n", "🛰".repeat(300));
        let clipped = label(Some(&text), "fallback").unwrap();
        assert_eq!(clipped.chars().count(), 256);
        assert_eq!(clipped.len(), 1024);
        assert_eq!(clipped.capacity(), 1024);
        let mut metadata = (*preview(&base(), None).unwrap().source).clone();
        let mut cameras = Vec::with_capacity(MAX_CAMERAS);
        for _ in 0..MAX_CAMERAS {
            let mut camera = metadata.cameras[0].clone();
            camera.name = clipped.clone();
            camera.unavailable_reason =
                Some("camera world basis contains shear; exact activation is unsupported".into());
            cameras.push(camera);
        }
        let raw = serde_json::json!({"scenes": (0..MAX_SOURCE_OBJECTS).map(|_| serde_json::json!({"name":text})).collect::<Vec<_>>()});
        metadata.scenes = choices(&raw, &|| false).unwrap();
        metadata.cameras = cameras;
        assert_eq!(metadata.scenes.capacity(), MAX_SOURCE_OBJECTS);
        assert!(metadata_layout(&metadata).unwrap() <= metadata_output_upper().unwrap());
    }
    use serde_json::json;
    fn base() -> Value {
        json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"name":"First","nodes":[0]}],
            "nodes":[{"mesh":0,"children":[1]},{"camera":0,"translation":[0,0,3]}],
            "cameras":[{"name":"Source camera","type":"perspective","perspective":{"yfov":0.7,"znear":0.01}}],
            "buffers":[{"byteLength":36}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,0,0],"max":[1,1,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}]})
    }
    fn glb(raw: &Value) -> Vec<u8> {
        let mut json = serde_json::to_vec(raw).unwrap();
        while json.len() % 4 != 0 {
            json.push(b' ');
        }
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"glTF");
        bytes.extend_from_slice(&2u32.to_le_bytes());
        bytes.extend_from_slice(&((12 + 8 + json.len() + 8 + 36) as u32).to_le_bytes());
        bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&0x4e4f534au32.to_le_bytes());
        bytes.extend(json);
        bytes.extend_from_slice(&36u32.to_le_bytes());
        bytes.extend_from_slice(&0x004e4942u32.to_le_bytes());
        for x in [-1f32, 0., 0., 1., 0., 0., 0., 1., 0.] {
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        bytes
    }
    fn preview(
        raw: &Value,
        selected: Option<u32>,
    ) -> TraceResult<crate::adapters::ImportedPreview> {
        pollster::block_on(crate::adapters::import_preview(
            &glb(raw),
            selected,
            &|| false,
        ))
    }
    fn close(a: [f64; 3], b: [f64; 3]) {
        for (a, b) in a.into_iter().zip(b) {
            assert!((a - b).abs() < 1e-8, "{a} vs {b}");
        }
    }
    #[test]
    fn source_camera_scene_selection_uses_imported_node_mappings() {
        let mut raw = base();
        raw["scenes"] = json!([{"name":"First","nodes":[0]},{"name":"Second","nodes":[2]}]);
        raw["nodes"] = json!([{"mesh":0,"children":[1]},{"camera":0,"translation":[1,0,3]},
            {"mesh":0,"children":[3]},{"camera":0,"translation":[8,0,3]}]);
        let first = preview(&raw, None).unwrap();
        let second = preview(&raw, Some(1)).unwrap();
        assert_eq!(first.source.selected_scene, 0);
        assert_eq!(second.source.selected_scene, 1);
        assert_eq!(first.source.cameras.len(), 1);
        assert_eq!(second.source.cameras.len(), 1);
        assert_eq!(first.source.cameras[0].source_node, 1);
        assert_eq!(second.source.cameras[0].source_node, 3);
        assert_ne!(first.source.cameras[0].key, second.source.cameras[0].key);
        assert_eq!(second.source.scenes[1].name, "Second");
        close(
            second.source.cameras[0].pose.unwrap().position,
            [8., 0., 3.],
        );
        raw.as_object_mut().unwrap().remove("scene");
        assert!(preview(&raw, None).unwrap_err().contains("unambiguous"));
        assert_eq!(scene_choices(&glb(&raw), &|| false).unwrap().len(), 2);
        assert!(preview(&raw, Some(1)).is_ok());
        // More than 64 camera bindings outside the selected scene must not
        // consume the selected camera budget, even though sidecar retains them.
        raw["scenes"][1]["nodes"] = serde_json::json!((2..68).collect::<Vec<_>>());
        raw["nodes"].as_array_mut().unwrap().truncate(2);
        for _ in 2..68 {
            raw["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"camera":0}));
        }
        assert_eq!(preview(&raw, Some(0)).unwrap().source.cameras.len(), 1);
    }
    #[test]
    fn source_camera_retains_f64_ancestors_and_ignores_basis_scale() {
        let mut raw = base();
        let h = std::f64::consts::FRAC_1_SQRT_2;
        raw["nodes"] = json!([
            {"mesh":0,"translation":[16777217.125,0,0],"rotation":[0,h,0,h],"scale":[2,2,2],"children":[1]},
            {"translation":[0,1,0],"children":[2]},
            {"camera":0,"translation":[0,0,3]}
        ]);
        let loaded = preview(&raw, None).unwrap();
        let pose = loaded.source.cameras[0].pose.unwrap();
        close(pose.position, [16777223.125, 2., 0.]);
        close(pose.forward, [-1., 0., 0.]);
        close(pose.up, [0., 1., 0.]);
    }
    #[test]
    fn source_camera_matrix_and_trs_match_canonical_import() {
        let mut trs = base();
        trs["nodes"][1]["translation"] = json!([4, 2, 3]);
        let mut matrix = trs.clone();
        matrix["nodes"][1]
            .as_object_mut()
            .unwrap()
            .remove("translation");
        matrix["nodes"][1]["matrix"] = json!([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 4, 2, 3, 1]);
        assert_eq!(
            preview(&trs, None).unwrap().source.cameras[0].pose,
            preview(&matrix, None).unwrap().source.cameras[0].pose
        );
    }
    #[test]
    fn source_camera_instances_keep_complete_projections() {
        let mut raw = base();
        raw["nodes"][0]["children"] = json!([1, 2, 3]);
        raw["nodes"].as_array_mut().unwrap().extend([
            json!({"camera":0,"translation":[3,0,0]}),
            json!({"camera":1}),
        ]);
        raw["cameras"][0]["perspective"]["aspectRatio"] = json!(1.7);
        raw["cameras"].as_array_mut().unwrap().push(
            json!({"type":"orthographic","orthographic":{"xmag":4,"ymag":2,"znear":0,"zfar":120}}),
        );
        let loaded = preview(&raw, None).unwrap();
        assert_eq!(loaded.source.cameras.len(), 3);
        assert_ne!(loaded.source.cameras[0].key, loaded.source.cameras[1].key);
        assert_eq!(
            loaded.source.cameras[0].projection,
            SourceProjection::Perspective {
                yfov_radians: 0.7,
                aspect_ratio: Some(1.7),
                znear: 0.01,
                zfar: None
            }
        );
        assert_eq!(
            loaded.source.cameras[2].projection,
            SourceProjection::Orthographic {
                xmag: 4.,
                ymag: 2.,
                znear: 0.,
                zfar: 120.
            }
        );
    }
    #[test]
    fn source_camera_shear_reflection_and_degenerate_pose_are_unavailable() {
        let mut raw = base();
        let half = (std::f64::consts::PI / 8.).sin();
        let cos = (std::f64::consts::PI / 8.).cos();
        raw["nodes"][0]["scale"] = json!([2, 1, 1]);
        raw["nodes"][1]["rotation"] = json!([0, 0, half, cos]);
        let loaded = preview(&raw, None).unwrap();
        assert!(loaded.source.cameras[0].pose.is_none());
        assert!(
            loaded.source.cameras[0]
                .unavailable_reason
                .as_deref()
                .unwrap()
                .contains("shear")
        );
        for (scale, expected) in [([-1., 1., 1.], "reflected"), ([0., 1., 1.], "degenerate")] {
            let world = Affine3d::from_scale_rotation_translation(scale, [0., 0., 0., 1.], [0.; 3]);
            assert!(camera_pose(world).unwrap_err().contains(expected));
        }
    }
    #[test]
    fn source_camera_budget_cancel_and_snapshot_identity() {
        let mut raw = base();
        raw["nodes"] = json!([{"mesh":0,"children":(1..=65).collect::<Vec<_>>()}]);
        for _ in 0..65 {
            raw["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!({"camera":0}));
        }
        assert!(preview(&raw, None).unwrap_err().contains("exceed 64"));
        assert!(
            pollster::block_on(crate::adapters::import_preview(
                &glb(&base()),
                None,
                &|| true
            ))
            .is_err()
        );
        let a = preview(&base(), None).unwrap();
        let mut changed = base();
        changed["cameras"][0]["perspective"]["yfov"] = json!(0.8);
        let b = preview(&changed, None).unwrap();
        assert_ne!(a.source.cameras[0].key, b.source.cameras[0].key);
    }
    #[test]
    fn source_camera_rejects_bad_projection_and_oversized_json() {
        let invalid = SourceProjection::Perspective {
            yfov_radians: 0.7,
            aspect_ratio: Some(0.),
            znear: 1.,
            zfar: Some(0.5),
        };
        assert!(validate_projection(&invalid).is_err());
        for projection in [
            SourceProjection::Orthographic {
                xmag: -1.,
                ymag: 2.,
                znear: 0.,
                zfar: 10.,
            },
            SourceProjection::Orthographic {
                xmag: 1.,
                ymag: 2.,
                znear: -1.,
                zfar: 10.,
            },
            SourceProjection::Orthographic {
                xmag: 1.,
                ymag: 2.,
                znear: 10.,
                zfar: 10.,
            },
        ] {
            assert!(validate_projection(&projection).is_err());
        }
        assert!(
            validate_projection(&SourceProjection::Orthographic {
                xmag: 1.,
                ymag: 2.,
                znear: 0.,
                zfar: 10.
            })
            .is_ok()
        );
        let mut bytes = glb(&base());
        bytes[12..16].copy_from_slice(&((MAX_JSON + 4) as u32).to_le_bytes());
        assert!(scene_choices(&bytes, &|| false).is_err());
    }
}
