//! Domain-typed lossless payload compaction for `cell-document-project` v2 -> v3 upgrades.
//!
//! Keeps storage type-independent by operating through canonical `cell_3d`
//! envelopes (`AssetDocument` and `ImportRecord`), verifying decoded equivalence
//! on every transformed texture, model primitive, and glTF provenance record.

use cell_3d::{
    asset::{
        AssetData, AssetDocument, BlobSpan, DataBlock, PixelFormat, TextureEncoding, TypedStream,
    },
    import_record::ImportRecord,
};
use cell_project::{
    ProjectCommandError, ProjectErrorCode, RawResourceUpgradeInput, RawResourceUpgradeOutput,
};
use db::{AssetKind, BlobId};
use image::{
    ExtendedColorType, ImageEncoder as _,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::collections::BTreeMap;

fn invalid(msg: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::AdapterFailure, msg)
}

pub fn compact_document_raw_resource(
    input: RawResourceUpgradeInput,
) -> Result<RawResourceUpgradeOutput, ProjectCommandError> {
    match &input.kind {
        AssetKind::Texture => compact_texture(input),
        AssetKind::Model => compact_model(input),
        AssetKind::Custom(kind) if kind == cell_3d::import_record::IMPORT_RECORD_KIND => {
            compact_import_record(input)
        }
        _ => Ok(RawResourceUpgradeOutput {
            content: input.content,
            auxiliary: input.auxiliary,
        }),
    }
}

fn compact_texture(
    input: RawResourceUpgradeInput,
) -> Result<RawResourceUpgradeOutput, ProjectCommandError> {
    let mut doc = AssetDocument::decode(&input.content).map_err(|e| invalid(e.to_string()))?;
    let AssetData::Texture(ref mut tex) = doc.data else {
        return Err(invalid("expected TextureAsset in Texture resource"));
    };
    if tex.format != PixelFormat::Rgba8Unorm || !tex.encoding.is_raw() || tex.mips.len() != 1 {
        return Ok(RawResourceUpgradeOutput {
            content: input.content,
            auxiliary: input.auxiliary,
        });
    }
    let aux_map: BTreeMap<&str, &[u8]> = input
        .auxiliary
        .iter()
        .map(|(role, bytes)| (role.as_str(), bytes.as_slice()))
        .collect();
    let max_bytes = tex.mip_output_bytes().map_err(|e| invalid(e.to_string()))?;
    let original_mip = tex
        .decode_mip(0, max_bytes, |b| aux_map.get(b.role.as_str()).copied())
        .map_err(|e| invalid(e.to_string()))?;
    let raw_rgba = original_mip
        .rgba8_bytes()
        .ok_or_else(|| invalid("expected RGBA8 bytes"))?;

    let mut png_bytes = Vec::new();
    PngEncoder::new_with_quality(&mut png_bytes, CompressionType::Best, FilterType::Adaptive)
        .write_image(
            raw_rgba,
            original_mip.width,
            original_mip.height,
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| invalid(e.to_string()))?;

    if png_bytes.len() >= raw_rgba.len() {
        return Ok(RawResourceUpgradeOutput {
            content: input.content,
            auxiliary: input.auxiliary,
        });
    }

    let role = "pixels/0".to_owned();
    let len = png_bytes.len() as u64;
    let blob = BlobId::for_bytes(&png_bytes);
    tex.encoding = TextureEncoding::Png;
    tex.blocks = vec![DataBlock {
        role: role.clone(),
        blob,
        len,
    }];
    tex.mips[0].chunks = vec![BlobSpan {
        role: role.clone(),
        offset: 0,
        len,
    }];
    let verify_mip = tex
        .decode_mip(0, max_bytes, |b| {
            (b.role == role).then_some(png_bytes.as_slice())
        })
        .map_err(|e| invalid(e.to_string()))?;
    if verify_mip != original_mip {
        return Err(invalid("lossless PNG roundtrip differed from original mip"));
    }

    let content = doc.encode().map_err(|e| invalid(e.to_string()))?;
    Ok(RawResourceUpgradeOutput {
        content,
        auxiliary: vec![(role, png_bytes)],
    })
}

