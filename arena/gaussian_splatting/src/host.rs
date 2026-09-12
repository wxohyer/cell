//! File/picker adapters for a read-only viewer. They do not import or publish Project assets.
#[cfg(any(not(target_arch = "wasm32"), feature = "bundled-demo", test))]
use crate::data::LoadLimits;
use crate::data::{Gaussian, GaussianCloud, SourceFormat};
use std::sync::mpsc::{self, Receiver};

type Loaded = Result<(GaussianCloud, String), String>;

#[cfg(not(target_arch = "wasm32"))]
fn read(path: &std::path::Path, source_y_up: bool) -> Loaded {
    use std::io::Read;
    let limits = LoadLimits::default();
    let metadata = std::fs::metadata(path).map_err(|e| format!("{}：{e}", path.display()))?;
    if !metadata.is_file() || metadata.len() > limits.max_bytes as u64 {
        return Err("请选择预算内的普通模型文件（最多 512 MiB）".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limits.max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    let format = match path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "ply" => SourceFormat::Ply,
        "ksplat" => SourceFormat::KSplat,
        "splat" => SourceFormat::Splat,
        _ => return Err("支持 .ksplat（旧 0.0）、.splat 和 Gaussian .ply".into()),
    };
    let cloud = decode_source(&bytes, format, limits, source_y_up)?;
    let name = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    Ok((cloud, name))
}

#[cfg(not(target_arch = "wasm32"))]
fn decode_source(
    bytes: &[u8],
    format: SourceFormat,
    limits: LoadLimits,
    source_y_up: bool,
) -> Result<GaussianCloud, String> {
    let mut cloud =
        GaussianCloud::from_bytes_with_format(bytes, format, limits).map_err(|e| e.to_string())?;
    if source_y_up {
        source_y_up_to_z_up(&mut cloud);
    }
    Ok(cloud)
}

/// Resolve only user-selected inputs. The coordinate option belongs to that input;
/// returning `None` leaves the known Z-up preset route independent of CLI options.
#[cfg(not(target_arch = "wasm32"))]
fn external_source(
    args: &[String],
    configured: Option<&std::ffi::OsStr>,
) -> Result<Option<(std::path::PathBuf, bool)>, String> {
    let path = if let Some(index) = args.iter().position(|a| a == "--model") {
        Some(std::path::PathBuf::from(
            args.get(index + 1).ok_or("--model 后需要文件路径")?,
        ))
    } else {
        configured.map(std::path::PathBuf::from)
    };
    Ok(path.map(|path| (path, args.iter().any(|a| a == "--y-up"))))
}

#[cfg(not(target_arch = "wasm32"))]
fn preset_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets/downloaded")
        .join(format!("{}.ksplat", name.to_ascii_lowercase()))
}

pub fn initial_cloud() -> Loaded {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let args: Vec<String> = std::env::args().collect();
        let configured = std::env::var_os("CELL_GAUSSIAN_MODEL");
        if let Some((path, source_y_up)) = external_source(&args, configured.as_deref())? {
            return read(&path, source_y_up);
        }
        let path = preset_path("materials");
        if path.is_file() {
            return read(&path, false);
        }
    }
    #[cfg(all(target_arch = "wasm32", feature = "bundled-demo"))]
    {
        return bundled("materials");
    }
    #[allow(unreachable_code)]
    Ok((
        fallback_cloud(),
        "内置校准模型 · 运行下载脚本可加载 Materials".into(),
    ))
}

pub fn preset(name: &str) -> Receiver<Loaded> {
    let (tx, rx) = mpsc::channel();
    let name = name.to_ascii_lowercase();
    if !matches!(name.as_str(), "materials" | "ficus") {
        let _ = tx.send(Err("未知演示模型".into()));
        return rx;
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::spawn(move || {
        let path = preset_path(&name);
        let result = if path.is_file() {
            // Materials and Ficus have known Z-up coordinates, regardless of a previous input.
            read(&path, false)
        } else {
            Err(format!(
                "请先运行 python3 arena/gaussian_splatting/scripts/fetch_models.py {name}"
            ))
        };
        let _ = tx.send(result);
    });
    #[cfg(all(target_arch = "wasm32", feature = "bundled-demo"))]
    {
        let _ = tx.send(bundled(&name));
    }
    #[cfg(all(target_arch = "wasm32", not(feature = "bundled-demo")))]
    {
        let _ = tx.send(Err(
            "Web 构建请先下载模型，并启用 bundled-demo feature".into()
        ));
    }
    rx
}

pub fn request_open() -> Receiver<Loaded> {
    let (tx, rx) = mpsc::channel();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let source_y_up = std::env::args().any(|arg| arg == "--y-up");
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .add_filter("Gaussian models", &["ksplat", "splat", "ply"])
                .pick_file()
                .ok_or_else(|| "已取消模型选择".to_owned())
                .and_then(|path| read(&path, source_y_up));
            let _ = tx.send(result);
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = tx.send(Err(
            "此 Web 原型使用预置模型；任意本地文件请选择桌面版打开".into()
        ));
    }
    rx
}

