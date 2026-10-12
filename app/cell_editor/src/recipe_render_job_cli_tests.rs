use super::*;
use cell_project::ProjectSessionQueryPort;
#[test]
fn container_preflight_uses_linear_row_budget_and_rejects_debug_without_mutation() {
    pollster::block_on(async {
        let (_dir, options, writer) = inspect::tests::saved_job_fixture().await;
        let history = writer.history_state();
        let revision = writer.revision();
        let prepared = inspect::prepare_recipe(options, Default::default())
            .await
            .unwrap();
        let mut png = CpuLedger::new(0).unwrap();
        preflight_output(prepared.input(), &mut png).unwrap();
        let mut exr = CpuLedger::new(0).unwrap();
        preflight_output_container(prepared.input(), &mut exr, OutputFormat::Exr).unwrap();
        assert!(exr.peak <= png.peak);
        let mut definition = prepared.input.source().definition().clone();
        definition.settings.trace.diagnostic = cell_3d::render_recipe::RecipeDiagnostic::Normals;
        let author = prepared.input.source().author_key();
        let source = Arc::new(
            crate::render_recipe_input::freeze_recipe_input(
                &prepared.session,
                crate::render_recipe_input::RecipeInputRequest {
                    project: author.project,
                    asset: author.asset,
                    project_revision: author.project_revision,
                    author_revision: author.author_revision,
                    author_cursor: author.author_cursor,
                    definition,
                },
                Default::default(),
                Arc::new(scene_editor::resource_cache::ResourceCache::default()),
                None,
            )
            .await
            .unwrap(),
        );
        let debug = crate::trace_recipe_input::build_trace_recipe_input(
            source,
            Default::default(),
            &|| false,
        )
        .unwrap();
        assert!(
            preflight_output_container(&debug, &mut exr, OutputFormat::Exr)
                .unwrap_err()
                .contains("without shadow catcher")
        );
        assert_eq!(writer.history_state(), history);
        assert_eq!(writer.revision(), revision);
    });
}
#[test]
fn render_payload_ledger_boundary_and_overflow_do_not_allocate() {
    let ledger = CpuLedger::new(0).unwrap();
    let mut exact = ledger;
    exact.admit(&[CPU_CAP - exact.base]).unwrap();
    assert_eq!(exact.peak, CPU_CAP);
    assert!(exact.admit(&[CPU_CAP - exact.base + 1]).is_err());
    assert_eq!(exact.peak, CPU_CAP);
    assert!(exact.admit(&[u64::MAX, 1]).is_err());
    assert!(CpuLedger::new(CPU_CAP).is_err());
}
#[test]
fn real_saved_recipe_preparation_is_shared_readonly_and_denoise_policy_is_explicit() {
    pollster::block_on(async {
        let (_dir, options, writer) = inspect::tests::saved_job_fixture().await;
        let history = writer.history_state();
        let revision = writer.revision();
        let prepared = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        assert_eq!(
            prepared.session.access_mode().unwrap(),
            cell_project::ProjectAccessMode::ReadOnly
        );
        assert!(!options.out.exists());
        assert_eq!(writer.history_state(), history);
        assert_eq!(writer.revision(), revision);
        validate_output(prepared.input()).unwrap();
        let mut output = prepared.input.output().clone();
        output.denoise = RecipeDenoise::Oidn;
        assert!(
            validate_output_profile(&output, prepared.input.settings())
                .unwrap_err()
                .contains("not replaced")
        );
        output.denoise = RecipeDenoise::Off;
        output.size = [8192, 8192];
        assert!(validate_output_profile(&output, prepared.input.settings()).is_err());
        let token = CancellationToken::default();
        token.cancel();
        let error = render_recipe(options, token).await.err().unwrap();
        assert!(!error.gpu_unsettled());
        assert!(error.to_string().contains("cancelled"));
    });
}

