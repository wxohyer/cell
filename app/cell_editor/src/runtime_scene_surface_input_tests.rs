//! Real outer EventContext and normalized UiScene input; no platform state or author writer.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::{PointerState, UiInput, UiScene};
use std::{any::Any, cell::RefCell, rc::Rc};
const SIZE: Vec2 = Vec2::new(400., 300.);
struct Outer {
    id: WidgetId,
    bounds: Rect,
    view: Rc<RefCell<RuntimeScenePresentation>>,
    hud_hit: bool,
    passthrough: Vec<UiEventKind>,
}
impl Widget for Outer {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        SIZE
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        self.view.borrow_mut().arrange(self.bounds).unwrap();
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, _: &mut eui::Renderer<'_>) {}
    fn mark_clean(&mut self) {}
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if !self
            .view
            .borrow_mut()
            .handle_event(ctx, event, self.hud_hit)
        {
            self.passthrough.push(event.kind.clone());
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            focus_policy: if true { eui::FocusPolicy::Strong } else { eui::FocusPolicy::None },
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}
impl eui::WidgetSurface for Outer {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}
fn setup() -> (
    UiScene,
    Rc<RefCell<RuntimeScenePresentation>>,
    WidgetId,
    OwnerHandle,
) {
    let view = Rc::new(RefCell::new(RuntimeScenePresentation::new()));
    let owner = OwnerHandle {
        run: SystemIdGenerator.generate(),
        owner: SystemIdGenerator.generate(),
        generation: 1,
    };
    view.borrow_mut().bind_owner(Some(owner));
    view.borrow_mut().install_camera_plan(
        cell_player::scene::camera::RunCameraPlan::EditorFallback(Box::new(
            cell_player::scene::camera::EditorViewSnapshot::from_observer(
                OrbitCamera::default(),
                SIZE,
            )
            .unwrap(),
        )),
    );
    let id = WidgetId::from_u128(100_999);
    let mut scene = UiScene::new(Outer {
        id,
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        view: view.clone(),
        hud_hit: false,
        passthrough: vec![],
    });
    scene.update(SIZE, UiInput::default());
    (scene, view, id, owner)
}
fn update(
    scene: &mut UiScene,
    view: &Rc<RefCell<RuntimeScenePresentation>>,
    id: WidgetId,
    input: UiInput,
) -> Vec<UiAction> {
    let frame = scene.update(SIZE, input);
    for a in &frame.actions {
        view.borrow_mut().apply_action(a, id).unwrap();
    }
    frame.actions
}
fn pointer(x: f32, pressed: bool, released: bool, down: bool) -> UiInput {
    UiInput {
        pointer: Some(PointerState {
            position: Vec2::new(x, 80.),
            pressed,
            released,
        }),
        pointer_pressed: down,
        ..Default::default()
    }
}
#[test]
fn runtime_presentation_blur_refocus_cannot_resurrect_old_normalized_drag() {
    let (mut scene, view, id, _) = setup();
    update(&mut scene, &view, id, pointer(60., true, false, true));
    update(&mut scene, &view, id, pointer(90., true, false, false));
    let before = view.borrow().observer();
    assert!(view.borrow().capturing);
    update(
        &mut scene,
        &view,
        id,
        UiInput {
            window_focused: Some(false),
            ..Default::default()
        },
    );
    assert!(!view.borrow().capturing);
    update(
        &mut scene,
        &view,
        id,
        UiInput {
            window_focused: Some(true),
            ..pointer(130., true, false, false)
        },
    );
    assert_eq!(view.borrow().observer(), before);
    update(&mut scene, &view, id, pointer(130., false, true, false));
    update(&mut scene, &view, id, pointer(130., true, false, true));
    update(&mut scene, &view, id, pointer(160., true, false, false));
    assert_ne!(view.borrow().observer(), before);
}
#[test]
fn runtime_presentation_same_run_owner_replacement_retires_press_before_any_gpu_fit() {
    let (mut scene, view, id, owner) = setup();
    update(&mut scene, &view, id, pointer(60., true, false, true));
    update(&mut scene, &view, id, pointer(90., true, false, false));
    assert!(!view.borrow_mut().bind_owner(Some(owner)));
    assert!(view.borrow().capturing);
    let before = view.borrow().observer();
    let image = view.borrow().image();
    let bounds = view.borrow().bounds();
    let replacement = OwnerHandle {
        owner: SystemIdGenerator.generate(),
        ..owner
    };
    assert!(view.borrow_mut().bind_owner(Some(replacement)));
    assert!(!view.borrow().capturing);
    assert_eq!(view.borrow().image(), image);
    assert_eq!(view.borrow().bounds(), bounds);
    let output = update(&mut scene, &view, id, pointer(170., true, false, false));
    assert!(!output.iter().any(|a| matches!(
        ImageViewportAction::from_ui(a, id),
        Some(ImageViewportAction::PrimaryDrag(_))
    )));
    assert_eq!(view.borrow().observer(), before);
    update(&mut scene, &view, id, pointer(170., false, true, false));
    update(&mut scene, &view, id, pointer(170., true, false, true));
    update(&mut scene, &view, id, pointer(190., true, false, false));
    assert_ne!(view.borrow().observer(), before);
}
#[test]
fn runtime_presentation_cancel_clear_and_retire_remove_viewport_press_without_resetting_camera() {
    for cancellation in 0..3 {
        let (mut scene, view, id, _) = setup();
        update(&mut scene, &view, id, pointer(60., true, false, true));
        update(&mut scene, &view, id, pointer(90., true, false, false));
        let before = view.borrow().observer();
        let image = view.borrow().image();
        let bounds = view.borrow().bounds();
        match cancellation {
            0 => {
                view.borrow_mut()
                    .apply_intent(ViewportIntent::Cancel)
                    .unwrap();
            }
            1 => {
                view.borrow_mut().clear();
            }
            _ => view.borrow_mut().retire_input(),
        }
        update(&mut scene, &view, id, pointer(170., true, false, false));
        assert_eq!(view.borrow().observer(), before);
        assert_eq!(view.borrow().image(), image);
        assert_eq!(view.borrow().bounds(), bounds);
        assert!(!view.borrow().capturing);
    }
}
#[test]
fn runtime_presentation_unrelated_button_up_does_not_retire_primary_capture() {
    let (mut scene, view, id, _) = setup();
    update(&mut scene, &view, id, pointer(60., true, false, true));
    update(
        &mut scene,
        &view,
        id,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(60., 80.),
                pressed: true,
                released: false,
            }),
            secondary_pointer_released: true,
            ..Default::default()
        },
    );
    assert!(view.borrow().capturing);
    let before = view.borrow().observer();
    update(&mut scene, &view, id, pointer(100., true, false, false));
    assert_ne!(view.borrow().observer(), before);
}

