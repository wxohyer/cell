use anyhow::{Context, Result, ensure};
use blueprint_editor_frontend::pin_effects::{
    PinEffectGroup, PinEffectParameter, PinEffectsTuning,
};
use serde::{Deserialize, Serialize, de};
use std::{
    collections::BTreeMap,
    fmt, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub(super) const DISTANCE_MIN: f32 = 0.;
pub(super) const DISTANCE_MAX: f32 = 100.;
pub(super) const DISTANCE_STEP: f32 = 0.5;
const MAX_PRESET_BYTES: u64 = 16 * 1024;
const VERSION: u32 = 2;
const V1_REPULSION_PARAMETERS: &[(&str, f32, f32)] = &[
    ("tip_max_push", 0., 24.),
    ("max_warp_ratio", 0., 2.),
    ("repulsion_range_ratio", 0.25, 1.5),
    ("repulsion_fill_alpha", 0., 200.),
    ("repulsion_ring_width", 0., 5.),
    ("cursor_brush_offset", 0., 2.5),
    ("cursor_brush_size", 0., 300.),
    ("cursor_brush_pressure", 0., 100.),
    ("cursor_max_push", 0., 2.),
    ("target_brush_offset", 0., 2.5),
    ("target_brush_size", 0., 300.),
    ("target_brush_pressure", 0., 100.),
    ("target_max_push", 0., 2.),
];

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PreviewMode {
    Fusion,
    Conversion,
    Repulsion,
    Manual,
    Dissolve,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Preset {
    pub(super) tuning: PinEffectsTuning,
    pub(super) distance: f32,
    pub(super) mode: PreviewMode,
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            tuning: PinEffectsTuning::default(),
            distance: 16.,
            mode: PreviewMode::Fusion,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PresetFile {
    version: u32,
    mode: PreviewMode,
    distance: f32,
    #[serde(deserialize_with = "unique_parameters")]
    parameters: BTreeMap<String, f32>,
}

impl PresetFile {
    fn take_parameter(&mut self, key: &str, min: f32, max: f32) -> Result<f32> {
        let value = self
            .parameters
            .remove(key)
            .with_context(|| format!("缺少参数 {key}"))?;
        ensure!((min..=max).contains(&value), "参数 {key} 超出范围");
        Ok(value)
    }
}

impl From<Preset> for PresetFile {
    fn from(preset: Preset) -> Self {
        Self {
            version: VERSION,
            mode: preset.mode,
            distance: preset.distance,
            parameters: PinEffectParameter::ALL
                .iter()
                .map(|&parameter| (parameter.key().into(), preset.tuning.value(parameter)))
                .collect(),
        }
    }
}

impl TryFrom<PresetFile> for Preset {
    type Error = anyhow::Error;

    fn try_from(mut file: PresetFile) -> Result<Self> {
        ensure!(
            matches!(file.version, 1 | VERSION),
            "不支持的预设版本 {}",
            file.version
        );
        ensure!(
            (DISTANCE_MIN..=DISTANCE_MAX).contains(&file.distance),
            "预览距离超出范围"
        );
        let legacy = file.version == 1;
        if legacy {
            for &(key, min, max) in V1_REPULSION_PARAMETERS {
                file.take_parameter(key, min, max)?;
            }
        }
        let mut tuning = PinEffectsTuning::default();
        for &parameter in PinEffectParameter::ALL {
            if legacy && parameter.group() == PinEffectGroup::Repulsion {
                continue;
            }
            let key = parameter.key();
            if parameter.group() == PinEffectGroup::Dissolve && !file.parameters.contains_key(key) {
                continue;
            }
            // 旧版 V2 预设缺少后续新增的参数时沿用默认值。
            if matches!(
                parameter,
                PinEffectParameter::RepulsionRange
                    | PinEffectParameter::RepulsionMinGap
                    | PinEffectParameter::RepulsionBrushLimit
                    | PinEffectParameter::RepulsionFusionPressure
            ) && !file.parameters.contains_key(key)
            {
                continue;
            }
            let (min, max) = parameter.range();
            let value = file.take_parameter(key, min, max)?;
            tuning.set(parameter, value);
        }
        if let Some((key, _)) = file.parameters.first_key_value() {
            anyhow::bail!("未知的预设参数 {key}");
        }
        Ok(Self {
            tuning,
            distance: file.distance,
            mode: file.mode,
        })
    }
}

fn unique_parameters<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, f32>, D::Error> {
    struct Parameters;

    impl<'de> de::Visitor<'de> for Parameters {
        type Value = BTreeMap<String, f32>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("named Pin effect parameters")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut parameters = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, f32>()? {
                if parameters.insert(key.clone(), value).is_some() {
                    return Err(de::Error::custom(format!("预设参数 {key} 重复")));
                }
            }
            Ok(parameters)
        }
    }

    deserializer.deserialize_map(Parameters)
}

pub(super) fn path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("PIN_EFFECTS_PRESET_PATH") {
        ensure!(!path.is_empty(), "PIN_EFFECTS_PRESET_PATH 为空");
        return Ok(path.into());
    }
    Ok(
        cell_project::DesktopProjectStoreProvider::default_user_state_root()
            .context("找不到 Cell 用户数据目录")?
            .join("Pin Effects Lab/preset.json"),
    )
}

pub(super) fn load(path: &Path) -> Result<Option<Preset>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("无法访问预设文件"),
    };
    ensure!(metadata.is_file(), "预设路径必须指向文件");
    ensure!(metadata.len() <= MAX_PRESET_BYTES, "预设文件超过 16 KiB");
    let mut bytes = Vec::new();
    fs::File::open(path)
        .context("无法打开预设文件")?
        .take(MAX_PRESET_BYTES + 1)
        .read_to_end(&mut bytes)
        .context("无法读取预设文件")?;
    ensure!(
        bytes.len() as u64 <= MAX_PRESET_BYTES,
        "预设文件超过 16 KiB"
    );
    let file: PresetFile = serde_json::from_slice(&bytes).context("预设 JSON 无效")?;
    Ok(Some(file.try_into()?))
}