async fn saved_fixture_with_output(
    environment: cell_3d::render_recipe::RecipeEnvironment,
    size: [u32; 2],
    samples_per_pixel: u32,
) -> (
    tempfile::TempDir,
    Options,
    Arc<cell_project::DesktopProjectSession>,
) {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus};
    let (dir, options, writer) = inspect::tests::saved_job_fixture().await;
    let project = writer.manifest().project_id;
    let author = writer
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: options.recipe_asset,
                expected_project_revision: writer.revision(),
                max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
            },
            Default::default(),
        )
        .await
        .unwrap();
    let mut definition = cell_3d::render_recipe::RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.environment = environment;
    definition.settings.output.size = size;
    definition.settings.output.samples_per_pixel = samples_per_pixel;
    definition.settings.output.batch_pixels = 64;
    let request = asset_preview::render_recipe_inspector::RecipeApplyRequest {
        options_generation: 0,
        version: asset_preview::render_recipe_inspector::RecipeAuthorVersion {
            project,
            asset: options.recipe_asset,
            project_revision: writer.revision(),
            author_revision: author.document.revision,
        },
        lease: asset_preview::render_recipe_inspector::RecipeViewLease {
            session_generation: 0,
            view_generation: 0,
        },
        target: scene_editor::render_recipe_root_ref(options.recipe_asset),
        definition,
    };
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: options.recipe_asset,
                    request: request
                        .semantic_request(SequenceIdGenerator::new(317771).generate())
                        .unwrap()
                },
                "Save small CLI author recipe"
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        writer
            .execute_command(ProjectCommand::SaveAll, "Save small output")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    (dir, options, writer)
}
async fn small_saved_fixture_with_environment(
    environment: cell_3d::render_recipe::RecipeEnvironment,
) -> (
    tempfile::TempDir,
    Options,
    Arc<cell_project::DesktopProjectSession>,
) {
    saved_fixture_with_output(environment, [16, 16], 2).await
}
async fn small_saved_fixture() -> (
    tempfile::TempDir,
    Options,
    Arc<cell_project::DesktopProjectSession>,
) {
    small_saved_fixture_with_environment(cell_3d::render_recipe::RecipeEnvironment::Builtin {
        profile: cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio,
    })
    .await
}
#[test]
fn saved_small_fixture_is_an_author_command_not_a_cli_override() {
    pollster::block_on(async {
        let (_dir, options, writer) = small_saved_fixture().await;
        let history = writer.history_state();
        let source = inspect::prepare_recipe(options, Default::default())
            .await
            .unwrap();
        assert!(matches!(
            source.input.source().definition().environment,
            cell_3d::render_recipe::RecipeEnvironment::Builtin {
                profile: cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio
            }
        ));
        assert_eq!(source.input.output().size, [16, 16]);
        assert_eq!(source.input.output().samples_per_pixel, 2);
        assert_eq!(source.input.output().batch_pixels, 64);
        assert_eq!(writer.history_state(), history);
    });
}
#[test]
#[ignore = "requires exclusive small Metal functional window; not performance"]
fn cli_render_shared_job_gpu_png_two_abis_and_pending_cancel() {
    use sha2::Digest;
    pollster::block_on(async {
        let (dir, mut options, writer) = small_saved_fixture().await;
        let kept = dir.keep();
        let history = writer.history_state();
        let revision = writer.revision();
        let qualified = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        let expected = qualified.input.source().definition().clone();
        test_hooks::QUALIFIED_PLANS.with(|count| count.set(0));
        for (abi, label) in [
            (TraceAbi::Compact4, "compact4"),
            (TraceAbi::Extended8, "extended8"),
        ] {
            options.abi = abi;
            options.out = kept.join(label);
            let result = render_recipe(options.clone(), Default::default())
                .await
                .unwrap();
            let bytes = std::fs::read(options.out.join("image.png")).unwrap();
            let decoded = image::load_from_memory(&bytes).unwrap().into_rgba8();
            assert_eq!(decoded.dimensions(), (16, 16));
            assert!(decoded.pixels().any(|p| p.0[..3].iter().any(|v| *v > 0)));
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(result.report_path).unwrap()).unwrap();
            assert_eq!(report["gpu_backend"], "Metal");
            assert_eq!(report["actual_abi"], label);
            assert_eq!(report["requested_abi"], label);
            assert_eq!(report["completed_spp"], 2);
            assert_eq!(report["min_spp"], 2);
            assert_eq!(report["max_spp"], 2);
            assert_eq!(report["mean_spp"], 2.);
            assert_eq!(report["invalid_samples"], 0);
            let definition: cell_3d::render_recipe::AuthorRecipeDefinition =
                serde_json::from_value(report["definition"].clone()).unwrap();
            assert_eq!(definition, expected);
            assert_eq!(
                definition.settings.camera.origin.map(f64::to_bits),
                expected.settings.camera.origin.map(f64::to_bits)
            );
            assert_eq!(report["gpu_validation_verified"], true);
            assert_eq!(
                report["image_sha256"],
                format!("{:x}", sha2::Sha256::digest(&bytes))
            );
            assert_eq!(report["gpu_pending_frames"], 0);
            test_hooks::QUALIFIED_PLANS.with(|count| assert!(count.get() > 0));
            assert!(
                render_recipe(options.clone(), Default::default())
                    .await
                    .unwrap_err()
                    .to_string()
                    .contains("already exists")
            );
        }
        for readback in [false, true] {
            options.out = kept.join(if readback {
                "cancel-readback"
            } else {
                "cancel-sampling"
            });
            let token = CancellationToken::default();
            let injected = token.clone();
            let observed = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mark = observed.clone();
            test_hooks::AFTER_SUBMIT.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |job, sampling, mapped| {
                    if (readback && (!mapped || job.completed_spp() != job.target_spp))
                        || (!readback && !sampling)
                    {
                        return false;
                    }
                    assert!(job.pending());
                    mark.store(true, std::sync::atomic::Ordering::SeqCst);
                    injected.cancel();
                    true
                }))
            });
            let failure = render_recipe(options.clone(), token).await.unwrap_err();
            assert!(observed.load(std::sync::atomic::Ordering::SeqCst));
            assert!(failure.to_string().contains("cancelled"));
            assert!(!failure.gpu_unsettled());
            assert!(!options.out.exists());
        }
        options.out = kept.join("readback-budget-refusal");
        test_hooks::AFTER_SUBMIT.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(|job, _sampling, mapped| {
                if !mapped {
                    return false;
                }
                assert!(job.pending());
                test_hooks::REFUSE_READBACK.with(|flag| flag.set(true));
                true
            }))
        });
        let failure = render_recipe(options.clone(), Default::default())
            .await
            .unwrap_err();
        assert!(failure.to_string().contains("admission refusal"));
        assert!(!failure.gpu_unsettled());
        assert!(!options.out.exists());
        assert_eq!(writer.history_state(), history);
        assert_eq!(writer.revision(), revision);
        for kind in [GpuErrorKind::OutOfMemory, GpuErrorKind::Internal] {
            options.out = kept.join(format!("injected-{kind:?}"));
            test_hooks::AFTER_SUBMIT.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |job, sampling, _| {
                    if !sampling {
                        return false;
                    }
                    assert!(job.pending());
                    test_hooks::INJECT_GPU_ERROR.with(|inject| inject.set(Some(kind)));
                    true
                }))
            });
            let error = render_recipe(options.clone(), Default::default())
                .await
                .unwrap_err();
            assert!(error.to_string().contains(&format!("{kind:?}")));
            assert!(!error.gpu_unsettled());
            assert!(!options.out.exists());
        }
        options.out = kept.join("static-profile-readback-drift");
        test_hooks::IMAGE_DECODES.with(|count| count.set(0));
        let before_drift = Arc::new(std::sync::atomic::AtomicUsize::new(usize::MAX));
        let observed = before_drift.clone();
        test_hooks::AFTER_SUBMIT.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move |job, _sampling, mapped| {
                if !mapped || job.completed_spp() != job.target_spp {
                    return false;
                }
                assert!(job.pending());
                let count = test_hooks::IMAGE_DECODES.with(|count| count.get());
                observed.store(count, std::sync::atomic::Ordering::SeqCst);
                test_hooks::DRIFT_PROFILE.with(|drift| drift.set(true));
                true
            }))
        });
        let failure = render_recipe(options.clone(), Default::default())
            .await
            .unwrap_err();
        assert!(failure.to_string().contains("static recipe profile"));
        assert!(!failure.gpu_unsettled());
        assert!(!options.out.exists());
        let old_decodes = before_drift.load(std::sync::atomic::Ordering::SeqCst);
        assert_ne!(old_decodes, usize::MAX);
        test_hooks::IMAGE_DECODES.with(|count| assert_eq!(count.get(), old_decodes));
        let (black_dir, black_options, _black_writer) =
            small_saved_fixture_with_environment(cell_3d::render_recipe::RecipeEnvironment::None)
                .await;
        let _kept_black = black_dir.keep();
        let black = render_recipe(black_options.clone(), Default::default())
            .await
            .unwrap();
        let pixels = image::open(black_options.out.join("image.png"))
            .unwrap()
            .into_rgba8();
        assert!(pixels.pixels().all(|p| p.0[..3] == [0, 0, 0]));
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(black.report_path).unwrap()).unwrap();
        assert_eq!(report["environment"]["kind"], "black");
        assert_eq!(report["min_spp"], 2);
        assert_eq!(report["invalid_samples"], 0);
        // Preserve the real saved author project for separate actual CLI invocation.
        std::fs::write(
            "/Volumes/App/codex/Cell-raytrace-qa/rt8/formal-cli/render-binary-fixture.txt",
            format!(
                "{}\n{}\n",
                kept.join("Input.cell").display(),
                options.recipe_asset
            ),
        )
        .unwrap();
    });
}

#[test]
fn bounded_gpu_error_record_preserves_first_kind_utf8_and_async_terminal_flag() {
    for kind in [
        GpuErrorKind::Validation,
        GpuErrorKind::OutOfMemory,
        GpuErrorKind::Internal,
    ] {
        let errors = Arc::new(GpuErrors::default());
        assert!(errors.check().is_ok());
        let observed = errors.clone();
        std::thread::spawn(move || {
            let message = "错误".repeat(1024);
            let source = Box::new(std::io::Error::other("injected source"));
            let error = match kind {
                GpuErrorKind::Validation => wgpu::Error::Validation {
                    source,
                    description: message,
                },
                GpuErrorKind::OutOfMemory => wgpu::Error::OutOfMemory { source },
                GpuErrorKind::Internal => wgpu::Error::Internal {
                    source,
                    description: message,
                },
            };
            observed.error(&error);
        })
        .join()
        .unwrap();
        let original = errors.check().unwrap_err();
        assert!(original.len() <= 550);
        assert!(original.contains(&format!("{kind:?}")));
        errors.record(GpuErrorKind::Internal, format_args!("second error ignored"));
        assert_eq!(errors.check().unwrap_err(), original);
        let first = errors.first.lock().unwrap();
        let record = first.as_ref().unwrap();
        assert!(record.len <= 512);
        assert!(std::str::from_utf8(&record.bytes[..record.len]).is_ok());
        assert_eq!(record.kind, kind);
    }
}

#[test]
fn real_legal_large_saved_recipe_is_refused_before_any_gpu_api_without_override() {
    pollster::block_on(async {
        let (_dir, options, writer) = saved_fixture_with_output(
            cell_3d::render_recipe::RecipeEnvironment::Builtin {
                profile: cell_3d::render_recipe::RecipeBuiltinEnvironment::NeutralStudio,
            },
            [4096, 4096],
            2,
        )
        .await;
        let history = writer.history_state();
        let revision = writer.revision();
        let source = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        assert_eq!(source.input.output().size, [4096, 4096]);
        validate_output(source.input()).unwrap();
        test_hooks::GPU_STARTS.with(|count| count.set(0));
        let result = render_recipe(options.clone(), Default::default())
            .await
            .unwrap_err();
        assert!(result.to_string().contains("preflight readback before GPU"));
        assert!(!result.gpu_unsettled());
        test_hooks::GPU_STARTS.with(|count| assert_eq!(count.get(), 0));
        assert!(!options.out.exists());
        assert_eq!(writer.history_state(), history);
        assert_eq!(writer.revision(), revision);
        let source_again = inspect::prepare_recipe(options, Default::default())
            .await
            .unwrap();
        assert_eq!(source_again.input.output().size, [4096, 4096]);
    });
}

