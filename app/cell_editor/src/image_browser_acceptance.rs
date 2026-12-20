//! Opt-in native image-browser acceptance fixtures. Source files are generated outside the
//! project; author data is created only by the formal lifecycle and Project commands.

use cell_3d::asset::{
    AlphaMode, AssetData, AssetDocument, BlobSpan, Bounds, CoordinateSystem, DataBlock,
    ElementFormat, LocalId, MaterialDraft, MaterialModel, MaterialSlot, MeshPrimitive, ModelAsset,
    ModelMesh, ModelNode, PixelFormat, PixelOrigin, ResourceDraftData, ResourceImportDraft,
    TextureAsset, TextureMip, Transform, TypedStream,
};
use cell_project::{
    CandidateAssetKey, DesktopProjectStoreProvider, ImportAssetTarget, ImportBudget,
    ImportCandidateAsset, ImportCandidateBlob, ImportCandidateGraph, ProjectAccessMode,
    ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest,
    ProjectEntryRef, ProjectImportFile, ProjectLifecycleCommands, ProjectLifecycleRequest,
    ProjectLocator, ProjectResourceBlobRequest, ProjectRevision, ProjectSessionPort,
    ProjectStoreProvider,
};
use cell_storage::OperationContext;
use db::{AssetId, AssetKind, AssetPath, BlobId};
use image::{DynamicImage, ImageBuffer, ImageFormat, Rgb, Rgba, RgbaImage};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::{Cursor, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const TEXTURE_NAME: &str = "canonical-checker.celltexture";
const TEXTURE_EDGE: u32 = 256;
const RED_MATERIAL: &str = "thumb-red-rough.cellmaterial";
const BLUE_MATERIAL: &str = "thumb-blue-metal.cellmaterial";
const RED_MODEL: &str = "thumb-red-cube.cellmodel";
const BLUE_MODEL: &str = "thumb-blue-pyramid.cellmodel";
const MATERIAL_SLOT: &str = "surface";
const RED_COLOR: [f64; 4] = [0.8, 0.035, 0.025, 1.0];
const BLUE_COLOR: [f64; 4] = [0.035, 0.15, 0.8, 1.0];

struct ImportedSubjects {
    texture: AssetId,
    red_material: AssetId,
    blue_material: AssetId,
    cube: AssetId,
    pyramid: AssetId,
}

struct SourceSample {
    file: ProjectImportFile,
    width: u32,
    height: u32,
    purpose: &'static str,
}

/// Creates a new, saved, reopenable acceptance project and a separate new source directory.
/// Neither destination may exist. On failure, preserve already-created artifacts for diagnosis;
/// never remove a project or retry a publication whose result was not confirmed.
pub async fn generate(project_path: &Path, source_directory: &Path) -> Result<Value> {
    let project_path = new_path(project_path)?;
    let source_directory = new_path(source_directory)?;
    if project_path
        .extension()
        .and_then(|extension| extension.to_str())
        != Some("cell")
    {
        return Err("验收工程路径必须以 .cell 结尾".into());
    }
    if project_path.starts_with(&source_directory) || source_directory.starts_with(&project_path) {
        return Err("图片来源目录与验收工程必须彼此独立，不能嵌套".into());
    }
    if source_directory
        .ancestors()
        .any(|path| path.extension().and_then(|extension| extension.to_str()) == Some("cell"))
    {
        return Err("图片来源目录不能放入 .cell 工程目录".into());
    }

    let samples = source_samples()?;
    let mut decoded = BTreeMap::new();
    for sample in &samples {
        let preview =
            crate::image_decode::decode_image_preview(&sample.file.bytes, &sample.file.name)
                .map_err(|error| {
                    format!("生成图片 {} 未通过解码验证：{error}", sample.file.name)
                })?;
        if preview.source_size != (sample.width, sample.height) {
            return Err(format!("生成图片 {} 的尺寸与预期不一致", sample.file.name).into());
        }
        decoded.insert(sample.file.name.clone(), (preview.format, preview.note));
    }
    if samples.len() < 24 || samples.len() > 32 {
        return Err("验收图片数量必须在 24 到 32 之间".into());
    }
    std::fs::create_dir_all(project_path.parent().ok_or("缺少工程父目录")?)?;
    std::fs::create_dir_all(source_directory.parent().ok_or("缺少来源父目录")?)?;
    std::fs::create_dir(&source_directory)?;
    for sample in &samples {
        write_new(
            &source_directory.join(&sample.file.name),
            &sample.file.bytes,
        )?;
    }
    // These two names are deliberately absent from the project, for a real native picker import.
    let picker_directory = source_directory.join("picker");
    std::fs::create_dir(&picker_directory)?;
    let picker_samples = [
        encoded_sample(
            "CUA-import-transparent.png",
            pattern(768, 512, 26, true),
            ImageFormat::Png,
            "Native picker import: transparent source",
        )?,
        encoded_sample(
            "CUA-import-landscape.jpg",
            pattern(1536, 768, 27, false),
            ImageFormat::Jpeg,
            "Native picker import: image larger than the old GPU limit",
        )?,
    ];
    for sample in &picker_samples {
        write_new(
            &picker_directory.join(&sample.file.name),
            &sample.file.bytes,
        )?;
    }

    let user_state = source_directory.join("host-user-state");
    let provider = DesktopProjectStoreProvider::with_user_state_root(user_state.clone());
    let session = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Image Browser Acceptance".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()?;
    let port = session.as_ref();
    port.register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))?;
    let project = port.manifest().project_id;
    let before_revision = revision(port)?;
    let imported = require_applied(
        port.execute_command(
            ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: samples.iter().map(|sample| sample.file.clone()).collect(),
            },
            "Import image browser acceptance sources".into(),
        )
        .await?,
    )?;
    if imported.revision.value() != before_revision.value() + 1
        || imported
            .diff
            .changes
            .iter()
            .filter(|change| matches!(change, cell_project::ProjectChange::EntryCreated { .. }))
            .count()
            != samples.len()
    {
        return Err("来源图片未作为单次完整事务导入".into());
    }
    let canonical_pixels = pattern(TEXTURE_EDGE, TEXTURE_EDGE, 30, true).into_raw();
    let subjects = import_canonical_resources(port, &canonical_pixels).await?;
    let texture = subjects.texture;
    require_applied(
        port.execute_command(
            ProjectCommand::CreateCheckpoint {
                message: "Save image browser acceptance project".into(),
            },
            "Save image browser acceptance".into(),
        )
        .await?,
    )?;
    let saved_catalog = port.current_catalog()?;
    let saved_revision = revision(port)?;
    drop(session);
    drop(provider);

    let reopened_provider = DesktopProjectStoreProvider::with_user_state_root(user_state);
    let reopened = crate::project_controller::document_project::open_v3_session(
        &reopened_provider,
        ProjectLocator::DesktopPath(project_path.clone()),
        ProjectAccessMode::ReadOnly,
    )
    .await?;
    reopened.register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))?;
    let reopened_port = reopened.as_ref();
    if reopened_port.manifest().project_id != project
        || reopened_port.current_catalog()?.assets != saved_catalog.assets
        || revision(reopened_port)? != saved_revision
    {
        return Err("保存重开后验收资源身份发生变化".into());
    }
    let mut assets = Vec::with_capacity(samples.len() + 1);
    for sample in &samples {
        let asset = saved_catalog
            .asset_by_path(&AssetPath::new(&sample.file.name)?)
            .ok_or("保存重开缺少来源图片")?;
        if asset.kind != AssetKind::Image {
            return Err(format!("来源图片 {} 未归类为 Image", sample.file.name).into());
        }
        let bytes = read_block(
            reopened_port,
            asset.id,
            "content",
            sample.file.bytes.len() as u64,
        )
        .await?;
        if bytes != sample.file.bytes {
            return Err(format!("保存重开后来源图片 {} 字节变化", sample.file.name).into());
        }
        let (format, note) = &decoded[&sample.file.name];
        assets.push(json!({
            "name": sample.file.name, "asset_id": asset.id, "asset_revision": asset.current_revision,
            "kind": "Image", "source_path": source_directory.join(&sample.file.name),
            "width": sample.width, "height": sample.height, "format": format,
            "preview_note": note, "purpose": sample.purpose, "source_bytes": sample.file.bytes.len(),
        }));
    }
    verify_canonical_texture(reopened_port, texture, &canonical_pixels).await?;
    assets.push(json!({
        "name": TEXTURE_NAME, "asset_id": texture, "kind": "Texture",
        "asset_revision": saved_catalog.assets[&texture].current_revision,
        "width": TEXTURE_EDGE, "height": TEXTURE_EDGE,
        "purpose": "Canonical descriptor plus pixels/0; checkerboard alpha preview",
    }));
    let asset_thumb_subjects = verify_thumbnail_subjects(reopened_port, &subjects).await?;
    if revision(reopened_port)? != saved_revision
        || reopened_port.current_catalog()?.assets != saved_catalog.assets
    {
        return Err("只读验收读取意外改变项目".into());
    }
    let report = json!({
        "project_path": project_path, "project_id": project, "project_name": "Image Browser Acceptance",
        "project_revision": saved_revision, "source_directory": source_directory,
        "images_imported_in_one_transaction": samples.len(), "asset_count": assets.len(), "assets": assets,
        "assetThumbSubjects": asset_thumb_subjects,
        "total_project_assets": saved_catalog.assets.len(),
        "asset_thumbnail_checks": {
            "single_resource_graph": "passed", "material_parameters_after_reopen": "passed",
            "model_shape_normals_uv_tangents_after_reopen": "passed", "model_material_identity": "passed",
            "idle_gpu_rendering": "pending", "computer_use": "pending",
        },
        "asset_thumbnail_expected_visual": "Idle Project Browser thumbnails show a rough red PBR sphere, a glossy blue metallic PBR sphere, an actual red cube, and an actual tall blue square pyramid. No author Scene is created.",
        "picker_sources": picker_samples.iter().map(|sample| json!({
            "path": picker_directory.join(&sample.file.name), "name": sample.file.name,
            "width": sample.width, "height": sample.height, "already_imported": false,
        })).collect::<Vec<_>>(),
        "checks": {
            "source_decode_and_dimensions": "passed", "formal_lifecycle_create": "passed",
            "single_batch_import": "passed", "canonical_texture_graph": "passed",
            "checkpoint_and_read_only_reopen": "passed", "source_bytes_and_asset_identity": "passed",
            "computer_use": "pending", "gpu_pixels": "pending",
        },
        "expected_visual": "Project Browser shows 29 distinct real image thumbnails plus a canonical Texture. Open 00 PNG or 01 JPEG for large-image rendering; 02 PNG tests transparency. Maximize Browser to show over 16 thumbnails. Import both picker sources through the real file dialog.",
    });
    drop(reopened);
    drop(reopened_provider);
    write_new(
        &source_directory.join("acceptance.json"),
        &serde_json::to_vec_pretty(&report)?,
    )?;
    Ok(report)
}

