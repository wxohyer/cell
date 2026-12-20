//! 生成 `cell_content/engine_content/` 与 `cell_content/starter_packs/` 真实 `CELLPKB1` 内容包与缩略图索引。

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{build_standalone_resource_package, validate_resource_package};
use db::{AssetImport, AssetKind, AssetPath};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha2::{Digest, Sha256};

fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    fn chunk(kind: &[u8; 4], data: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(data);
        out.extend_from_slice(&hasher.finalize().to_be_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr, &mut out);

    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let row_start = y * width as usize * 4;
        raw.extend_from_slice(&rgba[row_start..row_start + width as usize * 4]);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    chunk(b"IDAT", &encoder.finish().unwrap(), &mut out);
    chunk(b"IEND", &[], &mut out);
    out
}

fn solid_png(size: u32, rgba_val: [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for chunk in rgba.chunks_exact_mut(4) {
        chunk.copy_from_slice(&rgba_val);
    }
    encode_png_rgba(size, size, &rgba)
}

fn checker_png(size: u32, a: [u8; 4], b: [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let cell = (size / 8).max(1);
    for y in 0..size {
        for x in 0..size {
            let c = if ((x / cell) + (y / cell)) % 2 == 0 { a } else { b };
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&c);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn radial_png(size: u32, rgb: [u8; 3], power: f32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - half) / half;
            let dy = (y as f32 - half) / half;
            let r = (dx * dx + dy * dy).sqrt();
            let a = (1.0 - r).clamp(0.0, 1.0).powf(power);
            let i = ((y * size + x) * 4) as usize;
            rgba[i] = rgb[0];
            rgba[i + 1] = rgb[1];
            rgba[i + 2] = rgb[2];
            rgba[i + 3] = (a * 255.0) as u8;
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn brushed_metal_png(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        let streak = ((y.wrapping_mul(37) ^ (y >> 1)) % 24) as u8;
        for x in 0..size {
            let grain = ((x.wrapping_mul(13) + y.wrapping_mul(7)) % 8) as u8;
            let v = 172u8.saturating_add(streak).saturating_sub(grain);
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&[v, v, v.saturating_add(4), 255]);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn unit_cube_obj() -> Vec<u8> {
    b"# Cell Engine Content - Unit Cube
v -0.5 -0.5  0.5
v  0.5 -0.5  0.5
v  0.5  0.5  0.5
v -0.5  0.5  0.5
v -0.5 -0.5 -0.5
v  0.5 -0.5 -0.5
v  0.5  0.5 -0.5
v -0.5  0.5 -0.5
f 1 2 3
f 1 3 4
f 6 5 8
f 6 8 7
f 5 1 4
f 5 4 8
f 2 6 7
f 2 7 3
f 4 3 7
f 4 7 8
f 5 6 2
f 5 2 1
"
    .to_vec()
}

fn unit_plane_obj() -> Vec<u8> {
    b"# Cell Engine Content - Unit Plane
v -0.5 0.0  0.5
v  0.5 0.0  0.5
v  0.5 0.0 -0.5
v -0.5 0.0 -0.5
vt 0.0 0.0
vt 1.0 0.0
vt 1.0 1.0
vt 0.0 1.0
vn 0.0 1.0 0.0
f 1/1/1 2/2/1 3/3/1
f 1/1/1 3/3/1 4/4/1
"
    .to_vec()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

struct PackAssetSpec {
    path: &'static str,
    kind: AssetKind,
    kind_label: &'static str,
    display_name: &'static str,
    category: &'static str,
    tags: &'static [&'static str],
    bytes: Vec<u8>,
    thumb_file: &'static str,
    thumb_png: Vec<u8>,
}

fn write_pack(
    out_dir: &Path,
    pack_id: &str,
    mount: &str,
    display_name: &str,
    package_file: &str,
    specs: Vec<PackAssetSpec>,
) {
    let thumbs_dir = out_dir.join("thumbnails");
    std::fs::create_dir_all(&thumbs_dir).unwrap();

    let mut imports = Vec::with_capacity(specs.len());
    let mut entries = Vec::with_capacity(specs.len());

    for spec in specs {
        let id = SystemIdGenerator.generate();
        std::fs::write(thumbs_dir.join(spec.thumb_file), &spec.thumb_png).unwrap();

        imports.push(AssetImport {
            id,
            kind: spec.kind,
            path: AssetPath::new(spec.path).unwrap(),
            display_name: spec.display_name.to_owned(),
            tags: spec.tags.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>(),
            message: format!("内置库资产 {}", spec.display_name),
            bytes: spec.bytes,
        });

        entries.push(serde_json::json!({
            "asset_id": id.to_string(),
            "virtual_path": format!("/{pack_id}/{}", spec.path),
            "kind": spec.kind_label,
            "display_name": spec.display_name,
            "category": spec.category,
            "tags": spec.tags,
            "thumbnail": format!("thumbnails/{}", spec.thumb_file),
            "dependency_count": 0
        }));
    }

    let source_project: db::ProjectId = SystemIdGenerator.generate();
    let pkg_bytes = build_standalone_resource_package(source_project, imports).unwrap();
    validate_resource_package(&pkg_bytes).unwrap();

    let pkg_path = out_dir.join(package_file);
    std::fs::write(&pkg_path, &pkg_bytes).unwrap();

    let manifest = serde_json::json!({
        "schema": 1,
        "pack_id": pack_id,
        "mount": mount,
        "display_name": display_name,
        "version": "1.0.0",
        "package_file": package_file,
        "package_sha256": sha256_hex(&pkg_bytes),
        "package_bytes": pkg_bytes.len() as u64,
        "entries": entries
    });
    std::fs::write(
        out_dir.join("pack.json"),
        serde_json::to_string_pretty(&manifest).unwrap() + "\n",
    )
    .unwrap();
}

fn main() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf();
    let content_root = repo_root.join("cell_content");

    // 1. Engine Content
    let uv_checker = checker_png(128, [230, 232, 236, 255], [52, 58, 70, 255]);
    let flat_normal = solid_png(64, [128, 128, 255, 255]);
    let mid_grey = solid_png(64, [128, 128, 128, 255]);
    let soft_particle = radial_png(64, [255, 255, 255], 2.0);
    let cube_thumb = solid_png(64, [82, 134, 204, 255]);
    let plane_thumb = solid_png(64, [96, 168, 148, 255]);

    write_pack(
        &content_root.join("engine_content"),
        "engine-content",
        "engine",
        "引擎内置基础资源 (Engine Content)",
        "engine_content.cellpack",
        vec![
            PackAssetSpec {
                path: "Models/unit_cube.obj",
                kind: AssetKind::Binary,
                kind_label: "mesh",
                display_name: "标准立方体 (Unit Cube)",
                category: "Models",
                tags: &["engine", "primitive", "cube"],
                bytes: unit_cube_obj(),
                thumb_file: "unit_cube.png",
                thumb_png: cube_thumb,
            },
            PackAssetSpec {
                path: "Models/unit_plane.obj",
                kind: AssetKind::Binary,
                kind_label: "mesh",
                display_name: "标准平面 (Unit Plane)",
                category: "Models",
                tags: &["engine", "primitive", "plane"],
                bytes: unit_plane_obj(),
                thumb_file: "unit_plane.png",
                thumb_png: plane_thumb,
            },
            PackAssetSpec {
                path: "Textures/uv_checker.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "UV 棋盘格校验贴图",
                category: "Textures",
                tags: &["engine", "texture", "uv"],
                bytes: uv_checker.clone(),
                thumb_file: "uv_checker.png",
                thumb_png: uv_checker,
            },
            PackAssetSpec {
                path: "Textures/flat_normal.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "默认法线贴图 (Flat Normal)",
                category: "Textures",
                tags: &["engine", "texture", "normal"],
                bytes: flat_normal.clone(),
                thumb_file: "flat_normal.png",
                thumb_png: flat_normal,
            },
            PackAssetSpec {
                path: "Textures/neutral_midgrey.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "18% 中性灰校准贴图",
                category: "Textures",
                tags: &["engine", "texture", "calibration"],
                bytes: mid_grey.clone(),
                thumb_file: "neutral_midgrey.png",
                thumb_png: mid_grey,
            },
            PackAssetSpec {
                path: "Textures/soft_particle.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "默认柔和径向粒子贴图",
                category: "Textures",
                tags: &["engine", "vfx", "particle"],
                bytes: soft_particle.clone(),
                thumb_file: "soft_particle.png",
                thumb_png: soft_particle,
            },
        ],
    );

    // 2. Starter Pack: Materials
    let brushed = brushed_metal_png(128);
    let ceramic = checker_png(128, [242, 238, 232, 255], [218, 212, 204, 255]);
    write_pack(
        &content_root.join("starter_packs/starter_materials"),
        "starter-materials",
        "starter",
        "入门材质包 (Starter Materials)",
        "starter_materials.cellpack",
        vec![
            PackAssetSpec {
                path: "Materials/brushed_steel_albedo.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "拉丝不锈钢基础贴图",
                category: "Materials",
                tags: &["starter", "metal", "pbr"],
                bytes: brushed.clone(),
                thumb_file: "brushed_steel.png",
                thumb_png: brushed,
            },
            PackAssetSpec {
                path: "Materials/ceramic_tile_albedo.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "哑光陶瓷方砖贴图",
                category: "Materials",
                tags: &["starter", "ceramic", "pbr"],
                bytes: ceramic.clone(),
                thumb_file: "ceramic_tile.png",
                thumb_png: ceramic,
            },
        ],
    );

    // 3. Starter Pack: VFX
    let flame_core = radial_png(64, [255, 192, 72], 1.8);
    let ember_spark = radial_png(32, [255, 118, 36], 2.6);
    let smoke_puff = radial_png(64, [186, 190, 198], 1.4);
    write_pack(
        &content_root.join("starter_packs/starter_vfx"),
        "starter-vfx",
        "starter",
        "入门特效粒子包 (Starter VFX)",
        "starter_vfx.cellpack",
        vec![
            PackAssetSpec {
                path: "VFX/flame_core.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "火焰核心辉光贴图",
                category: "Effects",
                tags: &["starter", "vfx", "fire"],
                bytes: flame_core.clone(),
                thumb_file: "flame_core.png",
                thumb_png: flame_core,
            },
            PackAssetSpec {
                path: "VFX/ember_spark.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "火星飞溅粒子贴图",
                category: "Effects",
                tags: &["starter", "vfx", "spark"],
                bytes: ember_spark.clone(),
                thumb_file: "ember_spark.png",
                thumb_png: ember_spark,
            },
            PackAssetSpec {
                path: "VFX/smoke_puff.png",
                kind: AssetKind::Image,
                kind_label: "texture",
                display_name: "柔和烟雾团贴图",
                category: "Effects",
                tags: &["starter", "vfx", "smoke"],
                bytes: smoke_puff.clone(),
                thumb_file: "smoke_puff.png",
                thumb_png: smoke_puff,
            },
        ],
    );

    // Update cell_content/manifest.json
    let root_manifest_path = content_root.join("manifest.json");
    let mut root_manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&root_manifest_path).unwrap()).unwrap();
    root_manifest["engine_content"] = serde_json::json!("engine_content/pack.json");
    root_manifest["starter_packs_dir"] = serde_json::json!("starter_packs");
    std::fs::write(
        &root_manifest_path,
        serde_json::to_string_pretty(&root_manifest).unwrap() + "\n",
    )
    .unwrap();

    println!("Generated Engine Content and 2 Starter Packs successfully.");
}