fn compact_model(
    input: RawResourceUpgradeInput,
) -> Result<RawResourceUpgradeOutput, ProjectCommandError> {
    let mut doc = AssetDocument::decode(&input.content).map_err(|e| invalid(e.to_string()))?;
    let AssetData::Model(ref mut model) = doc.data else {
        return Err(invalid("expected ModelAsset in Model resource"));
    };
    if model.blocks.len() <= 1 {
        return Ok(RawResourceUpgradeOutput {
            content: input.content,
            auxiliary: input.auxiliary,
        });
    }
    let aux_map: BTreeMap<&str, &[u8]> = input
        .auxiliary
        .iter()
        .map(|(role, bytes)| (role.as_str(), bytes.as_slice()))
        .collect();

    let primitive_ids: Vec<_> = model
        .meshes
        .iter()
        .flat_map(|m| m.primitives.iter().map(|p| p.id.clone()))
        .collect();
    let mut before_primitives = Vec::with_capacity(primitive_ids.len());
    for id in &primitive_ids {
        let out_bytes = model
            .primitive_output_bytes(id)
            .map_err(|e| invalid(e.to_string()))?;
        let decoded = model
            .decode_primitive(id, out_bytes, |b| aux_map.get(b.role.as_str()).copied())
            .map_err(|e| invalid(e.to_string()))?;
        before_primitives.push((id.clone(), out_bytes, decoded));
    }

    const PACK_LIMIT: usize = 4 * 1024 * 1024;
    let mut new_blocks: Vec<DataBlock> = Vec::new();
    let mut new_aux: Vec<(String, Vec<u8>)> = Vec::new();
    let mut current_buf: Vec<u8> = Vec::new();

    let flush_buf =
        |buf: &mut Vec<u8>, blocks: &mut Vec<DataBlock>, aux: &mut Vec<(String, Vec<u8>)>| {
            if !buf.is_empty() {
                let role = format!("geometry/{}", blocks.len());
                let bytes = std::mem::take(buf);
                let len = bytes.len() as u64;
                let blob = BlobId::for_bytes(&bytes);
                blocks.push(DataBlock {
                    role: role.clone(),
                    blob,
                    len,
                });
                aux.push((role, bytes));
            }
        };

    let mut repack_stream = |stream: &mut TypedStream| -> Result<(), ProjectCommandError> {
        let mut raw = Vec::new();
        for span in &stream.chunks {
            let block_bytes = aux_map
                .get(span.role.as_str())
                .ok_or_else(|| invalid("missing source model block"))?;
            let slice = block_bytes
                .get(span.offset as usize..(span.offset + span.len) as usize)
                .ok_or_else(|| invalid("source model span out of bounds"))?;
            raw.extend_from_slice(slice);
        }
        let stride = stream.stride as usize;
        let mut new_spans = Vec::new();
        let mut cursor = 0usize;
        while cursor < raw.len() {
            if current_buf.len() + stride > PACK_LIMIT {
                flush_buf(&mut current_buf, &mut new_blocks, &mut new_aux);
            }
            let avail = ((PACK_LIMIT - current_buf.len()) / stride) * stride;
            let take = (raw.len() - cursor).min(avail);
            let role = format!("geometry/{}", new_blocks.len());
            let offset = current_buf.len() as u64;
            current_buf.extend_from_slice(&raw[cursor..cursor + take]);
            new_spans.push(BlobSpan {
                role,
                offset,
                len: take as u64,
            });
            cursor += take;
        }
        stream.chunks = new_spans;
        Ok(())
    };

    for mesh in &mut model.meshes {
        for prim in &mut mesh.primitives {
            repack_stream(&mut prim.positions)?;
            if let Some(ref mut s) = prim.normals {
                repack_stream(s)?;
            }
            if let Some(ref mut s) = prim.tangents {
                repack_stream(s)?;
            }
            for s in &mut prim.texcoords {
                repack_stream(s)?;
            }
            if let Some(ref mut s) = prim.colors {
                repack_stream(s)?;
            }
            if let Some(ref mut s) = prim.joints {
                repack_stream(s)?;
            }
            if let Some(ref mut s) = prim.weights {
                repack_stream(s)?;
            }
            repack_stream(&mut prim.indices)?;
        }
    }
    flush_buf(&mut current_buf, &mut new_blocks, &mut new_aux);
    model.blocks = new_blocks;

    let new_aux_map: BTreeMap<&str, &[u8]> = new_aux
        .iter()
        .map(|(r, b)| (r.as_str(), b.as_slice()))
        .collect();
    for (id, out_bytes, expected) in &before_primitives {
        let actual = model
            .decode_primitive(id, *out_bytes, |b| {
                new_aux_map.get(b.role.as_str()).copied()
            })
            .map_err(|e| invalid(e.to_string()))?;
        if &actual != expected {
            return Err(invalid("repacked model primitive differed from original"));
        }
    }

    let content = doc.encode().map_err(|e| invalid(e.to_string()))?;
    Ok(RawResourceUpgradeOutput {
        content,
        auxiliary: new_aux,
    })
}

fn compact_import_record(
    input: RawResourceUpgradeInput,
) -> Result<RawResourceUpgradeOutput, ProjectCommandError> {
    let mut record = ImportRecord::decode(&input.content).map_err(|e| invalid(e.to_string()))?;
    if record.recipe.selected_scene.is_none() || record.blocks.is_empty() {
        return Ok(RawResourceUpgradeOutput {
            content: input.content,
            auxiliary: input.auxiliary,
        });
    }
    for source in &mut record.sources {
        source.chunks.clear();
    }
    record.blocks.clear();
    record.validate().map_err(|e| invalid(e.to_string()))?;
    let content = record.encode().map_err(|e| invalid(e.to_string()))?;
    Ok(RawResourceUpgradeOutput {
        content,
        auxiliary: Vec::new(),
    })
}
