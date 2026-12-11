use anyhow::{Context, Result, ensure};
use blueprint_editor_frontend::pin_effects::{PinEffectParameter, PinEffectsTuning};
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
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PreviewMode {
    Fusion,
    Conversion,
    Repulsion,
    Manual,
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
        ensure!(file.version == VERSION, "不支持的预设版本 {}", file.version);
        ensure!(
            (DISTANCE_MIN..=DISTANCE_MAX).contains(&file.distance),
            "预览距离超出范围"
        );
        let mut tuning = PinEffectsTuning::default();
        for &parameter in PinEffectParameter::ALL {
            let value = file
                .parameters
                .remove(parameter.key())
                .with_context(|| format!("缺少参数 {}", parameter.key()))?;
            let (min, max) = parameter.range();
            ensure!(
                (min..=max).contains(&value),
                "参数 {} 超出范围",
                parameter.key()
            );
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
            .set(PinEffectParameter::RepulsionRingWidth, 1.95);
        save(&path, preset).unwrap();
        assert_eq!(load(&path).unwrap(), Some(preset));
    }

    #[test]
    fn rejects_incomplete_unknown_out_of_range_and_unsupported_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preset.json");
        let valid = serde_json::to_value(PresetFile::from(Preset::default())).unwrap();
        let cases: &[(&str, Option<&str>, Value)] = &[
            ("version", None, json!(2)),
            ("mode", None, json!("unknown")),
            ("distance", None, json!(101)),
            ("parameters", Some("cursor_brush_size"), json!(301)),
            ("parameters", Some("cursor_brush_pressure"), Value::Null),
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