fn source_samples() -> Result<Vec<SourceSample>> {
    let mut samples = vec![
        encoded_sample(
            "00-landscape-1536.png",
            pattern(1536, 768, 0, false),
            ImageFormat::Png,
            "Large PNG above former 512-edge GPU limit",
        )?,
        encoded_sample(
            "01-landscape-2048.jpg",
            pattern(2048, 1024, 1, false),
            ImageFormat::Jpeg,
            "Large JPEG fit, 100%, zoom and pan",
        )?,
        encoded_sample(
            "02-transparent.png",
            pattern(768, 512, 2, true),
            ImageFormat::Png,
            "Opaque center, partial-alpha ring and fully transparent corners",
        )?,
    ];
    for (index, name, format) in [
        (3, "03-checker.tga", ImageFormat::Tga),
        (4, "04-checker.bmp", ImageFormat::Bmp),
        (5, "05-checker.webp", ImageFormat::WebP),
        (6, "06-checker.gif", ImageFormat::Gif),
        (7, "07-checker.tiff", ImageFormat::Tiff),
    ] {
        samples.push(encoded_sample(
            name,
            pattern(256, 192, index, false),
            format,
            "Common source image format",
        )?);
    }
    let hdr_pixels: Vec<_> = pattern(256, 128, 8, false)
        .pixels()
        .map(|pixel| {
            Rgb([
                pixel[0] as f32 / 64.0,
                pixel[1] as f32 / 64.0,
                pixel[2] as f32 / 64.0,
            ])
        })
        .collect();
    let mut hdr = Vec::new();
    image::codecs::hdr::HdrEncoder::new(&mut hdr).encode(&hdr_pixels, 256, 128)?;
    samples.push(SourceSample {
        file: ProjectImportFile {
            name: "08-linear-studio.hdr".into(),
            bytes: hdr,
        },
        width: 256,
        height: 128,
        purpose: "HDR values exceed 1; explicit display mapping",
    });
    let exr_source = pattern(256, 128, 9, true);
    let exr = ImageBuffer::from_fn(256, 128, |x, y| {
        let pixel = exr_source.get_pixel(x, y);
        Rgba([
            pixel[0] as f32 / 64.0,
            pixel[1] as f32 / 64.0,
            pixel[2] as f32 / 64.0,
            pixel[3] as f32 / 255.0,
        ])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba32F(exr).write_to(&mut bytes, ImageFormat::OpenExr)?;
    samples.push(SourceSample {
        file: ProjectImportFile {
            name: "09-linear-alpha.exr".into(),
            bytes: bytes.into_inner(),
        },
        width: 256,
        height: 128,
        purpose: "Floating-point RGB and alpha with explicit display mapping",
    });
    for (name, seed, encode) in [
        ("10-rgba.dds", 10, encode_dds as fn(&RgbaImage) -> Vec<u8>),
        ("11-rgba.ktx", 11, encode_ktx1),
        ("12-rgba.ktx2", 12, encode_ktx2),
    ] {
        samples.push(SourceSample {
            file: ProjectImportFile {
                name: name.into(),
                bytes: encode(&pattern(128, 96, seed, false)),
            },
            width: 128,
            height: 96,
            purpose: "Two-dimensional RGBA8 texture container",
        });
    }
    for index in 0..16 {
        samples.push(encoded_sample(
            &format!("tile-{:02}.png", index + 1),
            pattern(256, 192, index + 13, false),
            ImageFormat::Png,
            "Distinct thumbnail for more-than-16-texture GPU residency",
        )?);
    }
    Ok(samples)
}

fn encoded_sample(
    name: &str,
    pixels: RgbaImage,
    format: ImageFormat,
    purpose: &'static str,
) -> Result<SourceSample> {
    let (width, height) = pixels.dimensions();
    let image = DynamicImage::ImageRgba8(pixels);
    let image = if matches!(format, ImageFormat::Jpeg | ImageFormat::Gif) {
        DynamicImage::ImageRgb8(image.to_rgb8())
    } else {
        image
    };
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, format)?;
    Ok(SourceSample {
        file: ProjectImportFile {
            name: name.into(),
            bytes: bytes.into_inner(),
        },
        width,
        height,
        purpose,
    })
}

fn pattern(width: u32, height: u32, seed: u32, transparent: bool) -> RgbaImage {
    let palette = [
        [235_u32, 69, 87],
        [27, 173, 234],
        [252, 181, 47],
        [115, 90, 228],
        [42, 201, 146],
        [236, 96, 196],
        [87, 172, 214],
        [242, 130, 55],
    ];
    let first = palette[(seed % 8) as usize];
    let second = palette[((seed / 8 + seed + 3) % 8) as usize];
    ImageBuffer::from_fn(width, height, |x, y| {
        let checker = ((x / (16 + seed % 5 * 8)) + (y / (16 + seed % 3 * 8))) % 2;
        let selected = if checker == 0 { first } else { second };
        let nx = x as f32 / width as f32 - 0.5;
        let ny = y as f32 / height as f32 - 0.5;
        let distance = (nx * nx + ny * ny).sqrt();
        let alpha = if !transparent || distance < 0.24 {
            255
        } else if distance < 0.4 {
            96
        } else {
            0
        };
        let mut color = [0_u8; 4];
        for channel in 0..3 {
            color[channel] =
                ((selected[channel] * 3 + 255 * x / width + 80 * y / height) / 5) as u8;
        }
        // Distinct center disk and corner markers make rotation/orientation visible.
        if distance < 0.17 {
            color[..3].copy_from_slice(&[242, (45 + seed * 7 % 190) as u8, 38]);
        }
        if x < width / 10 && y < height / 5 {
            color[..3].copy_from_slice(&[250, 250, 250]);
        }
        if x > width * 9 / 10 && y > height * 4 / 5 {
            color[..3].copy_from_slice(&[15, 22, 34]);
        }
        color[3] = alpha;
        Rgba(color)
    })
}

// Small, standard RGBA8 wire writers; payloads are the same caller-owned visible pattern.
fn encode_dds(image: &RgbaImage) -> Vec<u8> {
    let mut file = vec![0; 128];
    file[..4].copy_from_slice(b"DDS ");
    for (offset, value) in [
        (4, 124),
        (8, 0x100f),
        (12, image.height()),
        (16, image.width()),
        (20, image.width() * 4),
        (28, 1),
        (76, 32),
        (80, 0x41),
        (88, 32),
        (92, 0xff),
        (96, 0xff00),
        (100, 0xff0000),
        (104, 0xff000000),
        (108, 0x1000),
    ] {
        put_u32(&mut file, offset, value);
    }
    file.extend_from_slice(image.as_raw());
    file
}

fn orientation_metadata(value: &str) -> Vec<u8> {
    let entry = format!("KTXorientation\0{value}\0");
    let mut bytes = (entry.len() as u32).to_le_bytes().to_vec();
    bytes.extend_from_slice(entry.as_bytes());
    while bytes.len() % 4 != 0 {
        bytes.push(0);
    }
    bytes
}

fn encode_ktx1(image: &RgbaImage) -> Vec<u8> {
    let metadata = orientation_metadata("S=r,T=d");
    let mut file = b"\xabKTX 11\xbb\r\n\x1a\n".to_vec();
    for word in [
        0x04030201,
        0x1401,
        1,
        0x1908,
        0x8058,
        0x1908,
        image.width(),
        image.height(),
        0,
        0,
        1,
        1,
        metadata.len() as u32,
    ] {
        file.extend_from_slice(&word.to_le_bytes());
    }
    file.extend(metadata);
    file.extend_from_slice(&(image.as_raw().len() as u32).to_le_bytes());
    file.extend_from_slice(image.as_raw());
    file
}

fn encode_ktx2(image: &RgbaImage) -> Vec<u8> {
    // Khronos basic DFD: four UNORM8 channels, BT.709 primaries, linear transfer, straight alpha.
    let dfd: Vec<_> = [
        92_u32, 0, 0x00580002, 0x00010101, 0, 4, 0, 0x00070000, 0, 0, 255, 0x01070008, 0, 0, 255,
        0x02070010, 0, 0, 255, 0x0f070018, 0, 0, 255,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let metadata = orientation_metadata("rd");
    let mut file = vec![0; 104];
    file[..12].copy_from_slice(b"\xabKTX 20\xbb\r\n\x1a\n");
    for (offset, value) in [
        (12, 37),
        (16, 1),
        (20, image.width()),
        (24, image.height()),
        (36, 1),
        (40, 1),
        (48, 104),
        (52, dfd.len() as u32),
        (56, 104 + dfd.len() as u32),
        (60, metadata.len() as u32),
    ] {
        put_u32(&mut file, offset, value);
    }
    file.extend(dfd);
    file.extend(metadata);
    while file.len() % 4 != 0 {
        file.push(0);
    }
    let offset = file.len() as u64;
    for (index, value) in [
        (80, offset),
        (88, image.as_raw().len() as u64),
        (96, image.as_raw().len() as u64),
    ] {
        file[index..index + 8].copy_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(image.as_raw());
    file
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

async fn import_canonical_resources(
    port: &dyn ProjectSessionPort,
    pixels: &[u8],
) -> Result<ImportedSubjects> {
    let (cube, cube_bytes) = model_geometry(false)?;
    let (pyramid, pyramid_bytes) = model_geometry(true)?;
    let expected_revision = revision(port)?;
    let run = port
        .begin_import(
            ImportBudget {
                chunk_bytes: pixels.len() as u64,
                total_bytes: (pixels.len() + cube_bytes.len() + pyramid_bytes.len()) as u64,
                chunks: 3,
            },
            expected_revision,
            OperationContext::default(),
        )
        .await?;
    let result: Result<ImportedSubjects> = async {
        let staged = port
            .stage_import_blob(&run, pixels, OperationContext::default())
            .await?;
        let role = "pixels/0";
        let texture = TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: role.into(),
                blob: staged.blob_id(),
                len: staged.len(),
            }],
            mips: vec![TextureMip {
                width: TEXTURE_EDGE,
                height: TEXTURE_EDGE,
                chunks: vec![BlobSpan {
                    role: role.into(),
                    offset: 0,
                    len: staged.len(),
                }],
            }],
        };
        let texture_key = CandidateAssetKey::new("canonical-image-fixture")?;
        let mut graph = ImportCandidateGraph {
            assets: vec![ImportCandidateAsset {
                key: texture_key.clone(),
                kind: AssetKind::Texture,
                path: AssetPath::new(TEXTURE_NAME)?,
                display_name: TEXTURE_NAME.into(),
                tags: BTreeSet::new(),
                document: ResourceImportDraft::new(ResourceDraftData::Texture(texture)).encode()?,
                blobs: vec![ImportCandidateBlob {
                    role: role.into(),
                    blob: staged,
                }],
                bindings: BTreeMap::new(),
            }],
            ..Default::default()
        };
        for (name, color, metallic, roughness) in [
            (RED_MATERIAL, RED_COLOR, 0.0, 0.85),
            (BLUE_MATERIAL, BLUE_COLOR, 1.0, 0.16),
        ] {
            graph.assets.push(ImportCandidateAsset {
                key: CandidateAssetKey::new(name)?,
                kind: AssetKind::Material,
                path: AssetPath::new(name)?,
                display_name: name.into(),
                tags: BTreeSet::new(),
                document: ResourceImportDraft::new(ResourceDraftData::Material(MaterialDraft {
                    model: MaterialModel::Pbr {
                        base_color: color,
                        metallic,
                        roughness,
                        emissive: [0.0; 3],
                        normal_scale: 1.0,
                        occlusion_strength: 1.0,
                        extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
                    },
                    alpha: AlphaMode::Opaque,
                    double_sided: false,
                    textures: Vec::new(),
                }))
                .encode()?,
                blobs: Vec::new(),
                bindings: BTreeMap::new(),
            });
        }
        for (name, material, model, bytes) in [
            (RED_MODEL, RED_MATERIAL, cube, cube_bytes),
            (BLUE_MODEL, BLUE_MATERIAL, pyramid, pyramid_bytes),
        ] {
            let staged = port
                .stage_import_blob(&run, &bytes, OperationContext::default())
                .await?;
            if staged.blob_id() != model.blocks[0].blob || staged.len() != model.blocks[0].len {
                return Err("生成模型的几何块与已暂存数据不一致".into());
            }
            graph.assets.push(ImportCandidateAsset {
                key: CandidateAssetKey::new(name)?,
                kind: AssetKind::Model,
                path: AssetPath::new(name)?,
                display_name: name.into(),
                tags: BTreeSet::new(),
                document: ResourceImportDraft::new(ResourceDraftData::Model(model)).encode()?,
                blobs: vec![ImportCandidateBlob {
                    role: "geometry".into(),
                    blob: staged,
                }],
                bindings: BTreeMap::from([(
                    MATERIAL_SLOT.into(),
                    ImportAssetTarget::candidate(CandidateAssetKey::new(material)?),
                )]),
            });
        }
        let seal = port.seal_import(&run, OperationContext::default()).await?;
        let prepared = port
            .prepare_import_graph(
                seal,
                graph,
                ProjectEntryRef::Project {
                    id: port.manifest().project_id,
                },
                "Create canonical Texture, two PBR Materials and two Model shapes".into(),
                expected_revision,
                OperationContext::default(),
            )
            .await?;
        if prepared.preview().expected_revision != expected_revision
            || prepared
                .preview()
                .changes
                .iter()
                .filter(|change| matches!(change, cell_project::ProjectChange::EntryCreated { .. }))
                .count()
                != 5
        {
            return Err("规范资源未准备为单次完整五资源事务".into());
        }
        let identity = |key: &CandidateAssetKey| -> Result<AssetId> {
            Ok(prepared
                .preview()
                .imported_assets
                .get(key)
                .ok_or("规范资源候选身份缺失")?
                .asset)
        };
        let subjects = ImportedSubjects {
            texture: identity(&texture_key)?,
            red_material: identity(&CandidateAssetKey::new(RED_MATERIAL)?)?,
            blue_material: identity(&CandidateAssetKey::new(BLUE_MATERIAL)?)?,
            cube: identity(&CandidateAssetKey::new(RED_MODEL)?)?,
            pyramid: identity(&CandidateAssetKey::new(BLUE_MODEL)?)?,
        };
        require_applied(port.apply_prepared(prepared).await?)?;
        Ok(subjects)
    }
    .await;
    match result {
        Ok(subjects) => Ok(subjects),
        Err(error) => {
            if let Err(cleanup) = port.cancel_import(&run, OperationContext::default()).await {
                return Err(format!("{error}; 规范资源暂存清理失败：{cleanup}").into());
            }
            Err(error)
        }
    }
}

/// Separate CCW triangles retain flat face normals. Each triangle has a UV basis and a tangent
/// derived from the U edge, so the fixture is also a valid lit Model rather than a silhouette.
fn model_geometry(pyramid: bool) -> Result<(ModelAsset, Vec<u8>)> {
    let mut triangles = Vec::new();
    if pyramid {
        let s = 0.65;
        let a = [-s, -1.5, s];
        let b = [s, -1.5, s];
        let c = [s, -1.5, -s];
        let d = [-s, -1.5, -s];
        let top = [0.0, 1.5, 0.0];
        triangles.extend([[a, b, top], [b, c, top], [c, d, top], [d, a, top]]);
        push_quad(&mut triangles, [d, c, b, a]);
    } else {
        let s = 0.8;
        for quad in [
            [[-s, -s, s], [s, -s, s], [s, s, s], [-s, s, s]],
            [[s, -s, -s], [-s, -s, -s], [-s, s, -s], [s, s, -s]],
            [[s, -s, s], [s, -s, -s], [s, s, -s], [s, s, s]],
            [[-s, -s, -s], [-s, -s, s], [-s, s, s], [-s, s, -s]],
            [[-s, s, s], [s, s, s], [s, s, -s], [-s, s, -s]],
            [[-s, -s, -s], [s, -s, -s], [s, -s, s], [-s, -s, s]],
        ] {
            push_quad(&mut triangles, quad);
        }
    }
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut tangents = Vec::new();
    let mut texcoords = Vec::new();
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for triangle in &triangles {
        let u = subtract(triangle[1], triangle[0]);
        let v = subtract(triangle[2], triangle[0]);
        let normal = normalize(cross(u, v));
        let tangent = normalize(u);
        for (point, uv) in triangle
            .iter()
            .zip([[0.0_f32, 0.0], [1.0, 0.0], [0.0, 1.0]])
        {
            positions.extend_from_slice(point);
            normals.extend_from_slice(&normal);
            tangents.extend_from_slice(&[tangent[0], tangent[1], tangent[2], 1.0]);
            texcoords.extend_from_slice(&uv);
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis] as f64);
                max[axis] = max[axis].max(point[axis] as f64);
            }
        }
    }
    let mut bytes = Vec::new();
    let positions = float_stream(&mut bytes, ElementFormat::F32x3, positions);
    let normals = float_stream(&mut bytes, ElementFormat::F32x3, normals);
    let tangents = float_stream(&mut bytes, ElementFormat::F32x4, tangents);
    let texcoords = float_stream(&mut bytes, ElementFormat::F32x2, texcoords);
    let indices = packed_stream(
        &mut bytes,
        ElementFormat::U32,
        (0..triangles.len() as u32 * 3)
            .flat_map(u32::to_le_bytes)
            .collect(),
    );
    let mesh = LocalId::new("mesh")?;
    let slot = LocalId::new(MATERIAL_SLOT)?;
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: LocalId::new("node")?,
            name: if pyramid {
                "Tall square pyramid"
            } else {
                "Cube"
            }
            .into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(mesh.clone()),
        }],
        meshes: vec![ModelMesh {
            id: mesh,
            primitives: vec![MeshPrimitive {
                id: LocalId::new("primitive")?,
                positions,
                normals: Some(normals),
                tangents: Some(tangents),
                texcoords: vec![texcoords],
                colors: None,
                joints: None,
                weights: None,
                indices,
                material_slot: Some(slot.clone()),
                bounds: Bounds { min, max },
            }],
        }],
        material_slots: vec![MaterialSlot {
            id: slot,
            material: None,
        }],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    model.validate()?;
    AssetDocument::new(AssetData::Model(model.clone())).validate_blob("geometry", &bytes)?;
    Ok((model, bytes))
}