#[test]
fn static_profile_heap_fee_stays_in_every_phase_and_failed_reserve_is_atomic() {
    let mut ledger = CpuLedger {
        base: 100,
        peak: 200,
        managed: None,
    };
    ledger.reserve_owned_heap(40).unwrap();
    assert_eq!((ledger.base, ledger.peak), (140, 200));
    ledger.admit(&[10]).unwrap();
    assert_eq!(ledger.base, 140);
    let before = (ledger.base, ledger.peak);
    assert!(ledger.reserve_owned_heap(u64::MAX).is_err());
    assert_eq!((ledger.base, ledger.peak), before);
    assert!(ledger.reserve_owned_heap(CPU_CAP).is_err());
    assert_eq!((ledger.base, ledger.peak), before);
    ledger.reserve_owned_heap(CPU_CAP - ledger.base).unwrap();
    assert_eq!((ledger.base, ledger.peak), (CPU_CAP, CPU_CAP));
    assert!(ledger.admit(&[1]).is_err());
}
#[test]
fn static_cli_fixed_one_preserves_limits_moved_signal_and_does_not_subscribe_wake() {
    use render::core::frame_resources::GpuReadbackSignal;
    let limits = FrameResourceLimits {
        cpu_prepare_bytes: FRAME_CPU,
        upload_bytes: FRAME_UPLOAD,
    };
    let mut frame = FrameResourceBudget::try_with_readback_capacity(limits, 1).unwrap();
    assert_eq!(frame.limits().cpu_prepare_bytes, FRAME_CPU);
    assert_eq!(frame.limits().upload_bytes, FRAME_UPLOAD);
    let first = GpuReadbackSignal::new();
    frame.register_readback(first.clone()).unwrap();
    frame.register_readback(first.clone()).unwrap();
    assert!(frame.register_readback(GpuReadbackSignal::new()).is_err());
    let moved = frame.take_readback_signals();
    assert_eq!(moved.capacity(), 1);
    assert_eq!(moved.len(), 1);
    assert!(Arc::ptr_eq(&moved[0], &first));
    assert!(!first.is_complete());
    assert!(frame.register_readback(first.clone()).is_err());
    let mut empty = FrameResourceBudget::try_with_readback_capacity(limits, 1).unwrap();
    let moved_empty = empty.take_readback_signals();
    assert_eq!(moved_empty.capacity(), 1);
    assert!(moved_empty.is_empty());
    assert!(empty.register_readback(first).is_err());
}

#[test]
fn managed_prepared_base_does_not_recharge_h_and_rejects_identity_or_cap_mismatch() {
    let mut ledger = CpuLedger::from_prepared_with_reserve(100, 40, 40).unwrap();
    assert_eq!((ledger.base, ledger.peak), (100, 100));
    ledger.admit(&[20]).unwrap();
    assert_eq!((ledger.base, ledger.peak), (100, 120));
    assert!(CpuLedger::from_prepared_with_reserve(100, 40, 41).is_err());
    assert!(CpuLedger::from_prepared_with_reserve(39, 40, 40).is_err());
    assert!(CpuLedger::from_prepared_with_reserve(CPU_CAP + 1, 40, 40).is_err());
    assert_eq!(
        CpuLedger::from_prepared_with_reserve(CPU_CAP, 40, 40)
            .unwrap()
            .base,
        CPU_CAP
    );
}
#[test]
fn prospective_known_reserve_uses_one_limits_and_keeps_incomplete_gaps() {
    use render::pathtrace::RendererManagedMissingBound as Missing;
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let limits = cli_device_limits();
        let plan = RendererManagedPlan::static_recipe(abi, limits).unwrap();
        assert_eq!(plan.known().abi(), abi);
        assert!(same_limits(plan.known().device_limits(), limits));
        assert_eq!(plan.known().readback_capacity(), 1);
        assert_eq!(
            plan.profile_evidence(),
            StaticRecipeProfileEvidence::Prospective
        );
        let reserve = caller_known_reserve(&plan).unwrap();
        assert!(reserve > plan.known_heap_reserve_bytes() + FRAME_CPU + FRAME_UPLOAD);
        assert!(
            plan.missing()
                .contains(Missing::SourceLoaderPhaseBeforeFactoryAdmission)
        );
        assert!(
            plan.missing()
                .contains(Missing::NativeDriverAndExternalActors)
        );
        assert!(validate_qualified_plan(&plan, &plan).is_err());
        let RendererManagedPlan::Incomplete(_) = plan;
    }
}

#[test]
fn owner_probe_guard_clears_test_callback_without_gpu() {
    test_hooks::AFTER_SUBMIT.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(|_, _, _| false));
    });
    let guard = test_hooks::OwnerProbeGuard;
    drop(guard);
    test_hooks::AFTER_SUBMIT.with(|hook| assert!(hook.borrow().is_none()));
    test_hooks::OWNER_PROBE.with(|probe| assert!(probe.borrow().is_none()));
}

async fn fresh_owner_replacement_domain() -> Arc<DeviceResources> {
    let instance = Arc::new(wgpu::Instance::new(
        wgpu::InstanceDescriptor::new_without_display_handle(),
    ));
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(adapter.get_info().backend, wgpu::Backend::Metal);
    let profile = for_adapter(
        &adapter,
        GpuRequirements {
            required_compute_storage_buffers: 4,
            preferred_compute_storage_buffers: 4,
        },
    )
    .unwrap();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("CLI owner replacement fresh spare device"),
            required_limits: profile.limits,
            ..Default::default()
        })
        .await
        .unwrap();
    DeviceResources::new(instance, device, queue, cli_device_limits())
}

#[test]
#[ignore = "exclusive small Metal window; only two pending public-owner replacement cases"]
fn cli_static_profile_pending_public_owner_replacement_gpu() {
    use cell_project::ProjectAuthorDocumentRequest;
    use render::pathtrace::tracer::PathTracer;
    use std::{cell::RefCell, rc::Rc};
    pollster::block_on(async {
        let (dir, mut options, writer) = small_saved_fixture().await;
        let kept = dir.keep();
        options.abi = TraceAbi::Compact4;
        let history = writer.history_state();
        let revision = writer.revision();
        let author_request = ProjectAuthorDocumentRequest {
            project: writer.manifest().project_id,
            asset: options.recipe_asset,
            expected_project_revision: revision,
            max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
        };
        let before = writer
            .read_author_document(author_request.clone(), Default::default())
            .await
            .unwrap();
        let prepared = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        assert_eq!(prepared.input.output().size, [16, 16]);
        assert_eq!(prepared.input.output().samples_per_pixel, 2);
        for replace_tracer in [false, true] {
            let label = if replace_tracer { "tracer" } else { "domain" };
            options.out = kept.join(format!("pending-replace-{label}"));
            let spare = fresh_owner_replacement_domain().await;
            let replacement = if replace_tracer {
                test_hooks::OwnerReplacement::Tracer(
                    PathTracer::new_with_abi(
                        spare.clone(),
                        prepared.input.prepared().clone(),
                        16,
                        16,
                        TraceAbi::Compact4,
                    )
                    .unwrap(),
                )
            } else {
                test_hooks::OwnerReplacement::Domain(spare.clone())
            };
            let probe = Rc::new(RefCell::new(test_hooks::OwnerProbe {
                replacement: Some(replacement),
                spare,
                original: None,
                old_tracer: None,
                armed: false,
                replaced: false,
                original_polls: 0,
                wrong_polls: 0,
                after_fault_submissions: 0,
                after_fault_encode_attempts: 0,
            }));
            let guard = test_hooks::install_owner_probe(probe.clone());
            test_hooks::IMAGE_ADMISSIONS.with(|count| count.set(0));
            test_hooks::IMAGE_DECODES.with(|count| count.set(0));
            let observed = probe.clone();
            test_hooks::AFTER_SUBMIT.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |job, _, mapped| {
                    if !mapped {
                        return false;
                    }
                    assert!(job.pending());
                    let original = job.cleanup_device_resources().clone();
                    assert!(original.has_pending_frames());
                    let probe = &mut *observed.borrow_mut();
                    assert!(!Arc::ptr_eq(&original, &probe.spare));
                    assert!(!probe.spare.has_pending_frames());
                    probe.original = Some(original);
                    probe.armed = true;
                    test_hooks::IMAGE_ADMISSIONS.with(|count| assert_eq!(count.get(), 0));
                    test_hooks::IMAGE_DECODES.with(|count| assert_eq!(count.get(), 0));
                    true
                }));
            });
            let failure = render_recipe(options.clone(), Default::default())
                .await
                .unwrap_err();
            assert!(
                failure.to_string().contains("static recipe profile"),
                "{failure}"
            );
            assert!(!failure.gpu_unsettled(), "{failure}");
            let state = probe.borrow();
            assert!(state.armed && state.replaced);
            assert!(state.original_polls > 0);
            assert_eq!(state.wrong_polls, 0);
            assert_eq!(state.after_fault_submissions, 0);
            assert_eq!(state.after_fault_encode_attempts, 0);
            assert_eq!(state.old_tracer.is_some(), replace_tracer);
            let original = state.original.as_ref().unwrap();
            assert!(!original.has_pending_frames());
            let metadata = original.budget().cpu_metadata().unwrap();
            assert_eq!(metadata.retiring.frames, 0);
            assert_eq!(metadata.retiring.batches, 0);
            assert!(!state.spare.has_pending_frames());
            test_hooks::IMAGE_ADMISSIONS.with(|count| assert_eq!(count.get(), 0));
            test_hooks::IMAGE_DECODES.with(|count| assert_eq!(count.get(), 0));
            assert!(!options.out.exists());
            for name in [
                "image.png",
                "image.partial.png",
                "report.json",
                "report.partial.json",
            ] {
                assert!(!options.out.join(name).exists());
            }
            eprintln!(
                "owner-replace {label}: original_polls={} wrong_polls={} post_fault_submits={} post_fault_encode_attempts={} retiring_frames={} retiring_batches={} admissions=0 decodes=0 output_absent=true",
                state.original_polls,
                state.wrong_polls,
                state.after_fault_submissions,
                state.after_fault_encode_attempts,
                metadata.retiring.frames,
                metadata.retiring.batches,
            );
            drop(state);
            drop(guard);
            // The fixture-owned displaced tracer is dropped only after the real
            // original-domain frames and retiring batches above have settled.
            drop(probe);
            assert_eq!(writer.history_state(), history);
            assert_eq!(writer.revision(), revision);
            let after = writer
                .read_author_document(author_request.clone(), Default::default())
                .await
                .unwrap();
            assert_eq!(after.document.bytes, before.document.bytes);
        }
    });
}

