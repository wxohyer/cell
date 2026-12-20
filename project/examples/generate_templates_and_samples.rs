//! 生成 `cell_content/templates/` 与 `cell_content/samples/` 真实 V3 `.cell.zip` 模板与演示工程。

use std::collections::BTreeSet;
use std::path::PathBuf;

use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectCreateRequest, ProjectDocumentInitialState,
    ProjectLocator, ProjectStoreProvider, pack_project_dir_to_zip,
};
use db::{AssetImport, AssetKind, AssetPath};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use sha2::{Digest, Sha256};
use std::io::Write;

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
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    chunk(b"IHDR", &ihdr, &mut out);

    let mut raw = Vec::with_capacity((width as usize * 4 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0); // filter None
        let row_start = y * width as usize * 4;
        raw.extend_from_slice(&rgba[row_start..row_start + width as usize * 4]);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw).unwrap();
    let compressed = encoder.finish().unwrap();
    chunk(b"IDAT", &compressed, &mut out);
    chunk(b"IEND", &[], &mut out);
    out
}

fn make_gradient_cover_png(top_rgb: [u8; 3], bottom_rgb: [u8; 3], accent_rgb: [u8; 3]) -> Vec<u8> {
    let w = 160u32;
    let h = 90u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        let ty = y as f32 / (h - 1) as f32;
        for x in 0..w {
            let tx = x as f32 / (w - 1) as f32;
            let dx = tx - 0.5;
            let dy = ty - 0.48;
            let dist = (dx * dx * 2.2 + dy * dy * 2.2).sqrt();
            let glow = (1.0 - dist).clamp(0.0, 1.0).powf(2.4) * 0.45;
            let mut rgb = [0u8; 3];
            for c in 0..3 {
                let base = top_rgb[c] as f32 * (1.0 - ty) + bottom_rgb[c] as f32 * ty;
                let mixed = base * (1.0 - glow) + accent_rgb[c] as f32 * glow;
                rgb[c] = mixed.clamp(0.0, 255.0) as u8;
            }
            let i = ((y * w + x) * 4) as usize;
            rgba[i] = rgb[0];
            rgba[i + 1] = rgb[1];
            rgba[i + 2] = rgb[2];
            rgba[i + 3] = 255;
        }
    }
    encode_png_rgba(w, h, &rgba)
}

fn make_checkerboard_png(size: u32, a: [u8; 4], b: [u8; 4]) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let cell = (size / 8).max(1);
    for y in 0..size {
        for x in 0..size {
            let color = if ((x / cell) + (y / cell)) % 2 == 0 { a } else { b };
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&color);
        }
    }
    encode_png_rgba(size, size, &rgba)
}

fn make_radial_glow_png(size: u32, core: [u8; 3]) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let half = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - half) / half;
            let dy = (y as f32 - half) / half;
            let r = (dx * dx + dy * dy).sqrt();
            let alpha = (1.0 - r).clamp(0.0, 1.0).powf(2.0);
            let i = ((y * size + x) * 4) as usize;
            rgba[i] = core[0];
            rgba[i + 1] = core[1];
            rgba[i + 2] = core[2];
            rgba[i + 3] = (alpha * 255.0) as u8;
        }
    }
    encode_png_rgba(size, size, &rgba)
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

fn image_asset(path: &str, name: &str, png_bytes: Vec<u8>, tags: &[&str]) -> AssetImport {
    AssetImport {
        id: SystemIdGenerator.generate(),
        kind: AssetKind::Image,
        path: AssetPath::new(path).unwrap(),
        display_name: name.to_owned(),
        tags: tags.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>(),
        message: format!("内置资源 {name}"),
        bytes: png_bytes,
    }
}

struct ItemSpec<'a> {
    rel_dir: &'a str,
    id: &'a str,
    category: &'a str,
    title: &'a str,
    summary: &'a str,
    tags: &'a [&'a str],
    cover_colors: ([u8; 3], [u8; 3], [u8; 3]),
    project_name: &'a str,
    assets: Vec<AssetImport>,
}