#[test]
fn controller_real_ordered_keys_boost_hud_ime_and_owner_retirement() {
    use input::{UiInputCollector, UiInputKey};
    let (scene, view, id, owner) = setup();
    view.borrow_mut()
        .set_controller_mode(Some(cell_3d::camera_controller::CameraControllerKind::Fly));
    let mut runtime = eui::UiRuntime::new(scene);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut keys = UiInputCollector::default();
    keys.key_input(UiInputKey::Character("w".into()), true, false);
    keys.key_input(UiInputKey::Character("e".into()), true, false);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    let intents = view.borrow_mut().take_navigation();
    assert_eq!(
        intents.last(),
        Some(&math::camera_navigation::NavigationIntent::Move {
            axis: [0., 1., 1.],
            boost: false
        })
    );
    keys.modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    assert_eq!(
        view.borrow_mut().take_navigation().last(),
        Some(&math::camera_navigation::NavigationIntent::Move {
            axis: [0., 1., 1.],
            boost: true
        })
    );
    keys.preedit_text("输入", None);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    assert!(
        view.borrow_mut()
            .take_navigation()
            .contains(&math::camera_navigation::NavigationIntent::Cancel)
    );
    assert!(
        runtime
            .scene()
            .with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Outer>()
                .unwrap()
                .passthrough
                .iter()
                .any(|k| matches!(k, UiEventKind::Ime(_))))
            .unwrap()
    );
    keys.preedit_text("", None);
    keys.modifiers_changed(winit::keyboard::ModifiersState::empty());
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    view.borrow_mut().take_navigation();
    keys.key_input(UiInputKey::Character("w".into()), false, false);
    keys.key_input(UiInputKey::Character("w".into()), true, false);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    view.borrow_mut().take_navigation();
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut().downcast_mut::<Outer>().unwrap().hud_hit = true
        });
    keys.key_input(UiInputKey::Character("w".into()), false, false);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    assert!(
        view.borrow_mut()
            .take_navigation()
            .contains(&math::camera_navigation::NavigationIntent::Cancel)
    );
    runtime
        .scene_mut()
        .with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut().downcast_mut::<Outer>().unwrap().hud_hit = false
        });
    view.borrow_mut().bind_owner(Some(OwnerHandle {
        owner: SystemIdGenerator.generate(),
        ..owner
    }));
    keys.key_input(UiInputKey::Character("e".into()), true, true);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    assert!(
        view.borrow_mut().take_navigation().is_empty(),
        "old held repeats cannot acquire a new Owner lease"
    );
    keys.key_input(UiInputKey::Character("e".into()), false, false);
    keys.key_input(UiInputKey::Character("e".into()), true, false);
    runtime.update_with_input(SIZE, &keys.next_frame_with_delta(None, 0.));
    assert_eq!(
        view.borrow_mut().take_navigation().last(),
        Some(&math::camera_navigation::NavigationIntent::Move {
            axis: [0., 1., 0.],
            boost: false
        })
    );
}
#[test]
fn controller_primary_up_includes_last_delta_and_unmodified_secondary_cannot_capture() {
    let (mut scene, view, id, _) = setup();
    view.borrow_mut().set_controller_mode(Some(
        cell_3d::camera_controller::CameraControllerKind::Orbit,
    ));
    update(&mut scene, &view, id, pointer(60., true, false, true));
    view.borrow_mut().take_navigation();
    update(&mut scene, &view, id, pointer(90., false, true, false));
    assert_eq!(
        view.borrow_mut().take_navigation(),
        vec![
            math::camera_navigation::NavigationIntent::Orbit { delta: [30., 0.] },
            math::camera_navigation::NavigationIntent::GestureEnd
        ]
    );
    update(
        &mut scene,
        &view,
        id,
        eui::UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(60., 80.),
                pressed: false,
                released: false,
            }),
            secondary_pointer_pressed: true,
            ..Default::default()
        },
    );
    assert!(!view.borrow().capturing);
    assert!(view.borrow_mut().take_navigation().is_empty());
}
#[test]
fn fallback_queued_actions_cannot_cross_owner_or_clear_boundary() {
    let (mut scene, view, id, owner) = setup();
    let begin = scene.update(SIZE, pointer(60., true, false, true));
    for a in begin.actions {
        view.borrow_mut().apply_action(&a, id).unwrap();
    }
    let actions = scene.update(SIZE, pointer(90., true, false, false)).actions;
    assert!(!actions.is_empty());
    let before = view.borrow().observer();
    view.borrow_mut().bind_owner(Some(OwnerHandle {
        owner: SystemIdGenerator.generate(),
        ..owner
    }));
    for action in &actions {
        assert!(!view.borrow_mut().apply_action(action, id).unwrap());
    }
    assert_eq!(view.borrow().observer(), before);
    view.borrow_mut().clear();
    for action in &actions {
        assert!(!view.borrow_mut().apply_action(action, id).unwrap());
    }
}

