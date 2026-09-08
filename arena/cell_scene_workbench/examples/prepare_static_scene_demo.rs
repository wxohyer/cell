//! Prepare an isolated native GUI acceptance fixture through the public project APIs.
//! Run with one new output directory, for example:
//! `cargo run --locked -p cell_scene_workbench --example prepare_static_scene_demo -- /tmp/cell-scene-demo`

#[cfg(not(target_arch = "wasm32"))]
fn main() -> anyhow::Result<()> {
    pollster::block_on(native::run())
}

#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("prepare_static_scene_demo is a native filesystem helper");
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{collections::BTreeMap, io::Write, path::PathBuf, sync::Arc};

    use anyhow::{Context, Result, bail, ensure};
    use cell_3d::document::{SceneDocument, SceneEntityId};
    use cell_3d_tools::{DependencyRequest, ImportFuture, ImportOptions, SourceResolver};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{
        DesktopProjectSession, DesktopProjectStoreProvider, ProjectAccessMode, ProjectChange,
        ProjectCommand, ProjectCommandResult, ProjectCommandStatus, ProjectCreateRequest,
        ProjectEntryKind, ProjectEntryRef, ProjectLocator, ProjectSessionCommandPort,
        ProjectStoreProvider,
    };
    use cell_semantics::{
        SemanticActionRequest, SemanticName, SemanticRef, SemanticRequestId, SemanticValue,
    };
    use cell_storage::OperationContext;
    use db::{AssetId, AssetKind};
    use scene_editor::{
        ImportRecordAdapter, PrefabProjectAdapter, SceneProjectAdapter, SceneResourceSnapshot,
        SceneSnapshotLimits, StaticGltfImport, ThreeDResourceAdapter, entity_ref, scene_root_ref,
    };

    pub async fn run() -> Result<()> {
        let mut arguments = std::env::args_os().skip(1);
        let requested = arguments
            .next()
            .context("expected one new output directory")?;
        ensure!(
            arguments.next().is_none(),
            "expected exactly one output directory"
        );
        let requested = PathBuf::from(requested);
        let output = if requested.is_absolute() {
            requested
        } else {
            std::env::current_dir()?.join(requested)
        };
        // create_dir is deliberately exclusive: existing directories and dangling symlinks
        // fail before this helper writes any project or source files.
        std::fs::create_dir(&output).with_context(|| {
            format!(
                "output directory must not already exist: {}",
                output.display()
            )
        })?;
        let output = output.canonicalize()?;
        let project_path = output.join("StaticSceneDemo.cell");
        let source_path = output.join("cube.glb");
        let glb = cube_glb()?;
        let mut source = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&source_path)?;
        source.write_all(&glb)?;
        source.sync_all()?;
        drop(source);

        let provider = DesktopProjectStoreProvider::with_user_state_root(output.join("user-state"));
        let created = provider
            .create_project(ProjectCreateRequest {
                name: "Static Scene Demo".into(),
                locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
            })
            .await?;
        drop(created);
        drop(provider);
        let session =
            DesktopProjectSession::open(&project_path, ProjectAccessMode::Writable).await?;
        register_adapters(&session)?;
        let project = session.manifest().project_id;
        let created_scene = execute(
            &session,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Main.scene".into(),
                kind: AssetKind::Scene,
            },
            "Create demo Scene",
        )?;
        let scenes = created_assets(&created_scene.diff.changes, AssetKind::Scene);
        ensure!(
            scenes.len() == 1,
            "Scene command did not return one new Scene identity"
        );
        let scene = scenes[0];

        let mut ids = SystemIdGenerator;
        let job = StaticGltfImport::begin(
            &session,
            ImportOptions::new("demo/static-cube", "cube.glb"),
            session.revision(),
            OperationContext::default(),
        )
        .await?;
        let prepared = job
            .prepare(
                &session,
                &glb,
                &mut NoExternalDependencies,
                &mut ids,
                ProjectEntryRef::Project { id: project },
            )
            .await?;
        let prefabs: Vec<_> = created_assets(&prepared.preview().changes, AssetKind::Prefab)
            .into_iter()
            .filter(|asset| {
                prepared
                    .preview()
                    .imported_assets
                    .values()
                    .any(|identity| identity.asset == *asset)
            })
            .collect();
        if prefabs.len() != 1 {
            job.cancel(&session).await?;
            bail!("import did not prepare one new Prefab identity");
        }
        let prefab = prefabs[0];
        let applied = session.apply_prepared(prepared).await;
        match applied {
            Ok(result) if result.status == ProjectCommandStatus::Applied => {}
            Ok(result) => {
                job.cancel(&session).await?;
                bail!(
                    "import was not applied: {:?}: {:?}",
                    result.status,
                    result.diagnostics
                );
            }
            Err(error) => {
                job.cancel(&session).await?;
                return Err(error.into());
            }
        }

        let mut instances = Vec::new();
        for (name, x) in [("Cube Left", -1.7), ("Cube Right", 1.7)] {
            let before = read_scene(&session, scene)?;
            semantic(
                &session,
                &mut ids,
                scene,
                scene_root_ref(scene),
                "scene.prefab_instantiate",
                BTreeMap::from([
                    (
                        semantic_name("scene.prefab"),
                        SemanticValue::Text(prefab.to_string()),
                    ),
                    (
                        semantic_name("scene.name"),
                        SemanticValue::Text(name.into()),
                    ),
                ]),
            )?;
            let after = read_scene(&session, scene)?;
            let added: Vec<_> = after
                .entities
                .keys()
                .filter(|entity| !before.entities.contains_key(*entity))
                .copied()
                .collect();
            ensure!(
                added.len() == 1,
                "instantiation did not create one author entity"
            );
            let entity = added[0];
            semantic(
                &session,
                &mut ids,
                scene,
                entity_ref(scene, entity),
                "scene.transform_set",
                transform_arguments(x),
            )?;
            instances.push((entity, x));
        }
        execute(
            &session,
            ProjectCommand::CommitWorkingCopy {
                asset: scene,
                message: "Save static scene demo".into(),
            },
            "Save demo Scene",
        )?;
        let saved = snapshot(&session, scene).await?;
        verify(&saved, &instances)?;
        drop(session);

        let reopened =
            DesktopProjectSession::open(&project_path, ProjectAccessMode::ReadOnly).await?;
        register_adapters(&reopened)?;
        let restored = snapshot(&reopened, scene).await?;
        verify(&restored, &instances)?;
        ensure!(
            saved.projection == restored.projection,
            "read-only reopen changed the projection"
        );
        println!("Project: {}", project_path.display());
        println!("GLB: {}", source_path.display());
        println!("Scene: {scene}");
        println!("Prefab: {prefab}");
        println!(
            "Verified: 2 saved Prefab instances, 4 draws, 2 shared primitives; read-only reopen matched."
        );
        Ok(())
    }

    fn register_adapters(session: &DesktopProjectSession) -> Result<()> {
        session.register_domain_adapter(Arc::new(SceneProjectAdapter::new()))?;
        session.register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))?;
        session.register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))?;
        session.register_domain_adapter(Arc::new(ImportRecordAdapter::new()))?;
        Ok(())
    }

    fn created_assets(changes: &[ProjectChange], kind: AssetKind) -> Vec<AssetId> {
        changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::EntryCreated { entry }
                    if matches!(&entry.kind, ProjectEntryKind::Asset { asset_kind } if *asset_kind == kind) =>
                {
                    match &entry.key {
                        ProjectEntryRef::Asset { id } => Some(*id),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    }

    fn execute(
        session: &DesktopProjectSession,
        command: ProjectCommand,
        label: &str,
    ) -> Result<ProjectCommandResult> {
        let result = session.execute_command(command, label)?;
        ensure!(
            result.status == ProjectCommandStatus::Applied,
            "{label} was not applied: {:?}: {:?}",
            result.status,
            result.diagnostics
        );
        Ok(result)
    }

    fn semantic_name(value: &str) -> SemanticName {
        SemanticName::new(value).expect("built-in semantic name")
    }

    fn semantic(
        session: &DesktopProjectSession,
        ids: &mut SystemIdGenerator,
        scene: AssetId,
        target: SemanticRef,
        operation: &str,
        arguments: BTreeMap<SemanticName, SemanticValue>,
    ) -> Result<()> {
        let revision = session.read_domain_document(scene)?.revision;
        execute(
            session,
            ProjectCommand::ApplySemanticAction {
                asset: scene,
                request: SemanticActionRequest {
                    request_id: ids.generate::<SemanticRequestId>(),
                    target,
                    operation: semantic_name(operation),
                    arguments,
                    expected_revision: Some(revision),
                    dry_run: false,
                },
            },
            operation,
        )?;
        Ok(())
    }

    fn transform_arguments(x: f64) -> BTreeMap<SemanticName, SemanticValue> {
        [
            ("scene.translation_x", x),
            ("scene.translation_y", 0.),
            ("scene.translation_z", 0.),
            ("scene.rotation_x", 0.),
            ("scene.rotation_y", 0.),
            ("scene.rotation_z", 0.),
            ("scene.rotation_w", 1.),
            ("scene.scale_x", 1.),
            ("scene.scale_y", 1.),
            ("scene.scale_z", 1.),
        ]
        .into_iter()
        .map(|(key, value)| (semantic_name(key), SemanticValue::Number(value)))
        .collect()
    }

    fn read_scene(session: &DesktopProjectSession, scene: AssetId) -> Result<SceneDocument> {
        Ok(SceneProjectAdapter::new().decode(&session.read_domain_document(scene)?.bytes)?)
    }

    async fn snapshot(
        session: &DesktopProjectSession,
        scene: AssetId,
    ) -> Result<SceneResourceSnapshot> {
        Ok(SceneResourceSnapshot::load(
            session,
            session.manifest().project_id,
            scene,
            session.revision(),
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            None,
        )
        .await?)
    }

    fn verify(snapshot: &SceneResourceSnapshot, instances: &[(SceneEntityId, f64)]) -> Result<()> {
        ensure!(
            !snapshot.author_dirty,
            "saved Scene still has a dirty author document"
        );
        ensure!(snapshot.scene.roots.len() == 2, "expected two Scene roots");
        ensure!(
            snapshot.projection.draws.len() == 4,
            "expected four projected draws"
        );
        ensure!(
            snapshot.projection.unique_primitives == 2,
            "expected two shared primitives"
        );
        for &(entity, x) in instances {
            ensure!(
                snapshot.scene.roots.contains(&entity),
                "saved instance root is missing"
            );
            let transform = snapshot
                .scene
                .transform(entity)
                .context("instance Transform is missing")?;
            ensure!(
                transform.translation == [x, 0., 0.],
                "instance translation did not persist"
            );
        }
        Ok(())
    }

    struct NoExternalDependencies;
    impl SourceResolver for NoExternalDependencies {
        fn resolve<'a>(
            &'a mut self,
            request: &'a DependencyRequest,
        ) -> ImportFuture<'a, Arc<[u8]>> {
            Box::pin(async move {
                Err(cell_3d_tools::ImportError::Resolver(format!(
                    "demo GLB must be self-contained; unexpected dependency {}",
                    request.path
                )))
            })
        }
    }

    fn cube_glb() -> Result<Vec<u8>> {
        // Each face's tangent basis satisfies u x v = normal, yielding outward CCW triangles.
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
            ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
            ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
            ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
            ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
            ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
        ];
        let mut positions = Vec::<f32>::new();
        let mut normals = Vec::<f32>::new();
        for (normal, u, v) in faces {
            for [sx, sy] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
                for axis in 0..3 {
                    positions.push(normal[axis] + sx * u[axis] + sy * v[axis]);
                    normals.push(normal[axis]);
                }
            }
        }
        let mut bin: Vec<u8> = positions
            .into_iter()
            .chain(normals)
            .flat_map(f32::to_le_bytes)
            .collect();
        for face in 0_u32..6 {
            for index in [0_u32, 1, 2, 0, 2, 3] {
                bin.extend_from_slice(&(face * 4 + index).to_le_bytes());
            }
        }
        let document = serde_json::json!({
            "asset": {"version": "2.0", "generator": "Cell static scene demo"},
            "scene": 0,
            "scenes": [{"name": "Cube", "nodes": [0]}],
            "nodes": [{"name": "Cube", "mesh": 0}],
            "meshes": [{"name": "Cube", "primitives": [
                {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": 0, "mode": 4},
                {"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 3, "material": 1, "mode": 4}
            ]}],
            "materials": [
                {"name": "Azure", "pbrMetallicRoughness": {
                    "baseColorFactor": [0.04, 0.42, 0.9, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.65}},
                {"name": "Amber", "pbrMetallicRoughness": {
                    "baseColorFactor": [0.95, 0.38, 0.06, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.65}}
            ],
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": 288, "target": 34962},
                {"buffer": 0, "byteOffset": 288, "byteLength": 288, "target": 34962},
                {"buffer": 0, "byteOffset": 576, "byteLength": 72, "target": 34963},
                {"buffer": 0, "byteOffset": 648, "byteLength": 72, "target": 34963}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 24, "type": "VEC3", "min": [-1, -1, -1], "max": [1, 1, 1]},
                {"bufferView": 1, "componentType": 5126, "count": 24, "type": "VEC3"},
                {"bufferView": 2, "componentType": 5125, "count": 18, "type": "SCALAR"},
                {"bufferView": 3, "componentType": 5125, "count": 18, "type": "SCALAR"}
            ]
        });
        let mut json = serde_json::to_vec(&document)?;
        json.resize((json.len() + 3) & !3, b' ');
        let total = 12 + 8 + json.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2_u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4e4f_534a_u32.to_le_bytes());
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004e_4942_u32.to_le_bytes());
        glb.extend_from_slice(&bin);
        Ok(glb)
    }
}
