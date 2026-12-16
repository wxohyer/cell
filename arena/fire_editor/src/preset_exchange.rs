//! Fire Pro 预设交换。导入只读取配置数据，脚本和压缩包中的程序均不执行。

use std::io::{Cursor, Read};

use anyhow::{Context, Result, bail, ensure};
use cell_fire::library::{
    handles::AnalyticCollider,
    options::{ForceField, ReconstructionFilter},
};
use serde_json::{Value, json};

use crate::{FireEditor, simulation_pages::encode_color};

pub(crate) const CONFIG_LIMIT: u64 = 2 * 1024 * 1024;
pub(crate) const FILE_LIMIT: u64 = 50 * 1024 * 1024;

pub(crate) fn bounded_read(reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "文件超出导入大小限制");
    Ok(bytes)
}

pub(crate) fn import(name: &str, bytes: &[u8]) -> Result<Value> {
    ensure!(bytes.len() as u64 <= FILE_LIMIT, "导入文件大于 50 MiB");
    let extension = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    let source = match extension.as_deref() {
        Some("json" | "js") => bytes.to_vec(),
        Some("zip") => {
            let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
            ensure!(zip.len() <= 30, "压缩包条目过多");
            let mut size = 0_u64;
            for index in 0..zip.len() {
                let file = zip.by_index(index)?;
                ensure!(
                    file.enclosed_name().is_some() && !file.name()?.contains('\\'),
                    "压缩包路径无效"
                );
                size = size.saturating_add(file.size());
            }
            ensure!(size <= 80 * 1024 * 1024, "压缩包超出解压预算");
            for required in ["index.html", "app.js", "runtime.js"] {
                zip.by_name(required)
                    .with_context(|| format!("应用包缺少 {required}"))?;
            }
            bounded_read(zip.by_name("simulation.js")?, CONFIG_LIMIT)?
        }
        _ => bail!("请选择 Fire Pro 导出的 JSON、JS 或应用 ZIP"),
    };
    ensure!(source.len() as u64 <= CONFIG_LIMIT, "预设配置大于 2 MiB");
    let source = std::str::from_utf8(&source)?
        .trim_start_matches('\u{feff}')
        .trim();
    let json = if extension.as_deref() == Some("json") {
        source
    } else {
        let tokens = ["export", "const", "simulation"];
        let mut rest = source;
        for token in tokens {
            rest = rest
                .trim_start()
                .strip_prefix(token)
                .context("需要 Fire Pro 导出的 simulation 声明")?;
            ensure!(
                rest.starts_with(char::is_whitespace)
                    || (token == "simulation" && rest.starts_with('=')),
                "无效的 simulation 声明"
            );
        }
        let rest = rest
            .trim_start()
            .strip_prefix('=')
            .context("simulation 声明缺少配置")?
            .trim();
        rest.strip_suffix(';').unwrap_or(rest).trim()
    };
    serde_json::from_str(json).context("解析预设 JSON")
}

pub(crate) fn name(value: &Value) -> &str {
    value["name"].as_str().unwrap_or_default()
}

