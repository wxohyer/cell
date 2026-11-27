//! Real Project → ConfirmedAuthor closure → frozen Scene bridge pin-equivalence regressions.
//! Uses the existing transport-only Port; no project writes occur during preparation/sampling.
use super::*;
use cell_3d::{animation::*, document::*, effects::*, projection::*};
use scene_editor::SceneSourceProvenance;

struct PinnedEffectFixture {
    port: Port,
    root: AssetId,
    model: AssetId,
    model_saved: AssetRevisionId,
    model_old: AssetRevisionId,
    animation: AssetId,
    animation_saved: AssetRevisionId,
    texture: AssetId,
    texture_saved: AssetRevisionId,
    animator: SceneComponentId,
}

impl PinnedEffectFixture {
    async fn new(dirty_model: bool, old_model_pin: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(883_200_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = ids.generate();
        let model = ids.generate();
        let animation = ids.generate();
        let texture = ids.generate();
        let effect = ids.generate();
        let root_saved = ids.generate();
        let model_old = ids.generate();
        let model_saved = ids.generate();
        let animation_saved = ids.generate();
        let texture_saved = ids.generate();
        let effect_saved = ids.generate();
        let storage = MemoryStorage::default();
        let geometry = include_bytes!("../../../three_d/tests/fixtures/triangle-v1.bin");
        let pixels = [255_u8; 16];
        let model_document = AssetDocument::decode(include_bytes!(
            "../../../three_d/tests/fixtures/model-v1.json"
        ))
        .unwrap();
        let model_bytes = model_document.encode().unwrap();
        let animation_bytes = AssetDocument::new(AssetData::Animation(AnimationAsset {
            clip: AnimationClip {
                name: "Move".into(),
                duration: 1.,
                tracks: vec![NodeAnimationTrack {
                    node: LocalId::new("node:root").unwrap(),
                    translation: Some(AnimationChannel {
                        interpolation: Interpolation::Linear,
                        components: 3,
                        times: vec![0., 1.],
                        values: vec![0., 0., 0., 0., 1., 0.],
                        in_tangents: None,
                        out_tangents: None,
                    }),
                    rotation: None,
                    scale: None,
                }],
            },
        }))
        .encode()
        .unwrap();
        let texture_bytes = AssetDocument::new(AssetData::Texture(TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba8Unorm,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "pixels".into(),
                blob: BlobId::for_bytes(&pixels),
                len: 16,
            }],
            mips: vec![TextureMip {
                width: 2,
                height: 2,
                chunks: vec![BlobSpan {
                    role: "pixels".into(),
                    offset: 0,
                    len: 16,
                }],
            }],
        }))
        .encode()
        .unwrap();
        let effect_bytes = AssetDocument::new(AssetData::Effect(EffectAsset {
            name: "Attached surface".into(),
            profile: "teaching_v1".into(),
            tick_rate: 120,
            duration_ticks: 120,
            play_mode: PlayMode::Periodic,
            seed: 1,
            resources: vec![EffectResource {
                id: LocalId::new("mask").unwrap(),
                kind: ResourceKind::Texture,
                source: EffectResourceSource::Asset(AssetRef {
                    asset: texture,
                    revision: Some(texture_saved),
                }),
            }],
            anchors: vec![EffectAnchor {
                id: LocalId::new("attachment").unwrap(),
                preview_transform: EffectTransform::default(),
            }],
            paths: vec![],
            emitters: vec![],
            volumes: vec![],
            metadata: None,
            surfaces: vec![Surface {
                id: LocalId::new("surface").unwrap(),
                anchor: LocalId::new("attachment").unwrap(),
                transform: EffectTransform::default(),
                window: [0, 120],
                geometry: SurfaceGeometry::Quad { size: [0.1; 2] },
                output: EffectOutput {
                    texture: LocalId::new("mask").unwrap(),
                    blend: BlendMode::Alpha,
                    intensity: 1.,
                    uv: None,
                    flipbook: None,
                },
                color_over_phase: vec![
                    CurveKey {
                        u: 0.,
                        value: [1.; 4],
                    },
                    CurveKey {
                        u: 1.,
                        value: [1.; 4],
                    },
                ],
                scale_over_phase: vec![
                    CurveKey {
                        u: 0.,
                        value: [1.; 3],
                    },
                    CurveKey {
                        u: 1.,
                        value: [1.; 3],
                    },
                ],
            }],
        }))
        .encode()
        .unwrap();
        let mut scene = SceneDocument::new("Pinned attachment");
        let entity = scene
            .create_entity(&mut ids, None, "Animated geometry")
            .unwrap();
        let renderer = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let animator = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Animator {
                    controller: None,
                    clips: vec![animation],
                    autoplay: true,
                    speed: 1.,
                },
            )
            .unwrap();
        let target = |component, model_node| EffectTarget::Scene {
            scene: root,
            entity,
            component,
            instance_path: vec![],
            model_node,
        };
        let clock = target(animator, None);
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Effect(EffectComponent {
                    effect: AssetRef {
                        asset: effect,
                        revision: Some(effect_saved),
                    },
                    enabled: true,
                    seed_override: None,
                    tint: [1.; 4],
                    intensity: 1.,
                    anchors: BTreeMap::from([(
                        LocalId::new("attachment").unwrap(),
                        EffectAnchorBinding {
                            target: target(
                                renderer,
                                Some(EffectModelNode {
                                    model: AssetRef {
                                        asset: model,
                                        revision: Some(if old_model_pin {
                                            model_old
                                        } else {
                                            model_saved
                                        }),
                                    },
                                    node: LocalId::new("node:root").unwrap(),
                                }),
                            ),
                            offset: SceneTransform::default(),
                        },
                    )]),
                    clock: EffectClockBinding::Animator {
                        target: clock.clone(),
                    },
                    clip_phase_maps: vec![EffectClipPhaseMap {
                        clip: AssetRef {
                            asset: animation,
                            revision: Some(animation_saved),
                        },
                        target: clock,
                        phase_start_tick: 0,
                        phase_end_tick: 120,
                    }],
                    phase_offset_ticks: 0,
                }),
            )
            .unwrap();
        let scene_adapter = scene_editor::SceneProjectAdapter::new();
        let scene_bytes = scene_adapter.encode(&scene).unwrap();
        let mut catalog = ResourceCatalog::new(project, "Frozen pin proof");
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    db::project_scope(&catalog).unwrap(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        for (asset, kind, name, saved, bytes) in [
            (
                root,
                AssetKind::Scene,
                "Main.scene",
                root_saved,
                &scene_bytes,
            ),
            (
                model,
                AssetKind::Model,
                "Shape.model",
                model_saved,
                &model_bytes,
            ),
            (
                animation,
                AssetKind::Animation,
                "Move.animation",
                animation_saved,
                &animation_bytes,
            ),
            (
                texture,
                AssetKind::Texture,
                "Mask.texture",
                texture_saved,
                &texture_bytes,
            ),
            (
                effect,
                AssetKind::Custom("cell.effect".into()),
                "Attached.effect",
                effect_saved,
                &effect_bytes,
            ),
        ] {
            catalog
                .assets
                .insert(asset, record(asset, kind, name, Some(saved)));
            let mut saved_record = revision(&storage, saved, asset, None, &principal, bytes);
            for (role, data) in if asset == model {
                vec![("geometry", geometry.as_slice())]
            } else if asset == texture {
                vec![("pixels", pixels.as_slice())]
            } else {
                vec![]
            } {
                saved_record.blobs.push(db::BlobReference {
                    role: role.into(),
                    blob: object(&storage, data),
                    len: data.len() as u64,
                });
            }
            catalog.revisions.insert(saved, saved_record);
            storage
                .write_atomic(
                    &path(&format!("Content/{name}")),
                    bytes,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        // A historical revision deliberately has identical bytes. Identity still must match saved_revision.
        let mut historical = revision(&storage, model_old, model, None, &principal, &model_bytes);
        historical.blobs.push(db::BlobReference {
            role: "geometry".into(),
            blob: object(&storage, geometry),
            len: geometry.len() as u64,
        });
        catalog.revisions.insert(model_old, historical);
        let mut state =
            ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), root)])).unwrap();
        if dirty_model {
            state.working_copies.insert(
                model,
                ProjectWorkingCopy {
                    domain: "cell.model".into(),
                    revision: 1,
                    bytes: Arc::new(model_bytes).into(),
                    dirty: true,
                },
            );
        }
        let mut authority = Authority::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        for adapter in [
            Arc::new(scene_adapter) as Arc<dyn ProjectDomainAdapter>,
            Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            Arc::new(scene_editor::EffectAdapter::new()),
        ] {
            authority.register_domain_adapter(adapter).unwrap();
        }
        Self {
            port: Port {
                authority: Rc::new(TestSessionCell::new(authority)),
                principal,
                manifest: ProjectManifest::new(project, "Frozen pin proof"),
                after_author: RefCell::new(None),
                reads: RefCell::new(vec![]),
                authorization_calls: Cell::new(0),
                authorization_busy: Cell::new(0),
                busy_after_payload: Cell::new(false),
                cancel_on_authorization: RefCell::new(None),
                #[cfg(feature = "memory-authoring-test")]
                memory_after_author: RefCell::new(None),
            },
            root,
            model,
            model_saved,
            model_old,
            animation,
            animation_saved,
            texture,
            texture_saved,
            animator,
        }
    }
    async fn freeze(&self) -> Result<FrozenRunInput, ProjectSessionPortError> {
        resolve_asset(
            &self.port,
            self.root,
            self.port.revision(),
            RunReadPolicy::ConfirmedAuthor,
            RunInputLimits::default(),
            OperationContext::default(),
        )
        .await
    }
    async fn prepare(&self) -> PreparedSceneRuntimeInput {
        let frozen = self.freeze().await.unwrap();
        prepare_scene(
            &frozen,
            &self.port,
            frozen.root,
            OperationContext::default(),
        )
        .await
        .unwrap()
    }
    fn model_pin(&self) -> AssetRef {
        AssetRef {
            asset: self.model,
            revision: Some(self.model_saved),
        }
    }
    fn clip_pin(&self) -> AssetRef {
        AssetRef {
            asset: self.animation,
            revision: Some(self.animation_saved),
        }
    }
}

