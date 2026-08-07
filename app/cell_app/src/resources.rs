use std::io::{BufReader, Cursor};

use anyhow::Context;
use wgpu::util::DeviceExt;

use crate::{model, texture};

#[cfg(target_arch = "wasm32")]
fn format_url(file_name: &str) -> anyhow::Result<reqwest::Url> {
    let window = web_sys::window().context("browser window is unavailable")?;
    let location = window.location();
    let mut origin = location
        .origin()
        .map_err(|error| anyhow::anyhow!("failed to read browser origin: {error:?}"))?;
    if !origin.ends_with("assets") {
        origin = format!("{}/assets", origin);
    }
    let base = reqwest::Url::parse(&format!("{}/", origin,))?;
    Ok(base.join(file_name)?)
}

pub async fn load_string(file_name: &str) -> anyhow::Result<String> {
    #[cfg(target_arch = "wasm32")]
    let txt = {
        let url = format_url(file_name)?;
        reqwest::get(url).await?.text().await?
    };
    #[cfg(not(target_arch = "wasm32"))]
    let txt = {
        let path = std::path::Path::new(env!("OUT_DIR"))
            .join("assets")
            .join(file_name);
        std::fs::read_to_string(path)?
    };

    Ok(txt)
}

pub async fn load_binary(file_name: &str) -> anyhow::Result<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    let data = {
        let url = format_url(file_name)?;
        reqwest::get(url).await?.bytes().await?.to_vec()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let data = {
        let path = std::path::Path::new(env!("OUT_DIR"))
            .join("assets")
            .join(file_name);
        std::fs::read(path)?
    };

    Ok(data)
}

pub async fn load_texture(
    file_name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> anyhow::Result<texture::Texture> {
    let data = load_binary(file_name).await?;
    texture::Texture::from_bytes(device, queue, &data, file_name)
}

pub async fn load_model(
    file_name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
) -> anyhow::Result<model::Model> {
    let obj_text = load_string(file_name).await?;
    let obj_cursor = Cursor::new(obj_text);
    let mut obj_reader = BufReader::new(obj_cursor);

    let (models, obj_materials) = tobj::load_obj_buf_async(
        &mut obj_reader,
        &tobj::LoadOptions {
            triangulate: true,
            single_index: true,
            ..Default::default()
        },
        |p| async move {
            match load_string(&p).await {
                Ok(mat_text) => tobj::load_mtl_buf(&mut BufReader::new(Cursor::new(mat_text))),
                Err(error) => {
                    log::error!("failed to load material file {p}: {error:#}");
                    Err(tobj::LoadError::OpenFileFailed)
                }
            }
        },
    )
    .await?;

    let mut materials = Vec::new();
    for m in obj_materials? {
        let diffuse_texture = load_texture(&m.diffuse_texture, device, queue).await?;
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&diffuse_texture.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&diffuse_texture.sampler),
                },
            ],
            label: None,
        });

        materials.push(model::Material {
            name: m.name,
            diffuse_texture,
            bind_group,
        })
    }

    let meshes = models
        .into_iter()
        .map(|m| -> anyhow::Result<model::Mesh> {
            let vertices = build_model_vertices(&m.mesh)?;
            let material = m.mesh.material_id.unwrap_or(0);
            anyhow::ensure!(
                material < materials.len(),
                "mesh '{}' references material {material}, but only {} materials were loaded",
                m.name,
                materials.len()
            );

            let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{:?} Vertex Buffer", file_name)),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(&format!("{:?} Index Buffer", file_name)),
                contents: bytemuck::cast_slice(&m.mesh.indices),
                usage: wgpu::BufferUsages::INDEX,
            });

            log::info!("Mesh: {}", m.name);
            Ok(model::Mesh {
                name: file_name.to_string(),
                vertex_buffer,
                index_buffer,
                num_elements: u32::try_from(m.mesh.indices.len())
                    .context("mesh index count exceeds u32::MAX")?,
                material,
            })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(model::Model { meshes, materials })
}

fn build_model_vertices(mesh: &tobj::Mesh) -> anyhow::Result<Vec<model::ModelVertex>> {
    anyhow::ensure!(
        mesh.positions.len().is_multiple_of(3),
        "mesh position buffer length must be divisible by 3"
    );
    let vertex_count = mesh.positions.len() / 3;
    anyhow::ensure!(
        mesh.texcoords.is_empty() || mesh.texcoords.len() >= vertex_count * 2,
        "mesh texture-coordinate buffer is shorter than its position buffer"
    );
    anyhow::ensure!(
        mesh.normals.is_empty() || mesh.normals.len() >= vertex_count * 3,
        "mesh normal buffer is shorter than its position buffer"
    );

    Ok((0..vertex_count)
        .map(|i| {
            let tex_coords = if mesh.texcoords.is_empty() {
                [0.0, 0.0]
            } else {
                [mesh.texcoords[i * 2], 1.0 - mesh.texcoords[i * 2 + 1]]
            };
            let normal = if mesh.normals.is_empty() {
                [0.0, 0.0, 0.0]
            } else {
                [
                    mesh.normals[i * 3],
                    mesh.normals[i * 3 + 1],
                    mesh.normals[i * 3 + 2],
                ]
            };
            model::ModelVertex {
                position: [
                    mesh.positions[i * 3],
                    mesh.positions[i * 3 + 1],
                    mesh.positions[i * 3 + 2],
                ],
                tex_coords,
                normal,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertices_default_missing_optional_attributes() {
        let mesh = tobj::Mesh {
            positions: vec![1.0, 2.0, 3.0],
            indices: vec![0],
            ..Default::default()
        };

        let vertices = build_model_vertices(&mesh).expect("valid mesh");

        assert_eq!(vertices.len(), 1);
        assert_eq!(vertices[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(vertices[0].tex_coords, [0.0, 0.0]);
        assert_eq!(vertices[0].normal, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn vertices_reject_truncated_optional_attributes() {
        let mesh = tobj::Mesh {
            positions: vec![1.0, 2.0, 3.0],
            texcoords: vec![0.5],
            ..Default::default()
        };

        assert!(build_model_vertices(&mesh).is_err());
    }
}