fn color(rgb: [f32; 3]) -> String {
    let [r, g, b, _] = encode_color(rgb);
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub(crate) fn snapshot(editor: &FireEditor, id: &str, name: &str) -> Result<Value> {
    use cell_fire::library::handles::EmitterShape;
    let scene = editor.lab.preview_scene();
    let grid = scene.grid();
    let o = scene.options();
    let (position, target) = editor.lab.preview_camera();
    let emitters = editor.emitters.iter().map(|(id, name)| {
        let e = scene.emitter_preview(*id).context("发射器已不存在")?;
        let emission = e.options.emission;
        let shape = match e.shape {
            EmitterShape::Sphere => "sphere",
            EmitterShape::Box => "box",
            EmitterShape::Disk => "disk",
            EmitterShape::Torus => "torus",
            EmitterShape::Mesh => "letters",
        };
        let velocity = e.options.velocity.map(|v| json!({"direction": v.direction, "speed": v.speed}));
        let b = e.burst;
        let mut document = json!({
            "id": format!("emitter-{id}"), "name": name, "shape": shape,
            "mode": if e.burst_mode { "burst" } else { "continuous" },
            "radius": e.options.radius, "size": e.size, "position": e.position,
            "rotation": e.rotation.map(f32::to_radians),
            "options": {"active": e.options.active, "velocity": velocity,
                "emission": {"flame": emission.flame, "heatRate": emission.heat,
                    "smokeRate": emission.smoke, "fuelRate": emission.fuel}},
            "burst": {"radius": b.radius, "outwardSpeed": b.outward_speed,
                "charge": {"flame": b.charge.flame, "heat": b.charge.heat, "smoke": b.charge.smoke, "fuel": b.charge.fuel},
                "variation": {"period": b.variation_period, "strength": b.variation_strength}}
        });
        if let Some((_, role)) = editor.petrol_emitters.iter().find(|(owner, _)| owner == id) {
            document["cycleRole"] = json!(role.key());
        }
        Ok(document)
    }).collect::<Result<Vec<_>>>()?;
    let forces = editor.forces.iter().map(|(id, name)| {
        let force = scene.force(*id).context("力场已不存在")?.options();
        let mut options = match force.field {
            ForceField::Wind { strength, direction } => json!({"type":"wind","strength":strength,"direction":direction}),
            ForceField::Turbulence { strength, scale } => json!({"type":"turbulence","strength":strength,"scale":scale}),
            ForceField::Vortex { center, axis, strength, radius, lift, inward } =>
                json!({"type":"vortex","center":center,"axis":axis,"strength":strength,"radius":radius,"lift":lift,"inward":inward}),
            ForceField::Radial { center, strength, radius } =>
                json!({"type":"radial","center":center,"strength":strength,"radius":radius}),
        };
        options["active"] = json!(force.active);
        let targets = scene.force_targets(*id).map(|targets| targets.iter().map(|id| format!("emitter-{id}")).collect::<Vec<_>>());
        Ok(json!({"id":format!("force-{id}"),"name":name,"options":options,"targets":targets}))
    }).collect::<Result<Vec<_>>>()?;
    let colliders = editor.colliders.iter().map(|(id, name)| {
        let shape = scene.collider(*id).and_then(|c| c.analytic_shape()).context("碰撞体形状无效")?;
        let pose = editor.lab.preview_object_pose(*id).context("碰撞体变换无效")?;
        let (shape, size, radius) = match shape {
            AnalyticCollider::Sphere { radius } => ("sphere", [1.; 3], radius),
            AnalyticCollider::Box { size } => ("box", size, 0.5),
            AnalyticCollider::Ellipsoid { .. } => bail!("Fire Pro v11 预设不支持椭球碰撞体"),
        };
        Ok(json!({"id":format!("collider-{id}"),"name":name,"shape":shape,"size":size,"radius":radius,
            "position":pose.position,"rotation":pose.rotation.unwrap_or_default().map(f32::to_radians)}))
    }).collect::<Result<Vec<_>>>()?;
    ensure!(
        !name.trim().is_empty() && name.chars().count() <= 120,
        "预设名称须为 1 至 120 个字符"
    );
    ensure!(
        emitters.len() <= 32 && forces.len() <= 32 && colliders.len() <= 32,
        "预设对象数量超出预览预算"
    );
    let document = json!({
        "format":"fire-pro","version":11,"id":id,"name":name,
        "scene":{"recipe":editor.recipe,"sky":editor.sky},
        "camera":{"position":position,"target":target},
        "simulation":{
            "brickSize":grid.brick_size as u32,"voxelSize":grid.voxel_size,"velocityDivisor":grid.velocity_divisor as u32,
            "smokeDivisor":grid.smoke_divisor as u32,"scalarMacCormack":grid.scalar_correction,"seed":grid.seed,
            "grid":{"maxVoxels":o.grid.max_voxels,"cutoff":o.grid.cutoff,"ground":o.grid.ground},
            "flame":{"lifespan":o.flame.lifespan,"heatRate":o.flame.heat_rate,"smokeRate":o.flame.smoke_rate,
                "expansionRate":o.flame.expansion_rate,"cooling":o.flame.cooling,"color":color(o.flame.color),
                "brightness":o.flame.brightness,"opacity":o.flame.opacity,"temperature":o.flame.temperature,"sootGlow":o.flame.soot_glow},
            "smoke":{"dissipation":o.smoke.dissipation,"color":color(o.smoke.color),"density":o.smoke.density,
                "scattering":o.smoke.scattering,"shadowDensity":o.smoke.shadow_density},
            "motion":{"buoyancy":o.motion.buoyancy,"smokeWeight":o.motion.smoke_weight,"damping":o.motion.damping,"vorticity":o.motion.vorticity},
            "fuel":{"enabled":o.fuel.enabled,"ignitionHeat":o.fuel.ignition_heat,"burnRate":o.fuel.burn_rate},
            "lighting":{"illuminateScene":o.lighting.illuminate_scene,"intensity":o.lighting.intensity},
            "rendering":{"lightingDivisor":o.rendering.lighting_divisor as u32, "raySteps":o.rendering.ray_steps,
                "halfResolution":o.rendering.half_resolution,"filter":match o.rendering.filter {
                    ReconstructionFilter::Trilinear => "trilinear",
                    ReconstructionFilter::Quadratic => "quadratic",
                    ReconstructionFilter::Cubic => "cubic",
                }}
        },
        "emitters":emitters,"forces":forces,"colliders":colliders
    });
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{preset_catalog, preset_data};
    use eui_winit::EuiApplication;
    use std::io::Write;

    #[test]
    fn json_script_and_application_zip_share_the_same_validated_configuration() {
        let json = preset_catalog::find(preset_catalog::CAMPFIRE).unwrap().json;
        let script = format!("export const simulation = {json};");
        let doc = import("campfire.json", json.as_bytes()).unwrap();
        assert_eq!(import("simulation.js", script.as_bytes()).unwrap(), doc);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [
            ("index.html", ""),
            ("app.js", ""),
            ("runtime.js", ""),
            ("simulation.js", script.as_str()),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        assert_eq!(
            import("campfire.zip", zip.finish().unwrap().get_ref()).unwrap(),
            doc
        );
        assert!(preset_data::imported(&doc).is_ok());
        assert!(import("simulation.js", b"export const simulation = run();").is_err());
        assert!(import("simulation.js", b"export const simulation = {}; run();").is_err());
    }

    #[test]
    fn personal_snapshot_reopens_current_scene_and_preserves_native_settings() {
        let mut editor = FireEditor::init();
        for preset in preset_catalog::PRESETS {
            editor.open_preset(preset.key).unwrap();
            let before = editor.lab.preview_scene();
            let document = snapshot(&editor, "fire-user-roundtrip", "往返验收").unwrap();
            let loaded = preset_data::imported(&document).unwrap();
            assert_eq!(loaded.scene.grid(), before.grid());
            assert_eq!(loaded.scene.options().motion, before.options().motion);
            assert_eq!(loaded.recipe, editor.recipe);
            assert_eq!(loaded.emitters.len(), editor.emitters.len());
            assert_eq!(loaded.forces.len(), editor.forces.len());
            assert_eq!(loaded.colliders.len(), editor.colliders.len());
        }
    }
}
