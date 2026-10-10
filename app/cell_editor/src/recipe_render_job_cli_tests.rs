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