#[test]
fn real_frozen_bridge_maps_clean_model_and_clip_pins_without_changing_author_or_texture_identity() {
    pollster::block_on(async {
        let f = PinnedEffectFixture::new(false, false).await;
        let before = f.port.baseline();
        let prepared = f.prepare().await;
        let source = &prepared.source;
        let current_model = source.current_versions[&f.model];
        let current_clip = source.current_versions[&f.animation];
        assert_ne!(current_model.revision, f.model_saved);
        assert_ne!(current_clip.revision, f.animation_saved);
        assert!(
            matches!(source.resource_provenance(current_model), Some(SceneSourceProvenance::Author { dirty: false, saved_revision: Some(saved), .. }) if *saved == f.model_saved)
        );
        assert!(matches!(
            source.resource_provenance(ResourceVersion {
                asset: f.model,
                revision: f.model_saved
            }),
            Some(SceneSourceProvenance::Published { .. })
        ));
        let original_scene = source.scene.clone();
        let instances = source.effect_instances().unwrap();
        assert_eq!(instances.len(), 1);
        let node = instances[0].anchors[&LocalId::new("attachment").unwrap()]
            .model_node
            .as_ref()
            .unwrap();
        assert_eq!(
            node.model,
            AssetRef {
                asset: f.model,
                revision: Some(current_model.revision)
            }
        );
        assert_eq!(
            source.resolve_effect_current_version(f.clip_pin()).unwrap(),
            current_clip
        );
        assert_eq!(
            source
                .resolve_animator_renderer(ProjectedComponentId::Author(f.animator), f.clip_pin())
                .unwrap()
                .model,
            current_model
        );
        assert!(source.textures.contains_key(&ResourceVersion {
            asset: f.texture,
            revision: f.texture_saved
        }));
        let mut fx = scene_editor_frontend::scene_effects::SceneEffects::default();
        let sampled = fx
            .sample_runtime(
                source,
                cell_3d::runtime::TimeSample::from_ticks(60., 1).unwrap(),
                &RuntimeProjectionOverrides::default(),
                &BTreeMap::from([(
                    ProjectedComponentId::Author(f.animator),
                    cell_3d::runtime::AnimatorTime {
                        clip: current_clip,
                        seconds: 0.5,
                        cycles: 0,
                        generation: 1,
                    },
                )]),
                false,
            )
            .unwrap();
        assert!(!sampled.draws.is_empty());
        assert!(fx.warning.is_none(), "{:?}", fx.warning);
        assert_eq!(fx.inputs().len(), 1);
        assert!((fx.inputs()[0].frame.surfaces[0].transform[3][1] - 0.5).abs() < 1e-9);
        assert_eq!(source.scene, original_scene);
        assert_eq!(
            instances[0].binding.anchors[&LocalId::new("attachment").unwrap()]
                .target
                .model_node()
                .unwrap()
                .model,
            f.model_pin()
        );
        assert_eq!(f.port.baseline(), before);
    });
}