fn push_quad(triangles: &mut Vec<[[f32; 3]; 3]>, quad: [[f32; 3]; 4]) {
    triangles.extend([[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]]);
}

fn subtract(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(value: [f32; 3]) -> [f32; 3] {
    let length = value
        .iter()
        .map(|component| component * component)
        .sum::<f32>()
        .sqrt();
    value.map(|component| component / length)
}

fn float_stream(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<f32>) -> TypedStream {
    packed_stream(
        bytes,
        format,
        values.into_iter().flat_map(f32::to_le_bytes).collect(),
    )
}

fn packed_stream(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<u8>) -> TypedStream {
    let offset = bytes.len() as u64;
    let len = values.len() as u64;
    bytes.extend(values);
    TypedStream {
        format,
        count: len / format.size(),
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "geometry".into(),
            offset,
            len,
        }],
    }
}

async fn verify_thumbnail_subjects(
    port: &dyn ProjectSessionPort,
    subjects: &ImportedSubjects,
) -> Result<Vec<Value>> {
    let mut metadata = Vec::new();
    let catalog = port.current_catalog()?;
    for (asset, name, color, metallic, roughness, expected_color) in [
        (
            subjects.red_material,
            RED_MATERIAL,
            RED_COLOR,
            0.0,
            0.85,
            "red",
        ),
        (
            subjects.blue_material,
            BLUE_MATERIAL,
            BLUE_COLOR,
            1.0,
            0.16,
            "blue",
        ),
    ] {
        let descriptor = read_block(port, asset, "content", 1024 * 1024).await?;
        let AssetData::Material(material) = AssetDocument::decode(&descriptor)?.data else {
            return Err("材质缩略图验收资源缺少Material正文".into());
        };
        let MaterialModel::Pbr {
            base_color,
            metallic: actual_metallic,
            roughness: actual_roughness,
            ..
        } = material.model
        else {
            return Err("验收材质未保持PBR模型".into());
        };
        if base_color != color
            || actual_metallic != metallic
            || actual_roughness != roughness
            || material.alpha != AlphaMode::Opaque
            || !material.textures.is_empty()
        {
            return Err("PBR验收材质的参数在重开后变化".into());
        }
        metadata.push(json!({
            "name": name, "asset_id": asset, "asset_revision": catalog.assets[&asset].current_revision,
            "kind": "Material", "preview_shape": "sphere", "expected_color": expected_color,
            "base_color": color, "metallic": metallic, "roughness": roughness,
        }));
    }
    for (asset, name, material_asset, pyramid) in [
        (subjects.cube, RED_MODEL, subjects.red_material, false),
        (subjects.pyramid, BLUE_MODEL, subjects.blue_material, true),
    ] {
        let descriptor = read_block(port, asset, "content", 1024 * 1024).await?;
        let AssetData::Model(model) = AssetDocument::decode(&descriptor)?.data else {
            return Err("模型缩略图验收资源缺少Model正文".into());
        };
        if model.material_slots.len() != 1
            || model.material_slots[0].id.as_str() != MATERIAL_SLOT
            || model.material_slots[0]
                .material
                .is_none_or(|reference| reference.asset != material_asset)
        {
            return Err("验收模型未引用本批对应PBR材质".into());
        }
        let bytes = read_block(port, asset, "geometry", 1024 * 1024).await?;
        let blob = BlobId::for_bytes(&bytes);
        let primitive =
            model.decode_primitive(&LocalId::new("primitive")?, 1024 * 1024, |block| {
                (block.blob == blob).then_some(bytes.as_slice())
            })?;
        verify_model_shape(&primitive, pyramid)?;
        let bounds = model.meshes[0].primitives[0].bounds;
        metadata.push(json!({
            "name": name, "asset_id": asset, "asset_revision": catalog.assets[&asset].current_revision,
            "kind": "Model", "material_asset_id": material_asset,
            "expected_shape": if pyramid { "tall square pyramid" } else { "cube" },
            "expected_color": if pyramid { "blue" } else { "red" },
            "bounds": { "min": bounds.min, "max": bounds.max },
            "triangle_count": primitive.indices.len() / 3,
            "normals_uv_tangents_verified": true,
        }));
    }
    Ok(metadata)
}

