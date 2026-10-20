//! Formal, saved 16x16 / 2-SPP Recipe input for C5c CLI acceptance.
//! Usage: c5c_recipe_fixture <new.cell> <user-state-dir> <new-descriptor.json>
//! No renderer is invoked and no project author JSON is written by this helper.
#[cfg(not(all(
    feature = "pathtrace",
    feature = "memory-first-authoring",
    not(target_arch = "wasm32")
)))]
fn main() {
    eprintln!("c5c_recipe_fixture requires Native pathtrace and memory-first-authoring features");
    std::process::exit(5);
}

#[cfg(all(
    feature = "pathtrace",
    feature = "memory-first-authoring",
    not(target_arch = "wasm32")
))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    fixture::run()
}

#[cfg(all(
    feature = "pathtrace",
    feature = "memory-first-authoring",
    not(target_arch = "wasm32")
))]
mod fixture {
    use asset_preview::render_recipe_inspector::{
        RecipeApplyRequest, RecipeAuthorVersion, RecipeViewLease,
    };
    use cell_3d::asset::*;
    use cell_3d::render_recipe::{
        MAX_RENDER_RECIPE_BYTES, RecipeBackground, RecipeDenoise, RecipeSource, RenderRecipeAsset,
    };
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::*;
    use cell_storage::OperationContext;
    use db::{AssetId, AssetKind, AssetPath, BlobId, ProjectId};
    use std::{
        error::Error,
        io::Write,
        path::{Component, Path, PathBuf},
    };

    const ROOT: &str = "/Volumes/App/codex/Cell-editor-cli/c5c";
    type Result<T> = std::result::Result<T, Box<dyn Error>>;