async fn thin_saved_author_bytes(
    session: &cell_project::DesktopProjectSession,
    asset: db::AssetId,
) -> Vec<u8> {
    session
        .read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.revision(),
                max_bytes: 1024 * 1024,
            },
            Default::default(),
        )
        .await
        .unwrap()
        .document
        .bytes
        .to_vec()
}
async fn save_thin_recipe_quality(
    writer: &cell_project::DesktopProjectSession,
    recipe: db::AssetId,
    roulette: u32,
) {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus};
    let author = writer
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: writer.manifest().project_id,
                asset: recipe,
                expected_project_revision: writer.revision(),
                max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
            },
            Default::default(),
        )
        .await
        .unwrap();
    let mut definition = cell_3d::render_recipe::RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.settings.trace.max_bounces = 2;
    definition.settings.trace.diffuse_bounces = 2;
    definition.settings.trace.glossy_bounces = 2;
    definition.settings.trace.roulette_start = roulette;
    definition.settings.trace.background = cell_3d::render_recipe::RecipeBackground::Environment;
    definition.settings.trace.diagnostic = cell_3d::render_recipe::RecipeDiagnostic::Beauty;
    definition.settings.trace.shadow_catcher = None;
    definition.settings.trace.grounded_background = None;
    definition.settings.output.denoise = RecipeDenoise::Off;
    let request = asset_preview::render_recipe_inspector::RecipeApplyRequest {
        options_generation: 0,
        version: asset_preview::render_recipe_inspector::RecipeAuthorVersion {
            project: writer.manifest().project_id,
            asset: recipe,
            project_revision: writer.revision(),
            author_revision: author.document.revision,
        },
        lease: asset_preview::render_recipe_inspector::RecipeViewLease {
            session_generation: 0,
            view_generation: 0,
        },
        target: scene_editor::render_recipe_root_ref(recipe),
        definition,
    };
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: recipe,
                    request: request
                        .semantic_request(
                            SequenceIdGenerator::new(813171 + u128::from(roulette)).generate()
                        )
                        .unwrap(),
                },
                "Save exact Thin recipe quality",
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied,
    );
    assert_eq!(
        writer
            .execute_command(ProjectCommand::SaveAll, "Save Thin quality")
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
}
async fn small_saved_thin_fixture() -> (
    tempfile::TempDir,
    Options,
    Arc<cell_project::DesktopProjectSession>,
    db::AssetId,
) {
    use cell_3d::asset::{AssetData, AssetDocument};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_project::{ProjectAuthorDocumentRequest, ProjectCommand, ProjectCommandStatus};
    let (dir, options, writer) = small_saved_fixture().await;
    let material = writer
        .current_catalog()
        .asset_by_path(&db::AssetPath::new("Material.cellmaterial").unwrap())
        .unwrap()
        .id;
    let author = writer
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: writer.manifest().project_id,
                asset: material,
                expected_project_revision: writer.revision(),
                max_bytes: 1024 * 1024,
            },
            Default::default(),
        )
        .await
        .unwrap();
    let AssetData::Material(body) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!("real saved material");
    };
    let mut edit = scene_editor::MaterialDefinitionEdit::from_material(&body).unwrap();
    edit.base.base_color = [1.; 4];
    edit.base.roughness = 0.;
    edit.base.metallic = 0.;
    edit.extensions.ior = 1.;
    edit.extensions.transmission.factor = 1.;
    edit.double_sided = true;
    assert!(edit.textures.is_empty());
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: material,
                    request: edit
                        .semantic_request(
                            material,
                            author.document.revision,
                            SequenceIdGenerator::new(813169).generate()
                        )
                        .unwrap(),
                },
                "Author controlled smooth double-sided Thin material"
            )
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    save_thin_recipe_quality(&writer, options.recipe_asset, 2).await;
    (dir, options, writer, material)
}
async fn assert_thin_readonly_reopen(
    root: &std::path::Path,
    recipe: db::AssetId,
    material: db::AssetId,
    recipe_bytes: &[u8],
    material_bytes: &[u8],
) {
    let reopened =
        cell_project::DesktopProjectSession::open(root, cell_project::ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
    reopened
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    reopened
        .register_domain_adapter(Arc::new(scene_editor::RenderRecipeProjectAdapter::new()))
        .unwrap();
    assert_eq!(
        thin_saved_author_bytes(&reopened, recipe).await,
        recipe_bytes
    );
    assert_eq!(
        thin_saved_author_bytes(&reopened, material).await,
        material_bytes
    );
}
#[test]
fn formal_saved_thin_source_and_quality_are_qualified_without_gpu_or_author_override() {
    use cell_3d::asset::{AlphaMode, AssetData, AssetDocument, MaterialModel};
    pollster::block_on(async {
        let (_dir, mut options, writer, material) = small_saved_thin_fixture().await;
        let history = writer.history_state();
        let revision = writer.revision();
        let recipe_bytes = thin_saved_author_bytes(&writer, options.recipe_asset).await;
        let material_bytes = thin_saved_author_bytes(&writer, material).await;
        let prepared = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        assert_eq!(
            prepared.session.access_mode().unwrap(),
            cell_project::ProjectAccessMode::ReadOnly
        );
        assert!(
            prepared
                .input
                .source()
                .belongs_to_session(&prepared.session)
        );
        let snapshot = prepared.input.source().model();
        let model = &snapshot.models[&snapshot.root];
        let primitive = &model.meshes[0].primitives[0];
        assert!(primitive.normals.is_none());
        assert_eq!(primitive.positions.count, 3);
        assert_eq!(primitive.indices.count, 3);
        assert_eq!(primitive.bounds.min, [0.; 3]);
        assert_eq!(primitive.bounds.max, [1., 1., 0.]);
        assert_eq!(model.nodes[0].transform, Default::default());
        let AssetData::Material(actual) = AssetDocument::decode(&material_bytes).unwrap().data
        else {
            panic!("saved material");
        };
        assert_eq!(actual.alpha, AlphaMode::Opaque);
        assert!(actual.double_sided);
        assert!(actual.textures.is_empty());
        assert!(
            matches!(actual.model, MaterialModel::Pbr {roughness:0.,metallic:0.,extensions,..} if extensions.ior == 1. && extensions.transmission.factor == 1.)
        );
        let settings = prepared.input.settings();
        assert_eq!(
            (
                settings.max_bounces,
                settings.diffuse_bounces,
                settings.glossy_bounces,
                settings.roulette_start
            ),
            (2, 2, 2, 2)
        );
        assert_eq!((settings.debug_mode, settings.background_mode), (0, 0));
        assert_eq!(prepared.input.output().denoise, RecipeDenoise::Off);
        validate_output(prepared.input()).unwrap();
        assert_thin_readonly_reopen(
            &options.project,
            options.recipe_asset,
            material,
            &recipe_bytes,
            &material_bytes,
        )
        .await;
        assert_eq!(writer.history_state(), history);
        assert_eq!(writer.revision(), revision);
        // Author-valid RR=1 is deliberately below actual Thin M=2. The formal
        // Command accepts and saves it; renderer eligibility rejects it unchanged.
        save_thin_recipe_quality(&writer, options.recipe_asset, 1).await;
        let bad_bytes = thin_saved_author_bytes(&writer, options.recipe_asset).await;
        let bad_history = writer.history_state();
        let bad_revision = writer.revision();
        options.out = options.out.with_file_name("ThinBadRouletteCPU");
        test_hooks::GPU_STARTS.with(|count| count.set(0));
        let error = render_recipe(options.clone(), Default::default())
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("D/G/RR >= max bounces"),
            "{error}"
        );
        test_hooks::GPU_STARTS.with(|count| assert_eq!(count.get(), 0));
        assert!(!error.gpu_unsettled());
        assert!(!options.out.exists());
        assert_eq!(
            thin_saved_author_bytes(&writer, options.recipe_asset).await,
            bad_bytes
        );
        assert_eq!(writer.history_state(), bad_history);
        assert_eq!(writer.revision(), bad_revision);
        assert_thin_readonly_reopen(
            &options.project,
            options.recipe_asset,
            material,
            &bad_bytes,
            &material_bytes,
        )
        .await;
    });
}
#[test]
#[ignore = "exclusive tiny Metal formal Project Thin CLI two-ABI output window"]
fn formal_saved_thin_cli_gpu_two_abis_png_report_and_invalid_roulette() {
    use sha2::Digest;
    pollster::block_on(async {
        let (dir, mut options, writer, material) = small_saved_thin_fixture().await;
        let kept = dir.keep();
        let history = writer.history_state();
        let revision = writer.revision();
        let recipe_bytes = thin_saved_author_bytes(&writer, options.recipe_asset).await;
        let material_bytes = thin_saved_author_bytes(&writer, material).await;
        let prepared = inspect::prepare_recipe(options.clone(), Default::default())
            .await
            .unwrap();
        let expected = prepared.input.source().definition().clone();
        let expected_model = prepared.input.source().model().root;
        let mut previous_png = None;
        for (abi, label) in [
            (TraceAbi::Compact4, "compact4"),
            (TraceAbi::Extended8, "extended8"),
        ] {
            options.abi = abi;
            options.out = kept.join(format!("thin-{label}"));
            let result = render_recipe(options.clone(), Default::default())
                .await
                .unwrap();
            let png = std::fs::read(options.out.join("image.png")).unwrap();
            let decoded = image::load_from_memory(&png).unwrap().into_rgba8();
            assert_eq!(decoded.dimensions(), (16, 16));
            assert!(decoded.pixels().any(|p| p.0[..3].iter().any(|c| *c > 0)));
            if let Some(previous) = &previous_png {
                assert_eq!(&png, previous);
            }
            previous_png = Some(png.clone());
            let report: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&result.report_path).unwrap()).unwrap();
            assert_eq!(report["gpu_backend"], "Metal");
            assert_eq!(report["actual_abi"], label);
            assert_eq!(report["requested_abi"], label);
            assert_eq!(report["completed_spp"], 2);
            assert_eq!(report["min_spp"], 2);
            assert_eq!(report["max_spp"], 2);
            assert_eq!(report["mean_spp"], 2.);
            assert_eq!(report["invalid_samples"], 0);
            assert_eq!(report["gpu_pending_frames"], 0);
            assert_eq!(report["gpu_validation_verified"], true);
            assert_eq!(
                report["image_sha256"],
                format!("{:x}", sha2::Sha256::digest(&png))
            );
            let definition: cell_3d::render_recipe::AuthorRecipeDefinition =
                serde_json::from_value(report["definition"].clone()).unwrap();
            assert_eq!(definition, expected);
            assert_eq!(report["model_asset"], expected_model.asset.to_string());
            assert_eq!(
                report["model_revision"],
                expected_model.revision.to_string()
            );
            assert_eq!(writer.history_state(), history);
            assert_eq!(writer.revision(), revision);
            assert_eq!(
                thin_saved_author_bytes(&writer, options.recipe_asset).await,
                recipe_bytes
            );
            assert_eq!(
                thin_saved_author_bytes(&writer, material).await,
                material_bytes
            );
            eprintln!(
                "formal-thin {label}: fixture={} image_sha256={:x} spp=2 invalid=0 pending=0 saved_unchanged=true",
                options.project.display(),
                sha2::Sha256::digest(&png)
            );
        }
        assert_thin_readonly_reopen(
            &options.project,
            options.recipe_asset,
            material,
            &recipe_bytes,
            &material_bytes,
        )
        .await;
        save_thin_recipe_quality(&writer, options.recipe_asset, 1).await;
        let bad_bytes = thin_saved_author_bytes(&writer, options.recipe_asset).await;
        let bad_history = writer.history_state();
        let bad_revision = writer.revision();
        options.out = kept.join("thin-invalid-roulette");
        test_hooks::GPU_STARTS.with(|count| count.set(0));
        let failure = render_recipe(options.clone(), Default::default())
            .await
            .unwrap_err();
        assert!(
            failure.to_string().contains("D/G/RR >= max bounces"),
            "{failure}"
        );
        test_hooks::GPU_STARTS.with(|count| assert_eq!(count.get(), 0));
        assert!(!failure.gpu_unsettled());
        assert!(!options.out.exists());
        assert_eq!(writer.history_state(), bad_history);
        assert_eq!(writer.revision(), bad_revision);
        assert_eq!(
            thin_saved_author_bytes(&writer, options.recipe_asset).await,
            bad_bytes
        );
        assert_eq!(
            thin_saved_author_bytes(&writer, material).await,
            material_bytes
        );
        assert_thin_readonly_reopen(
            &options.project,
            options.recipe_asset,
            material,
            &bad_bytes,
            &material_bytes,
        )
        .await;
        eprintln!(
            "formal-thin invalid-RR: saved_rr=1 max_bounces=2 gpu_starts=0 output_absent=true saved_unchanged=true fixture={}",
            options.project.display()
        );
    });
}