fn main() {
    pollster::block_on(async {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let content_root = repo_root.join("cell_content");
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));

        let templates = vec![
            ItemSpec {
                rel_dir: "blank/empty",
                id: "blank-empty",
                category: "Blank",
                title: "空白项目",
                summary: "最小合法 V3 空白工程，适合从零开始搭建自定义结构。",
                tags: &["blank", "minimal"],
                cover_colors: ([28, 32, 38], [18, 20, 24], [90, 120, 160]),
                project_name: "空白项目",
                assets: vec![],
            },
            ItemSpec {
                rel_dir: "3d/material_stage",
                id: "3d-material-stage",
                category: "3D",
                title: "3D 材质展示台",
                summary: "内置标准参考棋盘格贴图，快速启动 PBR 材质与光影调试。",
                tags: &["3d", "pbr", "material"],
                cover_colors: ([24, 34, 48], [14, 18, 26], [76, 175, 220]),
                project_name: "3D 材质展示台",
                assets: vec![image_asset(
                    "Textures/uv_checker.png",
                    "UV Checker",
                    make_checkerboard_png(128, [220, 224, 232, 255], [64, 72, 86, 255]),
                    &["texture", "uv", "reference"],
                )],
            },
            ItemSpec {
                rel_dir: "effects/fire_lab",
                id: "effects-fire-lab",
                category: "Effects",
                title: "特效实验室",
                summary: "预置柔和径向粒子贴图，适合搭建火焰、烟雾与辉光特效。",
                tags: &["effects", "vfx", "particles"],
                cover_colors: ([46, 24, 18], [20, 12, 14], [255, 138, 48]),
                project_name: "特效实验室",
                assets: vec![image_asset(
                    "Textures/soft_particle.png",
                    "Soft Particle",
                    make_radial_glow_png(64, [255, 210, 140]),
                    &["vfx", "particle", "glow"],
                )],
            },
            ItemSpec {
                rel_dir: "ui_blueprint/interactive_ui",
                id: "ui-blueprint-interactive",
                category: "UI & Blueprint",
                title: "交互 UI 与蓝图",
                summary: "适合交互界面原型与节点逻辑联调的轻量工程模板。",
                tags: &["ui", "blueprint", "interactive"],
                cover_colors: ([26, 28, 46], [15, 17, 28], [132, 118, 255]),
                project_name: "交互 UI 与蓝图",
                assets: vec![image_asset(
                    "UI/badge_glow.png",
                    "UI Accent Glow",
                    make_radial_glow_png(64, [132, 168, 255]),
                    &["ui", "accent"],
                )],
            },
        ];

        let mut template_index_items = Vec::new();
        for spec in templates {
            let out_dir = content_root.join("templates").join(spec.rel_dir);
            std::fs::create_dir_all(&out_dir).unwrap();
            let proj_dir = temp.path().join(format!("{}.cell", spec.id));
            let handle = provider
                .create_document_project(
                    ProjectCreateRequest {
                        name: spec.project_name.to_owned(),
                        locator: Some(ProjectLocator::DesktopPath(proj_dir.clone())),
                    },
                    ProjectDocumentInitialState {
                        main: None,
                        assets: spec.assets,
                    },
                    SystemIdGenerator.generate(),
                )
                .await
                .unwrap();
            drop(handle);

            let zip_path = out_dir.join("project.cell.zip");
            pack_project_dir_to_zip(&proj_dir, &zip_path).unwrap();
            let zip_bytes = std::fs::read(&zip_path).unwrap();
            let cover_png = make_gradient_cover_png(
                spec.cover_colors.0,
                spec.cover_colors.1,
                spec.cover_colors.2,
            );
            std::fs::write(out_dir.join("cover.png"), &cover_png).unwrap();

            let manifest = serde_json::json!({
                "schema": 1,
                "id": spec.id,
                "category": spec.category,
                "title": spec.title,
                "summary": spec.summary,
                "tags": spec.tags,
                "cover": "cover.png",
                "min_engine_version": "0.1.0",
                "availability": {
                    "mode": "bundled",
                    "project_file": "project.cell.zip",
                    "sha256": sha256_hex(&zip_bytes),
                    "bytes": zip_bytes.len() as u64,
                }
            });
            std::fs::write(
                out_dir.join("template.json"),
                serde_json::to_string_pretty(&manifest).unwrap() + "\n",
            )
            .unwrap();
            template_index_items.push(format!("{}/template.json", spec.rel_dir));
        }

        let templates_index = serde_json::json!({
            "schema": 1,
            "items": template_index_items,
        });
        std::fs::write(
            content_root.join("templates/index.json"),
            serde_json::to_string_pretty(&templates_index).unwrap() + "\n",
        )
        .unwrap();

        let samples = vec![
            ItemSpec {
                rel_dir: "pbr_material_stage",
                id: "sample-pbr-material-stage",
                category: "3D",
                title: "PBR 材质与光影展示台",
                summary: "交互试玩示例：包含 UV 校验贴图与金属高光参考图，支持一键另存为个人项目。",
                tags: &["sample", "3d", "pbr"],
                cover_colors: ([20, 38, 52], [10, 16, 24], [64, 210, 190]),
                project_name: "PBR 材质与光影展示台",
                assets: vec![
                    image_asset(
                        "Textures/pbr_checker_albedo.png",
                        "PBR Checker Albedo",
                        make_checkerboard_png(128, [235, 235, 238, 255], [48, 54, 64, 255]),
                        &["pbr", "albedo"],
                    ),
                    image_asset(
                        "Textures/specular_halo.png",
                        "Specular Halo",
                        make_radial_glow_png(64, [200, 235, 255]),
                        &["pbr", "specular"],
                    ),
                ],
            },
            ItemSpec {
                rel_dir: "vfx_campfire",
                id: "sample-vfx-campfire",
                category: "Effects",
                title: "篝火特效与粒子演示",
                summary: "交互试玩示例：包含火焰核心与火星粒子贴图，适合直接体验实时特效工作流。",
                tags: &["sample", "effects", "fire"],
                cover_colors: ([58, 24, 14], [18, 10, 12], [255, 168, 52]),
                project_name: "篝火特效与粒子演示",
                assets: vec![
                    image_asset(
                        "Effects/Textures/flame_core.png",
                        "Flame Core",
                        make_radial_glow_png(64, [255, 196, 84]),
                        &["vfx", "fire"],
                    ),
                    image_asset(
                        "Effects/Textures/ember_spark.png",
                        "Ember Spark",
                        make_radial_glow_png(32, [255, 120, 40]),
                        &["vfx", "ember"],
                    ),
                ],
            },
        ];

        let mut sample_index_items = Vec::new();
        for spec in samples {
            let out_dir = content_root.join("samples").join(spec.rel_dir);
            std::fs::create_dir_all(&out_dir).unwrap();
            let proj_dir = temp.path().join(format!("{}.cell", spec.id));
            let handle = provider
                .create_document_project(
                    ProjectCreateRequest {
                        name: spec.project_name.to_owned(),
                        locator: Some(ProjectLocator::DesktopPath(proj_dir.clone())),
                    },
                    ProjectDocumentInitialState {
                        main: None,
                        assets: spec.assets,
                    },
                    SystemIdGenerator.generate(),
                )
                .await
                .unwrap();
            drop(handle);

            let zip_path = out_dir.join("project.cell.zip");
            pack_project_dir_to_zip(&proj_dir, &zip_path).unwrap();
            let zip_bytes = std::fs::read(&zip_path).unwrap();
            let cover_png = make_gradient_cover_png(
                spec.cover_colors.0,
                spec.cover_colors.1,
                spec.cover_colors.2,
            );
            std::fs::write(out_dir.join("cover.png"), &cover_png).unwrap();

            let manifest = serde_json::json!({
                "schema": 1,
                "id": spec.id,
                "category": spec.category,
                "title": spec.title,
                "summary": spec.summary,
                "tags": spec.tags,
                "cover": "cover.png",
                "min_engine_version": "0.1.0",
                "availability": {
                    "mode": "bundled",
                    "project_file": "project.cell.zip",
                    "sha256": sha256_hex(&zip_bytes),
                    "bytes": zip_bytes.len() as u64,
                }
            });
            std::fs::write(
                out_dir.join("sample.json"),
                serde_json::to_string_pretty(&manifest).unwrap() + "\n",
            )
            .unwrap();
            sample_index_items.push(format!("{}/sample.json", spec.rel_dir));
        }

        let samples_index = serde_json::json!({
            "schema": 1,
            "items": sample_index_items,
        });
        std::fs::write(
            content_root.join("samples/index.json"),
            serde_json::to_string_pretty(&samples_index).unwrap() + "\n",
        )
        .unwrap();

        // Update cell_content/manifest.json to wire templates_index and samples_index
        let root_manifest_path = content_root.join("manifest.json");
        let mut root_manifest: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&root_manifest_path).unwrap()).unwrap();
        root_manifest["templates_index"] = serde_json::json!("templates/index.json");
        root_manifest["samples_index"] = serde_json::json!("samples/index.json");
        std::fs::write(
            &root_manifest_path,
            serde_json::to_string_pretty(&root_manifest).unwrap() + "\n",
        )
        .unwrap();

        println!("Generated 4 templates and 2 samples successfully.");
    });
}
