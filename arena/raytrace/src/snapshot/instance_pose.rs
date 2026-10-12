//! Strict sparse absolute-instance pose descriptions for Native replay artifacts.
//! Source ordinals refer to the frozen TraceScene vector, never prepared TLAS order.
//! This module does not fit a camera, rebase a scene or write author resources.
use super::{
    MAX_SNAPSHOT_BYTES, METADATA_PHASE, UniqueValue, object, read_bounded, text, unsigned,
};
use crate::{
    cpu_budget::{CpuBudget, CpuOwned},
    input::{Matrix4, TraceInstance, TraceScene},
    loader::LoadedScene,
    prepare::{InstanceRefitCandidate, PreparedScene},
};
use serde_json::{Value, json};
use std::{mem::size_of, ops::Deref, path::Path, sync::Arc};

pub const PROFILE: &str = "source-order-absolute-f64-v1";
pub const MAX_OVERRIDES: usize = 256;
const MAX_SOURCE_INSTANCES: usize = 65_536;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoseOverride {
    pub source_ordinal: u32,
    /// Four columns of four rows; every f64 bit, including signed zero, is retained.
    pub world_f64_bits: [[u64; 4]; 4],
}
impl PoseOverride {
    pub fn new(source_ordinal: u32, world: Matrix4) -> Result<Self, String> {
        validate_ordinal(source_ordinal)?;
        validate_world(world)?;
        Ok(Self {
            source_ordinal,
            world_f64_bits: world.map(|column| column.map(f64::to_bits)),
        })
    }
    pub fn world(&self) -> Matrix4 {
        self.world_f64_bits.map(|column| column.map(f64::from_bits))
    }
    fn validate(&self) -> Result<(), String> {
        validate_ordinal(self.source_ordinal)?;
        validate_world(self.world())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoseDescription {
    pub overrides: Vec<PoseOverride>,
}

/// Sealed preparation proof: this candidate was computed from this exact typed
/// description and base. Only prepare_bound can construct the pair. The pair
/// must remain a CpuOwned value, not a budget-registered Arc containing a budget.
#[derive(Debug)]
pub struct PreparedInstancePose {
    description: PoseDescription,
    candidate: Arc<InstanceRefitCandidate>,
}
impl PreparedInstancePose {
    pub fn description(&self) -> &PoseDescription {
        &self.description
    }
    pub fn candidate(&self) -> &Arc<InstanceRefitCandidate> {
        &self.candidate
    }
}

/// Shared owner keeps both the payload lease and its Arc/wrapper charge. The
/// inner Arc is private so cloning it cannot detach the header's admission.
#[derive(Clone)]
pub struct SharedPreparedInstancePose {
    inner: Arc<CpuOwned<PreparedInstancePose>>,
    _header: crate::cpu_budget::CpuLease,
}
impl Deref for SharedPreparedInstancePose {
    type Target = PreparedInstancePose;
    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}
impl SharedPreparedInstancePose {
    pub fn new(value: CpuOwned<PreparedInstancePose>, budget: &CpuBudget) -> Result<Self, String> {
        if !value.belongs_to(budget) {
            return Err("Shared pose belongs to another CPU ledger".into());
        }
        let bytes = 2 * size_of::<usize>() + size_of::<CpuOwned<PreparedInstancePose>>()
            - size_of::<PreparedInstancePose>();
        let mut reservation = budget.reserve(bytes).map_err(|e| e.to_string())?;
        let inner = Arc::new(value);
        let header = reservation.retain(bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            inner,
            _header: header,
        })
    }
}

fn check(cancelled: &dyn Fn() -> bool) -> Result<(), String> {
    if cancelled() {
        Err("instance pose cancelled".into())
    } else {
        Ok(())
    }
}
fn validate_ordinal(ordinal: u32) -> Result<(), String> {
    if ordinal as usize >= MAX_SOURCE_INSTANCES {
        Err("instance pose source ordinal must be below 65536".into())
    } else {
        Ok(())
    }
}
fn validate_world(world: Matrix4) -> Result<(), String> {
    if world.iter().flatten().any(|value| !value.is_finite())
        || world[0][3] != 0.
        || world[1][3] != 0.
        || world[2][3] != 0.
        || world[3][3] != 1.
    {
        Err("instance pose requires a finite affine absolute f64 matrix".into())
    } else {
        Ok(())
    }
}
/// Borrowed source-order matrix views; neither representation owns geometry.
#[derive(Clone, Copy)]
pub(super) enum OriginalWorlds<'a> {
    Instances(&'a [TraceInstance]),
    Frozen(&'a [Matrix4]),
}
impl OriginalWorlds<'_> {
    pub(super) fn len(self) -> usize {
        match self {
            Self::Instances(v) => v.len(),
            Self::Frozen(v) => v.len(),
        }
    }
    fn at(self, index: usize) -> Matrix4 {
        match self {
            Self::Instances(v) => v[index].world,
            Self::Frozen(v) => v[index],
        }
    }
    pub(super) fn validate(
        self,
        base: &PreparedScene,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        validate_world_count(self.len(), base)?;
        for index in 0..self.len() {
            check(cancelled)?;
            validate_world(self.at(index))?;
        }
        Ok(())
    }
    /// Caller has admitted this exact allocation and validated all original matrices.
    pub(super) fn copy(self, cancelled: &dyn Fn() -> bool) -> Result<Vec<Matrix4>, String> {
        check(cancelled)?;
        let mut values = crate::cpu_scene::reserve(self.len())?;
        for index in 0..self.len() {
            check(cancelled)?;
            values.push(self.at(index));
        }
        Ok(values)
    }
}
fn validate_world_count(count: usize, base: &PreparedScene) -> Result<(), String> {
    if count == 0 || count > MAX_SOURCE_INSTANCES || count != base.instance_count() {
        Err("instance pose requires the complete frozen source instance sequence".into())
    } else {
        Ok(())
    }
}
pub(super) fn validate_source_membership(
    source: &TraceScene,
    base: &PreparedScene,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    check(cancelled)?;
    validate_world_count(source.instances.len(), base)?;
    for instance in &source.instances {
        check(cancelled)?;
        if instance.mesh >= source.meshes.len() || instance.material >= source.materials.len() {
            return Err(
                "instance pose source instance references a missing mesh or material".into(),
            );
        }
    }
    Ok(())
}

fn matrix_bits(value: &Value) -> Result<[[u64; 4]; 4], String> {
    let columns = value
        .as_array()
        .filter(|values| values.len() == 4)
        .ok_or("instance pose world_f64_bits requires four columns")?;
    let mut result = [[0u64; 4]; 4];
    for (column, values) in columns.iter().enumerate() {
        let values = values
            .as_array()
            .filter(|values| values.len() == 4)
            .ok_or("instance pose matrix column requires four bit strings")?;
        for (row, value) in values.iter().enumerate() {
            let value = text(value, 16)?;
            if value.len() != 16
                || !value
                    .bytes()
                    .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
            {
                return Err(
                    "instance pose f64 bits require exactly 16 lowercase hex digits".into(),
                );
            }
            result[column][row] = u64::from_str_radix(value, 16)
                .map_err(|_| "invalid instance pose f64 bit string")?;
        }
    }
    Ok(result)
}
fn decode_with(value: &Value, cancelled: &dyn Fn() -> bool) -> Result<PoseDescription, String> {
    check(cancelled)?;
    let map = object(value, &["profile", "overrides"])?;
    if text(&map["profile"], 128)? != PROFILE {
        return Err("unsupported instance pose profile".into());
    }
    let rows = map["overrides"]
        .as_array()
        .ok_or("instance pose overrides must be an array")?;
    if rows.is_empty() || rows.len() > MAX_OVERRIDES {
        return Err("instance pose requires 1 to 256 overrides".into());
    }
    // Cardinality is checked before any typed override allocation. Caller owns
    // admission for this bounded typed metadata; read_description does it below.
    let mut overrides = crate::cpu_scene::reserve(rows.len())?;
    let mut previous = None;
    for row in rows {
        check(cancelled)?;
        let row = object(row, &["source_ordinal", "world_f64_bits"])?;
        let source_ordinal = unsigned(&row["source_ordinal"])?;
        validate_ordinal(source_ordinal)?;
        if previous.is_some_and(|before| before >= source_ordinal) {
            return Err(
                "instance pose source ordinals must be strictly increasing and unique".into(),
            );
        }
        let item = PoseOverride {
            source_ordinal,
            world_f64_bits: matrix_bits(&row["world_f64_bits"])?,
        };
        item.validate()?;
        previous = Some(source_ordinal);
        overrides.push(item);
    }
    check(cancelled)?;
    Ok(PoseDescription { overrides })
}

/// Decode a Value already owned/admitted by the caller's metadata phase.
/// Raw-file callers use read_description so duplicate object keys are rejected.
pub fn decode_description(value: &Value) -> Result<PoseDescription, String> {
    decode_with(value, &|| false)
}

impl PoseDescription {
    /// Pure typed validation: no JSON tree or scratch allocation on success.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_with(&|| false)
    }
    fn validate_with(&self, cancelled: &dyn Fn() -> bool) -> Result<(), String> {
        check(cancelled)?;
        if self.overrides.is_empty() || self.overrides.len() > MAX_OVERRIDES {
            return Err("instance pose requires 1 to 256 overrides".into());
        }
        let mut previous = None;
        for item in &self.overrides {
            check(cancelled)?;
            item.validate()?;
            if previous.is_some_and(|before| before >= item.source_ordinal) {
                return Err(
                    "instance pose source ordinals must be strictly increasing and unique".into(),
                );
            }
            previous = Some(item.source_ordinal);
        }
        Ok(())
    }
    /// Caller reserves the existing 2MiB metadata phase before building this tree.
    pub fn to_value(&self) -> Result<Value, String> {
        self.validate()?;
        let overrides = self
            .overrides
            .iter()
            .map(|item| {
                let bits = item
                    .world_f64_bits
                    .map(|column| column.map(|bits| format!("{bits:016x}")));
                json!({"source_ordinal":item.source_ordinal,"world_f64_bits":bits})
            })
            .collect::<Vec<_>>();
        Ok(json!({"profile":PROFILE,"overrides":overrides}))
    }
    /// Vec payload plus this description's header; allocator/owner wrappers are separate.
    pub fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.overrides.capacity() * size_of::<PoseOverride>()
    }
    pub fn prepare(
        &self,
        loaded: &LoadedScene,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<InstanceRefitCandidate>, String> {
        self.validate_with(cancelled)?;
        validate_source_membership(&loaded.scene, &loaded.prepared, cancelled)?;
        self.prepare_candidate_from_worlds(
            &loaded.prepared,
            OriginalWorlds::Instances(&loaded.scene.instances),
            budget,
            cancelled,
        )
    }
    fn prepare_candidate_from_worlds(
        &self,
        base: &Arc<PreparedScene>,
        original: OriginalWorlds<'_>,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Arc<InstanceRefitCandidate>, String> {
        self.validate_with(cancelled)?;
        original.validate(base, cancelled)?;
        for item in &self.overrides {
            check(cancelled)?;
            if item.source_ordinal as usize >= original.len() {
                return Err("instance pose ordinal is outside the loaded source scene".into());
            }
        }
        let bytes = original
            .len()
            .checked_mul(size_of::<Matrix4>())
            .and_then(|bytes| bytes.checked_add(size_of::<Vec<Matrix4>>()))
            .ok_or("instance pose worlds layout overflow")?;
        let mut phase = budget.reserve(bytes).map_err(|error| error.to_string())?;
        let values = original.copy(cancelled)?;
        let mut worlds = phase
            .own(values, bytes)
            .map_err(|error| error.to_string())?;
        drop(phase);
        for item in &self.overrides {
            check(cancelled)?;
            worlds[item.source_ordinal as usize] = item.world();
        }
        check(cancelled)?;
        let candidate = crate::cpu_prepare::prepare_instance_refit_with_budget(
            base, &worlds, budget, cancelled,
        )?;
        check(cancelled)?;
        Ok(candidate)
    }
    pub fn prepare_bound(
        &self,
        loaded: &LoadedScene,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<PreparedInstancePose>, String> {
        self.validate_with(cancelled)?;
        validate_source_membership(&loaded.scene, &loaded.prepared, cancelled)?;
        self.prepare_from_worlds(
            &loaded.prepared,
            OriginalWorlds::Instances(&loaded.scene.instances),
            budget,
            cancelled,
        )
    }
    /// Sole sealed-description preparation path for LoadedScene and shared source.
    pub(super) fn prepare_from_worlds(
        &self,
        base: &Arc<PreparedScene>,
        original: OriginalWorlds<'_>,
        budget: &CpuBudget,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<CpuOwned<PreparedInstancePose>, String> {
        self.validate_with(cancelled)?;
        let bytes = size_of::<PreparedInstancePose>()
            .checked_add(
                self.overrides
                    .capacity()
                    .checked_mul(size_of::<PoseOverride>())
                    .ok_or("instance pose description layout overflow")?,
            )
            .ok_or("instance pose description layout overflow")?;
        let mut phase = budget.reserve(bytes).map_err(|error| error.to_string())?;
        let description = self.clone();
        check(cancelled)?;
        let candidate =
            description.prepare_candidate_from_worlds(base, original, budget, cancelled)?;
        check(cancelled)?;
        let retained = size_of::<PreparedInstancePose>()
            + description.overrides.capacity() * size_of::<PoseOverride>();
        phase
            .own(
                PreparedInstancePose {
                    description,
                    candidate,
                },
                retained,
            )
            .map_err(|error| error.to_string())
    }
}

/// Read the standalone description schema, with no effective SHA field. Duplicate
/// keys, parse trees, byte reads and typed metadata retain their existing budgets.
pub fn read_description(
    path: &Path,
    budget: &CpuBudget,
    cancelled: &dyn Fn() -> bool,
) -> Result<CpuOwned<PoseDescription>, String> {
    check(cancelled)?;
    let mut bytes_phase = budget
        .reserve(MAX_SNAPSHOT_BYTES + size_of::<Vec<u8>>())
        .map_err(|error| error.to_string())?;
    let bytes = read_bounded(path, MAX_SNAPSHOT_BYTES as u64, cancelled)?;
    let retained = size_of::<Vec<u8>>() + bytes.capacity();
    let bytes = bytes_phase
        .own(bytes, retained)
        .map_err(|error| error.to_string())?;
    drop(bytes_phase);
    let raw = crate::cpu_json::parse_with(&bytes, budget, cancelled, |bytes| {
        serde_json::from_slice::<UniqueValue>(bytes)
            .map(|value| value.0)
            .map_err(|_| "invalid instance pose JSON or duplicate object key".into())
    })?;
    let mut phase = budget
        .reserve(METADATA_PHASE)
        .map_err(|error| error.to_string())?;
    let description = decode_with(&raw, cancelled)?;
    check(cancelled)?;
    let retained = description.retained_bytes();
    phase
        .own(description, retained)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{IDENTITY, TraceInstance, TraceMaterial, TraceMesh, TraceScene};
    use cell_3d::asset::DecodedPrimitive;
    use std::{cell::Cell, fs::OpenOptions, io::Write, path::PathBuf};

    fn fixture(budget: &CpuBudget, large_origin: bool) -> LoadedScene {
        let scene = TraceScene {
            name: "pose source order".into(),
            meshes: vec![TraceMesh {
                name: "shared triangle".into(),
                geometry: DecodedPrimitive {
                    positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                    indices: vec![0, 1, 2],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            instances: (0..8)
                .map(|ordinal| {
                    let mut world = IDENTITY;
                    world[3][0] =
                        ((ordinal * 5) % 8) as f64 * 2. + if large_origin { 1e9 } else { 0. };
                    world[3][1] = if large_origin { -2e9 } else { 0. };
                    TraceInstance {
                        mesh: 0,
                        material: 0,
                        world,
                    }
                })
                .collect(),
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        };
        let base_bytes =
            crate::cpu_scene::retained_scene_bytes(&scene).unwrap() + 2 * size_of::<usize>();
        let mut base_phase = budget.reserve(base_bytes).unwrap();
        let base = Arc::new(scene);
        base_phase.bind_arc(&base, base_bytes).unwrap();
        drop(base_phase);
        let estimate = crate::cpu_scene::estimate_scene_copy(&base, true, &|| false).unwrap();
        let mut phase = budget.reserve(estimate).unwrap();
        let copy = crate::cpu_scene::copy_scene(&base, true, &|| false).unwrap();
        let retained = crate::cpu_scene::retained_scene_bytes(&copy).unwrap();
        let scene = phase.own(copy, retained).unwrap();
        drop(phase);
        let prepared = crate::cpu_prepare::prepare_with_budget(&scene, budget, &|| false).unwrap();
        LoadedScene {
            base,
            scene,
            prepared,
            model_path: None,
            environment_path: None,
            environment_receipt: None,
            keep_camera: false,
            source_views: None,
            frozen_model: None,
            canonical: None,
            raster: Err("CPU-only pose fixture".into()),
        }
    }
    fn description(loaded: &LoadedScene) -> PoseDescription {
        let mut a = loaded.scene.instances[1].world;
        a[3][0] += 0.125;
        a[0][1] = -0.;
        let mut b = loaded.scene.instances[6].world;
        b[0][0] = -1.;
        b[1][1] = 0.75;
        PoseDescription {
            overrides: vec![
                PoseOverride::new(1, a).unwrap(),
                PoseOverride::new(6, b).unwrap(),
            ],
        }
    }
    fn single() -> PoseDescription {
        PoseDescription {
            overrides: vec![PoseOverride::new(0, IDENTITY).unwrap()],
        }
    }
    fn file(bytes: &[u8]) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "instance-pose-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        output.write_all(bytes).unwrap();
        path
    }
    fn used(budget: &CpuBudget) -> usize {
        budget.stats().unwrap().used
    }
    fn unchanged(loaded: &LoadedScene, digest: [u8; 32], before: &[[[f64; 4]; 4]]) {
        assert_eq!(loaded.prepared.render_input_digest(), digest);
        assert_eq!(
            loaded
                .scene
                .instances
                .iter()
                .map(|v| v.world.map(|c| c.map(f64::to_bits)))
                .collect::<Vec<_>>(),
            before
                .iter()
                .map(|v| v.map(|c| c.map(f64::to_bits)))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn pose_round_trip_is_bit_exact_including_signed_zero_and_large_absolute_values() {
        assert_eq!(size_of::<PoseOverride>(), 136);
        let mut world = IDENTITY;
        world[0][1] = -0.;
        world[1][3] = -0.;
        world[3][0] = 1e12 + 0.125;
        world[3][1] = -2e12;
        let description = PoseDescription {
            overrides: vec![PoseOverride::new(65_535, world).unwrap()],
        };
        description.validate().unwrap();
        let value = description.to_value().unwrap();
        let bits = value["overrides"][0]["world_f64_bits"].as_array().unwrap();
        assert_eq!(bits.len(), 4);
        for column in bits {
            for word in column.as_array().unwrap() {
                let s = word.as_str().unwrap();
                assert_eq!(s.len(), 16);
                assert!(
                    s.bytes()
                        .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
                );
            }
        }
        assert_eq!(
            value["overrides"][0]["world_f64_bits"][0][1],
            "8000000000000000"
        );
        let decoded = decode_description(&value).unwrap();
        assert_eq!(decoded, description);
        assert_eq!(
            decoded.overrides[0].world().map(|c| c.map(f64::to_bits)),
            world.map(|c| c.map(f64::to_bits))
        );
        assert_eq!(
            decoded.retained_bytes(),
            size_of::<PoseDescription>() + decoded.overrides.capacity() * 136
        );
        assert!(PoseOverride::new(65_536, IDENTITY).is_err());
    }

    #[test]
    fn strict_pose_schema_rejects_unknown_unsorted_excess_and_malformed_matrix_words() {
        let good = single().to_value().unwrap();
        let mut bad = vec![];
        let mut value = good.clone();
        value["effective_sha256"] = json!("0".repeat(64));
        bad.push(value);
        let mut value = good.clone();
        value.as_object_mut().unwrap().remove("profile");
        bad.push(value);
        let mut value = good.clone();
        value["profile"] = json!("source-order-absolute-f64-v0");
        bad.push(value);
        let mut value = good.clone();
        value["overrides"] = json!([]);
        bad.push(value);
        let mut value = good.clone();
        value["overrides"] = Value::Array(vec![good["overrides"][0].clone(); MAX_OVERRIDES + 1]);
        bad.push(value);
        let mut value = good.clone();
        value["overrides"][0]["extra"] = json!(true);
        bad.push(value);
        for ordinal in [
            json!(-1),
            json!(65536),
            json!(u64::MAX),
            json!(1.0),
            json!(0.5),
            json!("0"),
        ] {
            let mut value = good.clone();
            value["overrides"][0]["source_ordinal"] = ordinal;
            bad.push(value);
        }
        for values in [[0, 0], [2, 1]] {
            let mut value = good.clone();
            let mut rows = vec![good["overrides"][0].clone(); 2];
            for (row, ordinal) in rows.iter_mut().zip(values) {
                row["source_ordinal"] = json!(ordinal);
            }
            value["overrides"] = Value::Array(rows);
            bad.push(value);
        }
        for word in [
            "3FF0000000000000",
            "000000000000000",
            "00000000000000000",
            "000000000000000g",
            "0x00000000000000",
            "7ff0000000000000",
            "7ff8000000000001",
        ] {
            let mut value = good.clone();
            value["overrides"][0]["world_f64_bits"][0][0] = json!(word);
            bad.push(value);
        }
        let mut value = good.clone();
        value["overrides"][0]["world_f64_bits"][0][0] = json!(1);
        bad.push(value);
        let mut value = good.clone();
        value["overrides"][0]["world_f64_bits"][0] = json!(vec!["0000000000000000"; 3]);
        bad.push(value);
        let mut value = good.clone();
        value["overrides"][0]["world_f64_bits"] = json!(vec!["0000000000000000"; 16]);
        bad.push(value);
        for (column, row, word) in [(0, 3, "3ff0000000000000"), (3, 3, "0000000000000000")] {
            let mut value = good.clone();
            value["overrides"][0]["world_f64_bits"][column][row] = json!(word);
            bad.push(value);
        }
        for (index, value) in bad.iter().enumerate() {
            assert!(
                decode_description(value).is_err(),
                "malformed case {index} accepted"
            );
        }
        let typed = PoseDescription {
            overrides: vec![
                PoseOverride::new(2, IDENTITY).unwrap(),
                PoseOverride::new(1, IDENTITY).unwrap(),
            ],
        };
        assert!(typed.validate().is_err());
        assert!(typed.to_value().is_err());
        let mut typed = single();
        typed.overrides[0].world_f64_bits[0][0] = f64::NAN.to_bits();
        assert!(typed.validate().is_err());
        assert!(typed.to_value().is_err());
        let maximum = PoseDescription {
            overrides: (0..MAX_OVERRIDES)
                .map(|ordinal| PoseOverride::new(ordinal as u32, IDENTITY).unwrap())
                .collect(),
        };
        assert_eq!(
            decode_description(&maximum.to_value().unwrap()).unwrap(),
            maximum
        );
    }

    #[test]
    fn file_reader_rejects_duplicate_keys_and_preserves_existing_byte_and_parse_limits() {
        let text = serde_json::to_string(&single().to_value().unwrap()).unwrap();
        let duplicate_top = text.replacen(
            "\"profile\":",
            &format!("\"profile\":\"{PROFILE}\",\"profile\":"),
            1,
        );
        let duplicate_row = text.replacen(
            "\"source_ordinal\":0",
            "\"source_ordinal\":0,\"source_ordinal\":0",
            1,
        );
        let budget = CpuBudget::new(32 * 1024 * 1024);
        for bytes in [
            duplicate_top.as_bytes(),
            duplicate_row.as_bytes(),
            b"{",
            b"",
            br#"{"$serde_json::private::RawValue":"{}"}"#,
        ] {
            let path = file(bytes);
            assert!(read_description(&path, &budget, &|| false).is_err());
            assert_eq!(used(&budget), 0);
        }
        let oversized = file(&vec![b' '; MAX_SNAPSHOT_BYTES + 1]);
        assert!(read_description(&oversized, &budget, &|| false).is_err());
        assert_eq!(used(&budget), 0);
        let path = file(text.as_bytes());
        let valid = read_description(&path, &budget, &|| false).unwrap();
        assert_eq!(*valid, single());
        assert_eq!(used(&budget), valid.retained_bytes());
        drop(valid);
        assert_eq!(used(&budget), 0);
        assert_eq!(MAX_SNAPSHOT_BYTES, 256 * 1024);
        assert_eq!(METADATA_PHASE, 2 * 1024 * 1024);
    }

    #[test]
    fn sparse_prepare_and_sealed_pair_match_full_source_worlds_and_keep_large_origin() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = fixture(&budget, true);
        let description = description(&loaded);
        let digest = loaded.prepared.render_input_digest();
        let origin = loaded.prepared.origin();
        let camera = loaded.prepared.default_camera();
        let before = loaded
            .scene
            .instances
            .iter()
            .map(|v| v.world)
            .collect::<Vec<_>>();
        let mut worlds = before.clone();
        for item in &description.overrides {
            worlds[item.source_ordinal as usize] = item.world();
        }
        let expected = crate::prepare::PreparedScene::prepare_instance_refit(
            &loaded.prepared,
            &worlds,
            loaded
                .prepared
                .estimate_instance_refit_candidate()
                .unwrap()
                .managed_peak_bytes,
            &|| false,
        )
        .unwrap();
        let baseline = used(&budget);
        let bound = description
            .prepare_bound(&loaded, &budget, &|| false)
            .unwrap();
        assert_eq!(bound.description(), &description);
        assert!(Arc::ptr_eq(
            bound.candidate().base_scene(),
            &loaded.prepared
        ));
        assert_eq!(
            bound.candidate().render_input_digest(),
            expected.render_input_digest()
        );
        assert_eq!(bound.candidate().base_scene().origin(), origin);
        assert_eq!(bound.candidate().base_scene().default_camera(), camera);
        assert_eq!(
            bound.description().overrides[0].world_f64_bits[0][1],
            (-0f64).to_bits()
        );
        unchanged(&loaded, digest, &before);
        drop(bound);
        assert_eq!(used(&budget), baseline);
        drop(expected);
        drop(loaded);
        assert_eq!(used(&budget), 0);
    }

    #[test]
    fn source_membership_indices_singular_pose_and_foreign_ledger_fail_without_retention() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let mut loaded = fixture(&budget, false);
        let description = description(&loaded);
        let baseline = used(&budget);
        let outside = PoseDescription {
            overrides: vec![PoseOverride::new(255, IDENTITY).unwrap()],
        };
        assert!(outside.prepare(&loaded, &budget, &|| false).is_err());
        assert_eq!(used(&budget), baseline);
        let mut singular = IDENTITY;
        singular[0][0] = 0.;
        let singular = PoseDescription {
            overrides: vec![PoseOverride::new(0, singular).unwrap()],
        };
        singular.validate().unwrap(); // Affine syntax is valid; Core rejects its inverse.
        assert!(singular.prepare(&loaded, &budget, &|| false).is_err());
        assert_eq!(used(&budget), baseline);
        let other = CpuBudget::new(64 * 1024 * 1024);
        assert!(description.prepare(&loaded, &other, &|| false).is_err());
        assert_eq!(used(&other), 0);
        let saved = loaded.scene.instances[0].clone();
        loaded.scene.instances[0].mesh = usize::MAX;
        assert!(description.prepare(&loaded, &budget, &|| false).is_err());
        loaded.scene.instances[0] = saved.clone();
        loaded.scene.instances[0].material = usize::MAX;
        assert!(description.prepare(&loaded, &budget, &|| false).is_err());
        loaded.scene.instances[0] = saved.clone();
        loaded.scene.instances[0].world[0][0] = f64::NAN;
        assert!(description.prepare(&loaded, &budget, &|| false).is_err());
        loaded.scene.instances[0] = saved;
        let last = loaded.scene.instances.pop().unwrap();
        assert!(description.prepare(&loaded, &budget, &|| false).is_err());
        loaded.scene.instances.push(last);
        assert_eq!(used(&budget), baseline);
    }

    #[test]
    fn worlds_and_sealed_description_overlap_are_admitted_at_exact_peak_and_refunded() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = fixture(&budget, false);
        let description = description(&loaded);
        let baseline = budget.stats().unwrap();
        let worlds_bytes =
            size_of::<Vec<Matrix4>>() + loaded.scene.instances.len() * size_of::<Matrix4>();
        let description_bytes = size_of::<PreparedInstancePose>()
            + description.overrides.capacity() * size_of::<PoseOverride>();
        let candidate = loaded.prepared.estimate_instance_refit_candidate().unwrap();
        let peak = description_bytes
            + worlds_bytes
            + candidate.managed_peak_bytes
            + 2 * size_of::<usize>();
        let free = baseline.limit - baseline.used;
        let blocker = budget.reserve(free - peak + 1).unwrap();
        let blocked = used(&budget);
        assert!(
            description
                .prepare_bound(&loaded, &budget, &|| false)
                .is_err()
        );
        assert_eq!(used(&budget), blocked);
        drop(blocker);
        let blocker = budget.reserve(free - peak).unwrap();
        let bound = description
            .prepare_bound(&loaded, &budget, &|| false)
            .unwrap();
        assert_eq!(budget.stats().unwrap().peak, baseline.limit);
        let pair_retained = size_of::<PreparedInstancePose>()
            + bound.description().overrides.capacity() * size_of::<PoseOverride>();
        assert_eq!(
            used(&budget),
            baseline.used + free - peak
                + pair_retained
                + bound.candidate().retained_cpu_bytes().unwrap()
                + 2 * size_of::<usize>()
        );
        drop(bound);
        assert_eq!(used(&budget), baseline.used + free - peak);
        drop(blocker);
        assert_eq!(used(&budget), baseline.used);
        drop(loaded);
        assert_eq!(used(&budget), 0);
    }

    #[test]
    fn every_observed_prepare_bound_cancellation_keeps_the_frozen_source_and_refunds() {
        let budget = CpuBudget::new(64 * 1024 * 1024);
        let loaded = fixture(&budget, false);
        let description = description(&loaded);
        let baseline = used(&budget);
        let digest = loaded.prepared.render_input_digest();
        let before = loaded
            .scene
            .instances
            .iter()
            .map(|v| v.world)
            .collect::<Vec<_>>();
        let calls = Cell::new(0usize);
        let bound = description
            .prepare_bound(&loaded, &budget, &|| {
                calls.set(calls.get() + 1);
                false
            })
            .unwrap();
        let total = calls.get();
        drop(bound);
        assert_eq!(used(&budget), baseline);
        assert!(total > loaded.scene.instances.len() * 2 && total < 1000);
        for stop in 0..total {
            let calls = Cell::new(0usize);
            let error = description
                .prepare_bound(&loaded, &budget, &|| {
                    let at = calls.get();
                    calls.set(at + 1);
                    at >= stop
                })
                .err()
                .expect("cancelled work must fail");
            assert!(
                error.contains("cancel"),
                "checkpoint {stop}/{total}: {error}"
            );
            assert_eq!(used(&budget), baseline);
            unchanged(&loaded, digest, &before);
        }
        eprintln!("POSE_BOUND_CANCEL_CHECKPOINTS {total}");
    }

    #[test]
    fn reader_peak_and_every_parse_decode_cancellation_refund_all_temporary_owners() {
        let bytes = serde_json::to_vec(&single().to_value().unwrap()).unwrap();
        let path = file(&bytes);
        let probe = CpuBudget::new(32 * 1024 * 1024);
        let calls = Cell::new(0usize);
        let description = read_description(&path, &probe, &|| {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        let total = calls.get();
        let peak = probe.stats().unwrap().peak;
        drop(description);
        assert_eq!(used(&probe), 0);
        let low = CpuBudget::new(peak - 1);
        assert!(read_description(&path, &low, &|| false).is_err());
        assert_eq!(used(&low), 0);
        let exact = CpuBudget::new(peak);
        let value = read_description(&path, &exact, &|| false).unwrap();
        drop(value);
        assert_eq!(used(&exact), 0);
        assert!(total > 16 && total < 1000);
        for stop in 0..total {
            let budget = CpuBudget::new(32 * 1024 * 1024);
            let calls = Cell::new(0usize);
            let error = read_description(&path, &budget, &|| {
                let at = calls.get();
                calls.set(at + 1);
                at >= stop
            })
            .err()
            .expect("cancelled work must fail");
            assert!(
                error.contains("cancel"),
                "reader checkpoint {stop}/{total}: {error}"
            );
            assert_eq!(used(&budget), 0);
        }
        eprintln!("POSE_READ_CANCEL_CHECKPOINTS {total}; admitted peak={peak}");
    }
}