// Own bounded source fixtures exercise the source-to-author-to-Job caller path.
// They do not replace or modify the unsupported original Veach room.
#[derive(Clone, Copy)]
struct EmissiveStrengthCase {
    label: &'static str,
    factor: [f64; 3],
    strength: Option<f64>,
    texture: Option<[u8; 4]>,
}
fn emissive_strength_cases() -> [EmissiveStrengthCase; 6] {
    [
        EmissiveStrengthCase {
            label: "default-one",
            factor: [0.125, 0.5, 1.],
            strength: None,
            texture: None,
        },
        EmissiveStrengthCase {
            label: "zero",
            factor: [0.25, 0.5, 1.],
            strength: Some(0.),
            texture: None,
        },
        EmissiveStrengthCase {
            label: "veach-white-523",
            factor: [1.; 3],
            strength: Some(523.258),
            texture: None,
        },
        EmissiveStrengthCase {
            label: "veach-color-12048",
            factor: [1., 0.7142842914294251, 0.5142851214289271],
            strength: Some(12048.2),
            texture: None,
        },
        EmissiveStrengthCase {
            label: "white-texture-523",
            factor: [0.125, 0.5, 1.],
            strength: Some(523.258),
            texture: Some([255; 4]),
        },
        EmissiveStrengthCase {
            label: "colored-texture-source",
            factor: [1., 0.7142842914294251, 0.5142851214289271],
            strength: Some(12048.2),
            texture: Some([128, 64, 32, 255]),
        },
    ]
}
fn emissive_quad_glb(case: EmissiveStrengthCase) -> Vec<u8> {
    use serde_json::json;
    let mut binary = Vec::new();
    for position in [
        [-10f32, -10., 0.],
        [10., -10., 0.],
        [10., 10., 0.],
        [-10., 10., 0.],
    ] {
        for value in position {
            binary.extend(value.to_le_bytes());
        }
    }
    for _ in 0..4 {
        for value in [0f32, 0., 1.] {
            binary.extend(value.to_le_bytes());
        }
    }
    for uv in [[0f32, 0.], [1., 0.], [1., 1.], [0., 1.]] {
        for value in uv {
            binary.extend(value.to_le_bytes());
        }
    }
    for index in [0u16, 1, 2, 0, 2, 3] {
        binary.extend(index.to_le_bytes());
    }
    assert_eq!(binary.len(), 140);
    let payload = case
        .strength
        .map_or_else(|| json!({}), |value| json!({"emissiveStrength":value}));
    let mut source = json!({
        "asset":{"version":"2.0"},"scene":0,
        "extensionsUsed":["KHR_materials_emissive_strength"],
        "extensionsRequired":["KHR_materials_emissive_strength"],
        "scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3,"material":0}]}],
        "materials":[{"name":case.label,"pbrMetallicRoughness":{"baseColorFactor":[0.,0.,0.,1.],"metallicFactor":0.,"roughnessFactor":1.},
            "emissiveFactor":case.factor,"extensions":{"KHR_materials_emissive_strength":payload}}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48},{"buffer":0,"byteOffset":48,"byteLength":48},
            {"buffer":0,"byteOffset":96,"byteLength":32},{"buffer":0,"byteOffset":128,"byteLength":12}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-10.,-10.,0.],"max":[10.,10.,0.]},
            {"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"},
            {"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"},
            {"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}]
    });
    if let Some(pixel) = case.texture {
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(1, 1, image::Rgba(pixel)))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        source["bufferViews"]
            .as_array_mut()
            .unwrap()
            .push(json!({"buffer":0,"byteOffset":140,"byteLength":png.len()}));
        binary.extend(png);
        source["images"] = json!([{"bufferView":4,"mimeType":"image/png"}]);
        source["samplers"] =
            json!([{"magFilter":9728,"minFilter":9728,"wrapS":33071,"wrapT":33071}]);
        source["textures"] = json!([{"source":0,"sampler":0}]);
        source["materials"][0]["emissiveTexture"] = json!({"index":0,"texCoord":0});
    }
    source["buffers"] = json!([{"byteLength":binary.len()}]);
    let mut json = serde_json::to_vec(&source).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    while !binary.len().is_multiple_of(4) {
        binary.push(0);
    }
    let mut glb = Vec::new();
    for word in [
        0x46546c67u32,
        2,
        (12 + 8 + json.len() + 8 + binary.len()) as u32,
        json.len() as u32,
        0x4e4f534a,
    ] {
        glb.extend(word.to_le_bytes());
    }
    glb.extend(json);
    glb.extend((binary.len() as u32).to_le_bytes());
    glb.extend(0x004e4942u32.to_le_bytes());
    glb.extend(binary);
    assert!(glb.len() < 4096);
    glb
}
struct EmissiveCallerFixture {
    dir: tempfile::TempDir,
    options: Options,
    writer: cell_project::ProjectSessionHandle,
    material: db::AssetId,
    import_record: db::AssetId,
    source_hash: db::BlobId,
}
async fn saved_emissive_caller_fixture(case: EmissiveStrengthCase) -> EmissiveCallerFixture {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::*;
    let artifacts = "/Volumes/App/codex/Cell-raytrace-qa/rt0-rt9-completion-01/v05a/caller-gpu";
    std::fs::create_dir_all(artifacts).unwrap();
    let dir = tempfile::Builder::new()
        .prefix(case.label)
        .tempdir_in(artifacts)
        .unwrap();
    let project_path = dir.path().join("Input.cell");
    let provider = DesktopProjectStoreProvider::with_user_state_root(dir.path().join("user-state"));
    let writer = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: case.label.into(),
            locator: Some(ProjectLocator::DesktopPath(project_path.clone())),
        }))
        .await
        .into_session()
        .unwrap();
    for adapter in [
        Arc::new(scene_editor::ThreeDResourceAdapter::new()) as Arc<dyn ProjectDomainAdapter>,
        Arc::new(scene_editor::PrefabProjectAdapter::new()),
        Arc::new(scene_editor::ImportRecordAdapter::new()),
        Arc::new(scene_editor::RenderRecipeProjectAdapter::new()),
    ] {
        writer.register_domain_adapter(adapter).unwrap();
    }
    let revision = |writer: &dyn ProjectSessionPort| {
        ProjectRevision::new(writer.current_explorer_snapshot().unwrap().generation)
    };
    let project = writer.manifest().project_id;
    let glb = emissive_quad_glb(case);
    let source_hash = db::BlobId::for_bytes(&glb);
    std::fs::write(dir.path().join("source.glb"), &glb).unwrap();
    let mut source =
        crate::gltf_source::GltfSource::self_contained(glb.clone(), "Endpoint.glb".into());
    let history = writer.history_state().unwrap();
    let imported = scene_editor::import_gltf_source(
        writer.as_ref(),
        project,
        revision(writer.as_ref()),
        &source.bytes,
        &source.name,
        &mut source.dependencies,
        &mut SystemIdGenerator,
        Default::default(),
    )
    .await
    .unwrap();
    assert_eq!(imported.applied.status, ProjectCommandStatus::Applied);
    assert_eq!(
        writer.history_state().unwrap().undo_len,
        history.undo_len + 1,
        "one atomic source import Command"
    );
    assert_eq!(source.bytes, glb, "conversion must not mutate source");
    let catalog = writer.current_catalog().unwrap();
    let model = catalog
        .assets
        .values()
        .find(|a| a.kind == db::AssetKind::Model)
        .unwrap();
    let model = cell_3d::asset::AssetRef {
        asset: model.id,
        revision: Some(model.current_revision.expect("published import model pin")),
    };
    let import_record = catalog
        .assets
        .values()
        .find(|a| {
            a.kind == db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
        })
        .unwrap()
        .id;
    let material = catalog
        .assets
        .values()
        .find(|a| a.kind == db::AssetKind::Material)
        .unwrap()
        .id;
    assert_eq!(
        catalog
            .assets
            .values()
            .filter(|a| a.kind == db::AssetKind::Material)
            .count(),
        1
    );
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::CreateAsset {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "Endpoint.cellrenderrecipe".into(),
                    kind: scene_editor::render_recipe_asset_kind(),
                },
                "Create endpoint Recipe".into()
            )
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let recipe = writer
        .current_catalog()
        .unwrap()
        .asset_by_path(&db::AssetPath::new("Endpoint.cellrenderrecipe").unwrap())
        .unwrap()
        .id;
    let author = writer
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project,
                asset: recipe,
                expected_project_revision: revision(writer.as_ref()),
                max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
            },
            Default::default(),
        )
        .await
        .unwrap();
    let mut definition = cell_3d::render_recipe::RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.source = cell_3d::render_recipe::RecipeSource::Model { model };
    definition.environment = cell_3d::render_recipe::RecipeEnvironment::None;
    definition.settings.camera.origin = [0.; 3];
    definition.settings.camera.position = [0., 0., 2.];
    definition.settings.camera.target = [0.; 3];
    definition.settings.camera.up = [0., 1., 0.];
    definition.settings.camera.projection =
        cell_3d::render_recipe::RecipeProjection::Orthographic { half_height: 1. };
    definition.settings.camera.aspect_ratio = Some(1.);
    definition.settings.camera.near = 0.01;
    definition.settings.camera.far = Some(100.);
    definition.settings.output.size = [16, 16];
    definition.settings.output.samples_per_pixel = 1;
    definition.settings.output.batch_pixels = 64;
    definition.settings.output.denoise = RecipeDenoise::Off;
    definition.settings.trace.max_bounces = 1;
    definition.settings.trace.diffuse_bounces = 1;
    definition.settings.trace.glossy_bounces = 1;
    definition.settings.trace.roulette_start = 1;
    definition.settings.trace.background = cell_3d::render_recipe::RecipeBackground::Transparent;
    definition.settings.trace.diagnostic = cell_3d::render_recipe::RecipeDiagnostic::Beauty;
    definition.settings.trace.shadow_catcher = None;
    definition.settings.trace.grounded_background = None;
    let request = asset_preview::render_recipe_inspector::RecipeApplyRequest {
        options_generation: 0,
        version: asset_preview::render_recipe_inspector::RecipeAuthorVersion {
            project,
            asset: recipe,
            project_revision: revision(writer.as_ref()),
            author_revision: author.document.revision,
        },
        lease: asset_preview::render_recipe_inspector::RecipeViewLease {
            session_generation: 0,
            view_generation: 0,
        },
        target: scene_editor::render_recipe_root_ref(recipe),
        definition,
    };
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::ApplySemanticAction {
                    asset: recipe,
                    request: request
                        .semantic_request(SystemIdGenerator.generate())
                        .unwrap(),
                },
                "Author endpoint Recipe".into()
            )
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    assert_eq!(
        writer
            .execute_command(
                ProjectCommand::SaveAll,
                "Save imported endpoint and Recipe".into()
            )
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let options = Options {
        project: project_path,
        recipe_asset: recipe,
        out: dir.path().join("uncreated-output"),
        timeout: Duration::from_secs(60),
        abi: TraceAbi::Compact4,
        mode: Mode::Render,
        format: OutputFormat::Exr,
        oidn_library: None,
    };
    EmissiveCallerFixture {
        dir,
        options,
        writer,
        material,
        import_record,
        source_hash,
    }
}
async fn emissive_caller_author_bytes(
    fixture: &EmissiveCallerFixture,
    asset: db::AssetId,
) -> Vec<u8> {
    fixture
        .writer
        .read_author_document(
            cell_project::ProjectAuthorDocumentRequest {
                project: fixture.writer.manifest().project_id,
                asset,
                expected_project_revision: cell_project::ProjectRevision::new(
                    fixture
                        .writer
                        .current_explorer_snapshot()
                        .unwrap()
                        .generation,
                ),
                max_bytes: 1024 * 1024,
            },
            Default::default(),
        )
        .await
        .unwrap()
        .document
        .bytes
        .to_vec()
}
async fn assert_emissive_caller_source(
    fixture: &EmissiveCallerFixture,
    case: EmissiveStrengthCase,
) {
    use cell_3d::asset::*;
    let history = fixture.writer.history_state().unwrap();
    let revision = fixture
        .writer
        .current_explorer_snapshot()
        .unwrap()
        .generation;
    let material_bytes = emissive_caller_author_bytes(fixture, fixture.material).await;
    let record = cell_3d::import_record::ImportRecord::decode(
        &emissive_caller_author_bytes(fixture, fixture.import_record).await,
    )
    .unwrap();
    let root = record
        .sources
        .iter()
        .find(|source| source.kind == cell_3d::import_record::SourceFileKind::Root)
        .unwrap();
    assert_eq!(root.digest, fixture.source_hash);
    assert_eq!(root.name, "Endpoint.glb");
    assert_eq!(root.len, emissive_quad_glb(case).len() as u64);
    assert!(record.report.outcomes.iter().any(|outcome| {
        outcome
            .target
            .as_ref()
            .is_some_and(|target| target.asset == fixture.material && target.local_id.is_none())
            && outcome.fidelity == cell_3d::provenance::ImportFidelity::Exact
            && outcome.losses.is_empty()
    }));
    let AssetData::Material(material) = AssetDocument::decode(&material_bytes).unwrap().data else {
        panic!("saved material");
    };
    let MaterialModel::Pbr { emissive, .. } = material.model else {
        panic!("PBR source");
    };
    assert_eq!(
        emissive.map(f64::to_bits),
        case.factor
            .map(|v| (v * case.strength.unwrap_or(1.)).to_bits())
    );
    let prepared = inspect::prepare_recipe(fixture.options.clone(), Default::default())
        .await
        .unwrap();
    assert_eq!(
        prepared.session.access_mode().unwrap(),
        cell_project::ProjectAccessMode::ReadOnly
    );
    assert_eq!(prepared.input.output().samples_per_pixel, 1);
    assert_eq!(prepared.input.output().size, [16, 16]);
    assert_eq!(prepared.input.output().denoise, RecipeDenoise::Off);
    let snapshot = prepared.input.source().model();
    let definition = prepared.input.source().definition();
    let cell_3d::render_recipe::RecipeSource::Model { model } = &definition.source else {
        panic!("saved model recipe");
    };
    assert_eq!(Some(snapshot.root.revision), model.revision);
    assert_eq!(snapshot.materials.len(), 1);
    assert_eq!(
        snapshot.materials.values().next().unwrap().as_ref(),
        &material
    );
    if let Some(pixel) = case.texture {
        assert_eq!(material.textures.len(), 1);
        let binding = &material.textures[0];
        assert_eq!(binding.usage, TextureUsage::Emissive);
        assert_eq!(binding.color_space, ColorSpace::Srgb);
        assert_eq!(binding.channels, TextureChannels::Rgb);
        assert_eq!(binding.uv_set, 0);
        assert_eq!(snapshot.textures.len(), 1);
        assert!(
            snapshot
                .textures
                .keys()
                .any(|v| v.asset == binding.texture.asset)
        );
        assert!(
            snapshot
                .blocks
                .values()
                .any(|bytes| bytes.as_ref() == pixel)
        );
    } else {
        assert!(material.textures.is_empty());
    }
    assert_eq!(
        db::BlobId::for_bytes(&std::fs::read(fixture.dir.path().join("source.glb")).unwrap()),
        fixture.source_hash
    );
    assert_eq!(fixture.writer.history_state().unwrap(), history);
    assert_eq!(
        fixture
            .writer
            .current_explorer_snapshot()
            .unwrap()
            .generation,
        revision
    );
    let recipe_bytes = emissive_caller_author_bytes(fixture, fixture.options.recipe_asset).await;
    assert_thin_readonly_reopen(
        &fixture.options.project,
        fixture.options.recipe_asset,
        fixture.material,
        &recipe_bytes,
        &material_bytes,
    )
    .await;
}
#[test]
fn formal_imported_emissive_strength_saved_recipe_source_is_exact_without_gpu() {
    pollster::block_on(async {
        for case in emissive_strength_cases() {
            let fixture = saved_emissive_caller_fixture(case).await;
            assert_emissive_caller_source(&fixture, case).await;
            assert!(!fixture.options.out.exists());
        }
    });
}
#[test]
#[ignore = "requires exclusive Metal; actual formal imported sources and single-sample HDR endpoints"]
fn formal_imported_emissive_strength_cli_gpu_two_abis_exact_hdr_endpoints() {
    use image::{ColorType, ImageDecoder, codecs::openexr::OpenExrDecoder};
    use sha2::Digest;
    pollster::block_on(async {
        for case in emissive_strength_cases()
            .into_iter()
            .filter(|case| case.texture.is_none() || case.texture == Some([255; 4]))
        {
            let mut fixture = saved_emissive_caller_fixture(case).await;
            // Preserve actual failure artifacts as well as successful outputs.
            fixture.dir.disable_cleanup(true);
            eprintln!(
                "formal-emissive {} starting: fixture={}",
                case.label,
                fixture.dir.path().display()
            );
            assert_emissive_caller_source(&fixture, case).await;
            let history = fixture.writer.history_state().unwrap();
            let revision = fixture
                .writer
                .current_explorer_snapshot()
                .unwrap()
                .generation;
            let recipe_bytes =
                emissive_caller_author_bytes(&fixture, fixture.options.recipe_asset).await;
            let material_bytes = emissive_caller_author_bytes(&fixture, fixture.material).await;
            // Independent endpoint law: a directly visible opaque emitter in black
            // surroundings returns factor*strength once, then narrows once to f32.
            // This is a zero-ULP endpoint gate, not a noisy scene/Cycles comparison.
            let emission = case
                .factor
                .map(|v| (v * case.strength.unwrap_or(1.)) as f32);
            let expected = [emission[0], emission[1], emission[2], 1.];
            let mut first_bytes = None;
            let mut evidence = Vec::new();
            for (abi, label) in [
                (TraceAbi::Compact4, "compact4"),
                (TraceAbi::Extended8, "extended8"),
            ] {
                fixture.options.abi = abi;
                fixture.options.out = fixture.dir.path().join(label);
                assert!(!fixture.options.out.exists(), "fresh output leaf required");
                let result = render_recipe(fixture.options.clone(), Default::default())
                    .await
                    .unwrap();
                let bytes = std::fs::read(fixture.options.out.join("image.exr")).unwrap();
                let decoder = OpenExrDecoder::new(std::io::Cursor::new(&bytes)).unwrap();
                assert_eq!(decoder.dimensions(), (16, 16));
                assert_eq!(decoder.color_type(), ColorType::Rgba32F);
                let mut decoded = vec![0; decoder.total_bytes() as usize];
                decoder.read_image(&mut decoded).unwrap();
                assert_eq!(decoded.len(), 16 * 16 * 16);
                for (index, pixel) in decoded.chunks_exact(16).enumerate() {
                    let rgba: [f32; 4] = std::array::from_fn(|c| {
                        f32::from_ne_bytes(pixel[c * 4..c * 4 + 4].try_into().unwrap())
                    });
                    assert_eq!(
                        rgba.map(f32::to_bits),
                        expected.map(f32::to_bits),
                        "{} {label} pixel {index}: no clamp or double strength",
                        case.label
                    );
                }
                if let Some(first) = &first_bytes {
                    assert_eq!(&bytes, first, "both ABI exports must be byte-identical");
                } else {
                    first_bytes = Some(bytes.clone());
                }
                let report: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&result.report_path).unwrap()).unwrap();
                assert_eq!(report["gpu_backend"], "Metal");
                assert_eq!(report["actual_abi"], label);
                assert_eq!(report["requested_abi"], label);
                assert_eq!(report["completed_spp"], 1);
                assert_eq!(report["min_spp"], 1);
                assert_eq!(report["max_spp"], 1);
                assert_eq!(report["mean_spp"], 1.);
                assert_eq!(report["invalid_samples"], 0);
                assert_eq!(report["gpu_validation_verified"], true);
                assert_eq!(
                    report["gpu_error_scopes_verified"],
                    serde_json::json!(["validation", "out_of_memory", "internal"])
                );
                assert_eq!(report["gpu_pending_frames"], 0);
                assert_eq!(report["display_transform_applied"], false);
                assert_eq!(report["image_color_space"], "scene-linear-rec709");
                assert_eq!(report["image_alpha_encoding"], "associated");
                assert_eq!(
                    report["image_sha256"],
                    format!("{:x}", sha2::Sha256::digest(&bytes))
                );
                let saved = cell_3d::render_recipe::RenderRecipeAsset::decode(&recipe_bytes)
                    .unwrap()
                    .definition();
                let reported: cell_3d::render_recipe::AuthorRecipeDefinition =
                    serde_json::from_value(report["definition"].clone()).unwrap();
                assert_eq!(reported, saved);
                assert!(
                    render_recipe(fixture.options.clone(), Default::default())
                        .await
                        .unwrap_err()
                        .to_string()
                        .contains("already exists")
                );
                evidence.push(serde_json::json!({"case":case.label,"abi":label,"expected_rgba_f32_bits":expected.map(f32::to_bits),
                    "maximum_endpoint_ulp":0,"pixels_checked":256,"completed_spp":1,"invalid_samples":0,
                    "gpu_validation_verified":true,"gpu_pending_frames":0,"source_sha256":fixture.source_hash.to_string(),
                    "image_sha256":report["image_sha256"],"report_path":result.report_path}));
            }
            assert_eq!(fixture.writer.history_state().unwrap(), history);
            assert_eq!(
                fixture
                    .writer
                    .current_explorer_snapshot()
                    .unwrap()
                    .generation,
                revision
            );
            assert_eq!(
                emissive_caller_author_bytes(&fixture, fixture.options.recipe_asset).await,
                recipe_bytes
            );
            assert_eq!(
                emissive_caller_author_bytes(&fixture, fixture.material).await,
                material_bytes
            );
            assert_thin_readonly_reopen(
                &fixture.options.project,
                fixture.options.recipe_asset,
                fixture.material,
                &recipe_bytes,
                &material_bytes,
            )
            .await;
            std::fs::write(
                fixture.dir.path().join("endpoint-evidence.json"),
                serde_json::to_vec_pretty(&evidence).unwrap(),
            )
            .unwrap();
            let project = fixture.options.project.clone();
            let recipe = fixture.options.recipe_asset;
            let kept = fixture.dir.keep();
            eprintln!(
                "formal-emissive {}: fixture={} project={} recipe={} two_abis=exact_hdr spp=1 invalid=0 pending=0 endpoint_ulp=0",
                case.label,
                kept.display(),
                project.display(),
                recipe
            );
        }
    });
}