fn verify_model_shape(primitive: &cell_3d::asset::DecodedPrimitive, pyramid: bool) -> Result<()> {
    let unique: BTreeSet<_> = primitive
        .positions
        .iter()
        .map(|point| point.map(f32::to_bits))
        .collect();
    let normals = primitive.normals.as_ref().ok_or("验收模型缺少法线")?;
    let tangents = primitive.tangents.as_ref().ok_or("验收模型缺少切线")?;
    if unique.len() != if pyramid { 5 } else { 8 }
        || primitive.indices.len() != if pyramid { 18 } else { 36 }
        || primitive.texcoords.len() != 1
        || normals.len() != primitive.positions.len()
        || tangents.len() != primitive.positions.len()
    {
        return Err("验收模型形体或属性数量错误".into());
    }
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for point in &primitive.positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let expected = if pyramid {
        [1.3, 3.0, 1.3]
    } else {
        [1.6, 1.6, 1.6]
    };
    if (0..3).any(|axis| (max[axis] - min[axis] - expected[axis]).abs() > 1e-5) {
        return Err("验收模型包围盒未保留立方体/高瘦棱锥比例".into());
    }
    for triangle in primitive.indices.chunks_exact(3) {
        let a = primitive.positions[triangle[0] as usize];
        let b = primitive.positions[triangle[1] as usize];
        let c = primitive.positions[triangle[2] as usize];
        let face = normalize(cross(subtract(b, a), subtract(c, a)));
        for &index in triangle {
            let normal = normals[index as usize];
            let tangent = tangents[index as usize];
            let alignment: f32 = (0..3).map(|axis| normal[axis] * face[axis]).sum();
            let orthogonal: f32 = (0..3).map(|axis| normal[axis] * tangent[axis]).sum();
            if alignment < 0.999 || orthogonal.abs() > 1e-5 {
                return Err("验收模型CCW法线或切线方向错误".into());
            }
        }
    }
    Ok(())
}

