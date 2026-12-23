//! Unit tests for eui_winit host logic, admission, scheduling, and accessibility routing.

#[allow(unused_imports)]
use super::*;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use eui::{UiFrame, UiRuntime};
use math::Vec2;
use render::{ActivityTransition, FramePolicy, FrameScheduler};
use winit::dpi::{LogicalSize, PhysicalSize};
#[cfg(not(target_arch = "wasm32"))]
use winit::event_loop::ControlFlow;
use winit::window::CursorIcon as WinitCursorIcon;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    #[test]
    fn semantic_hint_preserves_legacy_policy_and_can_refresh_an_unchanged_mesh() {
        assert!(!super::accessibility_changed(None, false));
        assert!(super::accessibility_changed(None, true));
        assert!(super::accessibility_changed(Some(true), false));
        assert!(super::accessibility_changed(Some(true), true));
        assert!(!super::accessibility_changed(Some(false), true));
    }

    #[test]
    fn legacy_app_defaults_to_the_original_mesh_driven_accessibility_policy() {
        struct Legacy;
        impl super::EuiApplication for Legacy {
            fn init() -> Self {
                Self
            }
            fn runtime(&self) -> &eui::UiRuntime {
                unreachable!("no runtime needed for read-only default hint")
            }
            fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
                unreachable!("no runtime needed for read-only default hint")
            }
            fn process_frame(&mut self, frame: eui::UiFrame, _: math::Vec2) -> super::FrameOutput {
                super::FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
            }
        }
        use super::EuiApplication;
        assert_eq!(Legacy.accessibility_update_hint(), None);
    }

    #[test]
    fn blueprint_drag_cursor_maps_to_native_grabbing() {
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Pointer),
            super::WinitCursorIcon::Pointer
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Grabbing),
            super::WinitCursorIcon::Grabbing
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Crosshair),
            super::WinitCursorIcon::Crosshair
        );
        assert_eq!(
            super::map_cursor(eui::CursorIcon::Default),
            super::WinitCursorIcon::Default
        );
    }
    #[test]
    fn readback_generations_arm_once_without_swallowing_an_adjacent_ticket() {
        let mut last = None;
        let first = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: 17,
            ..Default::default()
        };
        assert!(arm_readback_generation(&mut last, first));
        assert!(!arm_readback_generation(&mut last, first));
        assert!(arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_generation: 18,
                ..first
            }
        ));
        assert!(!arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_pending: false,
                ..first
            }
        ));
        assert!(!arm_readback_generation(
            &mut last,
            FrameDemand {
                gpu_readback_generation: 0,
                ..first
            }
        ));
    }
    #[test]
    fn older_submitted_readback_still_polls_after_newer_ticket_finishes() {
        let demand = FrameDemand {
            gpu_readback_pending: true,
            gpu_readback_generation: 17,
            ..Default::default()
        };
        assert!(!readback_generation_submitted(None, demand));
        assert!(!readback_generation_submitted(Some(16), demand));
        assert!(readback_generation_submitted(Some(17), demand));
        assert!(readback_generation_submitted(Some(18), demand));
        assert!(!readback_generation_submitted(
            Some(18),
            FrameDemand {
                gpu_readback_pending: false,
                ..demand
            }
        ));
        assert!(!readback_generation_submitted(
            Some(18),
            FrameDemand {
                gpu_readback_generation: 0,
                ..demand
            }
        ));
    }
    #[test]
    fn late_readback_receipt_hook_drains_while_drawing_is_suspended() {
        struct App {
            runtime: UiRuntime,
            ready: bool,
            pending: bool,
        }
        impl EuiApplication for App {
            fn init() -> Self {
                Self {
                    runtime: UiRuntime::new(eui::UiScene::new(eui::TextInput::new())),
                    ready: false,
                    pending: true,
                }
            }
            fn runtime(&self) -> &UiRuntime {
                &self.runtime
            }
            fn runtime_mut(&mut self) -> &mut UiRuntime {
                &mut self.runtime
            }
            fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
                FrameOutput {
                    mesh: frame.mesh,
                    overlay_mesh: frame.overlay_mesh,
                    mesh_changed: frame.mesh_changed,
                }
            }
            fn service_host_work(&mut self) -> bool {
                panic!("receipt polling must not run author/application work")
            }
            fn retire_gpu_receipts(&mut self) -> bool {
                if self.pending && self.ready {
                    self.pending = false;
                    true
                } else {
                    false
                }
            }
        }
        let mut app = App::init();
        let mut redraw_pending = false;
        // Submission callback has already fired, but mapping is not ready yet.
        assert!(!resource_completion_redraw(
            false,
            app.retire_gpu_receipts(),
            &mut redraw_pending
        ));
        assert!(app.pending && !redraw_pending);
        // A later device poll makes the map ready with no ApplicationWork wake.
        app.ready = true;
        assert!(!resource_completion_redraw(
            false,
            app.retire_gpu_receipts(),
            &mut redraw_pending
        ));
        assert!(!app.pending && redraw_pending);
        assert!(!app.retire_gpu_receipts());
        assert!(resource_completion_redraw(true, false, &mut redraw_pending));
        assert!(!resource_completion_redraw(
            true,
            false,
            &mut redraw_pending
        ));
    }
    #[test]
    fn another_producer_cannot_consume_the_only_completion_wake() {
        // The host's own collector count is zero: view B already retired view A's batch.
        let mut pending = false;
        assert!(resource_completion_redraw(
            true,
            resource_completion_epoch_progress(4, 4, 5),
            &mut pending
        ));
        assert!(!resource_completion_redraw(
            true,
            resource_completion_epoch_progress(5, 5, 5),
            &mut pending
        ));
        // Retirement between frames remains visible even if it precedes the producer snapshot.
        assert!(resource_completion_epoch_progress(5, 6, 6));
        assert!(!resource_completion_redraw(
            false,
            resource_completion_epoch_progress(5, 6, 6),
            &mut pending
        ));
        assert!(resource_completion_redraw(true, false, &mut pending));
        assert!(!resource_completion_redraw(true, false, &mut pending));
    }

    #[test]
    fn application_event_proxy_meets_portable_host_waker_bounds() {
        fn require_send_sync<T: Send + Sync>() {}
        require_send_sync::<winit::event_loop::EventLoopProxy<super::HostUserEvent>>();
        require_send_sync::<super::HostWaker>();
    }

    #[test]
    fn completion_notification_retires_owner_work_once_without_continuous_redraw() {
        use super::{EuiApplication, HostUserEvent, HostWaker, application_work_requires_frame};
        use render::core::gpu_work::{GpuWorkClient, GpuWorkPriority, GpuWorkScheduler};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        struct CompletionApp {
            scheduler: Arc<GpuWorkScheduler>,
            client: GpuWorkClient,
            completed: Arc<AtomicBool>,
            service_calls: usize,
        }
        impl EuiApplication for CompletionApp {
            fn init() -> Self {
                let scheduler = Arc::new(GpuWorkScheduler::default());
                Self {
                    client: scheduler.register(GpuWorkPriority::Interactive),
                    scheduler,
                    completed: Arc::new(AtomicBool::new(false)),
                    service_calls: 0,
                }
            }
            fn runtime(&self) -> &eui::UiRuntime {
                panic!("completion servicing does not access UI/input")
            }
            fn runtime_mut(&mut self) -> &mut eui::UiRuntime {
                panic!("completion servicing does not access UI/input")
            }
            fn process_frame(&mut self, _: eui::UiFrame, _: math::Vec2) -> super::FrameOutput {
                panic!("completion servicing does not process UI frames")
            }
            fn set_host_waker(&mut self, wake: HostWaker) {
                self.client.set_waker(Some(wake));
            }
            fn service_host_work(&mut self) -> bool {
                self.service_calls += 1;
                self.completed.swap(false, Ordering::AcqRel)
            }
        }
        let mut app = CompletionApp::init();
        let owner = winit::window::WindowId::from(181);
        let other = winit::window::WindowId::from(182);
        let (send, receive) = std::sync::mpsc::channel();
        app.set_host_waker(Arc::new(move || {
            send.send(HostUserEvent::ApplicationWork(owner)).unwrap();
        }));
        let predecessor = app.scheduler.register(GpuWorkPriority::Interactive);
        let permit = predecessor.try_acquire().unwrap();
        assert!(app.client.try_acquire().is_none());
        assert!(receive.try_recv().is_err());
        let completed = app.completed.clone();
        // A producer callback publishes its result before the fair permit is
        // released. It sends only an event; the App is serviced at the Host.
        let completion = move || {
            completed.store(true, Ordering::Release);
            drop(permit);
        };
        completion();
        assert_eq!(app.service_calls, 0);
        let notified = match receive.try_recv().unwrap() {
            HostUserEvent::ApplicationWork(id) => id,
            #[cfg(not(target_arch = "wasm32"))]
            _ => panic!("unexpected platform event"),
        };
        assert!(!application_work_requires_frame(&mut app, other, notified));
        assert_eq!(app.service_calls, 0);
        assert!(app.completed.load(Ordering::Acquire));
        assert!(application_work_requires_frame(&mut app, owner, notified));
        assert_eq!(app.service_calls, 1);
        assert!(!application_work_requires_frame(&mut app, owner, notified));
        assert!(!app.needs_continuous_redraw());
        assert!(app.client.try_acquire().is_some());
        assert!(receive.try_recv().is_err());
    }

    #[test]
    fn surface_admission_rejects_full_ledger_before_producers_and_recovers_after_retirement() {
        use render::core::resource_budget::{
            DeviceBudget, DeviceBudgetLimits, FramePins, ResourceBudgetError,
        };
        let budget = DeviceBudget::new(179, DeviceBudgetLimits::default());
        let mut receipts = Vec::new();
        for _ in 0..budget.limits().max_inflight_frames {
            receipts.push(FramePins::new(&budget).unwrap().submit().unwrap());
        }
        // Opening pins is possible while full. It cannot be used as evidence
        // that calling a producer or constructing a sample batch is safe.
        assert!(FramePins::new(&budget).is_ok());
        let mut producer_calls = 0;
        if super::host_surface_frame_admission(&budget).is_ok() {
            producer_calls += 1;
        }
        assert_eq!(producer_calls, 0);
        assert_eq!(
            super::host_surface_frame_admission(&budget),
            Err(ResourceBudgetError::LimitExceeded(
                "submitted frame count exceeded"
            ))
        );
        assert!(receipts.pop().unwrap().complete());
        super::host_surface_frame_admission(&budget).unwrap();
        assert!(!super::host_has_upload_and_present_slots(
            budget.submitted_frame_count(),
            budget.limits().max_inflight_frames
        ));
        // With just one slot free the later shared upload pump stays disabled,
        // leaving that slot for the coherent producer/UI submission.
        let frame = FramePins::new(&budget).unwrap().submit().unwrap();
        assert!(frame.complete());
        for receipt in receipts {
            assert!(receipt.complete());
        }
        budget.invalidate();
        assert_eq!(
            super::host_surface_frame_admission(&budget),
            Err(ResourceBudgetError::DeviceLost)
        );
    }

    #[test]
    fn upload_admission_preserves_a_present_slot_and_refuses_single_slot_domains() {
        assert!(!host_has_upload_and_present_slots(0, 0));
        assert!(!host_has_upload_and_present_slots(0, 1));
        assert!(host_has_upload_and_present_slots(0, 2));
        assert!(!host_has_upload_and_present_slots(1, 2));
        assert!(host_has_upload_and_present_slots(6, 8));
        assert!(!host_has_upload_and_present_slots(7, 8));
        assert!(!host_has_upload_and_present_slots(usize::MAX, usize::MAX));
    }
    #[test]
    fn newly_queued_or_released_share_gets_one_fairness_retry_without_an_idle_loop() {
        assert!(host_resource_fairness_retry(false, true, 1000, 0, 0, false));
        assert!(!host_resource_fairness_retry(
            true, true, 1000, 0, 500, false
        ));
        assert!(!host_resource_fairness_retry(false, true, 0, 0, 0, false));
        assert!(!host_resource_fairness_retry(false, true, 3, 3, 0, false));
        assert!(host_resource_fairness_retry(
            true, false, 1000, 500, 500, true
        ));
        assert!(!host_resource_fairness_retry(
            false, false, 1000, 1000, 0, true
        ));
    }
    #[test]
    fn default_clipboard_hooks_preserve_outer_scene_session_and_completion() {
        use eui::Widget;
        struct App(UiRuntime);
        impl EuiApplication for App {
            fn init() -> Self {
                let mut input = eui::TextInput::new();
                input.set_text("old");
                input.select_all();
                let id = input.id();
                let mut scene = eui::UiScene::new(input);
                scene.request_focus(id);
                scene.update(Vec2::new(200., 50.), eui::UiInput::default());
                Self(UiRuntime::new(scene))
            }
            fn runtime(&self) -> &UiRuntime {
                &self.0
            }
            fn runtime_mut(&mut self) -> &mut UiRuntime {
                &mut self.0
            }
            fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
                FrameOutput {
                    mesh: frame.mesh,
                    overlay_mesh: frame.overlay_mesh,
                    mesh_changed: frame.mesh_changed,
                }
            }
        }
        let mut app = App::init();
        let context = app.clipboard_context().unwrap();
        assert_eq!(context.0, app.runtime().scene().clipboard_session());
        assert_eq!(context.2.selected_text.as_deref(), Some("old"));
        let mut frame = app.runtime_mut().scene_mut().update_with_event(
            Vec2::new(200., 50.),
            eui::UiInput::default(),
            eui::UiEventKind::Command(eui::UiCommandEvent {
                command: eui::UiCommand::Paste,
                text: None,
            }),
        );
        let request = frame.clipboard_requests.remove(0);
        app.complete_clipboard(request.completion(Ok(Some("new".into()))));
        app.runtime_mut()
            .scene_mut()
            .update(Vec2::new(200., 50.), eui::UiInput::default());
        assert_eq!(
            app.runtime()
                .scene()
                .root()
                .as_any()
                .downcast_ref::<eui::TextInput>()
                .unwrap()
                .text(),
            "new"
        );
    }
    use super::*;

    #[test]
    fn resource_completion_coalesces_into_one_redraw_and_waits_through_pause() {
        let mut pending = false;
        assert!(!resource_completion_redraw(false, true, &mut pending));
        assert!(!resource_completion_redraw(false, true, &mut pending));
        assert!(pending);
        assert!(resource_completion_redraw(true, false, &mut pending));
        assert!(!pending);
        assert!(!resource_completion_redraw(true, false, &mut pending));
        assert!(resource_completion_redraw(true, true, &mut pending));
        assert!(!resource_completion_redraw(true, false, &mut pending));
    }

    #[test]
    fn idle_pending_resources_do_not_create_an_animation_or_budget_retry_loop() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        let mut budget = FrameResourceBudget::default();
        let demand = FrameDemand {
            cpu_preparation_pending: true,
            ..Default::default()
        };
        budget.begin_upload_pump().unwrap();
        budget.finish_upload_pump(0, 0, true).unwrap();
        scheduler.set_continuous_redraw(budget.should_continue(demand, true));
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        // A fresh completion is a one-shot readiness wake even though execution stays paused.
        let mut pending = false;
        assert!(resource_completion_redraw(true, true, &mut pending));
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        // Another CPU pack chunk is useful frame work without inventing a runtime animation.
        let mut next = FrameResourceBudget::default();
        next.report_cpu_prepared(88).unwrap();
        scheduler.set_continuous_redraw(next.should_continue(demand, false));
        assert_ne!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn deferred_web_surface_keeps_old_bitmap_until_complete_admitted_frame() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        let next = winit::dpi::PhysicalSize::new(1563, 1000);
        let mut pending = super::DeferredSurfaceConfiguration::default();
        pending.request(current, next, false);
        assert!(pending.pending());
        assert!(pending.needs_complete_frame());
        assert_eq!(pending.take_ready(false, true, true), None);
        assert_eq!(pending.take_ready(true, false, true), None);
        assert_eq!(pending.take_ready(true, true, false), None);
        assert_eq!(pending.target, Some(next));
        assert!(pending.needs_complete_frame());
        assert_eq!(pending.take_ready(true, true, true), Some(next));
        assert!(!pending.pending());
        assert!(!pending.needs_complete_frame());
        assert_eq!(pending.take_ready(true, true, true), None);
    }

    #[test]
    fn deferred_web_surface_coalesces_resize_and_retains_forced_recovery() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        let mut pending = super::DeferredSurfaceConfiguration::default();
        pending.request(current, winit::dpi::PhysicalSize::new(2500, 1600), false);
        pending.request(current, current, false);
        assert!(
            !pending.pending(),
            "resize back to actual extent must not reset the bitmap"
        );
        pending.request(current, current, true);
        pending.request(current, current, false);
        assert!(
            pending.pending(),
            "trailing Resize cannot swallow Lost recovery"
        );
        assert_eq!(pending.take_ready(true, true, false), None);
        assert_eq!(pending.take_ready(true, true, true), Some(current));
        pending.request(current, winit::dpi::PhysicalSize::new(0, 0), false);
        assert!(!pending.pending());
    }

    #[test]
    fn same_size_surface_recovery_uses_bounded_deadline_then_returns_to_dirty_idle() {
        use super::{
            FramePolicy, FrameScheduler, retry_occluded_surface,
            surface_resize_requires_configuration,
        };
        let size = winit::dpi::PhysicalSize::new(3420, 1792);
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
        // Lost/Outdated require configuration and a subsequent frame, although
        // winit will not emit Resized for an unchanged observer extent.
        assert!(surface_resize_requires_configuration(size, size, true));
        retry_occluded_surface(&mut scheduler);
        for _ in 0..128 {
            // Production repeated recovery uses unchanged setter values, so
            // FrameScheduler retains its already advanced 10fps deadline.
            retry_occluded_surface(&mut scheduler);
            assert_eq!(scheduler.frame_policy(), FramePolicy::fixed(10));
            assert!(matches!(
                scheduler.control_flow(),
                winit::event_loop::ControlFlow::WaitUntil(_)
            ));
        }
        // All three Host success branches already restore these App values.
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert!(matches!(
            scheduler.control_flow(),
            winit::event_loop::ControlFlow::Wait
        ));
    }

    #[test]
    fn same_extent_resize_preserves_canvas_but_forced_surface_recovery_configures() {
        let current = winit::dpi::PhysicalSize::new(3420, 1792);
        assert!(!super::surface_resize_requires_configuration(
            current, current, false
        ));
        assert!(super::surface_resize_requires_configuration(
            current, current, true
        ));
        assert!(super::surface_resize_requires_configuration(
            current,
            winit::dpi::PhysicalSize::new(2500, 1600),
            false
        ));
        assert!(!super::surface_resize_requires_configuration(
            current,
            winit::dpi::PhysicalSize::new(0, 0),
            true
        ));
        // A same physical extent can still need a new screen uniform after DPR changes.
        let before = super::host_viewport_target(math::Vec2::new(3420. / 2., 1792. / 2.));
        let after = super::host_viewport_target(math::Vec2::new(3420. / 1.25, 1792. / 1.25));
        assert_eq!(before, math::Vec2::new(1710., 896.));
        assert_eq!(after, math::Vec2::new(2736., 1434.));
        assert_ne!(before, after);
    }

    #[test]
    fn viewport_retry_survives_mesh_success_and_occlusion_with_latest_target() {
        use render::core::resource_budget::ResourceBudgetError;
        let mut viewport = super::HostViewportPreparation::default();
        viewport.request(math::Vec2::new(1710., 947.));
        viewport.retry.rejected(
            ResourceBudgetError::LimitExceeded("submitted frame count exceeded"),
            true,
        );
        let mut mesh_retry = super::ui_preparation_retry::UiPreparationRetry::default();
        mesh_retry.prepared();
        assert!(viewport.pending());
        assert!(!viewport.take_ready(false, true, false));
        assert!(viewport.pending());
        assert!(viewport.take_ready(true, true, false));
        assert!(!viewport.take_ready(true, true, false));
        assert_eq!(viewport.target, Some(math::Vec2::new(1710., 947.)));
        // Completion consumes just the wake, not the retained desired viewport.
        viewport.request(math::Vec2::new(1710., 896.));
        assert_eq!(viewport.target, Some(math::Vec2::new(1710., 896.)));
        viewport.retry.rejected(ResourceBudgetError::Busy, true);
        assert!(!viewport.take_ready(true, false, false));
        assert!(!viewport.pending());
    }

    #[test]
    fn web_dpr_changes_recompute_backing_from_css_without_resizing_logical_viewport() {
        let css = LogicalSize::new(1710.0, 952.0);
        for (scale, expected) in [
            (2.0, PhysicalSize::new(3420, 1904)),
            (1.25, PhysicalSize::new(2138, 1190)),
            (1.5, PhysicalSize::new(2565, 1428)),
            (1.0, PhysicalSize::new(1710, 952)),
            (2.0, PhysicalSize::new(3420, 1904)),
        ] {
            let physical = physical_size_for_css_size(css, scale);
            assert_eq!(physical, expected);
            let logical = physical.to_logical::<f64>(scale);
            assert!((logical.width - css.width).abs() <= 0.5 / scale + f64::EPSILON * css.width);
            assert!((logical.height - css.height).abs() <= 0.5 / scale + f64::EPSILON * css.height);
        }
    }

    #[test]
    fn web_css_size_conversion_rounds_fractional_pixels_and_keeps_a_nonzero_surface() {
        assert_eq!(
            physical_size_for_css_size(LogicalSize::new(100.5, 70.5), 1.25),
            PhysicalSize::new(126, 88)
        );
        assert_eq!(
            physical_size_for_css_size(LogicalSize::new(0.0, 0.0), 2.0),
            PhysicalSize::new(1, 1)
        );
    }

    #[test]
    fn idle_dirty_host_requests_one_frame_after_last_pause_reason_clears() {
        for pause_with_occlusion in [false, true] {
            let mut scheduler = FrameScheduler::default();
            scheduler.set_frame_policy(FramePolicy::Dirty);
            scheduler.set_continuous_redraw(false);
            let mut requested = 0;
            let transition = if pause_with_occlusion {
                scheduler.set_occluded(true)
            } else {
                scheduler.set_suspended(true)
            };
            assert!(!request_redraw_on_resume(transition, || requested += 1));
            assert!(!scheduler.is_active());
            assert_eq!(requested, 0);
            let transition = if pause_with_occlusion {
                scheduler.set_occluded(false)
            } else {
                scheduler.set_suspended(false)
            };
            assert!(request_redraw_on_resume(transition, || requested += 1));
            assert!(scheduler.is_active());
            assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
            assert_eq!(requested, 1, "Dirty mode cannot rely on a timed wakeup");
            assert!(!request_redraw_on_resume(ActivityTransition::None, || {
                requested += 1
            }));
            assert_eq!(requested, 1);
        }
    }

    #[test]
    fn resume_keeps_real_occlusion_until_both_pause_reasons_clear() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        scheduler.set_occluded(true);
        scheduler.set_suspended(true);
        let mut requested = 0;
        assert!(!request_redraw_on_resume(
            scheduler.set_suspended(false),
            || requested += 1
        ));
        assert!(!scheduler.is_active());
        assert_eq!(requested, 0);
        assert!(request_redraw_on_resume(
            scheduler.set_occluded(false),
            || requested += 1
        ));
        assert!(scheduler.is_active());
        assert_eq!(requested, 1);
    }

    #[test]
    fn startup_surface_occlusion_retries_without_fabricating_window_occlusion() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        retry_occluded_surface(&mut scheduler);
        assert!(scheduler.is_active());
        assert_eq!(scheduler.frame_policy(), FramePolicy::fixed(10));
        assert!(matches!(
            scheduler.control_flow(),
            ControlFlow::WaitUntil(_)
        ));
        scheduler.set_occluded(true);
        retry_occluded_surface(&mut scheduler);
        assert!(!scheduler.is_active());
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
        scheduler.set_occluded(false);
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
    }

    #[test]
    fn multi_window_control_flow_uses_the_most_eager_window() {
        let later = Instant::now() + std::time::Duration::from_secs(2);
        let earlier = Instant::now() + std::time::Duration::from_secs(1);
        assert_eq!(
            merge_control_flow(ControlFlow::Wait, ControlFlow::WaitUntil(later)),
            ControlFlow::WaitUntil(later)
        );
        assert_eq!(
            merge_control_flow(
                ControlFlow::WaitUntil(later),
                ControlFlow::WaitUntil(earlier)
            ),
            ControlFlow::WaitUntil(earlier)
        );
        assert_eq!(
            merge_control_flow(ControlFlow::Poll, ControlFlow::WaitUntil(earlier)),
            ControlFlow::Poll
        );
    }

    #[test]
    fn pending_gpu_retirement_wakes_without_enabling_idle_or_hidden_redraws() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Dirty);
        scheduler.set_continuous_redraw(false);
        for hidden in [false, true] {
            scheduler.set_occluded(hidden);
            let now = Instant::now();
            assert_eq!(scheduler.control_flow(), ControlFlow::Wait);
            assert_eq!(
                completion_control_flow(scheduler.control_flow(), true, now),
                ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16))
            );
            assert!(!scheduler.continuous_redraw());
            assert_eq!(scheduler.frame_policy(), FramePolicy::Dirty);
            assert_eq!(
                completion_control_flow(scheduler.control_flow(), false, now),
                ControlFlow::Wait
            );
        }
    }

    #[test]
    fn completion_polls_preserve_earlier_frame_deadlines() {
        let now = Instant::now();
        let render_deadline = now + std::time::Duration::from_millis(3);
        assert_eq!(
            completion_control_flow(ControlFlow::WaitUntil(render_deadline), true, now),
            ControlFlow::WaitUntil(render_deadline)
        );
        assert_eq!(
            completion_control_flow(ControlFlow::Poll, true, now),
            ControlFlow::Poll
        );
    }

    #[test]
    fn max_policy_waits_during_submission_backpressure_and_recovers_after_retirement() {
        let mut scheduler = FrameScheduler::default();
        scheduler.set_frame_policy(FramePolicy::Max);
        let now = Instant::now();
        assert_eq!(
            native_frame_control_flow(&scheduler, true, true, now),
            ControlFlow::WaitUntil(now + std::time::Duration::from_millis(1))
        );
        assert_eq!(
            native_frame_control_flow(&scheduler, false, true, now),
            ControlFlow::Poll
        );
        scheduler.set_occluded(true);
        assert_eq!(
            native_frame_control_flow(&scheduler, true, true, now),
            ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16))
        );
        scheduler.set_occluded(false);
        scheduler.handle_window_event(&winit::event::WindowEvent::Focused(false));
        assert_eq!(
            native_frame_control_flow(&scheduler, true, true, now),
            ControlFlow::WaitUntil(now + std::time::Duration::from_millis(16))
        );
        assert_eq!(scheduler.frame_policy(), FramePolicy::Max);
    }

    #[test]
    fn window_spec_carries_optional_auxiliary_position() {
        let spec = WindowSpec::new("Aux", (800, 600)).with_position(120, 80);
        assert_eq!(spec.position, Some((120, 80)));
        assert_eq!(spec.initial_size, (800, 600));
    }

    #[test]
    fn window_spec_effective_app_name_falls_back_cleanly() {
        let explicit = WindowSpec::new("Editor", (800, 600)).with_app_name("Custom Studio");
        assert_eq!(explicit.effective_app_name(), "Custom Studio");

        let from_title = WindowSpec::new("My Workbench", (800, 600));
        assert_eq!(from_title.effective_app_name(), "My Workbench");

        let blank_explicit = WindowSpec::new("My Workbench", (800, 600)).with_app_name("   ");
        assert_eq!(blank_explicit.effective_app_name(), "My Workbench");

        let fallback = WindowSpec::new("   ", (800, 600));
        assert_eq!(fallback.effective_app_name(), "Cell Workbench");
    }

    #[test]
    fn window_spec_opts_into_title_bar_overlay() {
        let system = WindowSpec::new("System", (800, 600));
        let overlay = WindowSpec::new("Overlay", (800, 600)).with_title_bar_overlay();

        assert_eq!(system.title_bar_style, WindowTitleBarStyle::System);
        assert_eq!(overlay.title_bar_style, WindowTitleBarStyle::Overlay);
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::MacOs)),
            WindowTitleBarStyle::Overlay
        );
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::Windows)),
            WindowTitleBarStyle::System
        );
        assert_eq!(
            overlay.title_bar_style_for(PlatformCapabilities::for_platform(PlatformKind::Web)),
            WindowTitleBarStyle::System
        );
    }

    #[test]
    fn auxiliary_destruction_keeps_application_menu_and_refresh_live() {
        struct MenuOwner(std::rc::Rc<std::cell::Cell<usize>>);
        impl Drop for MenuOwner {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut menu = Some(MenuOwner(drops.clone()));
        let mut retired = false;
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: false },
        );
        let mut refreshes = 0;
        with_live_native_menu(retired, || refreshes += 1);
        assert_eq!(refreshes, 1);
        assert!(menu.is_some());
        assert_eq!(drops.get(), 0);
    }

    #[test]
    fn primary_destruction_retires_menu_before_late_refreshes() {
        struct MenuOwner(std::rc::Rc<std::cell::Cell<usize>>);
        impl Drop for MenuOwner {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut menu = Some(MenuOwner(drops.clone()));
        let mut retired = false;
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: true },
        );
        assert_eq!(drops.get(), 1);
        with_live_native_menu(retired, || panic!("late Resumed must not install a menu"));
        with_live_native_menu(retired, || {
            panic!("late AboutToWait must not refresh a menu")
        });
        retire_native_menu(&mut menu, &mut retired, NativeMenuExitEvent::LoopExiting);
        assert_eq!(drops.get(), 1);
    }

    #[test]
    fn loop_exit_without_installed_menu_still_blocks_late_installation() {
        let mut menu: Option<()> = None;
        let mut retired = false;
        retire_native_menu(&mut menu, &mut retired, NativeMenuExitEvent::LoopExiting);
        with_live_native_menu(retired, || {
            panic!("exit before Resumed cannot later install a menu")
        });
        retire_native_menu(
            &mut menu,
            &mut retired,
            NativeMenuExitEvent::WindowDestroyed { primary: true },
        );
        with_live_native_menu(retired, || {
            panic!("Destroyed after LoopExiting must stay retired")
        });
    }

    #[test]
    fn native_menu_item_carries_dynamic_state_and_accelerator() {
        let item = NativeMenuItem::new("edit.undo", "Undo")
            .with_enabled(false)
            .with_accelerator("CmdOrCtrl+Z");
        assert!(!item.enabled);
        assert_eq!(item.accelerator.as_deref(), Some("CmdOrCtrl+Z"));
    }

    #[test]
    fn overlay_title_bar_recognizes_double_click_without_claiming_client_content() {
        let mut interaction = OverlayTitleBarInteraction::new(WindowTitleBarStyle::Overlay);
        let now = Instant::now();
        let position = Vec2::new(160.0, 16.0);

        assert_eq!(
            interaction.register_click(position, now, true),
            Some(OverlayTitleBarAction::BeginDrag)
        );
        assert_eq!(
            interaction.register_click(
                position + Vec2::new(2.0, 1.0),
                now + std::time::Duration::from_millis(200),
                true,
            ),
            Some(OverlayTitleBarAction::ToggleMaximize)
        );
        assert_eq!(
            interaction.register_click(
                position,
                now + std::time::Duration::from_millis(250),
                false,
            ),
            None
        );
        assert!(!interaction.consume_left_release);
    }
}