#[test]
fn managed_cli_ledger_same_keeper_refusal_is_atomic_and_no_double_h() {
    use editor_resources::managed_source_admission::ManagedSourceAdmission;
    use scene_editor::resource_cache::{ResourceCache, ResourceCacheLimits};
    let domain = ManagedSourceAdmission::new(CPU_CAP).unwrap();
    let cache =
        ResourceCache::new_with_managed_admission(ResourceCacheLimits::default(), domain.clone())
            .unwrap();
    let mut entry = domain.reserve(4096).unwrap();
    let fixed = domain.snapshot().unwrap().control_reserve_bytes;
    let base = cache.managed_scope().unwrap().reserved_bytes().unwrap() + 4096 + fixed;
    let scope = cache.cover_managed_with(&mut entry, base - fixed).unwrap();
    assert!(!entry.is_active());
    let before = domain.snapshot().unwrap();
    let mut ledger = CpuLedger::from_prepared_with_reserve(base, 4096, 4096)
        .unwrap()
        .attach_managed_scope(scope.clone())
        .unwrap();
    assert_eq!(
        domain.snapshot().unwrap().live_reserved_bytes,
        before.live_reserved_bytes
    );
    ledger.admit(&[64]).unwrap();
    assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, base + 64);
    let prior = (ledger.base, ledger.peak, domain.snapshot().unwrap());
    assert!(ledger.admit(&[CPU_CAP]).is_err());
    assert_eq!(
        (ledger.base, ledger.peak, domain.snapshot().unwrap()),
        prior
    );
    assert!(ledger.reserve_owned_heap(u64::MAX).is_err());
    assert_eq!(
        (ledger.base, ledger.peak, domain.snapshot().unwrap()),
        prior
    );
    drop(cache);
    drop(scope);
    assert_eq!(
        domain.snapshot().unwrap().live_reserved_bytes,
        prior.2.live_reserved_bytes
    );
    drop(ledger);
    assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, fixed);
}