async fn verify_canonical_texture(
    port: &dyn ProjectSessionPort,
    asset: AssetId,
    expected: &[u8],
) -> Result<()> {
    let descriptor = read_block(port, asset, "content", 1024 * 1024).await?;
    let AssetData::Texture(texture) = AssetDocument::decode(&descriptor)?.data else {
        return Err("Cell Texture正文不是Texture描述".into());
    };
    let pixels = read_block(port, asset, "pixels/0", expected.len() as u64).await?;
    if pixels != expected {
        return Err("Cell Texture像素重开后不一致".into());
    }
    let blob = BlobId::for_bytes(&pixels);
    let mips = texture.decode_mips(expected.len() as u64, |block| {
        (block.blob == blob).then_some(pixels.as_slice())
    })?;
    if mips.len() != 1
        || mips[0].width != TEXTURE_EDGE
        || mips[0].height != TEXTURE_EDGE
        || mips[0].rgba8 != expected
    {
        return Err("Cell Texture规范mip解码验证失败".into());
    }
    Ok(())
}

async fn read_block(
    port: &dyn ProjectSessionPort,
    asset: AssetId,
    role: &str,
    max_bytes: u64,
) -> Result<Vec<u8>> {
    let catalog = port.current_catalog()?;
    let asset_revision = catalog
        .assets
        .get(&asset)
        .and_then(|record| record.current_revision)
        .ok_or("资源没有保存版本")?;
    Ok(port
        .read_resource_blob(
            ProjectResourceBlobRequest {
                project: port.manifest().project_id,
                asset,
                revision: asset_revision,
                role: role.into(),
                max_bytes,
                expected_project_revision: Some(revision(port)?),
            },
            OperationContext::default().with_budget(max_bytes),
        )
        .await?
        .bytes)
}