#[cfg(all(target_arch = "wasm32", feature = "bundled-demo"))]
fn bundled(name: &str) -> Loaded {
    let bytes: &[u8] = match name {
        "materials" => include_bytes!("../assets/downloaded/materials.ksplat"),
        "ficus" => include_bytes!("../assets/downloaded/ficus.ksplat"),
        _ => return Err("未知预置模型".into()),
    };
    GaussianCloud::from_bytes_with_format(bytes, SourceFormat::KSplat, LoadLimits::default())
        .map(|c| (c, name.to_owned()))
        .map_err(|e| e.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
fn source_y_up_to_z_up(cloud: &mut GaussianCloud) {
    let h = std::f32::consts::FRAC_1_SQRT_2;
    cloud.bounds_min = [f32::INFINITY; 3];
    cloud.bounds_max = [f32::NEG_INFINITY; 3];
    for g in &mut cloud.gaussians {
        let [x, y, z] = g.position;
        g.position = [x, -z, y];
        let [x, y, z, w] = g.rotation;
        g.rotation = [h * (x + w), h * (y - z), h * (z + y), h * (w - x)];
        for i in 0..3 {
            cloud.bounds_min[i] = cloud.bounds_min[i].min(g.position[i]);
            cloud.bounds_max[i] = cloud.bounds_max[i].max(g.position[i]);
        }
    }
}

/// Repository-owned analytic calibration object, available with no network or model download.
pub fn fallback_cloud() -> GaussianCloud {
    let mut gaussians = Vec::new();
    for i in 0..360 {
        let t = i as f32 / 360. * std::f32::consts::TAU;
        let center = [
            (0.8 + 0.25 * (3. * t).cos()) * (2. * t).cos(),
            (0.8 + 0.25 * (3. * t).cos()) * (2. * t).sin(),
            0.25 * (3. * t).sin(),
        ];
        for j in 0..24 {
            let a = j as f32 / 24. * std::f32::consts::TAU;
            gaussians.push(Gaussian {
                position: [
                    center[0] + 0.12 * a.cos() * (2. * t).cos(),
                    center[1] + 0.12 * a.cos() * (2. * t).sin(),
                    center[2] + 0.12 * a.sin(),
                ],
                scale: [0.018; 3],
                rotation: [0., 0., 0., 1.],
                color: [
                    0.5 + 0.45 * t.cos(),
                    0.5 + 0.45 * (t + 2.1).cos(),
                    0.5 + 0.45 * (t + 4.2).cos(),
                    0.85,
                ],
            });
        }
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for g in &gaussians {
        for i in 0..3 {
            min[i] = min[i].min(g.position[i]);
            max[i] = max[i].max(g.position[i]);
        }
    }
    GaussianCloud {
        gaussians,
        bounds_min: min,
        bounds_max: max,
        source_format: SourceFormat::Splat,
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn sample_splat() -> Vec<u8> {
        let mut bytes = Vec::new();
        for position in [[1_f32, 2., 3.], [-4., 6., -5.]] {
            for value in position.into_iter().chain([0.1_f32, 0.2, 0.3]) {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            bytes.extend_from_slice(&[200, 100, 50, 255]);
            bytes.extend_from_slice(&[255, 128, 128, 128]);
        }
        bytes
    }

    #[test]
    fn source_axis_is_explicit_and_rotates_positions_orientation_and_bounds_together() {
        let bytes = sample_splat();
        let decode = |source_y_up| {
            decode_source(
                &bytes,
                SourceFormat::Splat,
                LoadLimits::default(),
                source_y_up,
            )
            .unwrap()
        };
        let z_up = decode(false);
        let y_up = decode(true);
        assert_eq!(z_up.gaussians[0].position, [1., 2., 3.]);
        assert_eq!(y_up.gaussians[0].position, [1., -3., 2.]);
        assert_eq!(y_up.gaussians[1].position, [-4., 5., 6.]);
        assert_eq!(z_up.bounds_min, [-4., 2., -5.]);
        assert_eq!(z_up.bounds_max, [1., 6., 3.]);
        assert_eq!(y_up.bounds_min, [-4., -3., 2.]);
        assert_eq!(y_up.bounds_max, [1., 5., 6.]);
        let h = std::f32::consts::FRAC_1_SQRT_2;
        assert_eq!(z_up.gaussians[0].rotation, [0., 0., 0., 1.]);
        assert_eq!(y_up.gaussians[0].rotation, [h, 0., 0., h]);
        assert_eq!(y_up.gaussians[0].scale, z_up.gaussians[0].scale);
        assert_eq!(y_up.gaussians[0].color, z_up.gaussians[0].color);
        assert_eq!(decode(false).gaussians, z_up.gaussians);
    }

    #[test]
    fn y_up_option_selects_only_external_inputs_and_does_not_override_default_preset() {
        let args = |values: &[&str]| {
            values
                .iter()
                .map(|value| (*value).to_owned())
                .collect::<Vec<_>>()
        };
        let y_up = args(&["gaussian_splatting", "--y-up"]);
        assert_eq!(external_source(&y_up, None).unwrap(), None);
        assert_eq!(
            external_source(&y_up, Some(std::ffi::OsStr::new("external.splat"))).unwrap(),
            Some(("external.splat".into(), true))
        );
        let cli = args(&["gaussian_splatting", "--model", "explicit.splat", "--y-up"]);
        assert_eq!(
            external_source(&cli, Some(std::ffi::OsStr::new("external.splat"))).unwrap(),
            Some(("explicit.splat".into(), true))
        );
        assert_eq!(
            external_source(
                &args(&["gaussian_splatting", "--model", "explicit.splat"]),
                None
            )
            .unwrap(),
            Some(("explicit.splat".into(), false))
        );
        assert!(external_source(&args(&["gaussian_splatting", "--model"]), None).is_err());
    }
}
