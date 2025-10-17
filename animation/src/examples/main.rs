use cell_anim_core::{CubicBezierCurve, LinearCurve};
use cell_anim_runtime::{AnimTarget, Animation, Animator};

#[derive(Debug, Clone)]
struct UiWidget {
    opacity: f32,
    x: f32,
}

fn main() {
    // Demo UI object (no animation logic inside)
    let mut ui = UiWidget { opacity: 0.0, x: 0.0 };

    // Build targets (decoupled via getter/setter)
    let opacity_target = AnimTarget::new(
        || ui.opacity,
        move |v: f32| {
            // NOTE: capturing by move copies ui; in a real app, use Rc<RefCell<..>> or ECS storage.
            // For demo purposes, we print the new value.
            println!("(setter) opacity = {v}");
        },
    );

    let x_target = AnimTarget::new(
        || ui.x,
        move |v: f32| { println!("(setter) x = {v}"); }
    );

    // Make animations
    let mut fade_in = Animation::new(0.0f32, 1.0f32, 0.6, Box::new(CubicBezierCurve::new((0.25,0.1),(0.25,1.0))), opacity_target);
    let mut slide = Animation::new(-100.0f32, 0.0f32, 0.6, Box::new(LinearCurve), x_target);

    // Animator
    let mut animator = Animator::new();
    animator.add_anim(fade_in);
    animator.add_anim(slide);

    // Drive frames (simulate 60Hz)
    let mut t = 0.0;
    while t < 1.0 {
        animator.update(1.0/60.0);
        t += 1.0/60.0;
    }

    // Dump events if any
    for e in animator.events.drain(..) {
        println!("event: {:?}", e);
    }
}