fn revision(port: &dyn ProjectSessionPort) -> Result<ProjectRevision> {
    Ok(ProjectRevision::new(
        port.current_explorer_snapshot()?.generation,
    ))
}

fn require_applied(result: ProjectCommandResult) -> Result<ProjectCommandResult> {
    if result.status == ProjectCommandStatus::Applied {
        Ok(result)
    } else {
        Err(format!(
            "验收命令未应用：{:?}: {:?}",
            result.status, result.diagnostics
        )
        .into())
    }
}

fn new_path(path: &Path) -> Result<PathBuf> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err("请选择明确的新绝对路径或不含 .. 的相对路径".into());
    }
    let absolute = std::path::absolute(path)?;
    if absolute.symlink_metadata().is_ok() {
        return Err(format!("保留已有路径，请选择新位置：{}", absolute.display()).into());
    }
    // Resolve existing ancestors without creating or following a new destination entry.
    let ancestor = absolute
        .ancestors()
        .skip(1)
        .find(|path| path.exists())
        .ok_or("找不到有效的父目录")?;
    let canonical = ancestor
        .canonicalize()?
        .join(absolute.strip_prefix(ancestor)?);
    Ok(canonical)
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_models_retain_distinct_shapes_and_valid_lit_attributes() {
        for pyramid in [false, true] {
            let (model, bytes) = model_geometry(pyramid).unwrap();
            let blob = BlobId::for_bytes(&bytes);
            let primitive = model
                .decode_primitive(&LocalId::new("primitive").unwrap(), 1024 * 1024, |block| {
                    (block.blob == blob).then_some(bytes.as_slice())
                })
                .unwrap();
            verify_model_shape(&primitive, pyramid).unwrap();
        }
    }

    #[test]
    fn fixture_sources_decode_with_distinct_thumbnails_and_large_dimensions() {
        let samples = source_samples().unwrap();
        assert_eq!(samples.len(), 29);
        let mut thumbnails = BTreeSet::new();
        for sample in samples {
            let decoded =
                crate::image_decode::decode_image_preview(&sample.file.bytes, &sample.file.name)
                    .unwrap_or_else(|error| panic!("{}: {error}", sample.file.name));
            assert_eq!(decoded.source_size, (sample.width, sample.height));
            thumbnails.insert(BlobId::for_bytes(&decoded.thumbnail.pixels));
        }
        assert_eq!(
            thumbnails.len(),
            29,
            "each tile has visibly distinct source pixels"
        );
    }
}