#[cfg(test)]
mod web_gpu_startup_tests {
    use super::WebGpuStartup;

    #[test]
    fn readiness_requires_one_validated_frame() {
        let mut state = WebGpuStartup::default();
        assert!(!state.complete_frame(true));
        assert!(state.begin_frame());
        assert!(!state.begin_frame());
        assert!(state.complete_frame(true));
        assert_eq!(state, WebGpuStartup::Ready);
        assert!(!state.begin_frame());
        assert!(!state.complete_frame(true));
    }

    #[test]
    fn asynchronous_error_cannot_be_overwritten_by_late_success() {
        for initial in [WebGpuStartup::Validating, WebGpuStartup::Ready] {
            let mut state = initial;
            assert!(!state.complete_frame(false));
            assert_eq!(state, WebGpuStartup::Failed);
            assert!(!state.complete_frame(true));
            assert!(!state.begin_frame());
            assert_eq!(state, WebGpuStartup::Failed);
        }
    }
}

#[cfg(test)]
mod embedded_accessibility_tests {
    use super::*;
    struct Embedded {
        status: UiRuntime,
        running: UiRuntime,
    }
    impl EuiApplication for Embedded {
        fn init() -> Self {
            Self {
                status: UiRuntime::new(eui::UiScene::new(eui::Label::new("Launcher"))),
                running: UiRuntime::new(eui::UiScene::new(eui::Button::new(
                    "Actual project action",
                ))),
            }
        }
        fn runtime(&self) -> &UiRuntime {
            &self.status
        }
        fn runtime_mut(&mut self) -> &mut UiRuntime {
            &mut self.status
        }
        fn accessibility_tree(&self) -> Option<eui::SemanticsNode> {
            self.running.scene().semantics_tree()
        }
        fn perform_accessibility_action_after_input(
            &mut self,
            request: eui::SemanticsActionRequest,
            event_count: usize,
        ) {
            self.running
                .perform_semantics_action_after_input(request, event_count);
        }
        fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
            FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
        }
    }
    #[test]
    fn embedded_accessibility_routes_real_actions_without_touching_status_runtime() {
        let mut app = Embedded::init();
        app.running.update(Vec2::new(320., 100.));
        let target = app.running.scene().root().id();
        assert!(app.accessibility_tree().unwrap().find(target).is_some());
        assert_ne!(target, app.runtime().scene().root().id());
        route_accessibility_actions(
            &mut app,
            vec![eui::SemanticsActionRequest {
                target,
                action: eui::SemanticsAction::Activate,
            }],
            0,
        );
        assert!(!app.status.has_pending_input_transactions());
        assert!(app.running.has_pending_input_transactions());
        let frame = app.running.update(Vec2::new(320., 100.));
        assert!(frame.actions.iter().any(|action| action.source == target));
        assert!(!app.status.has_pending_input_transactions());
    }
}