#[test]
fn real_frozen_bridge_rejects_dirty_model_and_old_pin_even_when_bytes_equal() {
    pollster::block_on(async {
        for (dirty, old) in [(true, false), (false, true)] {
            let f = PinnedEffectFixture::new(dirty, old).await;
            let before = f.port.baseline();
            let catalog = f.port.current_catalog().unwrap();
            let content = |revision| {
                catalog.revisions[&revision]
                    .blobs
                    .iter()
                    .find(|blob| blob.role == "content")
                    .unwrap()
                    .blob
            };
            assert_eq!(content(f.model_old), content(f.model_saved));
            if dirty {
                let authority = f.port.authority.borrow();
                let copy = &authority.state().working_copies[&f.model];
                assert!(copy.dirty);
                assert_eq!(
                    BlobId::for_bytes(copy.bytes.as_slice()),
                    content(f.model_saved)
                );
            }
            match f.freeze().await {
                Err(error) => {
                    // Project's relation validator may reject the authored pin before
                    // a frozen closure exists. That earlier identity gate is required too.
                    assert_eq!(error.code(), Code::InvalidTarget, "{error:?}");
                    assert!(
                        error
                            .provider_message()
                            .contains("Effect anchor pin differs from renderer"),
                        "unexpected early rejection: {error:?}"
                    );
                }
                Ok(frozen) => {
                    let source =
                        prepare_scene(&frozen, &f.port, frozen.root, OperationContext::default())
                            .await
                            .unwrap()
                            .source;
                    let error = source
                        .effect_instances()
                        .expect_err("dirty/historical pin must not alias");
                    assert_eq!(error.code(), Code::InvalidTarget, "{error:?}");
                    assert!(
                        error.provider_message().contains("Effect pin differs"),
                        "{error:?}"
                    );
                }
            }
            assert_eq!(f.port.baseline(), before);
        }
    });
}