#[test]
fn managed_cli_error_owner_retains_admission_through_explicit_empty_drain() {
    use scene_editor::resource_cache::{ResourceCache, ResourceCacheLimits};
    let mut owner = inspect::ManagedCliAdmission::new(1024).unwrap();
    let domain = owner.domain.clone();
    let cache =
        ResourceCache::new_with_managed_admission(ResourceCacheLimits::default(), domain.clone())
            .unwrap();
    owner.scope = cache.managed_scope();
    let total = domain.snapshot().unwrap().live_reserved_bytes;
    let fixed = domain.snapshot().unwrap().control_reserve_bytes;
    cache
        .cover_managed_with(&mut owner.entry, total - fixed)
        .unwrap();
    drop(cache);
    let before = domain.snapshot().unwrap();
    let mut failure = RenderFailure {
        message: "controlled CPU failure before GPU".into(),
        retained_job: None,
        retained_denoise: None,
        managed_admission: Some(owner),
    };
    assert!(!failure.gpu_unsettled());
    failure.retry_drain().unwrap();
    assert_eq!(domain.snapshot().unwrap(), before);
    // Empty drain is not a blanket grant for public async failure Drop. This
    // test only verifies the private keeper remains with the typed error owner.
    drop(failure);
    assert_eq!(domain.snapshot().unwrap().live_reserved_bytes, fixed);
}