    fn command_id() -> ProjectCommandId {
        ProjectCommandId::from_bytes(uuid::Uuid::new_v4().into_bytes()).expect("nonzero UUID v4")
    }
    fn controlled_new(value: &std::ffi::OsStr) -> Result<PathBuf> {
        let path = Path::new(value);
        if path.to_str().is_none()
            || !path.is_absolute()
            || !path.starts_with(ROOT)
            || path.components().any(|c| matches!(c, Component::ParentDir))
        {
            return Err(format!("fixture paths must be UTF-8 absolute paths below {ROOT}").into());
        }
        let parent = path.parent().ok_or("path needs a parent")?;
        std::fs::create_dir_all(parent)?;
        let parent = parent.canonicalize()?;
        if !parent.starts_with(Path::new(ROOT).canonicalize()?) {
            return Err("fixture path resolves outside its controlled root".into());
        }
        let resolved = parent.join(path.file_name().ok_or("path needs a name")?);
        if std::fs::symlink_metadata(&resolved).is_ok() {
            return Err(
                format!("fixture destination already exists: {}", resolved.display()).into(),
            );
        }
        Ok(resolved)
    }
    fn revision(session: &ProjectSessionHandle) -> Result<ProjectRevision> {
        Ok(ProjectRevision::new(
            session.current_explorer_snapshot()?.generation,
        ))
    }
    async fn edit(
        session: &ProjectSessionHandle,
        command: ProjectCommand,
        label: &str,
    ) -> Result<()> {
        let cursor = session.edit_cursor()?;
        let plan = session
            .prepare_session_edit(
                command_id(),
                command,
                label.into(),
                revision(session)?,
                cursor,
            )
            .await?;
        let receipt = session.apply_prepared_session_edit(plan).await?;
        if receipt.status != ProjectSessionEditStatus::AcceptedInSession || receipt.from != cursor {
            return Err(
                format!("author command was not accepted exactly once: {receipt:?}").into(),
            );
        }
        Ok(())
    }
    async fn import(
        session: &ProjectSessionHandle,
        project: ProjectId,
        name: &str,
        document: AssetDocument,
        blobs: Vec<(&str, Vec<u8>)>,
    ) -> Result<AssetRef> {
        let context = OperationContext::default();
        let revision = revision(session)?;
        let cursor = session.edit_cursor()?;
        let run = session
            .begin_import(ImportBudget::default(), revision, context.clone())
            .await?;
        let mut staged = Vec::new();
        for (role, bytes) in blobs {
            staged.push(ImportCandidateBlob {
                role: role.into(),
                blob: session
                    .stage_import_blob(&run, &bytes, context.clone())
                    .await?,
            });
        }
        let key = CandidateAssetKey::new(name)?;
        let kind = document.kind();
        let extension = match kind {
            AssetKind::Model => "cellmodel",
            AssetKind::Material => "cellmaterial",
            _ => return Err("unexpected fixture kind".into()),
        };
        let seal = session.seal_import(&run, context.clone()).await?;
        let plan = session
            .prepare_import_graph(
                seal,
                ImportCandidateGraph {
                    assets: vec![ImportCandidateAsset {
                        key: key.clone(),
                        kind,
                        path: AssetPath::new(format!("{name}.{extension}"))?,
                        display_name: name.into(),
                        tags: Default::default(),
                        document: document.encode()?,
                        blobs: staged,
                        bindings: Default::default(),
                    }],
                    ..Default::default()
                },
                ProjectEntryRef::Project { id: project },
                "C5c fixture sealed source".into(),
                revision,
                context,
            )
            .await?;
        let identity = plan.preview().imported_assets[&key];
        let accepted = session.accept_prepared_session_edit(plan, cursor).await?;
        if accepted.status != ProjectSessionEditStatus::AcceptedInSession || accepted.from != cursor
        {
            return Err(
                format!("sealed import did not accept one author edit: {accepted:?}").into(),
            );
        }
        Ok(AssetRef {
            asset: identity.asset,
            revision: None,
        })
    }
    fn model(material: AssetRef) -> Result<(AssetDocument, Vec<u8>)> {
        let mut geometry = Vec::new();
        for value in [-0.5f32, -0.5, 0., 0.5, -0.5, 0., 0., 0.5, 0.] {
            geometry.extend(value.to_le_bytes());
        }
        for value in [0u32, 1, 2] {
            geometry.extend(value.to_le_bytes());
        }
        let stream = |format: ElementFormat, count, offset, len| TypedStream {
            format,
            count,
            stride: format.size() as u32,
            chunks: vec![BlobSpan {
                role: "geometry".into(),
                offset,
                len,
            }],
        };
        let document = AssetDocument::new(AssetData::Model(ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "geometry".into(),
                blob: BlobId::for_bytes(&geometry),
                len: geometry.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: LocalId::new("node")?,
                name: "C5c triangle".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(LocalId::new("mesh")?),
            }],
            meshes: vec![ModelMesh {
                id: LocalId::new("mesh")?,
                primitives: vec![MeshPrimitive {
                    id: LocalId::new("triangle")?,
                    positions: stream(ElementFormat::F32x3, 3, 0, 36),
                    indices: stream(ElementFormat::U32, 3, 36, 12),
                    normals: None,
                    tangents: None,
                    texcoords: vec![],
                    colors: None,
                    joints: None,
                    weights: None,
                    material_slot: Some(LocalId::new("surface")?),
                    bounds: Bounds {
                        min: [-0.5, -0.5, 0.],
                        max: [0.5, 0.5, 0.],
                    },
                }],
            }],
            material_slots: vec![MaterialSlot {
                id: LocalId::new("surface")?,
                material: Some(material),
            }],
            lighting: None,
            skinning: None,
        }));
        Ok((document, geometry))
    }
    async fn create(project_path: &Path, user_state: &Path) -> Result<serde_json::Value> {
        let provider = DesktopProjectStoreProvider::with_user_state_root(user_state);
        let request = ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "C5c saved Recipe CLI fixture".into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.into())),
        });
        let create_id = request.command_id;
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .execute(request)
            .await
            .into_session()?;
        cell_editor::session_api::configure_product_session(session.as_ref())?;
        let project = session.current_explorer_snapshot()?.project_id;
        let material = import(
            &session,
            project,
            "C5cMaterial",
            AssetDocument::new(AssetData::Material(MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: [0.8, 0.4, 0.2, 1.],
                    metallic: 0.,
                    roughness: 0.5,
                    emissive: [2., 0.6, 0.2],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: PbrExtensions::NEUTRAL,
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: vec![],
            })),
            vec![],
        )
        .await?;
        let (document, geometry) = model(material)?;
        let model = import(
            &session,
            project,
            "C5cModel",
            document,
            vec![("geometry", geometry)],
        )
        .await?;
        let recipe_name = "C5cView.cellrenderrecipe";
        edit(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: recipe_name.into(),
                kind: scene_editor::render_recipe_asset_kind(),
            },
            "C5c create Recipe",
        )
        .await?;
        let mut query = ProjectAssetQuery::new(project);
        query.expected_revision = Some(revision(&session)?);
        query.limit = 4096;
        let mut recipes: Vec<AssetId> = Vec::new();
        loop {
            let page = session.query_assets(query.clone()).await?;
            recipes.extend(
                page.assets
                    .into_iter()
                    .filter(|entry| entry.display_name == recipe_name)
                    .map(|entry| entry.asset),
            );
            match page.next_cursor {
                Some(next) => query.cursor = Some(next),
                None => break,
            }
        }
        if recipes.len() != 1 {
            return Err("new Recipe identity was not uniquely enumerated".into());
        }
        let recipe = recipes[0];
        let read = |revision| ProjectAuthorDocumentRequest {
            project,
            asset: recipe,
            expected_project_revision: revision,
            max_bytes: MAX_RENDER_RECIPE_BYTES as u64,
        };
        let author = session
            .read_author_document(read(revision(&session)?), OperationContext::default())
            .await?;
        let mut definition = RenderRecipeAsset::decode(&author.document.bytes)?.definition();
        definition.source = RecipeSource::Model { model };
        definition.settings.output.size = [16, 16];
        definition.settings.output.samples_per_pixel = 2;
        definition.settings.output.batch_pixels = 64;
        definition.settings.output.denoise = RecipeDenoise::Off;
        definition.settings.trace.background = RecipeBackground::Black;
        let apply = RecipeApplyRequest {
            options_generation: 0,
            version: RecipeAuthorVersion {
                project,
                asset: recipe,
                project_revision: revision(&session)?,
                author_revision: author.document.revision,
            },
            lease: RecipeViewLease {
                session_generation: 0,
                view_generation: 0,
            },
            target: scene_editor::render_recipe_root_ref(recipe),
            definition,
        };
        edit(
            &session,
            ProjectCommand::ApplySemanticAction {
                asset: recipe,
                request: apply.semantic_request(SequenceIdGenerator::new(852551).generate())?,
            },
            "C5c set typed Recipe definition",
        )
        .await?;
        let cursor = session.edit_cursor()?;
        let save_plan = session
            .prepare_session_save(
                command_id(),
                None,
                "C5c save complete fixture".into(),
                revision(&session)?,
                cursor,
            )
            .await?;
        let saved = session.apply_prepared_session_save(save_plan).await?;
        if saved.command.status != ProjectCommandStatus::Applied || saved.saved_through != cursor {
            return Err(
                format!("fixture save did not publish exact author prefix: {saved:?}").into(),
            );
        }
        let lifecycle = session.query_session_lifecycle(project, saved.command.revision, cursor)?;
        if !lifecycle.fully_published
            || lifecycle.unpublished
            || !session.session_is_fully_published(project, cursor)?
        {
            return Err("fixture is not fully published; refusing to claim release".into());
        }
        let final_author = session
            .read_author_document(read(saved.command.revision), OperationContext::default())
            .await?;
        let body_hash = BlobId::for_bytes(&final_author.document.bytes);
        let report = serde_json::json!({
            "project_path": project_path, "user_state_path": user_state, "project": project,
            "recipe_asset": recipe, "model_asset": model.asset, "material_asset": material.asset,
            "recipe_body_hash": body_hash, "published_revision": saved.command.revision,
            "size": [16,16], "samples_per_pixel": 2, "denoise": "off",
            "emissive": [2.,0.6,0.2], "background": "black",
            "create_command_id": create_id, "save": saved, "lifecycle": lifecycle,
            "fully_published": true, "writer_released": true, "renderer_invoked": false,
        });
        drop(final_author);
        drop(author);
        drop(session);
        drop(provider);
        Ok(report)
    }
    pub fn run() -> Result<()> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        if args.len() != 3 {
            return Err(
                "usage: c5c_recipe_fixture <new.cell> <new-user-state-dir> <new-descriptor.json>"
                    .into(),
            );
        }
        let requested: Vec<_> = args.iter().map(Path::new).collect();
        for (index, path) in requested.iter().enumerate() {
            if requested
                .iter()
                .enumerate()
                .any(|(other, candidate)| index != other && path.starts_with(candidate))
            {
                return Err(
                    "fixture destinations must be distinct and cannot contain one another".into(),
                );
            }
        }
        let project = controlled_new(&args[0])?;
        let state = controlled_new(&args[1])?;
        let descriptor = controlled_new(&args[2])?;
        let report = pollster::block_on(create(&project, &state))?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(descriptor)?;
        serde_json::to_writer_pretty(&mut file, &report)?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        Ok(())
    }
}