#[test]
fn frozen_pin_alias_requires_both_exact_loaded_descriptors_and_matching_provenance() {
    pollster::block_on(async {
        let f = PinnedEffectFixture::new(false, false).await;
        let prepared = f.prepare().await;
        let source = prepared.source.as_ref();
        let current = source.current_versions[&f.model];
        let pin = ResourceVersion {
            asset: f.model,
            revision: f.model_saved,
        };
        let mut missing_proof = source.clone();
        missing_proof
            .provenance
            .as_mut()
            .unwrap()
            .resources
            .remove(&pin);
        assert!(
            missing_proof
                .resolve_effect_current_version(f.model_pin())
                .is_err()
        );
        let mut missing_body = source.clone();
        missing_body.effect_models.remove(&pin);
        assert!(
            missing_body
                .resolve_effect_current_version(f.model_pin())
                .is_err()
        );
        let mut changed = source.clone();
        let SceneSourceProvenance::Author { fingerprint, .. } = changed
            .provenance
            .as_mut()
            .unwrap()
            .resources
            .get_mut(&current)
            .unwrap()
        else {
            panic!()
        };
        *fingerprint = BlobId::for_bytes(b"different confirmed Model descriptor");
        assert!(
            changed
                .resolve_effect_current_version(f.model_pin())
                .is_err()
        );
        let mut foreign = source.clone();
        let SceneSourceProvenance::Published { revision, .. } = foreign
            .provenance
            .as_mut()
            .unwrap()
            .resources
            .get_mut(&pin)
            .unwrap()
        else {
            panic!()
        };
        *revision = f.animation_saved;
        assert!(
            foreign
                .resolve_effect_current_version(f.model_pin())
                .is_err()
        );
        let mut stale_project = source.clone();
        let SceneSourceProvenance::Author {
            project_revision, ..
        } = stale_project
            .provenance
            .as_mut()
            .unwrap()
            .resources
            .get_mut(&current)
            .unwrap()
        else {
            panic!()
        };
        *project_revision = ProjectRevision::new(source.project_revision.value() + 1);
        assert!(
            stale_project
                .resolve_effect_current_version(f.model_pin())
                .is_err()
        );
        let mut missing_clip = source.clone();
        missing_clip.animations.remove(&ResourceVersion {
            asset: f.animation,
            revision: f.animation_saved,
        });
        assert!(
            missing_clip
                .resolve_effect_current_version(f.clip_pin())
                .is_err()
        );
    });
}