pub(super) fn save(path: &Path, preset: Preset) -> Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(directory).context("无法创建预设目录")?;
    let mut file = tempfile::NamedTempFile::new_in(directory).context("无法创建预设临时文件")?;
    serde_json::to_writer_pretty(&mut file, &PresetFile::from(preset)).context("无法写入预设")?;
    file.write_all(b"\n").context("无法写入预设")?;
    file.as_file().sync_all().context("无法同步预设")?;
    file.persist(path)
        .map_err(|error| error.error)
        .context("无法替换预设文件")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn saves_and_replaces_a_complete_preset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lab/preset.json");
        assert_eq!(load(&path).unwrap(), None);
        let mut preset = Preset {
            mode: PreviewMode::Repulsion,
            distance: 4.5,
            ..Preset::default()
        };
        for &parameter in PinEffectParameter::ALL {
            preset.tuning.set(parameter, parameter.range().1);
        }
        save(&path, preset).unwrap();
        assert_eq!(load(&path).unwrap(), Some(preset));
        preset.mode = PreviewMode::Manual;
        preset
            .tuning
            .set(PinEffectParameter::RepulsionCoefficient, 0.12);
        save(&path, preset).unwrap();
        assert_eq!(load(&path).unwrap(), Some(preset));
    }

    #[test]
    fn opens_v1_without_rewriting_and_saves_v2_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.json");
        let v1 = json!({
            "version": 1,
            "mode": "repulsion",
            "distance": 18.5,
            "parameters": {
                "fusion_range": 52.,
                "magnetic_pull": 0.36,
                "cursor_radius": 5.5,
                "target_radius": 5.5,
                "target_growth": 0.2,
                "growth_speed": 4.,
                "softness": 40.,
                "softness_boost": 8.,
                "softness_distance_ratio": 1.4,
                "softness_limit": 48.,
                "target_color_mix": 0.45,
                "open_alpha": 150.,
                "joined_alpha": 240.,
                "tip_max_push": 12.,
                "max_warp_ratio": 0.8,
                "repulsion_range_ratio": 0.72,
                "repulsion_fill_alpha": 28.,
                "repulsion_ring_width": 2.2,
                "cursor_brush_offset": 0.5,
                "cursor_brush_size": 40.,
                "cursor_brush_pressure": 60.,
                "cursor_max_push": 1.,
                "target_brush_offset": 0.7,
                "target_brush_size": 50.,
                "target_brush_pressure": 30.,
                "target_max_push": 1.1
            }
        });
        let original = serde_json::to_vec_pretty(&v1).unwrap();
        fs::write(&path, &original).unwrap();

        let migrated = load(&path).unwrap().unwrap();
        let mut expected = Preset {
            mode: PreviewMode::Repulsion,
            distance: 18.5,
            ..Preset::default()
        };
        for &parameter in PinEffectParameter::ALL {
            if parameter.group() == PinEffectGroup::Fusion {
                let value = v1["parameters"][parameter.key()].as_f64().unwrap();
                expected.tuning.set(parameter, value as f32);
            }
        }
        assert_eq!(migrated, expected);
        assert_eq!(fs::read(&path).unwrap(), original);

        let mut invalid = v1;
        invalid["parameters"]["cursor_brush_size"] = json!(301);
        fs::write(&path, invalid.to_string()).unwrap();
        assert!(load(&path).is_err());

        save(&path, migrated).unwrap();
        let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(saved["version"], 2);
        assert_eq!(saved["parameters"]["repulsion_range"], 20.);
        assert_eq!(saved["parameters"]["repulsion_brush_size"], 38.);
        assert_eq!(saved["parameters"]["repulsion_brush_pressure"], 67.);
        assert_eq!(saved["parameters"]["repulsion_fusion_pressure"], 74.);
        assert_eq!(saved["parameters"]["repulsion_iterations"], 2.);
        assert!(
            (saved["parameters"]["repulsion_coefficient"]
                .as_f64()
                .unwrap()
                - 0.77)
                .abs()
                < 1e-6
        );
        assert!(saved["parameters"].get("cursor_brush_size").is_none());
        assert_eq!(load(&path).unwrap(), Some(expected));
    }

    #[test]
    fn loads_v2_without_range_with_the_default_range() {
        let mut expected = Preset::default();
        expected
            .tuning
            .set(PinEffectParameter::RepulsionBrushSize, 27.);
        expected
            .tuning
            .set(PinEffectParameter::RepulsionBrushPressure, 70.);
        expected
            .tuning
            .set(PinEffectParameter::RepulsionCoefficient, 0.06);
        let mut file = PresetFile::from(expected);
        file.parameters.remove("repulsion_range");

        assert_eq!(Preset::try_from(file).unwrap(), expected);
    }

    #[test]
    fn loads_v2_without_fusion_pressure_with_the_default_ratio() {
        let mut expected = Preset::default();
        expected.tuning.set(PinEffectParameter::RepulsionRange, 40.);
        let mut file = PresetFile::from(expected);
        file.parameters.remove("repulsion_fusion_pressure");

        let loaded = Preset::try_from(file).unwrap();
        assert_eq!(loaded, expected);
        assert_eq!(
            loaded
                .tuning
                .value(PinEffectParameter::RepulsionFusionPressure),
            74.
        );
    }

    #[test]
    fn dissolve_loads_legacy_defaults_and_round_trips_the_preview() {
        let mut file = PresetFile::from(Preset::default());
        file.parameters.retain(|key, _| !key.starts_with("dissolve_"));
        let mut preset = Preset::try_from(file).unwrap();
        assert_eq!(preset, Preset::default());
        preset.mode = PreviewMode::Dissolve;
        preset.tuning.set(PinEffectParameter::DissolveDrift, -120.);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dust.json");
        save(&path, preset).unwrap();
        assert_eq!(load(&path).unwrap(), Some(preset));
    }

    #[test]
    fn brush_limit_defaults_for_old_presets_and_survives_reopen() {
        let limit = PinEffectParameter::RepulsionBrushLimit;
        let mut file = PresetFile::from(Preset::default());
        file.parameters.remove(limit.key());
        let mut preset = Preset::try_from(file).unwrap();
        assert_eq!(preset.tuning.value(limit), 15.083334);
        preset.tuning.set(limit, 12.5);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("limit.json");
        save(&path, preset).unwrap();
        assert_eq!(load(&path).unwrap(), Some(preset));
    }

    #[test]
    fn min_gap_defaults_only_when_absent_and_preserves_zero() {
        let gap = PinEffectParameter::RepulsionMinGap;
        let mut file = PresetFile::from(Preset::default());
        file.parameters.remove(gap.key());
        let mut preset = Preset::try_from(file).unwrap();
        assert_eq!(preset.tuning.value(gap), 0.1);
        for value in [0., 1.25] {
            preset.tuning.set(gap, value);
            assert_eq!(Preset::try_from(PresetFile::from(preset)).unwrap(), preset);
        }
    }

    #[test]
    fn rounds_v2_iterations_to_the_integer_step() {
        let mut file = PresetFile::from(Preset::default());
        file.parameters.insert("repulsion_iterations".into(), 8.6);

        let preset = Preset::try_from(file).unwrap();
        assert_eq!(
            preset.tuning.value(PinEffectParameter::RepulsionIterations),
            9.
        );
    }

    #[test]
    fn rejects_incomplete_unknown_out_of_range_and_unsupported_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.json");
        let valid = serde_json::to_value(PresetFile::from(Preset::default())).unwrap();
        let cases: &[(&str, Option<&str>, Value)] = &[
            ("version", None, json!(3)),
            ("mode", None, json!("unknown")),
            ("distance", None, json!(101)),
            ("parameters", Some("repulsion_range"), json!(81)),
            ("parameters", Some("repulsion_brush_size"), json!(301)),
            ("parameters", Some("repulsion_brush_pressure"), Value::Null),
            ("parameters", Some("repulsion_fusion_pressure"), json!(101)),
            ("parameters", Some("unknown"), json!(1)),
        ];
        for (field, key, value) in cases {
            let mut invalid = valid.clone();
            let field = &mut invalid[*field];
            match key {
                Some(key) => field[*key] = value.clone(),
                None => *field = value.clone(),
            }
            fs::write(&path, invalid.to_string()).unwrap();
            assert!(load(&path).is_err(), "{invalid}");
        }

        let mut missing = valid.clone();
        missing["parameters"]
            .as_object_mut()
            .unwrap()
            .remove("magnetic_pull");
        fs::write(&path, missing.to_string()).unwrap();
        assert!(load(&path).is_err());

        let duplicate = valid
            .to_string()
            .replace("\"parameters\":{", "\"parameters\":{\"magnetic_pull\":0,");
        fs::write(&path, duplicate).unwrap();
        assert!(load(&path).is_err());

        fs::write(&path, vec![b' '; MAX_PRESET_BYTES as usize + 1]).unwrap();
        assert!(load(&path).is_err());
    }
}
