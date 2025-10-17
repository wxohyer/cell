use std::sync::{Arc, Mutex};

use animation::{
    AnimTarget, Animation, AnimationDatabase, Animator, CubicBezierCurve, LinearCurve,
};

#[derive(Debug)]
struct UiWidget {
    opacity: f32,
    x: f32,
}

fn main() {
    let mut database = AnimationDatabase::new();
    database.register_curve(
        "ease-out",
        Arc::new(CubicBezierCurve::new((0.25, 0.1), (0.25, 1.0))),
    );
    database.register_curve("linear", Arc::new(LinearCurve));

    let ui_state = Arc::new(Mutex::new(UiWidget {
        opacity: 0.0,
        x: -120.0,
    }));

    let opacity_target = {
        let getter_ui = Arc::clone(&ui_state);
        let setter_ui = Arc::clone(&ui_state);
        AnimTarget::new(
            move || getter_ui.lock().unwrap().opacity,
            move |v: f32| {
                let mut ui = setter_ui.lock().unwrap();
                ui.opacity = v;
                println!("opacity -> {:.2}", v);
            },
        )
    };

    let position_target = {
        let getter_ui = Arc::clone(&ui_state);
        let setter_ui = Arc::clone(&ui_state);
        AnimTarget::new(
            move || getter_ui.lock().unwrap().x,
            move |v: f32| {
                let mut ui = setter_ui.lock().unwrap();
                ui.x = v;
                println!("x -> {:.1}", v);
            },
        )
    };

    let ease_curve = database
        .curve("ease-out")
        .expect("missing ease-out curve in database");
    let linear_curve = database.curve("linear").expect("missing linear curve");

    let fade_in = Animation::new(0.0f32, 1.0f32, 0.6, ease_curve.clone(), opacity_target);
    let slide = Animation::new(
        -120.0f32,
        0.0f32,
        0.6,
        linear_curve.clone(),
        position_target,
    );

    let mut animator = Animator::new();
    animator.add_anim(fade_in);
    animator.add_anim(slide);

    let mut elapsed = 0.0;
    while elapsed < 1.2 {
        animator.update(1.0 / 60.0);
        elapsed += 1.0 / 60.0;
    }

    if let Ok(ui) = ui_state.lock() {
        println!(
            "final widget state: opacity={:.2}, x={:.1}",
            ui.opacity, ui.x
        );
    }

    if !animator.events.is_empty() {
        println!("events: {:?}", animator.events);
    }
}
