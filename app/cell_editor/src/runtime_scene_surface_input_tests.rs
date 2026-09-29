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
    fn is_focusable(&self) -> bool {
        true
    }
    fn is_dirty(&self) -> bool {
        false
    }
    fn mark_clean(&mut self) {}
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.view.borrow_mut().handle_event(ctx, event, false);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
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
    let id = WidgetId::from_u128(100_999);
    let mut scene = UiScene::new(Outer {
        id,
        bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        view: view.clone(),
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