#[test]
fn controller_shift_secondary_pan_uses_frozen_gesture_mapping_and_final_up() {
    use input::UiInputCollector;
    let (scene, view, id, _) = setup();
    view.borrow_mut().set_controller_mode(Some(
        cell_3d::camera_controller::CameraControllerKind::Orbit,
    ));
    let mut runtime = eui::UiRuntime::new(scene);
    runtime.focus_widget(id);
    runtime.update(SIZE);
    let mut collector = UiInputCollector::default();
    collector.modifiers_changed(winit::keyboard::ModifiersState::SHIFT);
    collector.pointer_moved(Vec2::new(50., 80.));
    collector.secondary_pressed();
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
    assert_eq!(
        view.borrow_mut().take_navigation(),
        vec![math::camera_navigation::NavigationIntent::GestureBegin]
    );
    collector.modifiers_changed(winit::keyboard::ModifiersState::empty());
    collector.pointer_moved(Vec2::new(75., 80.));
    collector.secondary_released();
    runtime.update_with_input(SIZE, &collector.next_frame_with_delta(None, 0.));
    let intents = view.borrow_mut().take_navigation();
    assert!(
        intents.contains(&math::camera_navigation::NavigationIntent::Pan {
            delta: [25., 0.],
            viewport_height: 300.
        })
    );
    assert_eq!(
        intents.last(),
        Some(&math::camera_navigation::NavigationIntent::GestureEnd)
    );
}
